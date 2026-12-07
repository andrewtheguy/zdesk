// A trackpad's gestures, for a session that takes them as a Mac's own (the
// `gestures` flag of `connected`): a smart zoom, a pinch, a rotation, and a
// glide's coasting after the fingers lift (coastReader). Any other session is
// sent a pinch and a coasting as the wheels they came as, and this is not asked.
//
// No browser hands a page these gestures as such, and each says them its own way:
//
//   - Chromium takes a two-finger double-tap for itself and gives the page a single
//     Ctrl-wheel of no distance in its place. It sends a pinch as Ctrl-wheels whose
//     deltaY is -100 ln(scale). The pinch's own end, a wheel of no distance
//     marked ended, Blink drops before a page sees it, so the idle gap below
//     ends a pinch. It gives a rotation no angle at all. Firefox sends a pinch as Ctrl-wheels
//     too, with no end, which the idle gap below ends. Its deltaY is linear,
//     -100 times the magnification, which the Chromium inverse here reads a
//     little large (a deltaY of -30, a magnification of 0.30, is sent as 0.35):
//     a Firefox pinch zooms the Mac a little further than the fingers did.
//   - Safari sends a pinch and a rotation as WebKit's `gesture*` events, whose
//     scale and rotation count from the gesture's start, and no wheel alongside.
//     It sends a page nothing for the double-tap.
//
// A Mac counts each as AppKit does: a pinch by how much larger since the last
// event, a rotation in degrees since the last, counterclockwise positive, each
// in a gesture with a beginning and an end. See docs/apple-vnc-889.md, "A
// trackpad's gestures".

import type { ClientMsg, GesturePhase } from "./protocol.ts";

// How long a pinch of Ctrl-wheels may pause before it is over, for a browser
// that never says so.
export const PINCH_IDLE_MS = 300;

export interface WheelGesture {
  deltaX: number;
  deltaY: number;
  ctrlKey: boolean;
}

export interface WebKitGesture {
  type: string;
  scale?: number;
  rotation?: number;
}

export interface MacGestures {
  /**
   * Spend a WheelEvent that is a gesture, and say whether it was one. A browser
   * marks a pinch with ctrlKey; `control` says the Control key is physically
   * held, which makes a Ctrl-wheel the wheel it is.
   */
  wheel(e: WheelGesture, control?: boolean): boolean;
  /** Spend one of WebKit's `gesturestart`/`gesturechange`/`gestureend`. */
  webkit(e: WebKitGesture): void;
  /** End whatever gesture is still open. */
  release(): void;
}

export function macGestures(
  send: (msg: ClientMsg) => void,
  timers: {
    set: (fn: () => void, ms: number) => unknown;
    clear: (id: unknown) => void;
  } = {
    set: (fn, ms) => setTimeout(fn, ms),
    clear: (id) => clearTimeout(id as ReturnType<typeof setTimeout>),
  },
): MacGestures {
  // Each gesture is open from its first event that moves to its end.
  const open = { magnify: false, rotate: false };
  const step = (type: "magnify" | "rotate", by: number) => {
    const phase: GesturePhase = open[type] ? "changed" : "began";
    open[type] = true;
    send({ type, by, phase });
  };
  const end = (type: "magnify" | "rotate") => {
    if (open[type]) {
      open[type] = false;
      send({ type, by: 0, phase: "ended" });
    }
  };

  // A pinch of Ctrl-wheels, and the timer that ends it.
  let pinch = false;
  let idle: unknown = null;
  const endPinch = () => {
    if (idle !== null) {
      timers.clear(idle);
      idle = null;
    }
    if (pinch) {
      pinch = false;
      end("magnify");
    }
  };

  // WebKit's gesture, from its start: where the last event left it.
  let webkit: { scale: number; rotation: number } | null = null;
  const change = (
    last: { scale: number; rotation: number },
    scale: number,
    rotation: number,
  ) => {
    if (scale !== last.scale && last.scale > 0) {
      step("magnify", scale / last.scale - 1);
    }
    // WebKit turns clockwise, AppKit counterclockwise.
    if (rotation !== last.rotation) {
      step("rotate", last.rotation - rotation);
    }
  };

  return {
    wheel(e, control = false) {
      if (!e.ctrlKey || control) {
        endPinch();
        return false;
      }
      // WebKit's gesture carries the pinch.
      if (webkit) {
        return true;
      }
      if (e.deltaX === 0 && e.deltaY === 0) {
        endPinch();
        send({ type: "smartZoom" });
        return true;
      }
      pinch = true;
      step("magnify", Math.exp(-e.deltaY / 100) - 1);
      if (idle !== null) {
        timers.clear(idle);
      }
      idle = timers.set(() => {
        idle = null;
        endPinch();
      }, PINCH_IDLE_MS);
      return true;
    },
    webkit(e) {
      const scale = e.scale ?? 1;
      const rotation = e.rotation ?? 0;
      if (e.type === "gesturestart") {
        endPinch();
        webkit = { scale: 1, rotation: 0 };
      } else if (e.type === "gesturechange" && webkit) {
        change(webkit, scale, rotation);
        webkit = { scale, rotation };
      } else if (e.type === "gestureend") {
        webkit = null;
        end("magnify");
        end("rotate");
      }
    },
    release() {
      endPinch();
      webkit = null;
      end("magnify");
      end("rotate");
    },
  };
}

// A glide's coasting after the fingers lift. No browser says where the fingers
// lifted: Chromium and Safari send the coasting as more of the glide's wheel
// events. It shows in the steps: the fingers' are uneven, the coasting's shrink
// smoothly, each no larger than the last and a few percent smaller. So a glide
// coasts from the sixth step in a row that is no larger than the one before and
// at least four fifths of it, the six a tenth smaller over all, until a step jumps
// past the last or turns to another axis or direction (the fingers are back),
// or the steps stop. A steady glide's equal
// steps never shrink a tenth; a hand slowing smoothly before it lifts is taken
// for coasting a little early, which ends its gesture before the last few
// points. On a flick measured in Chrome the coasting was found 50 ms after the
// fingers lifted.
export const COAST_RUN = 5;
// The gap past which the steps have stopped.
export const COAST_GAP_MS = 100;

export interface GlideStep {
  deltaX: number;
  deltaY: number;
  timeStamp: number;
}

/** Say of each of a glide's wheel events whether it is the coasting. */
export function coastReader(): (e: GlideStep) => boolean {
  let coasting = false;
  // The last step's size and its way: the unit vector of the axis it moved
  // more on, signed.
  let last: { step: number; way: [number, number]; at: number } | null = null;
  // The run of steps that shrink smoothly: how many, and the step it began at.
  let run = 0;
  let from = 0;
  return (e) => {
    const step = Math.max(Math.abs(e.deltaX), Math.abs(e.deltaY));
    const way: [number, number] =
      Math.abs(e.deltaX) > Math.abs(e.deltaY)
        ? [Math.sign(e.deltaX), 0]
        : [0, Math.sign(e.deltaY)];
    // A step that moves less than half its size the last step's way turns to
    // another axis or reverses: the fingers on a new glide. A diagonal's
    // wobble between its axes keeps more than that.
    const along = last ? e.deltaX * last.way[0] + e.deltaY * last.way[1] : 0;
    if (
      last === null ||
      e.timeStamp - last.at > COAST_GAP_MS ||
      (step > 0 && along < step / 2)
    ) {
      coasting = false;
      run = 0;
      from = step;
    } else if (coasting) {
      coasting = step <= last.step * 1.5 + 1;
      run = 0;
      from = step;
    } else if (last.step >= 3 && step <= last.step && step >= last.step * 0.8) {
      run += 1;
      coasting = run >= COAST_RUN && step <= from * 0.9;
    } else {
      run = 0;
      from = step;
    }
    last = { step, way, at: e.timeStamp };
    return coasting;
  };
}
