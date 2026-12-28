import { Play, Send, Square } from "lucide-react";
import { formatBytes, formatDelta, formatNumber } from "../lib/format";
import { modHint } from "../lib/shortcuts";
import { Chip } from "./ui/Chip";
import type { SendTarget } from "../lib/ipc";
import { t } from "../lib/i18n";

export interface Totals {
  /** Size of every convertible queued file. */
  queuedBytes: number;
  /** Inputs / outputs of finished items. */
  doneIn: number;
  doneOut: number;
  convertible: number;
}

interface Props {
  totals: Totals;
  running: boolean;
  cancelling: boolean;
  progress: { finished: number; total: number } | null;
  keepSmaller: boolean;
  onKeepSmaller: (v: boolean) => void;
  /** Apps the converted images can be sent to. */
  targets: SendTarget[];
  onSend: (to: SendTarget) => void;
  onConvert: () => void;
  onCancel: () => void;
}

/** Aggregate savings, Keep Smaller Only, and Convert / Cancel. */
export function ActionFooter({ totals, running, cancelling, progress, keepSmaller, onKeepSmaller, targets, onSend, onConvert, onCancel }: Props) {
  const saved = totals.doneIn - totals.doneOut;
  const pct = progress && progress.total ? (progress.finished / progress.total) * 100 : 0;
  return (
    <footer className="relative flex flex-none items-center gap-5 border-t border-line bg-panel px-4 py-3">
      {running && progress && (
        <div className="track absolute inset-x-0 top-0 h-[3px] border-0">
          <div className="fill" style={{ width: `${pct}%` }} />
        </div>
      )}

      <div className="num flex min-w-0 items-baseline gap-2 overflow-hidden whitespace-nowrap text-[12px]">
        <span className="field-label mb-0">{t("Input")}</span>
        <span className="text-text">{formatBytes(totals.doneIn || totals.queuedBytes)}</span>
        <span className="text-dim">→</span>
        <span className="field-label mb-0">{t("Output")}</span>
        <span className="text-text">{totals.doneOut ? formatBytes(totals.doneOut) : "—"}</span>
        <span className="mx-2 h-4 w-px self-center bg-line" />
        <span className="field-label mb-0">{t("Saved")}</span>
        <span className={saved >= 0 ? "text-ok" : "text-warn"}>
          {totals.doneOut ? `${formatBytes(Math.abs(saved))}${saved < 0 ? ` ${t("larger")}` : ""}` : "—"}
        </span>
        {totals.doneOut > 0 && <span className={`${saved >= 0 ? "text-ok" : "text-warn"} ${targets.length ? "max-[1100px]:hidden" : ""}`}>{formatDelta(totals.doneIn, totals.doneOut)}</span>}
      </div>

      <div className="ml-auto flex items-center gap-3">
        {running && progress && (
          <span className="num text-[12px] text-muted">
            <span className="text-text">{progress.finished}</span> / {progress.total}
            <span className="ml-2 text-accent">{formatNumber(pct)}%</span>
          </span>
        )}
        {!running &&
          targets.map((to) => (
            <button key={to.id} className="btn whitespace-nowrap" onClick={() => onSend(to)} title={t("Opens the converted images there")} aria-label={t("Send to {name}", { name: to.name })}>
              <Send size={13} strokeWidth={1.5} />
              <span className="max-[1200px]:hidden">{t("Send to {name}", { name: to.name })}</span>
              <span className="min-[1201px]:hidden">{to.name}</span>
            </button>
          ))}
        <Chip
          checked={keepSmaller}
          onChange={onKeepSmaller}
          disabled={running}
          title={t("If re-encoding makes a file larger, copy the original instead (metadata still handled per your privacy settings)")}
        >
          {t("Keep original if smaller")}
        </Chip>
        {running ? (
          <button className="btn lg danger w-[170px]" onClick={onCancel} disabled={cancelling}>
            <Square size={13} strokeWidth={1.5} /> {cancelling ? t("Cancelling…") : t("Cancel")}
          </button>
        ) : (
          <button className="btn lg primary w-[170px]" onClick={onConvert} title={modHint(t("Enter"))} disabled={totals.convertible === 0}>
            <Play size={13} strokeWidth={1.5} /> {t("Convert Batch")}
            <span className="num opacity-70">{totals.convertible || ""}</span>
          </button>
        )}
      </div>
    </footer>
  );
}
