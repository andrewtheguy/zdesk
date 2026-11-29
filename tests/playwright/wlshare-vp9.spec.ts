// What a `wlshare` session started with VP9 4:4:4 (alpha) puts on its sockets,
// and what the page does with it: wlshare's video of the whole desktop in VP9,
// profile 1, passed as the session's video stream and decoded by the browser's
// own `VideoDecoder`.
//
// Everything asserted is decided by the system and not by a machine's timing: the
// picture the gateway says the session passes, the stream's announcement, the
// records' own framing and keyframe flags against each frame's own header, the
// acknowledgments the page sends once its paint worker has painted a batch, and
// the DOM's account of an error. Nothing here looks at a pixel. A VIDEO record is
// parsed here for itself, from src/protocol.rs's layout, and a VP9 frame's first
// byte from the bitstream's.
//
// It needs a gateway whose local config names a `wlshare` target, on a browser
// whose decoder takes VP9 at 4:4:4, which Chromium's does. Nothing has to move
// on the desktop: a still one is sent a keyframe and the frames that settle it.
//
//     ZDESK_PLAYWRIGHT_WLSHARE_TARGET=sway \
//     bunx playwright test '/wlshare-vp9\.spec\.ts$'
import { expect, type Page, test } from "@playwright/test";

import { leaveSession, logInAndConnectTo, returnToPicker } from "./support";

/// The opt-in, and the target's name in one.
const TARGET = process.env.ZDESK_PLAYWRIGHT_WLSHARE_TARGET;

/// What every session here is started with.
const VP9 = { passthrough: "wlshare-vp9" } as const;

/// The wire, copied from src/protocol.rs rather than imported from the SPA.
const BATCH_FRAME_KIND = 0x02;
const BATCH_HEADER_LEN = 8;
const OP_VIDEO = 0x03;
const VIDEO_HEADER_LEN = 10;
const VIDEO_KEYFRAME = 0x01;

interface Unit {
  w: number;
  h: number;
  keyframe: boolean;
  /** The frame's first byte: its marker, its profile and its type. */
  first: number;
}

interface Batch {
  sequence: number;
  units: Unit[];
  /** Whether the records exactly filled the frame and were all VIDEO. */
  exact: boolean;
}

function parseBatch(payload: Buffer): Batch {
  const units: Unit[] = [];
  let at = BATCH_HEADER_LEN;
  let exact = true;
  while (at < payload.length) {
    if (
      payload.readUInt8(at) !== OP_VIDEO ||
      at + VIDEO_HEADER_LEN > payload.length
    ) {
      exact = false;
      break;
    }
    const flags = payload.readUInt8(at + 1);
    const length = payload.readUInt32LE(at + 6);
    const start = at + VIDEO_HEADER_LEN;
    if (length === 0 || start + length > payload.length) {
      exact = false;
      break;
    }
    units.push({
      w: payload.readUInt16LE(at + 2),
      h: payload.readUInt16LE(at + 4),
      keyframe: (flags & VIDEO_KEYFRAME) !== 0,
      first: payload.readUInt8(start),
    });
    at = start + length;
  }
  return {
    sequence: payload.readUInt32LE(4),
    units,
    exact: exact && at === payload.length,
  };
}

interface Seen {
  /** Every control message's `type`, in arrival order, from both sockets. */
  controlTypes: string[];
  /** What `connected` says the session passes, and how it describes itself. */
  passthrough?: string | null;
  render?: string;
  /** Every `videoFormat`'s `decode`. */
  formats: string[];
  /** The display socket's batches, since it last attached. */
  batches: Batch[];
  /** How many of `batches` had come when the stream was last announced. */
  formatAt: number | null;
  acknowledged: number[];
}

/// Watch both sockets, registered before navigation.
function watch(page: Page): Seen {
  const seen: Seen = {
    controlTypes: [],
    formats: [],
    batches: [],
    formatAt: null,
    acknowledged: [],
  };
  const control = (text: string) => {
    const message = JSON.parse(text);
    if (typeof message.type !== "string") {
      return;
    }
    seen.controlTypes.push(message.type);
    if (message.type === "connected") {
      seen.passthrough = message.passthrough;
      seen.render = message.render;
    }
    if (message.type === "videoFormat") {
      seen.formats.push(message.decode);
      seen.formatAt = seen.batches.length;
    }
  };
  page.on("websocket", (ws) => {
    const url = new URL(ws.url());
    if (url.pathname === "/ws") {
      ws.on("framereceived", ({ payload }) => {
        if (typeof payload === "string") {
          control(payload);
        }
      });
      return;
    }
    if (url.pathname !== "/ws/display") {
      return;
    }
    // A display socket is an attachment of its own, numbered from one.
    seen.batches = [];
    seen.formatAt = null;
    seen.acknowledged = [];
    ws.on("framesent", ({ payload }) => {
      if (typeof payload !== "string") {
        return;
      }
      const message = JSON.parse(payload);
      if (message.type === "paintAck") {
        seen.acknowledged.push(message.sequence);
      }
    });
    ws.on("framereceived", ({ payload }) => {
      if (typeof payload === "string") {
        control(payload);
        return;
      }
      if (payload.readUInt8(0) === BATCH_FRAME_KIND) {
        seen.batches.push(parseBatch(payload));
      }
    });
  });
  return seen;
}

/// The batches since the stream was last announced.
const announced = (seen: Seen): Batch[] =>
  seen.formatAt === null ? [] : seen.batches.slice(seen.formatAt);
const units = (seen: Seen): Unit[] => announced(seen).flatMap((b) => b.units);
/// Whether the page has painted a batch of the stream as last announced.
const paintsAnnounced = (seen: Seen): boolean =>
  announced(seen).some((batch) => seen.acknowledged.includes(batch.sequence));

/// Whether every unit is what the page was promised: a VP9 frame of profile 1
/// that is shown and shows none sent before, the keyframe flag on exactly the
/// frames whose own header says a decoder can start there.
function checkUnits(seen: Seen) {
  for (const batch of announced(seen)) {
    expect(
      batch.exact,
      "records must be VIDEO and exactly fill the frame",
    ).toBe(true);
  }
  const all = units(seen);
  expect(all.length).toBeGreaterThan(0);
  expect(all[0].keyframe, "the stream starts at a keyframe").toBe(true);
  const [{ w, h }] = all;
  for (const unit of all) {
    // The marker, then the profile's low bit set and its high bit clear.
    expect(unit.first >> 4, "a VP9 frame of profile 1").toBe(0b1010);
    expect(unit.first & 0b1000, "shows no frame sent before").toBe(0);
    expect(unit.first & 0b0010, "is shown").toBe(0b0010);
    expect(unit.keyframe).toBe((unit.first & 0b0100) === 0);
    // Every frame is the whole desktop.
    expect([unit.w, unit.h]).toEqual([w, h]);
  }
}

test.describe("a wlshare target started with VP9 4:4:4", () => {
  // A session's connect, and a keyframe of a whole desktop coded in software,
  // are each seconds.
  test.describe.configure({ timeout: 90_000 });

  test.skip(
    !TARGET,
    "set ZDESK_PLAYWRIGHT_WLSHARE_TARGET=<target> against a gateway with a live wlshare target",
  );

  test.afterEach(async ({ page }) => {
    await leaveSession(page);
  });

  test("is sent wlshare's video as VP9, and paints it with the browser's own decoder", async ({
    page,
  }) => {
    const seen = watch(page);
    await logInAndConnectTo(page, TARGET ?? "", "", VP9);

    await expect
      .poll(() => seen.passthrough, { timeout: 20_000 })
      .toBe("wlshare-vp9");
    expect(seen.render).toBe("VP9 video at 4:4:4");
    await expect
      .poll(() => paintsAnnounced(seen), { timeout: 20_000 })
      .toBe(true);

    // Announced as the keyframe's header says: profile 1, a level, eight bits
    // at 4:4:4, BT.601 at studio swing. Never tiles, and never H.264.
    expect(seen.formats.length).toBeGreaterThan(0);
    for (const decode of seen.formats) {
      expect(decode).toMatch(/^vp09\.01\.\d\d\.08\.03\.06\.06\.06\.00$/);
    }
    expect(seen.controlTypes).not.toContain("tilesStart");
    checkUnits(seen);
    await expect(page.getByRole("alert")).toHaveCount(0);

    await returnToPicker(page);
  });

  test("resumes a page that comes back, from a keyframe", async ({ page }) => {
    const seen = watch(page);
    await logInAndConnectTo(page, TARGET ?? "", "", VP9);
    await expect
      .poll(() => paintsAnnounced(seen), { timeout: 20_000 })
      .toBe(true);

    // The same session, reattached: the stream announced again and started
    // again at a keyframe, which wlshare was asked for.
    const before = seen.controlTypes.length;
    seen.batches = [];
    seen.formatAt = null;
    seen.acknowledged = [];
    await page.reload();
    await expect(page.getByRole("button", { name: "Open menu" })).toBeVisible({
      timeout: 20_000,
    });
    await expect
      .poll(() => paintsAnnounced(seen), { timeout: 20_000 })
      .toBe(true);
    const after = seen.controlTypes.slice(before);
    expect(after).toContain("connected");
    expect(after).toContain("videoFormat");
    expect(after).not.toContain("picker");
    checkUnits(seen);
    await expect(page.getByRole("alert")).toHaveCount(0);

    await returnToPicker(page);
  });
});
