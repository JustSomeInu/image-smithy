import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import { Check, RotateCcw, X } from "lucide-react";
import * as ipc from "../lib/ipc";
import { isKept, keepAll, keepSuggested, takenOut, toggle, type Choices } from "../lib/duplicates";
import type { DuplicateGroup, DuplicateReport, QueueItem, Sensitivity } from "../lib/types";
import { formatBytes, formatCount, formatDims } from "../lib/format";
import { CopyReport } from "./CopyReport";
import { Segmented } from "./ui/Segmented";
import { msg, t, tn } from "../lib/i18n";
import { tm } from "../lib/messages";

interface Props {
  items: QueueItem[];
  onTakeOut: (ids: ReadonlySet<string>) => void;
  onClose: () => void;
}

const LEVELS: { value: Sensitivity; label: string; title: string }[] = [
  { value: "strict", label: msg("Strict"), title: msg("Only copies that look the same: resized, converted, lightly compressed") },
  { value: "normal", label: msg("Normal"), title: msg("Also stronger compression and small brightness or colour changes") },
  { value: "loose", label: msg("Loose"), title: msg("Also stronger edits. Check the groups: similar screenshots can match") },
];

const REASON: Record<DuplicateGroup["reason"], string> = {
  most_pixels: msg("most pixels"),
  better_format: msg("same size, better format"),
  less_compressed: msg("same size, least compressed"),
  equal: msg("no clear difference"),
};

type Phase = { is: "searching" } | { is: "done"; report: DuplicateReport } | { is: "stopped"; error?: string };

/** Counts searches, so that late answers and progress of old ones are ignored. */
let lastSeq = 0;

/** Groups of near-duplicates in the queue. Taking images out leaves their files alone. */
export function DuplicatesDialog({ items, onTakeOut, onClose }: Props) {
  const [sensitivity, setSensitivity] = useState<Sensitivity>("normal");
  const [phase, setPhase] = useState<Phase>({ is: "searching" });
  const [done, setDone] = useState(0);
  const [choices, setChoices] = useState<Choices>(new Map());
  const panel = useRef<HTMLDivElement>(null);
  const seq = useRef(0);

  // The queue can't change while the dialog is open.
  const [queued] = useState(items);
  const byId = useMemo(() => new Map(queued.map((it) => [it.id, it])), [queued]);

  const search = useCallback(
    (level: Sensitivity) => {
      const mine = ++lastSeq;
      seq.current = mine;
      setPhase({ is: "searching" });
      setDone(0);
      ipc
        .findDuplicates(queued.map(({ id, path }) => ({ id, path })), level, mine)
        .then((report) => seq.current === mine && setPhase({ is: "done", report }))
        .catch((e) => seq.current === mine && setPhase({ is: "stopped", error: ipc.isCancelled(e) ? undefined : ipc.errorMessage(e) }));
    },
    [queued],
  );

  useEffect(() => {
    const before = document.activeElement;
    panel.current?.focus();
    const progress = ipc.onDuplicatesProgress((e) => e.seq === seq.current && setDone(e.done));
    search("normal");
    return () => {
      progress.then((off) => off());
      ipc.cancelDuplicates(seq.current, true).catch(() => {});
      seq.current = 0;
      if (before instanceof HTMLElement) before.focus();
    };
  }, [search]);

  const close = useRef(onClose);
  close.current = onClose;
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && close.current();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const report = phase.is === "done" ? phase.report : null;
  const groups = report?.groups ?? [];
  const taken = useMemo(() => takenOut(report?.groups ?? [], choices), [report, choices]);
  const bytes = [...taken].reduce((n, id) => n + (byId.get(id)?.probe?.bytes ?? 0), 0);

  return (
    <div className="fixed inset-0 z-20 flex bg-bg/85 p-5">
      <div
        ref={panel}
        role="dialog"
        aria-modal
        aria-label={t("Near-duplicates")}
        tabIndex={-1}
        className="panel flex min-w-0 flex-1 flex-col outline-none"
      >
        <div className="flex flex-none items-center gap-4 border-b border-line px-4 py-3">
          <div className="panel-head mb-0">
            <h2>{t("Near-duplicates")}</h2>
            <span className="head-note num">{tn(queued.length, "1 image", "{n} images", { n: formatCount(queued.length) })}</span>
          </div>
          <div className="ml-auto flex items-center gap-2">
            <span className="field-label mb-0">{t("Sensitivity")}</span>
            <Segmented
              label={t("Sensitivity")}
              value={sensitivity}
              options={LEVELS.map((l) => ({ ...l, label: t(l.label), title: t(l.title) }))}
              onChange={(level) => {
                setSensitivity(level);
                search(level);
              }}
            />
          </div>
          <button className="btn icon ghost" onClick={onClose} title={t("Close (Esc)")} aria-label={t("Close")}>
            <X size={14} strokeWidth={1.5} />
          </button>
        </div>

        {phase.is === "searching" && (
          <Message>
            <span className="num text-[12px] text-muted">
              {done < queued.length ? t("Comparing") : t("Grouping")} <span className="text-text">{formatCount(done)}</span> / {formatCount(queued.length)}
            </span>
            <div className="track w-[320px]" role="progressbar" aria-valuenow={done} aria-valuemax={queued.length} aria-label={t("Comparing images")}>
              <div className="fill" style={{ width: `${(done / queued.length) * 100}%` }} />
            </div>
            <button className="btn" onClick={() => ipc.cancelDuplicates(seq.current, false).catch(() => {})}>
              {t("Cancel")}
            </button>
          </Message>
        )}
        {phase.is === "stopped" && (
          <Message>
            <span className={`text-[13px] ${phase.error ? "text-err" : "text-muted"}`}>{phase.error ? tm(phase.error) : t("Search cancelled.")}</span>
            {phase.error && <span className="flex"><CopyReport error={phase.error} /></span>}
            <button className="btn" onClick={() => search(sensitivity)}>
              <RotateCcw size={14} strokeWidth={1.5} /> {t("Search again")}
            </button>
          </Message>
        )}
        {report && !groups.length && (
          <Message>
            <span className="text-[13px]">{t("No near-duplicates found.")}</span>
            {sensitivity !== "loose" && <span className="text-[12px] text-muted">{t("A looser sensitivity also finds copies that were edited more.")}</span>}
          </Message>
        )}
        {report && groups.length > 0 && <Groups groups={groups} byId={byId} choices={choices} onChoices={setChoices} />}

        <div className="flex flex-none items-center gap-4 border-t border-line px-4 py-3">
          <div className="min-w-0 text-[11px] leading-snug text-muted">
            <div>{t("Only the queue changes. Files on disk are never deleted or moved.")}</div>
            {report && (report.plain > 0 || report.unreadable > 0) && (
              <div className="num text-dim">
                {[
                  report.plain > 0 && t("{n} nearly blank: matched only if identical", { n: report.plain }),
                  report.unreadable > 0 && t("{n} could not be read", { n: report.unreadable }),
                ]
                  .filter(Boolean)
                  .join(" · ")}
              </div>
            )}
          </div>
          <div className="ml-auto flex flex-none items-center gap-3">
            {taken.size > 0 && <span className="num text-[12px] text-muted">{formatBytes(bytes)}</span>}
            <button className="btn lg" onClick={onClose}>
              {t("Close")}
            </button>
            <button className="btn lg primary" onClick={() => onTakeOut(taken)} disabled={!taken.size}>
              {t("Take {n} out of queue", { n: formatCount(taken.size) })}
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}

function Message({ children }: { children: React.ReactNode }) {
  return <div className="flex min-h-0 flex-1 flex-col items-center justify-center gap-4">{children}</div>;
}

interface GroupsProps {
  groups: DuplicateGroup[];
  byId: Map<string, QueueItem>;
  choices: Choices;
  onChoices: (c: Choices) => void;
}

function Groups({ groups, byId, choices, onChoices }: GroupsProps) {
  const scroll = useRef<HTMLDivElement>(null);
  const virtualizer = useVirtualizer({
    count: groups.length,
    getScrollElement: () => scroll.current,
    estimateSize: () => 236,
    getItemKey: (i) => groups[i].images[0].id,
    overscan: 3,
  });
  return (
    <div ref={scroll} className="min-h-0 flex-1 overflow-y-auto">
      <div className="relative" style={{ height: virtualizer.getTotalSize() }}>
        {virtualizer.getVirtualItems().map((v) => {
          const group = groups[v.index];
          const kept = group.images.filter((i) => isKept(group, i.id, choices)).length;
          const all = kept === group.images.length;
          return (
            <section
              key={v.key}
              data-index={v.index}
              ref={virtualizer.measureElement}
              className="absolute inset-x-0 border-b border-line px-4 py-3"
              style={{ top: v.start }}
              aria-label={t("Group {n}", { n: v.index + 1 })}
            >
              <div className="mb-2 flex items-center gap-3">
                <span className="num text-[11px] text-accent">{String(v.index + 1).padStart(2, "0")}</span>
                <span className="num text-[11px] text-muted">
                  {t("{n} images · suggested: {reason}", { n: group.images.length, reason: t(REASON[group.reason]) })}
                </span>
                {kept === 0 && <span className="badge warn">{t("None kept")}</span>}
                <button className="btn ghost ml-auto min-h-6" onClick={() => onChoices(all ? keepSuggested(group, choices) : keepAll(group, choices))}>
                  {all ? t("Keep suggested") : t("Keep all")}
                </button>
              </div>
              <div className="flex flex-wrap gap-2">
                {group.images.map(({ id, thumb }, i) => {
                  const it = byId.get(id);
                  return it && (
                    <Tile
                      key={id}
                      item={it}
                      thumb={thumb}
                      suggested={i === 0}
                      kept={isKept(group, id, choices)}
                      onToggle={() => onChoices(toggle(group, id, choices))}
                    />
                  );
                })}
              </div>
            </section>
          );
        })}
      </div>
    </div>
  );
}

interface TileProps {
  item: QueueItem;
  thumb: string;
  suggested: boolean;
  kept: boolean;
  onToggle: () => void;
}

function Tile({ item, thumb, suggested, kept, onToggle }: TileProps) {
  const p = item.probe;
  return (
    <button
      type="button"
      role="checkbox"
      aria-checked={kept}
      aria-label={t("Keep {name}", { name: item.name })}
      title={`${item.path}\n${kept ? t("Stays in the queue. Click to take it out.") : t("Will be taken out of the queue. Click to keep it.")}`}
      onClick={onToggle}
      className={`flex w-[172px] cursor-pointer flex-col gap-1.5 rounded-xs border p-1.5 text-left ${kept ? "border-ok bg-raised" : "border-line hover:border-line-strong"}`}
    >
      <span className="flex h-[112px] items-center justify-center overflow-hidden bg-line-strong">
        <img src={thumb} alt="" className={`max-h-full max-w-full object-contain ${kept ? "" : "opacity-50"}`} draggable={false} />
      </span>
      <span className="truncate text-[12px] leading-tight">{item.name}</span>
      <span className="num truncate text-[11px] leading-tight text-muted">
        {formatDims(p?.width, p?.height)} · {formatBytes(p?.bytes)}
      </span>
      <span className="flex items-center gap-1">
        <span className={`badge ${kept ? "ok" : "dim"}`}>
          {kept && <Check size={9} strokeWidth={2} />}
          {kept ? t("Keep") : t("Take out")}
        </span>
        <span className="badge">{p?.format}</span>
        {suggested && <span className="badge ml-auto" title={t("Best quality in this group")}>{t("Best")}</span>}
      </span>
    </button>
  );
}
