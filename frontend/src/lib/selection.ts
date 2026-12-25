// Which queue rows are selected. One of them is the current image (shown in
// the preview); Ctrl/Cmd-click and Shift-click add more for bulk edits.

export interface Selection {
  current: string | null;
  /** Always holds `current` when there is one. */
  ids: ReadonlySet<string>;
  /** Where a Shift-click range starts. */
  anchor: string | null;
}

export interface SelectMods {
  toggle?: boolean;
  range?: boolean;
}

export const only = (id: string | null): Selection => ({ current: id, ids: new Set(id == null ? [] : [id]), anchor: id });

export function selectRow(sel: Selection, order: string[], id: string, { toggle, range }: SelectMods): Selection {
  if (range && sel.anchor != null && order.includes(sel.anchor)) {
    const [a, b] = [order.indexOf(sel.anchor), order.indexOf(id)].sort((x, y) => x - y);
    return { current: id, ids: new Set([...(toggle ? sel.ids : []), ...order.slice(a, b + 1)]), anchor: sel.anchor };
  }
  if (!toggle) return only(id);
  const ids = new Set(sel.ids);
  if (!ids.delete(id)) return { current: id, ids: ids.add(id), anchor: id };
  const current = sel.current === id ? [...ids].pop() ?? null : sel.current;
  return { current, ids, anchor: current };
}
