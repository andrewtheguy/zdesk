// Whether wlshare's HEVC at 4:4:4 is asked for of this browser: only where its own
// decoder takes it and what a page draws of a picture it decoded has its colour whole.
import assert from "node:assert/strict";
import { test } from "node:test";
import { resetAppleMediaForTests } from "./appleMedia.ts";
import {
  askHevcColour,
  halvesHevcColour,
  keepsHevcColour,
  resetHevcColourForTests,
} from "./hevcColour.ts";

/**
 * What a fake decoder does with the stripes: hands them back whole, as Chrome does
 * and WebKit from 327385@main; halved, as WebKit did before it; fails them; gives no
 * picture; never answers; or refuses HEVC at 4:4:4 in the first place.
 */
type Behaviour =
  | "whole"
  | "halved"
  | "fails"
  | "empty"
  | "silent"
  | "unsupported";

interface FakeFrame {
  red: (column: number) => number;
  close(): void;
}

interface FakeInit {
  output: (frame: FakeFrame) => void;
  error: (e: unknown) => void;
}

const scope = globalThis as Record<string, unknown>;
const FAKED = ["VideoDecoder", "EncodedVideoChunk", "OffscreenCanvas"];

/**
 * The answer for a browser whose `VideoDecoder` does what `behaviour` says, and
 * whose canvas moves each sample read by `noise` at most, or draws nothing where it
 * is `blank`.
 */
async function answerFor(
  behaviour: Behaviour | null,
  { noise = 0, canvas = true, blank = false } = {},
): Promise<{
  keeps: boolean;
  halves: boolean;
  decoded: string[];
  closed: number;
}> {
  const had = FAKED.map((name) => scope[name]);
  const decoded: string[] = [];
  let closed = 0;
  scope.VideoDecoder =
    behaviour === null
      ? undefined
      : class {
          static async isConfigSupported() {
            return { supported: behaviour !== "unsupported" };
          }
          state = "unconfigured";
          #init: FakeInit;
          constructor(init: FakeInit) {
            this.#init = init;
          }
          configure({ codec }: { codec: string }) {
            this.state = "configured";
            decoded.push(codec);
          }
          decode() {
            if (behaviour === "whole" || behaviour === "halved") {
              this.#init.output({
                red: (column) =>
                  behaviour === "halved" ? 128 : column % 2 ? 230 : 26,
                close: () => {
                  closed++;
                },
              });
            }
          }
          flush() {
            if (behaviour === "silent") {
              return new Promise(() => {});
            }
            return behaviour === "fails"
              ? Promise.reject(new Error("decoding failed"))
              : Promise.resolve();
          }
          close() {
            this.state = "closed";
          }
        };
  scope.EncodedVideoChunk = class {};
  const sample = (drawn: FakeFrame | null, at: number) =>
    at % 4 === 0 ? (drawn?.red(at / 4) ?? 0) + (at % 8 ? noise : -noise) : 255;
  scope.OffscreenCanvas = class {
    getContext() {
      let drawn: FakeFrame | null = null;
      return canvas
        ? {
            drawImage: (frame: FakeFrame) => {
              drawn = frame;
            },
            getImageData: (_x: number, _y: number, w: number) => ({
              data: Uint8ClampedArray.from({ length: w * 4 }, (_, at) =>
                blank ? 0 : sample(drawn, at),
              ),
            }),
          }
        : null;
    }
  };
  try {
    resetAppleMediaForTests(50);
    resetHevcColourForTests(50);
    await askHevcColour();
    return {
      keeps: keepsHevcColour(),
      halves: halvesHevcColour(),
      decoded,
      closed,
    };
  } finally {
    FAKED.forEach((name, i) => {
      scope[name] = had[i];
    });
  }
}

test("a decoder that hands the stripes back whole keeps the colour", async () => {
  const { keeps, halves, decoded, closed } = await answerFor("whole");
  assert.deepEqual([keeps, halves], [true, false]);
  assert.deepEqual(decoded, ["hev1.4.10.L60.9E.8"]);
  assert.equal(closed, 1, "the frame is given back");
});

test("one that takes them and halves their colour is told apart", async () => {
  // WebKit before 327385@main, which reports no error.
  const { keeps, halves, closed } = await answerFor("halved");
  assert.deepEqual([keeps, halves], [false, true]);
  assert.equal(closed, 1);
});

test("noise in what is read of a canvas decides nothing", async () => {
  assert.equal((await answerFor("whole", { noise: 8 })).keeps, true);
  assert.equal((await answerFor("halved", { noise: 8 })).halves, true);
});

test("a doubt is neither: no HEVC is asked for, and no colour is said to be lost", async () => {
  for (const behaviour of ["fails", "empty", "silent"] as const) {
    const { keeps, halves } = await answerFor(behaviour);
    assert.deepEqual([keeps, halves], [false, false], behaviour);
  }
  const blind = await answerFor("whole", { canvas: false });
  assert.deepEqual([blind.keeps, blind.halves], [false, false]);
  // A canvas that took the frame and shows none of it.
  const blank = await answerFor("whole", { blank: true });
  assert.deepEqual([blank.keeps, blank.halves], [false, false]);
  assert.equal(blind.closed, 1);
});

test("a browser that refuses HEVC at 4:4:4, or has no decoder, is not asked", async () => {
  const refuses = await answerFor("unsupported");
  assert.deepEqual([refuses.keeps, refuses.halves], [false, false]);
  assert.deepEqual(refuses.decoded, []);
  assert.equal((await answerFor(null)).keeps, false);
});

test("the answer is read only once it is asked", () => {
  resetHevcColourForTests();
  assert.throws(keepsHevcColour, /before askHevcColour/);
  assert.throws(halvesHevcColour, /before askHevcColour/);
});
