// What a `wlshare` session started with VP9 4:4:4 (alpha) puts on its sockets,
// and what the page does with it: wlshare's video of the whole desktop in VP9,
// profile 1, passed as the session's video stream and decoded by the browser's
// own `VideoDecoder`.
//
// Everything asserted is decided by the system and not by a machine's timing: the
// picture the gateway says the session passes, the stream's announcement, the
// records' own framing and keyframe flags against each frame's own header, what
// the paint worker's decoder was configured with and the pictures of it that the
// painter drew on the desktop's canvas, and the DOM's account of an error.
// Nothing here looks at a pixel. A VIDEO record is parsed here for itself, from
// src/protocol.rs's layout, and a VP9 frame's first byte from the bitstream's.
//
// An acknowledgment is not what says a frame was painted: the paint worker
// acknowledges every batch it was handed, one that drew nothing among them,
// since the acknowledgment is the gateway's send window. So the paint worker is
// asked itself, of the draws it made (`observePainter`).
//
// It needs a gateway whose local config names a `wlshare` target, on a browser
// whose decoder takes VP9 at 4:4:4, which Chromium's does. Nothing has to move
// on the desktop: a still one is sent a keyframe and the frames that settle it.
//
//     ZDESK_PLAYWRIGHT_WLSHARE_TARGET=sway \
//     bunx playwright test '/wlshare-vp9\.spec\.ts$'
import { expect, type Page, test, type Worker } from "@playwright/test";

import {
  gatewayUrl,
  leaveSession,
  logInAndConnectTo,
  returnToPicker,
} from "./support";

/// The opt-in, and the target's name in one.
const TARGET = process.env.ZDESK_PLAYWRIGHT_WLSHARE_TARGET;

/// What every session here is started with.
const VP9 = { passthrough: "wlshare-vp9" } as const;

/// The paint worker's script, as the build names it (desktopPainter.ts).
const PAINT_WORKER = "**/desktopPainter.worker-*.js";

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
  /** The size of every unit this page was sent, as `WxH`: a resize brings another. */
  sizes: Set<string>;
  acknowledged: number[];
}

/// Watch both sockets, registered before navigation.
function watch(page: Page): Seen {
  const seen: Seen = {
    controlTypes: [],
    formats: [],
    batches: [],
    formatAt: null,
    sizes: new Set(),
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
    const url = gatewayUrl(ws.url());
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
        const batch = parseBatch(payload);
        seen.batches.push(batch);
        for (const unit of batch.units) {
          seen.sizes.add(`${unit.w}x${unit.h}`);
        }
      }
    });
  });
  return seen;
}

/// A decoded picture the painter drew on the desktop's canvas, as the paint
/// worker saw it: its layout, and the size it is shown at.
interface Drawn {
  format: string | null;
  w: number;
  h: number;
}

/// What a paint worker says of itself.
interface Painter {
  /** The paint worker of the page as it is now: a reload makes another. */
  worker: Worker | undefined;
}

/// Have every paint worker of `page` keep a record of the configurations its
/// `VideoDecoder`s were given and of every decoded picture, a `VideoFrame`, the
/// canvas took in a draw that returned, on a canvas of its own, which is where
/// the painter puts the desktop's stream.
/// Registered before navigation. Nothing of the worker is changed: its decoder
/// and its canvas are called through as they were.
async function observePainter(page: Page): Promise<Painter> {
  await page.context().route(PAINT_WORKER, async (route) => {
    const response = await route.fetch();
    const observing = `{
      const configured = [];
      const drawn = [];
      const configure = VideoDecoder.prototype.configure;
      VideoDecoder.prototype.configure = function (config) {
        configured.push(config.codec);
        return configure.call(this, config);
      };
      const drawImage = OffscreenCanvasRenderingContext2D.prototype.drawImage;
      OffscreenCanvasRenderingContext2D.prototype.drawImage = function (image, ...rest) {
        // Recorded once the canvas has taken it: a draw that throws drew nothing.
        const done = drawImage.call(this, image, ...rest);
        if (image instanceof VideoFrame) {
          drawn.push({ format: image.format, w: image.displayWidth, h: image.displayHeight });
        }
        return done;
      };
      globalThis.decodersConfigured = () => configured;
      globalThis.picturesDrawn = () => drawn;
    }\n`;
    await route.fulfill({
      response,
      body: observing + (await response.text()),
    });
  });
  const painter: Painter = { worker: undefined };
  page.on("worker", (made) => {
    if (/desktopPainter\.worker/.test(made.url())) {
      painter.worker = made;
    }
  });
  return painter;
}

/// The decoded pictures `worker` has drawn, or none where it has gone.
async function picturesDrawn(worker: Worker | undefined): Promise<Drawn[]> {
  try {
    return (
      (await worker?.evaluate(() =>
        (globalThis as { picturesDrawn?: () => Drawn[] }).picturesDrawn?.(),
      )) ?? []
    );
  } catch {
    return [];
  }
}

/// Wait for a decoded picture of the stream as last announced to reach the
/// painter, on `painter`'s worker as it is now, and hold what that worker decoded
/// and drew to the VP9 the session passes: every decoder configured for profile
/// 1 at 4:4:4, and every picture drawn a 4:4:4 one the size of a unit the page
/// was sent, the desktop's as it opened or as the session then sized it.
async function expectVp9Painted(painter: Painter, seen: Seen) {
  const current = () => {
    const [unit] = units(seen);
    return unit ? `${unit.w}x${unit.h}` : null;
  };
  await expect
    .poll(
      async () =>
        (await picturesDrawn(painter.worker)).some(
          (picture) =>
            picture.format === "I444" &&
            `${picture.w}x${picture.h}` === current(),
        ),
      { timeout: 20_000 },
    )
    .toBe(true);
  const configured = await painter.worker?.evaluate(() =>
    (
      globalThis as { decodersConfigured?: () => string[] }
    ).decodersConfigured?.(),
  );
  expect(configured?.length).toBeGreaterThan(0);
  for (const codec of configured ?? []) {
    expect(codec).toMatch(/^vp09\.01\.\d\d\.08\.03\.06\.06\.06\.00$/);
  }
  for (const picture of await picturesDrawn(painter.worker)) {
    expect(picture.format).toBe("I444");
    expect([...seen.sizes]).toContain(`${picture.w}x${picture.h}`);
  }
}

/// The batches since the stream was last announced.
const announced = (seen: Seen): Batch[] =>
  seen.formatAt === null ? [] : seen.batches.slice(seen.formatAt);
const units = (seen: Seen): Unit[] => announced(seen).flatMap((b) => b.units);
/// Whether the page has acknowledged a batch of the stream as last announced,
/// which says its paint worker was handed one, not that it drew anything.
const acknowledgesAnnounced = (seen: Seen): boolean =>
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
    await page.context().unrouteAll();
    await leaveSession(page);
  });

  test("is sent wlshare's video as VP9, and paints it with the browser's own decoder", async ({
    page,
  }) => {
    const painter = await observePainter(page);
    const seen = watch(page);
    await logInAndConnectTo(page, TARGET ?? "", "", VP9);

    await expect
      .poll(() => seen.passthrough, { timeout: 20_000 })
      .toBe("wlshare-vp9");
    expect(seen.render).toBe("VP9 video at 4:4:4");
    await expect
      .poll(() => acknowledgesAnnounced(seen), { timeout: 20_000 })
      .toBe(true);
    // The browser's own decoder made a picture of the stream, and the painter
    // drew it.
    await expectVp9Painted(painter, seen);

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
    const painter = await observePainter(page);
    const seen = watch(page);
    await logInAndConnectTo(page, TARGET ?? "", "", VP9);
    await expectVp9Painted(painter, seen);

    // The same session, reattached: the stream announced again and started
    // again at a keyframe, which wlshare was asked for, and painted by the
    // paint worker of the page that came back, which has drawn nothing yet.
    const before = seen.controlTypes.length;
    const left = painter.worker;
    seen.batches = [];
    seen.formatAt = null;
    seen.acknowledged = [];
    await page.reload();
    await expect(page.getByRole("button", { name: "Open menu" })).toBeVisible({
      timeout: 20_000,
    });
    await expect
      .poll(() => painter.worker !== left && acknowledgesAnnounced(seen), {
        timeout: 20_000,
      })
      .toBe(true);
    await expectVp9Painted(painter, seen);
    const after = seen.controlTypes.slice(before);
    expect(after).toContain("connected");
    expect(after).toContain("videoFormat");
    expect(after).not.toContain("picker");
    checkUnits(seen);
    await expect(page.getByRole("alert")).toHaveCount(0);

    await returnToPicker(page);
  });
});
