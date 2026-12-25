// Per-image hide / straighten / crop / rotate / mirror. An edit is stored against the
// upright, unrotated image (hide, then straighten, then crop, then rotate clockwise, then
// mirror), which is what `imaging/edit.rs` applies; "view" coordinates are what
// the user sees. Where a function takes `w`×`h` of a crop, that is the size after
// straightening (`straightSize`).

import type { Crop, Edit, HiddenArea } from "./types";
import { formatNumber } from "./format";
import { msg, t, tn } from "./i18n";

export const NO_EDIT: Edit = { crop: null, rotate: 0, flip: false };

/** A rectangle in whole pixels. */
export interface Rect {
  x: number;
  y: number;
  w: number;
  h: number;
}

export const isEdited = (e: Edit | undefined): boolean => !!e && (e.crop != null || !!e.straighten || !!e.hide?.length || e.rotate !== 0 || e.flip || e.adjust != null);

const clamp = (v: number, lo: number, hi: number) => Math.max(lo, Math.min(hi, v));
const swapsSides = (e: Edit) => e.rotate === 90 || e.rotate === 270;
const angle = (deg: number) => (((deg % 360) + 360) % 360) as Edit["rotate"];

export const MAX_STRAIGHTEN = 15;

/** Size of a `w`×`h` image once straightened: the largest area of its shape without empty corners. Mirror of `straighten::size`. */
export function straightSize(w: number, h: number, e: Edit): [number, number] {
  if (!e.straighten) return [w, h];
  const angle = (Math.abs(e.straighten) * Math.PI) / 180;
  const [sin, cos] = [Math.sin(angle), Math.cos(angle)];
  const k = Math.min(w / (w * cos + h * sin), h / (w * sin + h * cos));
  return [Math.max(1, Math.floor(w * k)), Math.max(1, Math.floor(h * k))];
}

/** The angle as it is seen: a mirrored image leans the other way. */
export const viewAngle = (e: Edit): number => (e.straighten ? (e.flip ? -e.straighten : e.straighten) : 0);

/** Straighten what is shown to `degrees` clockwise; 0 removes it. */
export function straightenTo(e: Edit, degrees: number): Edit {
  const { straighten: _, ...rest } = e;
  const angle = Math.round(clamp(degrees, -MAX_STRAIGHTEN, MAX_STRAIGHTEN) * 10) / 10;
  return angle ? { ...rest, straighten: e.flip ? -angle : angle } : rest;
}

/** The kept area of a `w`×`h` image. Mirror of `Edit::crop_pixels`. */
export function cropPixels(e: Edit, w: number, h: number): Rect {
  if (!e.crop) return { x: 0, y: 0, w, h };
  const span = (start: number, len: number, full: number) => {
    const l = clamp(Math.round(len * full), 1, Math.max(1, full));
    return [clamp(Math.round(start * full), 0, full - l), l];
  };
  const [x, cw] = span(e.crop.x, e.crop.w, w);
  const [y, ch] = span(e.crop.y, e.crop.h, h);
  return { x, y, w: cw, h: ch };
}

/** Size of a `w`×`h` image once edited (before any resize). */
export function editedDimensions(w: number, h: number, e: Edit = NO_EDIT): [number, number] {
  const c = cropPixels(e, ...straightSize(w, h, e));
  return swapsSides(e) ? [c.h, c.w] : [c.w, c.h];
}

/** `r` as a crop, or `null` when it keeps the whole image. */
const toCrop = (r: Rect, w: number, h: number): Crop | null =>
  r.w >= w && r.h >= h ? null : { x: r.x / w, y: r.y / h, w: r.w / w, h: r.h / h };

/** A rectangle of the `w`×`h` straightened image as it lies in the turned view. */
export function toView(r: Rect, w: number, h: number, e: Edit): Rect {
  let v: Rect = r;
  if (e.rotate === 90) v = { x: h - r.y - r.h, y: r.x, w: r.h, h: r.w };
  else if (e.rotate === 180) v = { x: w - r.x - r.w, y: h - r.y - r.h, w: r.w, h: r.h };
  else if (e.rotate === 270) v = { x: r.y, y: w - r.x - r.w, w: r.h, h: r.w };
  return e.flip ? { ...v, x: (swapsSides(e) ? h : w) - v.x - v.w } : v;
}

/** Inverse of `toView`. */
export function fromView(v: Rect, w: number, h: number, e: Edit): Rect {
  const r = e.flip ? { ...v, x: (swapsSides(e) ? h : w) - v.x - v.w } : v;
  if (e.rotate === 90) return { x: r.y, y: h - r.x - r.w, w: r.h, h: r.w };
  if (e.rotate === 180) return { x: w - r.x - r.w, y: h - r.y - r.h, w: r.w, h: r.h };
  if (e.rotate === 270) return { x: w - r.y - r.h, y: r.x, w: r.h, h: r.w };
  return r;
}

/** Replace the crop with the view rectangle `v`. */
export const withViewCrop = (e: Edit, v: Rect, w: number, h: number): Edit => ({ ...e, crop: toCrop(fromView(v, w, h, e), w, h) });

/** Turn what is shown by 90° (clockwise, or counter-clockwise). */
export const turn = (e: Edit, clockwise: boolean): Edit => ({ ...e, rotate: angle(e.rotate + (clockwise !== e.flip ? 90 : -90)) });

/** Mirror what is shown left to right, or top to bottom. */
export const mirror = (e: Edit, vertical: boolean): Edit => ({ ...e, flip: !e.flip, rotate: angle(e.rotate + (vertical ? 180 : 0)) });

type Matrix = [number, number, number, number, number, number];

/** From pixels of the whole `srcW`×`srcH` image to the kept area as shown: x' = a·x + c·y + tx, y' = b·x + d·y + ty. */
function viewMatrix(e: Edit, srcW: number, srcH: number): Matrix {
  const [w, h] = straightSize(srcW, srcH, e);
  let [a, b, c, d, x, y] = [1, 0, 0, 1, 0, 0];
  if (e.rotate === 90) [a, b, c, d, x, y] = [0, 1, -1, 0, h, 0];
  else if (e.rotate === 180) [a, b, c, d, x, y] = [-1, 0, 0, -1, w, h];
  else if (e.rotate === 270) [a, b, c, d, x, y] = [0, -1, 1, 0, 0, w];
  if (e.flip) [a, c, x] = [-a, -c, (swapsSides(e) ? h : w) - x];
  const kept = toView(cropPixels(e, w, h), w, h, e);
  [x, y] = [x - kept.x, y - kept.y];
  if (e.straighten) {
    // First turned around the centre, which stays the centre.
    const angle = (e.straighten * Math.PI) / 180;
    const [sin, cos] = [Math.sin(angle), Math.cos(angle)];
    const dx = w / 2 - (srcW / 2) * cos + (srcH / 2) * sin;
    const dy = h / 2 - (srcW / 2) * sin - (srcH / 2) * cos;
    [x, y] = [x + a * dx + c * dy, y + b * dx + d * dy];
    [a, b, c, d] = [a * cos + c * sin, b * cos + d * sin, c * cos - a * sin, d * cos - b * sin];
  }
  return [a, b, c, d, x, y];
}

/** CSS transform (origin 0 0) placing the whole `srcW`×`srcH` image, drawn at `scale`, so the kept area starts at 0,0. */
export function viewTransform(e: Edit, srcW: number, srcH: number, scale: number): string {
  const [a, b, c, d, x, y] = viewMatrix(e, srcW, srcH);
  const n = (v: number) => (Number.isInteger(v) ? v : v.toFixed(6));
  return `matrix(${n(a)}, ${n(b)}, ${n(c)}, ${n(d)}, ${n(x * scale)}, ${n(y * scale)})`;
}

// ------------------------------------------------------------ hidden areas

/** A hidden area as shown: its centre and sides in pixels of the kept area, turned clockwise by `angle` degrees. */
export interface ShownArea {
  x: number;
  y: number;
  w: number;
  h: number;
  angle: number;
}

/** Where a hidden area lies on what is shown of a `srcW`×`srcH` image. */
export function areaToView(area: HiddenArea, srcW: number, srcH: number, e: Edit): ShownArea {
  const [a, b, c, d, tx, ty] = viewMatrix(e, srcW, srcH);
  const [px, py] = [area.cx * srcW, area.cy * srcH];
  const [w, h] = [area.w * srcW, area.h * srcH];
  const angle = area.angle + (e.straighten ?? 0);
  return { x: a * px + c * py + tx, y: b * px + d * py + ty, w: swapsSides(e) ? h : w, h: swapsSides(e) ? w : h, angle: (e.flip ? -angle : angle) || 0 };
}

/** Inverse of `areaToView`. */
export function areaFromView(v: ShownArea, srcW: number, srcH: number, e: Edit): Omit<HiddenArea, "style"> {
  const [a, b, c, d, tx, ty] = viewMatrix(e, srcW, srcH);
  const det = a * d - b * c;
  const [x, y] = [v.x - tx, v.y - ty];
  const [w, h] = swapsSides(e) ? [v.h, v.w] : [v.w, v.h];
  return { cx: (d * x - c * y) / det / srcW, cy: (a * y - b * x) / det / srcH, w: w / srcW, h: h / srcH, angle: (e.flip ? -v.angle : v.angle) - (e.straighten ?? 0) || 0 };
}

/** The area between two points of a `w`×`h` view, or `null` when it is too small to be meant. */
export function drawnArea([x0, y0]: [number, number], [x1, y1]: [number, number], w: number, h: number, least = 4): ShownArea | null {
  const [l, r] = [clamp(Math.min(x0, x1), 0, w), clamp(Math.max(x0, x1), 0, w)];
  const [o, u] = [clamp(Math.min(y0, y1), 0, h), clamp(Math.max(y0, y1), 0, h)];
  return r - l < least || u - o < least ? null : { x: (l + r) / 2, y: (o + u) / 2, w: r - l, h: u - o, angle: 0 };
}

/** `v` moved, or with the corner at `sx`,`sy` (-1 or 1) dragged by `dx`,`dy` while the opposite one stays. */
export function dragArea(v: ShownArea, corner: [number, number] | null, dx: number, dy: number, w: number, h: number): ShownArea {
  if (!corner) return { ...v, x: clamp(v.x + dx, 0, w), y: clamp(v.y + dy, 0, h) };
  const [sx, sy] = corner;
  const [sin, cos] = [Math.sin((v.angle * Math.PI) / 180), Math.cos((v.angle * Math.PI) / 180)];
  const nw = Math.max(4, v.w + sx * (dx * cos + dy * sin));
  const nh = Math.max(4, v.h + sy * (dy * cos - dx * sin));
  const [mx, my] = [(sx * (nw - v.w)) / 2, (sy * (nh - v.h)) / 2];
  return { ...v, w: nw, h: nh, x: v.x + mx * cos - my * sin, y: v.y + mx * sin + my * cos };
}

// ---------------------------------------------------------------- cropping

export type RatioKey = "free" | "original" | "1:1" | "4:3" | "3:2" | "16:9";

export const RATIOS: { key: RatioKey; label: string; value: number | null }[] = [
  { key: "free", label: msg("Free"), value: null },
  { key: "original", label: msg("Orig"), value: null },
  { key: "1:1", label: "1:1", value: 1 },
  { key: "4:3", label: "4:3", value: 4 / 3 },
  { key: "3:2", label: "3:2", value: 3 / 2 },
  { key: "16:9", label: "16:9", value: 16 / 9 },
];

/** Width ÷ height wanted for a `w`×`h` view, or `null` when free. `tall` turns the ratio on its side. */
export function ratioValue(key: RatioKey, tall: boolean, w: number, h: number): number | null {
  const v = key === "original" ? w / h : RATIOS.find((r) => r.key === key)?.value ?? null;
  return v != null && tall ? 1 / v : v;
}

/** The fixed ratio an existing crop was made with, as far as its size tells. */
export function guessRatio(r: Rect): { key: RatioKey; tall: boolean } {
  const tall = r.h > r.w;
  const [long, short] = tall ? [r.h, r.w] : [r.w, r.h];
  const hit = RATIOS.find((o) => o.value != null && Math.abs(short - long / o.value) <= 0.51);
  return { key: hit?.key ?? "free", tall: hit != null && hit.value !== 1 && tall };
}

/** The largest `ratio` area of a `w`×`h` view, as close as possible to being centred on `cx`,`cy`. */
export function fitRatio(ratio: number, w: number, h: number, cx = w / 2, cy = h / 2): Rect {
  const wide = w / h > ratio;
  const cw = wide ? clamp(Math.round(h * ratio), 1, w) : w;
  const ch = wide ? h : clamp(Math.round(w / ratio), 1, h);
  return { x: clamp(Math.round(cx - cw / 2), 0, w - cw), y: clamp(Math.round(cy - ch / 2), 0, h - ch), w: cw, h: ch };
}

/** `size` given one typed side; the other follows the ratio. The area keeps its centre. */
export function resizeCrop(r: Rect, side: "w" | "h", px: number, ratio: number | null, w: number, h: number): Rect {
  let cw = side === "w" ? px : ratio ? px * ratio : r.w;
  let ch = side === "h" ? px : ratio ? px / ratio : r.h;
  const shrink = ratio ? Math.min(1, w / cw, h / ch) : 1;
  cw = clamp(Math.round(cw * shrink), 1, w);
  ch = clamp(Math.round(ch * shrink), 1, h);
  return { x: clamp(Math.round(r.x + (r.w - cw) / 2), 0, w - cw), y: clamp(Math.round(r.y + (r.h - ch) / 2), 0, h - ch), w: cw, h: ch };
}

export type Handle = "move" | "n" | "s" | "e" | "w" | "ne" | "nw" | "se" | "sw";

const MIN_SIDE = 8;

/** `r` after dragging `handle` by `dx`,`dy` pixels inside a `w`×`h` view. */
export function dragCrop(r: Rect, handle: Handle, dx: number, dy: number, ratio: number | null, w: number, h: number): Rect {
  if (handle === "move") {
    return { ...r, x: clamp(Math.round(r.x + dx), 0, w - r.w), y: clamp(Math.round(r.y + dy), 0, h - r.h) };
  }
  // -1: the left / top side moves, 1: the right / bottom one, 0: neither.
  const sx = handle.includes("e") ? 1 : handle.includes("w") ? -1 : 0;
  const sy = handle.includes("s") ? 1 : handle.includes("n") ? -1 : 0;
  const right = r.x + r.w;
  const bottom = r.y + r.h;
  // Room to grow: from the fixed side, or around the centre for the side a ratio drags along.
  const roomW = sx > 0 ? w - r.x : sx < 0 ? right : ratio ? 2 * Math.min(r.x + r.w / 2, w - r.x - r.w / 2) : r.w;
  const roomH = sy > 0 ? h - r.y : sy < 0 ? bottom : ratio ? 2 * Math.min(r.y + r.h / 2, h - r.y - r.h / 2) : r.h;
  let cw = r.w + sx * dx;
  let ch = r.h + sy * dy;
  if (ratio) {
    cw = sx && sy ? Math.max(cw, ch * ratio) : sx ? cw : ch * ratio;
    cw = clamp(cw, Math.min(Math.max(MIN_SIDE, MIN_SIDE * ratio), roomW, roomH * ratio), Math.min(roomW, roomH * ratio));
    ch = cw / ratio;
  }
  cw = clamp(Math.round(cw), Math.min(MIN_SIDE, roomW), Math.max(1, Math.floor(roomW)));
  ch = clamp(Math.round(ratio ? cw / ratio : ch), Math.min(MIN_SIDE, roomH), Math.max(1, Math.floor(roomH)));
  const x = sx > 0 ? r.x : sx < 0 ? right - cw : Math.round(r.x + (r.w - cw) / 2);
  const y = sy > 0 ? r.y : sy < 0 ? bottom - ch : Math.round(r.y + (r.h - ch) / 2);
  return { x: clamp(x, 0, w - cw), y: clamp(y, 0, h - ch), w: cw, h: ch };
}

// ------------------------------------------------------- copying & describing

export interface CopyParts {
  crop: boolean;
  /** Quarter turns, flips and straightening. */
  rotation: boolean;
  /** The image's own brightness, colour and sharpness, or that it has none. */
  adjust: boolean;
  /** Hidden areas, added to those of the other image. */
  hide?: boolean;
}

/** An edited image of `width`×`height` upright pixels. */
export interface Edited {
  edit: Edit;
  width: number;
  height: number;
}

/**
 * `to`'s edit with parts of `from`'s copied in. Images of the same shape get
 * the same area; others the largest area of the same ratio, around the same spot.
 */
export function copyEdit(from: Edited, to: Edited, parts: CopyParts): Edit {
  let next: Edit = { ...to.edit };
  if (parts.rotation) next = straightenTo({ ...next, rotate: from.edit.rotate, flip: from.edit.flip }, viewAngle(from.edit));
  if (parts.adjust) next.adjust = from.edit.adjust;
  if (parts.hide && from.edit.hide?.length) {
    const own = next.hide ?? [];
    next.hide = [...own, ...from.edit.hide.filter((a) => !own.some((o) => JSON.stringify(o) === JSON.stringify(a)))];
  }
  if (!parts.crop) return next;
  if (!from.edit.crop) return { ...next, crop: null };
  const [fw, fh] = editedDimensions(from.width, from.height, { ...from.edit, crop: null });
  const [tw, th] = editedDimensions(to.width, to.height, { ...next, crop: null });
  const [fromW, fromH] = straightSize(from.width, from.height, from.edit);
  const [toW, toH] = straightSize(to.width, to.height, next);
  const v = toView(cropPixels(from.edit, fromW, fromH), fromW, fromH, from.edit);
  const sameShape = Math.abs((tw * fh) / (th * fw) - 1) < 0.005;
  const area = sameShape
    ? cropPixels({ ...NO_EDIT, crop: { x: v.x / fw, y: v.y / fh, w: v.w / fw, h: v.h / fh } }, tw, th)
    : fitRatio(v.w / v.h, tw, th, ((v.x + v.w / 2) / fw) * tw, ((v.y + v.h / 2) / fh) * th);
  return withViewCrop(next, area, toW, toH);
}

/** "Cropped to 1200×1200, rotated 90° right, mirrored" */
export function describeEdit(e: Edit, w: number, h: number): string {
  const parts: string[] = [];
  if (e.crop) parts.push(t("cropped to {size}", { size: editedDimensions(w, h, e).join("×") }));
  if (e.straighten) parts.push(t("straightened by {angle}°", { angle: formatNumber(viewAngle(e), 1) }));
  if (e.rotate === 180 && e.flip) parts.push(t("flipped top to bottom"));
  else {
    if (e.rotate) parts.push(e.rotate === 180 ? t("rotated 180°") : e.rotate === 90 ? t("rotated 90° right") : t("rotated 90° left"));
    if (e.flip) parts.push(t("mirrored"));
  }
  if (e.hide?.length) parts.push(tn(e.hide.length, "1 area hidden", "{n} areas hidden"));
  if (e.adjust) parts.push(t("own colors"));
  const text = parts.join(", ");
  return text ? text[0].toUpperCase() + text.slice(1) : "";
}
