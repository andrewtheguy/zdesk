// The page's words in English: the source table the other languages are
// translated from (index.ts). Keys are grouped by where the text is shown. A
// `{name}` is filled by `t`; where English varies by count, the key comes as
// `…_one` and `…_other`.

export const en = {
  // preflight.ts: the page refusing to start without a secure context.
  "boot.insecure.heading": "This gateway needs a secure connection",
  "boot.insecure.why":
    "The remote desktop needs a secure context for its video, audio, clipboard and keyboard.",
  "boot.insecure.ways":
    "Reach it over HTTPS, over an SSH tunnel to localhost, or at http://localhost.",

  // mediaLabel.ts: the Info card's Audio, Camera, Microphone and Video rows.
  "audio.noDecoder":
    "This browser has no WebCodecs AudioDecoder, so it cannot play the remote's sound.",
  "audio.block.decoder": "Audio not supported",
  "audio.block.aacEld": "AAC-ELD not supported",
  "audio.block.aacEldReason":
    "This browser cannot decode the Mac's AAC-ELD sound.",
  "media.khz": "{rate} kHz",
  "media.mono": "mono",
  "media.stereo": "stereo",
  "media.channels": "{count} channels",
  "media.audioStream": "{codec} · {rate} {channels} · {whose}",
  "media.passthrough": "passthrough from the remote",
  "media.encodedByGateway": "encoded by the gateway",
  "info.audio.unsupported": "Not supported by this browser",
  "info.audio.aacEldUnsupported": "AAC-ELD, not supported by this browser",
  "info.audio.none": "None in this session",
  "info.audio.stopped": "Stopped — {error}",
  "info.audio.muted": "Muted",
  "info.audio.waiting": "Waiting for the audio format",
  "info.device.notOffered": "Not offered in this session",
  "info.device.notPlugged": "Not plugged in — {error}",
  "info.device.plugging": "Plugging in",
  "info.device.pluggedBut": "Plugged in, but {error}",
  "info.device.pluggedIdle": "Plugged in; {idle}",
  "info.camera.inUse": "In use by the remote",
  "info.camera.idle":
    "this browser's camera opens when an application on the remote uses it",
  "info.mic.inUse": "Recording on the remote",
  "info.mic.idle":
    "this browser's microphone opens when an application on the remote records",
  "info.waitingForTarget": "Waiting for the target",
  "info.hostPicture.nothing": "Nothing drawn yet",
  "info.hostPicture.lossless": "Lossless ({codecs})",
  "info.hostPicture.h264Chroma": "H.264 at {chroma}",
  "info.hostPicture.lossy":
    "Lossy ({codecs}): the host's image quality policy is not Lossless",
  "info.video.standard":
    "Not in use: the Mac's Adaptive picture is decoded by this page",
  "info.video.oversize":
    "Not in use: the desktop is past what its video stream carries",
  "info.video.waiting": "Waiting for the video format",
  "info.video.composed":
    "Not in use: the host's graphics pipeline is composed by this browser",
  "info.video.regions":
    "Tiles: H.264 regions where the desktop moves ({regions}), still tiles where it is still · passthrough from the remote · decoded by the browser's native decoder",
  "info.video.tiles": "Not in use: the tiles are images this page decodes",
  "info.video.stream": "{decode} · passthrough from the remote · {decoder}",
  "info.video.streamStrips":
    "{decode} · passthrough from the remote in {count} strips · {decoder}",
  "info.video.softwareDecoder": "decoded by this page's WebAssembly decoder",
  "info.video.nativeDecoder": "decoded by the browser's native decoder",
  "info.video.nativeDecoderHalved":
    "decoded by the browser's native decoder, which shows its 4:4:4 colour at 4:2:0",

  // connectionLabel.ts: the Info card's Connection row.
  "connection.ard": "Apple Screen Sharing, Standard mode",
  "connection.ardHighPerformance": "Apple Screen Sharing, High Performance",

  // Login.tsx and PinLogin.tsx: the logins.
  "login.checking": "Checking authentication…",
  "login.username": "Username",
  "login.password": "Password",
  "login.submit": "Log in",
  "login.submitting": "Logging in…",
  "login.invalid": "Invalid credentials",
  "login.tooMany": "Too many failed logins. Try again in a few seconds.",
  "login.tooManyIn_one": "Too many failed logins. Try again in {secs} second.",
  "login.tooManyIn_other":
    "Too many failed logins. Try again in {secs} seconds.",
  "login.failed": "Login failed ({status})",
  "login.unreachable": "Could not reach the server",
  "login.cookieRefused":
    "This browser did not keep the gateway's login cookie, so it cannot be logged in. Check that the proxy in front passes cookies through, and that this site may set them.",
  "pin.loggedIn": "This browser is already logged in.",
  "pin.continue": "Continue",
  "pin.hint":
    "Enter the 6-digit PIN shown in the access panel of the zDesk TUI, as 123-456 or 123456.",
  "pin.label": "PIN",
  "pin.refusal.sixDigits": "A PIN is six digits.",
  "pin.refusal.wrong_one":
    "That is not the PIN. {left} more wrong entry and it is withdrawn.",
  "pin.refusal.wrong_other":
    "That is not the PIN. {left} more wrong entries and it is withdrawn.",
  "pin.refusal.used":
    "The PIN has already logged a browser in. Press P in the zDesk TUI for a new one.",
  "pin.refusal.withdrawn":
    "The PIN was withdrawn after {after} wrong entries. Press P in the zDesk TUI for a new one.",
  "pin.refusal.expired":
    "The PIN has expired. Press P in the zDesk TUI for a new one.",

  // Instances.tsx: the TUI control plane's landing page.
  "instances.heading": "zDesk instances",
  "instances.hint": "Start and stop instances in the zDesk TUI.",
  "instances.noneBefore": "No instances. Press ",
  "instances.noneAfter": " in the TUI to create one.",
  "instances.answered": "the control plane answered {status}",
  "instances.state.stopped": "stopped",
  "instances.state.starting": "starting",
  "instances.state.running": "running",
  "instances.state.exited": "exited",
  "instances.state.failed": "failed",

  // FloatingMenu.tsx: the session's menu, its Info card and its Help.
  "menu.dpi": "{dpi} dpi",
  "menu.remoteSize": "{w}×{h} at {density} ({dpi})",
  "menu.viewOnly.menu": "View only while the menu is open",
  "menu.viewOnly.clipboard": "View only while the clipboard is open",
  "menu.display": "Display",
  "menu.display.title": "Choose which of the remote's displays to view",
  "menu.display.hide": "Hide displays",
  "menu.display.tabTitle": "Show {display} in a browser tab of its own",
  "menu.display.open": "Open {display} ↗",
  "menu.fullscreen": "Full screen",
  "menu.fullscreen.leave": "Leave full screen",
  "menu.fullscreen.immersive": "Immersive full screen",
  "menu.fullscreen.leaveTitle":
    "Return to the window; the browser and this computer take their shortcuts back",
  "menu.fullscreen.immersiveTitle":
    "Fill the screen and let Super, Alt+Tab and the browser's own chords reach the remote. Hold Esc to leave",
  "menu.fullscreen.plainTitle":
    "Fill the screen with the remote desktop. This browser has no Keyboard Lock, so Super, Alt+Tab and the browser's own chords stay with this computer. Esc leaves",
  "menu.window": "Window",
  "menu.window.title":
    "Resize this app window so its content area exactly matches the remote desktop",
  "menu.window.sizeTo": "Size to {w}×{h}",
  "menu.window.waiting": "Waiting for desktop size",
  "menu.audio": "Audio",
  "menu.audio.title": "Play the remote's sound in this browser",
  "menu.audio.mute": "Mute",
  "menu.audio.unmute": "Unmute",
  "menu.macKeyboard": "Mac keyboard",
  "menu.macKeys.on": "Mac key override: on",
  "menu.macKeys.off": "Mac key override: off",
  "menu.macKeys.notApplicable": "Mac key override: n/a",
  "menu.macKeys.macRemoteTitle":
    "This remote is a Mac, so Command chords are sent as Command",
  "menu.macKeys.title":
    "Send ⌘A ⌘C ⌘F ⌘P ⌘S ⌘V ⌘X ⌘Z to the remote as Ctrl chords, and a bare ⌘ as the Windows key. Your browser keeps ⌘W, ⌘T, ⌘N, ⌘L, ⌘O and ⌘R for itself.",
  "menu.clipboard": "Clipboard",
  "menu.clipboard.title": "Read and write the remote's clipboard",
  "menu.clipboard.fetching": "Fetching…",
  "menu.clipboard.hide": "Hide clipboard",
  "menu.info": "Info",
  "menu.info.title":
    "This session's displays, density, render plan and decoders, with the shortcuts and gestures under Help",
  "menu.keyboard": "Soft keyboard",
  "menu.keyboard.hide": "Hide keyboard",
  "menu.endSession": "End session",
  "menu.endSession.title": "Disconnect and return to the target picker",
  "menu.logout": "Log out",
  "menu.close": "Close",
  "menu.backToInfo": "Back to info",
  "info.thisSession": "This session",
  "info.remoteDesktop": "Remote desktop",
  "info.remoteDesktop.waiting": "Waiting for the remote desktop",
  "info.thisBrowser": "This browser",
  "info.thisBrowser.density": "{density} ({dpi})",
  "info.connection": "Connection",
  "info.render": "Render",
  "info.audio": "Audio",
  "info.camera": "Camera",
  "info.microphone": "Microphone",
  "info.videoDecoder": "Video decoder",
  "info.hostPicture": "Host's picture",
  "info.displays": "Displays",
  "info.displays.current": "{display} (Current)",
  "info.displays.onThisPage": "On this page",
  "info.displays.openInTab": "Open in a new tab ↗",
  "help.title": "Help",
  "help.shortcuts": "Shortcuts",
  "help.hideMenu": "Hide or show this menu",
  "help.appWindow": "Give this window every shortcut",
  "help.appWindowHow":
    "Chrome menu → Install page as app. ⌘W, Ctrl+W and ⌘T then reach the remote",
  "help.immersive.everyKey": "Send every key, Super and Alt+Tab included",
  "help.immersive.everyKeyHow":
    "Menu → Immersive full screen. Chrome's own full screen — ⛶ beside the zoom row, or F11 — looks the same and does not do this",
  "help.immersive.fill": "Fill the screen with the remote desktop",
  "help.immersive.fillHow":
    "Menu → Full screen. This browser has no Keyboard Lock, so Super, Alt+Tab and the browser's own chords stay with this computer",
  "help.immersive.leave": "Leave immersive full screen",
  "help.immersive.leaveHow": "Hold Esc, or the same menu button",
  "help.fullscreen.leave": "Leave full screen",
  "help.fullscreen.leaveHow": "Esc, or the same menu button",
  "help.macKeys": "Mac key override",
  "help.macKeys.whileOn": "While on",
  "help.macKeys.chords": "⌘A ⌘C ⌘F ⌘P ⌘S ⌘V ⌘X ⌘Z arrive as Ctrl chords",
  "help.macKeys.whileOff": "While off",
  "help.macKeys.asPressed": "Every key arrives as pressed",
  "help.macKeys.alone": "⌘ on its own",
  "help.macKeys.windowsKey": "Arrives as the Windows key",
  "help.macKeys.kept": "Kept by this browser",
  "help.macKeys.macRemote": "A Mac remote",
  "help.macKeys.notApplicable": "n/a — ⌘ is sent as ⌘",
  "help.altKeys": "Mac remote keys",
  "help.altKeys.leftAlt": "Left Alt",
  "help.altKeys.leftAltEffect": "Arrives as ⌘, so Alt+C copies",
  "help.altKeys.windowsKey": "Windows key",
  "help.altKeys.windowsKeyEffect": "Arrives as ⌘",
  "help.altKeys.rightAlt": "Right Alt",
  "help.altKeys.rightAltEffect": "Arrives as ⌥",
  "help.altKeys.leftOption": "Left ⌥",
  "help.altKeys.leftOptionEffect": "Not on this keyboard — use the right Alt",
  "help.gestures": "Touch gestures",
  "help.gesture.tap": "Tap",
  "help.gesture.tapAction": "Left-click",
  "help.gesture.doubleTapHold": "Double-tap and hold",
  "help.gesture.doubleTapHoldAction": "Grab, then drag",
  "help.gesture.drag": "One-finger drag",
  "help.gesture.dragAction": "Move cursor + pan",
  "help.gesture.twoFingerTap": "Two-finger tap",
  "help.gesture.twoFingerTapAction": "Right-click",
  "help.gesture.pinch": "Two-finger pinch",
  "help.gesture.pinchAction": "Zoom",
  "help.gesture.swipe": "Two-finger swipe",
  "help.gesture.swipeAction": "Scroll",

  // DisplayMenu.tsx and DisplayPanel.tsx: a display's tab and the display picker.
  "display.label.virtual": "Virtual display",
  "display.label.all": "All Displays",
  "display.detail.tabs": "One browser tab each",
  "display.detail.size": "{width}×{height}",
  "display.detail.scaled": "{width}×{height} at {scale}x",
  "display.numbered": "Display {display}",
  "display.disconnect": "Disconnect",
  "display.disconnect.title": "Stop showing this display in this tab",
  "display.picker.close": "Close display picker",
  "display.picker.openInTab": "Open {display} in a new tab ↗",

  // targetChoices.ts: what a session is started with, under its target at the picker.
  "choice.rdpGraphics": "Always passed through",
  "choice.rdpGraphics.note":
    "egfx is on for this target, so every session passes the host's graphics pipeline through: composed by this browser, or under H.264 full screen played as video.",
  "choice.rdpGraphics.blocked":
    "This browser can neither compose the host's graphics pipeline, which this target always passes, nor play its H.264 full screen: composing needs WebGL 2 and a cross-origin isolated page, and full screen a VideoDecoder that takes the host's H.264. Use a browser that can, or a target with egfx disabled.",
  "choice.noComposing":
    "This browser cannot compose the host's graphics pipeline: that needs WebGL 2 and a cross-origin isolated page.",
  "choice.noLossless":
    "This page cannot decode wlshare's lossless tiles: that needs WebGL 2 and a cross-origin isolated page.",
  "choice.noWlsharePicture":
    "This browser decodes none of wlshare's pictures: its H.264 video, at 4:2:0 or at 4:4:4, its lossless tiles, which need WebGL 2 and a cross-origin isolated page, or the H.264 of its tiles with motion. Use a browser that does, or a plain vnc target for the same server, which is sent tiles.",
  "choice.noApplePicture":
    "This browser decodes neither of the Mac's pictures, its HEVC or its H.264, which are all this target sends. Use a browser that does, or the Mac's Screen Sharing Standard.",
  "choice.noHevc.page":
    "This browser does not decode the Mac's HEVC, and this page cannot decode it itself: that needs WebCodecs, WebGL 2 with Display P3, WebAssembly SIMD and a cross-origin isolated page.",
  "choice.noHevc.gateway":
    "This browser does not decode the Mac's HEVC, and this gateway serves no decoder for this page to decode it with.",
  "choice.appleMedia": "HEVC, passed through",
  "choice.appleMedia.note":
    "The Mac's own picture in 4:4:4. Recommended, for the best quality. Safari may show its colour halved, as 4:2:0, which Chrome and Edge on a desktop keep whole where they decode this HEVC.",
  "choice.appleH264": "H.264 (beta), passed through",
  "choice.appleH264.note":
    "The Mac's own picture in 4:2:0, in the browser's own decoder. For compatibility.",
  "choice.appleH264.none":
    "This browser has no video decoder for the Mac's H.264.",
  "choice.appleAdaptive": "Apple's Adaptive, passed through",
  "choice.appleAdaptive.note":
    "The Mac's own Adaptive quality, as Apple's viewer has it: a coarse pass and its refinement, the same on any link, where a slower link gets fewer updates. Decoded by this page, and never lossless.",
  "choice.wlshareVideo": "Video",
  "choice.wlshareVideo.note":
    "wlshare's H.264 of the whole desktop, fitted to this browser's link: a slower link gets a coarser picture, then fewer frames, and the picture is refined once the desktop stops. Light on the host's processor, and coded by its hardware encoder where it has one, but text can be less crisp. For any link; never lossless.",
  "choice.wlshareVideo.none":
    "This browser has no video decoder for the H.264 of wlshare's video.",
  "choice.wlshare444": "Video 4:4:4 (alpha)",
  "choice.wlshare444.note":
    "wlshare's video at 4:4:4, a colour sample for every pixel, fitted to this browser's link as the video is: a slower link gets a coarser picture, then fewer frames, and the picture is refined once the desktop stops. Crisper text than the video. Where wlshare's encoding agent runs on a Mac and this browser decodes HEVC at 4:4:4, natively or in this page, it is one HEVC stream from the Mac's hardware, decoded by one decoder; a browser whose decoder halves HEVC's colour, as Safari's may, gets the H.264 instead. Otherwise it is three H.264 streams, one for each of the picture's planes, by the host's hardware H.264 encoder where it has one and libx264 otherwise, only the luma's sent where only black and white change, decoded by three of this browser's video decoders and put together with WebGL 2. Never lossless.",
  "choice.wlshare444.none":
    "This browser cannot show wlshare's video at 4:4:4: that needs a video decoder for its H.264, and WebGL 2.",
  "choice.wlshareMotion": "Settles to lossless",
  "choice.wlshareMotion.note":
    "wlshare's own tiles: lossless WebP where the desktop is still, H.264 only where it moves (by the host's hardware encoder where it has one and libx264 otherwise), lossless again once it stops. A picture that ends lossless, for several times the video's bytes: Wi-Fi or better is recommended, and it is not recommended on a phone or tablet.",
  "choice.wlshareMotion.none":
    "This browser has no video decoder for the H.264 of wlshare's moving regions.",
  "choice.wlshareLossless": "Fully lossless (experimental)",
  "choice.wlshareLossless.note":
    "wlshare's tiles, every tile exact, still or moving, with no video: what is still in RDP's planar codec, as a Windows host draws under its Lossless policy, and what moves coded by a median predictor, a slower link getting fewer frames. Many times the video's bytes: a wired connection is recommended, and it is not recommended on a phone or tablet. Decoded by this page, with no video decoder.",
  "choice.kind.adaptive": "Adaptive",
  "choice.kind.adaptive.note":
    "Fitted to this browser's link, a slower link getting a coarser picture and then fewer frames: wlshare's video, at 4:2:0 or at 4:4:4. Never lossless.",
  "choice.kind.lossless": "Lossless (requires high bandwidth)",
  "choice.kind.lossless.note":
    "Exact once the desktop is still, or throughout, for many times the adaptive pictures' bytes. Wi-Fi or better is recommended for the picture that settles to lossless, and a wired connection for the fully lossless one; not recommended on a phone or tablet.",
  "choice.noteSeparator": " ",
  "choice.appleFull": "Full quality, lossless (beta)",
  "choice.appleFull.note":
    "The Mac's lossless Full quality, sent to this browser as lossless PNG tiles: every change exact at once, a slower link getting fewer updates. Many times the Adaptive picture's bytes: not recommended on a low-bandwidth link or a mobile device, nor for high motion, such as video, where large areas of the screen change often. Resumes when this browser comes back.",
  "choice.gatewayTiles": "Lossless tiles",
  "choice.gatewayTiles.note":
    "The gateway sends this desktop as lossless PNG tiles: every change exact at once, a slower link getting fewer updates. Not recommended on a low-bandwidth link or a mobile device, nor for high motion, such as video, where large areas of the screen change often.",
  "choice.size.window": "This window's size",
  "choice.size.window.note": "The desktop follows the window as it changes.",
  "choice.size.screen": "This screen's size",
  "choice.size.screen.note":
    "Asked for once, in landscape. Rotating does not change it.",
  "choice.size.remote": "The remote's own size",
  "choice.size.remote.note": "This target is shown at the size its server has.",
  "choice.size.points": "{w}×{h}",
  "choice.size.default": "{w}×{h} (default)",
  "choice.size.configured.note":
    "The size set for this target. The desktop stays at it.",
  "choice.size.default.note": "The default size. The desktop stays at it.",
  "choice.sound": "Sound",
  "choice.sound.note": "Take the remote's sound and play it here.",
  "choice.sound.noDecoder":
    "This browser has no WebCodecs AudioDecoder to play it with.",
  "choice.sound.opus.note":
    "Compressed, up to 192 kbit/s, lower while the link is behind.",
  "choice.sound.flac.note":
    "Lossless, about a megabit a second of music. For a LAN.",
  "choice.sound.flac.none": "This browser's AudioDecoder does not decode FLAC.",
  "choice.camera": "Camera (experimental)",
  "choice.camera.note":
    "Give the remote a camera for the session, as H.264. This browser's camera opens while an application on the remote uses it. For a call.",
  "choice.microphone": "Microphone (experimental)",
  "choice.microphone.note":
    "Give the remote a microphone for the session, as speech Opus. This browser's microphone opens while an application on the remote records. For a call or a recording.",
  "choice.view.one": "One at a time (beta)",
  "choice.view.one.note":
    "The main screen first, the others in the display menu, in the picture chosen below.",
  "choice.view.combined": "Combined (alpha)",
  "choice.view.combined.note":
    "Every screen at once, as Apple's viewer's Combined Display, in the picture chosen below. Best for two screens that fit one window.",
  "choice.placement.right": "Right",
  "choice.placement.left": "Left",
  "choice.placement.top": "Top",
  "choice.placement.bottom": "Bottom",
  "choice.pipeline.noDecoder":
    "This browser has no VideoDecoder that takes the host's H.264.",
  "choice.pipeline.highQuality": "High quality",
  "choice.pipeline.highQuality.note":
    "The pipeline's codecs without H.264, composed by this page. Adaptive by frame rate: a slower link gets fewer frames, none of them coarser. Exact where the host's policy is Lossless, and otherwise mostly at full quality at once, the rest sharpened within a moment of going still.",
  "choice.pipeline.desktop": "H.264 full screen (beta)",
  "choice.pipeline.desktop.note":
    "The whole desktop in H.264, which the host fits to the link, played by this browser's own video decoder, with no graphics pipeline composed in the page: the least memory and processor of the three. Full chroma (4:4:4) from a host that encodes H.264 on its GPU, whose two pictures this page puts back together with WebGL 2. Recommended on a phone or tablet.",
  "choice.pipeline.region": "H.264 region (alpha)",
  "choice.pipeline.region.note":
    "H.264 where the desktop moves like video and the pipeline's other codecs elsewhere, both fitted to the link: the H.264 by its rate, the rest coarser first while the link is behind. Composed by this page beside a video decoder, the most memory of the three: not recommended on a phone or tablet.",

  // TargetPicker.tsx: the target picker.
  "common.reload": "Reload",
  "common.connecting": "Connecting…",
  "picker.loadFailed": "Could not load targets",
  "picker.backToTargets": "Back to targets",
  "picker.heading": "Pick a target",
  "picker.loading": "Loading targets…",
  "picker.none": "No targets are configured.",
  "picker.size": "Size",
  "picker.secondDisplay": "Second display",
  "picker.passthrough": "Passthrough",
  "picker.start": "Start",
  "picker.displays": "Displays",
  "picker.picture": "Picture",
  "picker.soundFormat": "Sound format",
  "picker.graphics": "Graphics",
  "picker.about": "About {option}",

  // throughput.ts: the throughput view's ranges, units and errors.
  "throughput.socket.session": "Session",
  "throughput.socket.audio": "Audio",
  "throughput.socket.camera": "Camera",
  "throughput.socket.mic": "Microphone",
  "throughput.unit.seconds": "seconds",
  "throughput.unit.minutes": "minutes",
  "throughput.unit.hours": "hours",
  "throughput.unit.days": "days",
  "throughput.range.all": "Everything kept",
  "throughput.range.last.seconds_one": "Last {amount} second",
  "throughput.range.last.seconds_other": "Last {amount} seconds",
  "throughput.range.last.minutes_one": "Last {amount} minute",
  "throughput.range.last.minutes_other": "Last {amount} minutes",
  "throughput.range.last.hours_one": "Last {amount} hour",
  "throughput.range.last.hours_other": "Last {amount} hours",
  "throughput.range.last.days_one": "Last {amount} day",
  "throughput.range.last.days_other": "Last {amount} days",
  "throughput.notRecording": "This gateway is not recording throughput",
  "throughput.loadFailedStatus": "Could not load throughput (HTTP {status})",
  "throughput.loadFailed": "Could not load throughput",
  "throughput.span.seconds": "{n} s",
  "throughput.span.minutes": "{n} min",
  "throughput.span.hours": "{n} h",
  "throughput.span.days": "{n} d",
  "throughput.noTarget": "No target (picker)",

  // ThroughputPanel.tsx: the throughput view.
  "throughput.title": "Throughput",
  "throughput.hint":
    "The rate between this browser and the gateway, per target and WebSocket, in bits per second, sampled by the gateway once a second.",
  "throughput.tileSub": "avg {mean}, peak {peak}, {range}",
  "throughput.now": "now",
  "throughput.secondsAgo": "{secs} s ago",
  "throughput.spanAgo": "{span} ago",
  "throughput.scale": "scale: 0 – {top}",
  "throughput.scaleAveraged": "{step} averages · scale: 0 – {top}",
  "throughput.chartLabel": "{name}, {range}, average {mean}, peak {peak}",
  "throughput.notRead": "not read",
  "throughput.rateNow": "Rate right now",
  "throughput.toBrowser": "To browser",
  "throughput.fromBrowser": "From browser",
  "throughput.apply": "Apply",
  "throughput.timeRange": "Time range",
  "throughput.custom": "Custom…",
  "throughput.between": "Between…",
  "throughput.last": "Last",
  "throughput.amount": "Amount",
  "throughput.unit": "Unit",
  "throughput.from": "From",
  "throughput.to": "to",
  "throughput.start": "Start",
  "throughput.end": "End",
  "throughput.target": "Target",
  "throughput.allTargets": "All targets",
  "throughput.socket": "Socket",
  "throughput.allSockets": "All sockets",
  "throughput.resume": "Resume",
  "throughput.pause": "Pause",

  // ClipboardPanel.tsx: the clipboard panel.
  "clipboard.close": "Close clipboard",
  "clipboard.meta.unknown": "UNKNOWN",
  "clipboard.meta.length": "LEN {bytes}B",
  "clipboard.meta.limit": "LIMIT {bytes}B",
  "clipboard.meta.at": "AT {at}",
  "clipboard.nothingToCopy": "Nothing to copy",
  "clipboard.tooLargeNotice": "Remote clipboard too large to transfer",
  "clipboard.enterFirst": "Reveal or enter clipboard text first",
  "clipboard.sent": "Clipboard sent to remote",
  "clipboard.sentUnconfirmed": "Sent, but this server may ignore it",
  "clipboard.sending": "Sending…",
  "clipboard.sentNoConfirm": "Sent. This remote does not confirm receipt",
  "clipboard.sendRefused": "The remote did not take the clipboard",
  "clipboard.sendNoAnswer":
    "No answer from the remote; it may not have the clipboard",
  "clipboard.copied": "Clipboard copied",
  "clipboard.copyRefused": "This browser refused the copy",
  "clipboard.tooLargeLabel": "Remote clipboard too large; switch to typing",
  "clipboard.tooLarge":
    "Too large to transfer. Copy less on the remote, or click to type",
  "clipboard.revealLabel": "Reveal remote clipboard content",
  "clipboard.reveal": "Click anywhere to reveal",
  "clipboard.text": "Clipboard text",
  "clipboard.tooLong": "Too long: {bytes} bytes, the limit is {limit}",
  "clipboard.send": "Send",
  "clipboard.copy": "Copy",
  "clipboard.unconfirmed":
    "This server has not announced a clipboard. Text may not transfer.",
  "clipboard.count": "{bytes} / {limit} bytes",

  // SoftKeyboardPanel.tsx: the soft keyboard. Key caps are keys' names and stay as they are.
  "keyboard.left": "Left",
  "keyboard.up": "Up",
  "keyboard.down": "Down",
  "keyboard.right": "Right",
  "keyboard.sticky": "Sticky",
  "keyboard.stickyModifiers": "Sticky modifiers",
  "keyboard.drag": "Drag soft keyboard",
  "keyboard.close": "Close soft keyboard",

  // floatingButton.tsx: the menu's button.
  "menu.button.title": "{shortcut} hides this button",
  "menu.button.open": "Open menu",
  "menu.button.close": "Close menu",

  // RemoteDesktop.tsx: the session's status, its notices over the desktop, and its banner.
  "status.connected": "Connecting to the remote desktop…",
  "status.reconnecting": "Reconnecting…",
  "status.busy": "Session in use",
  "status.takenOver": "Session taken over",
  "status.failed": "Cannot open the session",
  "status.unavailable": "Display not available",
  "status.idle": "Not connected",
  "status.stale": "Page out of date",
  "status.display.takenOver": "Display taken over",
  "status.display.busy": "Display in use",
  "status.busy.hint": "This desktop is open in another browser.",
  "status.display.busy.hint":
    "Display {display} is open in another tab, and is shown in one tab at a time.",
  "status.takeOver": "Take over",
  "status.retry": "Retry",
  "status.idle.hint":
    "Display {display} is not shown in this tab. Connect to show it here.",
  "status.connect": "Connect",
  "status.takenOver.hint": "Another browser took over this session.",
  "status.display.takenOver.hint": "Another tab took over display {display}.",
  "status.takeBack": "Take it back",
  "status.oversize": "Too large to show",
  "status.oversize.why":
    "The remote desktop is {w}×{h} pixels as the remote sends it, past the 3840×2400 its video stream carries.",
  "status.oversize.choose": "Choose one display to show on its own:",
  "status.oversize.wait":
    "Nothing can be shown until the remote's desktop is smaller.",
  "status.notResponding.remote": "The remote is not responding",
  "status.notResponding.gateway": "The gateway is not responding",
  "status.notResponding.hint": "Input is held until it responds.",
  "status.pageAway": "The session's tab is closed or disconnected",
  "status.pageAway.hint":
    "The session ends a minute after that tab went, unless it comes back.",
  "status.resizing": "Resizing…",
  "status.screenUnavailable": "Screen not available",
  "status.screenUnavailable.hint":
    "Waiting for the Mac's picture. Input is held until it is back.",
  "status.withheld": "No picture at this size",
  "status.withheld.anySized":
    "The Mac sends no picture of a {w}×{h} display. Resize the window to try another size.",
  "status.withheld.any":
    "The Mac sends no picture of a display this size. Resize the window to try another size.",
  "status.withheld.hevcSized":
    "The Mac sends no H.264 picture of a {w}×{h} display. Resize the window to try another size, or start the session with HEVC.",
  "status.withheld.hevc":
    "The Mac sends no H.264 picture of a display this size. Resize the window to try another size, or start the session with HEVC.",
  "video.outOfMemory.newTab":
    "This page ran out of memory, and on this device reloading does not free it. Close this tab and open the page in a new one to start the session again.",
  "video.outOfMemory.reload":
    "This page ran out of memory. Reload it to free the memory; the session stays connected and comes back.",

  // framePainter.ts and videoDecoder.ts: why the picture stopped, in the banner over the desktop.
  "video.reconnect": "Reload the page to reconnect.",
  "video.composeFailed":
    "This browser could not compose the host's graphics ({why}). H.264 full screen, chosen under Graphics before Start, is played as video with nothing composed here, and needs less memory. {reconnect}",
  "video.standardFailed":
    "This browser could not decode the Mac's picture ({why}). {reconnect}",
  "video.presentFailed":
    "This browser could not present the decoded picture ({why}). {reconnect}",
  "video.compositorFailed":
    "This browser could not load the graphics compositor ({why}).",
  "video.displayFailed":
    "This browser could not show display {display}'s picture ({why}).",
  "video.displayEnded":
    "This browser could not show display {display}'s picture ({why}). {reconnect}",
  "video.mirrorEnded":
    "This browser could not show the display's picture ({why}). {reconnect}",
  "video.refused.hevc": "the Mac's HEVC",
  "video.noOwnDecoder":
    "This browser's own decoder does not take {what}, and this page cannot run its own: that needs WebGL 2 and a cross-origin isolated page.",
  "video.noDecoder": "This browser cannot decode video.",
  "video.refused":
    "This browser cannot decode the video this target sends ({decode}).",
  "video.decoderFailed": "This browser's video decoder failed ({why}).",
  "video.frameRefused": "This browser's video decoder refused a frame ({why}).",

  // useRemoteDesktop.ts: why a session, a display's tab or a device did not start.
  "session.noAnswer": "the server did not answer",
  "session.answered": "the server answered {status}",
  "session.unreadable": "the server's answer could not be read",
  "session.noCamera": "this browser cannot offer a camera",
  "session.noMicrophone": "this browser cannot offer a microphone",
  "session.noAudio": "this browser cannot play remote audio",
  "session.tab.noSession":
    "This browser has no session open. Start one in another tab first.",
  "session.tab.notShown":
    "Display {display} is shown here only while All Displays is chosen in the session's display menu, on a target that offers it.",

  // gatewayVersion.ts: a page that outlived its gateway.
  "version.unstated":
    "This page is v{page} and the gateway did not state its version. Reload the page.",
  "version.mismatch":
    "This page is v{page} and the gateway is v{gateway}. Reload the page.",

  // cameraSender.ts: why the camera offered to the remote is not working, in the Info card.
  "camera.notAllowed":
    "this browser was not allowed to use the camera; allow it in the site's settings",
  "camera.none": "this browser has no camera to offer",
  "camera.busy":
    "the camera could not be opened; another application may be using it",
  "camera.notOpened": "the camera could not be opened",
  "camera.noTrack": "the camera produced no video track",
  "camera.noEncoder": "this browser has no VideoEncoder",
  "camera.noProcessor":
    "this browser cannot read camera frames (no MediaStreamTrackProcessor)",
  "camera.noCapture": "this browser offers no camera capture",
  "camera.cannotEncode":
    "this browser cannot encode {codec} at {width}x{height}",
  "camera.notEncoded": "the camera could not be encoded",
  "camera.captureFailed": "the camera capture failed",
  "camera.stopped": "the camera stopped",
  "camera.notCarried": "this target carries no camera",

  // micSender.ts: the same, for the microphone.
  "mic.notAllowed":
    "this browser was not allowed to use the microphone; allow it in the site's settings",
  "mic.none": "this browser has no microphone to offer",
  "mic.busy":
    "the microphone could not be opened; another application may be using it",
  "mic.notOpened": "the microphone could not be opened",
  "mic.noTrack": "the microphone produced no audio track",
  "mic.noEncoder": "this browser has no AudioEncoder",
  "mic.noProcessor":
    "this browser cannot read microphone audio (no MediaStreamTrackProcessor)",
  "mic.noCapture": "this browser offers no microphone capture",
  "mic.cannotEncode": "this browser cannot encode Opus from the microphone",
  "mic.notEncoded": "the microphone could not be encoded",
  "mic.captureFailed": "the microphone capture failed",
  "mic.stopped": "the microphone stopped",
  "mic.notCarried": "this target carries no microphone",

  // audioPlayer.ts: why the sound stopped.
  "audio.cannotDecode":
    "This browser cannot decode the {codec} audio the gateway sends.",
  "audio.decoderFailed": "This browser's audio decoder failed.",

  // appleMedia.ts: a High Performance Mac's sound this browser cannot play.
  "audio.aacEldUndecoded":
    "This browser does not decode the Mac's AAC-ELD sound.",
} as const;
