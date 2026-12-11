// Whether this page decodes the H.264 an RDP host may draw with on a passed
// pipeline: the third question about itself the gateway is told, beside the Mac's
// stream (appleMedia.ts) and the pipeline itself (rdpGraphics.ts).
//
// ALPHA, and behind the picker's adaptive choice of how the host draws the
// pipeline (targetChoices.ts). A host told its client takes
// H.264 hands the parts of the desktop that move like video to it. The gateway has
// no decoder for it and passes the access units on inside the pipeline's commands;
// this page decodes them with the browser's `VideoDecoder`, a stream for each
// surface (egfxVideo.ts), and has each picture's samples copied into the
// compositor's memory, where they are put into colour (egfxCompositor.ts).
//
// So the answer is what a session will ask of the browser, asked ahead of one: a
// short stream shaped like a Windows host's goes through a session's own decoders,
// a unit at a time, and each unit has to give its picture before the next is
// handed over, in a layout the compositor reads, and copy into memory that is
// shared, which the compositor's is. A decoder that holds a picture back for the
// units after it gives none in time, and that is a no: a pipeline is composed in
// command order and cannot wait on what the host has not sent yet.
//
// Where it is no the picker greys adaptive, and it rides every session socket this
// page opens (`gateway.ts`). Unlike the others it turns no session away: a page
// that says no is passed a pipeline the host was told to keep H.264 out of.
//
// The same stream says what the decoder does to the stream's range. The host's
// H.264 says it is full range, and a decoder that gives limited-range pictures
// whatever the stream says converts it: Chrome's on a Mac, which has
// VideoToolbox convert each picture it decoded, and that conversion moves the
// chroma as well (h264Range.ts). A decoder that labels its picture limited range
// may instead have left the samples as they were under a wrong label, as Chrome
// 155's on an M2 Max Mac was measured drawing. The stream is black, so its
// samples tell the two apart: 0 as coded, 16 converted. Where they were
// converted, a session hands the decoder the host's stream saying limited range
// (`forDecoder`), which leaves it nothing to convert. A decoder that holds its
// first picture back gives none to measure, and is handed the stream as it came.

import { createEgfxVideo } from "./egfxVideo.ts";
import { sayingLimitedRange } from "./h264Range.ts";

/**
 * The stream asked about: what a Windows 11 host sent at 1280×800, as its sequence
 * parameter set names it — Main profile, level 3.2.
 */
const RDP_H264_PROBE = "avc1.4d4020";

/**
 * Three access units of such a stream, a keyframe and the two after it, base64:
 * 1280×800 of full-range black, since the size is part of what a browser picks a
 * decoder by, and black is what a decoder converting to limited range moves. Its parameter sets say what the host's do — Annex B, an access unit
 * delimiter at each unit, the parameter sets inline at the keyframe, one reference
 * picture, `pic_order_cnt_type` 2 and `max_num_reorder_frames` 0 — so nothing in
 * it gives a decoder a reason to wait. Made with x264:
 *
 *     ffmpeg -f lavfi -i color=c=black:s=1280x800:r=30 -frames:v 3 \
 *       -vf scale=out_range=full -c:v libx264 -profile:v main -pix_fmt yuv420p -qp 30 -threads 1 \
 *       -x264-params bframes=0:ref=1:aud=1:keyint=infinite:scenecut=0:fullrange=on \
 *       -bsf:v filter_units=remove_types=6 -f h264 probe.h264
 */
const PROBE_UNITS = [
  "AAAAAQkQAAAAAWdNQCDaAUAZbAWyAAADAAIAAAMAeB4wZUAAAAABaO8ESyAAAAFliIQ//rXfMsaD" +
    "7KDeYVWWHZOGO+9CaAAAAwAAAwAAAwAAAwPmQRWQIxPbcaAAAAMAAC4gAFDAALWAAj4AB3AAIQAA" +
    "sgAEcAAXwAC8AARAACIAAAMAAAMAAAMAAAMAAAMAAAMAAAMAAAMAAAMAAAMAAAMAAAMAAAMAAAMA" +
    "AAMAAAMAAAMAAAMAAAMAAAMAAAMAAAMAAAMAAAMAAAMAAAMAAAMAAAMAAAMAAAMAAAMAAAMAAAMA" +
    "AAMAAAMAAAMAAAMAAAMAAAMAAAMAAAMAAAMAAAMAAAMAAAMAAAMAgIE=",
  "AAAAAQkwAAABQZomPwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAwIA==",
  "AAAAAQkwAAABQZpGPwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAAAwAwIQ==",
];

/** The side of the corner of each picture that is copied: one macroblock. */
const PROBE_COPY = 16;

/**
 * How long a decoder has for each unit's picture here. Shorter than a session
 * gives one (egfxVideo.ts): the page waits on this answer before it mounts, and a
 * decoder too slow for it is only passed a pipeline with no H.264 in it.
 */
let patienceMs = 2000;

let answer: boolean | null = null;

/**
 * Whether the decoder labelled its picture of the stream limited range and gave
 * its samples converted to it: black at 16, not 0. Found on the stream as it
 * says itself, before anything is handed over saying otherwise. `null` while no
 * picture of it has been measured, which is where a decoder that gave none in
 * time is left: full screen is offered on the browser's word alone
 * (`decodesRdpVideo` in videoCodecs.ts), so such a decoder may still play one.
 */
let squeezes: boolean | null = null;

/**
 * The most a black sample can be and still be the stream's own: past it, the
 * decoder converted it to limited range, where black is 16.
 */
const BLACK_AS_CODED = 8;

/** The corner of a decoded picture that is copied. */
function corner(frame: VideoFrame): DOMRectInit {
  return {
    x: frame.visibleRect?.x ?? 0,
    y: frame.visibleRect?.y ?? 0,
    width: PROBE_COPY,
    height: PROBE_COPY,
  };
}

/**
 * Whether a decoded picture's black came back converted to limited range under a
 * label that says so. Copied into memory of the page's own, not shared: full
 * screen plays the stream as video on a page that cannot share memory, and needs
 * the answer as much.
 */
async function convertsBlack(frame: VideoFrame): Promise<boolean> {
  if (frame.colorSpace.fullRange !== false) {
    return false;
  }
  const rect = corner(frame);
  const room = new Uint8Array(frame.allocationSize({ rect }));
  const [luma] = await frame.copyTo(room, { rect });
  return luma !== undefined && room[luma.offset] > BLACK_AS_CODED;
}

/**
 * A corner of a decoded picture copied into shared memory, as the compositor is
 * handed a unit's window (`supply` in egfxCompositor.ts). Throws where it cannot
 * be copied, or where the picture is laid out in a way the compositor does not
 * read.
 */
async function copyIntoSharedMemory(frame: VideoFrame): Promise<void> {
  if (frame.format !== "I420" && frame.format !== "NV12") {
    throw new Error(`its H.264 decoder's pictures are ${frame.format}`);
  }
  const rect = corner(frame);
  const room = new Uint8Array(
    new SharedArrayBuffer(frame.allocationSize({ rect })),
  );
  await frame.copyTo(room, { rect });
}

/**
 * The stream through a session's decoders, each unit's picture awaited before the
 * next unit is handed over, and whether a picture's black came back converted
 * (`squeezes`), kept even where a later step throws. Throws where the browser has
 * no decoder for it, and at the first unit that gives no picture in time.
 */
async function decodeAUnitAtATime(): Promise<void> {
  const video = createEgfxVideo(patienceMs);
  try {
    for (const [index, unit] of PROBE_UNITS.entries()) {
      const data = Uint8Array.from(atob(unit), (c) => c.charCodeAt(0));
      const key = index === 0;
      const frame = await video.decode(
        {
          surface: 0,
          start: 0,
          end: data.length,
          key,
          codec: key ? RDP_H264_PROBE : null,
          window: "whole",
        },
        data,
      );
      try {
        squeezes = (await convertsBlack(frame)) || squeezes === true;
        await copyIntoSharedMemory(frame);
      } finally {
        frame.close();
      }
    }
  } finally {
    video.close();
  }
}

/**
 * Ask the browser once, and remember the answer, which `decodesRdpH264()` then
 * says. Anything that throws reads as no.
 */
export async function chooseRdpH264(): Promise<boolean> {
  if (answer === null) {
    try {
      await decodeAUnitAtATime();
      answer = true;
    } catch {
      answer = false;
    }
  }
  return answer;
}

/**
 * Whether this page decodes a passed pipeline's H.264. Only valid after
 * `chooseRdpH264` has resolved, which `main.tsx` awaits before mounting.
 */
export function decodesRdpH264(): boolean {
  if (answer === null) {
    throw new Error("decodesRdpH264() read before chooseRdpH264() resolved");
  }
  return answer;
}

/**
 * An access unit of an RDP host's H.264 as this page's decoder is handed it:
 * saying limited range where the decoder was found converting a stream that says
 * full range, so that it converts nothing and its pictures hold the stream's own
 * samples (h264Range.ts); as it came where it was found leaving the samples
 * alone. A decoder that was not measured is handed it saying limited range too:
 * that costs one that would not have converted only its pictures' label, which
 * the page states itself, where the stream as it came would cost one that does
 * convert the picture. Every unit goes through here, since a host may send its
 * parameter sets again at any of them.
 */
export function forDecoder(unit: Uint8Array): Uint8Array {
  return squeezes === false ? unit : sayingLimitedRange(unit);
}

/**
 * Test seam: forget the answer so the question can be asked again, with the wait
 * a test can afford.
 */
export function resetRdpH264ForTests(timeoutMs = 2000): void {
  answer = null;
  squeezes = null;
  patienceMs = timeoutMs;
}

/**
 * Whether this page's decoder converts a stream that says full range to limited
 * range, under a label that says so, and `null` where no picture of it was
 * measured. Only valid after `chooseRdpH264` has resolved; told to the painter's
 * worker, which does not share this module (`adoptDecoderRange`).
 */
export function convertsToLimited(): boolean | null {
  return squeezes;
}

/** What the page found its decoder doing to the stream's range, in a worker. */
export function adoptDecoderRange(converted: boolean | null): void {
  squeezes = converted;
}
