import { createContext, useContext, useEffect, useState } from "react";
import { t } from "../lib/i18n";

/** Makes the report for an error, in English whatever the app speaks. */
export const ReportContext = createContext<(error: string) => Promise<string>>(() => Promise.reject());

async function copy(text: string): Promise<void> {
  try {
    await navigator.clipboard.writeText(text);
  } catch {
    const area = Object.assign(document.createElement("textarea"), { value: text });
    document.body.append(area);
    area.select();
    document.execCommand("copy");
    area.remove();
  }
}

/** Shown with an error only. */
export function CopyReport({ error }: { error: string }) {
  const make = useContext(ReportContext);
  // Made beforehand, as the clipboard may only be written to right after the click.
  const [report, setReport] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  useEffect(() => {
    let live = true;
    setReport(null);
    setCopied(false);
    make(error).then((r) => live && setReport(r)).catch(() => {});
    return () => {
      live = false;
    };
  }, [error]);
  if (!report) return null;
  return (
    <button
      type="button"
      className="self-start text-[11px] text-muted underline underline-offset-2 hover:text-text"
      title={t("Copies what went wrong, the app version and the system. File names are left out, nothing is sent.")}
      onClick={() => void copy(report).then(() => setCopied(true))}
    >
      {copied ? t("Copied") : t("Copy error report")}
    </button>
  );
}
