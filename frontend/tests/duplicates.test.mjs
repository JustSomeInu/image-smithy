import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { test } from "node:test";
import { keepAll, keepSuggested, takenOut, toggle } from "../src/lib/duplicates.ts";

// queue.ts imports its neighbours the bundler's way, without an extension.
registerHooks({ resolve: (id, context, next) => next(/^\.\/\w+$/.test(id) ? `${id}.ts` : id, context) });
const { EMPTY_QUEUE, queueReducer } = await import("../src/lib/queue.ts");

const group = (...ids) => ({ reason: "equal", images: ids.map((id) => ({ id, thumb: "" })) });

test("only the suggested image stays until the user chooses", () => {
  const groups = [group("a", "b", "c"), group("d", "e")];
  const out = (choices) => [...takenOut(groups, choices)].join("");
  let choices = new Map();
  assert.equal(out(choices), "bce");
  choices = toggle(groups[0], "b", choices);
  choices = toggle(groups[0], "a", choices);
  assert.equal(out(choices), "ace");
  assert.equal(out(keepAll(groups[0], choices)), "e");
  assert.equal(out(keepSuggested(groups[0], choices)), "bce");
  // Choices about images that are no longer in a group do nothing.
  assert.equal([...takenOut([groups[1]], choices)].join(""), "e");
});

test("images taken out come back in their old place", () => {
  const items = ["a", "b", "c", "d"].map((id) => ({ id, path: `/${id}`, name: id, status: "ready" }));
  const names = (s) => s.items.map((it) => it.id).join("");
  let state = queueReducer(EMPTY_QUEUE, { type: "add", items });
  const gone = state.items.filter((it) => "bd".includes(it.id));
  state = queueReducer(state, { type: "remove", ids: new Set(["b", "d"]) });
  assert.equal(names(state), "ac");
  // One was added again meanwhile: it is not doubled.
  state = queueReducer(state, { type: "add", items: [{ ...items[3], id: "D" }] });
  state = queueReducer(state, { type: "restore", items: gone });
  assert.equal(names(state), "abcD");
  assert.equal(state.index.get("b"), 1);
});
