import { useEffect } from "react";
import { X } from "lucide-react";
import { CopyReport } from "./CopyReport";
import { t } from "../lib/i18n";

export interface ToastData {
  id: number;
  message: string;
  tone: "ok" | "error" | "info";
  /** What went wrong, for the error report. */
  error?: string;
  action?: { label: string; run: () => void };
}

const EDGE = { ok: "var(--color-ok)", error: "var(--color-err)", info: "var(--color-warn)" };

export function Toast({ toast, onClose }: { toast: ToastData | null; onClose: () => void }) {
  useEffect(() => {
    if (!toast) return;
    const t = setTimeout(onClose, toast.tone === "error" || toast.action ? 15000 : 6000);
    return () => clearTimeout(t);
  }, [toast, onClose]);
  if (!toast) return null;
  return (
    <div
      role="status"
      className="fixed right-5 bottom-20 z-30 flex max-w-[min(480px,calc(100vw-40px))] items-start gap-3 rounded-md border border-line-strong bg-panel py-3 pr-3 pl-3.5 font-mono text-[12px]"
      style={{ borderLeft: `2px solid ${EDGE[toast.tone]}` }}
    >
      <span className="flex min-w-0 flex-1 flex-col gap-1.5">
        <span className="break-words">{toast.message}</span>
        {toast.error && <CopyReport error={toast.error} />}
      </span>
      {toast.action && (
        <button className="btn self-center" onClick={toast.action.run}>
          {toast.action.label}
        </button>
      )}
      <button className="text-muted hover:text-text" onClick={onClose} aria-label={t("Dismiss")}>
        <X size={14} strokeWidth={1.5} />
      </button>
    </div>
  );
}
