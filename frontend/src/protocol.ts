// Wire protocol shared (in shape) with the Rust backend `src/protocol.rs`.
//
// Browser -> server: input events as JSON text frames on `/ws`, camera H.264 on
// `/ws/camera`, and microphone Opus on `/ws/mic`.
// Server -> browser: screen batches on `/ws` and audio frames on `/ws/audio`,
// with their kind in the first byte. Tagged JSON text carries session control on
// `/ws`, the audio format on `/ws/audio`, and remote start/stop decisions on the
// camera and microphone sockets.

import type { Choices } from "./targetChoices.ts";

// "back" and "forward" are the side buttons of a five-button mouse. No engine
// acts on them today — RDP and VNC drop them for want of anywhere to put them.
export type MouseButton = "left" | "middle" | "right" | "back" | "forward";

// What a wheel delta is measured in: the DOM's deltaMode, by name. Carried
// because only the browser knows — the remote cannot tell a three-pixel trackpad
// glide from a three-line wheel notch, and treating every delta as lines is what
// made trackpad scrolling jump. A "notch" is a wheel's step the browser priced
// in pixels and wheelFromEvent recognised anyway: a remote that takes a
// distance as a distance scrolls a notch's ~100 pixels several steps too far.
export type WheelUnit = "pixel" | "line" | "page" | "notch";

// Where a magnify or rotate message stands in its gesture.
export type GesturePhase = "began" | "changed" | "ended";

// Browser -> server: input events captured over the remote canvas, plus
// viewport reports (the desired remote desktop size, in points: the room the
// browser has, in CSS pixels — the engine renders them at its own density, so
// the report needs no scale this browser may not have been told yet. Engines
// that support dynamic resize act on them, the rest ignore them).
export type ClientMsg =
  | { type: "mouseMove"; x: number; y: number }
  // `clicks` is the browser's own click count for the press (MouseEvent.detail):
  // 1 for a single click, 2 for the second of a double. A Mac on Apple's revision
  // is given it; RDP and plain RFB carry button state alone and let the guest
  // count.
  | {
      type: "mouseButton";
      button: MouseButton;
      pressed: boolean;
      clicks: number;
    }
  | { type: "wheel"; dx: number; dy: number; unit: WheelUnit }
  // A trackpad's gestures at the pointer, sent only to a remote whose
  // `remoteOs` says `gestures`: see macGestures.ts. A smart zoom is a
  // two-finger double-tap; a pinch's `by` is how much larger since the last, a
  // rotation's degrees since the last, counterclockwise positive.
  | { type: "smartZoom" }
  // A glide's coasting after the fingers lift, in pixels, which Chromium marks
  // as wheel `momentum`. Sent only to a remote whose `remoteOs` says `gestures`.
  | { type: "coast"; dx: number; dy: number }
  | { type: "magnify"; by: number; phase: GesturePhase }
  | { type: "rotate"; by: number; phase: GesturePhase }
  // `caps` carries KeyboardEvent.getModifierState("CapsLock") so the backend
  // knows the lock state authoritatively (it can't otherwise tell CapsLock is
  // already on at connect time). Synthetic sends without a real event pass
  // false — they express case through an explicit Shift code instead.
  // `key` is what the browser's own layout typed (layoutKey.ts), which a
  // wlshare target is sent instead of what a US keyboard types at `code`;
  // empty for a key the page makes itself.
  | { type: "key"; code: string; pressed: boolean; caps: boolean; key: string }
  // Requested desktop size in points (CSS pixels). Engines apply their own policy.
  // The gateway raises a Mac's to no less than its own client's smallest.
  | { type: "viewport"; w: number; h: number }
  // Restore the target-defined default size; distinct from sending no request.
  // What this client shows a desktop on: the size it asks for in CSS pixels, the
  // same its `viewport` states (a pointer client's window, a tablet's screen in
  // landscape), and its screen's density in hundredths
  // (`devicePixelRatio * 100`, so 100 for a 1x screen and 200 for a Retina
  // one). Sent on connect and again whenever the density changes. Mid-session
  // only the density is acted on (RDP density matching, a High Performance Mac
  // re-rendering at the new density); the size fields matter at session-open,
  // where `connect` carries the same shape.
  | { type: "hostDisplay"; w: number; h: number; scale: number }
  // Session control (handled by the server's session slot, not an engine):
  // start a target from the post-login picker, or tear the session down and
  // switch back to it. The connect names the size this client asks for, so a
  // session that follows the window opens at it and is not resized straight
  // after — by the time a viewport message could arrive, the opening size has
  // already been asked of the remote. `choices` is what was chosen under the target before
  // Start, held for the life of the session (targetChoices.ts).
  | {
      type: "connect";
      target: string;
      display: { w: number; h: number; scale: number };
      choices: Choices;
    }
  | { type: "disconnect" }
  // Clipboard bridge. The backend owns the clipboard data: "clipboard" puts
  // text on the remote's clipboard, "clipboardRequest" asks for the remote's
  // current text and is answered with a `clipboard` control message. Both are
  // sent either by the floating menu's Clipboard panel or by the automatic
  // sync in useRemoteDesktop, which pushes the local OS clipboard on focus
  // where the browser permits reading it. Nothing is retained here. The panel's
  // carries an `id`, answered once with `clipboardSent`; a push carries none.
  | { type: "clipboard"; text: string; id?: number }
  | { type: "clipboardRequest" }
  // Select an opaque id from the latest `displays` message.
  | { type: "selectDisplay"; id: number }
  // Re-announce the desktop size and repaint everything. A recovery command for
  // a canvas that has gone wrong; the
  // browser has no button for it, since there is a reload right there.
  | { type: "refresh" }
  // There is no audio message. Subscribing is opening `/ws/audio`, and stopping is
  // closing it — see useRemoteDesktop's `setAudio`. The UI click that does it also
  // authorizes playback, which is why it has to be a click either way.
  // The page asking whether what it sends is arriving, answered at once with a
  // `pong` naming the same `n`. Its link to the gateway can stop with the socket
  // still open and the last picture still up; see linkWatch.ts.
  | { type: "ping"; n: number }
  // Whether the page holding the session is hidden (its tab in the background,
  // its window minimised or covered, its screen locked), sent by that page on
  // its session socket whenever it changes and once at connect. A Standard Mac's
  // picture is paused by it, as Apple's viewer pauses while its window is hidden;
  // every other remote ignores it.
  | { type: "visibility"; hidden: boolean }
  // The paint worker finished this batch after its ordered parse/decode/draw
  // pass. The sequence came from the batch header; the timings make the
  // browser backlog visible to the gateway instead of stopping at WebSocket
  // delivery, which has no receive-side backpressure signal.
  | {
      type: "paintAck";
      sequence: number;
      queuedMs: number;
      drawMs: number;
    }
  // The camera socket's opening message — its only inbound text — announcing
  // the H.264 the browser's encoder will produce. Sending it is what plugs the
  // virtual device into the remote; never sent on the session socket. The rate
  // is rational because both ends speak one (29.97 is 30000/1001).
  | {
      type: "cameraFormat";
      width: number;
      height: number;
      fpsNumerator: number;
      fpsDenominator: number;
    }
  // The camera socket's other message: this browser's camera could not be
  // opened for the remote's opening, or stopped giving pictures during it.
  | { type: "cameraUnavailable" };

// What became of a clipboard the panel sent: see `clipboardSent`.
export type ClipboardOutcome = "taken" | "refused" | "unconfirmed";

// Ceiling on one clipboard transfer, mirroring MAX_CLIPBOARD_BYTES in
// src/protocol.rs. The backend refuses anything over it in either direction;
// checking here too is what lets the panel say so before the round trip.
export const MAX_CLIPBOARD_BYTES = 524_288;

export interface ClipboardSnapshot {
  text: string;
  // Unix epoch milliseconds when zdesk observed the remote clipboard
  // change. Null is honest for clipboard content that predates this session.
  changedAtMs: number | null;
  // Set when the remote's clipboard was refused for exceeding
  // MAX_CLIPBOARD_BYTES, to the size it actually is. `text` is empty then, and
  // this is what keeps that apart from a remote that has copied nothing —
  // truncating instead would have arrived looking like the whole clipboard.
  oversizedBytes: number | null;
  // The remote has shown no sign of a clipboard: a plain VNC server that
  // announced no Extended Clipboard and has sent no cut text. Base RFB
  // acknowledges nothing, so that is as much as the gateway can know, and it
  // says so only in the answer to a Fetch. False on every other engine.
  unconfirmed: boolean;
}

export interface RemoteClipboard extends ClipboardSnapshot {
  // Ticks on every reply/push so an identical Fetch is still observable.
  seq: number;
}

// What a display is called, as the gateway sends it: the page words it in its
// own language (displayLabel.ts). Only an output's name is the remote's own text.
export type DisplayLabel =
  | { kind: "number"; number: number }
  | { kind: "virtual" }
  | { kind: "output"; name: string }
  | { kind: "all" };

// The line under a display's label: its size in points and the scale beside it
// where the engine states one, or "one browser tab each" under All Displays.
export type DisplayDetail =
  | { kind: "size"; width: number; height: number; scale: number | null }
  | { kind: "tabs" }
  | { kind: "none" };

// One of the remote's displays, as the picker lists it.
export interface DisplayInfo {
  // Opaque here — whatever goes back in a "selectDisplay".
  id: number;
  // Short enough for a button: Display 2, or Virtual display.
  label: DisplayLabel;
  // The line under it: 1600×1000 at 2x.
  detail: DisplayDetail;
  main: boolean;
  // A display the remote made for this purpose rather than one of its screens.
  virtual: boolean;
  // Where this display is shown in a browser tab of its own, beside the one on
  // the canvas: the number its page (`/display/N`) and its display socket name
  // it by. Null for a display the picker switches the canvas to. Set by *All
  // Displays* on an RDP target or a High Performance Mac with two virtual
  // displays (beta), for the second of them.
  tab: number | null;
}

// A rectangle in whole pixels or points, origin at the top left.
export interface MosaicRect {
  x: number;
  y: number;
  w: number;
  h: number;
}

// One screen of a composed view: its pixels in the framebuffer, and where it
// belongs in the remote's arrangement, in points.
export interface MosaicRegion {
  pixels: MosaicRect;
  points: MosaicRect;
}

// Server -> browser text frames: everything but the video stream. `resize`/`error`
// come from the engine; `picker`/`connected` are the session-slot status the
// server sends so the browser knows which post-login state it is in.
export type ControlMsg =
  // `w`/`h` are framebuffer pixels; `scale` is how many of them the remote draws
  // per point of its *own* desktop (1 for VNC, RDP and a 1x Mac, 2 for a Retina
  // one). The canvas bitmap remains `w` by `h`, while its CSS box is
  // `w / scale` by `h / scale`, preserving every source pixel without changing
  // the remote desktop's logical size.
  | {
      type: "resize";
      w: number;
      h: number;
      scale: number;
    }
  // The remote pointer shape, sent only by engines whose server hands the
  // cursor over instead of drawing it into the framebuffer (the VNC Cursor
  // pseudo-encoding). Receiving one at all means the browser owns pointer
  // rendering from then on; `image` is a base64 PNG, null when the remote hid
  // the pointer. `hx`/`hy` are the hotspot within the image. `pointSized`
  // names the image's unit: true for Apple's density-independent point-sized
  // pixmaps, which are drawn against the desktop's points; false for RDP/RFB
  // cursors cut from the desktop's own pixels, drawn against the framebuffer.
  | {
      type: "cursor";
      image: string | null;
      w: number;
      h: number;
      hx: number;
      hy: number;
      pointSized: boolean;
    }
  | { type: "error"; message: string }
  // `engines` is how many engines the gateway has started, none of which numbered
  // up to it is running: a picture start (`engine`, below) of one of them arriving
  // after this, late on the display socket, is from a session that has ended.
  | { type: "picker"; engines: number }
  // `resize` means this window drives the remote's size, continuously and on
  // every engine alike — what the session was started with, with no client-side
  // mode. True is auto-follow (and the mobile one-shot); false is a session
  // whose size was settled at open.
  // `protocol` ("rdp"/"vnc") is carried for the status line. `audio` says the
  // session carries the remote's sound, not that any is arriving.
  | {
      type: "connected";
      name: string;
      protocol: string;
      // The target's `subtype` where it has one — `wlshare`, `ard` or
      // `ard-high-performance` — and null for plain RDP and plain VNC. Four
      // targets say `vnc` and only this tells them apart, which is what the
      // session card's Connection row is for: whether there is a display list,
      // whether resize is offered, and whether the path under it is the
      // reverse-engineered one. See connectionLabel.ts.
      subtype: string | null;
      resize: boolean;
      audio: boolean;
      // The remote's own stream this session passes untouched — "rdp-graphics",
      // "apple-media", "apple-h264", "apple-adaptive", "wlshare-video",
      // "wlshare-444", "wlshare-tiles-motion" or
      // "wlshare-tiles-lossless" — or null for a desktop the gateway encodes.
      passthrough: string | null;
      // Whether this session offers the remote the browser's camera, as it was
      // started with at the picker (experimental). The offer alone — enabling is
      // this client's move, made afresh each session by opening /ws/camera,
      // never persisted.
      camera: boolean;
      // Whether this session offers the remote the browser's microphone, as it
      // was started with. The camera's twin: enabled afresh each session by
      // opening /ws/mic.
      microphone: boolean;
      // The picture this session resolved to, in one line — `tiles`, or
      // `H.264 video` for wlshare's video. The *resolved plan* rather than the config keys,
      // which the reader may not have: defaults are already applied.
      render: string;
    }
  // How to play the audio frames that follow, sent once when audio is enabled and
  // always before the first packet — a decoder configured afterwards has already
  // thrown away the audio it was meant to decode.
  //
  // `codec` is `opus`, with the base64 `OpusHead` in `head` and `sampleRate` the
  // 48 kHz the gateway resampled to. `packetFrames` is the samples in one packet
  // at `sampleRate` — 960 — and is the one thing a client cannot derive for itself.
  // `passthrough` says the packets are the remote's own rather than coded by the
  // gateway, for the session card.
  | {
      type: "audioFormat";
      codec: string;
      sampleRate: number;
      channels: number;
      packetFrames: number;
      head: string;
      passthrough: boolean;
    }
  // How to decode one video stream, sent before its first VIDEO record and again
  // whenever it changes — a decoder configured afterwards has already thrown away the
  // frame it was meant to decode. The video counterpart of `audioFormat`.
  //
  // One per video session, plus one per resize and per repaint: the string carries
  // a size-derived level, and a browser that just attached has seen none.
  //
  // `decode` is the exact WebCodecs string to configure with, for example
  // `avc1.640033`. Nothing here parses a bitstream to find it out: the gateway
  // already parsed the passed stream's parameter sets.
  // Every stream is the remote's own, passed through untouched: wlshare's H.264, or a
  // High Performance Mac's HEVC or H.264. Which decoder takes it is this page's own
  // to say (softwareDecoder.ts), and the gateway is not told.
  | {
      type: "videoFormat";
      decode: string;
      // How many strips each picture comes in, a unit each (`VideoStrip`): 4 for
      // a High Performance Mac's passed in strips, 1 for whole pictures.
      strips: number;
      // The stream's colour where its own is not to be read from it: an RDP
      // host's H.264, full-range BT.709 (`VideoFormat` in videoDecoder.ts).
      colour?: VideoColorSpaceInit;
      // The engine that sent it, as `picker` numbers them.
      engine: number;
    }
  // An RDP host's graphics pipeline starts here, from nothing, and the GRAPHICS
  // records after it are the picture: this page composes them. Whatever it held of
  // a pipeline or a video stream before is done with. `engine` as a format's.
  | { type: "graphicsStart"; engine: number }
  // A Mac's Adaptive picture starts here, from nothing, and the STANDARD records
  // after it are the picture: this page decodes them (standardPicture.ts), the
  // Mac's own 8x8 tiles. Whatever it held of a video stream before is done with.
  // `engine` as a format's.
  | { type: "standardStart"; engine: number }
  // The picture is tiles from here, the whole of it following in TILE records,
  // each an image this page decodes and draws where it says. Whatever it held of
  // a stream, a pipeline or a Mac's own picture before is done with. It comes
  // again whenever the whole picture is sent again. `engine` as a format's.
  //
  // The tiles are the gateway's own, or a wlshare session's started with its
  // tiles with motion, wlshare's own passed through: lossless WebP tiles where the desktop is still,
  // and a video stream of its own for each region that moves, as REGION records.
  // Every region stream of the tiles picture before it ends here, and its
  // decoder goes: it comes ahead of the first record, and again wherever the
  // picture starts over, a reattach or a resize.
  | { type: "tilesStart"; engine: number }
  // Build the decoder for moving region `stream` of wlshare's tiles with this
  // WebCodecs string: `avc1.PPCCLL`, from the stream's own sequence parameter
  // set, the region H.264 at 4:2:0 by wlshare's host's hardware encoder where it
  // has one and libx264 otherwise, Annex B with the parameter sets in the stream.
  // In order
  // on the display socket, as a `videoFormat` is, ahead of the stream's first
  // REGION record, which is a keyframe. The stream's rectangle is fixed for its
  // life. `engine` as a format's.
  | { type: "regionFormat"; stream: number; decode: string; engine: number }
  // Moving region `stream` has stopped: what it last drew stays on the canvas,
  // and no REGION record follows on its id until a `regionFormat` starts
  // another. `engine` as a format's.
  | { type: "regionEnd"; stream: number; engine: number }
  // Where moving region `stream` of wlshare's tiles moves, the box around the
  // pixels that changed in it, in framebuffer pixels and inside the stream's
  // rectangle, and why wlshare made a region of it: its tiles kept changing, or
  // one change was more than its stills. Only a wlshare with `motion_debug` set
  // sends it, for a person looking into what it makes a video of. None of the
  // picture: the page outlines the rectangle over its canvas (regionMarks.ts)
  // until the stream's next mark, its `regionEnd`, or a picture that starts
  // over. `engine` as a format's.
  | {
      type: "regionMark";
      stream: number;
      x: number;
      y: number;
      w: number;
      h: number;
      why: "moving" | "burst";
      engine: number;
    }
  // The part of a passed pipeline's picture this display is, in the picture's
  // pixels: the host draws its virtual displays as one span, and this names one
  // display's column of it, `w` by `h` from `x`, `y`. Only a session started with
  // the pipeline passed sends it, on a display socket next to each `resize`. The
  // page that composes the pipeline shows that part of its picture; the tab
  // showing the second display composes nothing, and is painted that part of the
  // session page's picture instead (displayRelay.ts).
  | { type: "graphicsView"; x: number; y: number; w: number; h: number }
  // Whether the remote runs macOS, discovered by the engine as it connects.
  // The browser uses it to decide whether selected local Command shortcuts stay
  // Command or become remote Control.
  // `gestures`: whether the remote takes a trackpad's gestures as a Mac's own,
  // a Mac's on either Apple subtype. Here rather than on `connected` because a
  // display's own tab hears this and not that. See macGestures.ts.
  | { type: "remoteOs"; macos: boolean; gestures: boolean }
  // What an RDP host's graphics pipeline has drawn with so far, by codec, and
  // whether all of it is lossless: a Windows host draws losslessly
  // only when its image quality policy is set to Lossless, and nothing
  // else in the protocol says so. Sent whenever the host draws with something it
  // had not, and again on a repaint; a pipeline's `graphicsStart` starts it over.
  | {
      type: "hostPicture";
      lossless: boolean;
      codecs: string[];
      h264Chroma: "4:4:4" | "4:2:0" | null;
    }
  // A High Performance Mac is being resized and the picture is not the
  // window's yet: true from the window's new size until the Mac's answering
  // layout has held still. The page covers the desktop meanwhile, as Apple's
  // client does, so a settling resize's intermediate modes are not shown.
  // Pushed by the gateway, which alone knows when the Mac has settled; the
  // page never infers it.
  | { type: "resizing"; active: boolean }
  // A High Performance Mac's media stream has sent no picture of the display
  // shown: true from connect, from every display change and from a stream the
  // Mac restarts, false behind the stream's first picture of the display. The
  // page says the screen is not available meanwhile and sends no input, as
  // under `resizing`: nobody can see what it would do. Pushed by the gateway
  // and again on reattach while it holds; the page never infers it.
  | { type: "screenUnavailable"; active: boolean }
  // A High Performance Mac has said it sends no picture of the display shown,
  // at the size the `resize` before this describes: true once the Mac's own
  // report on its running stream says so, false at the display's next offer or
  // its first picture. The Mac gives no reason: a display too low for the
  // strips it is sent in is one, below any supported size, and a whole H.264
  // picture of a physical Mac's 1864×983 display another. `hevc`: the session
  // passes the H.264 to a browser that takes the HEVC as well. The page is under
  // `screenUnavailable` meanwhile and suggests another size, and the HEVC where
  // `hevc` says so, in that notice's place. Pushed by the gateway and again on reattach while it holds; the
  // page never infers it.
  | { type: "pictureWithheld"; active: boolean; hevc: boolean }
  // The remote host has said nothing for longer than its own beat allows: true
  // once it has, false at its next word. The session is open and the picture is
  // the last one it sent, so the page says the remote is not responding and
  // sends no input until it does. From an RDP host, by its heartbeat, and a Mac,
  // by its own; pushed by the gateway and again on reattach while it holds.
  | { type: "hostSilent"; active: boolean }
  // The page holding the session has no session socket attached: true once it
  // has gone, closed, reloading or its socket dropped, and false when it is
  // back. Sent to a display's tab alone, on its display socket, and again to
  // one that attaches while it holds. The gateway keeps the session for the
  // page for a minute and ends it then, so the tab says so over its desktop,
  // which stays live under it.
  | { type: "pageAway"; active: boolean }
  // The gateway's answer to `ping`, on the socket it came on.
  | { type: "pong"; n: number }
  // Why the desktop the `resize` before this describes has no picture, or null
  // when it has one: past what a video stream encodes. No picture follows until a
  // `resize` without a cause. Sent after every `resize` of a source that holds the
  // session open for that, and never by one that ends the session instead. The
  // page says so over the desktop and offers the remote's displays, since
  // choosing a smaller one is how such a desktop gets back.
  | { type: "oversize"; cause: HoldCause | null }
  // The remote's displays and which one is being shared, pushed whenever either
  // changes. The browser holds no display state of its own: the checkmark
  // follows `active`, so a selection the remote refused leaves the panel
  // showing what is really on screen. An engine that cannot offer a choice
  // never sends this, and the FAB then has no Display section at all.
  | { type: "displays"; active: number; displays: DisplayInfo[] }
  // How the next framebuffers are presented when no one density does it: a
  // Mac's combined view of screens at different densities. Each region names
  // a screen's pixels in the framebuffer and its place in points; the page
  // composes them at this display's density (mosaic.ts). Sent ahead of the
  // `resize` it describes; `resize` says one follows, and the regions wait
  // for it rather than recompose the framebuffer still on screen. Empty ends
  // it.
  | { type: "mosaic"; regions: MosaicRegion[]; resize: boolean }
  // The remote's clipboard text: either the reply to a "clipboardRequest" or
  // an unprompted push when the remote's clipboard changed. Requested replies
  // populate the panel without silently copying; pushes retain automatic sync.
  | ({ type: "clipboard"; requested: boolean } & ClipboardSnapshot)
  // The answer to the panel's `clipboard` that carried `id`: the remote took
  // it, refused it, or speaks a protocol that confirms no write.
  | { type: "clipboardSent"; id: number; outcome: ClipboardOutcome }
  // Camera-socket traffic only, the remote's streaming decisions: an
  // application on the remote opened the camera, so encode and send from a
  // keyframe on (`cameraStart`, whose format is the confirmation of what this
  // client announced — the gateway advertises exactly one media type); it
  // closed the camera (`cameraStop`); or samples were dropped and the next
  // frame must be a keyframe (`cameraKeyframe`).
  | {
      type: "cameraStart";
      width: number;
      height: number;
      fpsNumerator: number;
      fpsDenominator: number;
    }
  | { type: "cameraStop" }
  | { type: "cameraKeyframe" }
  // Mic-socket traffic only: an application on the remote started recording
  // from the microphone (`micOpen`), so encode and send, or stopped (`micClose`).
  | { type: "micOpen" }
  | { type: "micClose" };

// One video access unit of the desktop's stream.
//
// One link in a chain, where losing any link decodes wrongly until the next
// keyframe — so none may be dropped, reordered, or decoded twice.
//
// `(w, h)` is the true desktop size, odd sides included, which a decoded picture
// may be a pixel wider or taller than: draw the top-left w×h of what is decoded. A size that differs from the last unit's
// means the stream started over on a differently sized picture.
//
// `keyframe` comes from the record's flags byte, decided by the source path.
// `strip` is there when the unit is one strip of the w×h picture and not the whole
// of it: a High Performance Mac's passed HEVC, for the page's own decoder to put
// together. `plane` is there when the unit is one plane's access unit of a picture
// wlshare sends at 4:4:4 in three planes, for that plane's own decoder.
// `videoFormat` says how to configure the decoder and always arrives first. See
// `VideoUnit` in src/protocol.rs for the whole contract.
export interface VideoMsg {
  kind: "video";
  w: number;
  h: number;
  keyframe: boolean;
  strip?: VideoStrip;
  plane?: VideoPlane;
  avc?: AvcView;
  data: Uint8Array;
}

// One view of an RDP host's AVC444v2 picture: a full-chroma picture packed into two
// 4:2:0 pictures of the one H.264 stream, decoded in order by the one decoder. The
// luma view is a picture of its own at half chroma; the chroma view is the rest of
// its chroma. `rects` are where the view's metablock says it shows, left, top,
// right and bottom, right and bottom exclusive: where a luma view's fall the picture
// is that view alone until a chroma view's cover them again, put back together
// with the latest luma view there (MS-RDPEGFX 3.3.8.3.3). See `AvcView` in
// src/protocol.rs.
export interface AvcView {
  chroma: boolean;
  rects: [number, number, number, number][];
}

// One plane's access unit of a picture wlshare sends at 4:4:4 in three planes: Y,
// U and V, each an H.264 stream at 4:2:0 of its own, a grey picture whose luma is
// the plane. A frame is the planes that changed, Y's first and always there, each a
// unit of its own, and the picture is the three planes as each last decoded. See
// `Plane` in src/protocol.rs.
export interface VideoPlane {
  /** 0 for Y, 1 for U, 2 for V. */
  index: number;
  /** The last plane of its frame: the picture, with this plane in it, is one to show. */
  ends: boolean;
}

// One strip of a picture sent in four: the picture's whole width and a quarter of
// its height rounded up to a multiple of 16, the strips lying top to bottom that far
// apart. A frame is the strips that changed, each a unit of its own. See `Strip` in
// src/protocol.rs.
export interface VideoStrip {
  /** From 0, at the top. */
  index: number;
  /** The last strip of its frame: the picture, with this strip in it, is one to show. */
  ends: boolean;
}

/** The rows of each strip of a picture `h` rows high: `strip_rows` in src/vnc_apple_media.rs. */
export function stripRows(h: number): number {
  return Math.ceil(Math.floor(h / 4) / 16) * 16;
}

// A message of an RDP host's graphics pipeline, as the host sent it: whole commands
// in the channel's bulk compression, for this page to unwrap and compose
// (egfxCompositor.ts). It means something only after every message before it, from
// the `graphicsStart` that began the pipeline: the host compresses each against the
// ones before it, and draws against what its client already holds. See
// `GraphicsUnit` in src/protocol.rs for the contract.
export interface GraphicsMsg {
  kind: "graphics";
  data: Uint8Array;
}

// One of a Mac's rectangles in its Adaptive picture, as the Mac sent it: where it
// is on the framebuffer, in pixels, and its body, for this page to decode
// (standardPicture.ts). It means something only after every record before it,
// from the `standardStart` that began the picture: each is drawn on what the
// ones before it left. See `StandardUnit` in src/protocol.rs for the contract.
export interface StandardMsg {
  kind: "standard";
  x: number;
  y: number;
  w: number;
  h: number;
  data: Uint8Array;
}

// A rectangle of the desktop in the tiles the gateway codes, a row's run of 64x64
// tiles as one image, a lossless PNG of the pixels; or a lossless WebP of
// them ("webp"), as wlshare's tiles with motion send their stills. Each replaces what the canvas held there and depends
// on no other, so they are drawn in wire order and may be decoded in any. Or one of
// wlshare's lossless tiles, a row's run of 64x64 tiles exact: where the desktop
// is still a planar bitmap read after the still stream's bodies before it
// ("still"), so it is decoded in wire order (framePainter.ts), and where it moves
// the pixels as a median predictor's residuals, depending on no other
// ("median"), decoded by the same module with its batch's still ones. See
// `TileUnit` in src/protocol.rs for the contract.
export interface TileMsg {
  kind: "tile";
  format: "png" | "still" | "median" | "webp";
  x: number;
  y: number;
  w: number;
  h: number;
  data: Uint8Array;
}

// One H.264 access unit of moving region `stream` in wlshare's tiles: a link in
// that stream's chain, as a VIDEO record is in the desktop's, decoded by the
// decoder its `regionFormat` built. The decoded picture's top-left `w`×`h` is
// drawn at `(x, y)` — an H.264 picture of an odd side is a pixel larger — in its
// place among the batch's TILE records; a stream's rectangle is fixed for its
// life. See `RegionUnit` in src/protocol.rs.
export interface RegionMsg {
  kind: "region";
  stream: number;
  x: number;
  y: number;
  w: number;
  h: number;
  keyframe: boolean;
  data: Uint8Array;
}

// What the canvas holds at `(sx, sy)`, `w`×`h`, drawn at `(x, y)` in its turn among
// the batch's TILE and REGION records: a scroll, or a window moved, in wlshare's
// tiles. The source is read whole before any of it is drawn, so the two may overlap.
// See `CopyUnit` in src/protocol.rs.
export interface CopyMsg {
  kind: "copy";
  sx: number;
  sy: number;
  x: number;
  y: number;
  w: number;
  h: number;
}

// The page's cache of tiles, in wlshare's tiles: with `store`, the `CACHE_TILE`-square
// tile the canvas holds at `(x, y)`, as the records before it left it, kept in
// `slot`, over whatever the slot held; without it, the tile `slot` keeps drawn at
// `(x, y)` in its turn. wlshare keeps the record of the cache, and the page only what
// it is told to. See `CacheUnit` in src/protocol.rs.
export interface CacheMsg {
  kind: "cache";
  store: boolean;
  slot: number;
  x: number;
  y: number;
}

export type BatchRecord =
  | VideoMsg
  | GraphicsMsg
  | StandardMsg
  | TileMsg
  | RegionMsg
  | CopyMsg
  | CacheMsg;

// Why a desktop has no picture: see `oversize`.
export type HoldCause = "size";

const BATCH_FRAME_KIND = 0x02;
const BATCH_HEADER_LEN = 8;
// A batch header's flag: the update its records belong to goes on in the next
// batch, and is shown whole with it (`FLAG_CONTINUED` in `src/protocol.rs`).
const BATCH_CONTINUED = 0x01;
const AUDIO_FRAME_KIND = 0x03;
const AUDIO_HEADER_LEN = 4;
const AUDIO_FLAG_GAP = 0x01;
const AUDIO_PACKET_HEADER_LEN = 2;
const CAMERA_FRAME_KIND = 0x04;
const CAMERA_KEYFRAME = 0x01;
const MIC_FRAME_KIND = 0x05;
const OP_VIDEO = 0x03;
const VIDEO_HEADER_LEN = 10;
const OP_GRAPHICS = 0x04;
const GRAPHICS_HEADER_LEN = 5;
const OP_STANDARD = 0x05;
const STANDARD_HEADER_LEN = 13;
const OP_TILE = 0x06;
const TILE_HEADER_LEN = 14;
// A TILE record's format byte. Any other means a gateway newer than this client,
// and the batch is dropped rather than guessed at.
const TILE_FORMATS = {
  2: "png",
  4: "still",
  5: "median",
  6: "webp",
} as const;

const OP_REGION = 0x07;
const REGION_HEADER_LEN = 15;
// A REGION record's one flag: its stream's decoder can start here. Any other bit
// drops the batch, as a VIDEO record's unknown bits do.
const REGION_KEYFRAME = 0x01;
const OP_COPY = 0x08;
const COPY_LEN = 13;
const OP_CACHED = 0x09;
const OP_STORE = 0x0a;
const CACHE_LEN = 7;
// The slots of the page's cache of tiles, and a cached tile's side: wlshare's
// `wlshare_proto::tiles::CACHE_SLOTS` and `TILE`, which the gateway holds a record's
// slot to. 4096 tiles of 64×64 is 64 MiB of pixels.
export const CACHE_SLOTS = 4096;
export const CACHE_TILE = 64;
// A VIDEO record's flags: a decoder that has seen nothing before it can start here;
// the unit is one strip of the picture or one of its planes, its number in two bits,
// and whether it is the last of its frame. Any other bit means a gateway newer than
// this client, and the record is dropped rather than guessed at — the same
// strictness the batch's own flags byte gets — as is a unit that says it is more
// than one of a strip, a plane and an AVC444v2 view, a plane past V, a part's number
// or frame bit on a unit that is no strip or plane, and a chroma bit on a unit that
// is no AVC444v2 view. An AVC444v2 view's payload starts with its rectangles: a u16
// count, then each as u16 left, top, right and bottom.
const VIDEO_KEYFRAME = 0x01;
const VIDEO_STRIP = 0x02;
const VIDEO_PLANE = 0x20;
const VIDEO_PART_INDEX = 0x0c;
const VIDEO_PART_SHIFT = 2;
const VIDEO_PART_ENDS = 0x10;
const VIDEO_PART_FLAGS = VIDEO_PART_INDEX | VIDEO_PART_ENDS;
const VIDEO_CHROMA = 0x40;
const VIDEO_AVC444 = 0x80;
const PLANES = 3;

// Parse a binary batch frame into its records. Layout (little-endian,
// matching `batch` in `src/protocol.rs`):
//
//   offset 0: u8  frame kind, always 0x02 (batch)
//   offset 1: u8  flags: bit 0 continued, and nothing else
//   offset 2: u16 record count
//   offset 4: u32 sequence, increasing per attachment
//   offset 8: records, back to back
//
//   VIDEO (op 0x03):     u8 flags | u16 w | u16 h | u32 len | payload[len]
//   GRAPHICS (op 0x04):  u32 len | message[len]
//   STANDARD (op 0x05):  u16 x | u16 y | u16 w | u16 h | u32 len | body[len]
//   TILE (op 0x06):      u8 format | u16 x | u16 y | u16 w | u16 h | u32 len | image[len]
//   REGION (op 0x07):    u8 stream | u8 flags | u16 x | u16 y | u16 w | u16 h
//                        | u32 len | payload[len]
//
// Returns null for anything malformed or unknown, so callers can drop a bad
// frame whole rather than paint half of it. A truncated frame is *detectable*
// only because the header carries a record count — without it, a short read
// would look like a complete but smaller batch.
export function decodeBatchFrame(buf: ArrayBuffer): BatchRecord[] | null {
  if (batchFrameSequence(buf) === null) {
    return null;
  }
  const view = new DataView(buf);
  const count = view.getUint16(2, true);
  const records: BatchRecord[] = [];
  let at = BATCH_HEADER_LEN;
  while (at < buf.byteLength) {
    const parsed = decodeRecord(view, buf, at);
    if (!parsed) {
      return null;
    }
    records.push(parsed.record);
    at = parsed.next;
  }
  return records.length === count ? records : null;
}

/**
 * Read the sequence that lets the paint worker acknowledge this batch after
 * it has finished. Header validation lives here so the main thread never posts
 * an acknowledgment-capable command for a non-batch, reserved future flags,
 * or sequence zero (real attachment sequences start at one).
 */
export function batchFrameSequence(buf: ArrayBuffer): number | null {
  if (buf.byteLength < BATCH_HEADER_LEN) {
    return null;
  }
  const view = new DataView(buf);
  if (
    view.getUint8(0) !== BATCH_FRAME_KIND ||
    (view.getUint8(1) & ~BATCH_CONTINUED) !== 0
  ) {
    return null;
  }
  const sequence = view.getUint32(4, true);
  return sequence === 0 ? null : sequence;
}

/**
 * Whether a batch is continued: the update its records belong to goes on in
 * the next batch, which the paint worker waits for before drawing any of it.
 */
export function batchFrameContinued(buf: ArrayBuffer): boolean {
  return (
    batchFrameSequence(buf) !== null &&
    (new DataView(buf).getUint8(1) & BATCH_CONTINUED) !== 0
  );
}

function decodeRecord(
  view: DataView,
  buf: ArrayBuffer,
  at: number,
): { record: BatchRecord; next: number } | null {
  switch (view.getUint8(at)) {
    case OP_GRAPHICS:
      return decodeGraphics(view, buf, at);
    case OP_STANDARD:
      return decodeStandard(view, buf, at);
    case OP_TILE:
      return decodeTile(view, buf, at);
    case OP_REGION:
      return decodeRegion(view, buf, at);
    case OP_COPY:
      return decodeCopy(view, buf, at);
    case OP_CACHED:
    case OP_STORE:
      return decodeCache(view, buf, at);
    default:
      return decodeVideo(view, buf, at);
  }
}

function decodeGraphics(
  view: DataView,
  buf: ArrayBuffer,
  at: number,
): { record: GraphicsMsg; next: number } | null {
  if (at + GRAPHICS_HEADER_LEN > buf.byteLength) {
    return null;
  }
  const len = view.getUint32(at + 1, true);
  const start = at + GRAPHICS_HEADER_LEN;
  // A run with no commands is one the gateway never sends.
  if (len === 0 || start + len > buf.byteLength) {
    return null;
  }
  return {
    record: { kind: "graphics", data: new Uint8Array(buf, start, len) },
    next: start + len,
  };
}

function decodeStandard(
  view: DataView,
  buf: ArrayBuffer,
  at: number,
): { record: StandardMsg; next: number } | null {
  if (at + STANDARD_HEADER_LEN > buf.byteLength) {
    return null;
  }
  const field = (i: number) => view.getUint16(at + 1 + 2 * i, true);
  const len = view.getUint32(at + 9, true);
  const start = at + STANDARD_HEADER_LEN;
  // A rectangle with no body is one the gateway never sends.
  if (len === 0 || start + len > buf.byteLength) {
    return null;
  }
  return {
    record: {
      kind: "standard",
      x: field(0),
      y: field(1),
      w: field(2),
      h: field(3),
      data: new Uint8Array(buf, start, len),
    },
    next: start + len,
  };
}

function decodeTile(
  view: DataView,
  buf: ArrayBuffer,
  at: number,
): { record: TileMsg; next: number } | null {
  if (at + TILE_HEADER_LEN > buf.byteLength) {
    return null;
  }
  const format = view.getUint8(at + 1);
  if (!(format in TILE_FORMATS)) {
    return null;
  }

  const field = (i: number) => view.getUint16(at + 2 + 2 * i, true);
  const len = view.getUint32(at + 10, true);
  const start = at + TILE_HEADER_LEN;
  const [x, y, w, h] = [field(0), field(1), field(2), field(3)];
  // An empty rectangle, or one with no image, is one the gateway never sends.
  if (w === 0 || h === 0 || len === 0 || start + len > buf.byteLength) {
    return null;
  }
  return {
    record: {
      kind: "tile",
      format: TILE_FORMATS[format as keyof typeof TILE_FORMATS],
      x,
      y,
      w,
      h,
      data: new Uint8Array(buf, start, len),
    },
    next: start + len,
  };
}

function decodeRegion(
  view: DataView,
  buf: ArrayBuffer,
  at: number,
): { record: RegionMsg; next: number } | null {
  if (at + REGION_HEADER_LEN > buf.byteLength) {
    return null;
  }
  const flags = view.getUint8(at + 2);
  if ((flags & ~REGION_KEYFRAME) !== 0) {
    return null;
  }
  const field = (i: number) => view.getUint16(at + 3 + 2 * i, true);
  const len = view.getUint32(at + 11, true);
  const start = at + REGION_HEADER_LEN;
  const [x, y, w, h] = [field(0), field(1), field(2), field(3)];
  // An empty rectangle, or a unit of nothing, is one the gateway never sends.
  if (w === 0 || h === 0 || len === 0 || start + len > buf.byteLength) {
    return null;
  }
  return {
    record: {
      kind: "region",
      stream: view.getUint8(at + 1),
      x,
      y,
      w,
      h,
      keyframe: (flags & REGION_KEYFRAME) !== 0,
      data: new Uint8Array(buf, start, len),
    },
    next: start + len,
  };
}

function decodeCopy(
  view: DataView,
  buf: ArrayBuffer,
  at: number,
): { record: CopyMsg; next: number } | null {
  if (at + COPY_LEN > buf.byteLength) {
    return null;
  }
  const field = (i: number) => view.getUint16(at + 1 + 2 * i, true);
  const [sx, sy, x, y, w, h] = [0, 1, 2, 3, 4, 5].map(field);
  // An empty rectangle is one the gateway never sends.
  if (w === 0 || h === 0) {
    return null;
  }
  return { record: { kind: "copy", sx, sy, x, y, w, h }, next: at + COPY_LEN };
}

function decodeCache(
  view: DataView,
  buf: ArrayBuffer,
  at: number,
): { record: CacheMsg; next: number } | null {
  if (at + CACHE_LEN > buf.byteLength) {
    return null;
  }
  const field = (i: number) => view.getUint16(at + 1 + 2 * i, true);
  const [slot, x, y] = [0, 1, 2].map(field);
  // A slot past the cache is one the gateway never sends.
  if (slot >= CACHE_SLOTS) {
    return null;
  }
  return {
    record: {
      kind: "cache",
      store: view.getUint8(at) === OP_STORE,
      slot,
      x,
      y,
    },
    next: at + CACHE_LEN,
  };
}

// Whether a VIDEO record's flags are ones this client reads: see the flags above.
function videoFlagsValid(flags: number): boolean {
  const strip = (flags & VIDEO_STRIP) !== 0;
  const plane = (flags & VIDEO_PLANE) !== 0;
  const avc444 = (flags & VIDEO_AVC444) !== 0;
  const known =
    VIDEO_KEYFRAME |
    VIDEO_STRIP |
    VIDEO_PLANE |
    VIDEO_PART_FLAGS |
    VIDEO_CHROMA |
    VIDEO_AVC444;
  return (
    (flags & ~known) === 0 &&
    Number(strip) + Number(plane) + Number(avc444) <= 1 &&
    !(plane && (flags & VIDEO_PART_INDEX) >> VIDEO_PART_SHIFT >= PLANES) &&
    (strip || plane || (flags & VIDEO_PART_FLAGS) === 0) &&
    (avc444 || (flags & VIDEO_CHROMA) === 0)
  );
}

// An AVC444v2 view's rectangles, at the start of its record's payload from
// `start` to `end`, and where its unit starts: null where they overrun it.
function readAvcView(
  view: DataView,
  start: number,
  end: number,
  chroma: boolean,
): [AvcView, number] | null {
  if (start + 2 > end) {
    return null;
  }
  const count = view.getUint16(start, true);
  let at = start + 2;
  if (at + 8 * count > end) {
    return null;
  }
  const rects: AvcView["rects"] = [];
  for (let i = 0; i < count; i++, at += 8) {
    const side = (k: number) => view.getUint16(at + 2 * k, true);
    rects.push([side(0), side(1), side(2), side(3)]);
  }
  return [{ chroma, rects }, at];
}

function decodeVideo(
  view: DataView,
  buf: ArrayBuffer,
  at: number,
): { record: VideoMsg; next: number } | null {
  if (
    view.getUint8(at) !== OP_VIDEO ||
    at + VIDEO_HEADER_LEN > buf.byteLength
  ) {
    return null;
  }
  const flags = view.getUint8(at + 1);
  const strip = (flags & VIDEO_STRIP) !== 0;
  const plane = (flags & VIDEO_PLANE) !== 0;
  const avc444 = (flags & VIDEO_AVC444) !== 0;
  const part = {
    index: (flags & VIDEO_PART_INDEX) >> VIDEO_PART_SHIFT,
    ends: (flags & VIDEO_PART_ENDS) !== 0,
  };
  if (!videoFlagsValid(flags)) {
    return null;
  }
  const len = view.getUint32(at + 6, true);
  let start = at + VIDEO_HEADER_LEN;
  const end = start + len;
  if (end > buf.byteLength) {
    return null;
  }
  let avc: AvcView | undefined;
  if (avc444) {
    const read = readAvcView(view, start, end, (flags & VIDEO_CHROMA) !== 0);
    if (!read) {
      return null;
    }
    [avc, start] = read;
  }
  return {
    record: {
      kind: "video",
      w: view.getUint16(at + 2, true),
      h: view.getUint16(at + 4, true),
      keyframe: (flags & VIDEO_KEYFRAME) !== 0,
      ...(strip && { strip: part }),
      ...(plane && { plane: part }),
      ...(avc && { avc }),
      data: new Uint8Array(buf, start, end - start),
    },
    next: end,
  };
}

// Build one camera frame: one of the two binaries this client sends, beside a
// microphone packet. Layout (matching `camera` in `src/protocol.rs`):
//
//   offset 0: u8 frame kind, always 0x04 (camera sample)
//   offset 1: u8 flags — bit 0 set on a keyframe
//   offset 2: one encoded H.264 access unit, to the end of the frame
//
// One access unit per WebSocket frame — the unit of transfer is the unit of
// decode — with the keyframe bit carried so the gateway can drop and recover a
// stream without parsing H.264. An empty unit is null rather than a frame: the
// gateway's parser rejects a payload-less frame as malformed, so building one
// here would only spend a send on bytes the far end drops.
export function encodeCameraFrame(
  unit: Uint8Array,
  keyframe: boolean,
): Uint8Array<ArrayBuffer> | null {
  if (unit.byteLength === 0) {
    return null;
  }
  const frame = new Uint8Array(2 + unit.byteLength);
  frame[0] = CAMERA_FRAME_KIND;
  frame[1] = keyframe ? CAMERA_KEYFRAME : 0;
  frame.set(unit, 2);
  return frame;
}

// Build one microphone frame (matching `mic` in `src/protocol.rs`): the kind
// byte 0x05, then one Opus packet to the end of the frame. An empty packet is
// null, which the gateway's parser would reject anyway.
export function encodeMicFrame(
  packet: Uint8Array,
): Uint8Array<ArrayBuffer> | null {
  if (packet.byteLength === 0) {
    return null;
  }
  const frame = new Uint8Array(1 + packet.byteLength);
  frame[0] = MIC_FRAME_KIND;
  frame.set(packet, 1);
  return frame;
}

// Read the binary kind before choosing the independent batch or audio parser.
export function binaryFrameKind(buf: ArrayBuffer): "batch" | "audio" | null {
  if (buf.byteLength < 1) {
    return null;
  }
  switch (new DataView(buf).getUint8(0)) {
    case BATCH_FRAME_KIND:
      return "batch";
    case AUDIO_FRAME_KIND:
      return "audio";
    default:
      return null;
  }
}

// Parse an audio frame into its Opus packets. Layout (little-endian, matching
// `audio` in `src/protocol.rs`):
//
//   offset 0: u8  frame kind, always 0x03 (audio)
//   offset 1: u8  flags: bit 0 a gap, and nothing else
//   offset 2: u16 packet count
//   offset 4: packets, each u16 length | length bytes
//
// A gap is a frame of no packets: the gateway dropped packets the remote had
// coded, so the next one does not follow the last this client was sent.
//
// Lengths because an Opus packet does not carry its own size and one frame holds
// nine or ten of them; a count because a truncated frame would otherwise look like a
// complete shorter one. Returns null for anything malformed, so a bad frame is
// dropped whole rather than decoded halfway — a decoder fed a partial packet does not
// merely skip it, it can be left unable to decode what follows.
export function decodeAudioFrame(
  buf: ArrayBuffer,
): { gap: boolean; packets: Uint8Array[] } | null {
  if (buf.byteLength < AUDIO_HEADER_LEN) {
    return null;
  }
  const view = new DataView(buf);
  const flags = view.getUint8(1);
  if (
    view.getUint8(0) !== AUDIO_FRAME_KIND ||
    (flags & ~AUDIO_FLAG_GAP) !== 0
  ) {
    return null;
  }
  const gap = (flags & AUDIO_FLAG_GAP) !== 0;
  const count = view.getUint16(2, true);
  const packets: Uint8Array[] = [];
  let at = AUDIO_HEADER_LEN;
  while (at < buf.byteLength) {
    if (at + AUDIO_PACKET_HEADER_LEN > buf.byteLength) {
      return null;
    }
    const len = view.getUint16(at, true);
    const start = at + AUDIO_PACKET_HEADER_LEN;
    if (start + len > buf.byteLength) {
      return null;
    }
    packets.push(new Uint8Array(buf, start, len));
    at = start + len;
  }
  return packets.length === count ? { gap, packets } : null;
}

// The click count to report for a mouse event. `detail` is what the browser
// decided, applying the platform's own double-click policy, so it is taken as
// given — only bounded, since the wire carries a single byte and a programmatic
// event can arrive with a detail of 0.
export function clickCount(detail: number): number {
  return Math.min(255, Math.max(1, Math.trunc(detail) || 1));
}

// The unit a WheelEvent's deltas are in. WheelEvent.deltaMode is 0/1/2 for
// pixels/lines/pages; an unknown value reads as pixels, which is what every
// browser on macOS reports and so the safest thing to be wrong about.
export function wheelUnitFromEvent(deltaMode: number): WheelUnit {
  switch (deltaMode) {
    case 1:
      return "line";
    case 2:
      return "page";
    default:
      return "pixel";
  }
}

// What of a WheelEvent this reads. `wheelDeltaX`/`wheelDeltaY` are the legacy
// pair every browser still fills in and lib.dom leaves out.
export interface WheelDeltas {
  deltaX: number;
  deltaY: number;
  deltaMode: number;
  wheelDeltaX?: number;
  wheelDeltaY?: number;
}

// The legacy wheelDelta of one notch, in every browser.
const WHEEL_DELTA_NOTCH = 120;

// One axis of a notched wheel, as notches (positive down and right, like
// deltaX/deltaY), or null if this axis did not come from one. A wheel's legacy
// delta is whole notches of 120 whatever the pixels beside it, where a
// trackpad's follows its pixels — three times them, on macOS, which is the one
// way a glide lands on 120 and is told apart here. The legacy delta is a whole
// number and the pixels need not be, so three times them is matched to within
// the one that rounding or truncating it takes off.
//
// `pinch` is how far the page is pinched in, the visual viewport's scale.
// Chromium divides a wheel event's pixels by it and leaves the legacy delta
// alone, so there a glide's legacy delta is three times its pixels as they
// were before the pinch; WebKit divides neither, so both readings are a
// glide's. The browser's own zoom needs no such term: Chromium divides both
// deltas by it and WebKit neither, and three times the pixels holds through
// the whole number the legacy delta is cut to.
function axisNotches(
  delta: number,
  legacy: number | undefined,
  pinch: number,
): number | null {
  if (legacy === undefined || !Number.isFinite(legacy)) {
    return null;
  }
  if (legacy === 0) {
    return delta === 0 ? 0 : null;
  }
  if (
    legacy % WHEEL_DELTA_NOTCH !== 0 ||
    Math.abs(legacy + 3 * delta) < 1 ||
    Math.abs(legacy + 3 * delta * pinch) < 1
  ) {
    return null;
  }
  return -legacy / WHEEL_DELTA_NOTCH;
}

// A WheelEvent as the wheel message it sends, on a page pinched in by `pinch`
// (`visualViewport.scale`). Lines and pages are a wheel's own units and go as
// they are. Pixels are a trackpad's, except that Chromium and WebKit report a
// mouse wheel in them too, as the distance a notch is worth locally; that one
// goes as the notches it was.
export function wheelFromEvent(
  e: WheelDeltas,
  pinch = 1,
): {
  dx: number;
  dy: number;
  unit: WheelUnit;
} {
  const unit = wheelUnitFromEvent(e.deltaMode);
  if (unit === "pixel") {
    const dx = axisNotches(e.deltaX, e.wheelDeltaX, pinch);
    const dy = axisNotches(e.deltaY, e.wheelDeltaY, pinch);
    if (dx !== null && dy !== null && (dx !== 0 || dy !== 0)) {
      return { dx, dy, unit: "notch" };
    }
  }
  return { dx: e.deltaX, dy: e.deltaY, unit };
}

// The bit a button holds in DOM `MouseEvent.buttons`, which numbers them
// differently from `MouseEvent.button`: right is 2 and middle 4 there.
export function mouseButtonBit(button: MouseButton): number {
  switch (button) {
    case "left":
      return 1;
    case "right":
      return 2;
    case "middle":
      return 4;
    case "back":
      return 8;
    case "forward":
      return 16;
  }
}

// Map DOM MouseEvent.button to the protocol button name. 3 and 4 are the back
// and forward buttons; anything past them has no agreed meaning on any platform.
export function mouseButtonFromEvent(button: number): MouseButton | null {
  switch (button) {
    case 0:
      return "left";
    case 1:
      return "middle";
    case 2:
      return "right";
    case 3:
      return "back";
    case 4:
      return "forward";
    default:
      return null;
  }
}
