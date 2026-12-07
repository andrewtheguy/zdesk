// A trackpad's gestures as each browser reports them, turned into a Mac's.
// Run with `bun test src/macGestures.test.ts` from frontend/.
import assert from "node:assert/strict";
import { test } from "node:test";
import { coastReader, macGestures } from "./macGestures.ts";
import type { ClientMsg } from "./protocol.ts";

function rig() {
  const sent: ClientMsg[] = [];
  let pending: (() => void) | null = null;
  const gestures = macGestures((msg) => sent.push(msg), {
    set: (fn) => {
      pending = fn;
      return 1;
    },
    clear: () => {
      pending = null;
    },
  });
  const lapse = () => {
    const fn = pending;
    pending = null;
    fn?.();
  };
  return { sent, gestures, lapse };
}

const ctrl = (deltaY: number) => ({ deltaX: 0, deltaY, ctrlKey: true });

test("Chromium's Ctrl-wheel of no distance is a smart zoom, even in a pinch", () => {
  const { sent, gestures } = rig();
  assert.equal(gestures.wheel(ctrl(0)), true);
  assert.deepEqual(sent, [{ type: "smartZoom" }]);

  // Blink never hands a page the pinch's own end, so one of no distance within
  // the pause is a double-tap, which ends the pinch first.
  sent.length = 0;
  assert.equal(gestures.wheel(ctrl(-10)), true);
  assert.equal(gestures.wheel(ctrl(-10)), true);
  assert.equal(gestures.wheel(ctrl(0)), true);
  assert.deepEqual(
    sent.map((m) => (m.type === "magnify" ? m.phase : m.type)),
    ["began", "changed", "ended", "smartZoom"],
  );
  // Chromium's deltaY is -100 ln(scale).
  const first = sent[0];
  assert.ok(first.type === "magnify");
  assert.ok(Math.abs(first.by - (Math.exp(0.1) - 1)) < 1e-9);
});

test("a pinch that never says it ended ends after a pause, or at a plain scroll", () => {
  const { sent, gestures, lapse } = rig();
  gestures.wheel(ctrl(5));
  lapse();
  assert.deepEqual(sent.at(-1), { type: "magnify", by: 0, phase: "ended" });

  sent.length = 0;
  gestures.wheel(ctrl(5));
  assert.equal(gestures.wheel({ deltaX: 0, deltaY: 3, ctrlKey: false }), false);
  assert.deepEqual(sent.at(-1), { type: "magnify", by: 0, phase: "ended" });
});

test("a smart zoom after a paused pinch is one, and a held Control's wheel a wheel", () => {
  const { sent, gestures, lapse } = rig();
  gestures.wheel(ctrl(5));
  lapse();
  sent.length = 0;
  assert.equal(gestures.wheel(ctrl(0)), true);
  assert.deepEqual(sent, [{ type: "smartZoom" }]);
  sent.length = 0;
  assert.equal(gestures.wheel(ctrl(100), true), false);
  assert.deepEqual(sent, []);
});

test("WebKit's gesture is a pinch and a rotation, each from the last event", () => {
  const { sent, gestures } = rig();
  gestures.webkit({ type: "gesturestart", scale: 1, rotation: 0 });
  gestures.webkit({ type: "gesturechange", scale: 1.1, rotation: 0 });
  // Its Ctrl-wheels, if any, are the same pinch.
  assert.equal(gestures.wheel(ctrl(-10)), true);
  gestures.webkit({ type: "gesturechange", scale: 1.21, rotation: 10 });
  gestures.webkit({ type: "gestureend", scale: 1.21, rotation: 10 });
  assert.deepEqual(
    sent.map((m) =>
      m.type === "magnify" || m.type === "rotate"
        ? [m.type, m.phase, Math.round(m.by * 100) / 100]
        : m.type,
    ),
    [
      ["magnify", "began", 0.1],
      ["magnify", "changed", 0.1],
      // WebKit turns clockwise, a Mac counterclockwise.
      ["rotate", "began", -10],
      ["magnify", "ended", 0],
      ["rotate", "ended", 0],
    ],
  );
});

test("release ends what is open, and only that", () => {
  const { sent, gestures } = rig();
  gestures.release();
  assert.deepEqual(sent, []);
  gestures.webkit({ type: "gesturestart" });
  gestures.webkit({ type: "gesturechange", scale: 1, rotation: 5 });
  gestures.release();
  assert.deepEqual(sent.at(-1), { type: "rotate", by: 0, phase: "ended" });
  assert.equal(sent.length, 2);
});

// A flick recorded in Chrome on a Mac trackpad, 120 Hz: ms since the first
// event and the sideways step. The fingers lifted at about 90 ms; from there
// the steps shrink smoothly.
const FLICK: [number, number][] = [
  [0.0, 1],
  [8.4, 5],
  [16.7, 7],
  [27.1, 9],
  [33.4, 10],
  [41.6, 11],
  [50.0, 20],
  [59.5, 27],
  [66.6, 38],
  [75.0, 38],
  [80.3, 30],
  [85.1, 57],
  [93.7, 61],
  [101.8, 62],
  [110.0, 62],
  [118.2, 61],
  [126.7, 60],
  [135.1, 57],
  [143.6, 55],
  [151.8, 54],
  [160.3, 53],
  [168.4, 52],
  [175.9, 50],
  [184.7, 50],
  [193.4, 49],
  [944.5, 2],
  [962.2, 3],
  [978.8, 2],
  [997.1, 2],
];

test("a flick coasts from soon after the fingers lift to its end", () => {
  const coasts = coastReader();
  const read = FLICK.map(([t, dx], i) => {
    // The recording's middle is left out: keep its steps within the gap.
    const timeStamp = i >= 25 ? t - 700 : t;
    return coasts({ deltaX: dx, deltaY: 0, timeStamp });
  });
  const first = read.indexOf(true);
  assert.equal(FLICK[first][0], 143.6);
  assert.ok(read.slice(first).every(Boolean), "coasting to the end");
});

test("a steady glide never coasts, and fingers back end a coasting", () => {
  const coasts = coastReader();
  const steps = [10, 10, 9, 10, 10, 9, 10, 10, 10, 9, 9, 10];
  assert.ok(
    steps.every(
      (dy, i) => !coasts({ deltaX: 0, deltaY: dy, timeStamp: i * 8 }),
    ),
  );

  const again = coastReader();
  const decay = [40, 39, 38, 37, 36, 35, 34];
  const read = decay.map((dx, i) =>
    again({ deltaX: dx, deltaY: 0, timeStamp: i * 8 }),
  );
  assert.equal(read.at(-1), true);
  assert.equal(again({ deltaX: 60, deltaY: 0, timeStamp: 60 }), false);
  // A new glide on another axis, or the other way, within the gap.
  const turn = coastReader();
  for (const [i, dy] of decay.entries()) {
    turn({ deltaX: 0, deltaY: dy, timeStamp: i * 8 });
  }
  assert.equal(turn({ deltaX: 20, deltaY: 0, timeStamp: 56 }), false);
  const back = coastReader();
  for (const [i, dy] of decay.entries()) {
    back({ deltaX: 0, deltaY: dy, timeStamp: i * 8 });
  }
  assert.equal(back({ deltaX: 0, deltaY: -30, timeStamp: 56 }), false);
  // A diagonal coasting whose larger axis wobbles still coasts.
  const diagonal = coastReader();
  const slant = [
    [24, 23],
    [23, 22],
    [22, 21],
    [21, 20],
    [20, 19],
    [19, 19],
    [18, 19],
    [18, 17],
  ];
  const slid = slant.map(([dx, dy], i) =>
    diagonal({ deltaX: dx, deltaY: dy, timeStamp: i * 8 }),
  );
  assert.deepEqual(slid.slice(5), [true, true, true]);
  // A pause past the gap starts over.
  assert.equal(again({ deltaX: 30, deltaY: 0, timeStamp: 300 }), false);
});
