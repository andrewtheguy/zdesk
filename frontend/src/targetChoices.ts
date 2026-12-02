// What a session is started with: how the desktop is sized, whether the remote's
// sound is taken and as what, which of the target's own streams is passed if any,
// and where a second virtual display sits. Chosen under the target at the picker, before
// Start, and held for the life of the session — `connect` carries them and the
// gateway keeps them beside the target (src/config.rs, `Choices`).
//
// A module of its own because the rules are a pure function of three things — what
// the target's type offers (GET /api/targets), what this browser can take, and what
// was chosen last time — and the component that shows them cannot be imported
// without a browser.
//
// The rules:
// - The size a session will have is always shown, and is a choice only where
//   there are two: see `sizeOptions`.
// - An option the target's type does not offer has no row.
// - One it offers that cannot be had here is greyed, with the reason: Opus in
//   a browser with no audio decoder, or a passthrough this browser cannot take,
//   a picture its decoder refuses among them.
// - An RDP host's graphics pipeline is passed in every session, which is said and
//   not offered: the gateway composes none.
// - A High Performance Mac's picture is one of two, both passed through: its
//   HEVC, or its H.264, in that order: see `pictureOptions`. The first this
//   browser can take is taken until another is chosen, and where it takes
//   neither the target cannot start.
// - A Standard Mac's screens are shown one at a time or all at once, as Combined
//   Display: see `VIEWS`. Screen Sharing Standard's alone; no other target has a
//   combined view. One at a time until Combined is chosen.
// - A Standard Mac's picture shown one screen at a time is one of two: the Mac's
//   own Adaptive picture passed through (beta), which this page decodes, or the
//   gateway's tiles of the Mac's Full quality, which settle to lossless, named by
//   no passthrough: see `pictureOptions`. The Adaptive one until the other is
//   chosen, and neither greyed. Combined Display is the tiles of every screen, so
//   the Adaptive picture is greyed under it.
// - A `wlshare` target's picture is one of five, all wlshare's own and passed
//   through, which their labels leave unsaid, chosen in two kinds: adaptive, its
//   H.264 of the whole desktop, that video as VP9 at 4:4:4 or as H.264 at 4:4:4
//   in three planes, or its progressive tiles, all paced to the link;
//   or lossless, its tiles with motion, which settle to lossless, for Wi-Fi or
//   better, or its lossless tiles, exact throughout, for a wired connection,
//   neither for a phone or tablet: see
//   `pictureOptions` and `PICTURE_KINDS`. The video until another is chosen, each
//   greyed in a browser that cannot decode it: the video and the tiles' H.264
//   where there is no `VideoDecoder`, the VP9 where that decoder refuses it,
//   as Safari's does, the three planes where there is no such decoder or no
//   WebGL 2 to put them together on, the progressive and lossless tiles where the
//   page cannot compose an RDP host's pipeline.
// - Sound is ticked or not where the target offers it, and a ticked one is Opus
//   or lossless: see `soundRow`. Ticking takes Opus. A browser with no audio
//   decoder has no sound to tick, and one whose decoder does not play FLAC is
//   not offered lossless.
// - Where the second display sits is a choice on a target that asks its host for
//   two and tells it where each is: see `PLACEMENTS`.
// - This browser's camera and microphone are offered to the remote or not, each
//   ticked where the target has somewhere to put it, an RDP host or wlshare:
//   see `deviceRow`. Both experimental, and neither until somebody ticks it.
//   Each tick is the whole of its device's choice: the session plugs it, and
//   this browser's device opens while the remote uses it.
// - How the host draws an RDP pipeline is one of three on a target with the
//   pipeline on: high quality, H.264 full screen (beta), the one suggested for a
//   phone or tablet, or H.264 by region (alpha), which is not: see
//   `pipelineOptions`. A browser that cannot decode the H.264 is offered high
//   quality alone.
// - A target that can only be passed, in a browser that cannot take it, cannot
//   start, and Start says so before the remote is dialled: an RDP host's
//   pipeline in a page that cannot compose it, and a `wlshare` target's pictures,
//   every one, in a browser with no `VideoDecoder` and no compositor.
// - Which decoder takes the picture is no choice: the browser's own decodes the
//   H.264, and the page a Mac's passed HEVC where the gateway serves the decoder
//   for it, in WebAssembly wherever the browser's own decoder does not take it
//   (softwareDecoder.ts).

import { gatewayScoped } from "./gateway.ts";
import { type PlainKey, t } from "./i18n/index.ts";

/** A stream a target can pass untouched, as `/api/targets` names it. */
export type Passthrough =
  | "rdp-graphics"
  | "apple-media"
  | "apple-h264"
  | "apple-adaptive"
  | "wlshare-video"
  | "wlshare-vp9"
  | "wlshare-planes"
  | "wlshare-tiles-motion"
  | "wlshare-tiles-progressive"
  | "wlshare-tiles-lossless";

/** One entry of GET /api/targets. */
export interface TargetInfo {
  name: string;
  protocol: string;
  // The target's `subtype` where it has one, null otherwise. Shown because four
  // entries in this list can say `vnc` and mean a plain server, a wlshare one, a
  // Mac sharing its physical displays, and a Mac on one virtual display it will
  // disable them for — which is a difference somebody is choosing between here,
  // not discovering after connecting. See connectionLabel.ts.
  subtype: string | null;
  host: string;
  port: number;
  /** Whether the window can drive the desktop's size. */
  resize: boolean;
  /** The size the operator configured for the target, null where there is none. */
  size: Points | null;
  /**
   * The size a session keeps where none is configured. Null on a target no
   * session states a size for: a Mac sharing its physical displays.
   */
  defaultSize: Points | null;
  /** Whether the remote's sound is a choice. */
  audio: boolean;
  /**
   * Whether a page whose own decoder refuses this target's passed HEVC can
   * decode it in the software decoder the gateway serves.
   */
  software: boolean;
  /**
   * The streams this target can pass, in the picker's order: none, an RDP host's
   * graphics pipeline, a High Performance Mac's HEVC and its H.264, a Standard
   * Mac's Adaptive picture, or wlshare's video, its VP9, its three planes and its
   * three tiles.
   */
  passthroughs: Passthrough[];
  /** Whether where the second virtual display sits is a choice. */
  placement: boolean;
  /** Whether how the host draws the graphics pipeline is a choice. */
  pipeline: boolean;
  /**
   * Whether a Standard Mac's screens are shown one at a time or as Combined
   * Display: Screen Sharing Standard's alone.
   */
  standardView: boolean;
  /** Whether offering the remote this browser's camera is a choice (experimental). */
  camera: boolean;
  /** Whether offering the remote this browser's microphone is a choice (experimental). */
  microphone: boolean;
}

/** A desktop size in points. */
export interface Points {
  w: number;
  h: number;
}

/**
 * How a session's desktop is sized, as `connect` names it: kept at the target's
 * size (the configured one, or the default where it has none), kept at the
 * default on a target that configures another, or driven by this client's window.
 */
export type Sizing = "target" | "default" | "window";

/**
 * Whether a session takes the remote's sound, as `connect` names it, and what
 * the sound is sent as: Opus, or FLAC, which is lossless.
 */
export type Sound = "off" | "opus" | "flac";

/**
 * Where the second of two virtual displays sits against the first, as `connect`
 * names it.
 */
export type Placement = "right" | "left" | "top" | "bottom";

/**
 * How the host draws an RDP session's graphics pipeline, as `connect` names it:
 * in high quality, without H.264, or adaptive, in H.264 the host fits to the link, over
 * the whole desktop or only where it moves like video.
 */
export type Pipeline = "high-quality" | "adaptive-desktop" | "adaptive-region";

/**
 * How a Standard Mac's screens are shown, as `connect` names it: one at a time, its
 * own picture passed, or all at once as Combined Display, which the gateway codes.
 */
export type StandardView = "one" | "combined";

/** What `connect` carries. */
export interface Choices {
  size: Sizing;
  audio: Sound;
  /**
   * The stream of the target's to pass, where which is a choice: a Mac's HEVC,
   * its H.264 or its Adaptive picture, or wlshare's video, its VP9, its three
   * planes or one of its tiles.
   * Null where none is passed: a target whose picture the gateway codes, a
   * Standard Mac's whose tiles were chosen over its Adaptive picture, or one that
   * passes a stream in every session, which is not named.
   */
  passthrough: Passthrough | null;
  placement: Placement;
  pipeline: Pipeline;
  standardView: StandardView;
  /** Whether the remote is offered this browser's camera (experimental). */
  camera: boolean;
  /** Whether the remote is offered this browser's microphone (experimental). */
  microphone: boolean;
}

/** What this browser can do with a target. */
export interface Abilities {
  /**
   * What it said it can take, as its session socket states it. `appleMedia` is
   * its own decoder's answer about a Mac's HEVC.
   */
  appleMedia: boolean;
  rdpGraphics: boolean;
  /**
   * Whether it decodes the H.264 an RDP host draws regions of its pipeline with,
   * into the compositor (rdpH264.ts).
   */
  rdpH264: boolean;
  /**
   * Whether it decodes an RDP host's H.264 of the whole desktop, passed as video
   * and composed by nothing (videoCodecs.ts).
   */
  rdpVideo: boolean;
  /**
   * Whether it has a `VideoDecoder`, taken to decode a High Performance Mac's
   * H.264 without asking (videoCodecs.ts).
   */
  appleH264: boolean;
  /**
   * Whether its `VideoDecoder` takes wlshare's H.264, its video and its tiles'
   * moving regions, at High profile, which wlshare codes (videoCodecs.ts).
   */
  wlshareH264: boolean;
  /**
   * Whether its `VideoDecoder` takes wlshare's video as VP9 at 4:4:4, profile 1,
   * which Safari's does not (videoCodecs.ts).
   */
  wlshareVp9: boolean;
  /**
   * Whether it can show wlshare's video at 4:4:4 in three planes: its
   * `VideoDecoder` takes wlshare's H.264, and a WebGL 2 canvas off the page puts
   * the planes together (wlsharePlanes.ts).
   */
  wlsharePlanes: boolean;
  /** Whether this browser has an audio decoder, which every sound needs. */
  audio: boolean;
  /**
   * Whether that decoder plays lossless sound, FLAC, which Safari's does not
   * (flacSound.ts).
   */
  lossless: boolean;
  /** Whether this page can run its software HEVC decoder (softwareSupport.ts). */
  runsHevc: boolean;
  /**
   * What of this client a desktop can follow: its window on a desktop browser, its
   * screen, asked for once, on a tablet, and nothing on a phone, whose window is
   * no desktop's shape.
   */
  follows: "window" | "screen" | null;
}

/** One way a target's desktop can be sized. */
export interface SizeOption {
  value: Sizing;
  /** The size, as Start will ask for it. */
  label: string;
  note: string;
}

/** One format a target's sound can be sent as. */
export interface SoundFormat {
  value: Exclude<Sound, "off">;
  label: string;
  /** What choosing it does, or why it cannot be chosen here. */
  note: string;
  disabled: boolean;
}

/** Whether a target's sound is taken, and the formats a ticked one chooses between. */
export interface SoundRow {
  label: string;
  note: string;
  checked: boolean;
  /** Whether it cannot be ticked: no format plays here. */
  disabled: boolean;
  /** Opus first, which ticking it takes, then lossless. */
  formats: SoundFormat[];
}

/** A device of this browser's the remote can be offered: the camera or the microphone. */
export interface DeviceRow {
  label: string;
  note: string;
  checked: boolean;
}

/** One way the host can draw the pipeline. */
export interface PipelineOption {
  value: Pipeline;
  label: string;
  /** What choosing it does, or why it cannot be chosen here. */
  note: string;
  disabled: boolean;
}

/** One way a Standard Mac's screens can be shown. */
export interface ViewOption {
  value: StandardView;
  label: string;
  note: string;
}

/** One place the second display can sit. */
export interface PlacementOption {
  value: Placement;
  label: string;
}

/** A stream that is passed in every session, said rather than offered. */
export interface PassedNote {
  label: string;
  /** Why it is always passed. */
  note: string;
}

/** One way a Mac's or a wlshare desktop's picture can reach this browser. */
export interface PictureOption {
  /** What `connect` names: the stream passed, or null for the gateway's tiles. */
  value: Exclude<Passthrough, "rdp-graphics"> | null;
  label: string;
  /** What choosing it does, or why it cannot be chosen here. */
  note: string;
  disabled: boolean;
}

/**
 * A kind of picture, chosen first, under which one of its pictures is chosen:
 * wlshare's adaptive pictures or its lossless ones.
 */
export interface PictureKind {
  label: string;
  /** What choosing it does, or why none of its pictures can be chosen here. */
  note: string;
  disabled: boolean;
  /** Its pictures, in the picker's order. */
  pictures: PictureOption[];
}

/** A target's options as the picker shows them. */
export interface TargetOptions {
  /**
   * The ways this target's desktop can be sized here: never empty, a choice
   * where there are two, and otherwise the one size the session will have.
   */
  sizes: SizeOption[];
  /** The target's sound, as a choice: null where it offers none. */
  soundRow: SoundRow | null;
  /** This browser's camera, offered to the remote: null where the target has nowhere to put it. */
  cameraRow: DeviceRow | null;
  /** This browser's microphone, offered to the remote: null where the target has nowhere to put it. */
  microphoneRow: DeviceRow | null;
  /**
   * Where the second display can sit, on a target whose host is told: null
   * where it is not a choice.
   */
  placements: PlacementOption[] | null;
  /** How the host draws the pipeline, as a choice: null where it is none. */
  pipelines: PipelineOption[] | null;
  /** How a Standard Mac's screens are shown, as a choice: null elsewhere. */
  views: ViewOption[] | null;
  /** The target's stream where it is passed in every session: null otherwise. */
  passed: PassedNote | null;
  /**
   * The ways the target's picture can reach this browser, where that is a
   * choice: null otherwise.
   */
  pictures: PictureOption[] | null;
  /**
   * The same pictures in their kinds, where they are chosen kind first: null
   * where they are one list.
   */
  pictureKinds: PictureKind[] | null;
  /** What Start sends. */
  choices: Choices;
  /** Whether a session started with them carries the remote's sound. */
  sound: boolean;
  /** Why the target cannot start in this browser, or null. */
  blocked: string | null;
}

// An RDP host's graphics pipeline: passed in every session of a target that has
// it on, so said and not offered. Every text here is the page's language's, so
// it is asked for when the picker draws rather than once at load.
function rdpGraphics(): PassedNote & { blocked: string } {
  return {
    label: t("choice.rdpGraphics"),
    note: t("choice.rdpGraphics.note"),
    blocked: t("choice.rdpGraphics.blocked"),
  };
}

// The reasons a choice is greyed or a target cannot start are the `choice.no…`
// texts: a way of drawing the pipeline that this browser would compose
// (`noComposing`); wlshare's progressive tiles (`noProgressive`), which the
// module that composes an RDP host's pipeline decodes, where this page cannot
// run it, and its lossless tiles (`noLossless`), which the same module decodes;
// a `wlshare` target (`noWlsharePicture`) and a High Performance Mac
// (`noApplePicture`) in a browser that takes none of their pictures.

/**
 * Why a Mac's HEVC is greyed here: the browser's own decoder refuses it, and the
 * page cannot stand in, for want of a decoder from this gateway or of what the
 * decoder runs on (softwareSupport.ts).
 */
function noHevc(target: TargetInfo): string {
  return target.software ? t("choice.noHevc.page") : t("choice.noHevc.gateway");
}

/**
 * The ways a Mac's or a wlshare desktop's picture can reach this browser, in the
 * order the picker shows them: a High Performance Mac's HEVC passed through, and
 * its H.264; a Standard Mac's Adaptive picture passed through, and the gateway's
 * tiles of its Full quality; wlshare's video, that video as VP9 at 4:4:4 and as
 * H.264 at 4:4:4 in three planes, its progressive tiles, its tiles with motion and its lossless tiles, all passed
 * through and labelled without saying so.
 *
 * - The HEVC is greyed in a browser whose own decoder does not take it, unless
 *   the page decodes it itself, which it then does (softwareDecoder.ts). The
 *   socket states both answers, and the gateway passes the picture to a page that
 *   has either.
 * - The H.264 is greyed in a browser with no `VideoDecoder`: no page decoder
 *   stands in for it. Any that has one is taken to decode it, unasked.
 * - The Mac's Adaptive picture is never greyed, which every page decodes in WebAssembly
 *   (standardPicture.ts), nor the gateway's tiles, images every page decodes.
 * - wlshare's video and its tiles with motion, whose regions are H.264, are
 *   greyed in a browser with no `VideoDecoder`, as the Mac's H.264 is; its
 *   VP9 in one whose decoder refuses profile 1, as Safari's does, with no page
 *   decoder to stand in; its three planes in one with no `VideoDecoder` for
 *   its H.264 or no WebGL 2 to put them together on; its
 *   progressive and lossless tiles in one that cannot compose an RDP host's
 *   pipeline, whose module decodes them.
 */
function pictureOptions(
  target: TargetInfo,
  abilities: Abilities,
): PictureOption[] {
  const hevc = abilities.appleMedia || (target.software && abilities.runsHevc);
  const options: Record<Exclude<Passthrough, "rdp-graphics">, PictureOption> = {
    "apple-media": {
      value: "apple-media",
      label: t("choice.appleMedia"),
      note: hevc ? t("choice.appleMedia.note") : noHevc(target),
      disabled: !hevc,
    },
    "apple-h264": {
      value: "apple-h264",
      label: t("choice.appleH264"),
      note: abilities.appleH264
        ? t("choice.appleH264.note")
        : t("choice.appleH264.none"),
      disabled: !abilities.appleH264,
    },
    "apple-adaptive": {
      value: "apple-adaptive",
      label: t("choice.appleAdaptive"),
      note: t("choice.appleAdaptive.note"),
      disabled: false,
    },
    "wlshare-video": {
      value: "wlshare-video",
      label: t("choice.wlshareVideo"),
      note: abilities.wlshareH264
        ? t("choice.wlshareVideo.note")
        : t("choice.wlshareVideo.none"),
      disabled: !abilities.wlshareH264,
    },
    "wlshare-vp9": {
      value: "wlshare-vp9",
      label: t("choice.wlshareVp9"),
      note: abilities.wlshareVp9
        ? t("choice.wlshareVp9.note")
        : t("choice.wlshareVp9.none"),
      disabled: !abilities.wlshareVp9,
    },
    "wlshare-planes": {
      value: "wlshare-planes",
      label: t("choice.wlsharePlanes"),
      note: abilities.wlsharePlanes
        ? t("choice.wlsharePlanes.note")
        : t("choice.wlsharePlanes.none"),
      disabled: !abilities.wlsharePlanes,
    },
    "wlshare-tiles-progressive": {
      value: "wlshare-tiles-progressive",
      label: t("choice.wlshareProgressive"),
      note: abilities.rdpGraphics
        ? t("choice.wlshareProgressive.note")
        : t("choice.noProgressive"),
      disabled: !abilities.rdpGraphics,
    },
    "wlshare-tiles-motion": {
      value: "wlshare-tiles-motion",
      label: t("choice.wlshareMotion"),
      note: abilities.wlshareH264
        ? t("choice.wlshareMotion.note")
        : t("choice.wlshareMotion.none"),
      disabled: !abilities.wlshareH264,
    },
    "wlshare-tiles-lossless": {
      value: "wlshare-tiles-lossless",
      label: t("choice.wlshareLossless"),
      note: abilities.rdpGraphics
        ? t("choice.wlshareLossless.note")
        : t("choice.noLossless"),
      disabled: !abilities.rdpGraphics,
    },
  };
  const offered = target.passthroughs.flatMap((passthrough) =>
    passthrough === "rdp-graphics" ? [] : [options[passthrough]],
  );
  // A Standard Mac's other picture is coded here, and names no passthrough.
  return target.passthroughs.includes("apple-adaptive")
    ? [...offered, gatewayAdaptive()]
    : offered;
}

// wlshare's pictures in their two kinds, the picker's order: adaptive, paced to
// the link and never lossless, and lossless, for a link with room: Wi-Fi or
// better where it settles to lossless, wired where it is lossless throughout.
const PICTURE_KINDS: {
  label: PlainKey;
  note: PlainKey;
  pictures: readonly Passthrough[];
}[] = [
  {
    label: "choice.kind.adaptive",
    note: "choice.kind.adaptive.note",
    pictures: [
      "wlshare-video",
      "wlshare-vp9",
      "wlshare-planes",
      "wlshare-tiles-progressive",
    ],
  },
  {
    label: "choice.kind.lossless",
    note: "choice.kind.lossless.note",
    pictures: ["wlshare-tiles-motion", "wlshare-tiles-lossless"],
  },
];

/**
 * `pictures` in their kinds, where they are wlshare's: null for any other
 * target's, which are one list. A kind none of whose pictures can be had here is
 * greyed, with their reasons.
 */
function pictureKinds(pictures: PictureOption[] | null): PictureKind[] | null {
  if (
    !pictures?.some((option) => option.value?.startsWith("wlshare-") === true)
  ) {
    return null;
  }
  return PICTURE_KINDS.map((kind) => {
    const members = pictures.filter(
      (option) => option.value !== null && kind.pictures.includes(option.value),
    );
    const disabled = members.every((option) => option.disabled);
    return {
      label: t(kind.label),
      note: disabled
        ? [...new Set(members.map((option) => option.note))].join(
            t("choice.noteSeparator"),
          )
        : t(kind.note),
      disabled,
      pictures: members,
    };
  });
}

// The gateway's own picture of a Standard Mac: its lossless Full quality, zlib,
// inflated by the gateway and coded as the tiles, as any picture coded here is.
function gatewayAdaptive(): PictureOption {
  return {
    value: null,
    label: t("choice.gatewayAdaptive"),
    note: t("choice.gatewayAdaptive.note"),
    disabled: false,
  };
}

function followed(follows: "window" | "screen"): SizeOption {
  return follows === "window"
    ? {
        value: "window",
        label: t("choice.size.window"),
        note: t("choice.size.window.note"),
      }
    : {
        value: "window",
        label: t("choice.size.screen"),
        note: t("choice.size.screen.note"),
      };
}

/**
 * The ways `target`'s desktop can be sized from a client that `follows`.
 *
 * - A target the window cannot drive keeps one size: the configured one, or the
 *   default.
 * - One it can drive follows a desktop browser's window or a tablet's screen, and
 *   offers the configured size beside that where there is one.
 * - A phone has nothing a desktop could follow, so there the choice is between the
 *   configured size and the default.
 */
function sizeOptions(
  target: TargetInfo,
  follows: Abilities["follows"],
): SizeOption[] {
  if (!target.defaultSize) {
    return [
      {
        value: "target",
        label: t("choice.size.remote"),
        note: t("choice.size.remote.note"),
      },
    ];
  }
  // The default says so in its label, where it is seen without asking.
  const kept = (
    size: Points,
    value: Sizing,
    fallback: boolean,
  ): SizeOption => ({
    value,
    label: fallback
      ? t("choice.size.default", { w: size.w, h: size.h })
      : t("choice.size.points", { w: size.w, h: size.h }),
    note: fallback
      ? t("choice.size.default.note")
      : t("choice.size.configured.note"),
  });
  const configured = target.size ? [kept(target.size, "target", false)] : [];
  if (target.resize && follows) {
    return [...configured, followed(follows)];
  }
  if (target.size === null) {
    return [kept(target.defaultSize, "target", true)];
  }
  return target.resize
    ? [...configured, kept(target.defaultSize, "default", true)]
    : configured;
}

/**
 * `target`'s sound as the picker shows it: nothing where it offers none, and
 * otherwise a tick and, under a ticked one, Opus or FLAC. Ticking it takes
 * Opus. A browser whose decoder does not play FLAC greys it with the reason,
 * and one with no audio decoder has nothing to tick. A format remembered from
 * before that does not play here is not sent, and stays remembered for a
 * browser that plays it.
 */
function soundRow(
  target: TargetInfo,
  remembered: Sound | undefined,
  plays: boolean,
  lossless: boolean,
): { row: SoundRow | null; audio: Sound } {
  if (!target.audio) {
    return { row: null, audio: "off" };
  }
  const formats: SoundFormat[] = [
    {
      value: "opus",
      label: "Opus",
      note: !plays ? t("choice.sound.noDecoder") : t("choice.sound.opus.note"),
      disabled: !plays,
    },
    {
      value: "flac",
      label: "FLAC",
      note: lossless
        ? t("choice.sound.flac.note")
        : !plays
          ? t("choice.sound.noDecoder")
          : t("choice.sound.flac.none"),
      disabled: !lossless,
    },
  ];
  // What was chosen last time, where it plays here.
  const audio =
    formats.find((format) => format.value === remembered && !format.disabled)
      ?.value ?? "off";
  return {
    row: {
      label: t("choice.sound"),
      note: plays ? t("choice.sound.note") : t("audio.noDecoder"),
      checked: audio !== "off",
      disabled: !plays,
      formats,
    },
    audio,
  };
}

// This browser's devices, offered to the remote where the target has somewhere to
// put them: an RDP host over its channels, wlshare over its extensions. Each
// tick plugs its device in for the session, and this browser's camera or
// microphone opens while an application on the remote uses it.
const DEVICES: Record<
  "camera" | "microphone",
  { label: PlainKey; note: PlainKey }
> = {
  camera: { label: "choice.camera", note: "choice.camera.note" },
  microphone: { label: "choice.microphone", note: "choice.microphone.note" },
};

/**
 * `target`'s `device` as the picker shows it: nothing where it has nowhere to put
 * it, and otherwise a tick, off until somebody ticks it.
 */
function deviceRow(
  target: TargetInfo,
  device: "camera" | "microphone",
  remembered: boolean | undefined,
): { row: DeviceRow | null; offered: boolean } {
  if (!target[device]) {
    return { row: null, offered: false };
  }
  const offered = remembered === true;
  const { label, note } = DEVICES[device];
  return { row: { label: t(label), note: t(note), checked: offered }, offered };
}

// A Standard Mac's screens: one at a time, the Mac's own picture passed, or every
// screen at once as Combined Display, which the gateway codes from the Mac's Full
// quality, a screen denser than this display scaled down to it there.
function views(): ViewOption[] {
  return [
    {
      value: "one",
      label: t("choice.view.one"),
      note: t("choice.view.one.note"),
    },
    {
      value: "combined",
      label: t("choice.view.combined"),
      note: t("choice.view.combined.note"),
    },
  ];
}

// Why a Standard Mac's own picture is no choice under Combined Display is
// `choice.view.combinedPicture`.

// The second display against the first: the edge of the first a window dragged
// over arrives on the second from. The right is where it has always been.
function placements(): PlacementOption[] {
  return [
    { value: "right", label: t("choice.placement.right") },
    { value: "left", label: t("choice.placement.left") },
    { value: "top", label: t("choice.placement.top") },
    { value: "bottom", label: t("choice.placement.bottom") },
  ];
}

/**
 * `target`'s pipeline as the picker shows it: nothing where it is no choice, and
 * otherwise high quality, H.264 full screen or H.264 by region. Each is greyed
 * where this browser cannot have it: high quality and the region are composed
 * here, and full screen is played as video, which needs a decoder alone. One
 * remembered from before that is greyed is not sent, and stays remembered for a
 * browser that can; what is sent instead is high quality, or full screen in a
 * browser that cannot compose.
 */
function pipelineOptions(
  target: TargetInfo,
  remembered: Pipeline | undefined,
  abilities: Pick<Abilities, "rdpGraphics" | "rdpH264" | "rdpVideo">,
): { options: PipelineOption[] | null; pipeline: Pipeline } {
  if (!target.pipeline) {
    return { options: null, pipeline: "high-quality" };
  }
  const composes = abilities.rdpGraphics;
  const noDecoder = t("choice.pipeline.noDecoder");
  const noComposing = t("choice.noComposing");
  const options: PipelineOption[] = [
    {
      value: "high-quality",
      label: t("choice.pipeline.highQuality"),
      note: composes ? t("choice.pipeline.highQuality.note") : noComposing,
      disabled: !composes,
    },
    {
      value: "adaptive-desktop",
      label: t("choice.pipeline.desktop"),
      note: abilities.rdpVideo ? t("choice.pipeline.desktop.note") : noDecoder,
      disabled: !abilities.rdpVideo,
    },
    {
      value: "adaptive-region",
      label: t("choice.pipeline.region"),
      note: !composes
        ? noComposing
        : abilities.rdpH264
          ? t("choice.pipeline.region.note")
          : noDecoder,
      disabled: !composes || !abilities.rdpH264,
    },
  ];
  const able = (pipeline: Pipeline) =>
    options.some((option) => option.value === pipeline && !option.disabled);
  const pipeline =
    remembered !== undefined && able(remembered)
      ? remembered
      : !composes && abilities.rdpVideo
        ? "adaptive-desktop"
        : "high-quality";
  return { options, pipeline };
}

/**
 * `target`'s screens and picture as the picker shows them: one at a time or
 * Combined Display on a Standard Mac, the remembered one where it is offered, and
 * the Mac's pictures, the passed one greyed under Combined Display, which is the
 * gateway's tiles.
 */
function viewRows(
  target: TargetInfo,
  remembered: StandardView | undefined,
  abilities: Abilities,
): {
  views: ViewOption[] | null;
  standardView: StandardView;
  pictures: PictureOption[] | null;
} {
  const shown = target.standardView ? views() : null;
  const standardView =
    shown?.find((option) => option.value === remembered)?.value ?? "one";
  const offered = target.passthroughs.some(
    (passthrough) => passthrough !== "rdp-graphics",
  )
    ? pictureOptions(target, abilities)
    : null;
  const pictures =
    standardView === "combined" && offered
      ? offered.map((option) =>
          option.value === null
            ? option
            : {
                ...option,
                note: t("choice.view.combinedPicture"),
                disabled: true,
              },
        )
      : offered;
  return { views: shown, standardView, pictures };
}

/**
 * The options under `target`, from what was `remembered` for it and what this
 * browser can do. A size the operator configured is the size until somebody
 * chooses another, and no remote's sound starts playing until somebody asks.
 */
export function targetOptions(
  target: TargetInfo,
  remembered: Partial<Choices> | undefined,
  abilities: Abilities,
): TargetOptions {
  const sizes = sizeOptions(target, abilities.follows);
  const size =
    sizes.find((option) => option.value === remembered?.size)?.value ??
    sizes[0].value;
  const sound = soundRow(
    target,
    remembered?.audio,
    abilities.audio,
    abilities.lossless,
  );
  const drawn = pipelineOptions(target, remembered?.pipeline, abilities);
  const camera = deviceRow(target, "camera", remembered?.camera);
  const microphone = deviceRow(target, "microphone", remembered?.microphone);
  // An RDP host's pipeline is passed whatever is chosen.
  const always = target.passthroughs.includes("rdp-graphics");
  const graphics = rdpGraphics();
  const passed: PassedNote | null = always
    ? { label: graphics.label, note: graphics.note }
    : null;
  const { views, standardView, pictures } = viewRows(
    target,
    remembered?.standardView,
    abilities,
  );
  // What was chosen last time, where it can be had here, and otherwise the
  // first that can: a Standard Mac's pictures always can. A remembered null is
  // the gateway's tiles where those are a choice, and nothing chosen anywhere
  // else.
  const able = pictures?.filter((option) => !option.disabled) ?? [];
  const passthrough =
    (
      able.find(
        (option) =>
          remembered !== undefined &&
          "passthrough" in remembered &&
          option.value === remembered.passthrough,
      ) ?? able[0]
    )?.value ?? null;
  const placed = target.placement ? placements() : null;
  const choices: Choices = {
    size,
    audio: sound.audio,
    passthrough,
    placement:
      placed?.find((option) => option.value === remembered?.placement)?.value ??
      "right",
    pipeline: drawn.pipeline,
    standardView,
    camera: camera.offered,
    microphone: microphone.offered,
  };
  return {
    sizes,
    soundRow: sound.row,
    cameraRow: camera.row,
    microphoneRow: microphone.row,
    placements: placed,
    pipelines: drawn.options,
    views,
    passed,
    pictures,
    pictureKinds: pictureKinds(pictures),
    choices,
    // High Performance's sound comes with its picture, so it has no row and is
    // always there, for a browser that can play it.
    sound:
      choices.audio !== "off" ||
      (target.passthroughs.includes("apple-media") && abilities.audio),
    blocked: blockedReason(target, abilities, able.length > 0),
  };
}

/**
 * Why `target` cannot start here, or null: its only pictures are ones this
 * browser cannot take. An RDP host's pipeline in a page that cannot compose it,
 * and a High Performance Mac or a `wlshare` target with no picture `pictured`
 * here.
 */
function blockedReason(
  target: TargetInfo,
  abilities: Abilities,
  pictured: boolean,
): string | null {
  if (
    target.passthroughs.includes("rdp-graphics") &&
    !abilities.rdpGraphics &&
    !(target.pipeline && abilities.rdpVideo)
  ) {
    return rdpGraphics().blocked;
  }
  if (target.passthroughs.includes("apple-media") && !pictured) {
    return t("choice.noApplePicture");
  }
  if (target.protocol === "vnc" && target.subtype === "wlshare" && !pictured) {
    return t("choice.noWlsharePicture");
  }
  return null;
}

// Remembered per target, in this browser, as lasting choices about how each
// desktop is used from this machine: localStorage rather than sessionStorage, so
// they survive a new tab. Under the gateway's name: another gateway on the origin
// may have a target of the same name that is another desktop.
const CHOICES_KEY = gatewayScoped("zdesk.targetChoices");

/** Every target's remembered choices, by name. Empty where nothing can be read. */
export function readRememberedChoices(): Record<string, Partial<Choices>> {
  try {
    const stored: unknown = JSON.parse(
      localStorage.getItem(CHOICES_KEY) ?? "{}",
    );
    return stored !== null && typeof stored === "object"
      ? (stored as Record<string, Partial<Choices>>)
      : {};
  } catch {
    return {}; // storage disabled or blocked, or not what this wrote
  }
}

/**
 * `remembered` with `key` set for `target`, written back. Only a choice somebody
 * could change is ever remembered: a greyed row says what this browser or this
 * gateway can do, which is not a choice to carry to another.
 */
export function rememberChoice<K extends keyof Choices>(
  remembered: Record<string, Partial<Choices>>,
  target: string,
  key: K,
  value: Choices[K],
): Record<string, Partial<Choices>> {
  const next = {
    ...remembered,
    [target]: { ...remembered[target], [key]: value },
  };
  try {
    localStorage.setItem(CHOICES_KEY, JSON.stringify(next));
  } catch {
    // Not persisted; the choice still holds for this page.
  }
  return next;
}
