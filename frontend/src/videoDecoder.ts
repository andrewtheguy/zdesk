// A WebCodecs `VideoDecoder` for the desktop's one stream.
//
// This decodes the whole desktop as one inter-frame stream, passed through as the
// remote coded it: wlshare's H.264, the HEVC or H.264 a High Performance Mac
// made, or an RDP host's H.264 full screen, a display's surface (see `VideoUnit`
// in src/protocol.rs). The decoder is the browser's
// `VideoDecoder`, or for a stream the page decodes itself, a decoder of the same
// shape over a WebAssembly module (softwareDecoder.ts): a Mac's HEVC where the
// browser's own decoder does not take it. H.264 is always the browser's own
// decoder's. The units arrive as VIDEO records in the batches
// and are painted onto the canvas. What is not ordinary is that the stream is a
// *chain* — every frame means "what changed since the one before it" — so none of
// them may be dropped, reordered, or decoded twice.
//
// **Nothing here parses a bitstream.** The gateway says how to decode a stream in a
// `videoFormat` control message before its first unit, and marks each unit's keyframe
// bit on the wire: the gateway has already parsed the passed stream's sequence
// parameters, and each unit is Annex B, its parameter sets ahead of every IDR, which
// is what a decoder configured with no `description` takes.
//
// The awkward part is the shape of the API rather than the codec. `decode()` is
// fire-and-forget and frames come back on a callback, while the paint path wants
// something awaitable it can hold in wire order. So each submitted unit gets a
// pending entry that its output resolves, and `decode` hands back the promise.
//
// Every pending entry must be settled on *every* path, including error and close.
// One that is never settled hangs the paint worker's one command chain forever, which
// stops the whole session — not just the picture, and not just this attachment: the
// `clear` and the `resize` a target switch posts sit in that same chain behind it, so
// the next target comes up connected and waiting for a desktop that cannot arrive.
//
// **The pairing is a decoder's courtesy, not its contract.** WebCodecs nowhere promises
// one output per `decode()`, and a decoder that quietly produces nothing for a chunk —
// a frame whose references it does not have is the ordinary way — settles nothing and
// says nothing. One such chunk is enough on its own: the worker draws one batch at a
// time, so there is never a later frame to shake the FIFO loose. Hence the backstop below, which is what makes the promise
// this file hands out a promise rather than a hope.

import { type PlainKey, t } from "./i18n/index.ts";
import type { VideoStrip } from "./protocol.ts";
import { limitedSamples } from "./rdpH264.ts";
import {
  createSoftwareDecoder,
  type DecodedPicture,
  isSoftwarePlanes,
  type PictureStrip,
  pageModuleFor,
  type SoftwareModule,
  type VideoDecoderLike,
  type VideoDecoderLikeInit,
} from "./softwareDecoder.ts";
import type { PageDecoding } from "./softwareSupport.ts";

/**
 * How to decode the stream, from the gateway's `videoFormat` message.
 *
 * `decode` is the exact string to hand `VideoDecoder.configure`: `avc1.640033`. It
 * is also what an error message names.
 */
export interface VideoFormat {
  decode: string;
  /**
   * The stream's colour where the gateway says it rather than the stream: an RDP
   * host's, full-range BT.709, which its stream does not name and browsers read
   * variously. The decoder is told it, and a picture it labels otherwise is put
   * into it here (`inColour`).
   */
  colour?: VideoColorSpaceInit;
}

/** Whether `frame` is labelled `colour`, so the browser draws it in that colour. */
function labelled(frame: VideoFrame, colour: VideoColorSpaceInit): boolean {
  const own = frame.colorSpace;
  return (
    own.primaries === colour.primaries &&
    own.transfer === colour.transfer &&
    own.matrix === colour.matrix &&
    own.fullRange === colour.fullRange
  );
}

/**
 * `frame` as a picture labelled `colour`, at the range its samples are: copied
 * into a frame of their own, which states it, and `frame` closed. Chrome's
 * software decoder labels an RDP host's stream BT.601, though it was told
 * otherwise, and a picture drawn by that label is the wrong colours. Its hardware
 * decoder on a Mac labels the stream limited range, and may have converted the
 * samples to it (`limitedSamples`), which is then kept: said to be at full range
 * they show grey blacks and dim whites. Where it has not, the label is wrong, and
 * the picture is said to be full range: drawn as limited it clips black and
 * white. A layout it cannot copy is left as labelled.
 *
 * The samples go through `room`, which gives memory of the size asked for and
 * may give the same each time: a frame made of them copies them, and the copies
 * are made one at a time.
 */
async function inColour(
  frame: VideoFrame,
  colour: VideoColorSpaceInit,
  room: (bytes: number) => Uint8Array,
): Promise<VideoFrame> {
  const format = frame.format;
  const visible = frame.visibleRect;
  if ((format !== "I420" && format !== "NV12") || visible === null) {
    return frame;
  }
  try {
    const samples = room(frame.allocationSize());
    const layout = await frame.copyTo(samples);
    return new VideoFrame(samples, {
      format,
      codedWidth: visible.width,
      codedHeight: visible.height,
      displayWidth: frame.displayWidth,
      displayHeight: frame.displayHeight,
      timestamp: frame.timestamp,
      layout,
      colorSpace: {
        ...colour,
        fullRange: limitedSamples(frame) ? false : colour.fullRange,
      },
    });
  } finally {
    frame.close();
  }
}

/** What the browser's own decoder refused, which each module stands in for. */
const REFUSED: Record<SoftwareModule, PlainKey> = {
  hevc: "video.refused.hevc",
};

/** The desktop's decoder, rebuilt as the stream it decodes starts over. */
export interface DesktopVideo {
  /**
   * Adopt the gateway's `videoFormat`.
   *
   * Always arrives before the stream's first unit, and again after a repaint — which
   * is what a browser that just attached gets, and it has seen neither the original
   * announcement nor a keyframe. A format that says the same thing as the one in force
   * changes nothing, so a re-announcement costs no decoder.
   */
  setFormat: (format: VideoFormat) => void;
  /**
   * Decode one access unit, resolving to its frame — or to null when there is nothing
   * to paint for it.
   *
   * A unit whose size differs from the last one means the stream restarted on a
   * different picture: the decoder is replaced rather than reused, because the
   * configuration string carries no resolution and an in-band size change is not a
   * thing to bet two browsers on. The gateway sends a keyframe whenever that happens,
   * so a fresh decoder always has somewhere to start.
   */
  decode: (
    size: { w: number; h: number },
    data: Uint8Array,
    keyframe: boolean,
    /** Which strip of the picture the unit is, where it is not the whole of it. */
    strip?: VideoStrip,
  ) => Promise<DecodedPicture | null>;
  /**
   * Cut the chain: drop the decoder but keep the format, so the next unit builds a
   * fresh one that waits for a keyframe.
   */
  restart: () => void;
  /** Drop the decoder. Everything still pending resolves to null. */
  close: () => void;
}

/**
 * Build the desktop's decoder for one connection.
 *
 * A browser whose decoder refuses the stream, or that has no `VideoDecoder`, is
 * never started a session that sends it: the picker greys it (videoCodecs.ts,
 * appleMedia.ts). The decoder itself is created on the first unit.
 */
export function createDesktopVideo(
  handlers: VideoHandlers,
  stallMs: number = STALL_MS,
  /**
   * How this page decodes (softwareSupport.ts, appleMedia.ts). A stream the page
   * decodes itself in a module it cannot run is not decoded: the browser's own
   * decoder has already said it does not take that stream.
   */
  decoding: PageDecoding = {
    runs: { hevc: false },
    nativeHevc: true,
  },
): DesktopVideo {
  interface Live {
    stream: VideoStream;
    format: VideoFormat;
    w: number;
    h: number;
    /**
     * Presentation timestamps, in microseconds, counted rather than measured — the
     * wire carries none, nothing here schedules by them, and WebCodecs only requires
     * that they increase.
     */
    timestamp: number;
  }
  let live: Live | null = null;
  // What the gateway last announced, which is not the same as what a decoder is
  // running on: the announcement arrives first and the decoder is built by the unit
  // that follows it.
  let format: VideoFormat | null = null;
  // Whether a unit arriving before its format has been logged, so a reattach costs one
  // console line rather than one per frame until the repaint lands.
  let warned = false;

  const dropDecoder = () => {
    live?.stream.close();
    live = null;
  };

  // Whether the format in force has been said to be one this page cannot decode
  // as told, so that is one sentence and not one a unit.
  let said = false;

  // What builds the decoder of a stream this page decodes itself, or undefined
  // for the browser's own. Null for one it would decode and cannot, which is said
  // and not decoded.
  const softwareDecoderFor = (format: VideoFormat) => {
    const module = pageModuleFor(format.decode, decoding);
    if (module === undefined) {
      return undefined;
    }
    if (decoding.runs[module]) {
      return (init: VideoDecoderLikeInit) =>
        createSoftwareDecoder(module, init);
    }
    if (!said) {
      said = true;
      handlers.onError(
        t("video.noOwnDecoder", { what: t(REFUSED[module]) }),
        false,
        format.decode,
      );
    }
    return null;
  };

  // The decoder, built on demand and replaced when its picture changes.
  const liveStream = (
    size: { w: number; h: number },
    format: VideoFormat,
  ): Live | null => {
    if (live && live.w === size.w && live.h === size.h) {
      return live;
    }
    // A stream that restarted on a different picture. The configuration string
    // carries no resolution, and an in-band size change is not a thing to bet two
    // browsers on, so the decoder is replaced rather than reused.
    dropDecoder();
    let entry: Live | undefined;
    const failed = (reason: string, recoverable: boolean, decode: string) => {
      // Only if this entry is still the live one: a stream that restarted on a new
      // size has already replaced it, and dropping the newer decoder because the older
      // one errored would lose a chain that is decoding fine.
      if (live === entry) {
        live = null;
      }
      handlers.onError(reason, recoverable, decode);
      if (recoverable) {
        // Asked for, exactly as a stall is. The next unit builds a fresh decoder,
        // and a fresh decoder can start at nothing but a keyframe — so without this
        // the desktop is not "one failed frame" but every frame after it, and the
        // banner the error just raised would go on telling the truth.
        handlers.onNeedsKeyframe(reason);
      }
    };
    const makeDecoder = softwareDecoderFor(format);
    if (makeDecoder === null) {
      return null;
    }
    let stream: VideoStream;
    try {
      stream = createVideoStream(
        format,
        {
          onError: failed,
          // A stall is as terminal for the decoder as an error (see `stalled` in
          // `createVideoStream`), so the entry goes the same way — the next unit
          // builds afresh, with the same guard as `failed` for the same reason.
          onNeedsKeyframe: (reason) => {
            if (live === entry) {
              live = null;
            }
            handlers.onNeedsKeyframe(reason);
          },
        },
        stallMs,
        makeDecoder,
      );
    } catch (e) {
      // A throw from here would escape into the paint loop and drop the batch.
      handlers.onError(
        e instanceof Error ? e.message : t("video.noDecoder"),
        // A runtime with no decoder at all. No keyframe repairs that either.
        false,
        format.decode,
      );
      return null;
    }
    entry = { stream, format, w: size.w, h: size.h, timestamp: 0 };
    live = entry;
    return entry;
  };

  return {
    setFormat(next) {
      format = next;
      warned = false;
      said = false;
      if (live && live.format.decode !== next.decode) {
        // A stream that came back configured differently — a resize is the way this
        // happens — is a new chain, and its old decoder cannot decode it.
        dropDecoder();
      }
    },
    decode(size, data, keyframe, strip) {
      if (!format) {
        // **Dropped, and that is correct rather than defensive.** It happens on a
        // reattach: the gateway announces the stream once, to whoever was attached,
        // and a page that comes back to the session receives whatever units were
        // already in flight before the repaint its attach triggers has taken effect.
        // Those units are undecodable here whatever this does — a decoder that has
        // just been built can only start at a keyframe, and the keyframe is in the
        // repaint that is already on its way with the format in front of it.
        if (!warned) {
          warned = true;
          console.warn("video: dropping a unit until its format arrives");
        }
        return Promise.resolve(null);
      }
      const held = liveStream(size, format);
      if (!held) {
        return Promise.resolve(null);
      }
      held.timestamp += VIDEO_FRAME_US;
      return held.stream.decode(
        data,
        held.timestamp,
        keyframe,
        strip && { index: strip.index, rows: size.h },
      );
    },
    restart() {
      dropDecoder();
    },
    close() {
      dropDecoder();
      format = null;
      warned = false;
    },
  };
}

// The presentation timestamp one access unit advances by, in microseconds.
//
// A number rather than a measurement, and it does not have to be the truth: the wire
// carries no timestamps and a frame is painted when it decodes. A nominal 30 Hz keeps
// them recognisable in a decoder's own diagnostics.
const VIDEO_FRAME_US = 33_333;

// How long a decoder may owe a frame before the stream is treated as stalled.
//
// Generous on purpose, because this is a liveness backstop and not a deadline: the
// worker draws one batch at a time, so this is sixty frames' grace at 30 Hz.
// A decode that has not landed by now is not slow, it is not coming.
const STALL_MS = 2_000;

export interface VideoHandlers {
  /**
   * A decoder gave up, and the stream it was decoding is over: every frame after
   * the one it failed on is expressed against history it no longer has.
   *
   * Reported rather than worked around, because there is no fallback to switch to:
   * the stream is the whole desktop.
   *
   * `recoverable` is false when the browser refused the configuration itself. That
   * is not a cut chain but a standing fact: the next decoder is refused exactly as
   * this one was, so nothing is asked for and the banner stays up, which is the one
   * case it is meant for.
   *
   * `decode` is the configuration the failing decoder ran, which is what a refusal
   * is a fact about: a later `videoFormat` naming another one may well be taken.
   */
  onError: (reason: string, recoverable: boolean, decode: string) => void;
  /**
   * The stream's chain has been cut and it cannot pick up again until a keyframe
   * arrives. Both ways of cutting it come here — a decoder that went quiet and one
   * that failed — and both throw the decoder away: the next unit builds a fresh one,
   * which can start at nothing but the keyframe this asks for.
   *
   * Only the gateway can send that keyframe, so this has to reach something that can
   * ask. Left unasked it is a desktop that never paints again.
   */
  onNeedsKeyframe: (reason: string) => void;
}

export interface VideoStream {
  /**
   * Decode one access unit, resolving to its frame — or to null when there is
   * nothing to paint for it.
   *
   * The caller owns the frame and must `close()` it.
   */
  decode: (
    data: Uint8Array,
    timestamp: number,
    keyframe: boolean,
    /** Which strip of a picture of how many rows the unit is, where it is one. */
    strip?: PictureStrip,
  ) => Promise<DecodedPicture | null>;
  /** Drop the decoder. Everything still pending resolves to null. */
  close: () => void;
}

/** One access unit in flight, and the promise the paint path is holding. */
interface Pending {
  resolve: (
    frame: DecodedPicture | null | Promise<DecodedPicture | null>,
  ) => void;
}

/** What `decodesInSoftware` reads of the browser. */
type Device = Pick<Navigator, "userAgent" | "platform">;

/**
 * Whether the stream is asked of a software decoder: an RDP host's H.264 full
 * screen, the one stream the gateway names a colour for, on a Mac, an iPhone or an
 * iPad, whatever the browser. A host that encodes on its GPU sends it at 4:4:4, as
 * a luma view and a chroma view the page puts back together (avc444View.ts), and
 * Chrome's hardware decoder on a Mac gets their colour wrong: Chrome 159 on an M4,
 * decoding a host's recorded stream (tests/avc444), had about 2% of its chroma
 * samples more than 2 off FFmpeg's decode of it after its conversion to limited
 * range is allowed for, where its software decoder, and Safari's VideoToolbox,
 * were exact (docs/rdp-client.md, 4:4:4 and the host's policy).
 *
 * A preference, not a demand, and only Chrome and Edge on a Mac have a software
 * decoder to give it. Safari, on a Mac or not, and every browser on an iPhone or
 * iPad decode H.264 with VideoToolbox whatever is asked: WebKit reads
 * `prefer-software` only for VP9 on a Mac, and has no software H.264 decoder
 * (WebKit main, 2026-12-11), though `isConfigSupported` answers yes. It is asked
 * there too, at no cost, for the day WebKit honours it. An iPad that asks for
 * desktop pages names itself a Mac, which this counts as Apple's either way.
 */
export function decodesInSoftware(
  format: VideoFormat,
  device: Device = navigator,
): boolean {
  return (
    format.colour !== undefined &&
    (/^(Mac|iPhone|iPad|iPod)/.test(device.platform) ||
      /Macintosh|iPhone|iPad|iPod/.test(device.userAgent))
  );
}

/**
 * Build one decoder, configured from the format the gateway announced.
 *
 * A configuration string this browser refuses is *not* a throw, because WebCodecs
 * reports that asynchronously — it arrives at `onError`, naming the configuration.
 */
export function createVideoStream(
  format: VideoFormat,
  handlers: VideoHandlers,
  stallMs: number = STALL_MS,
  makeDecoder: (init: VideoDecoderLikeInit) => VideoDecoderLike = (init) =>
    new VideoDecoder(init),
): VideoStream {
  // FIFO, and that is the whole ordering argument: the encoder produces no frames
  // out of order — no alt-ref frames a decoder would reorder — so
  // the nth output belongs to the nth pending entry. What it is *not* is a guarantee
  // that an nth output happens at all; see `stalled`.
  const pending: Pending[] = [];
  let closed = false;
  // Whether this decoder has no history to decode against — true from birth, until
  // its keyframe arrives. Every unit before it is expressed against pictures it does
  // not have, and they are dropped here rather than handed over to raise one error
  // each. Dropping is also simply what a delta to a fresh decoder deserves: the
  // alternative is a decoder that fails, is thrown away, is rebuilt by the next unit,
  // and fails again on that one too.
  let keyNeeded = true;
  // Armed whenever the decoder owes a frame, which is the only state a stall can be
  // seen from — a decoder that has stopped producing raises no event to notice.
  let watchdog: ReturnType<typeof setTimeout> | undefined;

  const disarm = () => {
    if (watchdog !== undefined) {
      clearTimeout(watchdog);
      watchdog = undefined;
    }
  };

  // The clock runs from the last thing that happened rather than from the oldest
  // unsettled unit: what is being asked is "has this decoder gone quiet", and an
  // output means it has not.
  const rearm = () => {
    disarm();
    if (!closed && pending.length > 0) {
      watchdog = setTimeout(stalled, stallMs);
    }
  };

  const settle = (
    frame: DecodedPicture | null | Promise<DecodedPicture | null>,
  ) => {
    const next = pending.shift();
    if (next) {
      next.resolve(frame);
    } else {
      // A frame nobody is waiting for is one that would leak: a picture holds
      // decoder memory until it is closed.
      void Promise.resolve(frame).then((picture) => picture?.close());
    }
    rearm();
  };

  const drain = () => {
    while (pending.length > 0) {
      settle(null);
    }
  };

  // Ends this decoder: everything it owes settles to null, in order, and `close()`
  // rules out an output after it.
  const shut = () => {
    closed = true;
    disarm();
    drain();
    if (decoder.state !== "closed") {
      decoder.close();
    }
  };

  // The decoder owes frames it is not going to produce. Everything it owes is settled
  // to null — an unpainted desktop for as long as it takes a keyframe to arrive, where
  // leaving them pending is the whole session, permanently — and the decoder goes with
  // them. `close()` is what makes abandoning them safe rather than merely quick: it
  // guarantees no output after it, so a frame that arrives late cannot resolve a
  // *later* unit's promise and slide every frame after it one place out of position.
  //
  // Discarded rather than reset and reconfigured, which is what this recovery used to
  // do and what was measured to manufacture a second failure. Chromium answers a
  // `configure()` on a live decoder by first flushing the old pipeline
  // (`DecoderTemplate::ProcessConfigureRequest` decodes an end-of-stream buffer), and
  // a decoder that has gone quiet is one whose pipeline has already failed off-thread
  // — a GPU-process decoder surfaces errors on the next flush, not on the chunk it
  // choked on, which is also why the watchdog and not an error callback saw the fault.
  // So the flush comes back failed, `OnFlushDone` shuts the decoder down, and the
  // session gets `EncodingError: Error during flush.`: a second error, a second
  // repaint request and a banner, every one describing the recovery rather than the
  // fault. Closing asks the wedged pipeline for nothing.
  const stalled = () => {
    watchdog = undefined;
    if (closed || pending.length === 0) {
      return;
    }
    const owed = pending.length;
    closed = true;
    drain();
    if (decoder.state !== "closed") {
      decoder.close();
    }
    handlers.onNeedsKeyframe(
      `the decoder produced nothing for ${owed} access unit(s) in ${stallMs} ms`,
    );
  };

  // A picture to be put into the stream's colour (`inColour`) is copied after the
  // one before it, so the copies come back in the order the pictures did.
  // The memory they are copied through, kept from one to the next: a 4K
  // picture's is 12 MB, and the decoder gives one a frame.
  let copied: Promise<unknown> = Promise.resolve();
  let samples: Uint8Array | null = null;
  const room = (bytes: number) => {
    if (samples?.byteLength !== bytes) {
      samples = new Uint8Array(bytes);
    }
    return samples;
  };
  const output = (frame: DecodedPicture) => {
    const colour = format.colour;
    if (!colour || isSoftwarePlanes(frame) || labelled(frame, colour)) {
      settle(frame);
      return;
    }
    const recoloured = copied.then(() => inColour(frame, colour, room));
    copied = recoloured.catch(() => undefined);
    settle(recoloured.catch(() => null));
  };

  const decoder = makeDecoder({
    output,
    // A decoder that says a unit completed no picture (softwareDecoder.ts): that
    // unit is settled, so the next picture resolves its own unit and not this one.
    noPicture: () => settle(null),
    error: (e) => {
      // Terminal: a decoder that has errored decodes nothing further, and every
      // frame after this one depends on frames it did not produce.
      closed = true;
      disarm();
      drain();
      const refused = e instanceof Error && e.name === "NotSupportedError";
      // The exception's name and message travel with the sentence. The decoder that
      // knew what went wrong is gone by the time anyone reads it, and which name it
      // was is the whole diagnosis: `EncodingError` indicts the bytes the gateway
      // sent, where a platform name indicts the decoder they were fed to.
      handlers.onError(
        refused
          ? t("video.refused", { decode: format.decode })
          : t("video.decoderFailed", { why: `${e.name}: ${e.message}` }),
        !refused,
        format.decode,
      );
    },
  });
  // Configured here rather than on the first keyframe, because the gateway has already
  // said what this stream is.
  decoder.configure({
    // `codedWidth` and `codedHeight` are deliberately left out: the bitstream carries
    // the coded size, and the record header carries the *desktop* size, which is
    // smaller by up to a pixel in each axis and is not what a decoder should be told.
    codec: format.decode,
    // Told, where the gateway knows it: a hardware decoder in Chrome on Windows
    // labels its pictures so, and one that does not is put into it (`output`).
    ...(format.colour ? { colorSpace: format.colour } : {}),
    optimizeForLatency: true,
    // Software only where a hardware decoder is known to get the stream wrong
    // (`decodesInSoftware`). Everywhere else a browser decodes the stream however it
    // decodes the codec. What makes a hardware decoder safe on this dial is the
    // gateway rather than a hint. The decoder that goes quiet is the GPU-process one
    // — that is the signature of every stall, silence where a decode error belongs
    // and then a failed end-of-stream flush (see `stalled`), where a software
    // decoder answers every chunk on the calling thread, error and all — and what it
    // goes quiet under is churn: decode sessions built and torn down in quick
    // succession. The desktop's one stream is rebuilt only by a resize. The stall
    // backstop above stands whatever ends up decoding.
    ...(decodesInSoftware(format)
      ? { hardwareAcceleration: "prefer-software" as const }
      : {}),
  });

  return {
    decode(data, timestamp, keyframe, strip) {
      if (closed || decoder.state !== "configured") {
        return Promise.resolve(null);
      }
      if (keyNeeded && !keyframe) {
        return Promise.resolve(null);
      }
      keyNeeded = false;
      const frame = new Promise<DecodedPicture | null>((resolve) => {
        pending.push({ resolve });
      });
      rearm();
      try {
        decoder.decode(
          new EncodedVideoChunk({
            timestamp,
            type: keyframe ? "key" : "delta",
            data: data as Uint8Array<ArrayBuffer>,
          }),
          strip,
        );
      } catch (e) {
        // A chunk the decoder refused outright was never consumed, so the chain is cut
        // here exactly as an error cuts it: every later delta names this frame. Settling
        // one entry would also be wrong with others in flight — `settle` resolves the
        // oldest, whose output may still come and would land on this one's promise. So
        // the decoder goes, `drain` settles every entry in order, and `close()` rules
        // out a late output; the error asks for the keyframe a fresh decoder needs.
        shut();
        const name = e instanceof Error ? `${e.name}: ${e.message}` : String(e);
        handlers.onError(
          t("video.frameRefused", { why: name }),
          true,
          format.decode,
        );
      }
      return frame;
    },
    close: shut,
  };
}
