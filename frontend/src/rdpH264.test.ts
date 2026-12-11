// Whether this page decodes a passed pipeline's H.264: a yes needs a decoder that
// gives the page's own stream back a picture for each unit, before the next unit
// is handed over, each in a layout the compositor reads and copied into shared
// memory. Anything else, a browser that throws included, is a no.
import assert from "node:assert/strict";
import { afterEach, test } from "node:test";
import { sayingLimitedRange } from "./h264Range.ts";
import {
  chooseRdpH264,
  convertsToLimited,
  decodesRdpH264,
  forDecoder,
  resetRdpH264ForTests,
} from "./rdpH264.ts";

interface Chunk {
  type: string;
  timestamp: number;
  data: Uint8Array;
}

/** What a browser's decoder does with the units it is handed. */
interface Browser {
  /** Whether it has a decoder for the configuration asked about. */
  takes: boolean;
  /**
   * When a unit's picture comes out: as the unit goes in, when the unit after it
   * does, or never.
   */
  gives: "each" | "late" | "none";
  /** How its pictures are laid out. */
  format: string;
  /** Whether a picture copies into shared memory. */
  copies: boolean;
  /** Whether it labels its pictures full range. */
  fullRange: boolean;
  /** The sample the stream's black comes back as. */
  black: number;
}

const page = globalThis as unknown as {
  VideoDecoder?: unknown;
  EncodedVideoChunk?: unknown;
};
const original = {
  VideoDecoder: page.VideoDecoder,
  EncodedVideoChunk: page.EncodedVideoChunk,
};

/** What the browser was asked, in order. */
let asked: VideoDecoderConfig[] = [];
/** The units handed to a decoder, in order. */
let chunks: Chunk[] = [];
/** The pictures decoders gave, and whether each was closed. */
let frames: { closed: boolean }[] = [];
/** The decoders made, and the state each was left in. */
let decoders: { state: string }[] = [];

/** A browser like `browser`, and the wait a test can afford for a picture. */
function browserWith(browser: Partial<Browser> = {}): void {
  const { takes, gives, format, copies, fullRange, black }: Browser = {
    takes: true,
    gives: "each",
    format: "NV12",
    copies: true,
    fullRange: true,
    black: 0,
    ...browser,
  };
  resetRdpH264ForTests(20);
  asked = [];
  chunks = [];
  frames = [];
  decoders = [];
  const picture = () => {
    const frame = {
      closed: false,
      format,
      colorSpace: { fullRange },
      visibleRect: { x: 0, y: 0, width: 1280, height: 800 },
      allocationSize: (options: { rect: { width: number; height: number } }) =>
        (options.rect.width * options.rect.height * 3) / 2,
      copyTo(
        destination: Uint8Array,
        options: { rect: { width: number; height: number } },
      ) {
        assert.deepEqual(
          [options.rect.width, options.rect.height, destination.length],
          [16, 16, 384],
        );
        if (!copies && destination.buffer instanceof SharedArrayBuffer) {
          return Promise.reject(new TypeError("not into shared memory"));
        }
        destination.fill(black, 0, 256);
        return Promise.resolve([
          { offset: 0, stride: 16 },
          { offset: 256, stride: 16 },
        ]);
      },
      close() {
        this.closed = true;
      },
    };
    frames.push(frame);
    return frame as unknown as VideoFrame;
  };
  page.VideoDecoder = class {
    static isConfigSupported(config: VideoDecoderConfig) {
      asked.push(config);
      return Promise.resolve({ supported: takes });
    }
    state = "unconfigured";
    output: (frame: VideoFrame) => void;
    constructor(init: { output: (frame: VideoFrame) => void }) {
      this.output = init.output;
      decoders.push(this);
    }
    configure() {
      this.state = "configured";
    }
    decode(chunk: Chunk) {
      chunks.push(chunk);
      if (gives === "each" || (gives === "late" && chunks.length > 1)) {
        queueMicrotask(() => this.output(picture()));
      }
    }
    close() {
      this.state = "closed";
    }
  };
  page.EncodedVideoChunk = class {
    type: string;
    timestamp: number;
    data: Uint8Array;
    constructor(init: Chunk) {
      this.type = init.type;
      this.timestamp = init.timestamp;
      this.data = init.data;
    }
  };
}

afterEach(() => {
  page.VideoDecoder = original.VideoDecoder;
  page.EncodedVideoChunk = original.EncodedVideoChunk;
  resetRdpH264ForTests();
});

/** The kinds of the NAL units in an Annex B access unit, in order. */
function nalKinds(unit: Uint8Array): number[] {
  const kinds: number[] = [];
  for (let at = 0; at + 3 < unit.length; at += 1) {
    if (unit[at] === 0 && unit[at + 1] === 0 && unit[at + 2] === 1) {
      kinds.push(unit[at + 3] & 0x1f);
    }
  }
  return kinds;
}

test("a browser whose decoder gives a picture for each unit, copied into shared memory, says yes", async () => {
  browserWith();
  assert.equal(await chooseRdpH264(), true);
  assert.equal(decodesRdpH264(), true);
  // For one picture a unit, and with no say in which decoder the browser uses.
  assert.deepEqual(asked, [
    {
      codec: "avc1.4d4020",
      optimizeForLatency: true,
      colorSpace: {
        primaries: "bt709",
        transfer: "iec61966-2-1",
        matrix: "bt709",
        fullRange: true,
      },
    },
  ]);
  assert.deepEqual(
    chunks.map((chunk) => chunk.type),
    ["key", "delta", "delta"],
  );
  assert.deepEqual(
    frames.map((frame) => frame.closed),
    [true, true, true],
  );
  assert.deepEqual(
    decoders.map((decoder) => decoder.state),
    ["closed"],
  );
  // Asked once: the answer is the page's for as long as it is loaded.
  await chooseRdpH264();
  assert.equal(chunks.length, 3);
});

test("the stream it is asked with is shaped like a host's", async () => {
  browserWith();
  await chooseRdpH264();
  // A delimiter at each unit, the parameter sets inline at the keyframe, and one
  // slice of the kind the unit is.
  assert.deepEqual(
    chunks.map((chunk) => nalKinds(chunk.data)),
    [
      [9, 7, 8, 5],
      [9, 1],
      [9, 1],
    ],
  );
  // The sequence parameter set names the codec string the decoder was asked for:
  // its profile, constraint and level bytes.
  const key = chunks[0].data;
  const sps = key.findIndex(
    (byte, at) => at >= 3 && key[at - 1] === 1 && (byte & 0x1f) === 7,
  );
  assert.equal(
    Array.from(key.subarray(sps + 1, sps + 4), (byte) =>
      byte.toString(16).padStart(2, "0"),
    ).join(""),
    "4d4020",
  );
  // And says it is full range, as a host's does: what a decoder that converts
  // the range is found by.
  assert.notDeepEqual(sayingLimitedRange(key), key);
});

test("a decoder that converts the stream's black to limited range, and says so, is found out and handed the host's stream saying limited range; one that only says so is not", async () => {
  // A keyframe of a Windows host's: its sequence parameter set says full range,
  // and the same set saying limited (h264Range.test.ts).
  const key = (set: string) =>
    Uint8Array.from([
      ...[0, 0, 0, 1, 0x09, 0x10],
      ...[0, 0, 0, 1, ...Buffer.from(set, "hex")],
      ...[0, 0, 0, 1, 0x65, 0x88],
    ]);
  const full = key("274d00209590050065b0144804c4b4011e1a30046d0e1924");
  const limited = key("274d00209590050065b0140804c4b4011e1a30046d0e1924");
  // Chrome's on an M4 Mac: black at 16, labelled limited range.
  browserWith({ fullRange: false, black: 16 });
  assert.equal(await chooseRdpH264(), true);
  assert.equal(convertsToLimited(), true);
  assert.deepEqual(forDecoder(full), limited);

  // Labelled limited range over the stream's own samples, as Chrome's on an M2
  // Max Mac was measured drawing: nothing to keep it from.
  browserWith({ fullRange: false, black: 0 });
  assert.equal(await chooseRdpH264(), true);
  assert.equal(convertsToLimited(), false);
  assert.equal(forDecoder(full), full);

  // Labelled full range: nothing found, whatever the samples.
  browserWith({ fullRange: true, black: 16 });
  assert.equal(await chooseRdpH264(), true);
  assert.equal(convertsToLimited(), false);

  // A page that cannot share memory has no region, but full screen plays the
  // stream as video there and needs the answer as much.
  browserWith({ fullRange: false, black: 16, copies: false });
  assert.equal(await chooseRdpH264(), false);
  assert.equal(convertsToLimited(), true);
});

test("a browser with no decoder for the stream says no", async () => {
  browserWith({ takes: false });
  assert.equal(await chooseRdpH264(), false);
  // Nothing was measured, and full screen may still be played: the stream is
  // handed over saying limited range, which no decoder converts.
  assert.equal(convertsToLimited(), null);
  const set = (hex: string) =>
    Uint8Array.from([0, 0, 0, 1, ...Buffer.from(hex, "hex")]);
  assert.deepEqual(
    forDecoder(set("274d00209590050065b0144804c4b4011e1a30046d0e1924")),
    set("274d00209590050065b0140804c4b4011e1a30046d0e1924"),
  );
  assert.equal(decodesRdpH264(), false);
  assert.deepEqual(chunks, [], "nothing was handed to a decoder it has not");
});

test("nor one whose decoder holds a picture back for the units after it", async () => {
  browserWith({ gives: "late" });
  assert.equal(await chooseRdpH264(), false);
  // The second unit was never handed over: the first gave no picture in time.
  assert.equal(chunks.length, 1);
  assert.deepEqual(
    decoders.map((decoder) => decoder.state),
    ["closed"],
  );

  browserWith({ gives: "none" });
  assert.equal(await chooseRdpH264(), false);
  assert.equal(chunks.length, 1);
});

test("nor one whose pictures the compositor cannot take, or that throws", async () => {
  browserWith({ copies: false });
  assert.equal(await chooseRdpH264(), false);
  assert.deepEqual(
    frames.map((frame) => frame.closed),
    [true],
  );

  browserWith({ format: "BGRX" });
  assert.equal(await chooseRdpH264(), false);
  assert.deepEqual(
    frames.map((frame) => frame.closed),
    [true],
  );

  resetRdpH264ForTests();
  page.VideoDecoder = undefined;
  assert.equal(await chooseRdpH264(), false);
});

test("the answer is not read before it is asked", () => {
  resetRdpH264ForTests();
  assert.throws(() => decodesRdpH264(), /before chooseRdpH264/);
});
