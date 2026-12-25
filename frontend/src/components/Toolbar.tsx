import { ClipboardPaste, Eraser, FilePlus2, FolderOpen, FolderPlus, FolderSymlink, Images, RotateCcw } from "lucide-react";
import type { Mode, UserPreset } from "../lib/types";
import { modHint } from "../lib/shortcuts";
import { formatCount } from "../lib/format";
import { UpdateNotice } from "./UpdateNotice";
import { PresetControl } from "./PresetControl";
import { LanguageSelect } from "./LanguageSelect";
import { t, tn, type Language } from "../lib/i18n";

interface Props {
  mode: Mode;
  onMode: (m: Mode) => void;
  preset: string;
  userPresets: UserPreset[];
  onPreset: (id: string) => void;
  onSavePreset: (name: string) => void;
  onDeletePreset: (id: string) => void;
  outputDir: string | null;
  defaultOutName: string;
  onPickOutput: () => void;
  onResetOutput: () => void;
  onOpenOutput: () => void;
  onAddFiles: () => void;
  onAddFolder: () => void;
  onPaste: () => void;
  onDuplicates: () => void;
  /** Why duplicates can't be looked for now, if they can't. */
  noDuplicates: string | null;
  onClear: () => void;
  count: number;
  running: boolean;
  cores: number;
  updateNotice: boolean;
  language: Language;
  onLanguage: (l: Language) => void;
}

const ICON = { size: 14, strokeWidth: 1.5 } as const;

/** Brand / mode bar plus the always-visible control bar (ytdlp-gui layout). */
export function Toolbar(p: Props) {
  return (
    <header className="flex-none border-b border-line bg-bg">
      <div className="grid grid-cols-[1fr_auto_1fr] items-center gap-4 border-b border-line px-4 py-2.5">
        <div className="flex items-center gap-2.5 font-mono">
          <span className="text-[18px] leading-none text-accent">▮</span>
          <span className="text-[15px] font-bold tracking-tight">
            image<span className="text-dim">/</span>smithy
          </span>
        </div>
        <div className="mode-toggle" role="radiogroup" aria-label={t("Interface mode")}>
          {(["simple", "advanced"] as const).map((m) => (
            <button key={m} type="button" role="radio" aria-checked={p.mode === m} onClick={() => p.onMode(m)}>
              {m === "simple" ? t("Simple") : t("Advanced")}
            </button>
          ))}
        </div>
        <div className="flex items-center justify-end gap-2">
          <UpdateNotice on={p.updateNotice} />
          {p.mode === "advanced" && (
            <span className="badge num" title={t("Images are converted on this many processor threads")}>
              {tn(p.cores, "1 thread", "{n} threads")}
            </span>
          )}
          <span className="badge num">{t("{n} queued", { n: formatCount(p.count) })}</span>
          <LanguageSelect value={p.language} onChange={p.onLanguage} />
        </div>
      </div>

      <div className="flex flex-wrap items-center gap-2 px-4 py-2">
        <button className="btn" onClick={p.onAddFiles} disabled={p.running} title={modHint("O")}>
          <FilePlus2 {...ICON} /> {t("Add Files")}
        </button>
        <button className="btn" onClick={p.onAddFolder} disabled={p.running} title={modHint("O", true)}>
          <FolderPlus {...ICON} /> {t("Add Folder")}
        </button>
        <button className="btn" onClick={p.onPaste} disabled={p.running} title={t("Add the picture or files on the clipboard ({key})", { key: modHint("V") })}>
          <ClipboardPaste {...ICON} /> {t("Paste")}
        </button>
        <button
          className="btn"
          onClick={p.onDuplicates}
          disabled={p.running || p.noDuplicates != null}
          title={p.noDuplicates ?? t("Find resized, re-compressed or converted copies in the queue")}
        >
          <Images {...ICON} /> {t("Duplicates")}
        </button>
        <button className="btn danger" onClick={p.onClear} disabled={p.running || p.count === 0}>
          <Eraser {...ICON} /> {t("Clear Queue")}
        </button>

        {/* Two tidy rows where one is too short. */}
        <span className="mx-1 h-5 w-px bg-line max-[1400px]:h-0 max-[1400px]:w-full" />

        <PresetControl
          preset={p.preset}
          userPresets={p.userPresets}
          onPreset={p.onPreset}
          onSave={p.onSavePreset}
          onDelete={p.onDeletePreset}
          disabled={p.running}
        />

        <div className="ml-auto flex min-w-0 items-center gap-2">
          <span className="field-label mb-0">{t("Output")}</span>
          <button
            className="input flex max-w-[340px] min-w-[180px] cursor-pointer items-center gap-2 text-left"
            onClick={p.onPickOutput}
            disabled={p.running}
            title={p.outputDir ?? t("A folder {name} next to each source", { name: p.defaultOutName })}
          >
            <FolderSymlink size={13} strokeWidth={1.5} className="flex-none text-muted" />
            {/* rtl truncates from the left (keeps the folder name); bdi keeps the path's own order. */}
            <span className={`truncate ${p.outputDir ? "" : "text-muted"}`} style={{ direction: "rtl" }}>
              <bdi>{p.outputDir ?? `./${p.defaultOutName}/`}</bdi>
            </span>
          </button>
          {p.outputDir && (
            <button className="btn icon ghost" onClick={p.onResetOutput} title={t("Use a folder next to each source")} disabled={p.running}>
              <RotateCcw {...ICON} />
            </button>
          )}
          <button className="btn" onClick={p.onOpenOutput} title={t("Open output folder")}>
            <FolderOpen {...ICON} /> {t("Open")}
          </button>
        </div>
      </div>
    </header>
  );
}
