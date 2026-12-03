// What a `wlshare` session started with Video 4:4:4 (alpha) puts on its sockets,
// and what the page does with it: wlshare's video at 4:4:4 in three planes, each
// plane an H.264 stream at 4:2:0 of its own, passed as a unit a plane, decoded by
// a `VideoDecoder` a plane and put back together on the WebGL canvas over the
// desktop's.
//
// Everything asserted is decided by the system and not by a machine's timing: the
// picture the gateway says the session passes, the stream's announcement, the
// records' own framing, plane and keyframe flags, the decoders the paint worker
// configured and the planes it uploaded and drew, and the DOM's account of an
// error. Nothing here looks at a pixel. A VIDEO record is parsed here for itself,
// from src/protocol.rs's layout.
//
// An acknowledgment is not what says a frame was painted: the paint worker
// acknowledges every batch it was handed, one that drew nothing among them,
// since the acknowledgment is the gateway's send window. So the paint worker is
// asked itself, of the planes it uploaded and the draws it made
// (`observePainter`).
//
// It needs a gateway whose local config names a `wlshare` target, on a browser
// whose decoder takes wlshare's H.264 and that has WebGL 2, which Chromium does.
// The target's wlshare is to have no encoding agent on a Mac: one that has sends
// a browser that decodes HEVC one HEVC stream in place of the three planes,
// which this does not test.
// Nothing has to move on the desktop: a still one is sent a keyframe of all three
// planes and the frames that settle it.
//
//     ZDESK_PLAYWRIGHT_WLSHARE_TARGET=sway \
//     bunx playwright test '/wlshare-444\.spec\.ts$'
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
const PLANES = { passthrough: "wlshare-444" } as const;

/// The paint worker's script, as the build names it (desktopPainter.ts).
const PAINT_WORKER = "**/desktopPainter.worker-*.js";

/// The wire, copied from src/protocol.rs rather than imported from the SPA.
const BATCH_FRAME_KIND = 0x02;
const BATCH_HEADER_LEN = 8;
const OP_VIDEO = 0x03;
const VIDEO_HEADER_LEN = 10;
const VIDEO_KEYFRAME = 0x01;
const VIDEO_PLANE = 0x20;
const VIDEO_PART_INDEX = 0x0c;
const VIDEO_PART_ENDS = 0x10;

interface Unit {
  w: number;
  h: number;
  keyframe: boolean;
  /** The plane's number, or null for a unit with no plane bit. */
  plane: number | null;
  ends: boolean;
  /** Whether the unit opens with an Annex B start code. */
  annexB: boolean;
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
      plane:
        (flags & VIDEO_PLANE) !== 0 ? (flags & VIDEO_PART_INDEX) >> 2 : null,
      ends: (flags & VIDEO_PART_ENDS) !== 0,
      annexB: payload.readUInt32BE(start) === 1,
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
        seen.batches.push(parseBatch(payload));
      }
    });
  });
  return seen;
}

/// A decoded picture the paint worker uploaded into a WebGL texture: its
/// texture unit, which is its plane's, and its size.
interface Uploaded {
  unit: number;
  w: number;
  h: number;
}

/// What a paint worker says of itself.
interface Painter {
  /** The paint worker of the page as it is now: a reload makes another. */
  worker: Worker | undefined;
}

/// Have every paint worker of `page` keep a record of the configurations its
/// `VideoDecoder`s were given, of every decoded picture, a `VideoFrame`, a
/// WebGL texture took, by the texture unit it went to, and of the draws on a
/// WebGL canvas that returned. Registered before navigation. Nothing of the
/// worker is changed: its decoders and its canvas are called through as they
/// were.
async function observePainter(page: Page): Promise<Painter> {
  await page.context().route(PAINT_WORKER, async (route) => {
    const response = await route.fetch();
    const observing = `{
      const configured = [];
      const uploaded = [];
      let draws = 0;
      const configure = VideoDecoder.prototype.configure;
      VideoDecoder.prototype.configure = function (config) {
        configured.push(config.codec);
        return configure.call(this, config);
      };
      const gl = WebGL2RenderingContext.prototype;
      const texImage2D = gl.texImage2D;
      gl.texImage2D = function (...args) {
        const done = texImage2D.apply(this, args);
        const image = args[args.length - 1];
        if (image instanceof VideoFrame) {
          const unit = this.getParameter(this.ACTIVE_TEXTURE) - this.TEXTURE0;
          uploaded.push({ unit, w: image.displayWidth, h: image.displayHeight });
        }
        return done;
      };
      const drawArrays = gl.drawArrays;
      gl.drawArrays = function (...args) {
        const done = drawArrays.apply(this, args);
        draws += 1;
        return done;
      };
      globalThis.decodersConfigured = () => configured;
      globalThis.planesUploaded = () => uploaded;
      globalThis.planesDrawn = () => draws;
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

/// What `worker` has said of itself, or nothing where it has gone.
async function asked<T>(
  worker: Worker | undefined,
  what: "decodersConfigured" | "planesUploaded" | "planesDrawn",
  none: T,
): Promise<T> {
  try {
    return (
      ((await worker?.evaluate(
        (name) =>
          (globalThis as unknown as Record<string, () => unknown>)[name]?.(),
        what,
      )) as T | undefined) ?? none
    );
  } catch {
    return none;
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

/// Wait for every plane of the stream as last announced to reach a texture of
/// its own on `painter`'s worker as it is now, and a draw after them, and hold
/// what that worker decoded to the H.264 the session passes: three decoders
/// configured, each for wlshare's High profile, and every picture uploaded the
/// desktop's size.
async function expectPlanesPainted(painter: Painter, seen: Seen) {
  const size = () => {
    const [unit] = units(seen);
    return unit ? `${unit.w}x${unit.h}` : null;
  };
  await expect
    .poll(
      async () => {
        const uploaded = await asked<Uploaded[]>(
          painter.worker,
          "planesUploaded",
          [],
        );
        const planes = new Set(
          uploaded
            .filter((picture) => `${picture.w}x${picture.h}` === size())
            .map((picture) => picture.unit),
        );
        const draws = await asked(painter.worker, "planesDrawn", 0);
        return planes.size === 3 && draws > 0;
      },
      { timeout: 20_000 },
    )
    .toBe(true);
  const configured = await asked<string[]>(
    painter.worker,
    "decodersConfigured",
    [],
  );
  expect(configured.length).toBeGreaterThanOrEqual(3);
  for (const codec of configured) {
    expect(codec).toMatch(/^avc1\.64/);
  }
  for (const picture of await asked<Uploaded[]>(
    painter.worker,
    "planesUploaded",
    [],
  )) {
    expect([0, 1, 2]).toContain(picture.unit);
  }
}

/// Whether every unit is what the page was promised: a plane's access unit,
/// Annex B, every frame `Y` first and the planes in order, its last marked, and
/// a keyframe all three planes.
function checkUnits(seen: Seen) {
  for (const batch of announced(seen)) {
    expect(
      batch.exact,
      "records must be VIDEO and exactly fill the frame",
    ).toBe(true);
  }
  const all = units(seen);
  expect(all.length).toBeGreaterThan(0);
  const [{ w, h }] = all;
  let frame: Unit[] = [];
  const frames: Unit[][] = [];
  for (const unit of all) {
    expect(unit.plane, "every unit is a plane's").not.toBeNull();
    expect(unit.annexB, "an Annex B access unit").toBe(true);
    expect([unit.w, unit.h], "every frame is the whole desktop").toEqual([
      w,
      h,
    ]);
    frame.push(unit);
    if (unit.ends) {
      frames.push(frame);
      frame = [];
    }
  }
  expect(frame, "the last frame ends").toEqual([]);
  for (const [index, planes] of frames.entries()) {
    const numbers = planes.map((unit) => unit.plane);
    expect(numbers[0], "a frame starts at Y").toBe(0);
    expect([...numbers].sort(), "in order, each once").toEqual(numbers);
    expect(new Set(numbers).size).toBe(numbers.length);
    const keyframe = planes[0].keyframe;
    if (index === 0) {
      expect(keyframe, "the stream starts at a keyframe").toBe(true);
    }
    for (const unit of planes) {
      expect(unit.keyframe, "a keyframe is one of every plane").toBe(keyframe);
    }
    if (keyframe) {
      expect(numbers).toEqual([0, 1, 2]);
    }
  }
}

test.describe("a wlshare target started with Video 4:4:4", () => {
  // A session's connect, and a keyframe of three planes of a whole desktop, are
  // each seconds.
  test.describe.configure({ timeout: 90_000 });

  test.skip(
    !TARGET,
    "set ZDESK_PLAYWRIGHT_WLSHARE_TARGET=<target> against a gateway with a live wlshare target",
  );

  test.afterEach(async ({ page }) => {
    await page.context().unrouteAll();
    await leaveSession(page);
  });

  test("is sent wlshare's video in three planes, and puts them together on the GPU", async ({
    page,
  }) => {
    const painter = await observePainter(page);
    const seen = watch(page);
    await logInAndConnectTo(page, TARGET ?? "", "", PLANES);

    await expect
      .poll(() => seen.passthrough, { timeout: 20_000 })
      .toBe("wlshare-444");
    expect(seen.render).toBe("video at 4:4:4");
    await expect
      .poll(() => acknowledgesAnnounced(seen), { timeout: 20_000 })
      .toBe(true);
    await expectPlanesPainted(painter, seen);

    // Announced as wlshare's H.264, every plane's the same. Never tiles.
    expect(seen.formats.length).toBeGreaterThan(0);
    for (const decode of seen.formats) {
      expect(decode).toMatch(/^avc1\.64/);
    }
    expect(seen.controlTypes).not.toContain("tilesStart");
    checkUnits(seen);
    await expect(page.getByRole("alert")).toHaveCount(0);

    await returnToPicker(page);
  });

  test("resumes a page that comes back, from a keyframe of all three", async ({
    page,
  }) => {
    const painter = await observePainter(page);
    const seen = watch(page);
    await logInAndConnectTo(page, TARGET ?? "", "", PLANES);
    await expectPlanesPainted(painter, seen);

    // The same session, reattached: the stream announced again and started
    // again at a keyframe of every plane, put together by the paint worker of
    // the page that came back, which has drawn nothing yet.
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
    await expectPlanesPainted(painter, seen);
    const after = seen.controlTypes.slice(before);
    expect(after).toContain("connected");
    expect(after).toContain("videoFormat");
    expect(after).not.toContain("picker");
    checkUnits(seen);
    await expect(page.getByRole("alert")).toHaveCount(0);

    await returnToPicker(page);
  });
});
