// The bookkeeping of an RDP host's AVC444v2 views (avc444View.ts): which
// rectangles of the picture a view is drawn in, and when a picture can be
// shown. The draws themselves are WebGL's, checked in a browser against the
// compositor.
//
// Run with `bun test src/avc444View.test.ts` from frontend/.
import assert from "node:assert/strict";
import { test } from "node:test";
import { Avc444Placed, clipped, macroblocks } from "./avc444View.ts";

test("a view's rectangles are clipped to its picture, and the empty ones left out", () => {
  assert.deepEqual(
    clipped(
      [
        [0, 0, 16, 16],
        [1272, 896, 1296, 912],
        [1280, 0, 1296, 16],
        [8, 8, 8, 16],
      ],
      1280,
      900,
    ),
    [
      [0, 0, 16, 16],
      [1272, 896, 1280, 900],
    ],
  );
});

test("a picture is shown once a luma view has come at its size, and starts again at a new size", () => {
  const placed = new Avc444Placed();
  assert.equal(placed.drawable(), false);
  // A chroma view alone is nothing to put together with.
  assert.equal(placed.place(64, 64, true), true, "a new size");
  assert.equal(placed.drawable(), false);
  assert.equal(placed.place(64, 64, false), false);
  assert.equal(placed.drawable(), true);
  assert.equal(placed.place(64, 64, true), false);
  assert.equal(placed.drawable(), true);
  // Another size is a stream since replaced: nothing until its own luma view.
  assert.equal(placed.place(128, 64, true), true);
  assert.equal(placed.drawable(), false);
  assert.equal(placed.place(128, 64, false), false);
  assert.equal(placed.drawable(), true);
});

test("a chroma view is put back together over whole macroblocks, within its picture", () => {
  assert.deepEqual(
    macroblocks([20, 67, 116, 68], 1280, 900),
    [16, 64, 128, 80],
  );
  assert.deepEqual(
    macroblocks([1264, 880, 1280, 900], 1280, 900),
    [1264, 880, 1280, 900],
  );
  assert.deepEqual(macroblocks([0, 0, 16, 16], 1280, 900), [0, 0, 16, 16]);
});
