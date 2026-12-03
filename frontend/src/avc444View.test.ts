// The bookkeeping of an RDP host's AVC444v2 views (avc444View.ts): which
// rectangles of the picture a view is drawn in, and when a picture can be
// shown. The draws themselves are WebGL's, checked in a browser against the
// compositor.
//
// Run with `bun test src/avc444View.test.ts` from frontend/.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  Avc444Placed,
  clipped,
  createAvc444View,
  macroblocks,
} from "./avc444View.ts";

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

test("a picture closed while a view's samples are copied leaves the context alone", async () => {
  // A WebGL 2 context that answers every call, and counts the calls.
  let calls = 0;
  const gl = new Proxy(
    {},
    {
      get: (_, name) =>
        typeof name === "string" && /^[A-Z0-9_]+$/.test(name)
          ? 0
          : (..._args: unknown[]) => {
              calls += 1;
              return name === "getProgramParameter" || name === "getParameter"
                ? 4096
                : name === "isContextLost" || name === "getError"
                  ? 0
                  : {};
            },
    },
  );
  const canvas = {
    width: 0,
    height: 0,
    getContext: () => gl,
    addEventListener: () => {},
  } as unknown as OffscreenCanvas;
  const view = createAvc444View(canvas);
  let copied = () => {};
  const frame = {
    format: "I420",
    visibleRect: { x: 0, y: 0, width: 32, height: 16 },
    allocationSize: () => 32 * 16 * 2,
    copyTo: () =>
      new Promise((resolve) => {
        copied = () =>
          resolve([
            { offset: 0, stride: 32 },
            { offset: 512, stride: 16 },
            { offset: 640, stride: 16 },
          ]);
      }),
  } as unknown as VideoFrame;
  const placing = view.place(frame, { chroma: false, rects: [[0, 0, 32, 16]] });
  view.close();
  const before = calls;
  copied();
  await placing;
  assert.equal(calls, before, "nothing drawn into the next picture's context");
});
