import { useMemo, useRef } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { FolderSearch, ImagePlus, MapPin } from "lucide-react";
import type { Adjust, AppConfig, Collision, Edit, EncodeSettings, MetadataPolicy, QueueItem, ResampleFilter, ResizeMode, Subsampling, WatermarkPosition, WatermarkSettings, WatchStatus } from "../../lib/types";
import { NO_EDIT, editedDimensions } from "../../lib/edit";
import { basename, formatCoord, formatDims, formatTaken } from "../../lib/format";
import { watermarkProblem } from "../../lib/watermark";
import { NO_ADJUST, hasSliders, previewFilename, targetDimensions } from "../../lib/settings";
import { Section } from "../ui/Section";
import { Segmented } from "../ui/Segmented";
import { Slider } from "../ui/Slider";
import { Chip } from "../ui/Chip";
import { NumberInput } from "../ui/NumberInput";
import { AutoImprove, FormatControl, QualityControl, type SettingsProps } from "../controls";
import { msg, t, type Language } from "../../lib/i18n";

function Field({ label, note, children }: { label: string; note?: string; children: React.ReactNode }) {
  return (
    <div className="mt-3 first:mt-0">
      <span className="field-label">
        {label}
        {note && <span className="dim">{note}</span>}
      </span>
      {children}
    </div>
  );
}

// ------------------------------------------------------------------ output

export function OutputPanel(props: SettingsProps) {
  return (
    <Section title={t("Output")}>
      <Field label={t("Format")}>
        <FormatControl {...props} all />
      </Field>
      <Field label={t("Quality")} note={props.settings.format === "png" ? t("PNG is always lossless") : "1–100"}>
        <QualityControl {...props} />
      </Field>
    </Section>
  );
}

// ----------------------------------------------------------------- encoder

export function EncoderPanel({ settings: s, onChange, disabled }: SettingsProps) {
  const set = (patch: Partial<EncodeSettings>) => onChange({ ...s, ...patch });
  const show = (f: EncodeSettings["format"]) => s.format === f || s.format === "original";
  const passthrough = s.format === "original" && !s.reencode;

  return (
    <Section title={t("Encoder")} note={s.format === "original" ? t("per source format") : s.format}>
      {s.format === "original" && (
        <Field label={t("Pixels")}>
          <Chip checked={s.reencode} disabled={disabled} onChange={(reencode) => set({ reencode })}>
            {t("Re-encode pixels")}
          </Chip>
          <p className="mt-1.5 text-[11px] text-dim">
            {s.reencode
              ? t("Each file is re-compressed in its own format.")
              : t("Pixels stay untouched: only metadata is rewritten (JPEG / PNG / WebP / JXL). Resizing, edits, adjustments or a watermark force a re-encode.")}
          </p>
        </Field>
      )}
      {!passthrough && (
        <>
          {show("avif") && (
            <Field label={t("AVIF speed")} note={t("1 slow, small – 10 fast")}>
              <div className="flex items-center gap-3">
                <Slider label={t("AVIF speed")} min={1} max={10} value={s.avif_speed} disabled={disabled} onChange={(avif_speed) => set({ avif_speed })} />
                <span className="num w-6 text-right text-[12px]">{s.avif_speed}</span>
              </div>
              <div className="mt-2">
                <Segmented
                  label={t("AVIF bit depth")}
                  full
                  disabled={disabled}
                  value={s.avif_ten_bit ? "10" : "8"}
                  options={[
                    { value: "8", label: t("8-bit") },
                    { value: "10", label: t("10-bit") },
                  ]}
                  onChange={(v) => set({ avif_ten_bit: v === "10" })}
                />
              </div>
            </Field>
          )}
          {show("jpeg") && (
            <Field label={t("JPEG chroma subsampling")} note={s.lossless ? t("lossless forces 4:4:4") : undefined}>
              <div className="flex items-center gap-2">
                <Segmented<Subsampling>
                  label={t("Chroma subsampling")}
                  disabled={disabled || s.lossless}
                  value={s.lossless ? "444" : s.jpeg_subsampling}
                  options={[
                    { value: "444", label: "4:4:4" },
                    { value: "422", label: "4:2:2" },
                    { value: "420", label: "4:2:0" },
                  ]}
                  onChange={(jpeg_subsampling) => set({ jpeg_subsampling })}
                />
                <Chip checked={s.jpeg_progressive} disabled={disabled} onChange={(jpeg_progressive) => set({ jpeg_progressive })}>
                  {t("Progressive")}
                </Chip>
              </div>
            </Field>
          )}
          {show("png") && (
            <Field label={t("PNG optimization")} note={t("0 fast – 6 smallest")}>
              <Segmented<number>
                label={t("PNG optimization")}
                full
                disabled={disabled}
                value={s.png_level}
                options={[0, 1, 2, 3, 4, 5, 6].map((n) => ({ value: n, label: String(n) }))}
                onChange={(png_level) => set({ png_level })}
              />
            </Field>
          )}
          {s.format === "jxl" && (
            <p className="text-[11px] text-dim">{t("JPEG XL needs no settings of its own. Few programs and browsers open these files yet.")}</p>
          )}
          {show("webp") && (
            <Field label={t("WebP mode")}>
              <Segmented
                label={t("WebP mode")}
                full
                disabled={disabled}
                value={s.lossless ? "lossless" : "lossy"}
                options={[
                  { value: "lossy", label: t("Lossy") },
                  { value: "lossless", label: t("Lossless") },
                ]}
                onChange={(v) => set({ lossless: v === "lossless" })}
              />
            </Field>
          )}
        </>
      )}
    </Section>
  );
}

// ------------------------------------------------------------------ resize

export function ResizePanel({ settings: s, onChange, disabled, item }: SettingsProps & { item: QueueItem | null }) {
  const r = s.resize;
  const set = (patch: Partial<EncodeSettings["resize"]>) => onChange({ ...s, resize: { ...r, ...patch } });
  const p = item?.probe;
  const [w, h] = p ? editedDimensions(p.width, p.height, item.edit) : [0, 0];
  const [tw, th] = targetDimensions(w, h, r);
  return (
    <Section title={t("Resize")} note={p ? `${formatDims(w, h)} → ${formatDims(tw, th)}` : undefined}>
      <Segmented<ResizeMode>
        label={t("Resize mode")}
        full
        disabled={disabled}
        value={r.mode}
        options={[
          { value: "original", label: t("Original") },
          { value: "max_edge", label: t("Max edge") },
          { value: "exact", label: t("W × H") },
          { value: "scale", label: t("Scale %") },
        ]}
        onChange={(mode) => set({ mode })}
      />
      {r.mode === "max_edge" && (
        <Field label={t("Longest edge")}>
          <NumberInput label={t("Longest edge")} value={r.max_edge} min={1} suffix="px" disabled={disabled} onChange={(max_edge) => set({ max_edge: max_edge || 1920 })} />
        </Field>
      )}
      {r.mode === "exact" && (
        <Field label={t("Bounding box")} note={t("aspect kept · empty = auto")}>
          <div className="flex items-center gap-2">
            <NumberInput label={t("Width")} value={r.width} placeholder={t("auto")} suffix="px" disabled={disabled} onChange={(width) => set({ width })} />
            <span className="text-dim">×</span>
            <NumberInput label={t("Height")} value={r.height} placeholder={t("auto")} suffix="px" disabled={disabled} onChange={(height) => set({ height })} />
          </div>
        </Field>
      )}
      {r.mode === "scale" && (
        <Field label={t("Scale")}>
          <div className="flex items-center gap-3">
            <Slider label={t("Scale percent")} min={5} max={200} value={r.scale_pct} disabled={disabled} onChange={(scale_pct) => set({ scale_pct })} />
            <span className="num w-12 text-right text-[12px]">{r.scale_pct}%</span>
          </div>
        </Field>
      )}
      <Field label={t("Resampling filter")}>
        <div className="flex flex-wrap items-center gap-2">
          <select
            className="select min-w-[190px] flex-1"
            disabled={disabled || r.mode === "original"}
            value={r.filter}
            onChange={(e) => set({ filter: e.target.value as ResampleFilter })}
          >
            <option value="lanczos3">{t("Lanczos3 · sharpest")}</option>
            <option value="catmullrom">{t("CatmullRom · balanced")}</option>
            <option value="triangle">{t("Triangle · soft, fast")}</option>
            <option value="nearest">{t("Nearest · pixel art")}</option>
          </select>
          <Chip checked={r.allow_upscale} disabled={disabled || r.mode === "original"} onChange={(allow_upscale) => set({ allow_upscale })}>
            {t("Allow Upscaling")}
          </Chip>
        </div>
      </Field>
    </Section>
  );
}

// ------------------------------------------------------------------ adjust

const SLIDERS: { key: Exclude<keyof Adjust, "auto">; label: string; min: number; title: string }[] = [
  { key: "brightness", label: msg("Brightness"), min: -100, title: msg("Darker or brighter") },
  { key: "contrast", label: msg("Contrast"), min: -100, title: msg("Flatter or stronger") },
  { key: "temperature", label: msg("Warmth"), min: -100, title: msg("White balance: colder (blue) or warmer (orange)") },
  { key: "tint", label: msg("Tint"), min: -100, title: msg("White balance: greener or more magenta") },
  { key: "sharpness", label: msg("Sharpness"), min: 0, title: msg("Crisper edges, applied after resizing") },
];

/** Adjustments of the whole batch, or of the shown image alone. */
export function AdjustPanel({ settings: s, onChange, disabled, item, onEdit }: SettingsProps & { item: QueueItem | null; onEdit: (e: Edit, drag?: string) => void }) {
  const edit = item?.edit ?? NO_EDIT;
  const own = edit.adjust;
  const a = own ?? s.adjust;
  const set = (patch: Partial<Adjust>) => {
    const next = { ...a, ...patch };
    if (own) onEdit({ ...edit, adjust: next }, Object.keys(patch).join());
    else onChange({ ...s, adjust: next });
  };
  return (
    <Section
      title={t("Adjust")}
      note={a.auto || hasSliders(a) ? undefined : t("off")}
      right={
        <button className="btn ghost min-h-6 px-2" disabled={disabled || !(a.auto || hasSliders(a))} onClick={() => set(NO_ADJUST)}>
          {t("Reset")}
        </button>
      }
    >
      <Segmented<"all" | "own">
        label={t("What the sliders change")}
        full
        disabled={disabled || !item?.probe || !!item.probe.error}
        value={own ? "own" : "all"}
        options={[
          { value: "all", label: t("All images") },
          { value: "own", label: t("Only this one"), title: t("The shown image gets settings of its own") },
        ]}
        onChange={(v) => (v === "own") !== !!own && onEdit({ ...edit, adjust: v === "own" ? s.adjust : undefined })}
      />
      <div className="mt-2.5">
        <AutoImprove value={a} onChange={set} disabled={disabled} />
      </div>
      <div className="mt-2">
        {SLIDERS.map(({ key, label, min, title }) => (
          <div key={key} className="flex items-center gap-2" title={`${t(title)}. ${t("Double-click to reset.")}`} onDoubleClick={() => !disabled && set({ [key]: 0 })}>
            <span className="field-label mb-0 w-[88px] flex-none">{t(label)}</span>
            <Slider label={t(label)} min={min} max={100} value={a[key]} disabled={disabled} onChange={(v) => set({ [key]: v })} />
            <span className={`num w-9 flex-none text-right text-[12px] ${a[key] ? "" : "text-dim"}`}>{a[key] > 0 && min < 0 ? `+${a[key]}` : a[key]}</span>
          </div>
        ))}
      </div>
    </Section>
  );
}

// --------------------------------------------------------------- watermark

const POSITIONS: [WatermarkPosition, string][] = [
  ["top_left", msg("Top left")],
  ["top", msg("Top")],
  ["top_right", msg("Top right")],
  ["left", msg("Left")],
  ["center", msg("Center")],
  ["right", msg("Right")],
  ["bottom_left", msg("Bottom left")],
  ["bottom", msg("Bottom")],
  ["bottom_right", msg("Bottom right")],
];

export function WatermarkPanel({ settings: s, onChange, disabled }: SettingsProps) {
  const w = s.watermark;
  const set = (patch: Partial<WatermarkSettings>) => onChange({ ...s, watermark: { ...w, ...patch } });
  const problem = watermarkProblem(w);
  const pickLogo = async () => {
    const picked = await open({ title: t("Choose a PNG file"), multiple: false, directory: false, filters: [{ name: "PNG", extensions: ["png", "PNG"] }] });
    if (typeof picked === "string") set({ logo_path: picked });
  };
  const slider = (label: string, key: "size_pct" | "opacity" | "margin_pct", min: number, max: number, title: string) => (
    <div className="flex items-center gap-2" title={title}>
      <span className="field-label mb-0 w-[80px] flex-none">{label}</span>
      <Slider label={`${t("Watermark")}: ${label}`} min={min} max={max} value={w[key]} disabled={disabled} onChange={(v) => set({ [key]: v })} />
      <span className="num w-9 flex-none text-right text-[12px]">{w[key]}%</span>
    </div>
  );
  return (
    <Section title={t("Watermark")} note={w.enabled ? undefined : t("off")}>
      <Chip checked={w.enabled} disabled={disabled} onChange={(enabled) => set({ enabled })}>
        {t("Stamp every image")}
      </Chip>
      {w.enabled && (
        <>
          <div className="mt-3">
            <Segmented<WatermarkSettings["kind"]>
              label={t("Watermark kind")}
              full
              disabled={disabled}
              value={w.kind}
              options={[
                { value: "text", label: t("Text") },
                { value: "logo", label: t("PNG logo") },
              ]}
              onChange={(kind) => set({ kind })}
            />
          </div>
          {w.kind === "text" ? (
            <div className="mt-2 flex gap-2">
              <input
                className="input min-w-0 flex-1"
                aria-label={t("Watermark text")}
                placeholder={t("© Your name")}
                maxLength={120}
                spellCheck={false}
                disabled={disabled}
                value={w.text}
                onChange={(e) => set({ text: e.target.value })}
              />
              <Segmented<WatermarkSettings["color"]>
                label={t("Text color")}
                disabled={disabled}
                value={w.color}
                options={[
                  { value: "white", label: t("White") },
                  { value: "black", label: t("Black") },
                ]}
                onChange={(color) => set({ color })}
              />
            </div>
          ) : (
            <button className="input mt-2 flex cursor-pointer items-center gap-2 text-left" onClick={pickLogo} disabled={disabled} title={w.logo_path || t("Choose a PNG file")}>
              <ImagePlus size={13} strokeWidth={1.5} className="flex-none text-muted" />
              <span className={`truncate ${w.logo_path ? "" : "text-muted"}`}>{w.logo_path ? basename(w.logo_path) : t("Choose a PNG…")}</span>
            </button>
          )}
          {problem && <p className="mt-1.5 text-[11px] text-warn">{problem}</p>}
          <div className="mt-3 flex items-center gap-4">
            <div className="grid flex-none grid-cols-3 overflow-hidden rounded-xs border border-line-strong" role="radiogroup" aria-label={t("Watermark position")}>
              {POSITIONS.map(([value, label]) => (
                <button
                  key={value}
                  type="button"
                  role="radio"
                  aria-checked={w.position === value}
                  aria-label={t(label)}
                  title={t(label)}
                  disabled={disabled}
                  onClick={() => set({ position: value })}
                  className="flex h-7 w-7 items-center justify-center bg-bg enabled:cursor-pointer enabled:hover:bg-raised"
                >
                  <span className={w.position === value ? "h-2.5 w-2.5 bg-accent" : "h-1 w-1 bg-dim"} />
                </button>
              ))}
            </div>
            <div className="min-w-0 flex-1">
              {slider(t("Size"), "size_pct", 1, 100, t("Width of the mark, in percent of the image's width"))}
              {slider(t("Opacity"), "opacity", 1, 100, t("100% is solid"))}
              {slider(t("Margin"), "margin_pct", 0, 25, t("Distance from the edges, in percent of the image's shorter side"))}
            </div>
          </div>
        </>
      )}
    </Section>
  );
}

// ---------------------------------------------------------------- metadata

export function MetadataPanel({ settings: s, onChange, disabled, item, gpsCount }: SettingsProps & { item: QueueItem | null; gpsCount: number }) {
  const m = item?.probe?.metadata;
  const rows: [string, string | null | undefined, boolean?][] = m
    ? [
        [t("Camera"), m.camera],
        [t("Lens"), m.lens],
        [t("Software"), m.software],
        [t("Taken"), m.taken_at && formatTaken(m.taken_at)],
        ["GPS", m.gps ? formatCoord(m.gps) : m.has_gps ? t("present") : null, true],
        ["ICC", m.icc_name ?? (m.has_icc ? t("embedded") : null)],
        [t("Orientation"), m.orientation !== 1 ? `${m.orientation} · ${t("applied to the pixels")}` : `1 · ${t("normal")}`],
        ["XMP", m.has_xmp ? t("present") : null],
      ]
    : [];
  return (
    <Section title={t("Metadata")} note={gpsCount ? t("{n} with GPS", { n: gpsCount }) : undefined}>
      <Segmented<MetadataPolicy>
        label={t("Metadata policy")}
        full
        disabled={disabled}
        value={s.metadata}
        options={[
          { value: "strip_all", label: t("Strip All") },
          { value: "strip_gps", label: t("Strip GPS Only") },
          { value: "keep", label: t("Keep") },
        ]}
        onChange={(metadata) => onChange({ ...s, metadata })}
      />
      <div className="mt-2.5">
        <Chip checked={s.preserve_icc} disabled={disabled} onChange={(preserve_icc) => onChange({ ...s, preserve_icc })}>
          {t("Preserve ICC Color Profile")}
        </Chip>
        {s.preserve_icc && s.format === "avif" && <p className="mt-1.5 text-[11px] text-dim">{t("AVIF output can't carry ICC profiles; pixels are kept as-is.")}</p>}
      </div>

      <details className="group mt-3 border-t border-line pt-3" open>
        <summary className="cursor-pointer list-none font-mono text-[11px] uppercase tracking-[0.08em] text-dim hover:text-muted">
          <span className="inline-block transition-transform group-open:rotate-90">▸</span> {t("Detected in the selected image")}
        </summary>
        {!m ? (
          <p className="mt-2 text-[11px] text-dim">{t("Select an image to inspect its metadata.")}</p>
        ) : (
          <>
            <dl className="mt-2 grid grid-cols-[96px_1fr] gap-x-3 gap-y-1 text-[11.5px]">
              {rows.map(([k, v, warn]) => (
                <div key={k} className="contents">
                  <dt className="pt-px text-[11px] uppercase tracking-[0.1em] text-dim">{k}</dt>
                  <dd className={`num m-0 truncate ${v ? (warn ? "text-warn" : "text-text") : "text-dim"}`} title={v ?? undefined}>
                    {warn && v && <MapPin size={11} strokeWidth={1.5} className="mr-1 inline -translate-y-px" />}
                    {v ?? "—"}
                  </dd>
                </div>
              ))}
            </dl>
            {m.tags.length > 0 && (
              <details className="mt-3">
                <summary className="cursor-pointer font-mono text-[11px] uppercase tracking-[0.08em] text-dim hover:text-muted">
                  {t("All EXIF tags")} <span className="num">({m.tags.length})</span>
                </summary>
                <div className="mt-2 max-h-[220px] overflow-auto border border-line bg-bg p-2">
                  {m.tags.map(([k, v], i) => (
                    <div key={i} className="grid grid-cols-[130px_1fr] gap-2 font-mono text-[11px] leading-[1.6]">
                      <span className="truncate text-dim" title={k}>
                        {k}
                      </span>
                      <span className="truncate text-muted" title={v}>
                        {v}
                      </span>
                    </div>
                  ))}
                </div>
              </details>
            )}
          </>
        )}
      </details>
    </Section>
  );
}

// ------------------------------------------------------------------ naming

const TOKENS = ["{name}", "{ext}", "{w}", "{h}", "{q}", "{index}"] as const;

export function NamingPanel({
  config,
  onConfig,
  disabled,
  item,
  index,
  total,
}: {
  config: AppConfig;
  onConfig: (patch: Partial<AppConfig>) => void;
  disabled?: boolean;
  item: QueueItem | null;
  index: number;
  total: number;
}) {
  const input = useRef<HTMLInputElement>(null);
  const s = config.settings;
  const preview = useMemo(() => {
    const p = item?.probe;
    const [w, h] = p ? targetDimensions(...editedDimensions(p.width, p.height, item.edit), s.resize) : [1920, 1080];
    return previewFilename(config.template, item?.name ?? "IMG_2048.jpg", s.format, p?.format ?? "jpeg", w, h, s, index, Math.max(total, 1));
  }, [config.template, item, s, index, total]);

  const insert = (token: string) => {
    const el = input.current;
    const t = config.template;
    const at = el?.selectionStart ?? t.length;
    const end = el?.selectionEnd ?? at;
    onConfig({ template: t.slice(0, at) + token + t.slice(end) });
    requestAnimationFrame(() => {
      el?.focus();
      el?.setSelectionRange(at + token.length, at + token.length);
    });
  };

  return (
    <Section title={t("Output naming")}>
      <input
        ref={input}
        className="input"
        spellCheck={false}
        disabled={disabled}
        value={config.template}
        placeholder="{name}"
        onChange={(e) => onConfig({ template: e.target.value })}
        aria-label={t("Filename template")}
      />
      <div className="mt-2 flex flex-wrap gap-1">
        {TOKENS.map((t) => (
          <button key={t} className="btn h-6 min-h-6 px-2 font-mono text-[11px] normal-case tracking-normal" disabled={disabled} onClick={() => insert(t)}>
            {t}
          </button>
        ))}
      </div>
      <div className="mt-2.5 flex items-baseline gap-2 rounded-xs border border-line bg-bg px-2.5 py-1.5">
        <span className="field-label mb-0 flex-none">{t("Preview")}</span>
        <span className="num truncate text-[12px] text-accent" title={preview}>
          {preview}
        </span>
      </div>
      <Field label={t("If the file exists")}>
        <Segmented<Collision>
          label={t("Collision behavior")}
          full
          disabled={disabled}
          value={config.collision}
          options={[
            { value: "rename", label: t("Rename _1") },
            { value: "skip", label: t("Skip") },
            { value: "overwrite", label: t("Overwrite") },
          ]}
          onChange={(collision) => onConfig({ collision })}
        />
      </Field>
      <p className="mt-2 text-[11px] text-dim">{t("Sources are never overwritten, whatever the setting.")}</p>
    </Section>
  );
}

// ------------------------------------------------------------ watch folder

export function WatchPanel({ config, onConfig, status }: { config: AppConfig; onConfig: (patch: Partial<AppConfig>) => void; status: WatchStatus | null }) {
  const { enabled, dir } = config.watch;
  const pick = async () => {
    const picked = await open({ title: t("Watch folder"), directory: true, multiple: false, defaultPath: dir ?? undefined });
    if (typeof picked === "string") onConfig({ watch: { enabled: true, dir: picked } });
  };
  const copying = status?.copying ?? 0;
  const unreadable = status?.unreadable ?? [];
  return (
    <Section title={t("Watch folder")} note={enabled ? undefined : t("off")}>
      <Chip checked={enabled} onChange={(on) => (on && !dir ? pick() : onConfig({ watch: { enabled: on, dir } }))}>
        {t("Convert new pictures in a folder")}
      </Chip>
      {dir && (
        <button className="input mt-2 flex cursor-pointer items-center gap-2 text-left" onClick={pick} title={dir}>
          <FolderSearch size={13} strokeWidth={1.5} className="flex-none text-muted" />
          <span className="truncate" style={{ direction: "rtl" }}>
            <bdi>{dir}</bdi>
          </span>
        </button>
      )}
      {enabled && (
        <p className={`mt-1.5 text-[11px] ${status?.phase === "missing" ? "text-warn" : "text-ok"}`} role="status">
          {status?.phase === "missing"
            ? t("The folder can't be reached. Watching goes on when it is back.")
            : copying
              ? t("Watching. {n} still being copied.", { n: copying })
              : t("Watching.")}
        </p>
      )}
      {enabled && unreadable.length > 0 && <p className="mt-1 text-[11px] text-warn">{t("Can't be read: {files}", { files: unreadable.join(", ") })}</p>}
      <p className="mt-1.5 text-[11px] text-dim">{t("Uses the settings chosen here at that time. Pictures already in the folder are left alone.")}</p>
    </Section>
  );
}

// ----------------------------------------------------------- when finished

export function WhenDonePanel({ config, onConfig }: { config: AppConfig; onConfig: (patch: Partial<AppConfig>) => void }) {
  const want = config.when_done;
  const set = (patch: Partial<AppConfig["when_done"]>) => onConfig({ when_done: { ...want, ...patch } });
  return (
    <Section title={t("When finished")} note={want.sound || want.openFolder || want.sleep ? undefined : t("off")}>
      <div className="flex flex-col items-start gap-1">
        <Chip checked={want.sound} onChange={(sound) => set({ sound })}>
          {t("Play a sound")}
        </Chip>
        <Chip checked={want.openFolder} onChange={(openFolder) => set({ openFolder })}>
          {t("Open the output folder")}
        </Chip>
        <Chip checked={want.sleep} onChange={(sleep) => set({ sleep })} title={t("Only when every image went well, with 30 seconds to cancel")}>
          {t("Put the computer to sleep")}
        </Chip>
      </div>
      <p className="mt-1.5 text-[11px] text-dim">{t("After a batch started by hand, not for the watch folder.")}</p>
    </Section>
  );
}

// ---------------------------------------------------------------- language

interface LanguageProps {
  language: Language;
  onLanguage: (l: Language) => void;
  config: AppConfig;
  onConfig: (patch: Partial<AppConfig>) => void;
}

export function LanguagePanel({ language, onLanguage, config, onConfig }: LanguageProps) {
  return (
    <Section title={t("Language")}>
      <Segmented<Language>
        label={t("Language of the app")}
        full
        value={language}
        options={[
          { value: "auto", label: t("Automatic") },
          { value: "en", label: "English" },
          { value: "de", label: "Deutsch" },
        ]}
        onChange={onLanguage}
      />
      <div className="mt-2">
        <Chip checked={config.update_notice} onChange={(update_notice) => onConfig({ update_notice })} title={t("Asks GitHub once at each start. Nothing is installed.")}>
          {t("Tell me about new versions")}
        </Chip>
      </div>
    </Section>
  );
}
