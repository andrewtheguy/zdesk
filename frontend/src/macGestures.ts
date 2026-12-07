// A trackpad's gestures, for a session that takes them as a Mac's own (the
// `gestures` flag of `remoteOs`): a smart zoom, a pinch and a rotation. Any
// other session is sent a pinch as the wheel it came as, and this is not asked.
// A glide's coasting after the fingers lift, which Chromium marks `momentum`,
// is sent as `coast` by the wheel handler in useRemoteDesktop.ts.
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
  // Chromium's and WebKit's non-standard wheel ticks: one either way for each
  // pinch update, none for a double-tap.
  wheelDeltaY?: number;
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
      // A pinch update whose coalesced scale is exactly 1 has no distance too,
      // but a tick.
      if (e.deltaX === 0 && e.deltaY === 0 && !e.wheelDeltaY) {
        endPinch();
        send({ type: "smartZoom" });
        return true;
      }
      // A pinch update coalesced to a scale of 1 moves nothing: it keeps a
      // pinch open going, and opens none.
      if (e.deltaY !== 0) {
        step("magnify", Math.exp(-e.deltaY / 100) - 1);
      } else if (!pinch) {
        return true;
      }
      pinch = true;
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
