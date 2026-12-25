import assert from "node:assert/strict";
import { test } from "node:test";
import { only, selectRow } from "../src/lib/selection.ts";

const order = ["a", "b", "c", "d", "e"];
const click = (sel, id, mods = {}) => selectRow(sel, order, id, mods);
const ids = (sel) => [...sel.ids].sort().join("");

test("click, toggle and range", () => {
  let s = click(only(null), "b");
  assert.deepEqual([s.current, ids(s)], ["b", "b"]);
  s = click(s, "d", { range: true });
  assert.deepEqual([s.current, ids(s)], ["d", "bcd"]);
  // The range keeps its starting row.
  s = click(s, "a", { range: true });
  assert.deepEqual([s.current, ids(s)], ["a", "ab"]);
  s = click(s, "e", { toggle: true });
  assert.deepEqual([s.current, ids(s)], ["e", "abe"]);
  s = click(s, "e", { toggle: true });
  assert.ok(s.ids.has(s.current) && ids(s) === "ab");
  s = click(click(s, "a", { toggle: true }), "b", { toggle: true });
  assert.deepEqual([s.current, ids(s)], [null, ""]);
  // Shift-click with nothing to start from is a plain click.
  assert.equal(ids(click(only("gone"), "c", { range: true })), "c");
});
