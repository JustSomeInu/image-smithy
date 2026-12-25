// Defaults, quick presets, and frontend mirrors of the Rust naming / resize
// rules (used for the live filename preview only; Rust decides for real).

import type { Adjust, AppConfig, Codec, EncodeSettings, OutputFormat, ResizeSettings, UserPreset } from "./types";
import { NOTHING } from "./finish";
import { splitExt } from "./format";
import { msg } from "./i18n";

export const NO_ADJUST: Adjust = { auto: false, brightness: 0, contrast: 0, temperature: 0, tint: 0, sharpness: 0 };

/** Whether any slider is off its middle. */
export const hasSliders = (a: Adjust) => !!(a.brightness || a.contrast || a.temperature || a.tint || a.sharpness);

export const DEFAULT_SETTINGS: EncodeSettings = {
  format: "webp",
  quality: 80,
  lossless: false,
  target_kb: 0,
  avif_speed: 6,
  avif_ten_bit: false,
  jpeg_subsampling: "420",
  jpeg_progressive: true,
  png_level: 2,
  metadata: "strip_all",
  preserve_icc: true,
  reencode: true,
  resize: {
    mode: "original",
    max_edge: 1920,
    width: 0,
    height: 0,
    scale_pct: 100,
    filter: "lanczos3",
    allow_upscale: false,
  },
  watermark: {
    enabled: false,
    kind: "text",
    text: "",
    color: "white",
    logo_path: "",
    position: "bottom_right",
    size_pct: 25,
    opacity: 60,
    margin_pct: 3,
  },
  adjust: NO_ADJUST,
};

export const DEFAULT_CONFIG: AppConfig = {
  mode: "simple",
  preset: "web",
  user_presets: [],
  settings: DEFAULT_SETTINGS,
  output_dir: null,
  template: "{name}",
  collision: "rename",
  keep_smaller_only: true,
  update_notice: false,
  watch: { enabled: false, dir: null },
  when_done: NOTHING,
};

export interface Preset {
  id: string;
  label: string;
  apply: (s: EncodeSettings) => EncodeSettings;
}

const base = (s: EncodeSettings): EncodeSettings => ({ ...s, lossless: false, target_kb: 0, reencode: true });

export const PRESETS: Preset[] = [
  {
    id: "web",
    label: msg("Web Optimized (WebP 80)"),
    apply: (s) => ({ ...base(s), format: "webp", quality: 80, metadata: "strip_all" }),
  },
  {
    id: "max",
    label: msg("Maximum Compression (AVIF 65)"),
    apply: (s) => ({ ...base(s), format: "avif", quality: 65, avif_speed: 4, metadata: "strip_all" }),
  },
  {
    id: "social",
    label: msg("Social / Email 1080p (JPEG 82)"),
    apply: (s) => ({
      ...base(s),
      format: "jpeg",
      quality: 82,
      jpeg_subsampling: "420",
      jpeg_progressive: true,
      metadata: "strip_all",
      resize: { ...s.resize, mode: "max_edge", max_edge: 1920, allow_upscale: false },
    }),
  },
  {
    id: "png",
    label: msg("Lossless PNG Shrink"),
    apply: (s) => ({ ...base(s), format: "png", lossless: true, png_level: 4, resize: { ...s.resize, mode: "original" } }),
  },
  {
    id: "strip",
    label: msg("Remove Metadata Only"),
    apply: (s) => ({
      ...base(s),
      format: "original",
      reencode: false,
      metadata: "strip_all",
      resize: { ...s.resize, mode: "original" },
      // These would mean re-encoding every pixel.
      watermark: { ...s.watermark, enabled: false },
      adjust: NO_ADJUST,
    }),
  },
];

/** Saved presets are matched by name, ignoring case. */
export const findPresetByName = (presets: UserPreset[], name: string) =>
  presets.find((p) => p.name.toLowerCase() === name.trim().toLowerCase());

/** Add a preset, or replace the settings of the one with the same name. */
export function savePreset(presets: UserPreset[], name: string, settings: EncodeSettings): { presets: UserPreset[]; id: string } {
  const id = findPresetByName(presets, name)?.id ?? `user:${crypto.randomUUID()}`;
  const saved: UserPreset = { id, name: name.trim(), settings };
  const next = presets.some((p) => p.id === id) ? presets.map((p) => (p.id === id ? saved : p)) : [...presets, saved];
  return { presets: next.sort((a, b) => a.name.localeCompare(b.name)), id };
}

export const QUALITY_PICKS = [
  { label: msg("Web"), value: 75 },
  { label: msg("Balanced"), value: 82 },
  { label: msg("High"), value: 92 },
] as const;

export const MAX_EDGE_PICKS = [3840, 2560, 1920, 1280] as const;

/** Those marked `advanced` show in Simple only while chosen. */
export const FORMATS: { value: OutputFormat; label: string; advanced?: boolean }[] = [
  { value: "webp", label: "WebP" },
  { value: "avif", label: "AVIF" },
  { value: "jpeg", label: "JPEG" },
  { value: "png", label: "PNG" },
  { value: "jxl", label: "JXL", advanced: true },
  { value: "original", label: msg("Original") },
];

export const CODEC_EXT: Record<Codec, string> = {
  webp: "webp",
  avif: "avif",
  jpeg: "jpg",
  png: "png",
  gif: "gif",
  bmp: "bmp",
  tiff: "tiff",
  ico: "ico",
  dng: "dng",
  heic: "heic",
  jxl: "jxl",
};

/** Mirror of `pipeline::target_dimensions`. */
export function targetDimensions(w: number, h: number, r: ResizeSettings): [number, number] {
  if (!w || !h) return [w, h];
  let scale = 1;
  switch (r.mode) {
    case "max_edge":
      scale = r.max_edge / Math.max(w, h);
      break;
    case "scale":
      scale = r.scale_pct / 100;
      break;
    case "exact":
      if (r.width && r.height) scale = Math.min(r.width / w, r.height / h);
      else if (r.width) scale = r.width / w;
      else if (r.height) scale = r.height / h;
      break;
  }
  if (!r.allow_upscale) scale = Math.min(scale, 1);
  if (Math.abs(scale - 1) < 1e-9) return [w, h];
  return [Math.max(1, Math.round(w * scale)), Math.max(1, Math.round(h * scale))];
}

/** Mirror of `pipeline::render_template` plus the output extension. */
export function previewFilename(
  template: string,
  sourceName: string,
  format: OutputFormat,
  codec: Codec | null,
  w: number,
  h: number,
  s: EncodeSettings,
  index = 1,
  total = 1,
): string {
  const [stem, ext] = splitExt(sourceName);
  const t = template.trim() ? template : "{name}";
  const q = s.lossless ? "lossless" : String(s.quality);
  let out = t
    .split("{name}").join(stem)
    .split("{ext}").join(ext)
    .split("{w}").join(String(w))
    .split("{h}").join(String(h))
    .split("{q}").join(q)
    .split("{index}").join(String(index).padStart(String(total).length, "0"));
  out = out.replace(/[/\\:*?"<>|\u0000-\u001f]/g, "_").trim().replace(/^\.+|\.+$/g, "");
  if (!out) out = "image";
  // DNG and HEIC are read-only: their "original" output is JPEG (mirrors encoder::resolve_codec).
  const outExt =
    format !== "original" ? CODEC_EXT[format as Codec] : codec === "dng" || codec === "heic" ? "jpg" : ext || (codec ? CODEC_EXT[codec] : "img");
  return `${out}.${outExt}`;
}

/** Stored settings over the defaults, so settings saved by older versions still load. */
function mergeSettings(stored: unknown): EncodeSettings {
  const s = (stored && typeof stored === "object" ? stored : {}) as Partial<EncodeSettings>;
  return {
    ...DEFAULT_SETTINGS,
    ...s,
    resize: { ...DEFAULT_SETTINGS.resize, ...(s.resize ?? {}) },
    watermark: { ...DEFAULT_SETTINGS.watermark, ...(s.watermark ?? {}) },
    adjust: { ...NO_ADJUST, ...(s.adjust ?? {}) },
  };
}

/** Load a stored config over the defaults, field by field. */
export function mergeConfig(stored: Record<string, unknown>): AppConfig {
  const c = { ...DEFAULT_CONFIG };
  if (stored.mode === "simple" || stored.mode === "advanced") c.mode = stored.mode;
  if (typeof stored.preset === "string") c.preset = stored.preset;
  if (typeof stored.output_dir === "string" && stored.output_dir) c.output_dir = stored.output_dir;
  if (typeof stored.template === "string") c.template = stored.template;
  if (stored.collision === "rename" || stored.collision === "skip" || stored.collision === "overwrite") c.collision = stored.collision;
  if (typeof stored.update_notice === "boolean") c.update_notice = stored.update_notice;
  if (typeof stored.keep_smaller_only === "boolean") c.keep_smaller_only = stored.keep_smaller_only;
  const watch = stored.watch as Partial<AppConfig["watch"]> | undefined;
  if (watch && typeof watch.dir === "string" && watch.dir) c.watch = { dir: watch.dir, enabled: watch.enabled === true };
  const w = stored.when_done as Partial<AppConfig["when_done"]> | undefined;
  if (w) c.when_done = { sound: w.sound === true, openFolder: w.openFolder === true, sleep: w.sleep === true };
  if (stored.settings && typeof stored.settings === "object") c.settings = mergeSettings(stored.settings);
  if (Array.isArray(stored.user_presets)) {
    c.user_presets = stored.user_presets
      .filter((p) => p && typeof p.id === "string" && typeof p.name === "string")
      .map((p) => ({ id: p.id, name: p.name, settings: mergeSettings(p.settings) }));
  }
  return c;
}
