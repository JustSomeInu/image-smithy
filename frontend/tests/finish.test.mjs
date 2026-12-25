import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { test } from "node:test";

registerHooks({ resolve: (id, context, next) => next(/^\.\/\w+$/.test(id) ? `${id}.ts` : id, context) });
const { maySleep, onFinish, outcomeOf } = await import("../src/lib/finish.ts");
const { DEFAULT_CONFIG, mergeConfig } = await import("../src/lib/settings.ts");
const { reportFacts } = await import("../src/lib/report.ts");

const all = { sound: true, openFolder: true, sleep: true };

test("everything is off until chosen, and odd settings are off too", () => {
  assert.deepEqual(mergeConfig({}).when_done, { sound: false, openFolder: false, sleep: false });
  assert.equal(mergeConfig({ when_done: { sleep: "yes" } }).when_done.sleep, false);
  assert.deepEqual(mergeConfig({ when_done: all }).when_done, all);
});

test("the computer sleeps only when every image went well, and not when new work has started", () => {
  assert.equal(outcomeOf({ failed: 1, cancelled: 0 }), "failed");
  assert.equal(outcomeOf({ failed: 0, cancelled: 1 }), "cancelled");
  assert.equal(outcomeOf({ failed: 0, cancelled: 0 }), "done");
  assert.deepEqual(onFinish(all, "done"), all);
  assert.deepEqual(onFinish(all, "failed"), { sound: true, openFolder: false, sleep: false });
  assert.deepEqual(onFinish(all, "cancelled"), { sound: false, openFolder: false, sleep: false });
  assert.equal(onFinish({ ...all, sleep: false }, "done").sleep, false);
  assert.equal(maySleep({ atEnd: 3, now: 3, busy: false }), true);
  assert.equal(maySleep({ atEnd: 3, now: 4, busy: false }), false);
  assert.equal(maySleep({ atEnd: 3, now: 3, busy: true }), false);
});

test("the report's facts name no file, folder or watermark text", () => {
  const settings = { ...DEFAULT_CONFIG.settings, watermark: { ...DEFAULT_CONFIG.settings.watermark, enabled: true, text: "Jane Doe", logo_path: "/home/jane/x.png" } };
  const config = { ...DEFAULT_CONFIG, settings, output_dir: "/home/jane/out", template: "jane-{name}", watch: { enabled: true, dir: "/home/jane/in" } };
  const facts = reportFacts(config, [{ id: "1", path: "/home/jane/a.jpg", name: "a.jpg", status: "failed" }]);
  assert.equal(facts.States, "1 failed");
  assert.equal(facts.Watermark, "text");
  assert.doesNotMatch(JSON.stringify(facts), /jane|a\.jpg/i);
});
