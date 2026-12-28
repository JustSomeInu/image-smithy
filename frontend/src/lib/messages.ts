// Errors of the backend in the user's language. The backend speaks English; its texts are
// recognized here. `{problem}` holds another message or the words of the system.
import { language, msg, t } from "./i18n";

const MESSAGES = [
  msg("output exists"),
  msg("re-encoding was larger; kept the original"),
  msg("re-encoding was larger, but this format can't be copied with metadata stripped"),
  msg("watermarked, so the pixels were re-encoded"),
  msg("edited, so the pixels were re-encoded"),
  msg("larger than {kb} KB even at quality {quality}; try a smaller max size"),
  msg("quality {quality} to fit {kb} KB"),
  msg("The copied files are not images this app can read."),
  msg("The picture on the clipboard can't be read."),
  msg("There is no picture on the clipboard."),
  msg("Another app is using the clipboard. Try again."),
  msg("Can't read the clipboard: {problem}"),
  msg("Can't write to the clipboard: {problem}"),
  msg("The text could not be read: {problem}"),
  msg("The text recognition could not be downloaded: {problem}"),
  msg("The text recognition could not be saved: {problem}"),
  msg("The downloaded text recognition is damaged. Try again."),
  msg("cannot save the pasted picture: {problem}"),
  msg("the queue is empty"),
  msg("a batch is already running"),
  msg("cannot create {path}: {problem}"),
  msg("cannot open {path}: {problem}"),
  msg("cannot write {path}: {problem}"),
  msg("cannot read file: {problem}"),
  msg("could not save settings: {problem}"),
  msg("Choose a folder to watch"),
  msg("The computer refused to sleep. {problem}"),
  msg("This file could not be read"),
  msg("decode failed: {problem}"),
  msg("the image is empty"),
  msg("the watermark text could not be drawn"),
  msg("the watermark text could not be drawn: {problem}"),
  msg("no watermark logo chosen"),
  msg("cannot read the watermark logo {path}: {problem}"),
  msg("cannot use the watermark logo {path}: {problem}"),
  msg("Only converted pictures can be sent"),
  msg("That app was not found. Open it once, then try again."),
  msg("These are too many pictures to send at once"),
  msg("{path} is no longer there."),
  msg("not a PNG file"),
  msg("WebP is limited to {max}px per side ({size}); set a max size"),
  msg("JPEG is limited to {max}px per side ({size})"),
  msg("AVIF encode failed: {problem}"),
  msg("JPEG encode failed: {problem}"),
  msg("JPEG XL encode failed: {problem}"),
  msg("PNG optimization failed: {problem}"),
  msg("HEIC decode failed: {problem}"),
  msg("JPEG XL decode failed: {problem}"),
  msg("DNG develop failed: {problem}"),
  msg("DNG decode failed: {problem}; no full-size embedded preview"),
  msg("DNG decode failed: {problem}"),
  msg("malformed file"),
  msg("unexpected pixel buffer"),
  msg("CMYK pictures are not supported"),
  msg("the result does not match the picture"),
];

const escape = (text: string) => text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
const PATTERNS = MESSAGES.map((text) => ({
  text,
  pattern: new RegExp(`^${text.split(/\{(\w+)\}/).map((part, i) => (i % 2 ? `(?<${part}>.*?)` : escape(part))).join("")}$`, "s"),
}));

/** Translates a backend message. What it does not know, such as the words of the system, stays. */
export function tm(message: string): string {
  if (language() === "en") return message;
  for (const { text, pattern } of PATTERNS) {
    const found = pattern.exec(message);
    if (!found) continue;
    return t(text, Object.fromEntries(Object.entries(found.groups ?? {}).map(([name, value]) => [name, name === "problem" ? tm(value) : value])));
  }
  return message;
}
