// Queue state: a flat array (rendering order) plus an id → index map, so the
// 80 ms progress batches update thousands of rows in O(updates).

import type { Edit, ItemUpdate, ProbeInfo, QueueItem, QueueSort, SortKey } from "./types";
import { isEdited } from "./edit";

export interface QueueState {
  items: QueueItem[];
  index: Map<string, number>;
  /** Active column sort; `null` keeps the order files were added in. */
  sort: QueueSort | null;
  /** How many items were ever added, the source of `QueueItem.added`. */
  added: number;
  /** What edits replaced, newest last, for undo. */
  undo: ItemEdit[][];
  /** Names the drag of a slider whose steps share the last undo entry. */
  drag: string | null;
}

export interface ItemEdit {
  id: string;
  edit: Edit | undefined;
}

export type QueueAction =
  | { type: "add"; items: QueueItem[] }
  | { type: "probed"; results: (ProbeInfo & { id: string })[] }
  | { type: "queued"; ids: string[] }
  /** The batch never started: queued items go back to ready. */
  | { type: "unqueued" }
  | { type: "progress"; updates: ItemUpdate[] }
  /** Edits in a row with the same `drag` are undone together. */
  | { type: "edit"; edits: ItemEdit[]; drag?: string }
  | { type: "undoEdit" }
  | { type: "remove"; ids: ReadonlySet<string> }
  /** Put removed items back where they were. */
  | { type: "restore"; items: QueueItem[] }
  | { type: "sort"; key: SortKey }
  | { type: "clear" };

export const EMPTY_QUEUE: QueueState = { items: [], index: new Map(), sort: null, added: 0, undo: [], drag: null };

const UNDO_LIMIT = 50;

const reindex = (items: QueueItem[]) => new Map(items.map((it, i) => [it.id, i]));

// "IMG_2" before "IMG_10", ignoring case.
const byName = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" });

/** GPS is the most sensitive, then any other metadata, then clean files. */
function privacyRank(it: QueueItem): number | null {
  const m = it.probe?.metadata;
  if (!m || it.probe?.error) return null;
  return m.has_gps ? 2 : m.has_exif || m.has_xmp ? 1 : 0;
}

function sortValue(it: QueueItem, key: Exclude<SortKey, "name">): number | null {
  if (key === "privacy") return privacyRank(it);
  if (!it.probe || it.probe.error) return null;
  return key === "bytes" ? it.probe.bytes : it.probe.width * it.probe.height;
}

/** Ties keep the order files were added in; unreadable or unprobed files go last. */
export function sortItems(items: QueueItem[], sort: QueueSort | null): QueueItem[] {
  const added = (a: QueueItem, b: QueueItem) => (a.added ?? 0) - (b.added ?? 0);
  if (!sort) return items.slice().sort(added);
  const { key } = sort;
  const dir = sort.desc ? -1 : 1;
  if (key === "name") return items.slice().sort((a, b) => dir * byName.compare(a.name, b.name) || added(a, b));
  return items.slice().sort((a, b) => {
    const [x, y] = [sortValue(a, key), sortValue(b, key)];
    if (x == null || y == null) return Number(x == null) - Number(y == null) || added(a, b);
    return dir * (x - y) || added(a, b);
  });
}

/** Header click: names start A–Z, the rest largest first; then reversed; then off. */
export function nextSort(sort: QueueSort | null, key: SortKey): QueueSort | null {
  const first = key !== "name";
  if (sort?.key !== key) return { key, desc: first };
  return sort.desc === first ? { key, desc: !first } : null;
}

function resort(state: QueueState): QueueState {
  if (!state.sort) return state;
  const items = sortItems(state.items, state.sort);
  return { ...state, items, index: reindex(items) };
}

function patch(state: QueueState, patches: { id: string; apply: (it: QueueItem) => QueueItem }[]): QueueState {
  if (!patches.length) return state;
  const items = state.items.slice();
  let changed = false;
  for (const { id, apply } of patches) {
    const i = state.index.get(id);
    if (i == null) continue;
    items[i] = apply(items[i]);
    changed = true;
  }
  return changed ? { ...state, items } : state;
}

export function queueReducer(state: QueueState, action: QueueAction): QueueState {
  switch (action.type) {
    case "add": {
      const items = state.items.concat(action.items.map((it, i) => ({ ...it, added: state.added + i })));
      return resort({ ...state, items, index: reindex(items), added: state.added + action.items.length });
    }
    case "probed":
      return resort(
        patch(
          state,
          action.results.map(({ id, ...probe }) => ({
            id,
            apply: (it) => ({ ...it, probe, status: probe.error ? "invalid" : "ready", message: probe.error ?? undefined }),
          })),
        ),
      );
    case "queued":
      return patch(
        state,
        action.ids.map((id) => ({
          id,
          apply: (it) => ({
            ...it,
            status: "queued",
            outPath: undefined,
            outBytes: undefined,
            outWidth: undefined,
            outHeight: undefined,
            ms: undefined,
            message: undefined,
            overTarget: undefined,
          }),
        })),
      );
    case "unqueued":
      return { ...state, items: state.items.map((it) => (it.status === "queued" ? { ...it, status: "ready" } : it)) };
    case "progress":
      return patch(
        state,
        action.updates.map((u) => ({
          id: u.id,
          apply: (it) => ({
            ...it,
            status: u.status,
            outPath: u.out_path ?? it.outPath,
            outBytes: u.out_bytes ?? it.outBytes,
            outWidth: u.out_width ?? it.outWidth,
            outHeight: u.out_height ?? it.outHeight,
            ms: u.ms ?? it.ms,
            message: u.message,
            overTarget: u.over_target,
          }),
        })),
      );
    case "edit": {
      const before: ItemEdit[] = [];
      const edits = action.edits.map(({ id, edit }) => ({ id, edit: isEdited(edit) ? edit : undefined }));
      const next = patch(
        state,
        edits.map(({ id, edit }) => ({
          id,
          apply: (it) => {
            if (JSON.stringify(it.edit) === JSON.stringify(edit)) return it;
            before.push({ id, edit: it.edit });
            return { ...it, edit };
          },
        })),
      );
      if (!before.length) return state;
      const drag = action.drag ?? null;
      if (drag && drag === state.drag && state.undo.length) return next;
      return { ...next, undo: [...state.undo.slice(1 - UNDO_LIMIT), before], drag };
    }
    case "undoEdit": {
      const last = state.undo[state.undo.length - 1];
      if (!last) return state;
      return { ...patch(state, last.map(({ id, edit }) => ({ id, apply: (it) => ({ ...it, edit }) }))), undo: state.undo.slice(0, -1), drag: null };
    }
    case "remove": {
      const items = state.items.filter((it) => !action.ids.has(it.id));
      return { ...state, items, index: reindex(items) };
    }
    case "restore": {
      const paths = new Set(state.items.map((it) => it.path));
      const items = sortItems(state.items.concat(action.items.filter((it) => !paths.has(it.path))), state.sort);
      return { ...state, items, index: reindex(items) };
    }
    case "sort": {
      const sort = nextSort(state.sort, action.key);
      const items = sortItems(state.items, sort);
      return { ...state, sort, items, index: reindex(items) };
    }
    case "clear":
      return { ...EMPTY_QUEUE, sort: state.sort };
  }
}

/** What the queue's images were converted to, in the order shown. */
export const convertedFiles = (items: QueueItem[]) =>
  items.flatMap((it) => (it.outPath && (it.status === "done" || it.status === "kept") ? [it.outPath] : []));

/** Items that can be sent to a batch (decoded fine). */
export const isConvertible = (it: QueueItem) => it.status !== "probing" && it.status !== "invalid";
