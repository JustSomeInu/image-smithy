import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { registerHooks } from "node:module";
import { test } from "node:test";

registerHooks({ resolve: (id, context, next) => next(/^\.\/\w+$/.test(id) ? `${id}.ts` : id, context) });
const { de } = await import("../src/lib/de.ts");
const { formatBytes, formatCoord, formatCount, formatDelta, formatTaken } = await import("../src/lib/format.ts");
const { resolveLanguage, storedLanguage, setLanguageForTest, t, tn } = await import("../src/lib/i18n.ts");
const { tm } = await import("../src/lib/messages.ts");

const root = new URL("../src/", import.meta.url);
const files = readdirSync(root, { recursive: true, encoding: "utf8" }).filter((f) => /\.tsx?$/.test(f) && !/lib\/(de|i18n)\.ts$/.test(f.replaceAll("\\", "/")));
const TEXT = String.raw`"((?:[^"\\]|\\.)*)"`;

/** Every text the code marks for translation. */
function usedTexts() {
  const used = new Set();
  for (const file of files) {
    const code = readFileSync(new URL(file, root), "utf8");
    for (const m of code.matchAll(new RegExp(String.raw`\b(?:t|msg)\(\s*${TEXT}`, "g"))) used.add(JSON.parse(`"${m[1]}"`));
    for (const m of code.matchAll(new RegExp(String.raw`\btn\([^"]*?,\s*${TEXT},\s*${TEXT}`, "g"))) for (const x of [m[1], m[2]]) used.add(JSON.parse(`"${x}"`));
    assert.doesNotMatch(code, /\bt\([^"()\n]*[^?]\?\s*"/, `${file}: a text inside a choice is not found, use a ? t("…") : t("…")`);
  }
  return used;
}

test("every text has a German one, and none is left over", () => {
  const used = usedTexts();
  assert.ok(used.size > 300, `only ${used.size} texts found`);
  assert.deepEqual([...used].filter((k) => !de[k]), []);
  assert.deepEqual(Object.keys(de).filter((k) => !used.has(k)), []);
});

test("German texts have the same placeholders", () => {
  const names = (s) => [...s.matchAll(/\{(\w+)\}/g)].map((m) => m[1]).sort();
  for (const [en, german] of Object.entries(de)) assert.deepEqual(names(german), names(en), en);
});

test("a restored language is taken over, and none from an older file", () => {
  assert.equal(storedLanguage({ language: "de" }), "de");
  assert.equal(storedLanguage({ language: "auto" }), "auto");
  assert.equal(storedLanguage({ language: "fr" }), null);
  assert.equal(storedLanguage({}), null);
});

test("the language follows the system unless chosen", () => {
  assert.equal(resolveLanguage("auto", "de-AT"), "de");
  assert.equal(resolveLanguage("auto", "fr-FR"), "en");
  assert.equal(resolveLanguage("en", "de-DE"), "en");
  assert.equal(resolveLanguage("de", "en-US"), "de");
});

test("German texts, numbers, dates and backend messages", () => {
  setLanguageForTest("de");
  try {
    assert.equal(tn(1, "1 image", "{n} images"), "1 Bild");
    assert.equal(tn(3, "1 image", "{n} images"), "3 Bilder");
    assert.equal(t("not in the dictionary {n}", { n: 2 }), "not in the dictionary 2");
    assert.equal(formatBytes(1.5 * 1024 * 1024), "1,50 MB");
    assert.equal(formatDelta(1000, 875), "-12,5%");
    assert.equal(formatCount(12345), "12.345");
    assert.equal(formatCoord([52.52, 13.405]), "52,52000°N 13,40500°O");
    assert.equal(formatTaken("2026:08:11 14:02:11"), "11.08.2026 14:02:11");
    assert.equal(tm("cannot read file: decode failed: odd"), "Datei nicht lesbar: Bild nicht lesbar: odd");
    assert.equal(tm("cannot write C:\\a b\\x.webp: No space left"), "C:\\a b\\x.webp kann nicht geschrieben werden: No space left");
    assert.match(tm("WebP is limited to 16383px per side (20000×3000); set a max size"), /16383 px.*20000×3000/);
    assert.equal(tm("something odd"), "something odd");
  } finally {
    setLanguageForTest("en");
  }
  assert.equal(tm("not a PNG file"), "not a PNG file");
  assert.equal(formatBytes(1.5 * 1024 * 1024), "1.50 MB");
  assert.equal(formatTaken("2026:08:11 14:02:11"), "2026-08-11 14:02:11");
});

test("the messages match what the backend says", () => {
  const rust = new URL("../../src-tauri/src/", import.meta.url);
  const code = readdirSync(rust, { recursive: true, encoding: "utf8" }).filter((f) => f.endsWith(".rs")).map((f) => readFileSync(new URL(f, rust), "utf8")).join("\n");
  const plain = (s) => s.replace(/\{[^{}\s]*\}/g, "{}");
  // Two placeholders in one, a number written out, and texts of the frontend itself.
  const said = plain(code).replaceAll("({}×{})", "({})").replaceAll("65535px", "{}px");
  const own = ["This file could not be read"];
  const known = [...readFileSync(new URL("lib/messages.ts", root), "utf8").matchAll(new RegExp(String.raw`msg\(${TEXT}\)`, "g"))].map((m) => m[1]);
  for (const text of known.filter((k) => !own.includes(k))) assert.ok(said.includes(plain(text)), text);
});
