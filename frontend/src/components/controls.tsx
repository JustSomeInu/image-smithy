// Format / quality / size / privacy controls, shared by the Simple control
// strip and the Advanced inspector.

import type { Adjust, EncodeSettings } from "../lib/types";
import { FORMATS, MAX_EDGE_PICKS, QUALITY_PICKS } from "../lib/settings";
import { Segmented } from "./ui/Segmented";
import { Slider } from "./ui/Slider";
import { Chip } from "./ui/Chip";
import { NumberInput } from "./ui/NumberInput";
import { msg, t, tn } from "../lib/i18n";

export type SettingsProps = {
  settings: EncodeSettings;
  onChange: (next: EncodeSettings) => void;
  disabled?: boolean;
};

/** Quality is meaningless for PNG and for pass-through metadata stripping. */
export const qualityApplies = (s: EncodeSettings) => s.format !== "png" && !(s.format === "original" && !s.reencode);

const FORMAT_TITLES: Partial<Record<EncodeSettings["format"], string>> = {
  jxl: msg("JPEG XL: small files in high quality, but few programs and browsers open it yet"),
  original: msg("Keep each file's format (DNG raws and HEIC photos become JPEG)"),
};

export function FormatControl({ settings: s, onChange, disabled, all }: SettingsProps & { all?: boolean }) {
  return (
    <Segmented
      label={t("Output format")}
      full
      disabled={disabled}
      value={s.format}
      options={FORMATS.filter((f) => all || !f.advanced || f.value === s.format).map((f) => ({ value: f.value, label: t(f.label), title: FORMAT_TITLES[f.value] && t(FORMAT_TITLES[f.value]!) }))}
      onChange={(format) =>
        onChange({ ...s, format, reencode: format === "original" ? s.reencode : true, lossless: format === "png" || (s.format !== "png" && s.lossless) })
      }
    />
  );
}

const FIT_TITLE =
  msg("Target file size: each WebP, AVIF, JPEG or JXL gets the best quality, up to the one set here, that stays under this many KB. Empty = off.");

export function QualityControl({ settings: s, onChange, disabled }: SettingsProps) {
  const applies = qualityApplies(s);
  const pick = s.lossless ? "lossless" : QUALITY_PICKS.find((q) => q.value === s.quality)?.value ?? null;
  const losslessNote = s.format === "jpeg" || s.format === "avif" ? "q100" : undefined;
  return (
    <div className="flex flex-col gap-1.5">
      <Segmented<number | "lossless">
        label={t("Quality preset")}
        full
        disabled={disabled || !applies}
        value={applies ? pick : "lossless"}
        options={[
          ...QUALITY_PICKS.map((q) => ({ value: q.value, label: t(q.label), note: q.value })),
          { value: "lossless" as const, label: t("Lossless"), note: losslessNote },
        ]}
        onChange={(v) => onChange(v === "lossless" ? { ...s, lossless: true } : { ...s, lossless: false, quality: v })}
      />
      <div className="flex items-center gap-3">
        <Slider
          label={t("Quality")}
          min={1}
          max={100}
          value={s.quality}
          disabled={disabled || !applies || s.lossless}
          onChange={(quality) => onChange({ ...s, quality, lossless: false })}
        />
        <span className={`num w-8 text-right text-[12px] ${applies && !s.lossless ? "text-text" : "text-dim"}`}>
          {applies ? (s.lossless ? "LL" : s.quality) : "—"}
        </span>
        <label className="flex flex-none items-center gap-2" title={t(FIT_TITLE)}>
          <span className="field-label mb-0">{t("Fit under")}</span>
          <NumberInput
            label={t("Target file size in KB")}
            className="w-[84px]"
            value={s.target_kb}
            max={999_999}
            placeholder={t("off")}
            suffix="KB"
            disabled={disabled || !applies || s.lossless}
            onChange={(target_kb) => onChange({ ...s, target_kb })}
          />
        </label>
      </div>
    </div>
  );
}

export function MaxSizeControl({ settings: s, onChange, disabled }: SettingsProps) {
  const r = s.resize;
  const value = r.mode === "original" ? "original" : r.mode === "max_edge" && (MAX_EDGE_PICKS as readonly number[]).includes(r.max_edge) ? r.max_edge : "custom";
  const set = (patch: Partial<EncodeSettings["resize"]>) => onChange({ ...s, resize: { ...r, ...patch } });
  return (
    <div className="flex items-center gap-2">
      <Segmented<number | "original" | "custom">
        label={t("Max size")}
        disabled={disabled}
        value={value}
        options={[
          { value: "original", label: t("Original") },
          ...MAX_EDGE_PICKS.map((n) => ({ value: n, label: `${n}`, title: t("Longest edge up to {n} px", { n }) })),
          { value: "custom", label: t("Custom") },
        ]}
        onChange={(v) => {
          if (v === "original") set({ mode: "original" });
          else if (v === "custom") set({ mode: "max_edge", max_edge: r.mode === "max_edge" ? r.max_edge : 1600 });
          else set({ mode: "max_edge", max_edge: v, allow_upscale: false });
        }}
      />
      {value === "custom" && (
        <NumberInput
          label={t("Custom max edge")}
          className="w-[92px]"
          value={r.max_edge}
          min={16}
          suffix="px"
          disabled={disabled}
          onChange={(max_edge) => set({ mode: "max_edge", max_edge: max_edge || 1600 })}
        />
      )}
      {r.mode === "exact" || r.mode === "scale" ? (
        <span className="num text-[11px] text-warn" title={t("Set in Advanced → Resize")}>
          {r.mode === "scale" ? `${r.scale_pct}%` : `${r.width || t("auto")}×${r.height || t("auto")}`}
        </span>
      ) : null}
    </div>
  );
}

export function AutoImprove({ value, onChange, disabled }: { value: Adjust; onChange: (patch: Partial<Adjust>) => void; disabled?: boolean }) {
  return (
    <Chip
      checked={value.auto}
      disabled={disabled}
      onChange={(auto) => onChange({ auto })}
      title={t("Gently corrects dull, dark, color-cast or soft pictures. Good pictures, drawings and screenshots stay as they are.")}
    >
      {t("Auto improve")}
    </Chip>
  );
}

export function PrivacyControl({ settings: s, onChange, disabled, gpsCount }: SettingsProps & { gpsCount: number }) {
  return (
    <div className="flex items-center gap-2">
      <Chip
        checked={s.metadata !== "keep"}
        disabled={disabled}
        onChange={(on) => onChange({ ...s, metadata: on ? "strip_all" : "keep" })}
        title={t("Removes the place, date, camera and other data (EXIF, GPS, XMP) stored in the pictures")}
      >
        {t("Remove location & camera data")}
      </Chip>
      {gpsCount > 0 && (
        <span className="badge num warn" title={tn(gpsCount, "1 image in the queue says where it was taken", "{n} images in the queue say where they were taken")}>
          {gpsCount} GPS
        </span>
      )}
      {s.metadata === "strip_gps" && <span className="badge">{t("GPS only")}</span>}
    </div>
  );
}
