import { useState } from "react";
import { BookmarkPlus, Check, Trash2, X } from "lucide-react";
import type { UserPreset } from "../lib/types";
import { PRESETS, findPresetByName } from "../lib/settings";
import { t } from "../lib/i18n";

interface Props {
  preset: string;
  userPresets: UserPreset[];
  onPreset: (id: string) => void;
  /** Saves the current settings; an existing preset of the same name is replaced. */
  onSave: (name: string) => void;
  onDelete: (id: string) => void;
  disabled: boolean;
}

const ICON = { size: 14, strokeWidth: 1.5 } as const;

/** Preset dropdown (built-in and saved ones) with inline save and delete. */
export function PresetControl({ preset, userPresets, onPreset, onSave, onDelete, disabled }: Props) {
  const [draft, setDraft] = useState<string | null>(null);
  const saved = userPresets.some((p) => p.id === preset);

  if (draft != null && !disabled) {
    const name = draft.trim();
    const replaces = findPresetByName(userPresets, name) != null;
    const close = () => setDraft(null);
    return (
      <form
        className="flex items-center gap-2"
        onSubmit={(e) => {
          e.preventDefault();
          if (!name) return;
          onSave(name);
          close();
        }}
      >
        <span className="field-label mb-0">{t("Preset")}</span>
        <input
          autoFocus
          className="input w-[190px]"
          aria-label={t("Preset name")}
          placeholder={t("Preset name")}
          maxLength={40}
          spellCheck={false}
          value={draft}
          onChange={(e) => setDraft(e.target.value)}
          onKeyDown={(e) => e.key === "Escape" && close()}
        />
        <button className="btn" type="submit" disabled={!name} title={replaces ? t("Replace the saved preset “{name}”", { name }) : t("Save the current settings")}>
          <Check {...ICON} /> {replaces ? t("Replace") : t("Save")}
        </button>
        <button className="btn icon ghost" type="button" onClick={close} title={t("Cancel")}>
          <X {...ICON} />
        </button>
      </form>
    );
  }

  return (
    <div className="flex items-center gap-2">
      <label className="flex items-center gap-2">
        <span className="field-label mb-0">{t("Preset")}</span>
        <select className="select w-[260px]" value={preset} onChange={(e) => onPreset(e.target.value)} disabled={disabled}>
          {preset === "custom" && <option value="custom">{t("Custom")}</option>}
          {PRESETS.map((p) => (
            <option key={p.id} value={p.id}>
              {t(p.label)}
            </option>
          ))}
          {userPresets.length > 0 && (
            <optgroup label={t("Saved presets")}>
              {userPresets.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.name}
                </option>
              ))}
            </optgroup>
          )}
        </select>
      </label>
      {saved ? (
        <button className="btn icon ghost" onClick={() => onDelete(preset)} disabled={disabled} title={t("Delete this saved preset")}>
          <Trash2 {...ICON} />
        </button>
      ) : (
        <button className="btn icon ghost" onClick={() => setDraft("")} disabled={disabled} title={t("Save the current settings as a preset")}>
          <BookmarkPlus {...ICON} />
        </button>
      )}
    </div>
  );
}
