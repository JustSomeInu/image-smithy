// Number formatting for the monospace tabular readouts.

import { language } from "./i18n";

/** A number as it is written in the user's language. */
export const formatNumber = (n: number, digits = 0, grouping = false) =>
  n.toLocaleString(language(), { minimumFractionDigits: digits, maximumFractionDigits: digits, useGrouping: grouping });

/** A count with thousands separators. */
export const formatCount = (n: number) => formatNumber(n, 0, true);

const UNITS = ["B", "KB", "MB", "GB", "TB"];

export function formatBytes(n: number | undefined | null): string {
  if (n == null || !Number.isFinite(n)) return "—";
  let v = n;
  let u = 0;
  while (v >= 1000 && u < UNITS.length - 1) {
    v /= 1024;
    u++;
  }
  const digits = u === 0 ? 0 : v >= 100 ? 0 : v >= 10 ? 1 : 2;
  return `${formatNumber(v, digits)} ${UNITS[u]}`;
}

/** Signed size change, e.g. "-91.4%" or "+3.2%". */
export function formatDelta(from: number | undefined, to: number | undefined): string {
  if (!from || to == null) return "";
  const pct = ((to - from) / from) * 100;
  const sign = pct > 0 ? "+" : pct < 0 ? "-" : "±";
  return `${sign}${formatNumber(Math.abs(pct), 1)}%`;
}

export const formatDims = (w?: number, h?: number) => (w && h ? `${w}×${h}` : "—");

export function formatMs(ms: number | undefined): string {
  if (ms == null) return "—";
  if (ms < 1000) return `${Math.round(ms)} ms`;
  return `${formatNumber(ms / 1000, ms < 10000 ? 2 : 1)} s`;
}

/** Local date and time for a file name, e.g. "2026-12-23_14-03-22". */
export function fileStamp(d: Date): string {
  const two = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())}_${two(d.getHours())}-${two(d.getMinutes())}-${two(d.getSeconds())}`;
}

export function formatCoord([lat, lon]: [number, number]): string {
  const east = language() === "de" ? "O" : "E";
  return `${formatNumber(Math.abs(lat), 5)}°${lat >= 0 ? "N" : "S"} ${formatNumber(Math.abs(lon), 5)}°${lon >= 0 ? east : "W"}`;
}

/** An EXIF date ("2026:08:11 14:02:11") the way the user writes dates; anything else stays. */
export function formatTaken(text: string): string {
  const m = /^(\d{4})[:-](\d\d)[:-](\d\d)(.*)$/.exec(text);
  if (!m) return text;
  return language() === "de" ? `${m[3]}.${m[2]}.${m[1]}${m[4]}` : `${m[1]}-${m[2]}-${m[3]}${m[4]}`;
}

export function basename(path: string): string {
  const i = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  return i >= 0 ? path.slice(i + 1) : path;
}

export function dirname(path: string): string {
  const i = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  return i > 0 ? path.slice(0, i) : path;
}

export function joinPath(dir: string, name: string): string {
  const sep = dir.includes("\\") && !dir.includes("/") ? "\\" : "/";
  return dir.endsWith(sep) ? dir + name : dir + sep + name;
}

export function splitExt(name: string): [string, string] {
  const i = name.lastIndexOf(".");
  return i > 0 ? [name.slice(0, i), name.slice(i + 1).toLowerCase()] : [name, ""];
}
