// The desktop decoder's liveness, driven against a fake `VideoDecoder`.
//
// What is pinned here is the one property the rest of the paint path assumes and
// WebCodecs does not promise: that `decode()` settles. A decoder that produces no
// output for a chunk — and raises no error about it — is a permanent session freeze
// if the promise it handed out is the paint worker's next `await`, because the worker
// draws one batch at a time, so no later frame ever comes along to shake the queue
// loose.
//
// Run with `bun test src/videoDecoder.test.ts` from frontend/.
import assert from "node:assert/strict";
import { afterEach, beforeEach, test } from "node:test";
import { adoptDecoderRange } from "./rdpH264.ts";
import {
  resetSoftwareDecodersForTests,
  type VideoDecoderLike,
  type VideoDecoderLikeInit,
} from "./softwareDecoder.ts";
import type { PageDecoding } from "./softwareSupport.ts";
import { createDesktopVideo, createVideoStream } from "./videoDecoder.ts";

/** A frame the fake decoder emitted, so a test can see it was handed over and closed. */
interface FakeFrame {
  tag: number;
  closed: boolean;
}

/** Every decoder built, newest last, so a test can drive one directly. */
let built: FakeDecoder[] = [];

// Silent by default: emitting nothing for a chunk is the failure being reproduced,
// so it is this fake's normal behaviour and `emit` is the explicit opposite.
class FakeDecoder {
  readonly output: (frame: unknown) => void;
  readonly chunks: { type: string; data: Uint8Array }[] = [];
  state = "unconfigured";
  configures = 0;
  closes = 0;

  constructor(init: {
    output: (frame: unknown) => void;
    error: (error: Error) => void;
  }) {
    this.output = init.output;
    built.push(this);
  }

  config: { colorSpace?: VideoColorSpaceInit } | undefined;

  configure(config: { colorSpace?: VideoColorSpaceInit }) {
    this.config = config;
    this.configures += 1;
    this.state = "configured";
  }

  decode(chunk: { type: string; data: Uint8Array }) {
    this.chunks.push(chunk);
  }

  close() {
    this.closes += 1;
    this.state = "closed";
  }

  /** One decoded picture, as the browser would deliver it. */
  emit(tag: number): FakeFrame {
    const frame: FakeFrame = { tag, closed: false };
    this.output({
      close() {
        frame.closed = true;
      },
      get tag() {
        return frame.tag;
      },
    });
    return frame;
  }
}

const globals = globalThis as unknown as {
  VideoDecoder: unknown;
  EncodedVideoChunk: unknown;
};

beforeEach(() => {
  built = [];
  globals.VideoDecoder = FakeDecoder;
  globals.EncodedVideoChunk = class {
    type: string;
    data: Uint8Array;
    constructor(init: { type: string; data: Uint8Array }) {
      this.type = init.type;
      this.data = init.data;
    }
  };
});

afterEach(() => {
  globals.VideoDecoder = undefined;
  globals.EncodedVideoChunk = undefined;
});

/** Which picture came back, through whatever shape the caller is typed to. */
const tagOf = (frame: unknown) => (frame as FakeFrame | null)?.tag;

const unit = (byte: number) => new Uint8Array([byte]);
const size = { w: 320, h: 240 };
// Short enough to wait out, and the reason the deadline is a parameter: the real
// one is a liveness backstop measured in seconds, not something to sleep through.
const STALL_MS = 10;
const afterStall = () => new Promise((resolve) => setTimeout(resolve, 30));

function streams() {
  const errors: string[] = [];
  const stalls: string[] = [];
  const table = createDesktopVideo(
    {
      onError: (reason) => errors.push(reason),
      onNeedsKeyframe: (reason) => stalls.push(reason),
    },
    STALL_MS,
  );
  table.setFormat({ decode: "avc1.640033" });
  return { table, errors, stalls, decoder: () => built[built.length - 1] };
}

test("a decode settles when its frame arrives", async () => {
  const s = streams();
  const frame = s.table.decode(size, unit(1), true);
  const emitted = s.decoder().emit(0xa1);
  assert.equal(tagOf(await frame), 0xa1);
  assert.equal(
    emitted.closed,
    false,
    "the caller owns the frame and closes it",
  );
  assert.deepEqual(s.stalls, [], "a decoder that answered has not stalled");
});

test("a decoder that answers nothing settles anyway, and asks for a keyframe", async () => {
  const s = streams();
  const frame = s.table.decode(size, unit(1), true);
  assert.equal(
    await frame,
    null,
    "the paint chain must not be left holding this",
  );
  assert.equal(
    s.decoder().closes,
    1,
    "a late frame could still resolve a later unit",
  );
  assert.equal(s.stalls.length, 1);
  assert.deepEqual(s.errors, [], "nothing here is a decoder error");
});

test("the stalled stream waits for its keyframe rather than erroring per frame", async () => {
  const s = streams();
  await s.table.decode(size, unit(1), true);
  const wedged = s.decoder();
  assert.equal(wedged.chunks.length, 1);
  // The stall threw the decoder away: reconfiguring the one that went quiet flushes
  // its wedged pipeline, and Chromium answers that flush with a second failure.
  assert.equal(wedged.closes, 1, "the quiet decoder was kept");

  // The frames still arriving for a stream whose chain was just cut. They are
  // expressed against pictures no decoder here has, so the fresh decoder they build
  // is handed nothing until the keyframe.
  assert.equal(await s.table.decode(size, unit(2), false), null);
  assert.equal(await s.table.decode(size, unit(3), false), null);
  const fresh = s.decoder();
  assert.notEqual(fresh, wedged, "the stalled decoder was reused");
  assert.equal(
    fresh.chunks.length,
    0,
    "deltas were handed to a decoder with no history",
  );

  // The repaint the stall asked for, and where the fresh decoder starts.
  const frame = s.table.decode(size, unit(4), true);
  assert.equal(fresh.chunks.length, 1);
  assert.equal(fresh.chunks[0].type, "key");
  fresh.emit(0xb2);
  assert.equal(tagOf(await frame), 0xb2);
  assert.equal(s.stalls.length, 1, "one stall, asked about once");
});

test("a unit that completes no picture settles to null, and the next picture is its own unit's", async () => {
  // A software decoder answers every unit, a none included.
  let init: VideoDecoderLikeInit | undefined;
  const stalls: string[] = [];
  const stream = createVideoStream(
    { decode: "hev1.4.10.L150.BE.8" },
    {
      onError: () => assert.fail("no error"),
      onNeedsKeyframe: (r) => stalls.push(r),
    },
    STALL_MS,
    (given) => {
      init = given;
      return new FakeDecoder(given as never) as unknown as VideoDecoderLike;
    },
  );
  const first = stream.decode(unit(1), 0, true);
  const second = stream.decode(unit(2), 1, false);
  init?.noPicture?.();
  assert.equal(await first, null);
  built[0].emit(0xc3);
  assert.equal(
    tagOf(await second),
    0xc3,
    "the picture landed on the wrong unit",
  );
  await afterStall();
  assert.deepEqual(stalls, [], "a none is an answer, not a stall");
});

test("closing settles what the decoder owes", async () => {
  const s = streams();
  const frame = s.table.decode(size, unit(1), true);
  s.table.close();
  assert.equal(await frame, null);
  assert.equal(s.decoder().closes, 1);
  // The wedged draw is already free; the backstop must not then fire on a table
  // that no longer has anything to say.
  await afterStall();
  assert.deepEqual(s.stalls, []);
});

test("a unit before its format is dropped without building a decoder", async () => {
  const table = createDesktopVideo(
    { onError: () => {}, onNeedsKeyframe: () => {} },
    STALL_MS,
  );
  const before = built.length;
  assert.equal(await table.decode(size, unit(1), true), null);
  assert.equal(built.length, before, "a unit with no format built a decoder");
});

test("a new picture size replaces the decoder", async () => {
  const s = streams();
  const first = s.table.decode(size, unit(1), true);
  const decoder = s.decoder();
  decoder.emit(0xa1);
  await first;

  const resized = s.table.decode({ w: 640, h: 480 }, unit(2), true);
  assert.notEqual(s.decoder(), decoder, "a resized picture reused the decoder");
  assert.equal(decoder.closes, 1);
  s.decoder().emit(0xb2);
  assert.equal(tagOf(await resized), 0xb2);
});

test("a stream is decoded by the page where the browser's own decoder does not take it, by the module that decodes it", async () => {
  // The decode workers made, by name: a software decoder starts its module's.
  const workers: string[] = [];
  const globals = globalThis as unknown as { Worker: unknown };
  const before = globals.Worker;
  globals.Worker = class {
    onmessage = null;
    onerror = null;
    constructor(_url: URL, options: { name: string }) {
      workers.push(options.name);
    }
    postMessage() {}
    terminate() {}
  };
  const HIGH = "avc1.640033";
  const BASELINE = "avc1.42C033";
  const HEVC = "hev1.4.10.L150.BE.8";
  const RUNS = { hevc: true };
  try {
    // The format, how the page decodes, then the worker started, or "browser"
    // for its own decoder, or null for a stream said and not decoded.
    const cases: [{ decode: string }, PageDecoding, string | null][] = [
      // H.264 is the browser's, at either profile: the page has no module for it.
      [{ decode: HIGH }, { runs: RUNS, nativeHevc: false }, "browser"],
      [{ decode: BASELINE }, { runs: RUNS, nativeHevc: false }, "browser"],
      // A Mac's HEVC is the page's where the browser's own decoder does not take it.
      [{ decode: HEVC }, { runs: RUNS, nativeHevc: false }, "hevc-decoder"],
      [{ decode: HEVC }, { runs: RUNS, nativeHevc: true }, "browser"],
      // The page's to decode with a module it cannot run: no other stands in.
      [{ decode: HEVC }, { runs: { hevc: false }, nativeHevc: false }, null],
    ];
    for (const [format, decoding, expected] of cases) {
      resetSoftwareDecodersForTests();
      const browsers = built.length;
      workers.length = 0;
      const errors: [string, boolean][] = [];
      const table = createDesktopVideo(
        {
          onError: (reason, recoverable) => errors.push([reason, recoverable]),
          onNeedsKeyframe: () => {},
        },
        STALL_MS,
        decoding,
      );
      table.setFormat(format);
      void table.decode(size, unit(1), true);
      void table.decode(size, unit(2), false);
      const which = JSON.stringify([format, decoding]);
      const software = expected !== null && expected !== "browser";
      assert.deepEqual(workers, software ? [expected] : [], which);
      assert.equal(
        built.length - browsers,
        expected === "browser" ? 1 : 0,
        which,
      );
      // Said once for the format, and as a refusal no keyframe repairs.
      // (This file's chunks are not ones a decode worker could be posted, so what
      // a software decoder then does with one is softwareDecoder.test.ts's.)
      if (!software) {
        assert.equal(errors.length, expected === null ? 1 : 0, which);
      }
      if (expected === null) {
        assert.equal(errors[0][1], false, which);
        assert.match(errors[0][0], /this page/, which);
      }
      table.close();
      resetSoftwareDecodersForTests();
    }
  } finally {
    globals.Worker = before;
  }
});

test("a format that names another stream replaces the decoder", async () => {
  const table = createDesktopVideo(
    { onError: () => {}, onNeedsKeyframe: () => {} },
    STALL_MS,
  );
  const decode = "hev1.4.10.L150.BE.8";
  table.setFormat({ decode });
  void table.decode(size, unit(1), true);
  const first = built[built.length - 1];
  table.setFormat({ decode });
  assert.equal(first.closes, 0, "the same format cost a decoder");
  table.setFormat({ decode: "hev1.4.10.L153.BE.8" });
  assert.equal(first.closes, 1);
  table.close();
});

test("a stream whose colour the gateway says is told it, and a picture labelled otherwise is put into it, in order", async () => {
  const RDP: VideoColorSpaceInit = {
    primaries: "bt709",
    transfer: "iec61966-2-1",
    matrix: "bt709",
    fullRange: true,
  };
  const BT601 = { ...RDP, matrix: "smpte170m" as const };
  // Chrome's hardware decoder on a Mac: limited range, whatever the stream is.
  const LIMITED = {
    primaries: "bt709",
    transfer: "bt709",
    matrix: "bt709",
    fullRange: false,
  } as const;
  const made: { tag: number; colorSpace: VideoColorSpaceInit }[] = [];
  const before = (globalThis as { VideoFrame?: unknown }).VideoFrame;
  (globalThis as { VideoFrame?: unknown }).VideoFrame = class {
    constructor(
      samples: Uint8Array,
      init: { colorSpace: VideoColorSpaceInit },
    ) {
      made.push({ tag: samples[0], colorSpace: init.colorSpace });
      Object.assign(this, { tag: samples[0], close() {} });
    }
  };
  try {
    const table = createDesktopVideo(
      { onError: () => {}, onNeedsKeyframe: () => {} },
      STALL_MS,
    );
    table.setFormat({ decode: "avc1.4d4020", colour: RDP });
    const pictures = [1, 2, 3].map((byte) =>
      table.decode(size, unit(byte), byte === 1),
    );
    const decoder = built[built.length - 1];
    assert.deepEqual(decoder.config?.colorSpace, RDP);
    const closed: number[] = [];
    // Mislabelled, labelled, mislabelled: the copies are slower than the
    // picture handed straight on, which still comes back in its place.
    for (const [tag, colorSpace] of [
      [0xa1, BT601],
      [0xa2, RDP],
      [0xa3, LIMITED],
    ] as const) {
      decoder.output({
        tag,
        format: "I420",
        colorSpace,
        visibleRect: { x: 0, y: 0, width: 320, height: 240 },
        displayWidth: 320,
        displayHeight: 240,
        timestamp: 0,
        allocationSize: () => 1,
        copyTo: async (into: Uint8Array) => {
          await new Promise((resolve) => setTimeout(resolve, 5));
          into[0] = tag;
          return [];
        },
        close: () => closed.push(tag),
      });
    }
    assert.deepEqual(
      (await Promise.all(pictures)).map(tagOf),
      [0xa1, 0xa2, 0xa3],
    );
    assert.deepEqual(made, [
      { tag: 0xa1, colorSpace: RDP },
      { tag: 0xa3, colorSpace: RDP },
    ]);
    assert.deepEqual(closed, [0xa1, 0xa3], "each mislabelled one is let go");
    table.close();
  } finally {
    (globalThis as { VideoFrame?: unknown }).VideoFrame = before;
  }
});

test("an RDP host's stream goes to a decoder found converting its range saying limited range, and no other stream does", () => {
  // A Windows host's sequence parameter set, saying full range and saying
  // limited (h264Range.test.ts).
  const full = "274d00209590050065b0144804c4b4011e1a30046d0e1924";
  const limited = "274d00209590050065b0140804c4b4011e1a30046d0e1924";
  const key = (set: string) =>
    Uint8Array.from([
      ...[0, 0, 0, 1, 0x09, 0x10],
      ...[0, 0, 0, 1, ...Buffer.from(set, "hex")],
      ...[0, 0, 0, 1, 0x28, 0xee, 0x3c, 0x80],
      ...[0, 0, 0, 1, 0x65, 0x88],
    ]);
  const handed = (format: { decode: string; colour?: VideoColorSpaceInit }) => {
    const table = createDesktopVideo(
      { onError: () => {}, onNeedsKeyframe: () => {} },
      STALL_MS,
    );
    table.setFormat(format);
    void table.decode(size, key(full), true);
    const [chunk] = built[built.length - 1].chunks;
    table.close();
    return Buffer.from(chunk.data).toString("hex");
  };
  const RDP = { decode: "avc1.4d4020", colour: { fullRange: true } };
  const asItCame = Buffer.from(key(full)).toString("hex");
  adoptDecoderRange(false);
  assert.equal(handed(RDP), asItCame, "a decoder found not converting");
  adoptDecoderRange(true);
  try {
    assert.equal(handed(RDP), Buffer.from(key(limited)).toString("hex"));
    assert.equal(
      handed({ decode: "avc1.640033" }),
      asItCame,
      "a Mac's or wlshare's stream names no colour",
    );
  } finally {
    adoptDecoderRange(null);
  }
});
