// What the "This session" card says about the sound and the video, in the same
// register as the Render row above them.
//
// A module of its own for the reason `connectionLabel.ts` is one: these are pure
// functions of what arrived on the wire, and a test of a string should not have to
// stand up a fake browser to import the component that shows it.
//
// The Render row already says what the *gateway* resolved to. These two say what
// this browser ended up doing with it, which is a different fact and the one that
// is otherwise invisible: `render` names a motion codec but never says a stream
// decoder was configured, and it says nothing at all about audio, whose format is
// announced only on the audio socket. Until they existed, "why is there no sound"
// and "which decoder is this browser running" were answerable only by reading the
// console.

import { t } from "./i18n/index.ts";
import { noAudioDecoder } from "./preflight.ts";
import type { HoldCause } from "./protocol.ts";

/**
 * Why this browser cannot play a session's sound at all (useRemoteDesktop): it
 * has no audio decoder for what the session sends, or the session is a High Performance Mac's, whose sound is always its AAC-ELD,
 * and this browser decoded that in neither form at load (appleMedia.ts).
 */
export type AudioBlock = "decoder" | "aac-eld";

/** What the menu's greyed Audio button reads, and the reason behind it. */
export function audioBlockCopy(block: AudioBlock): {
  button: string;
  reason: string;
} {
  return block === "decoder"
    ? { button: t("audio.block.decoder"), reason: noAudioDecoder() }
    : {
        button: t("audio.block.aacEld"),
        reason: t("audio.block.aacEldReason"),
      };
}

/**
 * The wire fields of `audioFormat`, minus the `OpusHead` bytes and the samples in
 * a packet.
 *
 * Only the decoder wants those; this describes the stream to a person, and the
 * client keeps exactly what it can show rather than parking a `Uint8Array` in React
 * state for the life of the session.
 */
export interface AudioStreamInfo {
  codec: string;
  sampleRate: number;
  channels: number;
  // The remote's own packets, passed through untouched — a High Performance
  // Mac's AAC-ELD, wlshare's Opus or FLAC — rather than coded by the gateway.
  passthrough: boolean;
}

/** Everything the Audio row is derived from. See `useRemoteDesktop`. */
export interface AudioRow {
  /** Why this browser cannot play the session's sound, or null where it can. */
  blocked: AudioBlock | null;
  /** The session carries sound at all (`audio` on `connected`). */
  available: boolean;
  /** This browser asked for it. Never proof that any is arriving. */
  enabled: boolean;
  /** A decoder that refused or failed, which is also why `enabled` went false. */
  error: string | null;
  /** The format the decoder was built from, or null before one arrived. */
  stream: AudioStreamInfo | null;
}

// 48 kHz, written the way somebody comparing it to a device's rate would say it.
// A fractional rate such as 44.1 kHz keeps its fraction.
function rateLabel(hz: number): string {
  const khz = hz / 1000;
  return t("media.khz", { rate: Number.isInteger(khz) ? khz : khz.toFixed(1) });
}

function channelsLabel(count: number): string {
  if (count === 1) {
    return t("media.mono");
  }
  return count === 2 ? t("media.stereo") : t("media.channels", { count });
}

/**
 * The stream itself: codec, rate, channels, and whose stream it is, as the Video
 * row says of the picture.
 */
function streamLabel(stream: AudioStreamInfo): string {
  return t("media.audioStream", {
    codec: stream.codec,
    rate: rateLabel(stream.sampleRate),
    channels: channelsLabel(stream.channels),
    whose: stream.passthrough
      ? t("media.passthrough")
      : t("media.encodedByGateway"),
  });
}

/**
 * The Audio row.
 *
 * The failure is reported ahead of everything else because it is the only state
 * here that is *wrong* rather than merely off.
 */
export function audioLabel(row: AudioRow): string {
  // Asked first: a session started here has no sound to be "None in" because this
  // browser could not have asked for any.
  if (row.blocked === "decoder") {
    return t("info.audio.unsupported");
  }
  if (row.blocked === "aac-eld") {
    return t("info.audio.aacEldUnsupported");
  }
  if (!row.available) {
    return t("info.audio.none");
  }
  if (row.error) {
    return t("info.audio.stopped", { error: row.error });
  }
  if (!row.enabled) {
    return t("info.audio.muted");
  }
  // Enabled is a click; the format is a round trip later, and the gap is real on a
  // remote that has to arm its audio bridge first.
  return row.stream ? streamLabel(row.stream) : t("info.audio.waiting");
}

/** Everything the Camera and Microphone rows are derived from. See `useRemoteDesktop`. */
export interface DeviceRow {
  /** The session was started with the picker's tick (`camera` or `microphone` on `connected`). */
  offered: boolean;
  /** The device's socket is open, so the remote has it plugged in. */
  plugged: boolean;
  /** An application on the remote is using it, and with it this browser's device. */
  streaming: boolean;
  /** Why it is not working: unplugged when `plugged` is false, and otherwise
   *  this browser's device refusing to open. */
  error: string | null;
}

// Both rows' shared shape. This browser's device is opened only while an
// application on the remote uses it, so "plugged in" with the light off is the
// normal state, and the row says so rather than leaving it to look broken.
function deviceLabel(row: DeviceRow, inUse: string, idle: string): string {
  if (!row.offered) {
    return t("info.device.notOffered");
  }
  if (!row.plugged) {
    return row.error
      ? t("info.device.notPlugged", { error: row.error })
      : t("info.device.plugging");
  }
  if (row.error) {
    return t("info.device.pluggedBut", { error: row.error });
  }
  return row.streaming ? inUse : t("info.device.pluggedIdle", { idle });
}

/** The Camera row: whether this session offers the remote a camera, set at the
 *  picker, and what has become of it. */
export function cameraLabel(row: DeviceRow): string {
  return deviceLabel(row, t("info.camera.inUse"), t("info.camera.idle"));
}

/** The Microphone row: the Camera row's twin, for the Microphone tick. */
export function micLabel(row: DeviceRow): string {
  return deviceLabel(row, t("info.mic.inUse"), t("info.mic.idle"));
}

/** The Render row: the picture this session resolved to. */
export function renderLabel(plan: string): string {
  return plan || t("info.waitingForTarget");
}

/** The wire fields of `hostPicture`: what an RDP host's pipeline has drawn with. */
export interface HostPicture {
  lossless: boolean;
  codecs: string[];
  /**
   * The chroma of its H.264: 4:4:4 once an AVC444 chroma view has come, which a
   * Windows host sends only when it encodes on its GPU, and 4:2:0 before; null
   * without H.264.
   */
  h264Chroma: "4:4:4" | "4:2:0" | null;
}

/**
 * The Host's picture row of an RDP session with the graphics pipeline: whether
 * what the host has drawn so far is lossless, with which codecs, and the chroma
 * of its H.264, since AVC444v2 is 4:2:0 without its chroma views.
 * Null on any other session, which has no row; an empty list is a pipeline that
 * has drawn nothing yet.
 */
export function hostPictureLabel(picture: HostPicture): string {
  if (picture.codecs.length === 0) {
    return t("info.hostPicture.nothing");
  }
  const named = picture.codecs.join(", ");
  const codecs = picture.h264Chroma
    ? `${named}, ${t("info.hostPicture.h264Chroma", { chroma: picture.h264Chroma })}`
    : named;
  return picture.lossless
    ? t("info.hostPicture.lossless", { codecs })
    : t("info.hostPicture.lossy", { codecs });
}

/**
 * The wire fields of `videoFormat` — every stream the remote's own, passed through
 * untouched — or a picture that is no stream.
 */
export interface VideoStreamInfo {
  decode: string;
  // Not a stream at all: an RDP host's graphics pipeline, composed here
  // (`graphicsStart`). No decoder is configured and `decode` names nothing.
  composed?: boolean;
  // Not a stream either: a Mac's Adaptive picture, decoded by this page
  // (`standardStart`). No decoder is configured and `decode` names nothing.
  standard?: boolean;
  // Nor this: tiles, the gateway's or wlshare's, images this page decodes
  // (`tilesStart`). `decode` names nothing.
  tiles?: boolean;
  // wlshare's tiles' moving regions, an H.264 stream each, by the host's
  // hardware encoder or libx264: the first region's `regionFormat`, and
  // absent until one has moved, as it always is of the gateway's tiles, which
  // have none.
  regions?: string;
  // Decoded by the page's WebAssembly decoder (softwareDecoder.ts) and not by
  // the browser's own: a Mac's HEVC where the browser's own does not take it.
  software?: boolean;
  // HEVC at 4:4:4 that the browser's own decoder was seen to hand back at 4:2:0
  // (hevcColour.ts), as Safari's may: a Mac's, since wlshare's is not asked for
  // of such a browser.
  colourHalved?: boolean;
  // How many strips each picture of the stream comes in, where more than one.
  strips?: number;
}

/**
 * The Video row: the exact configuration the decoder was built with, whose
 * stream it decodes, in how many strips where its pictures come in strips, and
 * which decoder that is, the browser's own or one of the
 * page's in WebAssembly, saying so where the browser's own halves the stream's
 * colour, or what the row is waiting for before the stream's format has
 * arrived. While the desktop is held, past the ceiling of the stream that
 * carries it, there is no picture, whatever decoder was built before.
 */
export function videoLabel(
  stream: VideoStreamInfo | null,
  held: HoldCause | null,
): string {
  if (stream?.standard) {
    return t("info.video.standard");
  }
  if (held === "size") {
    return t("info.video.oversize");
  }
  if (!stream) {
    return t("info.video.waiting");
  }
  if (stream.composed) {
    return t("info.video.composed");
  }
  if (stream.tiles) {
    // Every region is H.264, which the browser's own decoder decodes.
    return stream.regions
      ? t("info.video.regions", { regions: stream.regions })
      : t("info.video.tiles");
  }
  const decoder = stream.software
    ? t("info.video.softwareDecoder")
    : stream.colourHalved
      ? t("info.video.nativeDecoderHalved")
      : t("info.video.nativeDecoder");
  return stream.strips !== undefined && stream.strips > 1
    ? t("info.video.streamStrips", {
        decode: stream.decode,
        count: stream.strips,
        decoder,
      })
    : t("info.video.stream", { decode: stream.decode, decoder });
}
