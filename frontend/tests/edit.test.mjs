import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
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

test("straightening keeps the middle, the shape and no empty corners", () => {
  for (const e of all) {
    for (const degrees of [-15, -2.3, 0.1, 7.5, 15]) {
      const s = E.straightenTo(e, degrees);
      assert.equal(E.viewAngle(s), degrees);
      const [w, h] = E.editedDimensions(W, H, s);
      const [bw, bh] = E.straightSize(W, H, s);
      assert.ok(bw < W && bh < H && Math.abs(bw / bh - W / H) < 0.01);
      // The centre stays; the corners of the source lie outside what is shown.
      const near = (a, b) => assert.ok(Math.abs(a[0] - b[0]) < 0.01 && Math.abs(a[1] - b[1]) < 0.01, `${a} ${b}`);
      near(shown(s, W / 2, H / 2), [w / 2, h / 2]);
      for (const [x, y] of [[0, 0], [W, 0], [0, H], [W, H]]) {
        const [vx, vy] = shown(s, x, y);
        assert.ok(vx < 0.01 || vx > w - 0.01 || vy < 0.01 || vy > h - 0.01);
      }
      // Clockwise as seen, whichever way the image was turned and mirrored before.
      const lean = (e) => Math.atan2(...[1, 0].map((i) => shown(e, 200, 100)[i] - shown(e, 100, 100)[i]));
      near([(((lean(s) - lean(e)) * 180) / Math.PI + 540) % 360 - 180, 0], [degrees, 0]);
    }
  }
  // The same as in straighten.rs.
  assert.deepEqual([[4000, 3000, 5], [4031, 3023, -7.3], [90, 700, 15]].map(([w, h, a]) => E.straightSize(w, h, { ...E.NO_EDIT, straighten: a })), [[3595,2696],[3471,2603],[30,234]]);
  assert.deepEqual(E.straightenTo(E.straightenTo(E.NO_EDIT, 5), 0), E.NO_EDIT);
  assert.ok(E.isEdited(E.straightenTo(E.NO_EDIT, 0.1)));
  assert.equal(E.viewAngle(E.mirror(E.straightenTo(E.NO_EDIT, 4), false)), -4);
});

test("straightening is copied with the rotation", () => {
  const from = { edit: E.straightenTo({ ...E.NO_EDIT, crop: { x: 0, y: 0, w: 0.5, h: 0.5 } }, 3), width: W, height: H };
  const to = { edit: E.NO_EDIT, width: 1200, height: 800 };
  const both = E.copyEdit(from, to, { crop: true, rotation: true });
  assert.equal(both.straighten, 3);
  const [w, h] = E.straightSize(1200, 800, both);
  const c = E.cropPixels(both, w, h);
  assert.ok(c.x === 0 && c.y === 0 && Math.abs(c.w - w / 2) <= 1 && Math.abs(c.h - h / 2) <= 1);
  assert.equal(E.copyEdit(from, to, { crop: true, rotation: false }).straighten, undefined);
  assert.equal(E.copyEdit(to, { ...to, edit: from.edit }, { crop: false, rotation: true }).straighten, undefined);
  assert.equal(E.describeEdit(from.edit, W, H).split(", ")[1], "straightened by 3.0°");
});

// `hidden.json` is read by edit.rs as well, which checks the finished pixels.
test("hidden areas are stored on the source and shown where they were drawn", () => {
  const cases = JSON.parse(readFileSync(new URL("./hidden.json", import.meta.url), "utf8"));
  const near = (a, b) => assert.ok(Math.abs(a - b) < 1e-4, `${a} ${b}`);
  for (const { width, height, edit, drawn: [x, y, w, h] } of cases) {
    const shownArea = { x: x + w / 2, y: y + h / 2, w, h, angle: 0 };
    const stored = E.areaFromView(shownArea, width, height, edit);
    const back = E.areaToView({ ...stored, style: "black" }, width, height, edit);
    for (const k of ["cx", "cy", "w", "h", "angle"]) near(stored[k], edit.hide[0][k]);
    for (const k of ["x", "y", "w", "h", "angle"]) near(back[k], shownArea[k]);
  }
});

test("boxes are drawn, moved and resized around the opposite corner", () => {
  assert.deepEqual(E.drawnArea([50, 80], [10, -20], W, H), { x: 30, y: 40, w: 40, h: 80, angle: 0 });
  assert.equal(E.drawnArea([50, 80], [52, 200], W, H), null);
  const a = { x: 100, y: 100, w: 80, h: 40, angle: 0 };
  assert.deepEqual(E.dragArea(a, null, 10, -500, W, H), { ...a, x: 110, y: 0 });
  assert.deepEqual(E.dragArea(a, [1, 1], 20, 10, W, H), { x: 110, y: 105, w: 100, h: 50, angle: 0 });
  assert.deepEqual(E.dragArea(a, [-1, -1], 20, 10, W, H), { x: 110, y: 105, w: 60, h: 30, angle: 0 });
  const corner = ({ x, y, w, h, angle }, sx, sy) => {
    const [s, c] = [Math.sin((angle * Math.PI) / 180), Math.cos((angle * Math.PI) / 180)];
    return [x + (sx * w * c - sy * h * s) / 2, y + (sx * w * s + sy * h * c) / 2];
  };
  const leaning = { ...a, angle: 12 };
  const after = corner(E.dragArea(leaning, [1, -1], 33, -7, W, H), -1, 1);
  corner(leaning, -1, 1).forEach((v, i) => assert.ok(Math.abs(v - after[i]) < 1e-9));
});

test("hidden areas are copied only when asked, and never taken away by it", () => {
  const hide = [{ cx: 0.5, cy: 0.5, w: 0.1, h: 0.1, angle: 0, style: "blur" }];
  const own = [{ ...hide[0], cx: 0.2 }];
  const from = { edit: { ...E.NO_EDIT, hide }, width: W, height: H };
  const to = { edit: { ...E.NO_EDIT, hide: own }, width: W, height: H };
  const parts = { crop: true, rotation: true, adjust: true };
  assert.ok(E.isEdited(from.edit));
  assert.equal(E.describeEdit(from.edit, W, H), "1 area hidden");
  assert.deepEqual(E.copyEdit(from, to, parts).hide, own);
  assert.deepEqual(E.copyEdit(from, to, { ...parts, hide: true }).hide, [...own, ...hide]);
  assert.deepEqual(E.copyEdit(from, from, { ...parts, hide: true }).hide, hide);
  assert.deepEqual(E.copyEdit({ ...from, edit: E.NO_EDIT }, to, { ...parts, hide: true }).hide, own);
});
