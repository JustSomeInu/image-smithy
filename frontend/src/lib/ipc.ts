// Typed wrappers over Tauri IPC: one function per #[tauri::command].

import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  ApiError,
  BatchProgress,
  BatchSummary,
  Collision,
  DuplicateReport,
  Edit,
  EncodeSettings,
  Pasted,
  PreviewResult,
  PreviewSource,
  ProbeInfo,
  Sensitivity,
  WatchStatus,
} from "./types";
import { tm } from "./messages";

export const isTauri = () => "__TAURI_INTERNALS__" in window;

export function errorMessage(e: unknown): string {
  if (typeof e === "string") return e;
  if (e && typeof e === "object" && "message" in e) return String((e as ApiError).message);
  return String(e);
}

/** The same in the user's language, to be shown. */
export const shownError = (e: unknown) => tm(errorMessage(e));

/** Nothing to paste. */
export const isEmpty = (e: unknown) =>
  !!e && typeof e === "object" && (e as ApiError).code === "empty";

export const isCancelled = (e: unknown) =>
  !!e && typeof e === "object" && (e as ApiError).code === "cancelled";

export const isStale = (e: unknown) =>
  !!e && typeof e === "object" && (e as ApiError).code === "stale";

export const expandPaths = (paths: string[]) => invoke<string[]>("expand_paths", { paths });

export const pasteImages = (stamp: string) => invoke<Pasted>("paste_images", { stamp });

/** Copies the text in an image; resolves to the number of lines. */
export const copyText = (path: string, edit: Edit | undefined, download: boolean) => invoke<number>("copy_text", { path, edit, download });
export const onTextProgress = (cb: (percent: number) => void): Promise<UnlistenFn> => listen<number>("text://progress", (e) => cb(e.payload));

/** What reads the text has to be downloaded first. */
export const needsDownload = (e: unknown) =>
  !!e && typeof e === "object" && (e as ApiError).code === "download";

export const probeFiles = (items: { id: string; path: string }[]) =>
  invoke<number>("probe_files", { items });

export const previewSource = (path: string) => invoke<PreviewSource>("preview_source", { path });

export const previewEncode = (path: string, edit: Edit, settings: EncodeSettings, watermarkText: string | null, seq: number) =>
  invoke<PreviewResult>("preview_encode", { path, edit, settings, watermarkText, seq });

export const findDuplicates = (items: { id: string; path: string }[], sensitivity: Sensitivity, seq: number) =>
  invoke<DuplicateReport>("find_duplicates", { items, sensitivity, seq });
export const cancelDuplicates = (seq: number, forget: boolean) => invoke<void>("cancel_duplicates", { seq, forget });

export interface BatchRequest {
  items: { id: string; path: string; edit?: Edit; out_dir?: string }[];
  settings: EncodeSettings;
  /** The watermark's text drawn as a PNG data URL, when it is a text one. */
  watermark_text: string | null;
  output_dir: string | null;
  template: string;
  collision: Collision;
  keep_smaller_only: boolean;
}

export const startBatch = (request: BatchRequest) => invoke<BatchSummary>("start_batch", { request });
export const cancelBatch = () => invoke<boolean>("cancel_batch");
export const getConfig = () => invoke<Record<string, unknown>>("get_config");
export const putConfig = (config: unknown) => invoke<void>("put_config", { config });
/** Other apps that converted files can be sent to. */
export interface SendTarget {
  id: string;
  name: string;
}
export const sendTargets = (files: string[]) => invoke<SendTarget[]>("send_targets", { files });
export const sendTo = (target: string, files: string[]) => invoke<void>("send_to", { target, files });
export const openFolder = (path: string) => invoke<void>("open_folder", { path });
export const defaultOutDirName = () => invoke<string>("default_out_dir_name");

export const sleepNow = () => invoke<void>("sleep_now");
/** The text for "Copy error report"; `files` are paths the error may name. */
export const errorReport = (error: string, files: string[], context: Record<string, string>) => invoke<string>("error_report", { error, files, context });

/** Files opened with the app (file manager, command line) since the last call. */
export const takeOpened = () => invoke<string[]>("take_opened");
export const onOpened = (cb: () => void): Promise<UnlistenFn> => listen("app://opened", cb);

/** Watch a folder for new pictures, or none. */
export const watchFolder = (dir: string | null) => invoke<void>("watch_folder", { dir });
export const onWatchStatus = (cb: (s: WatchStatus) => void): Promise<UnlistenFn> => listen<WatchStatus>("watch://status", (e) => cb(e.payload));
export const onWatchFound = (cb: (paths: string[]) => void): Promise<UnlistenFn> => listen<string[]>("watch://found", (e) => cb(e.payload));

export type ProbeEvent = { results: (ProbeInfo & { id: string })[] };

export const onProbe = (cb: (e: ProbeEvent) => void): Promise<UnlistenFn> =>
  listen<ProbeEvent>("probe://result", (e) => cb(e.payload));

export const onBatchProgress = (cb: (e: BatchProgress) => void): Promise<UnlistenFn> =>
  listen<BatchProgress>("batch://progress", (e) => cb(e.payload));

export const onBatchDone = (cb: (e: BatchSummary) => void): Promise<UnlistenFn> =>
  listen<BatchSummary>("batch://done", (e) => cb(e.payload));

export type DuplicatesProgress = { seq: number; done: number; total: number };

export const onDuplicatesProgress = (cb: (e: DuplicatesProgress) => void): Promise<UnlistenFn> =>
  listen<DuplicatesProgress>("duplicates://progress", (e) => cb(e.payload));

export const newerVersion = () => invoke<string | null>("newer_version");
export const openDownloadPage = () => invoke<void>("open_download_page");
