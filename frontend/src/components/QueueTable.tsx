import { useEffect, useRef } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import { ClipboardPaste, Crop, EyeOff, ImagePlus, Loader2, ScanText, SlidersHorizontal, X } from "lucide-react";
import type { QueueItem, QueueSort, SortKey } from "../lib/types";
import { describeEdit } from "../lib/edit";
import { formatBytes, formatDelta, formatDims } from "../lib/format";
import { useNarrow } from "../lib/media";
import { modHint } from "../lib/shortcuts";
import type { SelectMods } from "../lib/selection";
import { msg, t } from "../lib/i18n";
import { tm } from "../lib/messages";

interface Props {
  items: QueueItem[];
  /** The image shown in the preview. */
  selectedId: string | null;
  /** Every selected row, `selectedId` included. */
  selectedIds: ReadonlySet<string>;
  onSelect: (id: string, mods: SelectMods) => void;
  onRemove: (id: string) => void;
  onCopyText: (item: QueueItem) => void;
  /** The text of an image is being read. */
  reading: boolean;
  compact: boolean;
  running: boolean;
  onAddFiles: () => void;
  sort: QueueSort | null;
  onSort: (key: SortKey) => void;
}

const ROW = 36;
const COLS_FULL = "40px minmax(160px,1fr) 128px 104px 210px 92px 58px";
const COLS_COMPACT = "28px minmax(0,1fr) 52px 50px 80px";
// One last column: the size change once converted, until then the status or privacy badge.
const COLS_NARROW = "28px minmax(0,1fr) auto";

/** Virtualized queue: 36px rows, 28×28 thumbnails, smooth with 5,000+ items. */
export function QueueTable({ items, selectedId, selectedIds, onSelect, onRemove, onCopyText, reading, compact, running, onAddFiles, sort, onSort }: Props) {
  const scrollRef = useRef<HTMLDivElement>(null);
  const virtualizer = useVirtualizer({
    count: items.length,
    getScrollElement: () => scrollRef.current,
    estimateSize: () => ROW,
    overscan: 12,
  });
  // Keep the selected row visible when it moves by keyboard.
  useEffect(() => {
    const i = selectedId == null ? -1 : items.findIndex((it) => it.id === selectedId);
    if (i >= 0) virtualizer.scrollToIndex(i);
    // Only a new selection scrolls, not every queue update.
  }, [selectedId]);
  const head = { sort, onSort, disabled: running };
  const narrow = useNarrow() && compact;
  const cols = narrow ? COLS_NARROW : compact ? COLS_COMPACT : COLS_FULL;

  return (
    <div className="panel flex min-h-0 flex-1 flex-col overflow-hidden">
      <div
        className="grid flex-none items-center gap-3 border-b border-line px-3 py-2 text-[11px] font-semibold uppercase tracking-[0.08em] text-muted"
        style={{ gridTemplateColumns: cols }}
      >
        <span />
        <SortHead {...head} by="name">
          {t("File")}
        </SortHead>
        {!compact && (
          <SortHead {...head} by="pixels">
            {t("Source")}
          </SortHead>
        )}
        {!narrow && (
          <SortHead {...head} by="privacy">
            {t("Privacy")}
          </SortHead>
        )}
        {compact ? (
          <span className="text-right whitespace-nowrap">{t("Δ Size")}</span>
        ) : (
          <SortHead {...head} by="bytes" right>
            {t("Size")}
          </SortHead>
        )}
        {!narrow && <span className="text-right">{t("Status")}</span>}
        {!compact && <span />}
      </div>

      {items.length === 0 ? (
        <button
          type="button"
          onClick={onAddFiles}
          className="m-3 flex flex-1 cursor-pointer flex-col items-center justify-center gap-3 rounded-xs border border-dashed border-line-strong text-muted transition-colors hover:border-accent hover:text-text"
        >
          <ImagePlus size={28} strokeWidth={1.5} />
          <span className="text-[13px]">{t("Drop images or folders here, or click to choose. {key} pastes", { key: modHint("V") })}</span>
          <span className="num text-[11px] text-dim">PNG · JPEG · WebP · GIF · BMP · TIFF · ICO · DNG · HEIC · JXL</span>
        </button>
      ) : (
        <div ref={scrollRef} className="min-h-0 flex-1 overflow-auto" role="listbox" aria-multiselectable aria-label={t("Queue")}>
          <div style={{ height: virtualizer.getTotalSize(), position: "relative" }}>
            {virtualizer.getVirtualItems().map((v) => {
              const it = items[v.index];
              return (
                <Row
                  key={it.id}
                  item={it}
                  top={v.start}
                  cols={cols}
                  compact={compact}
                  narrow={narrow}
                  current={it.id === selectedId}
                  selected={selectedIds.has(it.id)}
                  running={running}
                  onSelect={onSelect}
                  onRemove={onRemove}
                  onCopyText={onCopyText}
                  reading={reading}
                />
              );
            })}
          </div>
        </div>
      )}
    </div>
  );
}

interface SortHeadProps {
  by: SortKey;
  sort: QueueSort | null;
  onSort: (key: SortKey) => void;
  disabled: boolean;
  right?: boolean;
  children: string;
}

/** Column title that sorts the queue: click again to reverse, once more to turn off. */
function SortHead({ by, sort, onSort, disabled, right, children }: SortHeadProps) {
  const active = sort?.key === by;
  return (
    <button
      type="button"
      className={`flex min-w-0 items-center gap-1 uppercase tracking-[0.08em] enabled:cursor-pointer enabled:hover:text-text ${right ? "justify-end" : ""} ${active ? "text-text" : ""}`}
      onClick={() => onSort(by)}
      disabled={disabled}
      aria-label={`${t("Sort by {column}", { column: children })}${active ? `, ${sort.desc ? t("descending") : t("ascending")}` : ""}`}
      title={t("Sort the queue. Numbers in output names follow this order.")}
    >
      {children}
      {active && <span className="text-accent">{sort.desc ? "▾" : "▴"}</span>}
    </button>
  );
}

interface RowProps {
  item: QueueItem;
  top: number;
  cols: string;
  compact: boolean;
  narrow: boolean;
  current: boolean;
  selected: boolean;
  running: boolean;
  onSelect: (id: string, mods: SelectMods) => void;
  onRemove: (id: string) => void;
  onCopyText: (item: QueueItem) => void;
  /** The text of an image is being read. */
  reading: boolean;
}

function Row({ item: it, top, cols, compact, narrow, current, selected, running, onSelect, onRemove, onCopyText, reading }: RowProps) {
  const p = it.probe;
  const ext = p?.format ? p.format.toUpperCase() : "";
  const delta = it.outBytes != null && p ? formatDelta(p.bytes, it.outBytes) : "";
  const grew = it.outBytes != null && p != null && it.outBytes > p.bytes;
  return (
    <div
      role="option"
      aria-selected={selected}
      onClick={(e) => onSelect(it.id, { toggle: e.ctrlKey || e.metaKey, range: e.shiftKey })}
      className={`group absolute inset-x-0 grid cursor-default items-center gap-3 border-b border-line/60 px-3 ${
        selected ? "bg-raised" : "hover:bg-raised/60"
      }`}
      style={{ top, height: ROW, gridTemplateColumns: cols, boxShadow: current ? "inset 2px 0 0 var(--color-accent)" : undefined }}
    >
      <span className="flex h-7 w-7 items-center justify-center overflow-hidden border border-line bg-bg">
        {p?.thumb ? (
          <img src={p.thumb} alt="" width={28} height={28} className="h-7 w-7 object-cover" draggable={false} style={thumbStyle(it)} />
        ) : it.status === "probing" ? (
          <Loader2 size={12} strokeWidth={1.5} className="spin text-dim" />
        ) : null}
      </span>

      <span className="min-w-0">
        <span className="flex items-center gap-1.5 text-[12.5px] leading-tight" title={it.path}>
          <span className="truncate">{it.name}</span>
          {it.outDir && (
            <span className="flex-none text-muted" role="img" aria-label={t("Pasted")} title={t("Pasted. Its converted copy goes to {folder} unless an output folder is chosen.", { folder: it.outDir })}>
              <ClipboardPaste size={11} strokeWidth={1.5} />
            </span>
          )}
          {it.edit && (
            <span className="flex-none text-accent" role="img" aria-label={t("Edited")} title={describeEdit(it.edit, p?.width ?? 0, p?.height ?? 0)}>
              {it.edit.hide?.length ? <EyeOff size={11} strokeWidth={1.5} /> : it.edit.crop || it.edit.straighten || it.edit.rotate || it.edit.flip ? <Crop size={11} strokeWidth={1.5} /> : <SlidersHorizontal size={11} strokeWidth={1.5} />}
            </span>
          )}
        </span>
        {compact && (
          <span className="num block truncate text-[11px] leading-tight text-dim">
            {ext} {formatDims(p?.width, p?.height)} · {formatBytes(p?.bytes)}
          </span>
        )}
        {!compact && it.message && (
          <span
            className={`block truncate text-[11px] leading-tight ${it.status === "failed" || it.status === "invalid" ? "text-err" : it.overTarget ? "text-warn" : "text-dim"}`}
            title={tm(it.message)}
          >
            {tm(it.message)}
          </span>
        )}
      </span>

      {!compact && (
        <span className="num truncate text-[11px] text-muted">
          <span className="text-dim">{ext || "—"}</span> {formatDims(p?.width, p?.height)}
        </span>
      )}

      {(!narrow || (it.status === "ready" && it.outBytes == null)) && (
        <span className="flex gap-1">
          <PrivacyBadge item={it} />
        </span>
      )}

      <span className={`num truncate text-right text-[11px] ${narrow && it.outBytes == null ? "hidden" : ""}`}>
        {!compact && <span className="text-muted">{formatBytes(p?.bytes)}</span>}
        {it.outBytes != null && (
          <>
            {!compact && <span className="text-dim"> → </span>}
            {!compact && <span className="text-text">{formatBytes(it.outBytes)}</span>}
            <span className={`${compact ? "" : "ml-2"} ${grew ? "text-warn" : "text-ok"}`}>{delta}</span>
          </>
        )}
      </span>

      {(!narrow || (it.status !== "ready" && it.outBytes == null)) && (
        <span className="flex justify-end">
          <StatusPill item={it} />
        </span>
      )}

      {!compact && (
        <span className="flex gap-0.5">
          <button
            className="btn icon ghost h-6 min-h-6 w-6"
            title={t("Copy the words in this picture")}
            aria-label={t("Copy text")}
            disabled={running || reading || !p || !!p.error}
            onClick={(e) => {
              e.stopPropagation();
              onCopyText(it);
            }}
          >
            {reading ? <Loader2 size={12} strokeWidth={1.5} className="spin" /> : <ScanText size={12} strokeWidth={1.5} />}
          </button>
          <button
            className="btn icon ghost h-6 min-h-6 w-6 opacity-0 group-hover:opacity-100"
            title={t("Remove from queue (Delete)")}
            disabled={running}
            onClick={(e) => {
              e.stopPropagation();
              onRemove(it.id);
            }}
          >
            <X size={12} strokeWidth={1.5} />
          </button>
        </span>
      )}
    </div>
  );
}

/** The thumbnail turned the way the image will come out (its crop is not shown). */
function thumbStyle({ edit }: QueueItem): React.CSSProperties | undefined {
  return edit && (edit.rotate || edit.flip) ? { transform: `${edit.flip ? "scaleX(-1) " : ""}rotate(${edit.rotate}deg)` } : undefined;
}

function PrivacyBadge({ item }: { item: QueueItem }) {
  const m = item.probe?.metadata;
  if (!m || item.probe?.error) return <span className="badge dim">—</span>;
  if (m.has_gps) return <span className="badge warn" title={t("Contains GPS coordinates")}>GPS</span>;
  if (m.has_exif || m.has_xmp) return <span className="badge" title={t("Contains EXIF/XMP metadata")}>{m.has_exif ? "EXIF" : "XMP"}</span>;
  return <span className="badge ok" title={t("No EXIF, GPS or XMP")}>{t("Clean")}</span>;
}

const PILL: Record<QueueItem["status"], [string, string]> = {
  probing: [msg("Reading"), "dim"],
  ready: [msg("Ready"), ""],
  invalid: [msg("Unreadable"), "err"],
  queued: [msg("Queued"), ""],
  processing: [msg("Encoding"), "accent"],
  done: [msg("Done"), "ok"],
  kept: [msg("Kept"), "ok"],
  skipped: [msg("Skipped"), "dim"],
  failed: [msg("Failed"), "err"],
  cancelled: [msg("Cancelled"), "dim"],
};

function StatusPill({ item }: { item: QueueItem }) {
  const [label, tone] = PILL[item.status];
  const title = item.status === "kept" ? t("Re-encoding was larger, so the original was kept") : item.message && tm(item.message);
  return (
    <span className={`badge ${tone}`} title={title}>
      {item.status === "processing" && <Loader2 size={9} strokeWidth={2} className="spin" />}
      {t(label)}
    </span>
  );
}
