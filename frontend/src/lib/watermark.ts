// The watermark's text is drawn here, where the bundled font and the system's
// fallback fonts and text shaping are; Rust scales and blends the picture.

import type { EncodeSettings, WatermarkSettings } from "./types";
import { msg, t } from "./i18n";

const FONT_PX = 240;
/** Wide enough to stay sharp on large photos (matches MAX_MARK_EDGE in Rust). */
const MAX_WIDTH = 4096;

/** What is still missing before the watermark can be used, or `null`. */
export function watermarkProblem(w: WatermarkSettings): string | null {
  if (!w.enabled) return null;
  if (w.kind === "text") return w.text.trim() ? null : t("Type the watermark text, or turn the watermark off.");
  return w.logo_path ? null : t("Choose a PNG logo, or turn the watermark off.");
}

const drawn = new Map<string, Promise<string>>();

/** `text` on a transparent background, cropped to its ink, as a PNG data URL. */
function drawText(text: string, color: WatermarkSettings["color"]): Promise<string> {
  const key = `${color}:${text}`;
  let url = drawn.get(key);
  if (!url) {
    if (drawn.size > 32) drawn.clear();
    url = draw(text, color);
    url.catch(() => drawn.delete(key));
    drawn.set(key, url);
  }
  return url;
}

async function draw(text: string, color: WatermarkSettings["color"]): Promise<string> {
  const font = (px: number) => `600 ${px}px "Inter Variable", "Inter", system-ui, sans-serif`;
  await document.fonts.load(font(FONT_PX), text);
  const canvas = document.createElement("canvas");
  const ctx = canvas.getContext("2d");
  if (!ctx) throw new Error(msg("the watermark text could not be drawn"));
  const measure = (px: number) => {
    ctx.font = font(px);
    const m = ctx.measureText(text);
    // One spare pixel per side for antialiasing.
    const [left, top] = [Math.ceil(m.actualBoundingBoxLeft) + 1, Math.ceil(m.actualBoundingBoxAscent) + 1];
    return { left, top, w: left + Math.ceil(m.actualBoundingBoxRight) + 1, h: top + Math.ceil(m.actualBoundingBoxDescent) + 1 };
  };
  let box = measure(FONT_PX);
  if (box.w > MAX_WIDTH) box = measure(Math.max(8, Math.floor((FONT_PX * (MAX_WIDTH - 4)) / box.w)));
  const px = ctx.font;
  canvas.width = Math.max(1, box.w);
  canvas.height = Math.max(1, box.h);
  // Resizing a canvas resets its context.
  ctx.font = px;
  ctx.fillStyle = color === "black" ? "#000" : "#fff";
  ctx.fillText(text, box.left, box.top);
  return canvas.toDataURL("image/png");
}

/** The settings and drawn text to send to Rust. An unfinished watermark is left out. */
export async function withWatermark(settings: EncodeSettings): Promise<{ settings: EncodeSettings; text: string | null }> {
  const w = settings.watermark;
  if (watermarkProblem(w)) return { settings: { ...settings, watermark: { ...w, enabled: false } }, text: null };
  return { settings, text: w.enabled && w.kind === "text" ? await drawText(w.text.trim(), w.color) : null };
}
