# Architecture

zDesk is a single-user gateway for RDP and VNC targets, including Macs reached
through their built-in Screen Sharing service. A Rust backend owns the remote
protocol session and exposes one common HTTP/WebSocket interface to the React SPA,
which is the only client. [Using zDesk](https://zdesk.dev/guides/zdesk) is the operator's view of
the same system.

## Data path

```text
browser SPA over loopback or the network
   │  /api: authentication, targets, session claim
   │  /ws: JSON control/input
   │  /ws/display: one display's binary picture batches, paint acks up
   │  /ws/audio: the audio format, then binary audio frames
   │  /ws/camera: the camera format and H.264 samples up, start/stop down
   │  /ws/mic: Opus microphone packets up, open/close down
   ▼
axum server ── single session slot ── protocol engine
                                         ├─ RDP through the built-in client
                                         └─ built-in RFB client (3.8 or Apple 003.889)
```

Where the remote makes a picture of its own, the gateway passes it untouched and
the browser decodes or composes it. An RDP host's graphics pipeline is passed in
every session of a target with the pipeline on, the default — see
[RDP's graphics pipeline, passed through](#rdps-graphics-pipeline-passed-through).
wlshare, reached as `subtype = "wlshare"`, codes its own H.264 stream of the
whole desktop, at a quality and walk of its own — or, in a session
started with its tiles with motion, chosen at the picker, its own tiles, lossless WebP
where the desktop is still and a video stream of its own for each region that moves,
H.264 by the host's hardware encoder where it has one and libx264 otherwise, passed the same way. A `wlshare` desktop
too large for that stream, in a session that does not resize it, has no picture:
the session stays up and the page offers the server's outputs — see
[past the ceiling](#past-the-ceiling). A Mac is reached over Apple's own RFB
003.889 with Apple Remote Desktop authentication, as Apple's viewer reaches it:
in High Performance with `ard-high-performance` (a virtual display, with its
picture and sound over the Mac's media stream, as Apple's viewer takes them),
whose AAC-ELD sound and whose picture every session passes to the browser, the
picture as its HEVC or its H.264, neither decoded here — see
[Apple's media stream, passed through](#apples-media-stream-passed-through); or
in Screen Sharing's Standard mode with `subtype = "ard"`, whose own Adaptive
picture a session started with it passes for the page to decode.

The rest is decoded in the gateway and sent as tiles: a plain VNC server's
desktop, an RDP host's bitmap path (`egfx = false`) and a Standard Mac's Full
quality, in 64×64 tiles, each changed tile a lossless PNG the browser decodes on
its own, a slower link getting fewer of them — see [The tiles](#the-tiles). They
are not meant for a low-bandwidth link, a mobile device or high motion.
How a session's desktop is sized, whether it takes the remote's sound, which of
the Mac's or wlshare's streams it passes, how an RDP host draws its pipeline, and
whether the remote is offered this browser's camera and microphone are chosen at
the picker before it starts — see
[What a session is started with](#what-a-session-is-started-with). Remote audio is encoded as
Opus, save the Mac's passed AAC-ELD, wlshare's own Opus, passed too, and a target's lossless FLAC
([Lossless sound](#lossless-sound)), and sent on `/ws/audio`, never on the picture queue.
The browser's camera goes the other way on `/ws/camera`: browser-encoded H.264,
passed through to an RDP host over MS-RDPECAM, or to wlshare over its camera
extension on a `wlshare` target. Its microphone uses `/ws/mic`: browser-encoded
Opus decoded to the 16-bit PCM an RDP host or wlshare records. Both redirections
are experimental — see [Camera frames](#camera-frames) and
[Microphone frames](#microphone-frames).

## Direction

zDesk is still settling its direction. It has gone through many iterations,
each replacing the last rather than building on it. The direction it now leans
toward is a gateway with the browser as its only client, without a native
client app, reaching the remote desktop server each platform already has:
modern Windows' own Remote Desktop, macOS's built-in Screen Sharing, and
[wlshare](https://github.com/andrewtheguy/wlshare) on Linux, with other RDP and
VNC servers as the lower-priority targets described under
[Prioritized servers](#prioritized-servers). Windows and macOS hosts are
agentless: nothing is installed on them, only their own sharing switched on.

One part is settled: who it is for. zDesk is for one person reaching their own
machines from somewhere else, not remote assistance software for sharing a
desktop with other people. That is why a gateway has one login and one active
session, which a second browser takes over rather than joins, and why nothing
in it invites, admits or hands control to someone else. Work that would only
serve showing a desktop to another person, or helping them at theirs, is out of
scope.

It also stays one thing, a remote desktop, and leaves what other tools already
do to them. It will not offer a terminal in the browser over SSH:
[mywebterm](https://github.com/andrewtheguy/mywebterm) covers that. It is
unlikely to transfer files either, since projects made for moving files between
machines already exist, such as [ptransfer](https://ptransfer.app/).

The rest is still moving, which is why there is no backward compatibility.
Until it settles, a path kept for an earlier form would hold an abandoned
iteration in place and make the next change harder, so a release replaces a
configuration key, the WebSocket protocol or a feature outright.

## Constraints

The rules every change keeps, by area. [AGENTS.md](../AGENTS.md) names each
area and points here; read the area's section before changing what it covers.

- Remote credentials remain in the server-side TOML configuration, encrypted
  in its `[passwords]` under the account's master password, and never reach the
  browser. See [Target passwords](#target-passwords).
- Clients speak only the zDesk protocol and never implement RDP or RFB.
- Protocol engines speak each protocol's baseline to every server, and the
  project prioritizes three: Windows' own Remote Desktop, macOS's built-in Screen
  Sharing and wlshare. Behavior specific to one of them is welcome, and when work
  for them and for other servers competes, they come first.

### Prioritized servers

Three servers are prioritized: Windows' own Remote Desktop, macOS's built-in
Screen Sharing in both of its modes, and wlshare on Linux. Windows and macOS
come first: they are what most people connect to, so features are tested and
optimized on them first. wlshare follows them, though it integrates the most
seamlessly of the three, since what RFB lacks is added to it. The table compares
how each integrates with zDesk and with its host's operating system: how its
displays are chosen and resized, whether it carries sound and the browser's
camera and microphone, and how its picture reaches the browser.

| Server | Target | Displays | Sound | Camera and microphone | Picture |
|---|---|---|---|---|---|
| Windows 10 and 11's Remote Desktop | `rdp` | one desktop spanning the host's screens, following the window at its density; or up to two virtual displays, switched from the picker or, on *All Displays*, the second shown in a browser tab of its own (beta) | Opus or FLAC | yes, experimental | the graphics pipeline passed through, high quality, H.264 full screen (beta) or H.264 region (alpha); lossless when the host's policy requests it; lossless tiles from the gateway on the bitmap path |
| macOS Screen Sharing, High Performance | `vnc`, `subtype = "ard-high-performance"` | one virtual display, following the window at its density; or two, switched from the picker or, on *All Displays*, the second shown in a browser tab of its own (beta) | AAC-ELD, always | no | the Mac's HEVC or its H.264 (beta), passed through |
| macOS Screen Sharing, Standard | `vnc`, `subtype = "ard"`, the unofficial `virtual_display = true` included | the Mac's physical displays, one or all, at their own size and density; the unofficial virtual display follows the window | none | no | the Mac's Adaptive picture, passed through; or lossless tiles from the gateway of the Mac's lossless Full quality (beta) |
| wlshare on Linux | `vnc`, `subtype = "wlshare"` | the compositor's outputs, switched from the picker or, on *All Displays* over two of them, the second shown in a browser tab of its own (beta); a headless one follows the window at its density | Opus or FLAC | yes, experimental | its own H.264 of the whole desktop, passed through, paced to the browser's link |
| any other VNC server, not prioritized | `vnc` | one framebuffer at the size the server says, at 1x, never resized from the browser | none | no | lossless tiles from the gateway |

The three native servers have these in common:

- **The desktop outlives the viewer.** A Windows host holds a disconnected
  session for the next logon, and a Mac's or a wlshare desktop keeps running
  with nobody watching. A browser coming back from a reload or a dropped
  connection resumes where it was. A different browser, a phone picking up what
  a desktop started, say, starts at the picker and chooses its own size, sound
  and passthrough; starting the target returns it to the same desktop, with its
  windows as they were left.
- **HiDPI and Retina.** Each renders at the pixel density of the browser's
  screen, or says which density its pixels are, so the desktop is sharp on a
  Retina display and is shown at its true size.
- **The pointer travels apart from the picture.** It arrives as its own shape
  and the browser wears it on its own pointer, so it moves with the hand rather
  than a network round trip behind it.

#### Modern Windows' Remote Desktop, and a Mac's High Performance Screen Sharing

The host's own stream, passed through to the browser:

- **Modern Windows' own Remote Desktop server**, in every session of a target
  with the pipeline on: the host's graphics pipeline (MS-RDPEGFX), composed in
  the browser by the gateway's own compositor built to WebAssembly, which takes
  nearly all of the picture's work off the gateway. It is tested against a
  physical Windows 11 computer, from a desktop browser and from a mobile browser
  on iOS, with sound and the clipboard beside it, and not yet with the camera or
  the microphone. A session started with the picker's H.264 full screen (beta) or
  H.264 region (alpha) lets the host draw with H.264 on that pipeline, which the browser decodes,
  rate-controlled to the browser's link; with the default High quality the host
  draws with the pipeline's other codecs alone. See
  [RDP's graphics pipeline, passed through](#rdps-graphics-pipeline-passed-through).
- **macOS Screen Sharing's High Performance mode** (`ard-high-performance`), in
  every session: the Mac's HEVC picture, to a browser that decodes it (Chrome
  and Safari natively, or the page's software decoder), or the H.264 (beta) the
  Mac sends where it is asked for that instead, to any browser with a
  `VideoDecoder`, Firefox included.
  Its AAC-ELD sound is passed in every session. It is tested against a physical
  Mac, from a desktop browser and from a mobile browser on iOS. See
  [Apple's media stream, passed through](#apples-media-stream-passed-through).

Which of the Mac's streams is passed is a choice made at the picker, of two:
its HEVC, greyed for a browser that cannot take the stream, and its H.264
(beta), greyed without `VideoDecoder`.
A Windows host's pipeline is not a choice: it is passed
in every session of a target with the pipeline on, and a browser that cannot
compose it cannot start that target. The passed pipeline follows the browser's
link by the host's own pacing: fewer frames for a page that composes slowly, and
under either H.264 choice coarser ones too, by the host's rate control and by its socket
backing up. A High quality session is drawn for the link to the gateway alone.
A Mac's passed stream does not: its rate control walks its target between 20
and 60 Mbit/s by the link to the gateway alone. That is a target and not a
floor: a screen with little movement comes far under it, so a slow link carries
a still screen and falls behind one in motion. A slow link with much motion is
an `ard` target's, whose Adaptive picture the Mac codes for it. See
[A passed stream and the browser's link](#a-passed-stream-and-the-browsers-link).
On RDP the tiles serve only the bitmap path, a target with `egfx = false`. With
the pipeline on nothing is coded here: the gateway composes no graphics pipeline,
and a host that does not draw one ends the session
([A host without the pipeline is refused](#rdps-graphics-pipeline-passed-through)).

#### A Mac's Standard Screen Sharing

Screen Sharing's Standard mode (`ard`, including the unofficial
`virtual_display = true`) shows the Mac's screens one at a time or, on its
physical screens, all at once as Combined Display, as the session was started at
the picker. Its picture is the Mac's Full quality (beta), lossless zlib, which the
gateway inflates and sends as [the tiles](#the-tiles), as it
sends any VNC server's desktop: every changed tile a lossless PNG at once, on one
screen, on the virtual display, and on Combined Display (alpha);
see [A Standard Mac's Combined Display](#a-standard-macs-combined-display). No other
target has a combined view. Either view can instead be started
with the Mac's own Adaptive picture, passed: the Mac is asked for Adaptive
quality as Apple's viewer asks for it, and its rectangles, in Apple's own codec
that nothing here decodes, are passed for the page to decode. The Adaptive
picture is a coarse pass of each changed area and its refinement after it, at the
same precision on any link: the Mac sends fewer updates on a slower link, and
refines them once the screen is still, and the page's painting is the link it
finds; it never settles to lossless. See [A Standard Mac's picture](#a-standard-macs-picture).

#### wlshare on Linux

[wlshare](https://github.com/andrewtheguy/wlshare), this project's own VNC
server for wlroots-based Wayland desktops, integrates the most seamlessly of
the three, though it follows Windows and macOS in priority. It codes the
desktop as H.264 itself, at a quality of its own, and walks its
frame rate by the browser's link, so the gateway passes its stream through
untouched and the session still keeps to a slow link. Because wlshare is ours, what RFB
lacks is added to it as an extension: pixel density, switching outputs,
sound, and the browser's camera and microphone. It is a `vnc` target with
`subtype = "wlshare"`, which is what makes the gateway list those extensions and
ask for the stream. See
[wlshare's video and the `wlshare` subtype](#wlshares-video-and-the-wlshare-subtype).

#### Other servers, not prioritized

Every other VNC server is a plain `vnc` target, reached through the RFB baseline
and always sent as the gateway's tiles, at 1x, without sound, and at the
size the server picks: it is never asked to resize. The gateway asks for ZRLE
and reads nothing else but Raw, which RFB lets any server send; the older
standard encodings, Tight and the other vendor or lossy ones are not listed. A wlshare server behind a plain target is read the same way: its
fallback for ordinary VNC clients. Plain VNC stays supported, and is worked on
as needed rather than ahead of the prioritized servers.

Another RDP server, an older Windows or xrdp say, may happen to work if it
speaks what the client implements ([The RDP client](rdp-client.md)), but it is
not a target: it is not tested against. Its picture follows Windows' rule: a
pipeline it draws is passed, and one without the pipeline needs `egfx = false`,
whose bitmap updates are sent as tiles by the gateway.

### The client and its bundle

- There is one client: the browser SPA, whether in a browser or installed as a
  Chrome or Edge app. The user may at times start an experimental native client
  to try out a use case; one stays maintained only while its benefits justify a
  separate client.
- There is one frontend build, compiled from Cargo's `OUT_DIR` into the gateway
  binary (`src/assets.rs`) and served from its origin root, or from under a
  served gateway's `[server].base_path`. A standalone build
  and the release artifact use `frontend/dist`; a Cargo build produces the same
  bundle privately or stages that artifact. Do not add a web root, a
  `static_dir`, or any run-time path the SPA is read from. Every URL the page
  uses goes through `frontend/src/gateway.ts`, which takes the gateway's root
  from where the bundle's scripts are, and every URL the bundle holds is
  relative: the document's to its `<base href>`, a script's to the script.
- The bundle holds two WebAssembly modules, each a directory of its own under
  `frontend/wasm`, all built by the frontend's build for
  `wasm32-unknown-unknown`. `frontend/wasm/egfx` is the compositor, around
  `crates/zdesk-rdp-graphics`, built with threads by the dated nightly that
  directory's `rust-toolchain.toml` pins. The pin is that module's alone: the
  gateway and the graphics crate build on stable. Its threads share a memory, so
  every file `src/assets.rs` serves carries the two cross-origin isolation
  headers; keep them, and load nothing from another origin.
  `frontend/wasm/apple-adaptive` is the decoder of a Mac's own picture, the
  page's alone: the gateway passes the Mac's rectangles and decodes none of
  them, so it has no crate under `crates/`. It has no threads, needs no shared
  memory, and builds on stable. There is no H.264 module: every H.264 stream,
  a Mac's and wlshare's, is the browser's own decoder's, and greyed at the
  picker where it has none ([the codec](#the-codec)). Nor a module for the tiles: each is a PNG
  the browser decodes itself (`createImageBitmap`). Nor for sound: Opus, a Mac's
  AAC-ELD and FLAC are each the browser's `AudioDecoder`'s
  ([Lossless sound](#lossless-sound)). Do not fold one module into another, or
  add a third without a stream that needs it.
- A page whose browser gives it less memory than a desktop's does loads as
  little WebAssembly as it can. No browser says how much a page may have, so go
  by what they do say: an iPhone or an iPad, whatever the browser, since iOS
  caps the memory each app's processes may use whatever engine runs in them, and
  a device whose browser reports 4 GB or less of `navigator.deviceMemory`. Do
  not go by touch: a touchscreen says nothing of memory. Each module is loaded
  by the session that needs it, never at start-up, and a choice that is an edge
  case on such a device and would load a module for itself alone is greyed there
  with the reason rather than offered. No choice is one today. Such a page says
  so on its session socket (`tight_memory`, `tightMemory` in
  `frontend/src/memoryBudget.ts`), and an RDP host is told it keeps the small
  bitmap cache, 16 MiB rather than 100; any other page keeps the large one
  ([The graphics pipeline](rdp-client.md#the-graphics-pipeline-ms-rdpegfx)).
  A `wlshare` target's Lossless pictures are not meant for such a page, nor
  for a phone or a tablet, though they may happen to work on one. A change to
  them does not weigh such a page's or device's decoder speed, its memory,
  its screen or its link.
- Of a `wlshare` target's pictures, *Video*, wlshare's H.264 at 4:2:0, is
  the base: the one meant to work on every browser, on a desktop, a phone or
  a tablet, Safari on an iPhone or an iPad among them, and the one whose
  working there comes first. A browser whose `VideoDecoder` takes no H.264
  is an edge case not accommodated: nothing is added or kept for one. Every
  other picture, the Lossless ones included, is not the base. The other
  Adaptive ones, *Video 4:4:4* and *Tiles*, are not promised on
  a phone or a tablet, Safari on iOS among them: one may work there, but a
  change to it is not held back for one, and one that fails there is greyed
  with the reason or left as it is, not fixed at the base's expense. The
  Lossless ones are not meant for a phone or a tablet, though they may
  happen to work on one.
- On every page, what a session's picture alone loaded goes when the session
  leaves the page: at the gateway's `picker`, a takeover, or a logout. A
  WebAssembly memory grows and never
  shrinks, so ending the worker that holds a module is the only way to give its
  memory back (`frontend/src/desktopPainter.ts`). The HEVC's decode worker
  ends. The pipeline's compositor and the decoder of a Mac's own
  picture run in the paint worker itself, so a session that loaded either ends
  that worker, on an iPhone or an iPad once it has stopped the compositor's
  threads (`endPainter` in `frontend/src/desktopPainter.ts`), and the page
  mounts new canvases for the
  next, since a canvas is transferred to one worker once. A display tab that
  stops showing its display lets go of its decode worker too. The display socket outlives a session and
  is not ordered against the session socket, so an ended engine's format or
  picture start can arrive after its `picker`. Each carries its `engine`, which
  the session layer stamps in on the way out (`ServerMsg::stamped`), and
  `picker` carries `engines`, how many the gateway has started, none of them
  running; the page drops a start whose engine is at or below that.
  A picture that fails because the browser ran out of memory says so in the video
  banner, with a Reload: the page that comes back reattaches to the session with
  its memory whole (`saysOutOfMemory` in `frontend/src/memoryBudget.ts`). Not on an
  iPhone or an iPad, where an ended session's compositor keeps its memory until
  the tab is closed, a reload included, and only a new tab has its memory whole:
  there the banner says to close the tab and open the page in a new one, and
  offers no Reload (`keepsEndedWorkers`).
- The only versioned client asset read at run time is the software
  HEVC decoder's release archive, found in the data directory or named by `[hevc_wasm]`: read once at start-up, refused unless
  it is the release `src/hevc_wasm.rs` pins by SHA-256, and served from memory at
  `/hevc/`. An operator-configured path in `[branding].logo` is read per request
  and is not part of the client bundle. Do not widen the decoder input to another
  file, an unpinned archive, or a directory, and do not turn the logo path into a
  web root.
- The page requires a secure context and refuses startup in
  `frontend/src/preflight.ts` without one. A browser without `VideoDecoder`, or
  whose decoder refuses a codec, starts, and what needs it is greyed at the
  picker with the reason: H.264, wlshare's and a High Performance Mac's, where
  there is no `VideoDecoder`, with no question asked of one
  (`frontend/src/videoCodecs.ts`), beside the HEVC's and the RDP
  pipeline's H.264's. The tiles, a Standard Mac's Adaptive picture and a
  pipeline without H.264 need none. A browser without `AudioDecoder`
  starts with no sound, greyed with the reason, and one whose decoder fails a
  FLAC frame is not offered FLAC (`frontend/src/flacSound.ts`). Do not
  add fallback browser paths.

### Sessions

- One gateway has one active session slot; concurrent, shared and multiple
  sessions are out of scope. A new client may force a takeover and evict the
  previous holder, which ends the session: a browser never inherits one it did
  not start, and lands on the picker. Every `connect` starts from scratch after
  the previous engine exits; only the owning browser's reattach to the same
  target resumes an engine, and not one whose picture is drawn against what the
  page holds, an RDP host's pipeline or a Mac's own Standard picture, which it
  starts over. An RDP session drawn in *H.264 full screen* is a stream, not the
  pipeline, and resumes at a keyframe. Preserve the takeover and fresh-session behavior in
  [Session lifecycle](#session-lifecycle).
- A session's displays may be shown in more than one tab of the browser that
  holds it, and in no other browser: each display rides a display socket of its
  own, let in by the login cookie the session was claimed under and never by a
  token. Only *All Displays* does this, over two virtual displays on an RDP target
  or a High Performance Mac and over a `wlshare` target's two outputs, for the
  second display at `/display/2` (beta). That is one session shown twice, not a shared one; do not
  let a display socket in for any other login, or hand a tab the claim's token.
  In a session that passes an RDP host's pipeline, the second display's
  socket carries no picture: the tab is painted from the picture the session's
  page composes, handed across the browser
  ([RDP's graphics pipeline](#rdps-graphics-pipeline)). Under *H.264 full
  screen* each display's socket carries its own display's stream.
- Size, sound, which of the Mac's streams is passed if any, whether a Standard
  Mac's screens are shown one at a time or as Combined Display, and how an RDP
  host draws its pipeline are
  chosen under the target at the picker and carried by `connect`; they are not
  config keys, and the gateway holds the session to them. An RDP host's pipeline
  is not chosen: a target with it on passes it in every session. The size a session will have is shown before Start: a size
  the desktop keeps, the target's `size` or the default, or the window's.
  Which of the three a target shows is its type's to say
  (`TargetConfig::offers`): one it does not offer has no row and is refused in a
  `connect`, and one it offers that cannot be had is greyed with the reason. Do
  not add a config key that makes one of these choices, a session-time control
  that changes one, or a default the gateway applies for a browser that named
  none. Choices are made by the browser that will see them: a takeover lands on
  the picker, and so does the owner coming back unable to take the session's
  passthrough. Do not hand a browser a session with choices it did not make,
  rebuild one with other choices for it, or send it a stream to fail in its
  decoder. See
  [What a session is started with](#what-a-session-is-started-with).

### Input and display

- Touch is a trackpad: `touchGestures.ts` interprets fingers in the page as
  the pointer, the wheel and the view. No engine carries touch contacts, so
  there is no touchscreen layer and no wire message for one; bringing one back
  is [a roadmap entry](roadmap.md#touch-on-an-rdp-target-ms-rdpei). See
  [Browser SPA](#browser-spa).
- The display picker is the remote's list and the remote's checkmark: engines
  fill it, and the browser holds no display state of its own. Never move the
  checkmark on the click or add a client-side selection. An engine with nothing
  to choose between sends no list and the panel stays hidden. See
  [Switching outputs over VNC with wlshare](wlshare-outputs.md).
- Pointer clients present the remote desktop at 100%; oversized desktops scroll.
  Do not add fit-to-window, zoom-to-fit, or viewport-derived scaling. Mobile,
  gated by `CAN_PINCH_ZOOM`, is the sole fit-to-width/pinch-zoom exception.
- The soft keyboard has one press engine (`softKeyPress.ts`), listening on the
  key area, for every layout; a key is data (`softKeyboard.ts`) and never has a
  handler of its own. A phone — a touch screen of a phone's size — docks it and
  insets the canvas; every other client floats it. See
  [Browser SPA](#browser-spa).
- Neither the gateway nor the browser rescales what a remote sends: frames are
  presented at `w / scale` by the density the remote confirmed. When the size or
  density is wrong for the browser, ask the remote to render the right one and
  output its answer as is. The sole exception is Apple Standard's Combined Display
  over screens of different densities: the gateway sends a `mosaic` and the
  browser composes each screen at its points (`frontend/src/mosaic.ts`). Do not
  extend it to another engine, view or density.
  - Exception: that composition is made in the gateway where the browser's
    density is no finer than any screen's, a denser screen resampled down to it
    per region (`src/combined.rs`), so a 2x screen shown on a 1x browser is
    carried at the pixels the browser shows rather than at four times them. A
    less dense screen is never enlarged there: the page's mosaic still draws it
    up. The trade-off is a resample in the gateway, the page's at the same
    arithmetic, for a quarter of the bytes on the link. Screen Sharing
    Standard's Combined Display session in the Mac's Full quality alone, which
    the gateway decodes; its Adaptive picture, passed, is the page's mosaic at
    every density. See
    [A Standard Mac's Combined Display](#a-standard-macs-combined-display).
  - Exception: a High Performance session passing the Mac's H.264 asks for a
    virtual display with even sides, a pixel less than the window on an odd
    one, because a physical Mac sends no H.264 picture of a display with an
    odd side; the display is shown as is, a row or column short of the window.
    The trade-off is one bare row or column against no picture at all. See
    [The Mac's H.264](#the-macs-h264).
- `ClientMsg::Viewport` is in CSS points. `ServerMsg::Resize.scale` is remote
  pixel density, not a fit factor. A session started with resize has the window
  continuously driving the remote size, and any other keeps the size it opened
  at; the choice is made once, at the picker, so do not add a resize toggle to
  the session, and do not size a plain `vnc` target: a size and a density go
  together, and generic RFB carries no density, so it is shown at its server's
  own size. Density is the wire's word
  alone, and a plain `vnc` target, or a `wlshare` one whose density request goes
  unanswered, is presented at 1x: do not add a client-side density control, and never label a framebuffer with a density the
  server has not confirmed. Read
  [Display geometry](#display-geometry),
  [HiDPI over standard RFB](standard-rfb-hidpi.md) and
  [Pixel density over VNC with wlshare](wlshare-density.md) before
  changing geometry.
- Read [Apple RFB 003.889, as measured](apple-vnc-889.md) before changing
  either Apple Screen Sharing subtype. Treat High Performance behavior as
  reverse-engineered measurements, not a specification.

### Media paths

#### Passed untouched, or the gateway's tiles

A session's picture reaches the browser one of two ways, both ordinary:
- **Passed untouched**, as the remote made it, for the browser to decode or
  compose: today an RDP host's graphics pipeline in every session of a target
  with it on, a High Performance Mac's HEVC or its H.264 in every session,
  whichever it was started with, a Standard Mac's Adaptive picture in a session
  started with it, and wlshare's video or one of its tiles on a `wlshare`
  target, whichever a session was started with, each with its rule below. Another stream the user
  asks to pass joins them with a rule of its own; do not refuse it on this
  rule's account.
- **Coded here** as tiles ([The tiles](#the-tiles)): the desktop in 64×64 tiles,
  every changed tile a lossless PNG, of a palette where it holds few enough colours
  and of RGB where it does not, and every tile sent as fast as the browser paints
  them. The coder is the `png` crate, pure Rust, and the browser decodes the
  images itself.

The tiles code only lossless sources, a plain VNC server's ZRLE, an RDP host's
bitmap path and a Standard Mac's Full quality, and they keep them lossless: every
tile is the remote's pixels the moment it is sent, with no lossy pass first and
nothing sent twice. A slower link gets fewer rounds, never a coarser tile, so the
tiles are for a link with room: not a low-bandwidth link, a mobile device, or high
motion, such as a video, where large areas of the screen change often, and the
picker says so. A source that fits a link while it moves is passed instead:
wlshare's video, wlshare's own paced stream, an RDP host's pipeline and a Mac's
Adaptive picture, Apple's own and decodable nowhere here.

Whatever the gateway transcodes goes to tiles. A video encoder (H.264, AV1 or
any other), a codec probe, or a codec key that selects one is not added as a side
effect of other work: a video encoder here is a decision of its own, weighed as
[The codec](#the-codec) weighs tiles against one. Keep the tiles stateless: each is
drawn on its own and depends on no other, which is what lets a slow link be sent
the newest pixels whenever a round goes.

#### The browser's four answers

The browser is asked four questions that it states on the session socket, each
once at page load, in six flags: whether it decodes a High Performance Mac's
HEVC, which is two flags, `apple_media` for its own decoder and `page_hevc` for
the page's software one, counted only where the gateway serves that decoder
(`Decoders::stated`); whether its own decoder keeps the colour of HEVC at 4:4:4,
`hevc_444`, which decides only how wlshare's video at 4:4:4 is asked for
([wlshare's video at 4:4:4](#wlshares-video-at-444)); whether it
composes an RDP host's graphics pipeline; and whether it decodes the H.264 such
a pipeline may carry, which is two flags, `rdp_h264` for the regions the
compositor paints and `rdp_video` for the whole desktop played as video. The last
decides which of the picker's H.264 choices the browser has: one that says no has
that choice greyed, H.264 region or H.264 full screen, and a `connect` from it
that names it all the same is refused (`ConnectError::NoH264`).
The HEVC's and the pipeline's say which passthrough the browser
can take. The Mac's greys its HEVC at the picker, where a browser that says
no can instead choose H.264 if it has `VideoDecoder`; without either path it
cannot start the target. The pipeline's, which is no choice, disables Start for
an RDP target with the pipeline on where the browser cannot play it under H.264
full screen either. No question is asked about a Mac's
H.264: it is offered to every browser with a `VideoDecoder`, and one whose
decoder does not take it finds out from that decoder, in the session.
wlshare's is asked, at High profile, which wlshare codes in hardware and in
software alike, since its video is that target's default picture: a browser
whose decoder doubts it has the video and the tiles with motion greyed,
leaving the lossless tiles. Its video at 4:4:4, three planes of H.264, is
that High profile's three times, so it is
greyed where the video is, and where the page has no WebGL 2 canvas off the
page to put the planes together on (`presentsPlanesView`). Nor is a question asked about a Standard Mac's Adaptive
picture, which every page decodes in WebAssembly. Both refuse a `connect` whose
session would pass what the browser cannot take, and end the session of an
owner that comes back answering no, which lands on the picker
([Session lifecycle](#session-lifecycle)). No other browser's answers meet a
running session: a takeover ends it first. Of the four stated answers, only the
pipeline answer can leave a target unstartable on its own: an RDP target with
the pipeline on, for a browser that cannot compose it and whose `VideoDecoder`
does not take the host's H.264 for H.264 full screen. The page's own decoder
checks, which the socket does not state, leave two more unstartable: a High
Performance Mac for a browser with neither an HEVC path nor `VideoDecoder`, and
a `wlshare` target for one with neither a decoder of wlshare's H.264 nor the
module that decodes its lossless tiles. Do not grow the answers into
a wider capability negotiation, and do not let either rebuild a session with
choices nobody made.
Preserve the announced configuration and color-space behavior in
[The codec](#the-codec) and
[Colour and what the link will bear](#colour-and-what-the-link-will-bear).

#### A desktop past the ceiling

The picture ceiling is a passed video stream's, 3840×2400 either way up
(`video::MAX_LONG_SIDE`): wlshare's video and its tiles with motion, whose moving regions are
streams up to the whole desktop, a High Performance Mac's HEVC or H.264, and an
RDP host's graphics pipeline. A desktop past it has no such stream. On a
`wlshare` target started without resize the session stays up and the page says
so, offering the server's outputs; every other source of a stream ends on the
ceiling's refusal. Do not carry such a desktop some other way, in the gateway or
the page: rectangles as images, a scaled or a cropped picture. See
[Past the ceiling](#past-the-ceiling). A picture that is no stream has no
ceiling: the tiles coded here, of a plain `vnc` server's desktop, an RDP
host's bitmap path (`egfx = false`) or a Standard Mac's Full quality, and a
Standard Mac's Adaptive rectangles, passed one by one, are shown at whatever size
the remote has, a screen past 4K or a Combined Display of several screens
included — save a Standard Mac's unofficial virtual display in a session started
with resize, which is refused past it as every desktop the gateway sizes is. Do not hold or shrink one of these
for its size, and do not hold a layout the bitmap path asks for under the
ceiling.

#### wlshare's video and the `wlshare` subtype

`subtype = "wlshare"` on a `vnc` target says the server is wlshare, and is the
one thing that lists any of wlshare's extensions to it: its video and tiles encodings, the
density and output-list requests, the audio extension in a session started with
sound, and the camera and microphone extensions in a session started with them.
It is also what
sends a glide's scroll as wlshare's distance message rather than as wheel-button
notches. A plain `vnc` target lists none of them and scrolls by the notch,
whatever server
answers: a wlshare behind one is read through the RFB baseline, ZRLE encoded
here at 1x on the output it opened with, which is the fallback wlshare keeps for
ordinary VNC clients. Do not list a wlshare extension on a plain target, or
detect wlshare on one.

Every list a `wlshare` target sends, on either of its connections, carries
wlshare's protocol version, `WLV` and `wlshare_proto::PROTOCOL_VERSION`, the
one version all of the extensions are in. wlshare answers the first with its
own, before anything else, and the handshake reads that answer
(`read_wlshare_version`): a server whose version is another is refused naming
both, and one that sends anything else first, an older wlshare or another
server, is refused as no wlshare of this version. The two must match exactly,
since neither end keeps an older layout. That version is also what
`wlshare-proto` is pinned at, its `proto-v<N>` tag, so a wlshare release that
leaves the extensions alone is no reason to move the pin; one that changes
them is a new version and a new tag.

A `wlshare` target lists one of wlshare's four pictures for every browser,
whichever the session was started with, chosen at the picker's Picture group
(`Passthrough::WlshareVideo`, `Passthrough::Wlshare444`,
`Passthrough::WlshareTilesMotion`, `Passthrough::WlshareTilesLossless`), and
passes its frames untouched. Its video,
*Video* under the picker's Adaptive, an H.264 stream of the whole desktop at 4:2:0, by the host's
hardware encoder where it has one and libx264 otherwise, is the picture of a
session that names none, listed alone. *Video 4:4:4 (alpha)* is that video
at 4:4:4, listed with `WLS4` beside it, which names no codec: wlshare codes
it as three H.264 streams, one a plane, or, for a browser that decodes HEVC
at 4:4:4 and where wlshare's encoding agent on a Mac codes it, as HEVC
([wlshare's video at 4:4:4](#wlshares-video-at-444)).
Its lossless tiles (experimental) are its tiles' encoding, `WLST`, with `WLSL` beside it, for a wired
connection:
every tile that changed exact, still or moving, and no H.264 stream, the
browser's lag slowing wlshare's updates and never what a tile shows. Where the
desktop is still each run is a planar bitmap of its pixels, RDP 6.0 bitmap
compression with no alpha plane, colour loss or subsampling, in zstd, as a
Windows host draws its pipeline under its Lossless policy and wraps it in its
bulk compression
([Lossless, by the host's policy](rdp-client.md#lossless-by-the-hosts-policy)):
the still stream's next bytes, one zstd stream across the session's still
tiles, so a page or a menu shown again is matched against what the stream
already carried; a body that begins a zstd frame starts it over, as wlshare
does wherever the picture starts over and after the cache-empty every repaint
sends. Where it moves each run is its pixels as three planes of a byte a pixel,
green, red less green and blue less green, each carried as its residuals from
JPEG-LS's median predictor and framed in zstd alone, the three frames one after
another. Each is a rectangle inside the desktop of any size, passed as a `TILE`
record of its own format (`TILE_STILL` streamed, `TILE_MEDIAN` framed), and the
page decodes a batch's together, at the first one's turn, with the module
that composes an RDP host's pipeline, so they need no video decoder and a page
that cannot compose the pipeline cannot take them either, and draws each in
wire order. Its zstd is read by ruzstd-decompress, a zstd
decoder in Rust — the fork of ruzstd that hands out every byte as soon as its
block is decoded, the still stream's newest among them, which ruzstd keeps back
while a frame goes on: the still bodies in order, fed a block at a time, each
held to what a planar bitmap of its rectangle can be, beside the moving frames,
which it decodes side by side on the module's threads, each body held to three
frames that each say they hold a plane of its rectangle. Every still bitmap is
then decoded by the same module's planar codec, the one that draws a Windows
host's lossless pipeline, and every moving run's planes have their samples taken
from their residuals (`frontend/wasm/egfx/src/median.rs`), all side by side. In
Chrome a full-screen video's update at 1920×1080 takes the page 7 to 10 ms
([measured](https://github.com/andrewtheguy/wlshare/blob/main/docs/tiles-performance.md#the-median-predictor)).
A batch that does not decode, or one dropped with tiles in it, leaves the
still stream short of what wlshare's next bodies follow: the decoder is given
back, the whole picture is asked for, which starts the still stream over, and
no tile is decoded until that picture starts.
Its tiles with motion are the same encoding listed alone: lossless WebP tiles
where the desktop is still and a 4:2:0 H.264 stream of its own for each region
that moves, by the video's encoder, every region held at wlshare's dial and
every still lossless — wlshare's picture for a link with room to spare, Wi-Fi
or better, one that ends lossless, for several times the video's bytes. A server
that ignores the
listing is sent as tiles from its ZRLE. Do not transcode a passed frame, ask
wlshare for anything with a client message, or add a key that selects or tunes
the picture. See [wlshare's stream, passed
through](#wlshares-stream-passed-through) and [wlshare's tiles with motion,
passed through](#wlshares-tiles-with-motion-passed-through).

#### Remote audio

- Whether a session takes the remote's sound, and as Opus or lossless, is
  chosen at the picker, on the targets that offer it: `rdp` and `wlshare`. A
  session started without it asks
  the remote for none, so the host keeps playing where it did. The session's
  audio button reads Mute and Unmute because the browser's subscription is all
  it changes; do not make it a way to start or stop the remote's sound.
- Remote audio uses its own `/ws/audio` socket and queue; opening the socket is
  the subscription. Do not put audio on the session socket. It is Opus encoded
  here, save a High Performance Mac's AAC-ELD, which every session passes as it
  came and the gateway never decodes; do not add a decoder for the Mac's sound.
  A `wlshare` target's is always passed too: wlshare codes it, as Opus with the
  encoder the gateway codes an RDP host's with (`sound-opus`) at the rate the
  gateway's walk arrives at, or as FLAC in a lossless session.
  Do not decode or re-encode wlshare's sound here, and do not give wlshare a
  codec key of its own: the format is the gateway's to ask for.
  Preserve claim-bound eviction and the source-format/resampling
  boundaries in [Audio frames](#audio-frames).
- The sound's format is part of that choice, Opus or lossless, and not a config
  key. Lossless is FLAC: a `wlshare` target is asked for FLAC frames,
  passed as they came like its Opus, and an `rdp` target's PCM is coded as FLAC
  here by `sound-flac`'s own encoder; the browser's own `AudioDecoder` decodes
  either, under a stream header the page writes, and a browser whose decoder
  does not is not offered it.
  No other target offers it: `ard-high-performance` passes the Mac's
  AAC-ELD and nothing else, and `ard` and a plain `vnc` target carry no sound.
  Do not transcode a passed frame, add a third format, give the FLAC a rate
  to walk, or add a key that selects the format. See
  [Lossless sound](#lossless-sound).
- VNC audio is wlshare's audio extension (Opus packets or FLAC frames, with
  the QEMU Audio extension's control messages), on a `wlshare` target: a session started with
  sound makes the gateway list it, and a server that never announces it leaves
  the session silent rather than failing it. A plain `vnc` target carries no
  sound and offers none. Do not take raw PCM from the RFB connection or add a
  third codec to it. See
  [Desktop audio over VNC with wlshare](wlshare-audio.md).
- `ard` carries no sound and offers none: the Mac's sound keeps playing where
  the Mac sends it. Do not add an AirPlay receiver or any other sound path for
  it to the gateway.

#### Apple High Performance

- `ard-high-performance` takes the Mac's picture and sound together from High
  Performance's media stream (`src/vnc_apple_media.rs`): HEVC and AAC-ELD over
  SRTP, every packet authenticated before it is decrypted and every report sent
  as SRTCP. The Mac refuses one leg without the other, so a session always
  carries sound and the picker offers no choice of it. Both are passed to the
  browser in every session, the sound as the Mac's AAC-ELD units and the
  picture as its HEVC or its H.264, so the gateway has no decoder for either
  and codes nothing of the Mac's. Do not add one: a decoder of the Mac's
  picture, a library it would load, or tiles of it. A session that names
  neither stream is refused. The picture is offered as Apple's viewer is, in
  four strips, which the page puts together.
  The media stream alone is the picture: ZRLE is stepped over unread and never
  encoded, and the page says the screen is not available until the stream sends
  the display's first picture.
  A stream that fails ends the session: do not add a subtype
  without the stream or a fallback to zlib, combinations Apple's viewer never
  offers. The Mac's own controller sets the rate from the offer's bitrate
  entries and the gateway's rate reports; do not cap the offer or add a key that
  turns the reports off. See
  [The media stream](apple-vnc-889.md#the-media-stream-high-performances-picture-and-sound).
- `virtual_display = true` on `ard` is the one unofficial combination: Standard
  mode's session, its own picture, on the virtual display High Performance asks for, resized
  the same way, with no stream and no sound. It is `ard`'s key alone, refused on
  every other target, and everything but the display follows `ard`. Call it
  unofficial wherever it is named, and tested with macOS 26 only; do not present
  it as a mode of Apple's viewer or grow it into a third subtype.
- The picker offers an `ard-high-performance` target's picture two ways, in
  this order: the Mac's HEVC passed, and the Mac's H.264 passed (beta). The
  first that this browser can take is taken until another is chosen. Do not add
  a third, reorder them, or let the gateway choose between them for a browser.
- The HEVC passthrough passes the Mac's picture
  unaltered: HEVC access units on the display socket. It is offered
  at the picker to a browser that said it decodes the HEVC, or whose page
  can decode it ([Decoded in the page](#decoded-in-the-page)), and greyed for
  any other, which is offered the H.264 when it has `VideoDecoder`.
- The H.264 passthrough asks the Mac for H.264 instead, by an offer that names
  no HEVC, and passes that: High profile, 4:2:0. It is offered to every
  browser with `VideoDecoder` and greyed for one without it. Do not ask whether
  that decoder accepts the codec at the picker, or fall back from it to another
  picture.
  Its pictures pass unaltered; its sequence parameter set, which the Mac sends
  inside a sample description and the gateway writes out, is written saying the
  pictures come in decoding order. The sound is not part of the choice: AAC-ELD units go
  on `/ws/audio` in both. The passed
  stream is the only picture. Until its first picture, at connect and
  across every display change, the page says the screen is not available
  (`screenUnavailable`) and sends the Mac no input; the Mac's ZRLE
  rectangles are stepped over unread and never reach the tiles, so a session
  that passes the stream codes none. Do not show them in the gaps.
  A PLI is a passed stream's
  repaint. The page answers for the
  sound by decoding one of the Mac's units in each form `isConfigSupported`
  accepts, since it accepts forms that do not decode, and plays in the form that
  decoded (`frontend/src/appleMedia.ts`). Keep the choice to that stream. See
  [Apple's media stream, passed through](#apples-media-stream-passed-through).

#### A Standard Mac's picture

An `ard` target's screens, one at a time or as Combined Display, have a picture
chosen at the picker of two, in this order: the Mac's own Adaptive picture
passed, and the gateway's lossless tiles of the Mac's Full quality (beta), beta
because the Adaptive picture is the steadier. The Adaptive one is taken until the
other is chosen, and neither is greyed: the page decodes the Adaptive picture in WebAssembly, which every page
that starts has, and the tiles are images every page decodes. The tiles name no
passthrough: a `connect` that names none is the tiles. It is one picture on one
screen, on the virtual display and on Combined Display alike, as Apple's viewer
offers either quality in either view. A session of one screen at a time starts on the main screen, asked for
over the combined view the Mac opens on, which is never shown: until the main
screen's layout, the session's first repaint and its armed region are of one
pixel, and the screen is asked for whole once it is the Mac's. Its display menu
lists the screens alone: Combined Display is a session of its own
([A Standard Mac's Combined Display](#a-standard-macs-combined-display)), never
switched to or from mid-session.

- **What is asked.** The session lists the encoding of its quality ahead of
  ZRLE, as Apple's viewer's menu lists it ahead of its other codecs
  (`vnc_apple::encodings`): Adaptive's 8×8 tiles (`0x3f3`), or Full's zlib
  (encoding 6). The Mac sends one codec, the first of its own it knows in the
  list, so it sends that one alone. In an Adaptive session a rectangle in
  another encoding ends the session.
- **The Full quality, inflated here.** The Mac's Full quality is RFB's own zlib,
  lossless, which the gateway inflates on the connection's one stream
  (`vnc_encodings`, `Payload::Zlib`), as it decodes any VNC server's ZRLE, and
  codes as [the tiles](#the-tiles), unchanged: paced by the
  page's painting, every tile lossless at once, resumed for a browser that comes
  back and repainted on a `refresh`. The Mac's connection is read as any VNC
  server's: the tiles are paced by the browser's painting, and the Mac, whose zlib
  has nothing to make coarser, is not held. Do
  not pass the zlib to the page, and do not give the tiles of a Mac a rule the
  tiles of another server lack.
- **The Adaptive picture, passed as it came.** Each rectangle goes to the page
  as a `STANDARD` record, where the Mac put it and its body as the Mac sent it,
  behind a `standardStart`. The gateway decodes none of them and codes no tile;
  the page decodes them in its own module (`frontend/wasm/apple-adaptive`), a decoder of
  Apple's codec written there, onto a framebuffer of its own and paints the
  canvas where each drew. Do not add a decoder of the tiles to the gateway, or
  transcode them: Apple's codec is the one reason this picture is passed.
- **Never dropped, never resumed.** An Adaptive rectangle is drawn on what the
  ones before it left: copies of tiles on the framebuffer, cached tiles by
  index, the last full update's coefficients refined. So none is dropped, a page
  whose rectangle did not decode says so and decodes no more of that session, and
  a browser that comes back is given a session that starts, with the Mac
  connected again, as a passed graphics pipeline is. A picture the gateway could
  not get to a page still attached ends the session.
- **The Mac paced by the page.** In an Adaptive session the Mac paces itself by
  the connection it finds: on a slow one it sends fewer updates at the same
  precision, and their refinement waits for a still screen. So the gateway reads
  the Mac's connection only as the page paints: a rectangle waits while twice
  what the page paints in a round trip, and at least 32 KiB, of those passed
  before it are unpainted, behind a small receive buffer on the connection, and
  the connection backs up instead. Do not let a queue here hide the browser's
  link from the Mac in such a session.
- **Pushed back to back.** In either quality the Mac is armed to push at
  interval 0 and asked for no update between them, as Apple's viewer arms it: it
  sends one rectangle of its changes per update and reads it off the screen as
  it sends it, so any wait between updates has a moving window's strips read
  off different moments. Do not add a request per update or an interval above
  zero. While the session's page is hidden the pushes are armed off, the
  all-ones interval, and at 0 again when it shows, as Apple's viewer arms them
  while its window is minimised, covered or hidden; a layout meanwhile re-arms
  them off. Armed again, the Mac pushes what changed meanwhile on its own some
  seconds later; the showing asks for nothing, as with Apple's viewer.
- **No ceiling.** The Mac's rectangles are no stream of the whole desktop, so a
  physical screen of any size is shown as the Mac sends it, a 5K one at 2x
  included, in tiles or passed. Do not hold or shrink one for its size. The
  unofficial virtual display in a session started with resize is sized by the
  gateway and refused past the ceiling, as any desktop it sizes is. See
  [A Standard Mac's own picture, passed through](#a-standard-macs-own-picture-passed-through).

#### A Standard Mac's Combined Display

An `ard` target on the Mac's physical screens offers, beside one screen at a
time, Combined Display (alpha): every screen at once, as Apple's viewer's
Combined Display has them, chosen at the picker's Displays row and held for the
session. It is Screen Sharing Standard's alone; no other target has a combined
view, and nothing here is reached by any other engine. Its picture is either of
[A Standard Mac's picture](#a-standard-macs-picture), as Apple's viewer shows
Combined Display in either quality: one framebuffer of every screen, drawn a
screen at a time at its points, whichever codec filled it.

- **The Mac's Full quality, decoded here.** A session of the tiles lists zlib
  ahead of ZRLE, as every Standard session not passing Adaptive does, and the
  gateway inflates it on the connection's one stream (`vnc_encodings`,
  `Payload::Zlib`): lossless from the Mac to the gateway, which is the leg on a
  LAN.
- **Or its Adaptive picture, passed.** A session of the Adaptive picture passes
  the Mac's rectangles of the combined framebuffer as on one screen
  ([A Standard Mac's picture](#a-standard-macs-picture)), decoded by the page into
  one framebuffer of the Mac's own pixels, never composed here.
- **Composed here, or by the page.** Over screens of one density the Mac scales
  the framebuffer to the browser's density, as for one screen, and it is the
  desktop. Over screens of different densities, in the Full quality, where the
  browser's density is no finer than any screen's, a 1x browser, the gateway composes every screen at
  its points at that density (`src/combined.rs`): a denser screen is resampled
  down, each composed pixel the mean of the Mac's pixels it covers, as the page's
  medium interpolation draws it, recomposed per changed rectangle from a copy of
  the Mac's framebuffer, and the gaps between unequal screens filled with the
  page's gap colour. The browser is sent that as one plain desktop, with no
  mosaic, and a position on it reaches the Mac in its screen's pixels, nothing
  between screens but a release, as the page's mosaic has it. A browser denser
  than a screen, a 2x one, is sent the Mac's own pixels with the `mosaic` it
  composes them by, since a screen is never enlarged in the gateway, and so is
  the Adaptive picture at any density, as Apple's viewer composes it. In the
  Full quality a browser that changes density is composed for again, and the Mac
  asked to repaint; under the page's mosaic the page draws its screens at the new
  density itself.
- **The tiles, as any picture coded here.** What is composed goes to
  [the tiles](#the-tiles), unchanged: paced by the page's
  painting, every tile lossless at once. The session
  resumes for a browser that comes back, the `mosaic` resent ahead of its resize.
  A session of the Adaptive picture starts over instead, as on one screen.
- **Kept on every screen.** A layout of one screen, which a login or a lock at
  the Mac makes, is answered with the combined view again and not shown: the
  browser keeps every screen meanwhile. The display menu offers no screen.
- **No ceiling.** Every screen is shown at the pixels the page is sent of it,
  however many there are and whatever they come to
  ([A desktop past the ceiling](#a-desktop-past-the-ceiling)).

#### RDP's graphics pipeline

An `rdp` target with the pipeline on passes the host's graphics pipeline
(MS-RDPEGFX) to the browser in every session: each message as the host sent it,
in its bulk compression, never altered, as `GRAPHICS` records on the display
socket behind a `graphicsStart`; the gateway neither composes nor encodes
them, and composes no pipeline at all. The picker says the pipeline is always
passed, with no box to tick, and only a
page that said it composes one can start the target: a cross-origin isolated
page, for the compositor's threads, with a WebGL 2 canvas to present on
(`frontend/src/rdpGraphics.ts`). Any other has Start disabled with the reason,
and has no tiles to fall back to; `egfx = false` is the target for it. The page
composes with the gateway's own compositor, `crates/zdesk-rdp-graphics`,
bound to WebAssembly by `frontend/wasm/egfx`: keep that crate building for
`wasm32-unknown-unknown`. One decoder and compositor is the gateway's rule; do
not write a second one there. The page, which already carries software
decoders of its own, may decode, compose or present the pipeline its own way
(on the GPU, say) where that brings a measured gain. The host answers a
repaint out of its caches, so every reattach starts such a session over; do not
resume one on a repaint. Over two virtual displays the host draws one span
through one pipeline, whose caches and copies between surfaces cross the
displays: the page composes the span once and shows the column `graphicsView`
names, and on *All Displays* the second display's tab is painted that column of
the same picture, handed across the browser (`frontend/src/displayRelay.ts`).
Do not compose a pipeline in two tabs, and do not deal its commands out by
display. A target with `egfx = false` draws with bitmap updates, sent as the
gateway's tiles; with the pipeline on, the pipeline is the only picture, and no
bitmap update is decoded or coded.

How the host draws the pipeline is chosen at the picker: High quality, the
pipeline's codecs without H.264, by default; *H.264 full screen* (beta), the
whole desktop in H.264; or *H.264 region* (alpha), H.264 only where the desktop
moves like video, both rate-controlled by the host to the browser's link.
The gateway has no H.264 decoder and is not given one. Either H.264 choice is
started only for a page that said it decodes that H.264, and a session whose host turns out to draw
no H.264 ends with an error rather than going on in other codecs
([H.264 asked for and not drawn](rdp-client.md#h264-asked-for-and-not-drawn)).
By region, the access units ride inside the pipeline's commands, the page decodes
them with the browser's `VideoDecoder`, and the compositor paints the pictures:
it adds no wire format, no record and no second stream. See
[RDP's graphics pipeline, passed through](#rdps-graphics-pipeline-passed-through).

Exception, *H.264 full screen*: not passed as the pipeline, but as each
display's video stream. A host asked for the whole desktop in H.264 draws
nothing else, one surface for each display, each surface one H.264 stream of
its whole picture, so the gateway unwraps the pipeline, as it does anyway to read
the commands' headers, and passes each surface's access units untouched as
`VIDEO` records behind a `videoFormat`, the way wlshare's video is passed: an
AVC444v2 command's luma and chroma views each a record, marked with its
rectangles. The page needs no compositor and no WebAssembly for it, only the
desktop's own decoder, which starts again at a keyframe after it fails, where a
compositor's failure ends the pipeline; on an iPhone, whose hardware decoder
fails now and then mid-session, that is the difference between a picture that
comes back and a session that has to be reloaded. A host that sends chroma views,
one encoding on its GPU, has them put back together with the luma views in one
WebGL draw from samples copied out of the decoder, as wlshare's video at 4:4:4 is
put together from its planes. The trade-off is what the page does not do:
anything a host drew beside its H.264 would not be shown, which has not been
seen from a Windows host
([The whole desktop, handed on as video](rdp-client.md#the-whole-desktop-handed-on-as-video)).
See *H.264 full screen, passed as video* under
[RDP's graphics pipeline, passed through](#rdps-graphics-pipeline-passed-through).

#### Camera and microphone

- Browser camera redirection is MS-RDPECAM on RDP and wlshare's camera extension
  on a `wlshare` target, H.264-only, and never transcoded by the gateway. It uses its own
  `/ws/camera` socket, which a session started with the picker's Camera tick opens
  as it connects, bound to both claim and engine, and the browser's camera is
  open only while the remote consumes it. See [Camera frames](#camera-frames) and
  [The browser's camera over VNC with wlshare](wlshare-camera.md).
- Browser microphone redirection is MS-RDPEAI on RDP and wlshare's microphone
  extension on a `wlshare` target: low-bitrate mono Opus from the browser, decoded here
  to the 16-bit PCM the host records in. It uses its own `/ws/mic` socket, which a
  session started with the picker's Microphone tick opens as it connects, refused
  with `4002` when the target carries no microphone and closed with the engine as
  the camera's is, and the browser's microphone is open only while the remote
  records. It is never put on the session socket. See [Camera frames](#camera-frames) and
  [The browser's microphone over VNC with wlshare](wlshare-microphone.md).

## Backend

| Module | Responsibility |
|---|---|
| `server.rs`, `auth.rs` | HTTP routes, SPA serving, login sessions |
| `session.rs` | target selection, takeover, detach, and reattach |
| `ws.rs`, `protocol.rs`, `wire.rs` | WebSocket bridge and client wire format |
| `rdp.rs` | RDP engine: damage, input, cursor, resize, clipboard, over `rdp_client` |
| `rdp_client/` | the RDP client, protocol and all: `proto/` is the wire format, the rest is the session and input queue |
| `crates/zdesk-rdp-graphics/` | the RDP client's graphics, a crate of its own: the codecs, the graphics pipeline's compositor and the framebuffer, which the page's WebAssembly module runs too (`frontend/wasm/egfx`) |
| `rdp_clipboard.rs` | `CF_UNICODETEXT` and the line endings either direction needs |
| `vnc.rs` | RFB connection, framebuffer, input, cursor, clipboard, resize |
| `vnc_apple_media.rs` | High Performance's media stream: the offer, SRTP, HEVC and H.264 depacketizing into access units for the browser, and the sound's receiver |
| `aac_eld.rs` | what that stream's AAC-ELD sound is, for the browser that decodes it |
| `camera.rs`, `mic.rs` | browser camera and microphone bridges into the active engine |
| `shadow.rs` | change detection: what the client already has |
| `encode.rs`, `video.rs` | the ordered picture paced by the browser's painting: its rounds, its paint window, the passed streams' queue, the mirror and the picture limits |
| `tiles.rs` | the tiles coded here: which of the desktop's 64×64 tiles the browser is owed, and their PNG |
| `audio.rs`, `opus_stream.rs`, `pcm48.rs` | PCM queue, Opus encoding by the `sound-opus` crate wlshare codes its own sound with, resampling, the FLAC coding of a lossless target's PCM, and the passing of a remote's own stream |
| `frontend/src/softwareDecoder.ts`, `softwareDecoder.worker.ts`, `softwareDecoderPool.worker.ts`, `softwareDecoderModule.ts` | the page's software HEVC decoder: the `VideoDecoder` shape, its decode worker and its pool's threads, and where its module is loaded from |
| `frontend/src/planesPicture.ts`, `glPicture.ts` | a software decoder's planes, uploaded from the module's memory, only where the picture, or a strip of it, changed, as its decoder says, when the textures hold the picture before, and converted on the WebGL canvas over the desktop's |
| `frontend/src/softwareSupport.ts` | which of its software decoders the page can run and present the pictures of |
| `keymap.rs` | DOM key codes to RDP scancodes or X11 keysyms |
| `vnc_layout.rs`, `frontend/src/layoutKey.ts` | the character the browser's own keyboard layout typed, as a `wlshare` target is sent it |

Each engine consumes `ClientMsg` input and emits the same `ServerMsg` stream.
Where the gateway codes the picture, RDP and VNC pass dirty pixels through the
ordered tile coder before reaching that boundary.

Ordering is a correctness requirement throughout the frame path. Every access unit
of a passed stream is a change from the one before it, a tile drawn after a later
one shows what the desktop no longer does, and a resize changes the picture that
follows. The coding and outbound queues therefore keep tiles, access units,
resizes, and cursor updates in source order even though each round is coded off
the engine's own task.

### The picture

Each target has one full-desktop picture path. Where the remote makes a picture
of its own, it is passed: every session of an RDP target with the pipeline on
passes the host's graphics pipeline for the browser to compose, a `wlshare`
session wlshare's own H.264 video, or that video at 4:4:4, or one of its tiles, chosen at the picker, an `ard-high-performance` session the Mac's
HEVC or its H.264, chosen at the picker, and an `ard` session started with it
the Mac's own Adaptive picture. Otherwise it is the tiles the gateway codes: a
plain `vnc` server's desktop, an RDP host's bitmap path and a Standard Mac's
Full quality. A `wlshare` desktop past the picture ceiling in a session started without
resize has no picture until the server sends a smaller one — see
[past the ceiling](#past-the-ceiling).

No key tunes a picture: each is coded one way. The tiles coded here are lossless,
and wlshare decides its own pictures'
quality and walk; a passed Mac media stream or RDP graphics pipeline is the
remote's own. Which passed streams follow the browser's link, and how, is in
[A passed stream and the browser's link](#a-passed-stream-and-the-browsers-link).

The engines never see the config. The target and the session's choices collapse
to one `RenderPlan` (`wlshare`, `wlshare_tiles`, `wlshare_codec`,
`apple_media`, `apple_h264`, `hevc_instead`, `apple_standard`, `apple_combined`,
`rdp_graphics`, `rdp_h264`, `rdp_video`) at the config boundary in
`TargetConfig::render_plan`, which reaches the coder through the engine-agnostic
`VideoSink` in `src/encode.rs`:

```text
the target and the session's choices
  → TargetConfig::render_plan(choices, browser decoders) → RenderPlan → vnc::run / rdp::run
  → VideoSink::new(engine, frame_tx, feedback, oversize)
  → Tiles (src/tiles.rs) → PNG
```

Every size an engine whose picture is a passed stream asks a remote for is held
under the picture ceiling (`video::fit_ceiling`: a long side of 3840 and a short
side of 2400), and a configured `size` past it is refused at config load. An
`rdp` target with `egfx = false` is instead held to the 8192 a side a Windows
host opens (MS-RDPBCGR 3.3.5.3.3), which it would clamp a larger size to, and a
configured `size` past that is refused. A remote the gateway cannot size can
still answer past it; what happens then is
[past the ceiling](#past-the-ceiling).

#### The tiles

The picture the gateway codes, plain VNC's and the RDP bitmap path's, is the
desktop in 64×64 tiles (`src/tiles.rs`), a tile at a right or bottom edge cut there.
Both picture paths it serves arrive in 64-pixel tiles already: ZRLE's tiles and the
RDP host's bitmap updates.

- **A changed tile is a lossless image.** A tile of at most 256 colours — text,
  rules and flat panels, which is most of a desktop — is sent as a PNG of a palette.
  Any other, a photograph or a gradient, is sent as a PNG of RGB. Each tile is drawn
  on its own, replacing what the browser held there whatever it held, and depends on
  no other, so nothing is a keyframe and nothing predicts from what came before.
- **Every tile is sent once.** A tile is the remote's pixels the moment it goes:
  there is no lossy pass, no coarser tile on a slow link and no refresh of a still
  one, so a still screen costs nothing once it is sent. What a slow link changes is
  how often a round goes ([what the link will
  bear](#colour-and-what-the-link-will-bear)). A photograph or a video costs a PNG of
  RGB each time it changes, which is why the tiles are not for a low-bandwidth link,
  a mobile device or high motion.
- **A row's run is few images.** A round takes, row by row, each run of owed tiles,
  and cuts it where its tiles go from a palette to RGB, so a row of text is one
  palette PNG and a photograph in it one RGB PNG. Each tile is weighed alone, so
  adjacent tiles that each fit a palette but together hold more than 256 colours
  are one RGB PNG: lossless still, only larger. Runs are coded on every core
  (rayon).
- **The coder is a crate.** PNG is `png` at its fast compression, a palette
  unfiltered and RGB with each row's filter chosen. It is pure Rust, so the gateway
  links no image library. The browser decodes it itself, off its own thread
  (`createImageBitmap`), so the page carries no decoder for it.

Four rules hold the picture up, and each is a rule somewhere:

- **Accepted source pixels remain owed until a tile carries them.**
  `Shadow::accept` records new source pixels and returns only the regions that
  differ from the accepted source state. Those regions are copied to the mirror and
  the tiles they touch marked owed, and they stay owed until a round takes them:
  the remote is not required to resend them. This invariant is about source damage
  accepted by the coder. It does not prohibit the later transport queues from
  dropping a payload under their documented backpressure rules.
- **The picture is fed rectangles, not frames.** `VideoSink::damage` is called once
  per damage *rectangle*, and VNC's pixels can only be cropped out of the rect just
  decoded, so the coder keeps its own whole-framebuffer RGB copy — the mirror — to
  blit into. `VideoSink::frame` takes a round, called at RDP's outputs-loop end (and
  its `Refresh` arm, which `continue`s past that) and at VNC's `FramebufferUpdate`
  end. It is a no-op when nothing is owed, because RDP's loop turns once per PDU and
  most redraw nothing.
- **Remote frame boundaries propose rounds; they do not set the output rate.** A
  busy RDP desktop was measured reporting 126 boundaries per second on a 60 Hz
  display. `ROUND_INTERVAL` limits rounds to one per 33 ms, and the paint window to
  what the browser has painted ([what the link will bear](#colour-and-what-the-link-will-bear)).
  Damage received meanwhile stays owed in the mirror and the next round carries it,
  each tile once. A restart for a repaint, a reattach or a resize bypasses the
  interval. When a round is deferred, `VideoSink::due_at` schedules another attempt
  even if no further remote damage arrives, and `VideoSink::round_returned` wakes the
  engine when a round may be taken that could not be before — a round came back, or
  the browser painted: RDP waits in a `select!` beside layout
  retry, while VNC races both against its next message and takes a round only at a
  message boundary so it cannot split a `FramebufferUpdate`.
- **Rounds are serial, and off the engine's task.** A round crops the tiles it takes
  out of the mirror and is coded on a blocking worker while the engine goes on
  blitting into the mirror; what lands meanwhile marks its tiles owed again. At most
  one round is out, so rounds reach the browser in the order they were taken.

The picture starts, after a resize and whenever the browser is owed the whole of it
— a reattach, a repaint, the gap of a passed stream — with `tilesStart` on the
display socket, and every tile of the desktop follows it.

#### Past the ceiling

The picture ceiling is a passed video stream's (`video::check_picture`): a
picture of the whole desktop the remote codes and the gateway passes, wlshare's
video, a High Performance Mac's HEVC or H.264, and an RDP host's graphics
pipeline, and wlshare's tiles with motion, any of whose moving regions may be the whole
desktop. The gateway sizes every desktop such a stream carries under it, so
only a remote it cannot size gets there: a wlshare server on a physical output
whose desktop is simply that large. A picture that is no stream has no ceiling:
the tiles coded here, of a plain VNC server's desktop or an RDP host's bitmap
path, and a Standard Mac's own rectangles, passed one by one, are shown at
whatever size the remote has, Combined Display included. The one exception is
a Standard Mac's virtual display in a session started with resize, which the
gateway sizes and so refuses past the ceiling, as the table says.

A stream's desktop past it has no picture. `Oversize` in `src/encode.rs` is the
source's side of it, fixed when the engine starts:

| Source | `Oversize` | Past the ceiling |
|---|---|---|
| wlshare started without resize | `Hold` | the session stays up without a picture |
| wlshare or a Standard Mac's virtual display started with resize, Apple High Performance, RDP with the pipeline | `Refuse` | the session ends: "the gateway will not show a W×H picture as a video stream" |
| Plain VNC, Apple Standard otherwise, RDP with `egfx = false` | `Shown` | no ceiling: the desktop is shown at its size, and no `oversize` is sent |

Resize refuses because it is the gateway sizing the remote: every size it asks
for is under the ceiling, and a remote that answers past it has refused what it
was asked. High Performance's virtual display is held under the ceiling, and so
is every layout an RDP session with the pipeline asks for; one on the bitmap
path opens at the size it keeps, whole.

A `Hold` source is decided at each `Resize`. Held, the sink drops every rectangle
and passed frame and builds no mirror, and past the ceiling wlshare's picture comes off
the encoding list, so wlshare codes nothing that would not be sent. After every
`Resize` of a `Hold` source the gateway sends `oversize` with its `cause`
(`"size"`, or `null` for a picture), a reattach included. While there is a cause
the page covers the desktop with a notice under the menu, takes no input, and
says the desktop's size. It offers a button for each of the remote's displays
but the one being sent, since choosing a smaller one, a wlshare server's other
output, is how such a desktop gets back; with no list, it says that
nothing can be shown until the remote's desktop is smaller. A choice is a
`selectDisplay` like the menu's, and the notice comes down only at a `Resize`
without a cause. The remote repaints that desktop in full, as after any resize,
and its picture starts over: the tiles behind a `tilesStart`, or a passed stream
from an announcement and a keyframe.

#### wlshare's stream, passed through

wlshare has a video encoding of its own, `WLSV` (`0x574c5356`), made for this
gateway: every update one rectangle over the whole desktop, a byte naming the
frame's codec (`wlshare_proto::video::Codec`, `0` for this one), a `u32`
length and one access unit of a single H.264 stream, Annex B, 8-bit 4:2:0, BT.601 at studio swing declared in
its VUI, the sequence and picture parameter sets ahead of every IDR, and no
B-frames. wlshare codes it with its host's hardware encoder where it found one
at its startup and with libx264 otherwise, at High profile either way; the
picture is the desktop rounded up to even sides. On a `wlshare`
target the gateway lists it for every browser, and each frame goes to the
browser as it came: no ZRLE on either
side, and nothing coded here. A plain target never lists it, so the same server
sends it ZRLE, which is sent as tiles, as is what any server that ignores the
listing sends.

- **Listed for every browser, alone.** The encoding goes at the head of a
  `wlshare` target's `SetEncodings` for a desktop within the ceiling, with
  nothing beside it: there is one way to code the stream, wlshare's, which
  walks its quality, and then its frame rate, on the fences the gateway holds
  for the browser's lag. wlshare announces nothing: it sends the encoding in
  place of ZRLE.
- **A frame may follow no change.** Half a second after a desktop stops,
  wlshare sends two frames more of no damage, which refine the picture the
  walk left. Nothing marks them, and nothing here needs it to: they are frames
  of the stream, passed, queued, acknowledged and fenced as any other, and
  nothing in the gateway or the page takes a frame for a change of the
  desktop.
- **Passed as it came** (`VideoSink::pass`, `h264::Whole`). The frame is held
  to what wlshare promises of one: an Annex B access unit; the stream started at
  an IDR with both parameter sets ahead of it, and so every new size; a sequence
  parameter set of a picture the desktop's size, a pixel wider or taller at most,
  since a 4:2:0 picture is cropped in pairs and the page draws the top-left of
  what it decodes at the desktop's size; and the ceiling every picture is held
  to. A frame that is not is refused by name rather than handed to a decoder
  configured for another. The configuration announced ahead of it is `avc1.`
  and the profile, constraints and level its last sequence parameter set names,
  as RFC 6381 writes it, so a frame without one is passed with the last one's.
  Its bytes take their share of `QUEUE_BUDGET` and go out in order with the
  messages around them. The mirror, the rounds, the interval and the refresh do
  not run: wlshare paces and codes its stream itself.
- **A length past what one frame can be is refused.** A server that says one
  has lost its framing, and is refused before the frame is read.
- **A restart waits for a keyframe.** A reattach and a resize reset the
  render as always. On a reattach the full update the engine asks for
  is what makes wlshare send a keyframe; after a resize it asks for none, because
  wlshare starts the stream at the new size with one, and a full request would have
  it send a second that no shadow is there to skip. Until the keyframe arrives the
  frames still coded against the old picture are dropped, and it goes out behind a
  fresh `VideoFormat`.
- **The fence carries the browser's queue.** wlshare keeps one frame in flight
  and walks its quality and its frame rate by each fence's round trip, less the shortest it has seen.
  Echoed at once, as for any other server, it would time the hop to this gateway
  alone, which is never behind; while the picture is the passed stream each echo is
  instead held for the queue ahead of the frame on the browser's link
  (`VideoSink::fence_hold`): how long the oldest owed batch has waited beyond the
  link's ping round trip, when that batch was written before the frame was handed
  over, and nothing when the oldest owed is the frame's own — its transmission is
  the link working, not the link behind. Judged by the batch's time rather than
  by how many are owed, because the frame joins the paint window's count from the
  socket's task, after its fence has already been read. So a frame alone brings
  the next at once, and from then on each echo
  carries what is queued ahead of the frame it follows, which wlshare paces itself
  to. Two holds were measured and refused: one that ran to everything queued having
  given its budget back put every frame's own transmission into wlshare's floor,
  since in lock-step every frame is one size and takes the same time, and the walk
  never moved, at 8 frames a second a quarter of a second behind on 5 Mbit/s; one
  that ran to the frame's own delivery beyond the distance read that transmission
  as lag instead and walked to the floor for a third of the link. Echoes wait in one
  queue, in order, raced against the next server message rather than in front of
  it — except behind a fence asking for BlockAfter, where the reading waits for the
  echo — and none waits longer than 500 ms (`FENCE_HOLD_LIMIT`), the grace a window
  that is not drawing gets: such a window acknowledges nothing, the wait its oldest
  batch shows only grows, and wlshare, which sends nothing until the echo, would
  otherwise stop with it.
- **Past the ceiling it is off the list.** A frame is the whole desktop, which past
  the ceiling is not video: a desktop past it is not listed the encoding, and one
  that a resize takes there has it taken off the list, which wlshare answers with
  the whole desktop in ZRLE — [held](#past-the-ceiling) in a session started
  without resize, where a frame already on its way is dropped, and refused by the
  ceiling in one started with it. Back within the ceiling, the encoding is listed again and wlshare
  starts over at a keyframe.

#### wlshare's video at 4:4:4

A session started with *Video 4:4:4 (alpha)* lists `WLS4` (`0x574c5334`)
beside `WLSV`, which names no codec, and beside them `WLH4` (`0x574c4834`)
where the browser decodes HEVC at 4:4:4 with its colour whole, in its own
decoder or, where its own takes none, in the page's WebAssembly one this
gateway serves (`RenderPlan::wlshare_hevc`, from `Decoders::wlshare_hevc`). A
browser's own decoder may take HEVC at 4:4:4 and hand each picture back at
4:2:0, as WebKit's does before its 327385@main
([Apple's media stream, passed through](#apples-media-stream-passed-through)),
where the three planes keep the colour, so the page looks
(`frontend/src/hevcColour.ts`). At load it has the browser decode one picture
it carries, stripes of colour one pixel wide and all of one brightness, draws it
on a 2D canvas and compares neighbouring columns: they are far apart where the
colour is whole, and the same where it is halved. The session socket states the
answer as `hevc_444`, and a browser that gives none within two seconds, or whose
decoder or canvas fails, states no and is sent the planes. No browser is named:
measured on 2026-12-29 on macOS, Chrome 159 and Safari Technology Preview 259
keep the colour, and Safari 27.0 and the WebKit of Safari 27.3.1 halve it. wlshare
codes the picture as HEVC where it is listed and its encoding agent, on a Mac,
codes HEVC (below), and as three planes of H.264 otherwise; each frame's codec
byte says which, `1` for the planes and `2` for HEVC, and one the listing does
not take — HEVC unlisted, or H.264 at 4:2:0 — ends the stream. A browser that
comes back to the session answering otherwise for HEVC is given an engine that
starts over and lists what it decodes; the same answer resumes it.

**HEVC** is one access unit of the whole desktop at its own size, Main 4:4:4
8-bit in the shape hevc-wasm decodes, Annex B, the VPS, SPS and PPS ahead of
every IDR picture, its pictures IDR and TRAIL alone, coded by VideoToolbox on
the agent's Mac. It is the
desktop's alone, never a region's: the tiles' moving regions stay H.264. It
is read as the video's H.264 is (`VideoSink::pass_hevc`, `hevc::Whole`): a
frame's decoder is the one its own SPS names (`hev1.`, read by
`vnc_apple_media::parse_sps`) or the last one's, an SPS of a picture other
than the desktop's, an IDR picture without the three parameter sets ahead of
it, or a picture of any type hevc-wasm does not decode, a CRA among them, is
refused, and each frame goes to the page as one `VIDEO` record. The
page decodes it as it decodes a Mac's whole-picture HEVC: the browser's own
decoder where it takes it, and the page's module otherwise
(`pageModuleFor`).

**Three planes**, `Y`, `U` and `V`, are each an H.264 stream at 4:2:0 of its
own whose luma is the plane and whose chroma is grey: a colour sample for
every pixel from the host's hardware H.264 encoder where it has one, and
libx264 otherwise, walked, settled and fenced as the video is. A frame is the
planes' access units behind their lengths, `Y`'s always and `U`'s and `V`'s
where they changed, so a change with no colour in it, black text on white, is
`Y`'s alone; a keyframe is all three. Everything above holds of it but how a
frame is read (`VideoSink::pass_planes`, `planes::Planes`):

- **A frame is taken apart by wlshare's own crate** (`split_planes` in
  `wlshare_proto::video`), and each plane is held to its own stream's
  parameter sets as the video's H.264 is (`h264::Whole`, one a plane). The
  three are one picture, so they are one configuration, which is announced
  once, and a keyframe is an IDR of every plane: a frame that is otherwise, a
  bare access unit among them, is refused by name.
- **A plane is a unit of its own.** Each goes to the page as a `VIDEO` record
  with the plane bit, `0x20`, its number in the bits a strip's would be and
  the frame's last marked, the frame's units queued together and dropped
  together while the page waits for a keyframe; its share of the queue budget
  and what painting it is owed ride on its last.
- **The page puts the planes together on the GPU** (`wlsharePlanes.ts`). Each
  plane has a `VideoDecoder` of its own, `Y` the desktop's and `U` and `V`
  their own, and each picture decoded is uploaded into a texture of its own
  on the WebGL canvas over the desktop's, with the browser's colour
  management off. The decoder hands it over converted to RGB, and grey is
  grey under any matrix, so one draw reads each plane's sample back off its
  pixel, as BT.601's luma, which a plane's chroma a level or two off grey, as
  a hardware encoder's decodes, has no part in, and works out the pixel by
  wlshare's matrix. The picture is drawn at its frame's last plane, once all
  three have come since the keyframe; a plane its decoder gave no picture
  for holds the picture where it is until a keyframe's three have come, as
  the other planes drawn over its last picture would not match it. The page never touches a sample in
  memory: no picture is copied out of a decoder.

#### wlshare's tiles with motion, passed through

wlshare has a second picture encoding, `WLST` (`0x574c5354`), which a `wlshare`
session started with its tiles, chosen at the picker against its video
(*Settles to lossless* or *Fully lossless*), lists in place of `WLSV`. Its tiles with
motion are a video stream of its own, 4:2:0, for each region that moves, at
most four at once — H.264, by the wlshare host's hardware encoder where it has
one and libx264 otherwise — and lossless WebP stills where the desktop is still,
every tile a stream carried sent again as WebP once it is still, so the picture
ends lossless. Its lossless tiles are every tile exact instead, a planar bitmap where
it is still and a median predictor's residuals where it moves, and no stream
(above). The tiles with motion are Motion, which this gateway removed because here
it sat between a native protocol and the page, done where the compositor's
pixels are coded once; its rules and measurements are wlshare's
([The tiles encoding](https://github.com/andrewtheguy/wlshare/blob/main/docs/architecture.md#the-tiles-encoding)).
Every rectangle of an update is one of nine kinds: a WebP of it, a region
stream's first frame, its next, its end, a copy of what the page holds
elsewhere, a scroll or a window moved, a tile of it kept in the page's cache
of tiles, a tile drawn from that cache, a window switched back to or a page
scrolled back, the still stream's next planar bitmap, or a
median predictor's residuals.
Nothing is coded here.

- **Listed with which tiles beside it.** `WLST` goes at the head of the list.
  For its tiles with motion, listed alone, wlshare holds every region's stream
  at its dial and every still is lossless; for its lossless tiles, `WLSL`
  beside it, wlshare sends every tile exact and the lag
  slows its updates alone. Every region is H.264, 4:2:0, which wlshare codes with its host's
  hardware encoder where it found one at its startup, the GPU's fixed-function
  block, and with libx264 otherwise; a wlshare with neither does not start, and
  a region it cannot code ends its session. The browser decodes it with its own
  `VideoDecoder`, from the `avc1` string this gateway reads off the stream's
  parameter sets (`src/h264.rs`), as it decodes the video of the whole
  desktop.
- **Within the ceiling, as the video is.** A moving region is a stream, and may be
  as large as the desktop, so the tiles are listed only for a desktop within the
  ceiling and come off the list past it, as the video does
  ([past the ceiling](#past-the-ceiling)): held in a session started without
  resize, refused in one started with it. A desktop within it is what holds every
  region to it, so wlshare splits or drops none for its size.
- **Passed as they came** (`VideoSink::pass_tile`, `pass_region`,
  `pass_region_end`, `pass_region_mark`, `pass_copy`, `pass_cache`). A PNG becomes a `TILE` record, painted as
  `image/png`, a copy a `COPY` record, its source held to the
  desktop as its rectangle is, a tile stored in the page's cache a `STORE`
  record and one drawn from it a `CACHED` record, each held to one 64×64 tile
  and a store to the tile grid, the slot to the cache's 4096 by the parser
  (wlshare keeps the record of what each slot holds, through every picture
  that starts over, and the page an `OffscreenCanvas` of the 4096 tiles,
  64 MiB, made at the first store and let go with the attachment; every
  repaint asked of wlshare is preceded by its `CacheEmpty`, since the page
  that asked holds no slot wlshare can count on), a region's frame a `REGION`
  record, behind a `regionFormat` for the first of its stream, whose
  configuration is `avc1.` and the profile, constraints and level its own
  sequence parameter set names (`src/h264.rs`); its end becomes a
  `regionEnd`. A region's frame is held to what wlshare promises of one — an
  Annex B access unit, started at an IDR with its parameter sets, of a picture
  the region's size, and keyframed again only where the dial moved, which the
  `REGION` record's flag then says; a stream started once while live; and the
  ceiling every passed
  stream is held to — and refused by name otherwise. Each record takes its share of
  `QUEUE_BUDGET` and goes out in order with the messages around it, so a `TILE`
  over a region's rectangle reaches the page after the region's `regionEnd`, as
  wlshare sent it.
- **A mark is drawn over the picture, never in it.** A wlshare with
  `motion_debug` set marks each region for a person looking into what it makes a
  video of: where the region moves, the box around the pixels that changed in
  it, and why it is one, which a later mark of the same stream may say
  differently, a region one large change began being kept for what moves in
  it. The gateway holds a mark to its stream's rectangle,
  drops one of a stream the browser does not hold, and passes the rest as a
  `regionMark`, which takes no share of the queue's budget and is counted by
  nothing. It goes behind the run that ends the update that carried it, or
  ahead of whatever is queued before that, so wherever in the update it came
  the update's records are one run as they are without it. The page outlines the rectangle in a layer over the canvas
  (`regionMarks.ts`), magenta where the region's tiles kept changing and orange
  where one change was more than its stills, until the stream's next mark, its
  `regionEnd` or a `tilesStart`. Do not draw a mark on the canvas: a `COPY`
  and the cache of tiles read the canvas, and would take the outline for the
  desktop. There is no key or picker choice for it; it is wlshare's to send.
- **A restart forgets the regions.** A reattach and a resize reset the render as
  always, and the first record after it goes behind a `tilesStart`, which tells the
  page every region it held is over. The full update a reattach asks for makes
  wlshare end its streams and send the whole picture as WebP; a resize starts
  wlshare's tiles with motion over at the new size with no ends, and its whole picture after
  the size. A frame of a region the page was not told of since the `tilesStart`, one
  coded before it, is dropped, and so is its end.
- **The fence carries the browser's queue,** as for the video: while the picture is
  passed each echo is held for what is queued ahead on the browser's link, up to
  `FENCE_HOLD_LIMIT`, so wlshare, which keeps one update in flight, sends as fast as
  the page takes them.

#### Apple's media stream, passed through

`ard-high-performance` passes the Mac's picture in every session, as the Mac
sent it, and the gateway neither decodes nor encodes a picture of the stream.
A session started with the HEVC passthrough is sent the HEVC; one started with
the H.264 passthrough has the Mac send H.264, which is passed the same way
([The Mac's H.264](#the-macs-h264) below). The rest of this section is about the
HEVC, and holds for the H.264 where it does not say otherwise. The sound is
passed in every session too: the gateway has no decoder for the Mac's AAC-ELD,
and the browser has. High Performance always enables its
own rate controller, whose target for the encoder runs between 20 and
60 Mbit/s and is a bound, not a floor: what is sent follows how much of the
screen moves, and a screen with little movement comes far under the target
([Rate control](apple-vnc-889.md#rate-control)); this is automatic media-stream
behavior, not Standard mode's **Adaptive** quality choice. The gateway offers
Apple's bitrate entries and sends the rate reports Apple's viewer sends, every
50 ms, made as Apple's viewer makes them from the picture packets reaching it:
the one-way delay, the longest run of packets lost, and a bandwidth estimate
timed from a picture's packets. Each lowers the Mac's target: a delay that holds
or grows, a bursty loss, and an estimate below the next step up, so the Mac
walks its encoder between those bounds by the link between it and the gateway,
and a link slower than the target holds it near the link's rate. That is the
only walk a passed stream has. Unlike wlshare's
stream, which walks its quality and frame rate by the fence round trip to the browser, what
the Mac hears ends at the gateway: nothing reports the browser's queue back to
it.

Two controls with similar names therefore remain separate:

| Control | Selection | What it reaches |
|---|---|---|
| Standard **Adaptive** / **Full** | Apple's viewer and the picker, in Standard mode only | Which RFB framebuffer encodings the viewer asks for |
| High Performance rate controller | Always enabled by the Mac's video profile; no UI choice | The Mac's HEVC encoder's target, within its fixed 20–60 Mbit/s range, by the gateway's reports |

- **The browser says whether it can.** The page asks once, at load (`frontend/src/appleMedia.ts`),
  and states the answer as `apple_media=true|false` on every session socket,
  beside `page_hevc=true|false`, whether the page runs the software HEVC decoder
  that decodes the picture where the browser's own does not
  ([Decoded in the page](#decoded-in-the-page)). The picker offers the
  passthrough to a page that said yes, or that will decode the picture itself on
  a gateway that serves the decoder, and greys it for any other, and the
  gateway holds each to it
  ([What a session is started with](#what-a-session-is-started-with)). For the picture it asks its `VideoDecoder` about the largest configuration
  the Mac announces, a 3840×2160 display's `hev1.4.10.H153.BE.8`
  ([The stream](apple-vnc-889.md#the-stream)). For the sound it decodes one of
  the Mac's own units, because no question answers it: Chrome and Safari both
  refuse `mp4a.40.39`, both decode AAC-ELD as `mp4a.40.2` with the bare
  AudioSpecificConfig and fail it inside an MPEG-4 ES_Descriptor, while every
  browser's `isConfigSupported` says yes to the form it cannot decode
  ([The sound](apple-vnc-889.md#the-sound)). The page asks
  `isConfigSupported` about the bare form, then the ES_Descriptor, decodes the unit
  in each it says yes to, and keeps the first that produced sound. The picture
  answer is the browser's own decoder's, a definite "yes" or not, and is what
  the socket states. It offers the HEVC, and so does the page's software
  decoder below where the session is started decoded in the page; where the
  native question says no, gives no verdict or throws, and that decoder is not
  to be had, the picture is the Mac's H.264 when `VideoDecoder` exists;
  without it no picture is offered. The sound
  probe starts at load but is not part of that choice. If neither form produces
  sound, the picture still plays and the Audio row names the failure. Measured,
  Chrome and Safari's native decoders, desktop and mobile, decode the stream
  picture for picture and unit for unit; Firefox's native decoders take neither.
  Safari's may hand each picture back with its colour halved all the same.
  Safari 27.2's `VideoDecoder` gives an NV12 frame, 4:2:0, a byte and a half a
  pixel, of a stream that is 4:4:4, and no answer or error says so: WebKit
  asked VideoToolbox for a 4:2:0 buffer whatever the stream's chroma, until
  [327385@main](https://commits.webkit.org/327385@main) of 2026-11-20
  ([bug 331764](https://bugs.webkit.org/show_bug.cgi?id=331764)), which asks
  for the stream's own, and which Safari Technology Preview 259 has and Safari
  27.3.1 has not. Measured on
  2026-11-28 on Safari 27.2 on an M2 Max, with ten pictures of a capture of the
  stream, coloured text at 2880×464 a strip, read back through a Display P3
  canvas against FFmpeg's of the same frame: 33.6 dB, where a 4:2:0 copy of
  that frame is 34.1 from it, Safari's own `<video>` element playing the same
  pictures from an MP4 is 55.5, and Chrome's `VideoDecoder` 49.9; and on an
  iPhone's Safari 27.2 a picture of one-pixel stripes of colour came back NV12
  and flat, as on the Mac
  ([wlshare's measurements](https://github.com/andrewtheguy/wlshare/blob/main/docs/video-performance.md#hevc-at-444-in-software)
  have the page and the other paths). The page looks at load at
  what the browser's decoder hands back of a picture at 4:4:4
  ([wlshare's video at 4:4:4](#wlshares-video-at-444)), and where it is seen to
  halve the colour, the Info card's Video row says that this HEVC is shown at
  4:2:0 (`halvesHevcColour`). It says so and no more, since a Mac has no picture
  that keeps the colour there: its H.264 is 4:2:0 wherever it is decoded, and the
  page's software decoder below, whose pictures are 4:4:4, decodes only where
  the browser's own refuses the stream, which Safari's does not. The picker's
  note on the HEVC says in every browser that Safari may halve its colour, and
  that Chrome and Edge on a desktop keep it where they decode this HEVC.
  Chrome on Windows decodes HEVC only in hardware, through D3D11. `FFmpegVideoDecoder`
  refuses HEVC, so there is no software fallback. It decodes this stream only where
  the GPU driver reports HEVC Range Extensions 8-bit 4:4:4 as a decoder profile. An
  Intel UHD Graphics 630 does not: Chrome 153 answered no, and each attempt ended
  when the SPS turned out to be 4:4:4, in `kDecoderUnsupportedCodec` (the profile
  missing from the device's list), so the "no" was right.
  A browser that decodes the sound but not the HEVC, as that one did, is
  passed the H.264 beside the sound.
- **The picture in software.** A gateway that has its release
  archive serves [hevc-wasm](https://github.com/andrewtheguy/hevc-wasm), a
  decoder written for the Mac's shape of stream and compiled to WebAssembly with
  SIMD128 and threads, bit-exact with FFmpeg's, at `/hevc/`; its threads share
  their memory through the cross-origin isolation every gateway serves the page
  with (`src/assets.rs`). No build holds the decoder, whose licence keeps it out
  of every artifact: the operator downloads the
  release archive from the private `andrewtheguy/hevc-wasm-archives` into
  `share/zdesk` in the gateway's release tree, beside `share/doc/zdesk`,
  where the gateway looks for it and, finding it, serves it with nothing
  configured; `[hevc_wasm].archive` names a file kept elsewhere (`config::data_dir`):
  the archive is pinned to the binary's version, so it is kept with the binary
  rather than in the state directory, which outlives versions. The
  gateway reads it once at start-up and refuses to start unless it is the release `src/hevc_wasm.rs` pins by SHA-256, since the page's
  worker calls that build's exports. A gateway that serves
  it says so of each High Performance target in `GET /api/targets`
  (`software`). A page whose browser's `VideoDecoder` refuses the picture then
  decodes it with the decoder, in a worker of its own, where the page runs
  shared-memory SIMD WebAssembly and holds a WebGL 2 canvas that takes the
  stream's primaries to present on
  ([Decoded in the page](#decoded-in-the-page)). Such a page can tick the
  passthrough, so Chrome on a GPU without HEVC Range Extensions is passed the
  whole stream: its own decoder for the sound, the page's for the picture. The software decoder is shaped as a `VideoDecoder`
  (`frontend/src/softwareDecoder.ts`:
  [Decoded in the page](#decoded-in-the-page)), so the paint
  worker's stream runs it as it runs the browser's (`frontend/src/videoDecoder.ts`).
  What it outputs is not a `VideoFrame` but the picture's three planes where the
  decoder left them, in the module's shared memory: the paint worker uploads each
  as a texture from there and one draw converts them, on the WebGL canvas the
  page lays over the desktop's, the one a passed graphics pipeline is shown on
  (`frontend/src/planesPicture.ts`, `glPicture.ts`). The canvas is given the
  stream's primaries, Display P3, so the browser takes the picture to the display
  as it takes a video frame. A media-stream session never paints the desktop's
  own canvas, which the gateway's tiles are drawn on. The
  decoder holds a picture's memory until the paint worker releases it, and
  decodes the next unit into other memory meanwhile, two pictures out at most,
  so one decodes while the paint worker uploads another. A `VideoFrame` over the
  planes was a copy of the picture, and drawing it on the desktop's canvas had
  the GPU convert and copy it again: on an Intel UHD 630, with a synthetic 4:4:4
  stream at 2880×1800 and twenty pictures a second, that was 29% of the GPU
  against 12%, and 6.2 ms of the two workers' time a picture against 1.8, beside
  the 23 ms across six threads that decoding one took.
  Measured against macvm at 2880×1800 on an M2 Max, a picture took 9 ms
  across eight threads, 44 on one.
  `render_plan` sets `apple_media` for a session started with the HEVC passthrough
  (and `apple_h264` for one started with the H.264),
  which a `connect` is refused from a browser that can take it neither way, and
  a `connect` that names neither is refused outright. The plan
  is fixed for an engine: a reload that no longer decodes the stream ends the
  session and lands on the picker ([Session lifecycle](#session-lifecycle)).
- **What passes** (`VideoSink::pass_media`). The receiver reassembles access units
  and hands them to the read loop in order. Each goes out as Annex B, a keyframe where it holds an IRAP
  picture, behind a `VideoFormat` whose configuration string and size are read from
  the stream's own sequence parameter set (`parse_sps` in
  `src/vnc_apple_media.rs`, per ISO/IEC 14496-15 Annex E: `hev1` for parameter sets
  in band). Its size is held to the ceiling every picture is, and its bytes
  take their share of `QUEUE_BUDGET` like any access unit. Every picture the Mac
  sends goes out, up to the virtual display's 30 a second, at the quality the
  offer and the rate reports bring.
- **In strips.** A session passing the HEVC is offered the display in Apple's
  four strips ([In strips](apple-vnc-889.md#in-strips)), as Apple's viewer is,
  where its height allows, whichever decoder the page takes it in. One passing
  the H.264 is offered it whole, each picture the display
  ([The Mac's H.264](#the-macs-h264)), and so is one passing the HEVC whose
  `connect` asks for that (`Choices::whole`), which no picker does:
  `tests/ws_probe.py --whole` does, for a capture or a comparison of the two on
  one gateway. The
  strips are one HEVC stream in one decoding order, and the receiver hands each
  strip's access unit on in that order as a unit of its own: under the
  display's size, not the strip's, with the strip's number and whether it is
  the last of its frame in the record's flags
  ([Image batches](#image-batches)). The stream's `videoFormat` says how many
  strips its pictures come in (`strips`: 4, and 1 for whole pictures), which
  the Info panel's video row repeats. A keyframe is strip 0's IDR; the other
  strips' intra pictures follow it as ordinary units, so a restart drops to
  that IDR as it drops to any. Each strip picture handed on is acknowledged to
  the Mac by its decoding order number, without which the Mac sends every
  repeat of a still screen for some 20 s after each change
  ([Repeats of a still screen](apple-vnc-889.md#repeats-of-a-still-screen)). For the page's software decoder, each strip
  decodes to a picture of its own, which the decode worker answers with where
  its rows go in the display, and the paint worker uploads it there, into
  textures of the display's size, and draws the display at the frame's last
  strip, once every strip has come since the keyframe
  (`frontend/src/planesPicture.ts`): a strip that did not change is on the GPU
  already, and nothing copies a strip into a picture of the display first.
  Which strip is a frame's last is the gateway's to
  say, and nothing in a strip says it: the read loop's queue holds a strip until
  the next unit comes, the frame's fourth strip being its last at once, or 8 ms
  pass with none: the Mac codes a frame's strips one after another, and they
  come in order, strip 0 to strip 3. The page
  cannot make that wait itself: its paint worker draws one batch at a time, so
  a draw that waited for the next strip would hold that strip back, and each
  strip would be shown alone. The browser's own
  `VideoDecoder` has no such call and outputs each strip as a picture of its
  own, so there the paint worker holds a frame's pictures and draws them at the
  frame's last strip, each a strip's rows below the one before and the last cut
  at the display's last row (`paintStrips` in `frontend/src/framePainter.ts`).
- **A restart is an IDR from the Mac.** A reattach and the browser's
  own decoder failing each reset the render, and the gateway asks the Mac for an
  IDR with a PLI, which it answers with the next frame its capture hands the
  encoder, on a still screen at the screen's next change; until the IDR
  arrives the units still predicted from the old picture are dropped. A unit the
  read loop drops — one of another display, or one that comes while a resize
  holds the display — restarts the chain the same way, and a unit held back for a
  keyframe asks the Mac for one, since a still screen would never bring one unasked.
  A link that cannot carry the stream fills the receiver's queue of 15 frames, half
  a second of the display's refresh, a frame in strips counting once; a full queue
  drops to the next keyframe.
- **The gaps show nothing.** Before the stream is up, across every display
  change and across a stream the Mac restarts on its own, there is no picture:
  the gateway sends `screenUnavailable` with `active: true`, and the page says
  "Screen not available" over the canvas and sends no input meanwhile: the
  pointer and keys would land on a display nobody can see, so the page drops its
  input listeners and releases what was held. Where the Mac's own report says it
  sends no picture of the display at all, which it does of one too low for its
  four strips, and did, on a physical Mac, of a display with an odd side in H.264
  sent whole, which a session passing the H.264 no longer asks for
  ([The Mac's H.264](#the-macs-h264)), the gateway adds `pictureWithheld`, the
  page suggests another size in that notice's place, and the HEVC where the
  message's `hevc` says the session passes the H.264 to a browser that takes
  the HEVC as well (`RenderPlan::hevc_instead`, `SessionCovers` in
  `frontend/src/RemoteDesktop.tsx`), the display's tab as much as the canvas,
  and the session waits for one
  ([In strips](apple-vnc-889.md#in-strips)). The Mac's ZRLE rectangles
  are stepped over by their length (`Decoders::step_over`), never inflated and
  never handed to `VideoSink::damage`, so a session that passes the stream
  codes no tile. Few come at all, since the Mac sends no pixels from an offer
  until the next display change. `active: false` follows the first unit of the
  stream's first picture of the display on the channel (`VideoSink::uncover`),
  so the notice never lifts on a canvas with nothing new on it. The page lifts it only once its paint worker has drawn what
  came ahead of it (`mark`, `onReached`), and starts the notice over with each
  display socket, not at the session socket's `connected`, which is not
  ordered against it. A second display's tab has its own. Two virtual displays' legs deliver
  apart, and pixel polling narrows to one pixel once every display shown has had
  a picture (`stream_carries`). The stream coming back starts at an IDR,
  announced again by its `VideoFormat`. The resize notice covers a resize in
  progress and stands in front while both hold.
- **Nothing here tunes it.** Nor does anything here enable or disable the Mac's separate, always-on High
  Performance controller.
- **The sound always passes, on `/ws/audio`.** Whichever picture is passed,
  the receiver hands each authenticated, decrypted AAC-ELD unit to the
  session's audio bridge as it came (`AudioBridge::unit`), and the audio socket,
  armed for the target's type, sends it on with no encoder behind it
  (`AudioListener::into_passed`): an `audioFormat` of `mp4a.40.39`, 48 kHz stereo,
  480 frames a packet and the AudioSpecificConfig as `head`, then the units, each a
  packet in the ordinary audio frame. The player configures its decoder in the form
  the page found at load. Claim-bound eviction, the queue and its dropping of the
  oldest unit are the Opus path's; there is no bitrate to walk and no silence to
  shed. A muted browser has no audio socket, so the units go nowhere and cost
  the gateway nothing: there is no decoder to run for them. A browser that
  decodes neither form of the configuration plays the session without sound
  and says so under Audio; Chrome and Safari decode it, and Firefox 153 on
  Linux accepted the configuration and produced no sound.
- **Every browser with `VideoDecoder` is offered H.264.** A browser that cannot
  take the HEVC is left the H.264 if it has `VideoDecoder`. Without
  `VideoDecoder`, the target starts only when the browser has an HEVC path;
  otherwise the picker disables Start.

##### The Mac's H.264

A session started with the picker's H.264 (`choices.passthrough` of
`apple-h264`, `Passthrough::AppleH264`) asks the Mac for H.264 and passes it.
Chrome on Linux decodes it, in its software decoder, and so do Chrome and
Safari on a Mac.

- **The offer names H.264 alone.** Offered both codecs, as Apple's viewer offers
  them, the Mac sends HEVC; offered payload 123 alone it sends H.264
  (`Receive::H264` in `src/vnc_apple_media.rs`, which carries the codec to
  the offer). The ports, the keys, the sound leg and the rate reports are the
  HEVC session's.
- **Whole pictures, not strips.** The offer asks for one tile, each picture a
  High profile 4:2:0 picture of the whole display, as RFC 6184 FU-A fragments
  and single units. In strips the Mac codes the H.264 again from scratch every
  frame and never settles: on a still screen of macvm, every strip came at a
  keyframe's size, mostly intra blocks, about 25 Mbit/s against the HEVC
  strips' 4 and the whole H.264's 0.1, with the rate target at its top
  throughout. Whole, a still screen sends a picture a second or none.
- **Its parameter sets come in a sample description.** The Mac sends none as
  NAL units: each keyframe carries a unit of type 18 holding an MP4 `avc1`
  sample description, and the receiver takes the sets out of its `avcC` box and
  puts them ahead of the picture (`h264_parameter_sets`), so what the browser is
  sent is Annex B with its parameter sets in band, a keyframe where it holds an
  IDR. The `videoFormat` names the stream by its own set: `avc1.` and the
  profile, constraints and level, `avc1.640028` for a 1600×1000 display.
- **The set is written saying there is no reordering.** The Mac's sequence
  parameter set has a VUI with no bitstream restriction, which leaves a decoder
  free to hold back as many pictures as its buffer has room for before it shows
  the first: sixteen pictures, on a screen that may go still before they come. The
  stream reorders nothing, each picture's order count being its place in the
  decoding order, so the gateway writes the set with the restriction that says so
  (`h264_in_decoding_order`: `max_num_reorder_frames` 0, a buffer of the set's own
  reference frames, the other fields at the values their absence stood for).
  That is the one thing of the stream the gateway writes; every picture is the
  Mac's. A set that already says it, or that the gateway cannot read, passes as
  it came.
- **A restart is an IDR, by a PLI alone.** The Mac answers a PLI with an IDR
  in the next frame its capture hands the encoder, as it does for the HEVC, and
  drops one that comes within 1 s of the last request it accepted, so the
  request is made again until the IDR comes. No picture is acknowledged and no refresh asked for.
- **An odd side is asked for a pixel shorter.** A physical Mac sends no
  picture of a whole H.264 picture with an odd side: macwork, asked for
  1864×983 and for 1863×982, ran the stream with its reports saying it had sent
  none, so the page said "No picture at this size", where 1864×982 and 1864×984
  came, and its HEVC came at every one of those sizes, whole or in strips, its
  encoder padding the side. Offering the stream at the even size for the odd
  display changed nothing: the virtual display sizes the picture, not the
  offer. So a session passing the H.264 asks the Mac for a virtual display
  with even sides, a pixel less than the window on an odd one, 1864×982 for a
  1864×983 window (`VirtualMode::even_sided` in `src/vnc_apple.rs`), opening
  and at every resize, and the window shows that display at 100% with its
  last row or column bare, as it shows any desktop smaller than itself. The
  window's points are kept apart from the display's (`DesktopState::hp_points`
  in `src/vnc.rs`), so a density change asks for the window again, every side
  even at 2x, and not for the shortened display. macvm's
  H.264 encoder crops an odd side instead, sending 1280×800 of 1281×801
  unasked, so only a physical Mac shows the withheld picture; such a picture is
  taken as the display's (`Passer::pass_whole`). The HEVC is asked for the
  display as it is.
- **Neither the browser nor the gateway is asked.** The picker offers the Mac's
  H.264 to any browser with a `VideoDecoder` and greys it only for one without
  (`frontend/src/videoCodecs.ts`): one with a decoder and no H.264 is too
  unlikely to grey for. The gateway serves it to any (`Decoders::takes`). The page decodes it in the
  browser's own `VideoDecoder` and draws each picture as it draws a whole HEVC
  picture from that decoder; there is no software
  decoder for it in the page. A browser that does not decode it says so in the
  session, by its decoder's error.

#### A Standard Mac's own picture, passed through

An `ard` session started with the picker's Adaptive picture is asked for
what Apple's viewer's Adaptive quality asks for, and the Mac's rectangles go to
the page as the Mac sent them. The gateway decodes none of them: the rules are in
[A Standard Mac's picture](#a-standard-macs-picture), and the encodings in
[Apple's own framebuffer encodings](apple-vnc-889.md#apples-own-framebuffer-encodings).
The plan says which quality the Mac is asked for (`RenderPlan::apple_standard`, a
`StandardQuality`): Adaptive, passed, or Full, the Mac's zlib inflated here for
the tiles ([Full quality's zlib](apple-vnc-889.md#full-qualitys-zlib)), which
every session not started with Adaptive is, Combined Display included. Full
quality was passed too until 2026-10-17, inflated in the page; it rode the
Adaptive picture's framing, and nothing else of it needed passing.

- **Asked for.** The session lists `vnc_apple::encodings` for its quality, the
  tiles or zlib ahead of ZRLE. In an Adaptive session the read loop takes a
  rectangle in Apple's encoding (`vnc_apple::encoding`) as a `u32` length and
  that body, refused past 64 MiB or off the framebuffer, and hands it to the
  sink (`VideoSink::pass_standard`) without a look inside. `standardStart` goes
  out ahead of the Mac's first rectangle, behind the first `resize`, so the
  page has its framebuffer's size and its decoder before the picture starts.
  Any other framebuffer encoding in such a session ends it, since nothing here
  could decode it onto the page's picture. In a Full-quality session the zlib
  rectangle is read as `Payload::Zlib` and goes the way of any VNC server's
  rectangle: through the shadow to the tiles, behind a `tilesStart`.
- **Paced by the page's painting.** Every rectangle takes its size, up to the
  whole bound, from a bound of its own (`PaintWindow`), and gives it back when the
  page acknowledges the batch it rode in (a `Painted` in the record, as a
  pipeline's frame has). The bound is twice what the page paints in the
  session's shortest round trip of a small rectangle, at the fastest rate it
  painted within the last second, and never less than `AHEAD` (32 KiB)
  or more than 16 MiB, so each round on a fast link carries twice the last until
  the link or the painting holds it. The shortest only falls, so a slow link's
  queue, which under motion never empties, cannot widen the bound past its floor. One
  that cannot have it waits, and the read loop with
  it, so the Mac's connection fills; its receive buffer is held at 32 KiB
  (`STANDARD_RECEIVE_BUFFER`) so what the Mac sends next stays at the Mac. The
  queue budget and the paint window alone did not do this: a burst of
  rectangles passed the window together into the kernel's send buffer, and
  against a 300 kbit/s browser the picture ran 5.7 s behind on average, 12.5 s
  at worst, with the Mac refining all the while. Paced by the painting it ran
  0.66 s behind, 1.4 s at worst, a rectangle's own time on that link, and the
  Mac sent about one and a half updates a second where an unpaced link took
  seventy. A bound of 32 KiB alone held a fast page to one rectangle a round
  trip, measured while Full quality was passed too, whose rectangles are larger:
  against a page acknowledging at once 40 ms away, Full quality's view of a 1x
  and a 2x screen together came at 6.8 MB/s held to it, 15.0 MB/s held to the
  painting, and 17.6 MB/s unpaced, the round trip the same. Below about
  260 kbit/s the bound is its floor. The receive buffer holds a fast link to
  32 KiB a round trip as well: a Mac mini 5 ms away sent 5.6–7 MB/s of
  full-screen noise behind it, and 18.7–21 MB/s behind the system's own buffer,
  which behind a browser at 20, 5 or 1 Mbit/s let up to 2.25 MB of the Mac's
  updates wait in the gateway and had the picture come to rest after a still
  screen 1–4 s later (macOS 27.3.1, 2026-12-28). Adaptive is the choice for a slow link and
  keeps the buffer, and a fast one has Full quality, which is not held to it;
  a buffer that follows the painting is in the
  [roadmap](roadmap.md#a-standard-macs-adaptive-picture-at-a-fast-links-rate).
- **Full quality, paced as the tiles.** A Full-quality session's connection is
  read as the Mac sends it, whatever the page takes, and its tiles go as the
  page paints them, the changes in between merged in the mirror, so a slow
  browser never reaches the Mac and is sent fewer, newer pictures. Under
  full-screen noise on the Mac mini's panel, the Mac sent the gateway 21–23 MB/s
  with the browser's link open or held to 20, 5 or 1 Mbit/s, and the page was
  sent 64, 5.9, 3.5 and 0.7 batches a second. Once the noise stopped, the picture
  came to rest 1.8, 1.8, 6.5 and 19 s later, the last the whole screen's tiles,
  2.6 MB, on the 1 Mbit/s link (macOS 27.3.1, 2026-12-28). What holds Full
  quality back is a slow link to the Mac: lossless, it has nothing coarser to
  send ([Full quality's zlib](apple-vnc-889.md#full-qualitys-zlib)).
- **Started over, never repainted.** The plan does not resume
  (`Passthrough::resumes`): the engine ends when the page detaches, and a
  reattach starts one, which
  connects the Mac again, and the page is given the picture from its start
  afresh: the tables and the first full update. A `refresh` that reaches the engine is not answered, since a
  repaint could not make whole a page that missed a rectangle, and the one
  socket that does replace a page's display socket is its reattach, which is
  replacing the engine. A display message the session layer cannot deliver to a
  page still attached ends the session with an error rather than leaving it
  broken.
- **In the page.** `framePainter.ts` makes a `StandardPicture`
  (`standardPicture.ts`) at `standardStart`, sizes its framebuffer at every
  `resize`, decodes each record in wire order and puts the rectangle it drew
  onto the canvas from the module's memory (`putImageData` with the dirty
  rectangle). A resize leaves the framebuffer black with no tile coded, the
  tables and the tile cache kept, as the Mac does. A rectangle that does not
  decode, or a batch that arrived malformed, ends the picture with the reason
  on the page, the last picture left where it is.
- **The decoder.** `frontend/wasm/apple-adaptive` decodes the tiles as Apple's
  viewer does, read from it, to the reference library's integer inverse
  transform and its YCbCr. Against a virtual Mac's captures of a still screen, a
  panning one and both on links of 500 kbit/s and 2 Mbit/s, every one of their
  3,860 rectangles decoded with each stream ending on its mark.

#### RDP's graphics pipeline, passed through

An `rdp` target with the pipeline on composes nothing of it here: in every
session the pipeline's commands go to the browser as the host sent them, and the
page composes them. Composing it here and encoding the picture as video, as the
gateway once did, was measured, for a desktop in use, at about three quarters
encoding and a quarter decoding; passing the commands leaves the gateway the
connection, unwrapping the channel's bulk compression to read the commands'
headers, and the frame acknowledgements, a few percent of a core whatever the
desktop is doing. What it costs is the browser's work: what the host draws with
is sent as it is, and nothing of it is tuned here. A browser that cannot compose
it cannot start the target, and there are no tiles to fall back to: a target
with `egfx = false` is the one for it. The host still follows the browser's link
by its own pacing, as *The page paces the host* and *The host finds a slow page
for itself* below describe, and under either H.264 choice by its rate control
([A passed stream and the browser's link](#a-passed-stream-and-the-browsers-link)).

The compositor the page runs is the gateway's own, unit tested
as it is there, and the module built from it is tested as the page loads it.
What is passed is checked against a real host: `examples/rdp_client_probe.rs`
composes what a session passes test-side, with the page's compositor,
`tests/playwright/egfx-passthrough.spec.ts` reads the display socket of a
headless browser composing one, and `tests/playwright/egfx-two-displays.spec.ts`
reads both displays' sockets of a browser showing a passed span in two tabs.
By hand it is used against a physical Windows 11 computer, from a desktop
browser and from a mobile browser on iOS, with sound and the clipboard beside it; the camera and the microphone beside it
have not been tried, and no container stands in for a host that draws through
the pipeline.

- **The page says whether it can.** The page composes with WebAssembly on
  threads that share a memory, and presents on a WebGL 2 canvas. A page that is
  not cross-origin isolated has no shared memory, which is what a proxy that
  drops the gateway's two headers leaves, and one without WebGL 2 has nowhere to
  present. So the page asks itself once (`frontend/src/rdpGraphics.ts`) and states
  `rdp_graphics=true|false` on its session socket. `/api/targets` lists the
  pipeline among an `rdp` target's `passthroughs`, and the picker says it is
  always passed, as a note and not a row; for a page that said no it disables Start with the
  reason, `connect` refuses the target, and an owner coming back from such a
  page has the session ended. `render_plan` sets `rdp_graphics` on every session
  of such a target.
- **What passes** (`VideoSink::pass_graphics`). The RDP client still owns the
  channel: it answers the capability exchange, unwraps the bulk compression to
  read the commands' headers, and writes every frame's acknowledgement
  (`Graphics::passing` in `crates/zdesk-rdp-graphics/src/gfx.rs`). It decodes
  no pixels: of what the host draws it reads only each WireToSurface's codec,
  and a ClearCodec rectangle's subcodecs, for the *Host's picture* row.
  What goes to the engine as `Event::Graphics` is each message as the host sent
  it, still compressed, in order, naming the last frame it ends; the
  page unwraps it with a history of its own, started at `graphicsStart`
  (`Compositor::unwrap`), since each message is compressed against the ones
  before it. The engine queues each as a `GRAPHICS` record, which takes its
  share of `QUEUE_BUDGET` like an access unit.
- **Compressed as the host compressed it.** A message is passed whole, not cut
  at a frame's end as the commands inside it could be: compressed, it has no
  boundary between them. A Windows host ends a message at a frame's end, so a
  record ends a frame as before: over 3,100 messages captured from a Windows 11
  host under the Lossless policy (2026-10-15), still, busy about half the time,
  scrolling and with a video playing, none held anything after an EndFrame, and
  none a reset or a confirmation past its first command. A record that ended two
  frames would show the last, and its acknowledgement covers both. The host's
  compression on those, to what the page was sent unwrapped before: 1.37 to 1.47
  times smaller on planar drawing, 2.07 times on scrolling. A compression of the
  gateway's own does better
  ([Roadmap](roadmap.md#the-pipeline-compressed-again-for-the-browser)).
- **H.264, where the session chose H.264 full screen** (BETA) **or H.264 region** (ALPHA). Otherwise the host is
  told its client takes none. With it, a session
  whose page said it decodes H.264 advertises the capability sets that take it
  (`caps_advertise` in the graphics crate's `proto/gfx.rs`). Under *H.264 full
  screen* they carry `AVC_THINCLIENT` (MS-RDPEGFX 2.2.3.6), and a
  Windows host draws the whole desktop in AVC444v2. Under *H.264 region* the
  flag is left out, and a Windows host draws what moves like video with AVC420,
  in the same frames as the other codecs: one H.264 stream for each surface,
  each access unit behind a mask of the rectangles it shows. The gateway does nothing with them: they are bytes in
  the commands it passes. The page says whether it can on its session socket,
  `rdp_h264=true|false` (`frontend/src/rdpH264.ts`), and finds out by doing it
  when it loads: three access units of a stream of its own, shaped like a Windows
  host's, go through the decoders a session uses, and each has to give its
  picture before the next unit is handed over, laid out as the compositor reads
  it, and copy into shared memory. A decoder that holds a picture back for the
  units after it gives none in time, which is a no: a run cannot wait on units
  the host has not sent. A page that says no has H.264 region greyed, and a
  `connect` from it that names it all the same is refused
  (`ConnectError::NoH264`).

  A run that carries H.264 is composed in three steps, and its batch is
  acknowledged after the third, so the host is still paced by what the page has
  drawn. The compositor scans the run for its access units (`avc::scan`). Each is
  decoded by its surface's own `VideoDecoder` (`frontend/src/egfxVideo.ts`), as
  the host sent it — Annex B, parameter sets inline, the codec string made from
  the stream's own profile and level — and its picture awaited: the decoder is
  asked for low latency, and the page's answer is that it then gives one picture
  for one unit. The part of the picture the
  unit's mask shows is copied into the compositor's memory, and the run is then
  composed, painting those rectangles from the samples
  (`crates/zdesk-rdp-graphics/src/avc.rs`), converted to RGB as MS-RDPEGFX has
  it, full-range BT.709. Which decoder is the browser's
  choice, as it is for the desktop's own stream ([The codec](#the-codec)): the
  configuration states no `hardwareAcceleration`, and it does state the stream's
  colour, which the host's stream does not name. A decoder
  that fails or gives no picture ends the pipeline, as a command that does not
  decode does: the host sends no keyframe on request.

  **A picture left on the GPU.** A hardware decoder's picture is on the GPU, and
  copying its samples out took 6 to 9 ms on an Intel GPU at 1280×800, where the
  decode took half a millisecond. So a picture the browser labels with the
  stream's own colour, at the size it was coded (`drawnAsCoded` in
  `frontend/src/egfxVideo.ts`), is not copied: the browser converts it as the
  compositor would, and the page draws the unit's rectangles from it into the
  pipeline's picture after the run's painted rectangles, a copy on the GPU
  (`frontend/src/egfxPicture.ts`). Measured against a Windows 11 host's stream,
  by region and over the whole desktop, on flat colours: Chrome's hardware
  decoder on Windows, told the colour, and Safari's on a Mac, untold, both draw
  within a step of the compositor; Chrome's hardware decoder on a Mac labels
  its pictures limited range, and its software decoder BT.601, and their
  pictures are copied as before. The browser fills in chroma between samples
  where the compositor repeats each, a difference only at a colour's edge, and
  at a mask rectangle's edge it fills from the sample past the mask, which holds
  whatever the host's encoder left there. A still picture is the same either way; in
  motion a flat colour can show a faint line along a mask edge, one pixel wide,
  that the copy never shows, since the compositor reads nothing past a mask.

  The compositor still has to hold what a later command reads. So a rectangle
  shown from the GPU is recorded as the GPU's on its surface: the EndFrame copies
  everything else to the framebuffer, a command that writes over it makes it the
  surface's again, and before each run is composed the compositor's plan of it
  (`Compositor::plan`) names what the run reads of the GPU's — a copy out of it,
  a cache entry taken from it, a ClearCodec rectangle drawn over it — and the
  page reads those back off the picture into the surface first. The plan also
  says which of the run's units may be shown so: one whose frame ends in the run,
  on a surface mapped wholly inside the output with no other over it, that
  nothing later in the run reads, and whose command's luma view paints on its
  own, which is AVC420 and an AVC444 luma view without a chroma view. A stream
  that carries a chroma view shows none of its luma views from the GPU after it,
  since the chroma views combine with the last luma view's samples. A second
  display's tab is sent the picture out of the compositor's memory, so on *All
  Displays* what the GPU shows is read back before each update to it.

  Checked against one Windows 11 host without a GPU, whose stream is Main
  profile: AVC420 by region, and over the whole desktop, asked for with
  `AVC_THINCLIENT`, AVC444v2 in luma views alone. AVC444 is implemented from the
  specification and tested against pictures built from its tables, and so are
  AVC444v2's chroma views, which have also been composed from a host encoding on
  its GPU, below. A host encoding H.264 in software, as one does unless its
  hardware encoding policy is set, sends no chroma view, not even under its
  policy *Prioritize H.264/AVC 444 graphics mode*, which by region puts the whole
  desktop in AVC444v2 luma views as well, so text drawn through it is 4:2:0. One
  encoding on its GPU sends chroma views over the whole desktop under its
  hardware encoding policy alone, and by region, alone and beside luma views,
  once the AVC 444 policy puts the region in H.264 too. Composed from such a
  host, a still pattern of one-pixel columns and rows of opposite colours kept
  0.99 of the colour difference between neighbours
  ([RDP client](rdp-client.md#444-and-the-hosts-policy)).
- **H.264 full screen, passed as video.** A session started with it is not
  composed: the RDP client reads the pipeline for its H.264
  (`Graphics::streaming` in `crates/zdesk-rdp-graphics/src/gfx.rs`) and hands
  on, for each frame, the access units it drew, each with its surface, Annex B
  as the host coded it, and of an AVC444v2 command which view it is and its
  rectangles (`Event::Video`), with where each surface is mapped. The engine passes each display the stream of the
  surface mapped at its corner (`VideoSink::pass_rdp`), checked as wlshare's
  whole desktop is (`h264::Whole`), as `VIDEO` records behind a
  `videoFormat`, and the page decodes them with the desktop's own decoder
  (`frontend/src/videoDecoder.ts`). On *All Displays* the tab's socket carries
  its display's stream; nothing is handed across the browser. Nothing of the
  page's compositor is loaded, so nothing it needs is asked of the browser: the
  page says on its session socket whether its `VideoDecoder` takes the host's
  H.264, `rdp_video=true|false&tight_memory=true|false` (`frontend/src/videoCodecs.ts`), and a page
  that cannot compose the pipeline still starts such a target under H.264 full
  screen, with the other ways of drawing it greyed. It also costs an iPhone the
  least memory of the three ways of drawing the pipeline, and a fraction of the
  CPU, which the phone's video decoder takes on: see
  [Memory in the browser](browser-memory.md).

  Its colour is said with it. The host's stream says it is full range and names
  no colour space, which MS-RDPEGFX makes full-range BT.709, and browsers read
  it variously: Chrome's software decoder as BT.601, and its hardware decoder on
  a Mac as limited range. So the `videoFormat` names the colour
  (`VideoColour::RDP`), the page configures its decoder with it, and a picture
  the decoder still labels otherwise is copied into a frame that states it
  before it is drawn.

  A decoder that converts the stream is handed it saying limited range.
  Chrome's hardware decoder on a Mac gives limited-range pictures whatever the
  stream is, by having VideoToolbox convert each one it decoded, and that
  conversion moves the chroma a quarter of a sample down as well, which an
  AVC444 picture shows as dotted coloured text
  ([4:4:4 and the host's policy](rdp-client.md#444-and-the-hosts-policy)). The
  stream the page decodes when it loads (`frontend/src/rdpH264.ts`) is black and
  says it is full range, as a host's does: a decoder that labels it limited and
  gives black as 16 has converted it, as Chrome's on an M4 Mac does, where one
  that gives 0 has only mislabelled it, as Chrome's on an M2 Max Mac was
  measured drawing. Where it converted, every unit of a host's H.264 goes to the
  decoder with `video_full_range_flag` cleared in its sequence parameter sets
  (`frontend/src/h264Range.ts`), for full screen and for the composed pipeline
  alike: the decoder then converts nothing, and its pictures hold the stream's
  own samples, exactly. A decoder that gave the page no picture to measure is
  handed the stream the same way, since full screen may still be played on it. The gateway passes the stream as the host sent it.

  The whole picture is what the masks show. A unit's metablock names the
  rectangles of its picture to show, and the page paints the whole picture: over
  788 units of a full-screen video and 196 of a desktop in use from a Windows 11
  host, a picture painted only through each unit's mask matched the whole
  picture in every sample of every plane, since the host codes what it does not
  show as unchanged.

  4:4:4 where the host sends it. A host encoding H.264 on its GPU sends AVC444v2
  chroma views among the luma views, each a picture of the same stream, coded
  against the others, so the luma views alone do not decode
  ([RDP client](rdp-client.md#444-and-the-hosts-policy)). Each view goes to the
  page as a `VIDEO` record of its own, flagged `0x80`, and `0x40` for a chroma
  view, with its metablock's rectangles ahead of the unit (`AvcView` in
  `src/protocol.rs`), and the desktop's one decoder decodes them all in order.
  Until a stream's first chroma view the page paints the luma views as any
  picture, so a host that sends none, as one encoding in software, is shown as
  before at no cost. From the first chroma view on, each picture's samples are
  copied out of the decoder (`VideoFrame.copyTo`) and drawn, inside its
  rectangles only, into a picture kept on the GPU, as the compositor keeps its
  framebuffer (`frontend/src/avc444View.ts`, after `combine` in
  `crates/zdesk-rdp-graphics/src/avc.rs`): a luma view's planes are uploaded
  there only, so each rectangle holds the last luma view that carried it, and
  drawn as that view alone, at half chroma; a chroma view's planes whole, since
  it packs a rectangle's chroma in other columns, and its rectangles drawn put
  back together with the luma views kept (MS-RDPEGFX 3.3.8.3.3). What is outside
  a view's rectangles stays as it was. The copy is the cost, and only such a host's:
  colours are not read off the browser's RGB, as wlshare's planes are, since a
  chroma view packs chroma in its luma plane and its chroma planes alike, which a
  conversion would resample. A page that cannot put them together, without
  WebGL 2 or refused the copy, says so once in the console and paints the luma
  views alone, at 4:2:0, which they are once the decoder has had every unit.
  Tested on 2026-12-03 against a Windows 11 host with an Intel UHD 630 under its
  hardware encoding policy alone, in headless Chromium: a still pattern of
  one-pixel columns and rows of opposite colours kept 0.98 to 1.00 of the colour
  difference between neighbours, where luma views alone keep none, the
  compositor under *H.264 region* 0.99, with no keyframe asked for after the
  opening's.

  A stream starts at an IDR and has no other. The host sends one where a
  surface is created, and nothing asks for one: a repaint is answered with a P
  picture of the whole surface, which a decoder starting afresh cannot decode.
  What brings one is a monitor layout the same as the desktop's, which the host
  answers with a graphics reset and new surfaces (`Input::keyframe`). So a page
  whose decoder failed, or went quiet, asks for a `refresh` as for any passed
  stream, and the engine stops passing units until the next IDR and asks the
  host for one; the same happens on a reattach, which resumes such a session,
  and when the picker switches displays. The page keeps its last picture
  meanwhile. A unit whose command does not read, which a compositor would end
  the pipeline on, starts its stream waiting for an IDR the same way, as does a
  command that carries a chroma view, which the stream cannot be passed
  without.

  Each ask is a layout, and the host answers every layout it is sent, a
  keyframe's or a resize's, with a graphics reset; a host that is behind works
  through all of them, and one made to reset again and again can end the session
  with a display driver failure. So the engine counts the layouts the host has
  not answered (`KeyframeAsks`), and an ask unanswered serves every display,
  since its answer is new surfaces, each starting at an IDR: a page and its
  second display's tab reloading together ask once. While one is unanswered,
  nothing more is asked for 10 s, by a waiting stream or by the person's reload,
  display switched or tab opened, and it is taken as gone after that. Once the
  host has answered, one the person asked for goes at once, and a stream that
  waits asks no sooner than 2 s after the answer. An ask held back is made once
  its wait is past, if a stream still waits, since a still desktop sends no
  unit that would ask again.
  An ask made before Display Control opens would go nowhere, so it is made once
  2 s are past instead. A surface no display shows asks for nothing. A
  pipeline that starts over, its channel closed and opened again, starts with
  no surfaces.

  Each frame is acknowledged to the host once the page has painted its last
  unit: the record that carries it owes the acknowledgement (`VideoUnit::painted`)
  and ends its batch, so the host is paced as a composed pipeline's is (*The
  page paces the host* below). A frame that draws nothing on the page's display
  is acknowledged at once.
- **The page paces the host.** A frame is acknowledged to the host when the
  page has composed it, not when the gateway read it. Nothing between the host
  and the page can drop a frame — every command is state the next one draws
  against — so a page that composes more slowly than the host draws has to be
  what the host hears from, and the host paces itself by its acknowledgements as
  it does for a client that decodes for itself. The run that ends a frame ends
  its batch (`wire.rs`), so the page draws and shows one frame per batch and its
  `paintAck` is that frame's; the acknowledgement rides the run and then its
  batch as the queue budget does (`Painted` in `protocol.rs`), said when the
  batch is acknowledged — or wherever the batch is dropped instead, so a socket
  that closes leaves the host waiting on nothing. The RDP client keeps the host
  a few frames ahead of the page rather than as far as the host would go, the
  frames on their way to a distant page, those handed over less than its
  smallest recent ping ago, not counted among them
  ([The pipeline, passed on](rdp-client.md#the-pipeline-passed-on)). Measured
  with a stand-in page composing at 35 ms a frame against a host drawing at
  30 frames/s: acknowledged as the gateway read them, the page was sent frames
  four to a batch and showed 8 a second of the 28 it composed, a quarter of a
  second and then two thirds behind; paced this way it shows 28 a second, each
  35 ms after the last, a tenth of a second behind.
- **Under either H.264 choice the host finds a slow page for itself.** A Windows
  host sends coarser RemoteFX Progressive frames
  to a client its own socket backs up behind, and to no other: not for late
  acknowledgements. The gateway reads that
  socket at the speed of its own network, which would hide the page's link from
  the host. So in a session started with either H.264 choice, while two large frames wait
  for the page's `paintAck`, past its distance as above, the RDP
  client leaves the socket unread through a small receive buffer, and the host
  finds the page's pace in its own writes
  ([The pipeline, passed on](rdp-client.md#the-pipeline-passed-on)). Measured
  with a stand-in page on an 8 Mbit/s link, the host halved its RemoteFX
  Progressive frames and the page showed 16 a second where it had shown 8.6, no
  further behind. The host's sound and pointer share that socket and wait with
  the frames. A High quality session reads the socket as it comes, through the
  buffer it came with: the host is never shown a slow page, and sends it fewer
  frames, none of them coarser.
- **A pipeline is announced where it starts.** `graphicsStart` goes out when the
  host confirms the pipeline, ahead of its first command, and again if the host
  closes the channel and opens another. It says the pipeline starts from nothing,
  and the page makes a compositor with nothing in it. A `resize` still announces
  the desktop's size and density, ahead of the run whose ResetGraphics the page's
  compositor resizes itself by.
- **Two displays, one picture.** Over `virtual_displays = 2` the host draws both
  displays as one output through one pipeline
  ([Virtual displays](rdp-client.md#virtual-displays-beta)), and the pipeline's
  state crosses them: a cache slot filled from one surface is pasted onto the
  other, and a copy between surfaces may name both. So the commands are not dealt
  out by display, and no second compositor is fed them. The page holding the
  session composes the span once; `graphicsView`, sent on a display socket beside
  every `resize` of a passed session, names the column of the picture that
  display is, and the page's picture is a texture of the span shown through that
  window (`frontend/src/egfxPicture.ts`), so the picker's switch between the
  displays is a draw and asks the host for nothing. On *All Displays* the second
  display's tab composes nothing: its own `graphicsView` names its column, and
  the tab is painted that column of the session page's picture over a
  BroadcastChannel of the gateway's origin, from the page's paint worker to the
  tab's (`frontend/src/displayRelay.ts`). The page's worker is told what each run
  painted and sends the tab what falls in its column — one update in flight at a
  time, cut from the picture as it stands when it goes, so a slow tab sees the
  latest picture and never a queue of old ones — and a tab that opens or reloads
  says what it shows and is sent all of it. The gateway holds nothing of a passed
  pipeline and sends the tab no pixels; the frame is acknowledged by the session
  page's paint, as over one display, and the tab's painting paces nothing. Beta,
  as the second display is: the two ends are unit tested against each other,
  `tests/playwright/egfx-two-displays.spec.ts` reads both displays' sockets of a
  headless browser showing a passed span in two tabs against one Windows 11
  host, it has not been checked by eye, and what the copy across the browser
  costs, or how far the tab runs behind the page, has not been measured.
- **The page composes with the gateway's compositor.** The RDP client's graphics
  are a crate, `crates/zdesk-rdp-graphics`, that the gateway is built with and
  that `frontend/wasm/egfx` binds for the page, built for
  `wasm32-unknown-unknown` by the frontend's build (`bun run build:wasm`), so
  there is one reading of the protocol and its codecs. It runs in the paint
  worker (`frontend/src/egfxCompositor.ts`): each record is composed in its turn,
  the output changes at each EndFrame as it does on the host's own clients, and
  the rectangles a frame painted are uploaded out of the module's memory into the
  pipeline's picture. A command that does not decode ends the pipeline there — the
  compositor no longer holds what the host believes its client does — and the
  page says so and asks for nothing: the way back is a session that starts.
- **The tiles are decoded on threads.** A desktop in motion is Progressive
  tiles, each of which holds its own coefficients and is nothing to the tile
  beside it, so a region's tile blocks are read in their order and then decoded
  side by side, on rayon's pool (`proto/progressive.rs` in the crate), in the
  gateway as in the page. A page's threads are workers: the paint worker starts
  up to four (`frontend/src/egfxPool.worker.ts`), each an instance of the module
  on the one memory, and makes the pool of them once every one has answered.
  The pool is the module's own, not rayon's global one, so that it can be
  stopped: on an iPhone or an iPad, before the paint worker is ended it stops
  the pool, each thread returns, and then its worker is ended (`stopEgfx`). iOS
  frees nothing of a worker ended while its thread waits in the module, not the
  memory it shares, until the tab is closed: a tab that did that ran out of
  memory at its seventh session. Elsewhere the paint worker is ended at once,
  its threads with it: Chromium left one ended just after its pool's workers
  hanging, never closed, in about half of the sessions.
  Everything else a pipeline carries — ClearCodec, the caches, the copies between
  surfaces — is order itself and stays on the paint worker. A shared memory is
  given only to a page that is cross-origin isolated, so the gateway sends
  `Cross-Origin-Opener-Policy: same-origin` and `Cross-Origin-Embedder-Policy:
  require-corp` with every file of the page (`src/assets.rs`); behind a proxy
  that drops them the threads do not start, and the page says the compositor
  could not be loaded. A canvas takes no image data out of a shared memory, and
  a WebGL texture takes an upload from one, so the painted rectangles are
  uploaded out of the framebuffer where it is, into a texture on a WebGL canvas
  (`frontend/src/egfxPicture.ts`). That canvas is the pipeline's own and the one
  the page shows: a second canvas laid over the desktop's in the same box, which
  the paint worker draws on and the page shows from a pipeline's first drawn run
  until its picture is given back. Drawing the rectangles from it onto the
  desktop's canvas instead made the GPU copy the whole picture for every run, at
  twice the GPU's time on an integrated one. A browser without WebGL 2 says it
  cannot compose, and starts such a target only under H.264 full screen, where
  its `VideoDecoder` takes the host's H.264. The module's
  standard library has to be built for threads, which takes a nightly Cargo:
  `frontend/wasm/egfx/rust-toolchain.toml` pins one by its date, for that
  directory alone.
- **Nothing is resumed.** The host draws against what its client already holds:
  surfaces, cache slots, ClearCodec's glyph and bar caches, Progressive's tiles.
  It answers even a repaint out of them — measured against Windows 11, a
  compositor that joined with nothing and asked for a repaint was left with most
  of the desktop wrong, after a graphics reset as after a Suppress Output — so a
  page that comes back cannot be repaired by the engine that is running. The
  engine ends when the page detaches, and every reattach to an RDP session with
  the pipeline on starts another ([Session lifecycle](#session-lifecycle)), which is a logon to
  the session the host kept. A `refresh` from a page that still holds the pipeline's state is
  passed to the host as a repaint. A session in *H.264 full screen* is the
  exception: it is a stream of each display, which starts again at a keyframe
  the host is asked for, so a reattach resumes it.
- **A host without the pipeline is refused.** With the pipeline on, nothing of
  the picture is decoded or encoded here: the RDP client sizes no framebuffer,
  drops a bitmap update undecoded, before the host confirms the pipeline or
  beside it, and the engine keeps no shadow, so no tile is ever coded. A
  host that has not confirmed the pipeline 20 s after the share began, or after
  it closed the channel, ends the session, as does one that joined no dynamic
  channel; the message names `egfx = false`, which is the target for such a
  host. The page shows nothing until `graphicsStart`.
- **The Info card says whether the host draws losslessly.** For every session
  with the pipeline the gateway reads each draw's codec off the commands it
  passes (`crates/zdesk-rdp-graphics/src/fidelity.rs`), ClearCodec's subcodecs
  included, and sends `hostPicture` when the host draws with something new. The
  card's *Host's picture* row reads it: lossless only for uncompressed, planar,
  alpha and ClearCodec without NSCodec. A pipeline that starts over starts it
  over. A host draws a lossless picture when its image quality policy is set to
  Lossless ([Lossless, by the host's policy](rdp-client.md#lossless-by-the-hosts-policy)).

### Decoded in the page

The page has one software video decoder of its own, in WebAssembly:
[hevc-wasm](https://github.com/andrewtheguy/hevc-wasm), for a High Performance
Mac's passed HEVC, and wlshare's video at 4:4:4 where it is HEVC
([wlshare's video at 4:4:4](#wlshares-video-at-444)), wherever the browser's
`VideoDecoder` does not take it. The
gateway serves it at `/hevc/` when it has loaded the release archive. Without
either HEVC decoder, the picker offers the Mac's H.264 when the browser has
`VideoDecoder`; without it the target has no usable picture
([Apple's media stream, passed through](#apples-media-stream-passed-through)).
It is written for the one shape of stream it decodes and compiled with SIMD128
and threads. H.264, a Mac's and wlshare's, has none: it is the browser's own
decoder's, and greyed at the picker where it has none ([the codec](#the-codec)).

A Standard Mac's Adaptive picture is decoded in the page in every session that
passes it, since no browser's decoder takes it. Its decoder is
`frontend/wasm/apple-adaptive`, with no threads
([A Standard Mac's own picture, passed through](#a-standard-macs-own-picture-passed-through)).

**The HEVC is each page's to decode however it can.** The page asks its own
`VideoDecoder` once, at load, about the Mac's HEVC (`frontend/src/appleMedia.ts`).
Where it says yes, the browser's own decoder decodes the stream; where it says
no, the page builds its WebAssembly decoder for it instead (`pageModuleFor` in
`frontend/src/softwareDecoder.ts`). No picker row offers the choice. A page that
would decode the stream itself and cannot run the module (below) says so in the
video banner and decodes nothing.

The question reads a doubt as no: only a definite yes counts. The Mac's HEVC
has the page's decoder behind it, and the Mac's H.264 behind that.

**The gateway passes the Mac's picture to a page that can decode it either way.**
The session socket states both answers about the HEVC: `apple_media`, the
browser's own decoder's, and `page_hevc`, whether the page runs the software
decoder (`Decoders::stated` in `src/config.rs`). A gateway that serves the
decoder counts either as taking the passthrough, and one that does not counts
the first alone, so a page that comes back unable to take its session's picture
is sent to the picker as before. `GET /api/targets` says of each target whether
it has the decoder served (`software`), which is what lets the picker offer the
passthrough to a browser whose own decoder refuses the HEVC.

The Info card's Video row, and a display tab's menu, end with which decoder a
stream has: the browser's native decoder, saying so where that one shows the
stream's 4:4:4 at 4:2:0, or this page's WebAssembly decoder.

**How a decoder runs.** One wrapper, one decode worker and one pool thread
serve the module (`frontend/src/softwareDecoder.ts`,
`softwareDecoder.worker.ts`, `softwareDecoderPool.worker.ts`), in a decode
worker of its own with a pool of threads on its shared memory. A decoder
is shaped as a `VideoDecoder`, so the stream runs it under the same keyframe
gate, FIFO and stall backstop as the browser's. Its pictures are three planes
left in the module's memory, drawn from there on the WebGL canvas over the
desktop's (`frontend/src/planesPicture.ts`).

### Colour and what the link will bear

**A tile is sRGB.** A PNG holds the desktop's RGB as it is. The page decodes it
with no colour space conversion and draws it on the desktop's 2D canvas. wlshare's H.264 says its conversion in its
sequence parameter set's VUI, BT.601 studio swing, so a decoder does not guess,
as Chromium guesses BT.709 for anything HD.

**The tiles follow the browser's painting, lossless.** They have no quality
walk: every changed tile is a lossless PNG on any link ([The tiles](#the-tiles)).
What a slow link changes is how often a round goes. A round is taken only
while what the browser was sent is painted back under the paint window
(`PaintWindow` in `src/encode.rs`), the bound a Standard Mac's rectangles are held
to: twice what the browser paints in its shortest round trip, at the fastest rate
it painted within the last second, and between 32 KiB and 16 MiB. A round, once
taken, is sent whole whatever it came to, and holds the next until the browser has
painted it back under the bound. While the window is full the engine goes on
reading its remote into the mirror, so the damage merges there, and the round the
painting lets go carries the newest pixels of every tile that changed meanwhile,
each once. A slower link gets fewer updates of the current picture, each
lossless. The window admits the next round rather than bounding the one taken: a
round past it, a whole screen of PNG on a slow link's 32 KiB floor among them, is
queued whole, and nothing more is taken until the bytes not yet painted fall
below the window's bound. The painting that brings the window back
under its bound wakes the engine (`VideoSink::round_returned`), so a round is never
left waiting for the next frame boundary.

**A round costs what changed and not the desktop.** Only the tiles the mirror
changed in since the last round are taken, and a tile that changed many times
between two rounds is coded once.

The queues behind the coder are shallow. One message is a whole frame of a passed
stream or a tile, and a deep queue at each of two hops in series is seconds of
buffered picture, so `FRAME_BUFFER` is 4 at both.

Shallow in messages is not shallow in time, and time is what a person at the
keyboard feels: a message is whatever a frame compressed to, so on a link that
slows down the counts bound nothing. Against a throttled link and a busy desktop
the queues held 30 MB, which at 4 Mbit/s is a picture 63 s behind its desktop —
input reaches the remote and its effect arrives a minute later, which reads as a
session that stopped responding until a fresh engine throws the queues away. So
the path is bounded in bytes as well. `QUEUE_BUDGET` in `src/encode.rs` (512 KiB,
two full batches) is taken by the *engine* before a round is coded, at the size of
the last round, which the order task settles once the size is known, and the share
travels inside the unit (`Held` in `src/protocol.rs`) so that every way out of the
queues returns it: dropped while nobody is attached, left in a channel an ended
engine took with it — or delivered. With the budget spent the
engine waits and stops reading its remote, which is the backpressure the message
counts were meant to be. The order task never waits on it, because everything
queued behind the order task holds a share only the order task can move.

One thing beside the engine touches the budget: a socket replaced by its own browser's next attach gives everything back at once. Such a
socket is usually one parked on a link that stopped, the engine lives on into the
replacement, and eviction queued behind the socket's events would leave the shares
— and the pump, waiting on that full channel — held until its heartbeat ran out. So
that signal travels beside the events (`Attachment::superseded`) and the outbound
task races it: the queue is dropped, the shares of batches in flight are let go,
and the close goes out last.

**The client draws the tiles itself.** Every tile of a batch is handed to the
browser's image decoder at once (`createImageBitmap`), off the paint worker's
thread, and each is drawn in wire order as its turn comes (`frontend/src/framePainter.ts`).
A tile that does not decode, and a batch that arrives malformed, ask the gateway
for the whole picture again, since nothing of a tile is sent twice unasked.

**The client decodes a passed stream with WebCodecs** `VideoDecoder`, reached through
`frontend/src/videoDecoder.ts` and driven from `framePainter.ts` — the batch loop,
which replaces the decoder when the stream restarts on a different size. A stream
[decoded in the page](#decoded-in-the-page) runs the page's software decoder
through the same file, in the same shape. **Which decoder is the platform's choice**: the
configuration states no `hardwareAcceleration`. A `prefer-software` hint would
buy one platform's decoder at most — WebKit honours it
only on macOS (the clause routing it to a local software decoder is compiled
`#if PLATFORM(MAC)`), and Firefox disregards it (measured against WebKit
main, 2026-08-21). What makes a hardware decoder safe is the gateway rather than a
hint: the stream is rebuilt only by a resize, so decode sessions are not churned.
Verified by fast touchscreen scrolling on a Mac and an iPad with no decode errors. The stall backstop in `createVideoStream` — silence where a decode
error belongs, then a failed end-of-stream flush, which is how a GPU-process decoder
fails — stands whatever ends up decoding. That whole loop — parse, decode, paint, and the
decoders with it — runs in a dedicated worker drawing on an `OffscreenCanvas`
(`desktopPainterWorker.ts`, handled from the page by `desktopPainter.ts`); each
binary frame is transferred there, not copied. What that boundary buys is narrower
than it looks — `VideoDecoder` was never doing its work on the main thread anyway — and is mostly presentation: a transferred canvas commits
from the worker, so a frame reaches the screen without the thread carrying input and
React being scheduled for it.

A browser without `VideoDecoder`, or whose decoder refuses the codec at load, never
reaches this code — the picker greys what it would decode
(`videoCodecs.ts`, `appleMedia.ts`). What survives is the narrower failure:
a decoder that exists and refuses this *configuration*, which no keyframe repairs.
That is *said* rather than logged, because the stream is all a target sends and the
alternative is a desktop that never paints and never explains itself: a banner that stays up, naming the configuration the browser
would not take.

#### A passed stream and the browser's link

The tiles follow the browser's link by its painting, as above. A passed stream is
coded by the remote, so it can follow that link only if the remote is told how the
link is doing. Today six of the nine passthroughs are; the table lists all
nine, the Mac's HEVC and H.264 in one row, and wlshare's video at 4:2:0 and
at 4:4:4 in another:

| Passed stream | Who adapts it | What it hears of the browser's link |
|---|---|---|
| wlshare's video, at 4:2:0 or at 4:4:4 (`wlshare` subtype, passed where chosen) | wlshare's `QualityWalk`: each frame's quality, then frame rate | Each fence echo is held for the queue ahead of the frame on the browser's link (`VideoSink::fence_hold`) |
| wlshare's tiles with motion (`wlshare` subtype, passed where chosen) | No one: its moving regions are held at wlshare's dial | Each fence echo is held as the video's is, and nothing adapts to it |
| wlshare's lossless tiles (`wlshare` subtype, passed where chosen) | wlshare's `QualityWalk`: frame rate alone, every tile exact | Each fence echo is held as the video's is |
| An RDP host's graphics pipeline (passed whenever it is on) | The Windows host: frame rate by acknowledgements; under either H.264 choice, its H.264's rate control by its network detection, and its Progressive quality by its socket | Frames are acknowledged once the page has composed them; under either H.264 choice, the detection is answered at the page's pace, and while two large frames wait the host's socket goes unread through a small receive buffer; with High quality, nothing more |
| A High Performance Mac's HEVC or H.264 (beta), always passed | The Mac's rate controller, a target of 20–60 Mbit/s that a still screen comes far under | Nothing: the delay in its rate reports ends at the gateway |
| A Standard Mac's Adaptive picture (passed where chosen) | The Mac: how many updates it sends, and whether it refines them while the screen moves | Its connection, read as the page paints, through a small receive buffer |

- **wlshare** walks its video's quality: each frame is coded coarser as the
  link falls behind, and once the quality is on its floor fewer of them go,
  the frames coming back before the quality as it clears, and a desktop that
  stops is refined; its lossless tiles walk the frame rate alone. See
  [wlshare's stream, passed through](#wlshares-stream-passed-through).
- **A Windows host** has no quality dial for a client to turn, but it has its
  own network detection. Every session with the pipeline takes part in it, and
  an adaptive one also says which UDP transports it takes, which is none, so all
  of it stays on TCP. For such a
  client the host rate-controls its H.264 to the bandwidth it is told, and sends
  each RemoteFX Progressive tile whole at full quality over a fast link, where
  it otherwise sends a coarser first pass and refines it. A session started
  with either H.264 choice tells it the page's link, read from how fast the page composes while a
  frame has waited for it longer than its distance, its smallest recent ping,
  with each round trip held for that distance (`Paced` in
  `src/rdp_client/session.rs`). Measured with
  whole-desktop H.264 and a stand-in page, the host drew 17.7 frames a second at
  6.4 KB, mostly at its coarsest quantizer, for a page on 1 Mbit/s, and 20 a
  second at 20.6 KB with finer ones for a page on 4 Mbit/s. Under *H.264
  region* the desktop is mostly RemoteFX Progressive, which this does not
  rate-control: behind a 1 Mbit/s page the frame rate held, the delay fell from
  1.6 s to 0.56 s, and over a LAN every region went to the finest quality. A
  High quality session takes the detection alone, which changes nothing the
  host draws. See
  [The connection sequence](rdp-client.md#the-connection-sequence). Beside that,
  the host adapts in two more ways. It draws no more than about eleven frames ahead of its
  acknowledgements, so a page that composes slowly sets the frame rate. It sends
  coarser Progressive frames when its own socket backs up, so in an H.264
  session the gateway lets the socket
  fill while the page is behind. Measured against a Windows 11 host with a stand-in
  page on an 8 Mbit/s link, its RemoteFX Progressive frames halved and the page
  showed 16 frames a second where it had shown 8.6. See
  [RDP's graphics pipeline, passed through](#rdps-graphics-pipeline-passed-through)
  and [The pipeline, passed on](rdp-client.md#the-pipeline-passed-on). On the
  bitmap path the host's updates are decoded here and its socket is read at the
  gateway's own speed: it adapts to the gateway, and the tiles follow the
  browser's painting.
- **A Mac** walks its HEVC or H.264 down by what the gateway reports of the
  link between them, as Apple's viewer reports it: a one-way delay that holds or
  grows, a run of packets lost, and a bandwidth estimate under the next step,
  which on a LAN is never behind; a slower link holds it near the link's rate,
  down to its 20 Mbit/s floor. A browser that falls behind fills the gateway's queue,
  which drops to the next IDR and asks the Mac for one. A still screen comes far
  under the Mac's target, so a slow link carries it, and falls behind one with
  much motion. An `ard` target in Standard mode does not fall behind there, but
  its Adaptive picture is no coarser for it: it comes as fewer updates.
- **A Mac in Standard mode** passing its own picture is paced by the page's
  painting: the gateway reads the Mac's connection only while less of what it
  passed is unpainted than twice what the page paints in a round trip, and at
  least 32 KiB, so the connection backs up as the browser's link
  does, and the Mac sends fewer updates on it, at the same precision, as it
  does for a viewer on one. Measured against a 300 kbit/s browser, the Adaptive picture ran 0.66 s behind
  on average and the Mac sent about one and a half updates a second. The Mac's
  Full quality, which has nothing to code coarser, is the tiles, and its
  connection is read as any VNC server's. See
  [A Standard Mac's own picture, passed through](#a-standard-macs-own-picture-passed-through).
- **Other VNC servers**, a plain `vnc` target included even when wlshare answers
  it, have no passed stream: their picture is always the tiles coded here, which
  follow the browser's painting.

#### The codec

The gateway **codes no video**. What it codes is tiles, a PNG each
([The tiles](#the-tiles)), and every stream the browser decodes is the remote's
own, passed as it came: wlshare's H.264, of the whole desktop or its moving regions, a
High Performance Mac's HEVC or H.264, and an RDP host's pipeline, whose H.264 the
page decodes. There is no codec key.

**Tiles rather than a video encoder.** A tile holds no state: it is drawn on its
own and predicts from nothing, so a slow link is sent the newest pixels whenever a
round goes, with nothing to drop, keep in order for a decoder or start over from a
keyframe; every tile is lossless; and the browser decodes it itself, so the
page carries no decoder. What a video encoder would buy is motion in fewer bytes:
a scroll or a playing video across the desktop costs a tile coder every changed
tile at its PNG, where an inter-frame stream codes what moved. The pictures the
gateway codes are plain VNC's and the RDP bitmap path's, neither prioritized, and
each prioritized server sends a stream of its own for motion.

**wlshare's video is H.264 at 4:2:0.** One colour sample per 2×2 pixels costs
a one-pixel coloured glyph stem on a dark terminal most of its saturation, which
no quantizer restores; what it buys is a stream every browser's own decoder
takes, its hardware one included, so there is no chroma to choose, no question
to ask the browser about it and no decoder of the page's behind it. A picture
that must end lossless is wlshare's tiles with motion, chosen at the picker.

Nothing downstream of `TargetConfig::render_plan` names a codec but the modules
that read a passed stream's own headers to name its configuration string:
`h264.rs` for wlshare's H.264, its video, each of its planes and its regions', and
`vnc_apple_media.rs` for a High Performance Mac's HEVC or H.264. The wire carries
tiles, access units, a keyframe bit and a configuration string.

**The browser is not asked for a codec, and never asked to justify itself.**
There is no codec probe ahead of a session: it would put a round trip and a
decoder query in front of every one, `isConfigSupported` is not reliable enough
on the same browser twice to build a refusal on, and a refusal phrased as "this
browser accepted none" turns any fault near the path into an accusation against
the browser.

What the browser states is four answers, in six flags, the HEVC answer and the
H.264 answer being two each. One decides how wlshare's video at 4:4:4 is asked
for, whether the browser's own decoder keeps the colour of HEVC at 4:4:4, and
greys nothing. One decides which of the picker's H.264 choices this
browser has: whether it decodes the H.264 a passed RDP pipeline may carry, by
region or as the whole desktop, which greys that choice for a "no". The other two say which
passthrough the browser can take: a High Performance Mac's HEVC, and an RDP
host's graphics pipeline. They decide what the picker offers before a session
starts, where a "no" greys the Mac's HEVC, leaving its H.264 to a page with
`VideoDecoder`, and leaves an RDP target with the pipeline on unstartable, and
they keep a session that passes a stream from
being sent to a browser that cannot show it
([What a session is started with](#what-a-session-is-started-with)). The page
settles one more thing for itself and does not state it: whether it has
`VideoDecoder`, which is taken to decode H.264, the Mac's and wlshare's, its
video and its tiles' regions. The gateway is sent no choice the picker greys.

The refusal itself stays where it always was: one honest failure at the client's own
decoder. The gateway announces the configuration in `ServerMsg::VideoFormat` before
the stream's first unit, `VideoDecoder.configure` accepts it or refuses it, and a
refusal is reported by name — "this browser cannot decode the video this target
sends" — with the configuration string beside it.

## Session lifecycle

Authentication and desktop ownership are separate:

1. `POST /api/auth/login` creates the login cookie.
2. `POST /api/session` claims the single slot. A conflicting claim returns
   `409` unless the request reclaims its token or forces takeover. Its answer
   and `GET /api/targets`' state the gateway's version in `X-Zdesk-Version`,
   and a page whose own differs, a tab left open across an upgrade, opens no
   session and lists no target: it says both versions and offers a reload.
3. `/ws?session=<token>&apple_media=true|false&page_hevc=true|false&hevc_444=true|false&rdp_graphics=true|false&rdp_h264=true|false&rdp_video=true|false&tight_memory=true|false`
   attaches to the slot and reports the target picker or the current connected
   target. `apple_media`, `page_hevc`, `hevc_444`, `rdp_graphics`,
   `rdp_h264`, `rdp_video` and `tight_memory` are required: whether this browser's own decoder
   takes a High Performance Mac's HEVC, whether its page runs the software HEVC decoder,
   whether that decoder of the browser's own keeps the colour of HEVC at 4:4:4,
   whether it composes an RDP host's graphics pipeline, whether it decodes the
   H.264 such a pipeline may carry in regions, whether it decodes the host's
   H.264 of the whole desktop as video, and whether its page has less memory
   than a desktop's, for which an RDP host is told the small bitmap cache; see
   [the codec](#the-codec),
   [Decoded in the page](#decoded-in-the-page),
   [Apple's media stream, passed through](#apples-media-stream-passed-through) and
   [RDP's graphics pipeline, passed through](#rdps-graphics-pipeline-passed-through).
   The media sockets carry the token alone.
   Beside it the page opens `/ws/display?display=1`, the first display's socket:
   the picture, its size and pointer, and the paint acknowledgments that pace it
   (`ServerMsg::is_display` routes an engine's output between the two). It
   carries no token: the claim records the login cookie it was made with, and a
   display socket is let in by that login alone. The two are opened together, and
   the gateway holds an engine's picture for up to five seconds for the display's
   socket of a page whose session socket is attached, since a passed stream's
   opening is the part no repaint replaces. A display socket that attaches after
   its picture lost anything, or a session socket that comes back to the running
   engine, owes the page a repaint, asked once the page has both sockets
   (`State::repaint_if_owed`), so a reload, which replaces both, is repainted once
   rather than for each. The page closes its session socket
   when its display socket drops, and the reattach brings both back. `/ws/display?display=2`
   is the second display shown in a tab of its own, *All Displays* over two
   virtual displays (beta); see
   [Display geometry](#display-geometry).
4. `connect` starts the selected engine with the choices made at the picker.
   `disconnect` stops it and returns to the picker.
5. Losing the WebSocket detaches the client. The engine remains available for a
   60-second reattach grace period while frames are discarded. One whose picture
   is drawn against what the page holds, which a reattach starts over anyway, is
   ended there, its target kept for the grace, so it does not go on taking a
   picture nobody paints. A second display's tab, which the engine goes on
   showing through the grace, is told the page is away
   ([Display geometry](#display-geometry)).
6. Logging out ends the login and session immediately, closes the engine, and
   releases the claim.

Every `connect` first ends any running engine, including one already connected
to the same target, and the next engine is not spawned until that engine has ended;
`ENGINE_EXIT_GRACE` bounds the wait. Switching targets and logging out likewise
end the engine outright. The sole resume is the owning browser reattaching to
the same target after its session socket drops. An RDP engine with the host's
graphics pipeline on is never resumed: the page that comes back holds none of
what the host draws against
([RDP's graphics pipeline, passed through](#rdps-graphics-pipeline-passed-through)),
so it is started over with the choices it was started with. And an owner that
comes back unable to take the session's passthrough has nothing to resume or
restart: the session ends, and it lands on the picker with the reason. Opening
size, density, display selection, and connection state do not carry into any
other session.

A claim by a different browser ends the session: the previous WebSocket, its
engine and the selected target with its choices. That is a forced takeover, or a
second browser arriving during the first one's reattach grace, when nothing is
attached to refuse it and so no takeover is asked. Its attach lands on the
picker, where it starts the target with its own choices, for its own screen and
decoders: a session started on one device never carries its size, density,
colour or passthrough over to another. The remote keeps its own session, so
picking the target again logs back on to the same desktop. Only the owner
reclaiming its token resumes the running engine, with a full-repaint request
instead of a reconnect. A reclaim mints a new token, so one the gateway answered
but whose answer never reached the page leaves the page holding the token it
replaced. The gateway keeps counting the token the owner last reclaimed with as
the owner's, and answers a claim carrying it with the token that reclaim minted,
so the page's retry resumes and overlapping retries all get the same token. It
forgets that token once the new one attaches, at any other claim, and at a log
out.

### What a session is started with

These things about a session are chosen by whoever starts it, before it starts:
how the desktop is sized, whether the remote's sound is taken and as what,
which of a Mac's or wlshare's own streams is passed through if any, whether a Standard Mac's
screens are shown one at a time or as Combined Display, where a second virtual display
sits, how an RDP host draws its graphics pipeline, and whether the remote is
offered this browser's camera and its microphone.
Whether a Mac's passed HEVC is decoded by the page's own software decoder
([Decoded in the page](#decoded-in-the-page)) is not among them: the page
decides it from what it can run and states it on the session socket as
`page_hevc`, and `/api/targets` says per target whether the gateway serves that
decoder, as `software`. Picking a target at the picker opens it,
its options show under it with a Start button, and Start sends `connect` with the
choices (`Choices` in `src/config.rs`). None of them is a config key. An RDP
host's pipeline is not among them: a target with it on passes it in every
session.

Which options a target shows is its type's to say, from `TargetConfig::offers`,
and `GET /api/targets` carries it:

| Target | Window drives the size | Sound | Passthrough | Graphics | Camera and microphone |
|---|---|---|---|---|---|
| `rdp` | yes | shown | said, not offered: the graphics pipeline, always passed | shown: high quality, H.264 full screen or H.264 region | shown |
| `rdp` with `egfx = false` | no | shown | hidden | hidden | shown |
| `vnc` | no | hidden | hidden | hidden | hidden |
| `vnc`, `wlshare` | yes | shown | shown, as Picture: wlshare's H.264 video, that video at 4:4:4 (alpha), its tiles with motion or its lossless tiles (experimental), all passed | hidden | shown |
| `vnc`, `ard` | no | hidden | shown, as Picture: the Mac's Adaptive picture, passed, or the gateway's tiles of its Full quality, in either view; and as Displays: one at a time (beta) or Combined (alpha) | hidden | hidden |
| `vnc`, `ard` with `virtual_display` | yes | hidden | shown, as Picture only, as for `ard`: a virtual display is one screen, so there is no Displays row | hidden | hidden |
| `vnc`, `ard-high-performance` | yes | hidden: always carried | shown, as Picture: the Mac's HEVC or its H.264 (beta), always passed | hidden | hidden |

- **The size is shown before Start.** A desktop is sized one of three ways
  (`Sizing` in `src/config.rs`): kept at the target's size, which is its
  `size = "1920x1080"` or the default 1440×900 where it sets none; kept at the
  default on a target that configures another; or driven by the client's window,
  which is what *started with resize* means throughout and what `connected`
  reports as `resize`. Which of them the picker shows depends on the target and
  on the client (`sizeOptions` in `frontend/src/targetChoices.ts`):

  | Target | Desktop browser or tablet | Phone |
  |---|---|---|
  | the window cannot drive it | the target's size | the target's size |
  | the window can, and a `size` is set | the target's size, or the window | the target's size, or the default |
  | the window can, and no `size` is set | the window | the default |

  One size is stated; two are a choice, the configured one first, so a size the
  operator set is the size until somebody chooses another. A phone is offered no
  window, because a portrait screen that small is no desktop's shape. A tablet's
  window is its screen: it asks once, in landscape, and rotating does not ask
  again. A plain `vnc` target states no size at all: a size and a density go
  together, generic RFB carries no density, and a plain server is shown at the
  size it has and takes no `size` key, as a Mac sharing its physical displays
  is shown at their size and takes none either. A Mac's virtual display takes one of at
  most 1920×1080: it opens at the client's density under a 3840×2160 ceiling of
  pixels, so a larger size would be shrunk for a Retina client after the picker
  had stated it, and is refused at parse instead. A `connect` always names its
  size: one without `choices.size` is refused, since the gateway picks no size
  on a browser's behalf.
- **Not offered is not shown.** An option the target type does not have has no
  row. High Performance's sound is such a one: the Mac refuses the picture
  without it, so there is nothing to choose, and the session's Mute is what a
  person has. An `rdp` target with `egfx = false` has no pipeline, so neither
  the window nor the pipeline's rows; one with `virtual_displays = 2` has both,
  since the browser composes a passed pipeline whole and shows one display of
  it, and it alone has the second display's row. A `connect` that names a choice the target does
  not offer is refused with an `error`, and the slot stays as it was.
- **A Mac's picture is one of two.** `choices.passthrough` names the stream
  passed, `apple-media` for a High Performance Mac's HEVC or `apple-h264` for its H.264
  (`Passthrough` in `src/config.rs`). The picker's Picture group shows them as
  radios in that order, HEVC passed through, recommended for the best quality,
  its note saying that Safari may halve its colour, as the Info card says of a
  browser seen to,
  and H.264 (beta) passed through, for compatibility, and
  takes the first that is not greyed until somebody chooses another (`pictureOptions`
  in `frontend/src/targetChoices.ts`). A `connect` that names neither is
  refused: no picture of a High Performance Mac's is coded here. A Standard
  Mac's Picture group is Apple's Adaptive passed through, which `connect`
  names as `apple-adaptive`, taken first, and Full quality, lossless (beta), the
  gateway's lossless tiles of the Mac's Full quality, which `connect` names as no
  passthrough at all. A target whose picture is the gateway's tiles and nothing
  else, a plain `vnc` target or an `rdp` one with `egfx = false`, has no Picture
  choice: the picker says its picture is lossless tiles, not meant for a
  low-bandwidth link, a mobile device or high motion. A `wlshare` target's Picture group is chosen kind
  first, its pictures shown under the chosen kind. Adaptive, paced to the link,
  is Video, wlshare's H.264 of the whole desktop, which `connect` names as
  `wlshare-video` and which a session that names none is sent, taken first,
  and Video 4:4:4 (alpha), that video at 4:4:4, `wlshare-444`. Lossless, for a link with room
  and not meant for a phone, a tablet or a page of tight memory
  ([The client and its bundle](#the-client-and-its-bundle)), is Settles to lossless,
  `wlshare-tiles-motion`, for which the picker recommends Wi-Fi or better, and
  Fully lossless (experimental), `wlshare-tiles-lossless`, for which it
  recommends a wired connection. All four are passed, so no label says so.
- **Offered but unavailable is greyed, with the reason.** The Mac's HEVC
  is greyed wherever the browser cannot take it: one that does not decode the
  Mac's HEVC, or a gateway with no HEVC decoder archive to serve a browser that
  needs it. The Mac's H.264 is greyed where the browser has no `VideoDecoder`,
  which is taken to decode it unasked, and a High Performance Mac neither of whose pictures it takes cannot
  start, with the reason. A Standard Mac's pictures are never greyed for the
  browser's sake: its Adaptive picture is decoded by every page in WebAssembly,
  and the gateway's tiles are images every page decodes, in either view. A `wlshare` target's
  video and its tiles with motion, whose moving regions are H.264, are
  greyed in a browser with no `VideoDecoder`, as the Mac's H.264 is; its
  lossless tiles in a page that cannot compose an RDP host's
  pipeline, whose module decodes them; a browser that takes none of them cannot start the
  target. `/api/targets` says which streams a target can pass, as
  `passthroughs`; on `rdp`, `wlshare` and `ard-high-performance` the picture is
  always one of them, while a Standard Mac's Full quality, which names none, is
  tiles coded here. For the pipeline the picker says the stream is always
  passed, as a note with nothing to choose, and where the browser can neither
  compose it nor play it under H.264 full screen Start is disabled and says why, before the host is dialled: "This browser
  cannot compose the host's graphics pipeline, which this target always passes".
  A `connect` whose session would pass a stream the browser said it cannot take
  is refused (`ConnectError::Beyond`). H.264 full screen and H.264 region are
  greyed for a browser whose `VideoDecoder` cannot decode the host's H.264, with
  "This browser has no VideoDecoder that takes the host's H.264."; a `connect`
  that names one all the same is refused (`ConnectError::NoH264`).
- **The host draws the pipeline high quality or adaptive.** `choices.pipeline` says
  `high-quality`, `adaptive-desktop` or `adaptive-region` (`Pipeline` in
  `src/config.rs`), offered by an `rdp` target with the pipeline on and refused
  elsewhere. The picker's Graphics group shows three: High quality, the
  pipeline's codecs without H.264, which is the default and which the host fits
  to the link by frame rate alone; *H.264 full screen* (beta), the whole desktop
  in H.264 (`AVC_THINCLIENT`) the host rate-controls to the browser's link; and
  *H.264 region* (alpha), H.264 where the desktop moves like video, rate-controlled
  the same, and the pipeline's other codecs elsewhere, sent coarser while the
  page is behind. Full screen's note recommends it on a phone or
  tablet and the region's says it is not recommended there, since nothing is
  composed under full screen and the region composes everything High quality
  does beside a video decoder
  ([Memory in the browser](browser-memory.md)). A page that could not compose
  a pipeline says to start under full screen instead. Both H.264 ways take the
  host's network detection. An adaptive session also says it takes no UDP, which
  has the host act on the detection, and answers at
  the page's pace; a high quality one says nothing of UDP and answers with what the
  gateway's connection measures ([A passed stream and the browser's link](#a-passed-stream-and-the-browsers-link)).
- **The camera and the microphone are offered where the remote can take them.**
  `choices.camera` and `choices.microphone`, each a tick labelled experimental,
  on `rdp`, over MS-RDPECAM and MS-RDPEAI, and on `wlshare`, over its camera and
  microphone extensions, and refused on a plain `vnc` target and on both Apple
  subtypes, which have nowhere to put either. Each tick is the whole of its
  device's choice: the session opens `/ws/camera` or `/ws/mic` as it connects,
  and the browser's camera or microphone opens while an application on the
  remote uses it ([Camera frames](#camera-frames),
  [Microphone frames](#microphone-frames)).
  Neither until somebody ticks it, and `connected` reports what the session was
  started with as `camera` and `microphone`.
- **The second display is placed once.** `choices.placement` says `right`,
  `left`, `top` or `bottom` (`Placement` in `src/config.rs`): where the second
  of two virtual displays sits against the first, so the remote's arrangement
  can match the client's own screens. Offered by an `rdp` target with
  `virtual_displays = 2`, whose host is told each monitor's position; a High
  Performance Mac places its own, on the right, and has no row: it is moved on
  the Mac, in its Displays settings, and the session follows the layout the Mac
  then reports. A `connect` that
  names none has it on the right.
- **Sound is off, Opus or lossless.** `choices.audio` says `off`, `opus` or
  `flac` (`Sound` in `src/config.rs`). On a target that offers it the picker
  shows a Sound tick, and under a ticked one the two formats side by side, Opus
  on the left, which ticking takes, and lossless on the right. Opus is sent at the
  gateway's fixed ceiling, 192 kbit/s, walking below it with the link
  ([Audio frames](#audio-frames)); lossless is FLAC, with no rate
  ([Lossless sound](#lossless-sound)).
  A `connect` that names none takes none.
- **The choice reaches the remote.** A session started without sound asks for
  none: RDP names no sound channel and a `wlshare` target lists no audio
  extension, so the host keeps playing where it did. The session's audio button
  opens and closes the browser's subscription and nothing else, which is why it
  reads Mute and Unmute. Start's click is the gesture a browser needs for an
  audio context, so a session started with sound comes up playing. It comes up
  muted, with Unmute as its click, on a touch client and in Safari, whose audio
  context starts only inside a gesture and so comes back muted from every reload
  as well. A mute or an unmute is the tab's, for its session, and survives a
  reload wherever the browser can play without a click.
- **The browser remembers.** What was chosen under a target is kept in the
  browser's local storage per target, and is how the target opens next time.
  Until then a configured size is the size, no remote's sound plays, and a Mac's
  picture is the first of its two this browser can have. A greyed
  row is not remembered, and a remembered size the target does not offer this
  client is not sent.
- **A session is held to its choices, and to the browser that made them.** The
  slot keeps them beside the selected target (`Selected` in `src/session.rs`).
  `connected` reports them: `resize`, `audio`, `passthrough`, `camera` and
  `microphone`. A reattach resumes the session, or starts it over, with them. No other browser is given
  them: a takeover ends the session and lands on the picker, where that browser
  is offered what it can take and remembers what it chose. The owner coming back
  unable to take the session's passthrough lands there too, behind an `error`
  that says which stream: no engine is rebuilt with other choices.

Login tokens are held in memory with sliding expiry and delivered through an
`HttpOnly`, `SameSite=Strict` cookie. A page's open session socket keeps its
login alive on every heartbeat (`HeldLogin` in `src/auth.rs`), so the expiry
counts from when the last page went away: a WebSocket is checked only at its
handshake, and a session started from a page that outlived its login would
otherwise have its sound, microphone and camera sockets refused. The cookie is marked `Secure` when
`x-forwarded-proto` reports HTTPS. Restarting the gateway invalidates all
logins. A gateway whose login is the proxy's in front of it mints the same
cookie without asking for anything
([The login left to the proxy](#the-login-left-to-the-proxy)).

## Client protocol

`src/protocol.rs` and `frontend/src/protocol.ts` define the client contract.
`GET /api/config` publishes the deployment branding before authentication —
the display name, and whether `GET /api/logo` (equally public) serves an icon
the page then sets as its favicon. There
is no client/server version negotiation: the gateway serves the matching SPA from
the same build, and no second client is supported.

Control and input messages are tagged JSON. Server messages cover picker and
connected state, desktop size, display selection, cursor shape, clipboard,
audio format, and errors. The `connected` message says what the session was
started with — `resize`, `audio`, `passthrough`, `camera` and `microphone` — so
clients expose only the controls the session has.

It also carries two things a client cannot work out and nothing else reveals:
`render`, the resolved picture — `tiles q90`, for wlshare's video
`H.264 q90 · adaptive`, and for its tiles with motion `tiles with motion q90 · 4:2:0` — and `subtype`, the target's `wlshare`, `ard`
or `ard-high-performance` where it has one. The
last is there because `protocol` is not an answer on VNC — a plain server, a
wlshare one and a Mac on either subtype all say `vnc`, and they differ in whether
resize is offered, where the picture and sound come from, whether there is a
display list or a density, and whether the path beneath is the reverse-engineered
one. Both appear on the client's session card, which
`frontend/src/connectionLabel.ts` words, beside the video decoder's configuration
(`mediaLabel.ts`).

`GET /api/targets` carries `subtype` too, beside the options each target offers
(`resize`, `audio`, `passthroughs`, `placement`,
`pipeline`, `standardView`, `camera` and `microphone`), and the sizes it keeps
(`size`, the configured one, and `defaultSize`), so the picker names it one step
earlier — the difference between two Macs in that list is a choice being made,
not something to discover after connecting. The row uses the config spelling
alone (`VNC · ard · 192.0.2.10:5900`); the card, which describes one target and
has the room, spells it out.

### Image batches

Screen updates use little-endian binary frames:

```text
u8 kind = 0x02 | u8 flags | u16 record count | u32 sequence | records

VIDEO    op 0x03: u8 flags | u16 w | u16 h | u32 len | payload[len]
GRAPHICS op 0x04: u32 len | message[len]
STANDARD op 0x05: u16 x | u16 y | u16 w | u16 h | u32 len | body[len]
TILE     op 0x06: u8 format | u16 x | u16 y | u16 w | u16 h | u32 len | image[len]
REGION   op 0x07: u8 stream | u8 flags | u16 x | u16 y | u16 w | u16 h | u32 len | payload[len]
COPY     op 0x08: u16 sx | u16 sy | u16 x | u16 y | u16 w | u16 h
CACHED   op 0x09: u16 slot | u16 x | u16 y
STORE    op 0x0A: u16 slot | u16 x | u16 y
```

One frame carries every record ready at once, so a backlog does not cost one
WebSocket event per record — save that a `GRAPHICS` record ending a frame ends
its batch, since a batch is shown once, and so does the last record of one
FramebufferUpdate of wlshare's tiles. The engine gathers an update's records and
hands them on together, cutting them at a batch's 256 KiB. Handed on as they
were read, they went one or two to a batch on a link that kept up, and every
batch is acknowledged: a picture of many small tiles cost thousands of
acknowledgments a second, megabits a second from the browser. An update cut so
is shown whole: every batch of it but its last has the frame flag `0x01`,
continued, and the paint worker holds a continued batch, acknowledging it at
once, as the rest of its update is behind that acknowledgment, and draws it
with the next batch that is not, or ahead of whatever command comes first.
The canvas is shown whenever the worker's task ends, so an update drawn a
batch at a time was shown part one frame and part the last: a moving picture
of lossless tiles torn along its runs' rows. Receivers reject
unknown operations and truncated records, and reject any other frame flag. A `VIDEO` record's own flags byte
is `0x01` for a keyframe, and for a unit that is one strip of the picture
([in strips](#apples-media-stream-passed-through)) `0x02`, with the strip's
number from the top in `0x0C` and `0x10` on the last strip of its frame —
any other bit is rejected the same way, as is a number or a frame bit without
`0x02`. A session whose picture the gateway codes sends `TILE` records, from the
`tilesStart` that begins its picture: a rectangle of the desktop, a row's run of
64×64 tiles, its `format` `0x02` for a PNG, any other rejected, as are an empty rectangle and one with no image. Each replaces what
the canvas held there and depends on no other
([The tiles](#the-tiles)). A session of wlshare's tiles with motion sends `TILE` records too, all
lossless WebP, `format` `0x06`, and among them `REGION` records: an access unit of one moving region's
stream, H.264 as its `regionFormat` says, its flags `0x01` for a keyframe and any other bit rejected, as are an empty
rectangle and one with no payload. A `regionFormat` (`stream`, `decode`, `engine`)
comes ahead of a stream's first unit and builds its decoder, the unit's decoded
picture is drawn at its rectangle, cut to it, in its turn among the tiles, and a
`regionEnd` (`stream`, `engine`) says the stream is over, its last picture staying
until the tiles after it draw over it. A `regionMark` (`stream`, `x`, `y`, `w`,
`h`, `why`, `engine`), which only a wlshare set to send marks brings, is none of
the picture: the page outlines the rectangle, in framebuffer pixels and inside
the stream's, over its canvas, by its `why`, `moving` or `burst`, until the
stream's next one, its `regionEnd` or a `tilesStart`. A `COPY` record draws at its rectangle,
in its turn, what the canvas holds at `(sx, sy)`, the same size, the canvas drawn
onto itself, so the two may overlap; an empty rectangle is rejected. wlshare
copies from no region while it streams and onto none. A `STORE` record keeps
the 64×64 tile the canvas holds at `(x, y)`, as the records before it left it,
in slot `slot` of the page's cache of 4096 tiles, over whatever the slot held,
and a `CACHED` record draws the tile slot `slot` keeps at `(x, y)` in its turn;
a slot past the cache is rejected, and a draw from a slot nothing was stored
in drops the batch, since the page and wlshare's record of the cache disagree.
The cache outlives a `tilesStart`, and wlshare draws from the slots it stored
before one: an output switched back to, a new size or another dial is drawn
from them. It ends with the attachment, and a repaint, which a page attached
anew or one that missed messages is given, tells wlshare so first. A `tilesStart` ends every region
([wlshare's tiles with motion, passed through](#wlshares-tiles-with-motion-passed-through)). A session's records are `VIDEO` where its picture is a
passed stream. Where its target passes an RDP host's
[graphics pipeline](#rdps-graphics-pipeline-passed-through), a `GRAPHICS` record
is one message of that pipeline as the host sent it, in its bulk compression,
which means something only after every message before it from the
`graphicsStart` that began the pipeline. One of no length is rejected. A session
that passes a Mac's [own picture](#a-standard-macs-own-picture-passed-through)
sends `STANDARD` records instead: one of the Mac's rectangles, where it lies on the
framebuffer and its body as the Mac sent it, its 8×8 tiles, meaning something
only after every record before it from the `standardStart` that began the picture. One of no
length is rejected too.

`sequence` starts at one and increases for the lifetime of one session-socket
attachment. After the paint worker has finished the batch's ordered
parse/decode/draw pass, the client sends `paintAck` with that sequence plus its
worker queue and draw times. `ws.rs` consumes this transport feedback rather than
forwarding it to the remote engine — save a passed graphics pipeline, where a
batch's acknowledgment is its frame's to the host
([RDP's graphics pipeline, passed through](#rdps-graphics-pipeline-passed-through)),
a Mac's passed own picture, where it lets the engine read on from the Mac
([A Standard Mac's own picture, passed through](#a-standard-macs-own-picture-passed-through)),
and the tiles, where it lets the coder take its next round
([Colour and what the link will bear](#colour-and-what-the-link-will-bear)) —
and logs those measurements with the attachment totals. A socket generation travels through the worker so a late
completion from a dead attachment cannot acknowledge a new one. This is the
measurement contract for application-level backpressure, and the gateway acts on
it three times: the paint window in `ws.rs` holds the next batch when too many are
owed or the oldest is owed too long past the link's distance (the lower of the
fastest ping round trip and the fastest acknowledgment the socket has shown: no
acknowledgment comes back sooner, and counted from the sending, a link whose
round trip came near the limit was held to one batch a round trip; the fastest
ever, because pings queue behind the batches and a link kept full would otherwise
widen its own limit), on a `wlshare` target the same measurement —
published through `LinkFeedback` and held into wlshare's fence echoes — moves
wlshare's quality before the window ever parks, and it decides when a batch's
share of `QUEUE_BUDGET` (see
[Colour and what the link will bear](#colour-and-what-the-link-will-bear),
where the queues are sized) goes back to
the engine.
Nothing is dropped in any of them; an access unit's dependency order is untouched.

The window is pacing and must not be a way to wedge a session, so a batch parked
behind a client that stays silent is eventually sent anyway — but only a client
that *holds* what it owes can be called silent. Every ping carries the sequence of
the last batch written before it, the socket is ordered, and a browser echoes a
ping's payload from its network stack, so a pong is proof of receipt up to that
batch. The half-second grace runs from that proof, and a parked wait sends one ping
of its own rather than waiting out a heartbeat interval for it. Until the proof
arrives the silence is the link's, and it is waited out however long it lasts: a
grace timed from when the batch parked sends two batches a second into a link
carrying one every two, and the kernel's send buffer becomes the backlog the window
exists to prevent.

The same distinction settles the budget. A client whose acknowledgments arrive
about as fast as its distance allows — the oldest batch owed or the last round
trip, less the link's distance as the paint window takes it, within 100 ms — gets a
batch's share back at the write, and its flight is the window's to bound: holding
it to receipt instead capped an unthrottled attachment 100 ms away at 22 Mbit/s
that otherwise carried 65. A client that is behind keeps the share with the batch
until its acknowledgment or a pong says it arrived, because there a written batch
has only moved from a queue into the send buffer. Measured with an incompressible
12 Mbit/s of damage, that holds the picture 0.6 s behind at 4 Mbit/s and 4 s at
1 Mbit/s (23 s without), and the link's return to full speed is immediate.

`VIDEO` carries one access unit of the desktop, Annex B: wlshare's H.264, or a
passed High Performance Mac's HEVC or H.264. Its keyframe bit comes from the
stream's own NAL unit types, read here, rather than from the client parsing the
payload. `(w, h)` is the desktop's true size, which a decoded picture may be a
pixel wider or taller than, the page drawing its top-left; a size that differs from the last unit's is a stream that
started over, preceded by a fresh `videoFormat`.

### Audio frames

Remote audio is a session's choice — sound, chosen at the picker on an `rdp` or
a `wlshare` target as Opus or lossless — and always on for `ard-high-performance`, whose sound comes
with its picture; `ard` and a plain `vnc` target carry none. It has a socket of
its own. **Opening `/ws/audio?session=<token>` is the subscription** — there is no
message that turns sound on, and closing the socket is the only way to stop. The
page opens it when a session that carries sound starts unmuted. A touch client
and Safari start muted and open it at Unmute
([What a session is started with](#what-a-session-is-started-with)). From then
on Mute and Unmute close and open it.

The separation is the point. The display socket's bounded queue is four frames
deep; an audio pump waiting behind a video backlog on it would stop draining the
bridge, and what the bridge then drops is wave buffers. A lost wave buffer is a
hole. The dedicated socket has no picture-induced loss path.

The socket is bound to the *claim*, not to an attachment, so it survives a session
socket reconnecting and a target switch: the gateway re-announces the format when it
arms the next engine. It ends when the claim does — a takeover, or a log out — and is
superseded by a newer audio socket on the same claim. Its refusals mirror the session
socket's: 401 before the upgrade without a login, close code 4000 for a token that is
not the current claim, 4001 on eviction.

The gateway answers with `audioFormat` — the codec string, the decoder
configuration, the samples in one packet, and as `passthrough` whether the
packets are the remote's own or coded here, which the session card's Audio row
states — followed by binary frames:

```text
u8 kind = 0x03 | u8 flags | u16 packet count
repeated: u16 packet length | packet bytes
```

A frame is what the pump had when it sent: an RDP host's wave buffer, nine or
ten packets, or a passed stream's units already queued. Those a passed stream
whose rate walks are held, while the walk is at 64 kbit/s or under, until a
frame carries 60 ms of them: a frame costs about 30 bytes of WebSocket and TLS
framing, nothing beside a unit at the ceiling and half again one at the floor
(`BATCH_BELOW_BPS` in `src/audio.rs`).

The one flag is bit 0, a gap, on a frame of no packets. The gateway sends it
when a listener fell behind a passed stream and units the remote had coded were
dropped: the next packet does not follow the last one sent, so the player resets
its decoder, an Opus or AAC-ELD one carrying state from packet to packet. Sound
coded here needs none, since what a slow listener loses there is PCM, before the
encoder.

There is no codec byte in the binary frame; the codec is named once, out of
band, in `audioFormat`. It is Opus encoded here: `codec` is `opus`, `sampleRate`
48 000, `packetFrames` 960 (20 ms), and `head` the `OpusHead`. The rate is
192 kbit/s, past which a stereo stream stops getting better by sound-opus's
measures, walking down to the floor
sound-opus fixes, 24 kbit/s. The one exception is a High Performance Mac's AAC-ELD, passed in
every session on such a target: `codec` `mp4a.40.39`, `packetFrames` 480 (10 ms), `head`
the Mac's AudioSpecificConfig, and each packet one of the Mac's units, with no
encoder and neither the rate nor the walk below reaching it
([Apple's media stream, passed through](#apples-media-stream-passed-through)).

Opus is encoded in `Application::Audio` mode under constrained VBR, set
explicitly by sound-opus's encoder, which `src/opus_stream.rs` drives: the rate is the average the encoder
holds to, silence costs a few bytes a packet and a loud passage a little more
than the number, and the running rate stays close enough to it that the
number is what the link sees. There is no FEC and no DTX — the socket
is TCP, nothing is lost, and the adaptive walk already sheds silence.

Opus always walks its rate with the link. Like AAC-ELD's, the rate is the
highest the sound is sent at, `AUDIO_BITRATE_KBPS` in `src/config.rs`, and the
walk stays below it. The walk is
sound-opus's (`sound_opus::walk::BitrateWalk`), the one crate that codes a
desktop's sound as Opus for this gateway and for wlshare, so nothing adaptive
about sound is this gateway's own: `AudioWalk` (`src/audio.rs`) holds one and
publishes its word through `AudioSignals`. Its signal is lag: the audio socket
writes a WebSocket ping ahead of a batch when none is in flight, the browser
answers it as it reads it, behind everything written before it, and its round
trip over the least any ping took is how long the newest sound waits for the
link. A ping still out is heard as lagging by as long as it has been out, so a
queue growing behind it is heard as it grows. The socket's task reads pongs
while its writer is blocked, which is why the writer is a task of its own
(`audio_outbound` in `src/ws.rs`), and both drive the walk through the
socket's `AudioLink`; the pump tells it how long each send waited on the
socket's two-deep queue, heard as the longer of the two, and what each batch
carried, its packets and bytes, so a clear pong behind quiet sound — a paused
desktop's packets are three bytes at any rate — is no evidence of room at the
rate. Two pings behind among the last four are a behind verdict, a ping
heard overdue and then back counting once, and a ping out 400 ms is one
alone: a Wi-Fi hop that holds everything a moment and lets it go is one ping
late, and the next finds nothing queued. The walk gives a third
up a step, more the longer the lag, and again a second later while the link
stays far behind, down to the floor the crate fixes at 24 kbit/s — where Opus
still codes a stereo stream as stereo and the whole band, so there is no floor
key — and takes rate back after three seconds of clear pongs in steps that
double from a sixteenth of the ceiling, after one second once a step up the
link took with nothing queued behind sound since, held under a rate the link
refused, never past the ceiling. The walk pings no oftener than every 100 ms
unless it is skipping, so a passed stream's 20 ms batches are not each pinged. A lag past 200 ms on a verdict is sound that would be heard that late, and the
walk skips it: every wave buffer is dropped before the encoder, and the socket
pings back to back, until a pong says the queue has drained. The log says
when a skip starts and how long it ran, and each rate a passed stream's
remote is asked for. A lag that does
not drain while nothing is written is another stream's, and the walk measures
over it from then. The change reaches the live encoder through
`OPUS_SET_BITRATE`; packets stay 20 ms and independently decodable, so nothing
is re-announced. While the link is *behind*, wave buffers that are pure silence
are shed before the encoder instead of queued — silence is the one content whose
loss cannot be heard, the client just receives no packets for a while (what a
quiet remote already produces), and the backlog drains by exactly that much.

The RDP engine carries sound over MS-RDPEA (`rdp_client/proto/rdpsnd.rs`).
A session started with sound names the `rdpsnd` and `rdpdr` static channels and
leaves `INFO_NOAUDIOPLAYBACK` out of the Client Info PDU; the host opens
`AUDIO_PLAYBACK_DVC`, negotiates 44.1 kHz 16-bit stereo PCM the moment something
plays, and every Wave2 buffer reaches `AudioBridge` from the client's own thread,
never through the event queue. One started without it sets the flag and names
neither channel, so the host's audio settings are left exactly as they were and the
session has no audio device at all.

Two rules of the Windows host, both measured and neither in the specification, and
each has been rediscovered the hard way more than once:

- **A quiet host negotiates nothing.** Windows sends its format list only once
  something is playing on the remote. Until then the sound channel is open and
  silent, the gateway logs "arming audio, the remote's audio channel is not up
  yet", and the browser's Audio button has nothing to play. A session with no
  sound is not, by that alone, a session with anything wrong; start a sound on the
  remote before deciding the client is broken; `examples/rdp_client_probe.rs` asserts
  the negotiation only under `ZDESK_UAT_AUDIO=1`, which says one is playing.
- **No `rdpdr`, no sound.** A host redirects no audio to a client that named
  `rdpsnd` without also naming the device-redirection channel, even with no device
  to redirect. `rdp_client/proto/rdpdr.rs` is that channel's opening handshake and
  nothing after it, and it exists for this reason alone.

The queue never blocks an engine's read loop. `AudioBridge` retains sixteen remote
wave buffers (about three seconds at the measured Windows cadence) and drops the
oldest when a listener falls behind; no receiver means audio is discarded. Between
the bridge and the socket sits a second, shallower two-buffer FIFO
(`AUDIO_SOCKET_BUFFER`) whose only job is to absorb a socket write in flight.
Losses belong at the bridge, which keeps sound that is still live, rather than in
that FIFO, which would deliver stale audio faithfully.

The client owns its playback schedule. It starts at the current audio playhead
with no added cushion and clamps accumulated lead to 300 ms, trimming the front
of an incoming buffer instead of turning temporary jitter into lasting latency.
A `wlshare` target's Opus has no encoder here to walk: the pump's walk is the
same, fed by the same sends, and each rate it arrives at goes back through the
bridge (`AudioBridge::ask_rate`) to the VNC engine, which names it to wlshare
as a set-bitrate; wlshare's encoder moves at its next packet. The walk starts
from the ceiling with every listener, and so is wlshare told. Silence is not
shed from a passed stream — its packets are a few bytes each already.

The client decodes Opus, the Mac's AAC-ELD and FLAC with WebCodecs and nothing
of its own, so a codec a browser will not take surfaces as a decoder error
naming it rather than as silence.

#### Lossless sound

A session started with its sound lossless is sent it as FLAC,
on the same socket and in the same frames: `audioFormat` says `codec` `flac`, an
empty `head`, the source's own `sampleRate` and a `packetFrames` of twenty
milliseconds of it, and each packet is one FLAC frame. It is a choice at the picker, on an
`rdp` or a `wlshare` target, and not a config key; there is no rate to set or
walk in such a session. A browser
whose decoder does not play FLAC greys it, with the reason, Safari's among
them as of 27.2.

| Target | What the gateway does | `audioFormat` |
|---|---|---|
| `wlshare` | passes wlshare's frames as they came | 48 kHz, 960 frames |
| `rdp` | codes the host's PCM as FLAC | 44.1 kHz, 882 frames |
| `ard-high-performance` | not supported: the Mac's AAC-ELD is passed | |
| any other | not supported: no sound | |

- **wlshare's frames are passed**, as its Opus packets are in a session started
  with Opus: the engine lists the audio encoding without the Opus one beside it,
  which is how wlshare is asked for FLAC. It reads each frame message and
  queues the frame undecoded (`AudioBridge::unit`), between a begin and an end as
  ever, and the audio socket hands the units on (`vnc_audio::PASSED_FLAC`,
  `AudioListener::into_passed`). No decoder is made. Nothing
  here checks a frame but its length, which must fit the socket's 16-bit packet
  length: the browser's decoder is what refuses a bad one.
- **An RDP host's PCM is coded here.** `AudioListener::into_flac` takes the wave
  buffers as they come, at the 44.1 kHz the host sends with no resampler in the
  way, and makes a frame of every 882, each a FLAC stream of its own as
  wlshare's are (`sound-flac`'s encoder). What does not fill a block waits for
  the next buffer, and is dropped with a buffer the queue dropped, so no frame
  joins samples that were never neighbours. The encoder is `sound-flac`'s own,
  in plain Rust, so the host needs no FLAC library installed.
- **The browser decodes it.** Each frame goes to the browser's `AudioDecoder`
  as Opus does, configured with `flac` and a `description` the page writes from
  `audioFormat` (`frontend/src/flacSound.ts`): "fLaC" and a STREAMINFO of the
  announced rate, channels and block, 16 bits a sample, its sizes, length and
  MD5 unknown. What travels is bare frames with no stream header, each numbered
  zero, and a decoder given that header decodes each alone. The decoded samples
  go through the schedule every other stream uses, so the lead clamp and the
  splice fades are unchanged, and a gap starts the decoder again as it does
  Opus's. Whether the browser's decoder plays FLAC is asked once at load, by
  decoding one of the gateway's frames, and not by `isConfigSupported`: Safari
  27 says it takes the configuration and then fails every frame. Chrome and
  Firefox decode the frames exactly. Where the decode fails, the picker greys
  FLAC with the reason, and Opus is that browser's sound.
- **There is no walk.** Music is roughly a megabit a second and silence a few
  bytes a frame. A link that cannot carry it loses whole buffers at the bridge,
  oldest first, as an Opus stream at its floor would; use Opus there.

An **`ard-high-performance`** engine always carries sound, from the Mac's media
stream: AAC-ELD at 48 kHz stereo over SRTP, authenticated and decrypted per
packet, and handed to the bridge unit by unit as it came (`src/aac_eld.rs` says
what it is), for the browser to decode. The picker offers
no choice of it: the Mac refuses the picture without the sound, and mutes its own
output while it streams. See
[The media stream](apple-vnc-889.md#the-media-stream-high-performances-picture-and-sound).

An **`ard`** engine carries no sound: Standard has no measured audio path, so
the target has no audio bridge and offers no sound. Standard mode never
touches the Mac's sound output either, which keeps playing where the Mac sends it
— its speakers, or an AirPlay receiver outside zDesk.

A **`wlshare`** session started with sound has no channel to negotiate either. It
lists wlshare's audio pseudo-encoding, and wlshare announces that it speaks it
with an empty rectangle, at which point the gateway names the format it wants —
48 kHz, 16-bit stereo, little-endian, which is Opus's own rate — and the rate
Opus is to be coded at, and turns the stream on; the sound then
arrives on the RFB connection itself as wlshare coded it, Opus packets or the
FLAC frames of a lossless session, and each goes to the queue and on to the
browser as it came, with no decoder or encoder here. wlshare
announces the extension to every client that lists it, and a `wlshare` target
reaches nothing but a wlshare of the gateway's protocol version, which the
handshake checks; a server that sent pixels and no announcement would give a
desktop and no sound, which is the whole of the failure mode. The extension is wlshare's
own, its control messages borrowed from `rfbproto`'s QEMU Audio extension — see
[`wlshare-audio.md`](wlshare-audio.md).

A quiet remote and one that never negotiates audio are indistinguishable to the
client, so detailed negotiation status remains in the gateway log.

### Camera frames

**Experimental.** The socket rules and message encodings are unit tested like
everything else here — the claim and engine binding, the eviction, the
byte-for-byte control frames — and so is the MS-RDPECAM wire the RDP client
speaks, against the specification's own examples. The wlshare path is exercised
by its container test; RDP has no container host.
`examples/rdp_client_probe.rs` checks against a real host that the camera is
negotiated and its device opened, and its `a_real_host_streams_the_camera` opens
the host's Camera app and carries H.264 frames from a file to it. Like every real-host
probe it runs only when explicitly invoked, and it checks that the host started
the stream and took samples, not the pixels the host displays. The displayed picture is
verified by hand against a Windows host, and a change here needs a hand check.

The browser's camera goes the other way, on a fourth socket, in a session started
with the picker's Camera tick, on an `rdp` or `wlshare` target (refused on a
plain `vnc` target and on both Apple subtypes: neither has anywhere to put a
camera). The tick is remembered at the picker as every choice is, and is the
whole of the choice: **a session started with it opens
`/ws/camera?session=<token>` as it connects**, which plugs the camera into the
remote for the session, and there is no other control. Its refusals add one
code to the family: 401 before the upgrade, 4000 for a stale token, 4001 on
eviction, and **4002** when the running target carries no camera (or no engine is
running at all). Where the audio socket is bound to the claim alone and survives a
target switch, the camera socket is bound to the claim *and the engine*: every
engine end and every claim change closes it, so every session plugs its own.
Closing it — either side — unplugs the virtual device from the remote. One that
closes by itself while the session holds, its heartbeat lost say, is opened again
after a second, doubling up to half a minute while it keeps closing, and plugs
the camera back; the microphone's socket is reopened the same way.

The socket's first message is `cameraFormat`, naming the H.264 the browser's
`VideoEncoder` is configured for (geometry and a rational frame rate); its arrival
is what announces the device to the host. It is sent before any camera is open,
so it is always 640×360 at 15 frames a second, and each frame of whatever the
camera gives is fitted to it, its centre scaled to fill. Binary frames follow, one encoded access
unit each:

```text
u8 kind = 0x04 | u8 flags (bit 0: keyframe) | the Annex B access unit
```

Downstream the gateway relays the host's decisions as `cameraStart` (with the
confirmed format), `cameraStop`, and `cameraKeyframe`; the browser opens its
camera on start and encodes only until stop, restarting at an IDR, and honors a
keyframe request on the next frame. Streaming begins when an application on the
host opens the camera, which is the host's move alone — a plugged camera on an
idle desktop sends nothing, and the browser's camera stays closed. After a stop
the browser keeps its camera open for two seconds before closing it, because an
application settling on a format starts, stops and starts again. A camera that
will not open — permission refused, none present, another application holding it
— leaves the device plugged and is tried again at the next start, and the Info
card's Camera row says why. The browser also says so upstream, as
`cameraUnavailable`, the socket's other text message, for a host that waits on
the picture it asked for (below); a camera that stops giving pictures during a
stream says it the same way.

A Windows 11 host does not send the Stop Streams Request MS-RDPECAM 1.3.5 has it
send when it needs no more samples: when the application lets the camera go, its
Sample Requests end and the stream stays started. The RDP client takes three
seconds without a request, with none owed, as that stop, and the next request as
the start again, and the gateway relays them as `cameraStop` and `cameraStart`.
A host owed a sample asks for nothing more, so after `cameraUnavailable` the
request it waits on counts as none owed: the three seconds run, the request is
answered with a Sample Error Response, and the host's Camera app, measured
2026-10-24, stops the stream and starts it again, which tries this browser's
camera once more while the application is still open.
See [The RDP client](rdp-client.md#camera-ms-rdpecam).

The host also decides whether redirection exists at all, before any client
message: the enumeration channel is created by the server, and a **Windows Server
without the Remote Desktop Session Host role never creates it**. Microsoft's own
client gets no camera against such a host either, so a plugged camera there is an
announcement nobody asks about: the socket stays open and `cameraStart` never
comes. Installing the role on the host is what turns the channel on:

```powershell
Install-WindowsFeature RDS-RD-Server -IncludeAllSubFeature -Restart
```

Windows 11 creates the channel and installs the redirected device as a real
camera, enumerable by every capture application, for exactly as long as the camera
socket holds it plugged.

The gateway never transcodes. The browser encodes Annex B Constrained Baseline H.264
(`frontend/src/cameraSender.ts`) at 640×360 and 15 frames a second — a host without
a GPU was measured taking samples below 30,
and a faster camera only fills the queue until it drops to a keyframe — the host's
own camera stack decodes it, and the
gateway advertises exactly one media type: the announced geometry. There is no
codec key or choice beside the camera tick, and a browser that cannot encode H.264
reports that by name instead of falling back.

The channel is the RDP client's own: `src/rdp_client/proto/rdpecam.rs` speaks
MS-RDPECAM on the session thread, and `src/rdp_camera.rs` adapts it to the
gateway's `CameraBridge` (`src/camera.rs`), which is all the session layer sees.
How the client negotiates the version, announces the device, answers the host's
queries and meters samples against the host's requests is in
[The RDP client](rdp-client.md#camera-ms-rdpecam).

On a `wlshare` target the camera goes to wlshare instead, over its private
camera extension, and wlshare makes it a PipeWire camera on the wlroots desktop.
`src/vnc_camera.rs` asks for the extension beside the density and outputs
requests, holds the browser's plug until wlshare says it takes a camera, and
relays wlshare's start, stop and keyframe as the same bridge signals, so the
socket and the browser behave as they do against RDP. wlshare answers every list
that asks, and until it has, nothing is sent and a plugged camera is not
started, as on a Windows Server without the RDSH role. See
[The browser's camera over VNC with wlshare](wlshare-camera.md).

#### Microphone frames

**Experimental**, under the same testing boundary as the camera. The browser's
microphone goes the other way on the fifth socket, in a session started with the
picker's Microphone tick, on an `rdp` or `wlshare` target; a plain `vnc` target
and both Apple subtypes refuse the choice. A session started with it opens
`/ws/mic?session=<token>` as it connects, which plugs the microphone in, and
there is no other control. It has the camera socket's authentication,
4000/4001/4002 close codes, claim-and-engine binding, and per-session lifetime,
so an engine end, takeover, or ordinary socket close stops the feed and every
session plugs its own.

The remote controls when samples are useful. It sends `micOpen` when an
application starts recording and `micClose` when it stops; the browser opens its
microphone on the open and encodes only until the close, then keeps the
microphone open for two seconds before closing it, as the camera does. A Windows
11 host does close `AUDIO_INPUT`'s recording when the application stops, so the
microphone needs nothing like the camera's idle timer. A microphone that will
not open leaves the device plugged and is tried again at the next open, and the
Info card's Microphone row says why. Inbound binary frames contain one packet:

```text
u8 kind = 0x05 | one Opus packet
```

The browser sends mono Opus in voice mode at 16 kbit/s in 60 ms packets. The
gateway decodes it at 48 kHz, groups it in 20 ms blocks, and resamples it to the
16-bit mono or stereo PCM format the remote requested. Packets arriving while
the remote is not recording are dropped, and a close discards queued and partial
audio so a later recording starts cleanly.

On RDP, a session started with the microphone lets the host open the MS-RDPEAI `AUDIO_INPUT`
dynamic channel. The host speaks first: version, recording formats, then an Open
when an application records. The client offers exactly one of the host's 16-bit
PCM formats, preferring mono and 16 kHz, and cuts the decoded PCM into the
`FramesPerPacket` groups the host named. A full sixteen-buffer queue drops its
oldest audio. `examples/rdp_client_probe.rs` drives this negotiation against a real
host under `ZDESK_UAT_MICROPHONE=1` and feeds a tone while the host's Recording
panel holds the device open. See
[The RDP client](rdp-client.md#microphone-ms-rdpeai).

On a `wlshare` target, `src/vnc_mic.rs` asks for wlshare's microphone
extension, plugs the microphone when the socket attaches and unplugs it when the
socket closes, relays wlshare's start and stop as the bridge's open and close,
and sends the bridge's decoded PCM between them. See
[The browser's microphone over VNC with wlshare](wlshare-microphone.md).

### Display geometry

Client JSON messages cover pointer, wheel, keyboard, clipboard, display
selection, viewport size, refresh, and session control. Pointer
motion is coalesced while the socket has queued bytes; any non-motion input
flushes the latest held position first.

Pointer clients present every remote pixel at 100%, scrolling when the desktop
is larger than the window. The sole presentation-scale exception is a mobile
client, gated by `CAN_PINCH_ZOOM`, which starts
fit-to-width and layers pinch zoom over it. Lack of remote resize support never
permits a pointer client to scale the canvas to fit.

`ClientMsg::Viewport` is the window's CSS size in points, including immediately
after a connect when no remote scale has been announced. `ServerMsg::Resize`
reports framebuffer pixels and the remote density; the browser presents it at
`w / scale` by `h / scale` CSS pixels. The scale is never a fit factor.

A session started with resize has the window drive the remote's size,
continuously and on every engine alike: an engine that has it applies every
`viewport` it is sent — in points, the window's CSS pixels, rendered at the
engine's own density — an engine without it drops them all, and the client sends
them exactly when `connected` said `resize` — on every window change, with no
toggle and no manual button in the session. Standard `ard` does not offer
resize, because it shares physical displays, and a plain `vnc` target does not,
because its server's answer is not known before it is dialled.

A Mac's virtual display is asked for no less than 800×600 points, the smallest
window Apple's own client allows (`vnc_apple::MIN_DISPLAY_POINTS`). The gateway
alone holds that bound; the page reports every window as it is. A size under it
is raised to it side by side where it becomes a size for the Mac: a report of
the session's window, a second display's tab or a tablet's one request where it
arrives, and a client size a session opens at in `TargetConfig::opening_size`.
A window smaller than the display it is given scrolls. A configured `size` that
small fails `check-config`. Behind that, a Mac that sends no picture of a display says so
in its stream, which the gateway reads and tells the page
(`pictureWithheld`, [Apple VNC](apple-vnc-889.md#in-strips)).

The opening size is one rule for every engine that can ask for one
(`TargetConfig::opening_size`). A session that keeps its size opens at it: the
target's `size`, else `DEFAULT_SIZE`, 1440×900 points, or that default on a
target whose configured size a phone declined. The default is sized for what an
unasked-for session costs at 2x: a HiDPI client renders it at twice the points, so
1920×1080 would mean capturing, scaling and encoding 4K every frame, where
1440×900 comes to 2880×1800. An operator who wants the larger desk configures a
`size`. A phone has no screen suitable for laying out a desktop and is never
offered resize.

A session started with resize opens at the size the client asks for, its window or
a tablet's screen in landscape, and the configured size is not used. `connect`
carries it, so it exists before the engine's handshake, and it is the size the
`viewport` after `connected` states too, so RDP is not resized straight after it
opens. A Windows host shrinks a window that does not fit the desktop, also one it
is only passing through, and can leave it that small: opened at 1440×900 and then
grown, `windows-ent-sandbox` left a tall Explorer window shorter than when it
opened at the final size. A window larger than the browser's is still shrunk to
fit it.

A kept size is stated the way each engine states one. RDP connects at it; a Mac
first creates its virtual display at native Screen Sharing's canonical
1920×1080-point, 2x mode and applies the kept size once that layout, and in
High Performance the media stream for it, are up; and
a `wlshare` target asks for it with a single `SetDesktopSize` as soon as the
server declares support — seeded into the same held-request slot a viewport
report uses, so it goes out on the first `ExtendedDesktopSize` rect and no
earlier. A physical output refuses the request and keeps its own size. A plain
`vnc` target and Standard `ard` have no size to state (`TargetConfig::sized`),
and `size` is refused on both at config load.

A kept size opens at the client screen's density whatever names the points, on
RDP and a High Performance Mac alike, which is how Apple's Screen Sharing opens a
virtual display. Mid-session the density follows the screen the window is on
at a kept size as it does following the window, on every engine whose wire can
restate it live: RDP with the graphics pipeline, whose Display Control channel
is open in every session, and a Mac's virtual display. RDP without the pipeline
is the one exception: a layout there is a Deactivation-Reactivation Sequence, so
the channel is not taken and the density stays the one it connected at.
A `wlshare` session at a kept size declares the client's density too, with the
kept size in pixels at it, and declares it again if the screen's density
changes; a physical output refuses the declaration and stays at its own scale.

What is engine-specific is the mechanism:

| Engine | Started with resize |
|---|---|
| Plain VNC | not offered: it is shown at its server's own size |
| wlshare | applies a requested size, and the client's reported display density |
| Apple Standard VNC | not offered: it shares physical displays |
| Apple High Performance VNC | applies dynamic-resolution sizes within its fixed 3840×2160 backing ceiling |
| RDP | applies a requested size, and the client's reported display density |

Every desktop a passed video stream carries is also held under the gateway's
3840-pixel long side by 2400-pixel short side ceiling at the negotiated density.
The opening and layout sizes of an RDP session with the pipeline and the sizes a
`wlshare` target asks for all pass through `video::fit_ceiling`; High
Performance separately keeps its native 3840×2160 backing ceiling. This changes
what the remote is asked to render, not how the browser scales it: a 5K window
receives at most a 3840×2400 desktop at 100%, with the remainder bare. A
configured size already over the ceiling at 1x is rejected during config
parsing; a physical or non-resizable remote may still answer past it because the
gateway cannot ask it for a smaller desktop: a `wlshare` one
[holds the session](#past-the-ceiling) without a picture, and any other stream's
source reaches the ceiling's refusal. An RDP session with `egfx = false` has no
ceiling: its tiles are coded here at any size, it opens at the size it keeps,
whole, and its configured `size` may be any the host opens, up to 8192 a side.

High Performance serializes what the window asks for. A second
`SetDisplayConfiguration` overlapping the first, or a region of the old size
served just after a change shrinks the display, crashes the Mac's agent. The page
debounces window changes for 250 ms; the gateway adds no delay to a viewport
report, retaining only the newest size while a change is outstanding. A density
report, which the page sends at once, waits 400 ms for the viewport report the
same window move brings, so the move makes one change.
Only one change is out at a time, with no timeout short of 30 seconds. It is sent at the
end of an update, just after the automatic-update region is re-armed to one pixel,
and pixel polling holds to that pixel until the answering layout. A layout that
changes nothing, such as the Mac's repeat of its opening one, is not an answer.
From the first report until the answering layout, the gateway sends `resizing`
with `active: true`, and the page covers the desktop with a dimmed, blurred
"Resizing…". A layout adds no quiet interval before the next media offer. A
session opens covered. The display it connects to is the Mac's own, then its
canonical virtual display arrives, and once its media stream is up the
session-ready configuration applies the window's size. While the cover is up the page sends the Mac no input, releasing what was held; the menu stays reachable, and a
browser that reattaches mid-resize is told again. No other engine sends
`resizing`. Once the display's layout has arrived, a session with a media stream says
"Screen not available" in its place until the stream's first picture of the new
display (`screenUnavailable`), and holds input back the same way. The measurements are in
[Resizing a High Performance display](apple-vnc-889.md#resizing-a-high-performance-display-as-measured).

`hostDisplay` reports the density of the screen the client's window is on, beside
the size the client asks for, in the shape `connect` carries. Mid-session only the density is acted on, in every session whatever its
size, except RDP without the graphics pipeline: RDP quantizes it to 1x or 2x at a midpoint (and opens at it, from the
density `connect` names), a High Performance virtual
display re-renders the same points at it, and a `wlshare` target declares it to
the server over wlshare's density extension, which sets its output's scale; the
resulting density travels back as the `scale` on `resize`, and clients present
the framebuffer at `pixels / scale`. On `wlshare` the label follows the server's
reports and is never applied by the gateway itself; see
[Pixel density over VNC with wlshare](wlshare-density.md). Apple Standard on
the Mac's physical displays reconfigures none of them and asks the Mac to scale
what it sends instead. A plain
`vnc` target lists no extension to RFB, so its wire carries no density whatever
server it reaches: it is presented at 1x and takes no density from the client;
see [HiDPI over standard RFB](standard-rfb-hidpi.md).

A client shows the display picker exactly when the target sends it a
`ServerMsg::Displays`, and hides it otherwise. The VNC engine sends one on both
Apple subtypes and on a `wlshare` target: it parses an `AppleDisplayLayout`, or
wlshare's `OutputList`, into a `displays` message and acts on a `selectDisplay`
by asking that remote for that screen. RDP exposes a single framebuffer spanning
every remote screen. On an `rdp` target left at one display it has nothing to
enumerate, and a plain `vnc` target reads its server the same way, so neither
sends the message and the picker stays hidden there. An `rdp` target with
`virtual_displays = 2` (beta) asks the host for two monitors of the session's
size, the second against the edge of the first chosen at the picker, in the
connect-time monitor data and in every monitor layout, and the host spans one
desktop over both. Where each monitor is in it is read from the host's own
graphics reset. The engine shows one monitor's part of it, a column: it
announces the column's size as the desktop, offsets pointer positions into it,
and lists the columns as `Display 1` and `Display 2`. A `selectDisplay` is
answered in the gateway with the list, the size and the column's
`graphicsView`, and the host is asked for nothing. The list follows what the
host laid out, read off the desktop it opened and off each graphics reset's
monitor count, so a host that opens one desktop lists nothing. The pipeline is
passed beside it as over one display: the browser composes a passed pipeline
whole and shows one column of it
([Two displays, one picture](#rdps-graphics-pipeline-passed-through)). Two
displays are never coded here, so `egfx = false` beside them is refused at
load: the bitmap path is one display.

With two columns the list ends with *All Displays* (beta), under the id Apple's
own entry uses: the first column on the canvas and the second in a browser tab of
its own, which the list names as `tab: 2` and the display panel links to as
`/display/2`. It is the choice every engine with two displays starts on, at the
first list that names two and at any later one that names two again unless one
display alone was the picker's last choice, so the link
is there without a choice being made: under the drawer's Display button, as well
as in the display panel and on the Info card. Until the tab is opened it costs
what the first display alone does, and the engine holds a position made on the
canvas to the canvas's display, there being none beside it to drag onto. That page is the same SPA with no menu and no picker; it claims
nothing, since a claim would take the session from the tab holding it, and opens
`/ws/display?display=2` by the login cookie alone. The link opens it under a
window name (`frontend/src/displayTab.ts`), so a second click shows the tab
already open, without loading it again, where a new one would only be told the
display is in use. A tab found by name cannot be opened with `noopener`, so it
starts with a copy of the first tab's `sessionStorage` and a reference to that
tab, and its page drops the token, the choice of sound and the reference as it
loads, before anything reads them. The session lets that
socket in only while the engine's last list names the tab, and hands the engine a
feed for it (`ClientMsg::DisplayShown`): a sink of its own that carries control
messages alone — the second column's size, which part of the picture the session's
page composes it is (`graphicsView`), and the same pointer shape, sent again when
it attaches or asks — since only a passed pipeline lays out two displays, and the
tab is painted from that picture across the browser. Its input arrives wrapped as `ClientMsg::OnDisplay` and is
offset into its column. A pointer position is held to the display it was made
on, except towards the display shown beside it: a browser keeps delivering a held
drag's positions to the page it began on, past that page's window and onto the
next screen, so the page lets a position past that edge through as it is
(`frontend/src/remotePoint.ts`), and the engine offsets it onto the other display
as it offsets any position. A `wlshare` target's two displays are two
connections and no one framebuffer, so its engine offsets nothing: while the
second display's connection is open, each of the two sends every pointer event
as wlshare's pointer message (`0xE8`), the position as the page made it,
signed, and wlshare, which has the outputs' arrangement, holds it on one of
them ([wlshare's outputs](wlshare-outputs.md#two-outputs-at-once)). A window dragged over the edge between the two pages
arrives on the other display, however their windows are arranged: nothing here
asks for full screen. The position is the distance past this page's canvas, so
two full-screen windows, one display each, whose edges meet, place it where it
was dragged to, and anything between the two canvases — a window frame, a gap —
places it short by that much. The pointer
itself is sent by whichever page it is over. On a session that follows the window the tab's window is
the second monitor's size, and the screen that window is on its density: its
viewport and its screen, sent on its own socket, make the next
layout a row of two sizes, top-aligned, each at its own scale factor, and the
second keeps that size and density for as long
as *All Displays* is chosen — a tab reloading does not reset it — and is the
first's again once it is not. Choosing a display, a host that lays out one
monitor, or the engine ending takes the tab away, and the session closes its
socket; a closed tab only ends the feed. The root page is always the first
display, so there is no `/display/1`.

The tab has a menu of its own (`DisplayMenu.tsx`), the session page's button and
drawer (`floatingButton.tsx`) with the display's number on the button, where the
session's shows 1 rather than ☰ while the tab is there. It holds what is the tab's alone: immersive full screen, which
is a window's and which the session page's button reaches only for its own
window, and Disconnect. What the session has one of — sound, clipboard, the display picker, End
session — stays in the menu on the session's page. The clipboard's automatic sync
is the exception, kept in both tabs because only the focused one can reach the
browser's clipboard ([Clipboard](#clipboard)).

The display is one tab's, held and taken as the session is by a claim. A page at
`/display/2` opens its socket as it loads, by the login cookie and naming its tab
(`/ws/display?display=2&tab=…`, a name the page makes for itself and keeps in its
`sessionStorage`; it lets nothing in, and only tells one tab's sockets from
another's). While no socket shows the display, the socket has it. While one does,
a socket naming the same tab replaces it, which is that tab reloading or
reconnecting, and any other is closed with 4003: visiting the link takes nothing,
and the page says the display is in use and offers Take over, as the session's
page does over a session another browser holds. Take over opens the socket with
`takeover=true`, and the socket taken from is closed with 4004; its page says so
and offers Take it back, and does not reconnect by itself, or two tabs would take
the display from each other in turn. The tab's Disconnect closes its socket and
leaves the page offering Connect, and the display is then the next tab's to
open. A page at
`/display/2` whose display is not shown — *All Displays* not chosen, a target
without it, or no session in this browser — says the
display is not available, why, and offers Retry; it does not keep reconnecting.

The tab's socket outlasts the session's page. When that page goes — closed,
reloading, or its socket dropped — an engine that resumes runs on through the
reattach grace ([Session lifecycle](#session-lifecycle)), the tab's picture and
input with it, and ends with the grace, which takes the display away. Nothing a
display's socket carries of its display says any of it, so the session says it
there (`State::tell_tabs_of_page` in `src/session.rs`): `pageAway` on a tab's
display socket, true once no session socket is attached and false once one is
again, and said at once to a tab that attaches meanwhile. A page whose newer socket
replaces its last was never away, and nothing is said. The tab shows it as a
notice at the top of its desktop: that the session's tab is closed or
disconnected, and that the session ends a minute after it went unless it comes
back, which holds for a tab that attaches late in the grace as for one there
from its start. It covers nothing and holds nothing back, unlike the cover over
a remote that has stopped answering ([Liveness](#liveness)): the picture under
it is live, and input lands where it shows. It is up from the tab's socket
attaching, ahead of its display's first size, which a tab opened while the page
is away may wait on. It stands down while the tab shows a video error, whose
banner has the same place. An engine that does not resume, one passing an RDP
host's pipeline, ends as the page goes, and its tab says the display is not
available.

An `ard-high-performance` target with `virtual_displays = 2` (beta) is listed and
shown the same way, from another source. Its `SetDisplayConfiguration` names two
virtual displays, Apple's viewer's "2 Virtual Displays", and the Mac creates the
second to the right of the first and sends each as a video leg of its own in the
one media stream. So the engine cuts no column out of anything: the display on
the canvas is one leg's pictures and the display in the tab the other's, each
passed through a sink of its own, and the leg of a display nobody
is shown is authenticated and dropped at the receiver, neither decoded nor
passed. A `selectDisplay` is answered in the gateway and asks the Mac for nothing
but the keyframe a display coming into view starts at. The
framebuffer the Mac spans over both displays is only the space its rectangles,
which are never shown, and pointer
positions are addressed in: a position made on the
second display is offset by where the layout places it, and held on a display
(`DesktopState::hp_span_point`). Where that is is the Mac's to say: the second
display is created to the right of the first and can be arranged anywhere
against it in the Mac's Displays settings, and each layout places both in the
framebuffer as they then sit. The legs follow the same arrangement, the display
that starts the framebuffer on the first, so the engine reads which display a
leg carries off the layout too (`MediaStream::arrange`). On a session that follows
the window the tab's window sizes the second display, at the density of the
screen it is on, through the same
configuration, which always names both. The sound is the session's, on the first
tab. See [Two virtual displays](apple-vnc-889.md#two-virtual-displays).

Where the list is sent, the checkmark moves only when the remote comes back naming
the screen it is now sending — never on the click. A Standard Mac shown one screen
at a time lists its screens alone, and one on Combined Display sends no list:
the view is the session's, chosen at the picker; see
[`apple-vnc-889.md`](apple-vnc-889.md). wlshare captures one output for a
connection and has no combined view to offer, so its list is the compositor's
outputs; see [Switching outputs over VNC with wlshare](wlshare-outputs.md).

A `wlshare` target whose compositor has exactly two outputs is listed with *All
Displays* (beta) too, and shown the same way from a third source: a second
connection. `virtual_displays = 2` asks wlshare for the second, which wlshare
on sway makes as a headless output; on another compositor the outputs are the
compositor's and the key asks nothing. wlshare
shows a connection one output, so the engine keeps the session's connection on
the first output the list names, asking wlshare for it if the canvas was on the
other, and when the tab's socket arrives connects to wlshare again, with the
same login, as a display beside the first (`Beside` in `src/vnc.rs`). wlshare
gives that connection the other output without taking the desktop from the
first. It runs as a session of its own into the tab's socket: its own
framebuffer and wlshare's picture passed with a walk of its own link, its own
pointer shape, and its own size and density, so on a session that follows the
window the tab's window sizes the second output where it is headless, and a
monitor keeps its mode. The tab's input goes to that connection as it came,
its positions already in its output's pixels, so nothing is offset here. It lists none of the session's extensions: the
sound, the clipboard, the camera and the microphone stay on the first
connection. Choosing one output, a list that is no longer two, or the tab
closing ends the second connection. More than two outputs are switched between
and have no *All Displays*, there being one tab.

`refresh` re-announces the desktop size and requests a full repaint. The session
layer injects it after attaching to an existing engine.

### Clipboard

Every session bridges the clipboard, on all engines; no target key turns it on
or off. The backend
holds the latest remote value and its observed change time:

- plain and wlshare VNC forward and buffer `ServerCutText` or Extended Clipboard
  data;
- both Apple VNC subtypes read and write the Mac's native compressed pasteboard;
  while a fetch is pending, the normal framebuffer cycle finishes its one
  outstanding response and pauses before requesting another, leaving the ordered
  server stream free to deliver the pasteboard reply;
- RDP opens MS-RDPECLIP and carries `CF_UNICODETEXT` alone. Both directions of
  that protocol are lazy — a copy announces *which formats* it can be had in, and
  the bytes cost a second round trip — so the gateway asks the moment the remote's
  format list arrives, which is what makes a remote copy reach the browser
  unprompted as it does on the other two engines. See
  [The clipboard](rdp-client.md#the-clipboard-ms-rdpeclip).

Clients may request the current value after attaching, since they may have
missed earlier pushes. Replies to that explicit request are marked separately
from unsolicited changes. Only unsolicited changes are eligible for automatic
remote-to-local synchronization; an explicit fetch fills the UI until the user
chooses Copy.

Neither clipboard says when it changed, so the automatic sync decides by text
(`frontend/src/clipboardSync.ts`), from what each clipboard holds as far as the
page knows: the remote's last push or the last value sent to it, and the last
value read from this browser's clipboard or written to it. A push equal to what
the remote holds is an echo or a repeat and is not written here. A value read on
focus goes out only when it differs from the browser's last known value, which
is when something was copied here, and the remote does not hold it already. The
Clipboard panel's Send changes only what the remote holds, since it puts nothing
on this browser's clipboard. So the browser's last known value, copied here again,
is held back: the sync cannot tell a fresh copy from the same text still there,
and stale text would overwrite what the remote holds now. That matters once the
remote's clipboard has changed since, as after the browser refused to write a
remote copy, or after a Send from the panel; the panel sends it. A read can wait
on a Paste prompt, so one that began before either clipboard changed, or before
another read that has already been taken, is dropped unrecorded: it may be the
clipboard as it was, and would send old text over new.

Base RFB acknowledges nothing and announces no clipboard, so a plain VNC server
without one looks like one where nothing has been copied. The reply to a fetch
carries `unconfirmed` while such a server has announced no Extended Clipboard
and sent no cut text, and the Clipboard panel says so. Every other engine's
clipboard is negotiated and never reports it.

The panel's Send carries an id, and every engine answers it once with
`clipboardSent`, saying what the remote said of it, so the panel never says the
text arrived where nothing says so:

- **taken** or **refused** where the remote answers: an RDP host's Format List
  Response to the list advertising the text, which it sends as success only once
  its own clipboard holds the formats
  ([The clipboard](rdp-client.md#the-clipboard-ms-rdpeclip)), and wlshare's
  answer to the provide that carried it, success once its compositor holds the
  text as the selection (`wlshare-proto`'s `clipboard`). A send that a newer one
  replaced before the remote answered takes the newer one's answer;
- **unconfirmed** at once where the protocol answers no write: a plain VNC
  server's cut text or Extended Clipboard, and a Mac's pasteboard;
- **refused** at once for text over the ceiling below.

The panel waits for the answer as long as for a fetch's, and says no answer came
when none does.

Transfers are capped at 512 KiB and refused rather than truncated. Browser
clipboard integration is best effort because Safari's permission rules, and an
unfocused tab, may prevent automatic access.

A browser reads and writes its clipboard only for the page that has focus, and
on *All Displays* that is as often the second display's tab as the session's
page. So the tab syncs it too, over its display socket, which carries two things
that are the session's rather than its display's, this and whether the
session's page is away ([Display geometry](#display-geometry)): the browser's clipboard
goes out on it when the tab gains focus, as it does from the session's page,
and every remote copy goes to the tab as well as to the page, and whichever has
focus writes it. A fetch's answer is the Clipboard panel's, and goes to the page alone.

### Liveness

The gateway sends a WebSocket ping every five seconds. Browsers answer at the
protocol layer, independent of application timers. About 60 seconds with nothing
at all from the browser ends the engine; an orderly close starts a fresh 60-second
reattach window. Any frame counts, not a pong alone: a ping queues behind every
batch already written, so on a slow link the pong is the last thing to come back,
while the acknowledgment for each batch that did arrive says the same thing sooner.
On a display socket a ping's payload is the sequence of the last screen batch
written before it, which is what makes its pong a receipt (see
[Image batches](#image-batches)).

That heartbeat is the gateway's, and a page cannot see it: a browser answers a
WebSocket ping below any script. A link that stops, a phone between networks
say, closes no socket for a long while, so the last picture stays on screen
looking alive while every click at it goes nowhere, and then arrives all at once
if the link comes back. So the page asks for itself (`frontend/src/linkWatch.ts`).
While a desktop is up it sends `ping` once a second on the session socket, the
one its input leaves by, and the socket's outbound half answers with a `pong`
naming the newest number it has, ahead of anything queued (`next_ping` in
`src/ws.rs`). Once the oldest ping still unanswered is five seconds old, the page
says over the desktop that the gateway is not responding and attaches no input
listener. It goes on asking, and the cover comes down when a ping is answered
inside the five seconds: the pings of a long wait arrive together once the link
carries anything, and the newest of them is answered in time, while a link that
answers every ping late stays covered. A hidden page asks nothing. Nothing reconnects on this: the socket's own end still does that, and
the gateway's 60 seconds still end the engine.

All remote sockets use `TCP_NODELAY`, a 20-second connect budget, a 30-second
handshake budget, and TCP keepalive. Linux also uses `TCP_USER_TIMEOUT` to bound
unacknowledged writes. These checks prove only that the peer's kernel responds,
and take 25 seconds to end a session whose host has gone. RFB has no application
ping.

A host with a beat of its own, one that says something on a quiet connection at
an interval it keeps, is found silent sooner (`Silence` in `src/engine.rs`):

- An RDP host is asked for its heartbeat in every session whose server takes the
  extended client data: one PDU on the message channel in each interval it sends
  nothing else, stating the interval and how many of them missed should make a
  client warn its user
  ([MS-RDPBCGR sections 1.3.10 and 2.2.16.1](https://github.com/andrewtheguy/ms-rdp-specs/blob/main/MS-RDPBCGR.pdf)).
  The warning is taken at the host's own figures. See
  [the connection sequence](rdp-client.md#the-connection-sequence).
- A Mac on either Apple subtype sends `MiscStatus` 4 once it has sent nothing
  for two seconds, and eight seconds without a word is two of those missed. See
  [Apple RFB 003.889, as measured](apple-vnc-889.md).
- wlshare sends a beat of its own, the private message `0xE7`, once it has sent
  a connection nothing for two seconds, which RFB has no word for and wlshare
  was given for this. Eight seconds without a byte, four of them missed, is a
  wlshare that has stopped (`WLSHARE_SILENCE` in `src/vnc.rs`). The session's
  own connection is the one watched; a second output's reads the beats and
  nothing is made of them. See
  [The beat](https://github.com/andrewtheguy/wlshare/blob/main/docs/architecture.md#the-beat).

The clock runs only while the engine's reader is asking the socket and getting
nothing (`Ear`): a reader waiting for the browser to take what it has read,
with the host's bytes unread in the kernel, is not a silent host. While the
reader is away the clock stands where it was, neither running nor starting
over, and only a read that returns stops it, so work that keeps taking the
reader away, a High Performance Mac's media stream for one, hides no host that
has stopped, and a host already found silent is not taken for back. Past the limit
the engine sends `hostSilent`, the page says over the desktop that the remote is
not responding and holds input back as above, and the host's next byte takes it
back. It ends no session, which the kernel's probes still do, and is said again
to a page that reattaches while it holds. A plain RFB server has no such beat,
wlshare read as one included, so on a plain `vnc` target only the page's own
link is watched. A second
display's tab, whose input leaves on its display socket, is watched for neither.

Browser-facing sockets get `TCP_NODELAY` too — `NodelayListener` in
`src/server.rs` sets it on every accepted connection of the served shape, and
the TUI's shared port sets it on every connection it routes
(`src/worker/manager.rs`). Those sockets feed an ack-gated paint window, and a segment
Nagle holds back is that window stalled for a round trip.

## Engines

### RDP

The protocol is the gateway's own client, `src/rdp_client/`, down to the wire
format: `rdp_client/proto/` encodes and decodes every PDU against [MS-RDPBCGR],
and `rdp_client/` owns one thread per session, a complete framebuffer painted from
those decoders, and an event per damaged rectangle. The engine (`src/rdp.rs`)
coalesces overlapping damage, compares it with a shadow of pixels already sent,
trims it to the changed bounding rectangle, and encodes off the event loop. Input
is mapped from DOM codes to scancodes and queued to the client's thread as
fast-path events.

A scancode is a key's place, and the host makes a character of it with the
session's own keyboard layout, so a key types what that layout puts there, not
what the browser's does. The connection names no layout: a session it creates
takes the layout of the user's account, and one that already exists keeps its
own ([MS-RDPBCGR] 2.2.1.3.2). Typing from a keyboard laid out otherwise than the
remote is the gap, and what it would take is in
[`roadmap.md`](roadmap.md#an-rdp-session-in-the-browsers-keyboard-layout).

The client carries the desktop, the pointer, keyboard, mouse, resize, the
clipboard, sound, and the browser's camera and microphone, and no touch: it does
not ask for MS-RDPEI. What it would take is in
[`roadmap.md`](roadmap.md#touch-on-an-rdp-target-ms-rdpei).

Static virtual channels are asked for by what the session needs: `drdynvc`
with the pipeline on (`egfx` left on), which also carries Display Control, or
for the camera or the microphone; `cliprdr` always; and `rdpsnd` with `rdpdr`
for a session started with sound.

`virtual_displays = 2` (beta) asks the host for two monitors, each the
session's size and the second where the picker placed it, in the connect-time
monitor data and in every layout a resizing
session sends; the host spans one framebuffer over both and the engine shows one
column of it, switched from the display picker without asking the host, or —
on *All Displays* — the second column in a browser tab of its own
([Display geometry](#display-geometry)). The key is shared by every target type
that can create virtual displays: `rdp`; `ard-high-performance`, whose two are a
media stream each rather than columns of one framebuffer; and `wlshare`, which
asks wlshare on sway for that many headless outputs, where on another compositor
the outputs are the compositor's. It is refused
elsewhere, and held to two ([Roadmap](roadmap.md#more-than-two-virtual-displays-on-a-target)).
Under the Graphics Pipeline (MS-RDPEGFX) the server draws through surfaces on a
dynamic channel, marks every frame's end — which is the engine's flush signal, with
the 16 ms coalescer demoted to a 100 ms safety net — and answers a monitor layout
with a graphics reset. The channel is answered and acknowledged here, its bulk
compression unwrapped for the commands' headers, and its messages passed to the
browser as the host sent them in every session, where the page unwraps and
composes them; malformed PDU framing still ends the session. The
compositor the page runs implements ClearCodec and its NSCodec subcodec, RemoteFX
Progressive, planar and uncompressed rectangles, with the copies and caches
between updates, and decodes the H.264 a session started with H.264 region (alpha)
lets the host draw with; a High quality session refuses H.264 in the capability
advertise
([RDP's graphics pipeline, passed through](#rdps-graphics-pipeline-passed-through)).
`egfx = false` is the bitmap path: the
server draws with bitmap updates, damage is flushed on the 16 ms guess because those
carry no frame boundary, and the desktop keeps its opening size — resize is
not offered beside it, because without the pipeline a resize is MS-RDPEDISP's
Deactivation-Reactivation Sequence, which this client leaves out
([Bitmap updates](rdp-client.md#bitmap-updates)).
On either path the pointer travels as its own shape rather than in the framebuffer.

Read [The RDP client, written here](rdp-client.md) for the whole of it: the
connection sequence, the measured channel-flag interoperability, the codec and
damage path, resize and density, the clipboard, and sound.
It also covers camera and microphone redirection.

[MS-RDPBCGR]: https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpbcgr/5073f4ed-1e93-45e1-b039-6e30c385867c

### VNC

The built-in client speaks two dialects, chosen by the target's `subtype`, that
share everything below the handshake — one read loop, one input path, one video
path. Both force the same 32-bit true-color BGRX pixel format rather than
negotiating one, and use the same shadow and tile path as RDP. `src/vnc_encodings.rs`
decodes ZRLE, the zlib a Standard Mac is asked for, and the Raw a server may send
in their place, into the packed RGB888
the shadow and the mirror take, so nothing above it knows which arrived.

**RFB 3.8** is the dialect of a plain target and of a `wlshare` one. The dialect
and the baseline below are what the two share. A `wlshare` target is a subtype
the way `ard-high-performance` is: its picture is the server's own stream passed
through, and its density, display list, sound, camera and microphone come from
extensions only that server speaks, where a plain target has the baseline alone.
The dialect supports None, classic VNC
authentication and RealVNC's RSA-AES security types (5 and 129), plus the
Cursor pseudo-encoding and Cursor With Alpha — the same shape
with its alpha, so a shadow and antialiased edges survive where Cursor's 1-bit
mask cuts them away. Only its Raw form is read, which is what TigerVNC, QEMU and
wlshare send; QEMU's pixels are in its native `B, G, R, A` rather than the
spec's `R, G, B, A`, which a greyscale guest pointer does not show. Plain VNC carries
the password `vnc_password_ref` names for classic `VncAuth`, and `username` and the one
`password_ref` names for RSA-AES —
the account a server such as wayvnc (`enable_auth`) or RealVNC checks — taking
whichever the server offers and the encrypted one when it offers both.
`src/vnc_rsa_aes.rs` is that exchange and the AES-EAX framed transport every byte
of such a session then rides in, exposed to the engine the way Apple's record
layer is: an `AsyncRead` and a per-message sink. The server's RSA key is logged
by fingerprint, not verified.

Apple Standard mode maps X11 modifiers by its own table. Measured on macOS 26,
`Alt_L`/`Alt_R` and `Super_L`/`Super_R` all arrive as Command,
`Meta_L`/`Meta_R` arrive as the corresponding Option key, and `Mode_switch` and
`ISO_Level3_Shift` do nothing. The engine therefore sends a keyboard's Alt codes
as Meta on a Mac (`keymap::apple_keysym`) and leaves Windows keys as Super; which
physical key a browser calls `AltLeft` is settled before that, in the page, which
is the only end that knows what the host keyboard is. The
server also drops pointer and key input during the first seconds of a session;
`tests/ws_probe.py --key` waits eight seconds before injecting for that reason.

A key reaches a VNC server as a keysym, which names a character rather than a
key, and the server finds a key on its own keymap that types it. A plain target
and a Mac are sent the keysym a US keyboard gives the key's DOM `code`. A
`wlshare` target is sent the character the browser's own layout typed, the
`KeyboardEvent.key` every key message carries (`src/vnc_layout.rs`), so a QWERTZ
keyboard's Z types `z` and a Czech one's `ě` types `ě`. Around that character,
AltGr is the layout's level key: its press is withheld and what is typed under it
goes out bare, with Windows' Control, which arrives before it, let go again. A Mac
has no AltGr, so the page reports Option as one (`frontend/src/layoutKey.ts`) and
reports a character typed under it only when it is ASCII: a German Mac types its
`@` with Option-L, while every Option character of a US Mac is non-ASCII, so there
Option stays the Alt of Alt-F. A level key held for a key that is not a character,
or for a click, goes out as the Alt it is. A dead key's press is dropped, the next
key reporting the character the two make. With Control, Alt or Super held, an
ASCII character goes out cased by Shift alone, so Caps Lock does not add Shift to
a shortcut, and any other character, a Cyrillic layout's, as the key's US letter.
The keypad and every key with no character keep the US table. wlshare reaches
the level of its own keymap that types a character, AltGr's included, and binds
one its keymap has no key for to a spare key, so its layout need not be the
browser's.

A plain target and a `wlshare` one advertise two pixel encodings, ZRLE and Raw.
ZRLE is the one asked for: RFC 6143 defines it and every
current server has it. Raw is listed because RFB lets a server send it whatever a
client lists. Everything else is deliberately absent — CopyRect, zlib, Hextile
and RRE, which only a server without ZRLE needs, and Tight, TightPNG, JPEG and
H.264, which are vendor or lossy — so there is one decoder to keep and to test,
and a rectangle in an encoding that was not listed ends the session.

A `wlshare` target also lists wlshare's own encodings after those: its picture,
the video or the tiles, at their head for a desktop within the ceiling, the density and
output-list requests at their tail, and between them the **audio**, camera and
microphone pseudo-encodings where the target asked for them. A plain target lists
none of these. `src/vnc_audio.rs` is the audio wire (`WLSF`): the server announces
support with an empty rectangle of the encoding, the client answers with the
QEMU Audio extension's set-format, wlshare's own set-bitrate and QEMU's enable,
and the server sends QEMU's begin, a run of frames in message `0xE4` — Opus
packets where the client listed `WLOP` beside the encoding, FLAC frames where
it did not — and QEMU's end. A server that never
announces leaves the session silent rather than failing it. See
[`wlshare-audio.md`](wlshare-audio.md).

Plain and `wlshare` targets also advertise **ContinuousUpdates** and **Fence**,
which go
together. A server that supports the first answers the `SetEncodings` carrying it
with an `EndOfContinuousUpdates` message — the only way it is ever announced — and
the client then asks for the whole desktop and stops polling: updates arrive as
the screen changes rather than one per request, which takes a round trip out of
every frame. Non-incremental requests are unaffected and still go where they went,
because a repaint no amount of waiting for damage will produce is exactly what a
reattach and a resize need; a resize also re-sends the
enable, since the region is part of the request. What that removes is this
engine's only pacing, which is what Fence restores: the server sends a marker down
the stream and asks for it back, and the read loop echoes it, at once or, while
the picture is wlshare's passed stream, held for the browser's queue
([wlshare's stream, passed through](#wlshares-stream-passed-through)), so its
congestion control can measure this end. A server offering neither is unaffected —
it says nothing and the polling loop never stops. The Apple subtypes are not
offered either: their encoding lists are measured exact, and adding to one costs
the display layout.

The client advertises DesktopSize and ExtendedDesktopSize on every RFB 3.8
target, so a server can always say its size changed; the session's sizing decides
what asks it to change with `SetDesktopSize`: the size it keeps, once, or the
window on a `wlshare` target started with resize. Their clipboard uses Extended Clipboard when the server
advertises it and falls back to Latin-1 `ServerCutText` otherwise. Both Apple
subtypes negotiate Apple's display metadata and native pasteboard instead, and ask
for ZRLE in their first `SetEncodings`, save Standard, which asks for the Mac's
8×8 tiles or zlib ahead of ZRLE
([A Standard Mac's own picture, passed through](#a-standard-macs-own-picture-passed-through)).

**Apple Standard mode remains fixed-size.** It offers no resize, shares the
Mac's physical displays and never sends a viewport size or `SetDesktopSize`.
Density is handled by the Mac instead: from each `AppleDisplayLayout`, the gateway
reads the displays' native densities and the viewer scale already applied. It sends
`SetServerScaling` so the selected display, or Combined Display over screens of one
density, matches the browser display's density. The answering layout is
authoritative. Its pixels pass through unchanged, and its effective density
(`native density × viewer scale`) is the `Resize.scale`.

Combined Display over screens of *different* densities is the one view no factor can
render. There the gateway asks for 1.0, as Apple's viewer does. For a browser no
denser than any screen, a 1x one, it composes every screen at its points at that
density itself (`src/combined.rs`) and the browser is sent one plain desktop at
it, its positions mapped back to the Mac's pixels in the gateway. For a denser
browser it sends a `ServerMsg::Mosaic` ahead of the `Resize`: each screen's
rectangle in the framebuffer and in points. The paint worker keeps the
framebuffer off screen and draws every screen at its points at the browser's own
density, and the page maps pointer positions back through the same regions
(`frontend/src/mosaic.ts`). These are the only places remote pixels are
rescaled, the gateway's downward alone. See
[A Standard Mac's Combined Display](#a-standard-macs-combined-display) and
[Apple RFB 003.889, as measured](apple-vnc-889.md#combined-display-over-mixed-densities).

**RFB 003.889** is Apple's own protocol revision, and both Apple subtypes speak
it, as Apple's viewer answers every Mac before choosing a mode after ServerInit.
None of it is documented by Apple, so every claim in this section is measurement
or a reading of Apple's binaries rather than specification, holding for the Macs
in [apple-vnc-889.md](apple-vnc-889.md) rather than for the protocol. The
dynamic-resolution path behind a resizing session remains reverse engineered. It
logs in with the macOS account's username and password, by SRP as Apple's viewer
does (security type 33's envelope, or 36) and by Apple's Diffie-Hellman type 30
where the Mac allows no SRP (`src/vnc_apple_srp.rs`): named, the connection shares
that user's screen, where an anonymous one lands at a separate login-window
session. It then differs
from RFB 3.8 in three places and nowhere else: the version banner, the `0x81`
ClientInit byte (the enhanced ServerInit, without the session-select exchange
`0x40` asks for), and a cleartext `SetEncryption` prelude after which every byte in
both directions rides inside an AES-128-CBC record layer keyed by a rekey message
the server delivers, of all places, inside a framebuffer rectangle. Apple's viewer
asks for that layer only under a preference that is off by default; zDesk always
does. `src/vnc_record.rs` is that transport, exposed to the rest of the engine as
an ordinary `AsyncRead` and a per-message sink; `src/vnc_apple.rs` is the message
and payload layer above it. The Mac reads the pointer mask positionally on this
revision, so right and middle swap bits for both subtypes. A press or release goes
in Apple's encrypted input event with the browser's click count, so the Mac never
chains clicks by the double-click interval its agent read when it started (see
[A click carries its count](apple-vnc-889.md#a-click-carries-its-count)).

**High Performance mode is a virtual-display mode.** (So, unofficially, is `ard`
with `virtual_display = true`: everything in this paragraph about the display and
its resizing, with Standard's own picture, no media stream offered and no sound.
Apple's viewer never offers that combination; it was tested on macOS 26 only.)
The gateway sends `SetDisplayConfiguration` (`0x1d`) during setup as native
Screen Sharing does: every requested display starts at 1920×1080 points rendered
at 2x, with native's five-mode descriptor and without dynamic resolution. After
the first layout, and once the Mac has answered the media stream's offer for
those displays, it sends the same descriptor again, dynamic, with mode 0 built
from the size the session keeps, or, in a session started with resize, from the
size the connecting client asks for, its window or a tablet's screen in landscape,
at its screen's density either way; the other four modes remain native's fixed
presets. The dynamic mode sits under the Mac's fixed 3840×2160 backing ceiling.
Its 30 Hz refresh, instead of native's ordinary 60 Hz, is the intentional
exception because the browser is sent 30 frames a second. Once connected, the remote
Mac's physical displays are disabled and all of its windows are placed on that
virtual display. Apple's
official macOS Screen Sharing client can choose up to two virtual displays, and so
can a target: zDesk requests one, or two with `virtual_displays = 2` (beta). Every descriptor after the opening one enables
dynamic resolution, so every fresh session turns it on. In a session started with resize, the window continuously drives the
virtual display through Apple's dynamic-resolution feature: later viewport reports
resend the same full descriptor with the requested mode, and the Mac's answering
display layout sets the actual framebuffer geometry. There is no resize mode or
one-shot button in the session. The Mac supplies that virtual display the way
it does to Apple's viewer: as HEVC over its media stream, offered first for the
opening display and again once each later display has settled, or as H.264 where it is asked for that, and passed to the browser
(`src/vnc_apple_media.rs`). ZRLE rectangles are never the picture: the few the Mac sends before it is asked
for the stream's ports are stepped over unread, and none follow, since from then
the session lists the media stream first, as Apple's viewer does
([RFB while the stream runs](apple-vnc-889.md#rfb-while-the-stream-runs)). A stream the
Mac refuses, that brings no picture or no sound, or that stops ends the session,
as it ends Apple's viewer's. While it runs, polling holds to one pixel, which still brings
cursor shapes and layouts. Apple's resolution-preset control remains
unimplemented.

The wire constraints remain load-bearing: `SetEncodings` must list both
`DisplayInfo` (`0x44d`) and the layout (`0x451`), in any order, or the Mac reports
no layout; and a layout's `u16` length counts the bytes after itself, with a `u16`
display count ahead of the records. The byte layouts and protocol corrections are
in [`apple-vnc-889.md`](apple-vnc-889.md) — read that before touching this path.

Deliberately absent: Apple's own still-image codecs, save Standard's 8×8 tiles. The media stream's sound
leg comes with its picture on `ard-high-performance`; `ard` carries no sound.
The transport's measurements are in
[Apple RFB 003.889](apple-vnc-889.md#the-media-stream-high-performances-picture-and-sound).
The native Apple pasteboard works on every
subtype; 003.889 enables monitoring before the rekey and carries the fetch and
data messages inside its encrypted record layer. See [`roadmap.md`](roadmap.md).

## Clients

### Browser SPA

The React SPA has login, target picker, and remote desktop states. It draws the
gateway's tiles onto a canvas, or decodes a passed stream onto it, or composes an
RDP host's passed graphics pipeline, with the gateway's compositor built to
WebAssembly — applies incoming frames serially, and overlays mouse,
keyboard, touch, clipboard, display, and audio controls.

**It refuses to start without a secure context** (`preflight.ts`, before React
mounts), and that refusal is what lets the rest of the client be simple: nothing
downstream tests for one again or carries a fallback for its absence. The decoders
are not part of the gate. A browser without `VideoDecoder`, or whose decoder
refuses a codec, starts: the picker greys what needs it, with the reason
(`videoCodecs.ts`), and the gateway's tiles, a Standard Mac's Adaptive picture and
an RDP host's pipeline without H.264 are decoded by the page. `navigator.clipboard`, `navigator.keyboard` and WebCodecs itself all
require a secure context; the gateway speaks plain HTTP and has no TLS listener, so
one comes from how the page is reached — loopback (`localhost`, `127.0.0.1`, `[::1]`,
any `.localhost` label), or a TLS-terminating reverse proxy. A LAN address over
plain `http://` is the case this refuses,
by name. Nor is `AudioDecoder`. Safari from 16.4 to 18 has
`VideoDecoder` without it, and a desktop without sound is still the session somebody
came for. Such a browser starts without sound. Its answer (`decodesAudio`) greys
every sound, with the reason: the picker's Sound row, and a High Performance
Mac's AAC-ELD, whose sound comes whatever was chosen. A browser whose decoder
fails a FLAC frame is offered Opus alone (`flacSound.ts`). On such a Mac the
menu's Audio button reads *Audio not supported* and this browser never opens the
audio socket. A browser with `AudioDecoder` that decodes that Mac's AAC-ELD in
neither form (`appleMedia.ts`) is told the same way, at `connected`: the button
reads *AAC-ELD not supported*. What
remains reportable mid-session is a *codec* a decoder refuses, which is a different
sentence and arrives from the decoder itself.

Keyboard delivery depends on the window mode and on which component normally owns a
shortcut. The six browser-reserved Command chords translated for a Windows guest are ⌘W, ⌘T, ⌘N,
⌘L, ⌘O and ⌘R; Super and window-manager shortcuts are a separate class.

| Chromium context | Browser-reserved Command chords | Super and Alt+Tab |
| --- | --- | --- |
| Normal tab | Chrome may consume them before the page receives a `keydown`. | Not delivered to the page. |
| Installed app window (`appWindow.ts`) | The six chords above were delivered as ordinary key events in testing, so `preventDefault` and the translation table can forward them. | Still require Keyboard Lock. |
| Element full screen with an active `navigator.keyboard.lock` | Delivered on the tested Chromium platforms, in both a tab and an app window. | Delivered on those platforms; for example, Super+E can reach the guest. |

This table does not include shortcuts the operating system retains. Alt+F4, for
example, closes the window rather than reaching the page, and holding Escape is
Chromium's escape route from locked full screen.

Keyboard Lock is tied to **element full screen**, entered by
`documentElement.requestFullscreen()`. **Menu → Immersive full screen** requests that
mode and `keyboardLock.ts` then asks Chromium to lock all keys. Chrome's own window
full screen, selected with F11 or the browser menu, only hides the browser frame:
`document.fullscreenElement` remains null and no Keyboard Lock becomes active. A
page cannot promote that browser mode to element full screen, so the client provides
its own button and does not use `(display-mode: fullscreen)` as evidence that keys
are locked.

The Command translation table itself does not change with window mode; the mode
only determines which events reach it. A chord is looked up by the letter the Mac's
layout gives its key, as macOS matches a menu's shortcut, so a German Mac's ⌘Z is
undo, and by the key's place where that is no Latin letter, as a Russian Mac's
Command chords are (`macKeys.ts`). It goes out on the key pressed. *Install page as app…* reparents the live
document instead of reloading it, so `appWindow.ts` latches the transition to an app
window and notifies current listeners. That latch also prevents element full screen's
`display-mode: fullscreen` result from being mistaken for leaving the app window. If
a window-close shortcut is retained by Chrome or the operating system, the session
ends with the window; the client intentionally does not show a leave-site dialog.

A key held on the remote is let go by the page while the page is there to do it. A
page that goes away cannot: its keyups die with its socket, and the page that comes
back holds nothing of its own. So the session layer follows every key and button
it forwards to the engine, and releases whatever is still down when the
attached browser leaves — a detach, an attachment superseded by a reload, a claim
evicting the socket — and before any engine ends. Otherwise a reattach resumed an
engine still holding a Control nobody was pressing. While it is there, the page
hears of a release two ways: the key's `keyup`, or the overlay's `blur`, which sweeps
everything still down. The local system can withhold both for a modifier — a chord it
keeps for itself, such as a window manager's move-window drag or a screenshot
shortcut, swallows the `keyup` without ever taking focus — so `heldModifiers.ts`
follows the physical modifiers and checks them against the modifier state every later
key, mouse and wheel event carries. One the event reports as up is released before
that event is forwarded, through the Command translator like the `keyup` it stands in
for. The translator reads the same flags for itself, because it can hold keys for a
Command the page never saw go down — ⌘-Tab into the window, then ⌘V with Command still
held — and so one `heldModifiers.ts` cannot lapse: any event reporting Command up
ends what the translator held under it, the synthetic Control of a mapped chord
included, without the bare tap a seen release would send. The soft keyboard's
modifiers are outside it: the page holds those, and no event's flags know them.

The canvas is presented at the remote's point size, derived from framebuffer
pixels and remote scale. Desktop clients scroll when necessary. Touch clients
use fit-to-width presentation, pinch zoom, pan, a virtual cursor, and
multi-finger gestures without changing framebuffer coordinates.

A `wheel` message's pixels are points of the remote desktop: a pointer client
sends the browser's deltas, which are that at 100%, and the touch layer sends
two-finger travel through the scale the desktop is shown at, so content follows
the fingers. Each engine spends the distance in what its wire has: RDP as
proportional wheel rotation, an Apple target as the distance itself in
Apple's scroll message, a glide's as a gesture held to the axis it began on and a
wheel's on both axes (see
[A Mac scrolls by a distance](apple-vnc-889.md#a-mac-scrolls-by-a-distance)),
a `wlshare` target as the distance itself, in wlshare's scroll
message (`0xE5`), which the compositor hands its applications as a touchpad's
continuous axis. Plain VNC has only the wheel buttons, a notch an event.

A glide's gesture goes to a Mac inside a trackpad's gesture series, which is what
lets an application go back or forward a page on a sideways swipe; the coasting
after the fingers lift, which Chrome marks as wheel `momentum`, the page sends
as `coast`, which the Mac is sent as momentum after the gesture ends. A Mac also
takes a trackpad's smart zoom, pinch and rotation as its own gestures,
and `remoteOs` says `gestures` for a session that does, to a display's own tab
too: a Mac's on either Apple
subtype. The page reads each from what its browser gives (Chromium's Ctrl-wheel
events, WebKit's `gesture…` events, `frontend/src/macGestures.ts`) and sends any
other session a pinch as the wheel it came as. See
[A trackpad's gestures](apple-vnc-889.md#a-trackpads-gestures).

That is a distance, and a mouse wheel has none: it has notches, which an
application spends as a step of its own. A browser reports them in lines or
pages, or — Chromium and WebKit — in pixels, as the ~100 a notch is worth
locally, which a `wlshare` target sent as a distance scrolled several steps too
far. So the pointer client tells the two apart: a pixel delta whose legacy
`wheelDelta` is whole multiples of 120, and not the three times its pixels a
macOS trackpad reports, is sent in the unit `notch`. On a page pinched in,
Chromium divides the pixels by the pinch and leaves the legacy delta, so the
three times is taken of the pixels as they were before it too, by
`visualViewport.scale`. A page the browser itself has zoomed is
[not planned for](roadmap.md#a-page-the-browser-has-zoomed). A `wlshare` target
is sent `notch`, `line` (three to a notch) and `page` deltas as wheel-button
notches, which wlshare injects as a wheel's discrete axis, and only `pixel`
deltas as the distance. RDP counts a `notch` as one notch of rotation and an
Apple target as the 100 pixels it stood for.

That touch layer is a trackpad, and the only one: no engine carries touch
contacts — the RDP client does not ask for MS-RDPEI and VNC has no touch — so
fingers are never forwarded as a touchscreen's, and the wire has no message for
them. What a touchscreen would take is in
[`roadmap.md`](roadmap.md#touch-on-an-rdp-target-ms-rdpei).

On a Mac host connected to a non-Mac remote, selected Command shortcuts are
translated to Control. A Mac-keyboard toggle disables translation, and the
gateway's `remoteOs` message suppresses it for Mac remotes.

The mirror of that is a keyboard with no Command key of its own. A PC keyboard
reaches a Mac the way the same keyboard plugged into one does — Windows key
Command, Alt keys Option — which leaves Command behind the key a Windows host
guards hardest: it keeps Super+C for itself, beside Super+L and the rest of the
Super chords it reserves, so the chord never becomes a key event the page can
forward and copy cannot be typed at the Mac at all. On a non-Mac host driving a
Mac remote the page therefore sends the left Alt key as the left Command and
both Windows keys as the right, which is RealVNC's default from a PC keyboard,
and leaves the right Alt key as Option
(`frontend/src/altAsCommand.ts`). Held keys follow the code that went out, as
they do for a translated Command chord, so a release lifts the Command rather
than the Alt. The left Option key is what it costs, and the soft keyboard still
carries it: those chords are sent by code and never pass through the
substitution. Neither side of this is a preference.

While the floating menu has something over the desktop — its drawer, the one
modal card that opens from it and leaves the drawer standing, or the clipboard
panel — the desktop is
**view-only**. No input listener is attached at all (`useRemoteDesktop.ts`), which
is what gives the page back the chords the surface would otherwise take: ⌘C and
Ctrl+C among them, so the text on a card can be copied. The automatic clipboard
sync stands down with them, in both directions — a remote copy arriving behind the
card is not mirrored onto the browser's clipboard, and the browser's is not pushed
to the remote — because for as long as the menu is up that clipboard holds what was
copied off this page rather than anything the remote sent. The surface keeps
painting, under a dimmed layer that says which of the two it is doing. Every way
back out hands the keyboard to the surface as it goes, because the key listeners
live there: the ✕, a click on the dimmed layer, the chord that hides the menu, a
drawer button that closed the drawer behind it. The soft keyboard is the one control in this menu that is itself
keyboard input, so a key pressed there takes the drawer down as it sends — the
label never stands over a remote being typed on.

A desktop that has stopped answering is covered the same way, by the page rather
than the menu: on the gateway's `hostSilent`, or when the page's own pings go
unanswered ([Liveness](#liveness)). The picture under it is the last that
arrived and looks alive, which is what a second and a third click at it are
made on, each sent after the one that did nothing. The dimmed layer says which
has stopped, the remote or the gateway, the listeners come off as they do for
view-only, releasing what was held, the menu's own keys send nothing, and input
goes back on when it answers. It is
not dismissed, since there is nothing behind it to get back to, and the menu
stays above it.

The soft keyboard (`SoftKeyboardPanel.tsx`) is pages of keys (`softKeyboard.ts`),
each a DOM code the backend already maps, and one press engine
(`softKeyPress.ts`) that turns fingers into keys for all of them. The engine
listens on the key area, not on the keys: a key is a cell that meets its
neighbours edge to edge, so there is no gap a finger can land in, and where a
finger is comes from a measured table of the cells (`softKeyGeometry.ts`) rather
than from the DOM under it. A letter commits when the finger lifts, after any
slide to a neighbour, and the key under the finger is shown over it as it goes;
Backspace, Delete, the arrows, Space, Tab and the page keys commit on touch and
repeat while held; the scrollable shortcut row commits on a tap that stayed put
and lets a slide scroll. A modifier tapped once wraps the next key and is spent,
tapped again it is off, and under a resting finger it chords the other fingers'
keys; nothing locks. Every such modifier goes down ahead of the key in the order
it was taken and up after it, a repeat tick included, and never reaches the wire
on its own. The Sticky key switches that off and on: on, as it starts, the
modifiers stick; off, each is a key like the rest of its row, so a tap sends it
alone, down then up — Super alone is the Start key — and is drawn dashed. The
PC grid has it in the Caps Lock slot; a phone has it ahead of the shortcut row
on both pages, outside what scrolls, with the ABC page's chords or the Sym
page's F1 to F12 behind it. It is drawn as the switch it is, a green pill with
a lamp lit while they stick, so it is not taken for a key that types. The key area
refuses every browser gesture (`touch-action: none`), so a cancelled touch means
the system took the finger and commits nothing; the shortcut row alone allows
the horizontal pan it scrolls by. A phone — a touch screen whose short side is a
phone's (`tabletGuestSize.ts`) — gets the keyboard docked along the bottom edge in
either orientation, padded above the home indicator, and the canvas insets
above it; every other client, tablets and narrow windows included, gets the
floating PC grid. The keyboard is dismissed whenever the desktop is not what
is on screen — reconnecting, an error, a claim conflict, the picker, the login —
and stays closed when the desktop returns.

Each tab stores its claim token in `sessionStorage`, allowing reconnects to
reclaim the same slot. Busy and evicted states require explicit takeover or
reclaim actions.

### Local multi-instance control plane

`zdesk tui --port <port>` is the native local control plane. It discovers one
instance per immediate subdirectory, creates and edits its serverless
`zdesk.toml`, and starts, stops or
restarts each gateway from its own list. One control plane manages a
directory: it holds `tui.lock` there while it runs, and a second one given the
same directory refuses to start, since a list another changes underneath would
rename or delete what it no longer names. The instances directory belongs on a
local file system, not NFS or another network share: an instance keeps its
meter in SQLite, and its claims and changes in file locks, neither of which
holds there. `zdesk.localhost:<port>` is a landing
page; `<instance>.zdesk.localhost:<port>` is that instance's browser origin.
Enter opens the selected instance's configure screens, which read its
`zdesk.toml` with the worker's own strict check (`worker::check`). A file the
check refuses opens a screen that shows the refusal and hands the file to
`$VISUAL` or `$EDITOR`, and reads it again when the editor exits; nothing on the
screens repairs a file, since nothing there knows what a broken one meant. A
file the check accepts is one list of `[branding]`, `[meter]`, `[hevc_wasm]`,
`[passwords]` and the targets, each with a form, and `E` hands it to the editor
the same way. A target's form starts from its kind (Windows Remote Desktop, the
Mac's Standard and High Performance modes, wlshare, or any VNC server, each a
`protocol` and `subtype`) and shows only the keys that kind takes and, below
them, read-only, what the browser's picker will offer. A row takes typing as
soon as the cursor is on it, and its value is checked with the parse's own
reader as the row is left, refused there rather than at the save. Enter moves
down a row, so it alone walks a new target to the form's last row, which saves,
as Ctrl+S does from any row. Its password ref row names a `[passwords]` entry,
either one another target already names or a new one typed twice; a new or
changed value is encrypted under the keychain's master password in the same
save. The `[passwords]` screen adds one too, before any target names it. `relay` is shown and kept but set only in the file, and `[master]` is
written once, by the vault, with the first password.

Every screen takes the list's keys, so a key learned on one holds on the next:
Enter opens the selected row, Esc goes back a level, `n` adds, `m` renames, `D`
deletes, `K` and `J` move, and `E` opens the screen's file in the editor. A
letter is a key only where nothing is typed, which is why a form saves with
Ctrl+S. Esc never quits: `q` does, from the list, and asks first while an
instance is running, since quitting stops them all. Ctrl+C quits without asking.
Each line typed, a prompt's or a form's, is one line input (`src/worker/line_input.rs`)
whose cursor is the terminal's own, so an input method composes where the text goes.

A save is a `toml_edit` change to the document as read, so only the keys it
touches change and comments stay. The result has to pass the strict check, is
shown as the lines it changes before it is written, and is not written over a
file saved elsewhere since it was read. It applies at the instance's next start,
and `r` on the screens restarts a running instance onto it. That restart is
not held back for a healthy instance or an unchanged file: it stops the
gateway, ending its session. A file the strict check refuses, or one whose
`[meter]` database is a directory or an existing file the meter would not take,
is caught before the instance stops, so it keeps running as it was. The list says
`invalid` for a stopped instance whose config the check refuses. One table,
`src/worker/configure/fields.rs`, names every row, and its test fails when a key
the parse reads is neither a row nor named as left to the file. The TUI's own settings are `tui.toml` in the instances directory, a file
and so never an instance. `E` opens it the same way, first writing it from a
commented template when it is missing, and applies it when the editor exits.
It is parsed strictly, an unknown key refused, and holds two settings. `language`
is the TUI's, and the page's on every origin it serves (see
[Languages](#languages)): with none named the TUI asks for one before its list,
and `L` changes it, written back the way K and J write the order. `order`
lists the instances it names first, the rest by name after them, in the TUI and on the landing page alike. A file that does not
parse keeps the order the TUI already had and says why. K and J move the selected
instance and write the whole list's order back, changing only `order`'s value
(a comment inside the list is not kept) and leaving the rest of the file,
comments included, as it was. A name with no instance just now keeps its place
in it. They follow a link to the file it names and keep its permissions, and
they leave alone a file that
does not parse, and one saved elsewhere since the TUI last read it, which R
reads first.

`m` renames a stopped instance and `D` deletes one, the delete only once the
word `delete` is typed at its prompt, since it takes the directory with
everything in it, passwords and meter included. Neither touches an instance a
worker started by hand is serving, nor lets one claim it during the change:
each takes `instances.lock`, beside the instance directory, checks that no
gateway holds the instance's `gateway.lock`, and holds `instances.lock` until
the directory is renamed or deleted. A worker claims `gateway.lock` only while
holding `instances.lock`, found beside its directory's resolved path so that a
path through a link takes the same one, and so one that asks during the change
waits, then finds no directory at its path. A lock this account cannot open
for writing refuses the claim and the change alike. The lock lives outside the directory because Windows renames or
deletes no directory with a file open in it, and a Unix lock follows the file
rather than its old name. A rename refuses
a name another listed instance has, a running one whose directory went missing
included. It moves the directory and the name in `order`, where it keeps its
place, and changes the instance's origin with it; the login, set for
`zdesk.localhost`, reaches the new origin as it did the old. A delete takes the name out of `order`. Both change `order` the way K and
J do, and a file they may not write leaves the directory changed all the same
and says so.

```text
browser: <instance>.zdesk.localhost:<port>
                    │ Host-routed HTTP and WebSockets
                    ▼
             TUI master process
                    │ <instance>/gateway.sock, or \\.\pipe\zdesk-<random> on Windows
                    ▼
       hidden serve-worker subprocess
```

The master is the only TCP listener, and it takes its port the way `serve` takes
its address: `DEFAULT_PORT` (52380, the one `[server].listen` defaults to —
they are two ways to serve, never two servers) unless `--port` or
`ZDESK_TUI_PORT` overrides it. Both loopbacks are bound through the same
`server::bind_all` a served gateway uses, so the policy is one implementation: a
family this host does not have is a warning, and a port already in use is fatal
on either of them, because a browser picks the family and a master left holding
`[::1]:<port>` would keep routing to its own workers. Nothing asks the kernel
for a port — an ephemeral one is a control plane nobody can be told how to
reach, and `SharedPort::bind` refuses `0` on every path, tests included.

The boundary is whoever can see the TUI's terminal, not the machine, with one
accepted gap set out below (`src/worker/access.rs`). The master generates a six-digit PIN from the system's
random source when it starts and shows it in the TUI's access panel, with the
clock time it expires, ten minutes on, and the minutes left. The panel prints
the PIN as `123-456` in a colour of its own, apart from its label. `P` generates
a new one and starts its time again.

The PIN is entered on whichever origin the browser is at, with no redirect, as
a served gateway's username and password are. Until the browser logs in, the
master answers every origin itself, the landing origin and each instance's. Its
page is the SPA, the one bundle compiled into the binary, served at any path and
isolated as a gateway serves it (`assets::asset`). The master answers that page's
`GET /api/auth/status` with `"login": "pin"` and why no PIN can log anyone in
when none can, and its `GET /api/config` with the default branding. Every other
`/api/*` and `/ws*` is a 401. The page shows its PIN form
(`frontend/src/PinLogin.tsx`) for that status and posts the entry to
`POST /api/auth/pin` as `{"pin": "…"}`, which the master takes on every origin.
It compares the entry in constant time, and on a right one sets the login cookie,
and the page reloads where it is. On the landing origin that is the instances
(`frontend/src/Instances.tsx`), which `GET /api/instances` lists, each running
one as a link to its own origin. On an instance origin it is the worker's page,
at the path the browser asked for. A name with no instance is shown the form
too, so the form does not say which instances exist, and is a 404 once the
browser is in. The PIN post is taken only with its own origin's `Origin`, so a
page elsewhere on the web cannot spend the PIN's tries.

So a browser enters the PIN once, wherever it started, and stays where it was
going. The TUI's `o` opens the instance's own origin. A PIN form in another tab
asks `GET /api/auth/status` again whenever it is shown or focused, and once the
answer says the browser is in, it offers to continue in place of the field.
Otherwise the form shows the answer's reason no PIN can log anyone in, or none,
so it learns that another browser used the PIN, and drops a refusal once `P`
has replaced the PIN it was about. A browser already in that posts the PIN, as
such a tab can before it asks, is answered as in without the entry being
checked, so it never uses up the PIN meant for another browser. On
an instance origin that answer is the worker's, which says the same. A page already open on an
instance origin whose login is gone, as after the TUI restarts, asks
`GET /api/auth/status` when its requests are refused, and the master's answer
has it show the PIN form in place.

The PIN is one-time: it admits one new browser. Once it has, it leaves the access panel, which says
in its place that a browser logged in and when, and every entry is refused until
a new one is generated at the TUI's keyboard, so a PIN read off the screen
after it was entered lets nobody else in. After five wrong entries the PIN is
withdrawn, and a PIN past its ten minutes has expired: each is refused the same
way, and the panel and the PIN form each say which happened. Guessing is then
limited to five tries for each PIN the person at the terminal chooses to
generate. A local process can force a new PIN, but it never gets in. An entry
that is not six digits cannot be the PIN and is not counted.

A right entry is a login: 32 random bytes the master keeps in memory, sent back
as an HttpOnly `SameSite=Lax` cookie named for the master's port,
`zdesk_login_<port>`, so two control planes on one machine keep separate logins.
The PIN guards only new logins. A
login outlives the PIN's use, its expiry, a new PIN and a withdrawal, and every
instance's restarts. Logins are kept in the master's memory only, so quitting
the TUI is the only way to log out. The cookie is set with
`Domain=zdesk.localhost` on whichever origin the PIN was entered, so one login
reaches the landing origin and every instance subdomain. Chromium, Firefox and
Playwright's WebKit send a cookie set so on the landing origin to
`<instance>.zdesk.localhost` and not to another `.localhost` name (checked
2026-10-27). Playwright's WebKit does not send it two labels down, which an
instance name, a single label, never is. Chrome and Safari keep the cookie for
the domain when an instance origin sets it: a PIN entered on an instance origin
logged the browser in on the landing origin and another instance's (checked
2026-10-28). Firefox has not been checked for this. A browser that kept it for
the subdomain alone would ask for the PIN again on each other origin.

The cookie is `Lax` rather than the `Strict` a served gateway's is. WebKit takes
`zdesk.localhost` and `<instance>.zdesk.localhost` for different sites, sending
`Sec-Fetch-Site: cross-site` between them, and keeps a `Strict` cookie off a
navigation between them, as from the landing page's list to an instance.
Chromium and Firefox take them for one site. `Lax` is sent on a
top-level navigation, from another site too, and on nothing else that site
starts. So what it adds is another site opening an instance's page logged in,
in a tab the user sees and the site cannot read. That page does what any opened
page does: it claims a free session slot, and asks before taking over an
attached one. The site's own requests, a `POST` or a socket, are not sent the
cookie.

The master answers only `zdesk.localhost` and its subdomains, and only when the
`Host` header names the master's own port, as a development server's allowed
hosts do. Any other host or port gets a 403 before anything else is read. The
TUI is for the machine it runs on, and this keeps a tunnel or port forward that
reaches the port under its own name from reaching the PIN form or a login.

A cookie is scoped by host and ignores the port, so the master sets its login
only for `zdesk.localhost` and its subdomains. It answers `localhost`,
`127.0.0.1` and `[::1]` at its port with a redirect to `zdesk.localhost`,
keeping the path,
because a login set on a bare loopback name would be sent to every server the
browser reaches by that name, every local development server among them.

What remains, and is accepted, is anything else serving `zdesk.localhost` or one
of its subdomains on another port, a served gateway opened under such a name
among them. `SameSite` does not stop it: the page a
listener on `zdesk.localhost:<other port>` serves is same-site with the master,
so its next request to itself carries the login. Any
site can send the browser there. Another local user who runs such a listener and
gets a link followed therefore takes the login, and can replay it to the master
past the PIN. Such a listener, or a worker, whose responses the master passes
on as they are, can also set a cookie of the same name for the domain: that logs
the browser out, but never in, since a login is one the master made. No browser offers a cookie bound to a port, and a replayed cookie
is indistinguishable from the browser's. A host nobody else can name, drawn per
run, such as `<random>.zdesk.localhost` with each instance under it, would close
the gap at the cost of the TUI's stable addresses, and was not taken. So the PIN
keeps out whoever cannot see the terminal, but not another account on the machine
that sets out to take a login: do not run the TUI on a machine shared with users
who must not reach its desktops.

A browser never holds a worker's token. The master adds it, as the
`zdesk_session` cookie, to each request it forwards. It strips the browser's
`zdesk_login_*` cookies, this master's and any other's, and any `zdesk_session`: on these hosts that can only be stale,
or a served gateway's opened under the same name, since a cookie
ignores the port. The TUI sets no `zdesk_session` of its own, so it does not
log a served gateway's browser out. A browser therefore has two ways in: a
served gateway's username and password, and this PIN.

The master reads only the first request of a connection before handing the
rest to the worker. So it asks the worker to close each connection after one
response, by rewriting the request's `Connection` to `close`. Every request
then reaches the master, which checks its login. A WebSocket
upgrade keeps its `Connection` header: it is one request, and then the socket.
The owner-only instance directories and worker endpoints protect the configs
and the private transport from other OS accounts.

Each hidden worker reads one line from stdin first — the key to its config's
`[passwords]`, or an empty line for a config that names none or only placeholders (see
[Target passwords](#target-passwords)) — binds its private endpoint, prints one
JSON readiness line — `{"endpoint","token"}` — after binding, reads only that
instance's `zdesk.toml`, and stops when its parent's stdin closes (`src/worker.rs`,
`Audience::Worker`). Before any of that it claims the instance: an exclusive
lock on `<instance>/gateway.lock` through std's `File::try_lock`, the same on
every platform and released by the operating system however the worker ends. A
second worker for the same instance — one started by hand, or one a TUI on a
linked directory starts — is refused before it binds, and the TUI asks the same lock
before it spawns, so it can say why. The claim is taken only while holding
`instances.lock` beside the instance directory, the lock a rename or delete
holds (below). A killed worker leaves no lock to clear,
and on Unix its leftover socket is simply replaced. On Unix the endpoint is `<instance>/gateway.sock` at mode
`0600` in a `0700` directory. On Windows it is a named pipe
(`src/worker/transport.rs`): a random `\\.\pipe\zdesk-<random>` per
launch, because pipe names are one machine-wide namespace any user may create
in, created as its first instance so the name printed is one the worker holds,
with a DACL naming only the user and remote clients refused. Several instances
of it wait at once, a listen backlog for the connections a page load opens
together. The instance directories get the equivalent of `0700`: a protected
DACL naming the user and `SYSTEM`, inherited by the configs in them. A worker
runs with a hidden console of its own, so the TUI's Ctrl+C and window close
never reach it directly; closing the window still stops every worker, by ending
the TUI and so their stdin. The master presents the token for a logged-in
browser, as described above. Raw connection proxying preserves both ordinary
HTTP and WebSocket upgrades without another gateway protocol implementation.

The entire substrate is behind the default `tui` Cargo feature:
the module, token authentication, config audience, CLI commands, and their
`check-config --worker` validation mode compile out together. Native packages
retain it. Container artifacts are built separately with
`--no-default-features` and the features the script names, none unless told
otherwise — release CI names `wlshare`; the build script and Dockerfile reject a
binary that exposes any worker CLI surface.

wlshare is the other default feature, `wlshare`: the `subtype = "wlshare"`
target and everything it lists, its private extensions' bytes coming from
`wlshare-proto`, the crate the daemon builds them with, pinned by its
protocol version's `proto-v<N>` tag. A build without it links nothing of wlshare's and refuses a
`wlshare` target at startup; a plain `vnc` target still reads a wlshare
server through the RFB baseline.

There is no separate native client: every instance is the same SPA loaded
by Chrome or Edge from its subdomain. The TUI is process and configuration
control, not another remote-desktop implementation.

## Configuration and testing

A served gateway's configuration is one TOML file with a `[server]` section and
at least one `[[targets]]` section. A managed instance omits `[server]` because
its manager supplies the private endpoint and login secret, and it may have no
targets while it is being edited. Protocol-specific fields are validated at
startup, including mutually exclusive credential fields and unsupported feature
combinations.

A target's `name` is what the picker shows and the TUI lists and edits, so it
holds only characters that are each drawn in a width of their own whatever
stands next to them: printable ASCII, and Chinese, Japanese and Korean with
their punctuation, up to 32 characters. The set is a list of ranges
(`config::check_target_name`), not a property such as "a letter", which takes in
combining marks, invisible fillers and scripts that join their neighbours. So an
emoji is refused, and so is a letter of any other script, an accented Latin one
included. The parse and the TUI's form apply the one check.

A served gateway needs a target to offer and a credential to guard it, and is
told where to listen. `zdesk check-config` applies those rules to a file — or to
text on stdin, which is what an unsaved edit is — without starting anything; a
native build's `--worker` applies the managed-instance rules instead.

Where it listens is one key, `[server].listen`, and the one setting a deployment
can give from outside the file: `--listen`, or `ZDESK_LISTEN` for a container
that has an environment but no argv to edit. An override replaces the address
whole rather than either half of it, so the running address is always the one
somebody wrote in one place.

It takes two forms. `host:port` is the one a browser can reach; every address the
host resolves to is bound, and the IPv6 wildcard `[::]` is bound as two sockets,
`[::]` for IPv6 and `0.0.0.0` beside it, on every platform — rather than as one
dual-stack socket, which on Windows is IPv6 only by default and, made dual-stack,
still binds beside another process's `0.0.0.0` on the same port. `unix:<path>`
binds a socket instead, for a gateway that only ever answers a reverse proxy on
the same machine: the socket is created `0660` so the filesystem decides who may
connect, a leftover from a killed gateway is taken over on the next start, one
that something is still serving refuses the start, and the file is removed when
the gateway stops. No client addresses that form directly — the client reaches its
gateway over one HTTP origin and up to five WebSocket paths, a second display's
tab opening `/ws/display` and the first tab the others, all of which need a host
and a port, so whatever terminates the proxy is what a browser talks to. A TUI's
gateway is that arrangement in one process tree: the worker listens on its
private endpoint — `<instance>/gateway.sock`, or a named pipe on Windows — and
never on TCP, and the thing terminating the proxy is the TUI master, which the
browser reaches over loopback TCP and which forwards each connection to that
endpoint.

A reverse proxy can serve a gateway under a path of a site rather than an origin
of its own, `https://example.com/zdesk/`, with `[server].base_path = "/zdesk"`.
The gateway then answers every route, the page and its sockets under that path
and nothing outside it, so the proxy passes the whole path segment through as it
is rather than stripping it: in Caddy, a `path_regexp ^/zdesk(/|$)` matcher under
`handle`, not `handle_path`, and not `/zdesk*`, which takes `/zdesktop` too, nor
`path`, which ignores case where the gateway does not. The
page is the same bundle: the gateway writes the path into the document's
`<base href>`, which the bundle's relative URLs resolve against, scopes the login
cookie's `Path` to it, and names what its pages keep in the browser by it — the
second display's relay channel and tab, the picker's remembered choices, and a
tab's claim, its name for itself on a display's socket and whether it is muted —
so two gateways on one origin do not cross, and a tab that visits one comes back
to the other still holding its claim there, which resumes its session within
the reattach grace that any page away from its session has.

A path is not a security boundary. The origin is: a script served anywhere else
on it can call the gateway with the login cookie the browser holds, whatever the
cookie's `Path`, and a cookie scoped to `/zdesk` is still sent to a path nested
under it. Serve a gateway under a path only beside what is trusted as much as the
gateway itself, and give it an origin of its own otherwise. A managed instance has
no `[server]` block, and the TUI gives each its own origin.

### The login left to the proxy

A served gateway behind a proxy that already signs its user in, such as
oauth2-proxy in front of Auth0, can leave its login to that proxy rather than
ask for a password of its own as well. `[server].auth_secret_hash` takes the
place of `site_username` and `site_passwd_hash`, which must then be absent: the
proxy adds a fixed secret to every request it sends on, WebSocket handshakes
included, in the `Zdesk-Auth-Secret` header, and the gateway lets in nothing
that does not carry it (`require_secret` in `src/server.rs`). `zdesk password
auth-secret` makes the secret, 32 random bytes, and prints it this once for the
proxy, beside the value for the config: its SHA-256, sealed under `[master]` as
the password's hash is ([Target passwords](#target-passwords)). The gateway
opens the digest at start and compares each request's against it at one length.
Not bcrypt, as the password is: the secret is not guessable at any cost, and it
is checked on every request.

The secret proves that a request came through the proxy, not who signed in.
That is enough because zDesk is for one person ([Direction](#direction)): the
proxy is set to let that one account through, and the gateway trusts it to. The
header is the gateway's own rather than `Authorization`, which a proxy may
already fill with something else, basic auth's credentials or the provider's ID
token. A request carrying it twice is refused rather than either value taken,
since a proxy that appends its header to one a browser sent, rather than
replacing it, is one to fix.

The method stands only with HTTPS in front, as Rails' `force_ssl` holds an
application to it. The gateway speaks HTTP, so it takes the browser's scheme
from the proxy's `X-Forwarded-Proto`, and believes it only on a request that
carries the secret, which is what says the proxy wrote it. Exactly one value,
`https`, lets the request in, and the answer carries
`Strict-Transport-Security` for two years, without `includeSubDomains`, since
the gateway knows nothing of the operator's other hosts. Anything else, no
header included, sends a page load (`GET` or `HEAD`, no upgrade) to the same
address over HTTPS with a 301, and refuses the rest, a WebSocket handshake among
them, with a 403 that says why. A missing or wrong secret is a plain 403 too,
never a 401 with `WWW-Authenticate`, which would have the browser ask for a
password of its own. Only the liveness probe, `/api/health`, is answered without
the secret, since an orchestrator's probe reaches the gateway without the proxy.

The session slot still tells browsers apart by their login cookie: the display
sockets attach by the login the session was claimed under, and a second browser
takes the session over rather than joins it ([Sessions](#sessions)). So the
gateway logs each browser in as a password login would, in the same cookie and
the same in-memory logins, and every guarded route asks for both the secret and
the cookie. `/api/auth/status`, which the page asks first, mints the cookie for
a browser that has none live, while still answering whether the request had
one. So the page asks once more after a no, and never shows a login screen: a
browser that did not keep the cookie is told no again, and the page says it
did not keep it rather than going round between that and a guarded route's 401.
`/api/auth/login` refuses with 403, as a worker's
does. `/api/auth/logout` ends the session as it does after a password login;
the page then goes to `[server].sign_out_url`, the proxy's own sign-out such as
oauth2-proxy's `/oauth2/sign_out`, when the config names one, since otherwise the
proxy's login lets it straight back in. It is a path on the page's origin or an
`https://` address, and is refused without `auth_secret_hash`.

What the HTTPS check does not cover is the hop from the proxy to the gateway,
where the secret travels in plain HTTP and, unlike a token, never expires. The
gateway is for the proxy to reach over loopback, its Unix socket or a private
network such as a pod's, and the secret is made again with `password
auth-secret` if it ever leaks.

### Target passwords

A target names its password (`password_ref`, `vnc_password_ref`) and the
top-level `[passwords]` table holds each one as
`$ZD;1;AES-256-GCM;<base64(nonce ‖ ciphertext ‖ tag)>`, the password alone, so a
value is printed before anyone names it (`src/vault.rs`). The key is Argon2id (64 MiB, 3 passes, 1 lane) of the
account's master password and the file's `[master].salt`; `[master].check`, an HMAC under that
key, tells a wrong master password apart before any value is tried. One master
password opens every config made under it, while each file's salt gives each
its own key. Inline `password` and `vnc_password` are unknown keys.

The web login's password is not among them. A gateway only ever checks it, so
`[server].site_passwd_hash` keeps its bcrypt hash (cost 12), as an htpasswd file
would, sealed the same way under the same key: `$ZD;1;AES-256-GCM;…` of
`$2b$12$…`. The two are independent layers. The key only seals the hash at
rest: the hash is not derived from the key or bound to it, so once opened it checks
a password on its own, exactly as htpasswd's would, and sealing the same hash under
another `[master]` leaves the login as it was. Without the master password nobody
holding the file has the hash to test a guess against; with it, they hold a bcrypt
hash, whose cost every guess still pays. A gateway opens the hash at start and
keeps it, not the password, and checks a login with one bcrypt verify on a
blocking thread.

A hash cannot tell its password's length, so the minimum of 8 characters
(`MIN_PASSWORD_CHARS`, NIST SP 800-63B's) is checked where the password is still
plain: `password hash` refuses a shorter one, and a login attempt shorter than it,
the empty one included, is never right. bcrypt reads 72 bytes, the last its NUL,
so `password hash` refuses a password past 71 bytes rather than cut it, and an
attempt past them is never right.

Guessing online is slowed by one process-wide throttle (`LoginThrottle` in
`src/auth.rs`), not by client address, which behind a proxy is the proxy's and in a
forwarded header is the client's to write. Five failures in a row are free; each
after locks logins out for 1 s, doubling to 60 s, and an attempt during a lockout
is answered 429 with `Retry-After` without being checked. Attempts are checked one
at a time: each waits for its turn on the async side, holding no thread, so only
the bcrypt verify being made takes a blocking thread, and those queued behind a
lockout's start are refused unchecked. A success clears the
count. Someone guessing can keep the one user waiting up to 60 s past their last
guess, which a single-user gateway takes over unlimited guesses.

An empty value is a placeholder, the empty password set up before the real
one is encrypted over it: it decrypts to nothing, so it needs no `[master]`,
and a config whose targets name only placeholders needs no master password to
start.

Reading a file checks only shape: every name a target gives is in
`[passwords]`, every value but a placeholder has the prefix and length of one,
and `[master]` is there to open them. `check-config` therefore needs no master
password, and passes a config whose master password file is missing or holds the
wrong one. `zdesk serve` finds that out before it listens and exits with the
reason, so a deployment that checks a config first still has to wait for the
port to open after the start. The
values are decrypted into the targets once, at start-up, and a target's
`password` and `vnc_password` hold the plaintext from then on, exactly as
before.

Where the master password comes from is each audience's:

- `zdesk serve` reads `[server].master_password_file`, and a config that
  names encrypted passwords without it refuses to start. It never asks at a terminal: a
  service manager and a person must start it the same way. Nor does it read
  the keychain, which is the TUI's alone: a served gateway runs where no
  keychain answers as often as where one does (a container, a headless Linux
  service, Windows over SSH), and one source starts it the same way in all of
  them. The file is a `[server]` key, the one place a served gateway's
  deployment says things, so a container names its secret there rather than
  in the environment, where `docker inspect` and every child process would
  see it.
- `zdesk tui` takes it from the keychain (`src/keychain.rs`: keyring-core
  over the macOS Keychain, Windows Credential Manager, or the Secret Service
  over zbus, so no build needs libdbus), and when the keychain keeps none
  generates one (32 random bytes) and keeps it there, as Chrome's and Slack's
  Safe Storage keys are made: nobody types it, and every instance opens under
  the same one. It reads the keychain once, when it starts and before it takes
  the screen, so a keychain that asks with a system prompt asks then. It never
  asks at its terminal. A keychain that will not answer is reported on the
  status line and as the error of each start that needs it, and is asked again
  then. `ZDESK_KEYCHAIN=mock` puts the TUI on keyring-core's in-memory store
  instead, as `cargo test` always is, for an end-to-end test or a QA run on a
  machine whose keychain would prompt: the master password is generated at
  start and gone at exit, and the account's store is never touched. It then
  derives each instance's key and
  writes it as the worker's first stdin line. A worker holds the key that opens
  its own config and nothing that opens another's, and never reads the keychain
  itself. An instance config has no `[server]` block, so there is no file to
  name, and a config whose `[master]` the keychain's master password does not
  open was made under another account's: the TUI says so. Its passwords are set
  again by removing `[master]` and emptying each value under `[passwords]`
  (`name = ""`), which keeps every name a target's `password_ref` or
  `vnc_password_ref` gives, so the file is still read; each target's password ref row
  then sets a new password, and the first one saved writes a new `[master]`.
- The keychain comes with the `tui` Cargo feature, since only the
  TUI reads it; a container build, which has neither, links no credential
  store.

`zdesk password master show` and `create` print a `[master]` block, and
`zdesk password encrypt` and `hash` print one value under a config's `[master]`, each taking the master
password from the config's `[server].master_password_file`, else asking at the
terminal, and none touches the keychain. Neither writes the config: a served
gateway's config is assembled by whoever deploys it, by hand or from Helm values, and the
output goes wherever that is. The one file written is the master password's own:
`password master create` asks for a new one twice and writes the file the config
names, `0600` on Unix and under the directory's permissions on Windows. It
refuses a file that exists, since some config's values may be encrypted under
it, unless given `--force`, and then writes the new one beside it and renames it
over, so an interrupted run leaves the old one whole. `show` only reads the file,
printing a block under the master password already there. Writing it is
what the shell would otherwise do with `stty -echo` and a `umask`, which a
Windows install has no equivalent of. A local instance's config belongs to the TUI,
whose configure screens write both tables into it through `toml_edit`, keeping
its comments, and replace the file by a rename.

### Branding

`[branding]` is a top-level table rather than `[server]` keys: it names the
deployment rather than the server, and one value with two spellings is one of
them going stale. There is one place to write it and no second spelling. `text`
is the display name; `logo` is the image the gateway serves at `GET /api/logo`
and the page sets as its tab icon.

A `logo` value is either an image-file path or an image `data:` URL. At config
load, the gateway checks the file extension or URL media type against the
supported tab-icon formats and decodes inline data. `check-config` therefore
rejects an unsupported media type or malformed inline image. A path is read on
each request, so replacing that file changes the served logo without restarting
the gateway.

### Languages

zDesk speaks English, Simplified Chinese and Traditional Chinese (`en`, `zh-CN`,
`zh-TW`), the languages of zdesk.dev. Each surface takes its language from a
setting rather than from the machine it runs on, and none of them guesses:

- **A served gateway's page:** `[server].language`, `en` when absent. It is a
  `[server]` key because a managed instance has no `[server]`.
- **The TUI and every page it serves:** `language` in `tui.toml`. This covers
  its landing page, its PIN page and every instance's page, since an instance's
  config has no `[server]` to name one. The TUI asks for it on its first start
  (or whenever `tui.toml` names none), and `L` changes it afterwards. A worker
  is handed the TUI's language on its command line, so an instance picks up a
  change at its next start.
- **The command line's help:** `--lang`, `en` when absent. The English help
  names the flag in Chinese on its first line. The flag changes the help and
  nothing else.

The page reads its language from `GET /api/config` before it draws anything, and
sets the document's `lang` from it. The page and the Rust side keep their own
tables, each holding every key in all three languages:

| Side | Tables | What catches a missing translation |
|---|---|---|
| Page | `frontend/src/i18n/` | the type check |
| Rust | `locales/*.toml` (embedded by `rust-i18n`) | a unit test |

zh-CN and zh-TW are each translated from the English, never one from the other,
since their technical terms differ.

Text a component writes itself is translated. Text that passes through is
not:

- logs;
- the TOML keys and values of a config;
- clap's parse errors;
- the cause under an error from below: an I/O error, a config refusal, a
  failed connection to a host, the detail of a message the gateway sends the
  page.

Each of those is English wherever it shows.

### Throughput meter

#### Scope and configuration

`[meter]` records traffic on the browser-to-gateway hop for the session, display,
audio, camera and microphone WebSockets. `/ws` and every `/ws/display` connection
share the `session` socket category, so its totals include the picture traffic.
It does not measure the separate connection
between an engine and its remote server. `enabled` explicitly controls recording;
the remaining settings are validated even while it is false, so a bad database
path is found before the meter is enabled.

The default database is `meter.sqlite3` in the gateway's state directory. A
relative `database` setting is resolved from that directory: the installed state
directory for an installed `serve` config, the config file's directory with
`--config`, or the instance directory under `zdesk tui`.

#### Collection

Each WebSocket counts text and binary data frames, including their headers but
excluding the WebSocket's own heartbeat pings and pongs. The page's `ping` and
the `pong` that answers it ([Liveness](#liveness)) are text frames, and counted. Bytes are assigned to the target selected
when the frame moves; picker traffic has no target. Once a second the sampler
takes each counter. For an interval of `n` elapsed seconds containing `b` bytes,
the sampled rate is `round(b / n)` bytes per second. If the runtime delays a
sample for five seconds, the same averaged rate is assigned to each of those five
seconds instead of creating one spike.

#### Storage

Every minute closes the current timeframe. A target/socket pair that moved data
gets one SQLite row containing total bytes, the largest sampled rate in each
direction, and the nonzero sampled seconds. A second is stored as an unsigned
LEB128 triple `(offset, sent_per_second, received_per_second)`; omitted seconds
mean zero. Total bytes remain exact even when a very small multi-second sample
rounds to zero and therefore has no stored second.

Closed rows wait in memory for a separate writer. The insert and removal of rows
beyond `max_records` are one transaction, ordered oldest first per target and
socket. The default retention is one week of minute rows. Recording is best
effort: the open timeframe is lost if the process stops, and a failed write is
retried at the next close. Startup refuses a non-SQLite file, a database without
the zDesk application ID, or an unsupported schema version before modifying it.

#### APIs and source selection

Both meter endpoints require login. `/api/config` tells the page whether a meter
database is available. `GET /api/throughput/live` returns the latest sample for
each target and socket. The open Throughput view polls it once per second, with at
most one request outstanding, and retains five minutes in memory. A range ending
at the present and no longer than five minutes uses this live history. Its right
edge follows the gateway clock; a failed poll is a gap, not a zero sample.

`GET /api/throughput?within=<seconds>` reads recorded data ending at the gateway's
current time. `?from=<unix>&to=<unix>` reads a fixed interval; the browser converts
the user's local times to Unix seconds. Mixing the two query forms or specifying
an empty interval is rejected. Fixed intervals always use recorded data, as do
ranges ending now that exceed five minutes.

Recorded responses include the open timeframe and committed or pending closed
rows. For a span of at most one hour, the response includes its nonzero seconds.
Longer spans omit them and use timeframe totals. The page limits either form to
600 plotted points: detailed points average one or more seconds, including quiet
seconds as zero; coarse points average one or more timeframes and treat a missing
row as an idle timeframe. A query that intersects only part of a row uses only
that intersection; without second detail, the row's bytes are distributed evenly
over its timeframe. Detailed reads refresh every ten seconds. Coarse reads refresh
when a timeframe closes.

#### Displayed statistics

Each direction has its own graph and filter by target or socket. Values are stored
in bytes per second and displayed as decimal bits per second.

- **Now** is the most recent live sample.
- A **point** is `bytes in the step / seconds in the step`. Quiet seconds within
  the step are zero and remain in the denominator. A missing live poll is a gap
  (`null`), whereas an idle recorded step is zero.
- **Average** is `bytes moved / active seconds`. With detailed data, active seconds
  are the stored nonzero seconds. Without it, they are the portions of plotted
  steps that contain data. Deliberate idle time therefore does not lower this
  value. The dashed graph line and the tile show the same average.
- **Peak** is the highest aggregate one-second point for live data. For a recorded
  range it is the larger of the highest plotted aggregate point and the largest
  per-second peak stored by any selected target/socket row. Stored row peaks are
  not added to one another, because the database does not retain enough timing
  information to prove that they coincided. The peak is shown in the tile but is
  not drawn as a graph line.
- The vertical scale covers the larger of the highest plotted point and the
  average line. It does not expand to an unplotted peak inside an averaged row.

For example, if a delayed sample observes 500 bytes over five seconds, storage
records five seconds at 100 B/s. If the following two seconds are idle, a single
seven-second graph step is `500 / 7 = 71.4 B/s`; the displayed active-time average
and peak are both 100 B/s. This distinction is why a graph point, average and peak
can legitimately show three different values.

A recorded read snapshots the open and not-yet-written rows before querying
SQLite, then reconciles rows by their closure sequence. A timeframe that closes
or is committed during the query is therefore included once, rather than omitted
or counted from both memory and the database.

Unit tests cover protocol parsing, configuration, authentication, key mapping,
audio, and engine helpers. Tests under `tests/` exercise HTTP/WebSocket session
flow and protocol engines. Containerized dummy servers cover plain VNC and
wlshare; RDP end-to-end probes borrow a real Windows host.
[Development](development.md) says how each is run.

Stable headless browser tests under
[`tests/playwright`](../tests/playwright/README.md) cover deterministic DOM,
control-plane, HTTP, and WebSocket behavior. Rendering races and timing
measurements remain in raw-protocol and container tests.
