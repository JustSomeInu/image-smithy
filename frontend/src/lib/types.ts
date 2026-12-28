// IPC payloads. Field names mirror the Rust structs (snake_case) exactly.

export type Mode = "simple" | "advanced";
export type OutputFormat = "webp" | "avif" | "jpeg" | "png" | "jxl" | "original";
export type Codec = "webp" | "avif" | "jpeg" | "png" | "gif" | "bmp" | "tiff" | "ico" | "dng" | "heic" | "jxl";
export type Subsampling = "444" | "422" | "420";
export type ResampleFilter = "lanczos3" | "catmullrom" | "triangle" | "nearest";
export type ResizeMode = "original" | "max_edge" | "exact" | "scale";
export type MetadataPolicy = "strip_all" | "strip_gps" | "keep";
export type Collision = "rename" | "skip" | "overwrite";

export interface ResizeSettings {
  mode: ResizeMode;
  max_edge: number;
  width: number;
  height: number;
  scale_pct: number;
  filter: ResampleFilter;
  allow_upscale: boolean;
}

export type WatermarkPosition =
  | "top_left"
  | "top"
  | "top_right"
  | "left"
  | "center"
  | "right"
  | "bottom_left"
  | "bottom"
  | "bottom_right";

export interface WatermarkSettings {
  enabled: boolean;
  kind: "text" | "logo";
  text: string;
  color: "white" | "black";
  /** A PNG file. */
  logo_path: string;
  position: WatermarkPosition;
  /** Width of the mark in percent of the image's width. */
  size_pct: number;
  /** 1–100. */
  opacity: number;
  /** Distance from the edges in percent of the image's shorter side. */
  margin_pct: number;
}

/** Sliders from -100 to 100, sharpness from 0; all zero and `auto` off changes nothing. */
export interface Adjust {
  /** Find a careful correction for each image; the sliders come on top. */
  auto: boolean;
  brightness: number;
  contrast: number;
  /** Negative is colder, positive warmer. */
  temperature: number;
  /** Negative is greener, positive more magenta. */
  tint: number;
  sharpness: number;
}

export interface EncodeSettings {
  format: OutputFormat;
  quality: number;
  lossless: boolean;
  /** Largest output wanted in KB (1024 bytes); 0 = no limit. */
  target_kb: number;
  avif_speed: number;
  avif_ten_bit: boolean;
  jpeg_subsampling: Subsampling;
  jpeg_progressive: boolean;
  png_level: number;
  metadata: MetadataPolicy;
  preserve_icc: boolean;
  reencode: boolean;
  resize: ResizeSettings;
  watermark: WatermarkSettings;
  /** For every image without adjustments of its own (`Edit.adjust`). */
  adjust: Adjust;
}

/** A crop in fractions (0–1) of the upright, straightened, unrotated image. */
export interface Crop {
  x: number;
  y: number;
  w: number;
  h: number;
}

export type HideStyle = "pixelate" | "blur" | "black";

/** A box hidden for good, on the upright image as it is in its file. */
export interface HiddenArea {
  /** The centre and the length of the sides, as fractions of the image's width and height. */
  cx: number;
  cy: number;
  w: number;
  h: number;
  /** Clockwise turn in degrees, for boxes drawn on a straightened image. */
  angle: number;
  style: HideStyle;
}

/** One image's own edits: hide, straighten, crop, then rotate clockwise, then mirror left to right. */
export interface Edit {
  hide?: HiddenArea[];
  /** Degrees clockwise in tenths, within ±15; absent for none. */
  straighten?: number;
  crop: Crop | null;
  rotate: 0 | 90 | 180 | 270;
  flip: boolean;
  /** Used for this image instead of the batch's adjustments. */
  adjust?: Adjust;
}

export interface MetadataInfo {
  has_exif: boolean;
  has_gps: boolean;
  has_xmp: boolean;
  has_icc: boolean;
  icc_name: string | null;
  orientation: number;
  camera: string | null;
  lens: string | null;
  software: string | null;
  taken_at: string | null;
  gps: [number, number] | null;
  tags: [string, string][];
}

export interface ProbeInfo {
  path: string;
  format: Codec | null;
  width: number;
  height: number;
  bytes: number;
  has_alpha: boolean;
  metadata: MetadataInfo;
  thumb: string | null;
  error: string | null;
}

export type ItemStatus =
  | "probing"
  | "ready"
  | "invalid"
  | "queued"
  | "processing"
  | "done"
  | "kept"
  | "skipped"
  | "failed"
  | "cancelled";

export interface QueueItem {
  id: string;
  path: string;
  name: string;
  status: ItemStatus;
  /** Position in the order files were added (assigned by the queue reducer). */
  added?: number;
  probe?: ProbeInfo;
  /** Where a pasted picture is converted to when no output folder is chosen. */
  outDir?: string;
  /** Crop, rotation, own adjustments; absent when the image is not edited. */
  edit?: Edit;
  outPath?: string;
  outBytes?: number;
  outWidth?: number;
  outHeight?: number;
  ms?: number;
  message?: string;
  /** Written, but larger than the target file size. */
  overTarget?: boolean;
}

export type SortKey = "name" | "pixels" | "privacy" | "bytes";

export interface QueueSort {
  key: SortKey;
  desc: boolean;
}

export interface ItemUpdate {
  id: string;
  status: "processing" | "done" | "kept" | "skipped" | "failed" | "cancelled";
  out_path?: string;
  out_bytes?: number;
  out_width?: number;
  out_height?: number;
  ms?: number;
  message?: string;
  over_target: boolean;
}

export interface BatchProgress {
  updates: ItemUpdate[];
  finished: number;
  total: number;
  input_bytes: number;
  output_bytes: number;
}

export interface BatchSummary {
  total: number;
  done: number;
  kept: number;
  skipped: number;
  failed: number;
  cancelled: number;
  over_target: number;
  input_bytes: number;
  output_bytes: number;
  ms: number;
}

export interface PreviewSource {
  before: string;
  width: number;
  height: number;
  bytes: number;
}

export interface PreviewResult {
  after: string;
  codec: Codec;
  bytes: number;
  input_bytes: number;
  width: number;
  height: number;
  ms: number;
  /** Quality picked to fit the target file size, when one applied. */
  quality: number | null;
  over_target: boolean;
}

/** What the clipboard held: copied files, or one picture saved as a working copy. */
export interface Pasted {
  paths: string[];
  out_dir: string | null;
}

export type Sensitivity = "strict" | "normal" | "loose";

export interface DuplicateGroup {
  reason: "most_pixels" | "better_format" | "less_compressed" | "equal";
  /** The one suggested to keep comes first. */
  images: { id: string; thumb: string }[];
}

export interface DuplicateReport {
  groups: DuplicateGroup[];
  compared: number;
  plain: number;
  unreadable: number;
}

export interface ApiError {
  message: string;
  code?: string;
}

/** A named copy of the encoder settings saved by the user. */
export interface UserPreset {
  id: string;
  name: string;
  settings: EncodeSettings;
}

export interface WatchConfig {
  enabled: boolean;
  dir: string | null;
}

export interface WatchStatus {
  phase: "off" | "starting" | "watching" | "missing";
  /** Pictures that are still being copied. */
  copying: number;
  unreadable: string[];
}

/** What happens when a batch ends. */
export interface WhenDone {
  sound: boolean;
  openFolder: boolean;
  sleep: boolean;
}

/** Everything persisted to config.json, but for the language, which i18n.ts keeps too. */
export interface AppConfig {
  mode: Mode;
  preset: string;
  user_presets: UserPreset[];
  settings: EncodeSettings;
  output_dir: string | null;
  template: string;
  collision: Collision;
  keep_smaller_only: boolean;
  watch: WatchConfig;
  when_done: WhenDone;
  /** Ask GitHub at the start whether there is a newer version. */
  update_notice: boolean;
}
