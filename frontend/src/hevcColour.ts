// Whether this browser's own decoder keeps the colour of HEVC at 4:4:4: a sample of
// it for every pixel, and not one for every four.
//
// wlshare's picture at 4:4:4 is asked for as HEVC only of a browser that keeps it.
// One whose decoder halves it is sent the picture as three planes of H.264, which
// keep it whatever the browser (docs/architecture.md, wlshare's video at 4:4:4).
//
// Asked once, before the client mounts, beside the other questions about the
// browser's decoders (main.tsx): by decoding a picture and looking at what a page
// draws of it, since nothing else says. A WebKit before 327385@main says it takes
// HEVC at 4:4:4, decodes it without an error and hands each picture back at 4:2:0.
// The picture is stripes of colour one pixel wide and all of one brightness, so
// that halving the colour leaves nothing of them. What is compared is the pixels of
// a canvas and not `VideoFrame.format`, which a browser may leave null. A doubt
// is not a browser that keeps it, as the other questions read one: the planes are
// what such a browser is sent instead. Nor is it one that halves it, which the Info
// card says of a High Performance Mac's HEVC (mediaLabel.ts), whose colour has no
// such way round: the Mac's H.264 is 4:2:0 itself.
//
// A browser whose own decoder refuses HEVC at 4:4:4 is not asked: the page's
// decoder, which keeps the colour, is what decodes it there (softwareDecoder.ts).

import { chooseAppleMedia } from "./appleMedia.ts";

/** The stripes' codec string, as their sequence parameter set names it: Main 4:4:4. */
const STRIPES_CODEC = "hev1.4.10.L60.9E.8";

const STRIPES_WIDTH = 320;
const STRIPES_HEIGHT = 192;

/**
 * The stripes, base64: one IDR picture with its parameter sets, Annex B, as wlshare
 * sends its own, 8 bits a sample, BT.601 at studio swing. Every luma sample is 128,
 * and `Cb` and `Cr` are 64 and 192 by turns from one column to the next. Coded by
 * libx265 at quantizer 20 as the first of two frames, so that the stream is Main
 * 4:4:4 and not its intra profile. No smaller than this, since a hardware decoder
 * may refuse a picture that is very small.
 */
const STRIPES =
  "AAAAAUABDAH//wQIAAADAJ4IAAADAAA8ugJAAAAAAUIBAQQIAAADAJ4IAAADAAA8kAFBAYLLdJSY" +
  "XgLUCAgYEAAAAwAQAAADAeCAAAAAAUQBwHAwYDEgAAABKAGsJzCpoB0FwUBK5pvqv+X/Q0bnyCqv" +
  "OJW4yeN0Vc1haZnx3aU9plaq7WgmUdjckw7/4nkelddRhNbtya2BiaoPeLC9gatXA9ggrZXLG+gj" +
  "/1+P5TFYbyl3lQaLNAv7ebpXZLVt8RDzzjJTHmljn5E6r39xBy0bQzaBXV/j/d37GybzSDGSOY63" +
  "jbcALuQIvTKovveAej+zXdq+0Gmh/xhwr0p8cwgczz197U3Da3PQofWicLe4bhCLMzTammGzG30l" +
  "8R9gLrD5oWTv3iPPSp348NWYf5/rGjheHjkTE/8sb6YGz20LAL+jqmwjszD9I/vJpyv+WFlpZBIb" +
  "r9r3Vz4/JtZifPBvSlIVxsSH9rTyUPFMEtJkliWyfXSs7POsEA4l/+fQhxgu9RHu7Cmiv8eNRRUn" +
  "GFd+eQP2HVrxV1IQbPVfadxV1oA5Hzwg324xx8aEI4vFLUlSSyLuJ4PcpRzyG3uIJjlUTXEwOtpQ" +
  "aZKeIMZyXvRkhx8WzdsaXBt4TnlnixImR8IqJOzLDp9aphvuIg97HXN1h1HOre2U4v3pNDFVNvpc" +
  "fhm8On0pKG+0cT3rcA3VF4c1y7YXgzXkoJ2GV+R6V3s+Nyi5TG3YBakqSWRdxPB7lKOeqyC68/Yy" +
  "a4XCS87eHT6UlDfaOJ71uAbqi8Oa5dsL3PFqK+uuF+XoWZC+Nyi5TG3YBakqSWRdxPB7lKOezwV7" +
  "7i7TJ2QpGoKUGmSniDGcl70ZIcfFs3bGlwbebXFRau02X80+tT+cblFymNuwC1JUksi7ieD3KUc9" +
  "5dR50M05Hkeld1Vjcos2Rt16cpKjHEXai4exHDmRRbGeXrBzPn0JVcikI3zKjtbvBQZsbidWd5nd" +
  "V56cDrk/DzAHDP1yvF6XBqsgC6u7NrpTI0tD0WcZwmAMWz3gLrDD71cEb1pwOaLvTSUNrjARNK10" +
  "y3Tj3uv1zQHx84XfvAq6FWVAV1ugfSLliuqZEoBDoORb";

/**
 * How far apart the red of neighbouring columns is, on average, for the colour to
 * be whole. It is about 204 where it is and under 1 where it is halved, so noise a
 * browser adds to what a page reads of a canvas decides nothing.
 */
const WHOLE_COLOUR = 100;

/**
 * How long the question may take to answer before it goes without one: the page
 * mounts only once every answer is in.
 */
let attemptTimeoutMs = 2000;

/**
 * What the browser's own decoder does with the colour of HEVC at 4:4:4: hands it
 * back whole, or halved, or nothing is known of it, since it takes no such HEVC or
 * the picture could not be decoded and read.
 */
type Colour = "whole" | "halved" | "unknown";

let answer: Colour | null = null;

/**
 * The average step in red between neighbouring columns of the picture's middle row,
 * or null where the canvas cannot be drawn on, or holds no picture: a decoded one is
 * opaque, and what was not drawn is transparent.
 */
function columnStep(frame: VideoFrame): number | null {
  const canvas = new OffscreenCanvas(STRIPES_WIDTH, STRIPES_HEIGHT);
  const context = canvas.getContext("2d", { willReadFrequently: true });
  if (!context) {
    return null;
  }
  context.drawImage(frame, 0, 0);
  const row = context.getImageData(0, STRIPES_HEIGHT / 2, STRIPES_WIDTH, 1);
  if (row.data[3] === 0) {
    return null;
  }
  let step = 0;
  for (let at = 4; at < row.data.length; at += 4) {
    step += Math.abs(row.data[at] - row.data[at - 4]);
  }
  return step / (STRIPES_WIDTH - 1);
}

/** Decode the stripes in the browser's own decoder, and look at what is left of them. */
async function colourOfStripes(): Promise<Colour> {
  let step: number | null = null;
  let decoder: VideoDecoder | null = null;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const unanswered = new Promise<never>((_, reject) => {
    timer = setTimeout(() => reject(new Error("no answer")), attemptTimeoutMs);
  });
  try {
    decoder = new VideoDecoder({
      output: (frame) => {
        try {
          step = columnStep(frame);
        } catch {
          // A canvas that cannot be drawn on or read says nothing of the colour.
        } finally {
          frame.close();
        }
      },
      // The flush below rejects with it.
      error: () => {},
    });
    decoder.configure({ codec: STRIPES_CODEC });
    const data = Uint8Array.from(atob(STRIPES), (c) => c.charCodeAt(0));
    decoder.decode(new EncodedVideoChunk({ type: "key", timestamp: 0, data }));
    await Promise.race([decoder.flush(), unanswered]);
  } catch {
    return "unknown";
  } finally {
    clearTimeout(timer);
    if (decoder && decoder.state !== "closed") {
      decoder.close();
    }
  }
  if (step === null) {
    return "unknown";
  }
  return step >= WHOLE_COLOUR ? "whole" : "halved";
}

/** Ask the browser once, and remember the answer. */
export async function askHevcColour(): Promise<void> {
  answer ??= (await chooseAppleMedia()) ? await colourOfStripes() : "unknown";
}

function answered(): Colour {
  if (answer === null) {
    throw new Error("the colour of HEVC read before askHevcColour() resolved");
  }
  return answer;
}

/**
 * Whether this browser's own decoder takes HEVC at 4:4:4 and keeps its colour. Only
 * valid after `askHevcColour` has resolved, which `main.tsx` awaits before mounting.
 */
export function keepsHevcColour(): boolean {
  return answered() === "whole";
}

/**
 * Whether it takes HEVC at 4:4:4 and was seen to hand it back at 4:2:0: not the
 * opposite of `keepsHevcColour`, since a browser may be neither.
 */
export function halvesHevcColour(): boolean {
  return answered() === "halved";
}

/** Test seam: forget the answer so the question can be asked again. */
export function resetHevcColourForTests(timeoutMs = 2000): void {
  answer = null;
  attemptTimeoutMs = timeoutMs;
}
