// A trackpad's gestures as each browser reports them, turned into a Mac's.
// Run with `bun test src/macGestures.test.ts` from frontend/.
import assert from "node:assert/strict";
import { test } from "node:test";
import { macGestures } from "./macGestures.ts";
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
  // A pinch update coalesced to a scale of 1 carries a tick and no distance.
  sent.length = 0;
  // It opens no pinch, and keeps an open one going.
  assert.equal(gestures.wheel({ ...ctrl(0), wheelDeltaY: -120 }), true);
  assert.equal(sent.length, 0);
  gestures.wheel(ctrl(-10));
  gestures.wheel({ ...ctrl(0), wheelDeltaY: 120 });
  gestures.wheel(ctrl(-10));
  assert.deepEqual(
    sent.map((m) => (m.type === "magnify" ? m.phase : m.type)),
    ["began", "changed"],
  );
  gestures.wheel({ deltaX: 0, deltaY: 1, ctrlKey: false });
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
