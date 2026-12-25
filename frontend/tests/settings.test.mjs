import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { test } from "node:test";

registerHooks({ resolve: (id, context, next) => next(/^\.\/\w+$/.test(id) ? `${id}.ts` : id, context) });
const { EMPTY_QUEUE, queueReducer } = await import("../src/lib/queue.ts");
const { DEFAULT_CONFIG, NO_ADJUST, PRESETS, mergeConfig } = await import("../src/lib/settings.ts");

test("settings saved by older versions load with adjustments off", () => {
  const { adjust, ...old } = DEFAULT_CONFIG.settings;
  const c = mergeConfig({ settings: { ...old, quality: 71 }, user_presets: [{ id: "user:1", name: "Mine", settings: old }] });
  assert.equal(c.settings.quality, 71);
  assert.deepEqual(c.settings.adjust, NO_ADJUST);
  assert.deepEqual(c.user_presets[0].settings.adjust, NO_ADJUST);
});

test("presets keep adjustments, except the one that must not touch pixels", () => {
  const s = { ...DEFAULT_CONFIG.settings, adjust: { ...NO_ADJUST, auto: true } };
  for (const p of PRESETS) assert.equal(p.apply(s).adjust.auto, p.id !== "strip", p.id);
});

test("dragging a slider is one step to undo", () => {
  let q = queueReducer(EMPTY_QUEUE, { type: "add", items: [{ id: "a", path: "/a", name: "a", status: "ready" }] });
  const edit = (contrast) => ({ crop: null, rotate: 0, flip: false, adjust: { ...NO_ADJUST, contrast } });
  const set = (contrast, drag) => (q = queueReducer(q, { type: "edit", edits: [{ id: "a", edit: edit(contrast) }], drag }));
  set(0);
  for (const v of [5, 10, 15]) set(v, "a contrast");
  assert.equal(q.items[0].edit.adjust.contrast, 15);
  q = queueReducer(q, { type: "undoEdit" });
  assert.equal(q.items[0].edit.adjust.contrast, 0);
  set(7, "a contrast");
  set(9, "a tint");
  q = queueReducer(q, { type: "undoEdit" });
  assert.equal(q.items[0].edit.adjust.contrast, 7);
});

test("a folder is watched only when one was chosen and it is on", () => {
  assert.deepEqual(mergeConfig({}).watch, { enabled: false, dir: null });
  assert.deepEqual(mergeConfig({ watch: { enabled: true } }).watch, { enabled: false, dir: null });
  assert.deepEqual(mergeConfig({ watch: { enabled: true, dir: "/w" } }).watch, { enabled: true, dir: "/w" });
});
