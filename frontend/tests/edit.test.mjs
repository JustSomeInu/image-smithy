import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { test } from "node:test";

registerHooks({ resolve: (id, context, next) => next(/^\.\/\w+$/.test(id) ? `${id}.ts` : id, context) });
const E = await import("../src/lib/edit.ts");

const [W, H] = [600, 400];
const all = [0, 90, 180, 270].flatMap((rotate) => [false, true].map((flip) => ({ crop: null, rotate, flip })));

/** Where a point of the upright image lands, through the CSS matrix. */
function shown(e, x, y, w = W, h = H) {
  const [a, b, c, d, tx, ty] = E.viewTransform(e, w, h, 1).match(/-?[\d.]+/g).map(Number);
  return [a * x + c * y + tx, b * x + d * y + ty];
}

test("view rectangles round-trip and agree with the CSS transform", () => {
  const r = { x: 30, y: 50, w: 200, h: 100 };
  for (const e of all) {
    const v = E.toView(r, W, H, e);
    assert.deepEqual(E.fromView(v, W, H, e), r);
    const [p, q] = [shown(e, r.x, r.y), shown(e, r.x + r.w, r.y + r.h)];
    assert.deepEqual([Math.min(p[0], q[0]), Math.min(p[1], q[1])], [v.x, v.y]);
    // With that crop applied, its corner sits at the origin.
    const cropped = E.withViewCrop(e, v, W, H);
    const [s, t] = [shown(cropped, r.x, r.y), shown(cropped, r.x + r.w, r.y + r.h)];
    assert.deepEqual([Math.min(s[0], t[0]), Math.min(s[1], t[1])], [0, 0]);
    assert.deepEqual(E.editedDimensions(W, H, cropped), [v.w, v.h]);
  }
});

test("turning and mirroring act on what is shown", () => {
  for (const e of all) {
    const [vw, vh] = E.editedDimensions(W, H, e);
    const [x, y] = shown(e, 10, 20);
    assert.deepEqual(shown(E.turn(e, true), 10, 20), [vh - y, x]);
    assert.deepEqual(shown(E.turn(e, false), 10, 20), [y, vw - x]);
    assert.deepEqual(shown(E.mirror(e, false), 10, 20), [vw - x, y]);
    assert.deepEqual(shown(E.mirror(e, true), 10, 20), [x, vh - y]);
  }
  assert.ok(!E.isEdited(E.turn(E.turn(E.NO_EDIT, true), false)));
});

test("pixel crops survive the trip through fractions", () => {
  for (const [w, h] of [[4031, 3023], [7, 5], [6000, 4001]]) {
    for (let i = 1; i < 200; i++) {
      const r = { w: 1 + ((i * 37) % w), h: 1 + ((i * 53) % h) };
      r.x = (i * 11) % (w - r.w + 1);
      r.y = (i * 7) % (h - r.h + 1);
      assert.deepEqual(E.cropPixels(E.withViewCrop(E.NO_EDIT, r, w, h), w, h), r);
    }
  }
  assert.equal(E.withViewCrop(E.NO_EDIT, { x: 0, y: 0, w: W, h: H }, W, H).crop, null);
});

test("dragging stays inside the image and keeps the ratio", () => {
  const start = { x: 100, y: 100, w: 160, h: 90 };
  for (const handle of ["move", "n", "s", "e", "w", "ne", "nw", "se", "sw"]) {
    for (const ratio of [null, 1, 16 / 9, 9 / 16]) {
      for (const [dx, dy] of [[0, 0], [40, 25], [-900, -900], [900, 900], [-37, 500]]) {
        const from = ratio ? E.fitRatio(ratio, 200, 200) : start;
        const r = E.dragCrop(from, handle, dx, dy, ratio, W, H);
        const label = `${handle} ${ratio} ${dx},${dy} ${JSON.stringify(r)}`;
        assert.ok(r.x >= 0 && r.y >= 0 && r.x + r.w <= W && r.y + r.h <= H && r.w >= 1 && r.h >= 1, label);
        if (ratio && handle !== "move") assert.ok(Math.abs(r.h - r.w / ratio) <= 1, label);
        if (ratio === 1) assert.equal(r.w, r.h, label);
      }
    }
  }
  assert.deepEqual(E.dragCrop(start, "se", 10, 20, null, W, H), { x: 100, y: 100, w: 170, h: 110 });
  assert.deepEqual(E.dragCrop(start, "nw", 10, 20, null, W, H), { x: 110, y: 120, w: 150, h: 70 });
});

test("ratios fit, are recognised, and typed sizes follow them", () => {
  assert.deepEqual(E.fitRatio(1, W, H), { x: 100, y: 0, w: 400, h: 400 });
  assert.deepEqual(E.fitRatio(1, W, H, 0, 0), { x: 0, y: 0, w: 400, h: 400 });
  assert.deepEqual(E.guessRatio({ x: 0, y: 0, w: 1920, h: 1080 }), { key: "16:9", tall: false });
  assert.deepEqual(E.guessRatio({ x: 0, y: 0, w: 300, h: 400 }), { key: "4:3", tall: true });
  assert.deepEqual(E.guessRatio({ x: 0, y: 0, w: 300, h: 500 }), { key: "free", tall: false });
  const r = E.resizeCrop({ x: 100, y: 100, w: 100, h: 100 }, "w", 320, 16 / 9, W, H);
  assert.deepEqual([r.w, r.h], [320, 180]);
  assert.deepEqual(E.resizeCrop({ x: 0, y: 0, w: 9, h: 9 }, "w", 5000, 1, W, H).w, 400);
});

test("copying a crop: same area for the same shape, same ratio otherwise", () => {
  const edit = E.withViewCrop(E.NO_EDIT, { x: 0, y: 0, w: 200, h: 200 }, W, H);
  const from = { edit, width: W, height: H };
  const parts = { crop: true, rotation: true };
  const at = (w, h, e = E.NO_EDIT, p = parts) => E.copyEdit(from, { edit: e, width: w, height: h }, p);
  assert.deepEqual(E.cropPixels(at(1200, 800), 1200, 800), { x: 0, y: 0, w: 400, h: 400 });
  assert.deepEqual(E.cropPixels(at(400, 600), 400, 600), { x: 0, y: 0, w: 400, h: 400 });
  // Only the ratio: the other image keeps its own rotation.
  const turned = { ...E.NO_EDIT, rotate: 90 };
  assert.equal(at(1200, 800, turned, { crop: true, rotation: false }).rotate, 90);
  // Only the rotation: its own crop stays.
  const own = at(400, 600);
  assert.deepEqual(E.copyEdit({ ...from, edit: turned }, { edit: own, width: 400, height: 600 }, { crop: false, rotation: true }), { ...own, rotate: 90 });
  // 16:9 copied to a portrait image is still 16:9 as shown.
  const wide = E.withViewCrop(turned, E.fitRatio(16 / 9, H, W), W, H);
  const out = E.copyEdit({ edit: wide, width: W, height: H }, { edit: E.NO_EDIT, width: 1000, height: 3000 }, { crop: true, rotation: false });
  assert.deepEqual(E.editedDimensions(1000, 3000, out), [1000, 563]);
});

test("descriptions", () => {
  assert.equal(E.describeEdit({ crop: { x: 0, y: 0, w: 0.5, h: 1 }, rotate: 90, flip: true }, W, H), "Cropped to 400×300, rotated 90° right, mirrored");
  assert.equal(E.describeEdit({ crop: null, rotate: 180, flip: true }, W, H), "Flipped top to bottom");
});

test("own colours count as an edit and are copied only when asked", () => {
  const adjust = { auto: false, brightness: 0, contrast: 20, temperature: 0, tint: 0, sharpness: 0 };
  const own = { ...E.NO_EDIT, adjust };
  assert.ok(E.isEdited(own));
  assert.equal(E.describeEdit(own, W, H), "Own colors");
  const from = { edit: { ...own, rotate: 90 }, width: W, height: H };
  const to = { edit: E.NO_EDIT, width: 100, height: 100 };
  assert.deepEqual(E.copyEdit(from, to, { crop: false, rotation: false, adjust: true }), own);
  assert.equal(E.copyEdit(from, to, { crop: true, rotation: true, adjust: false }).adjust, undefined);
  assert.ok(!E.isEdited(E.copyEdit(to, { ...to, edit: own }, { crop: false, rotation: false, adjust: true })));
});
