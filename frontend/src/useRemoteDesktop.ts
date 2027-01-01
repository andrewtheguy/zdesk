import { useCallback, useEffect, useRef, useState } from "react";
import { altAsCommand } from "./altAsCommand.ts";
import {
  AUDIO_NEEDS_GESTURE,
  type AudioPlayer,
  createAudioContext,
  createAudioPlayer,
  decodeAudioHead,
} from "./audioPlayer.ts";
import { type CameraSender, startCameraSender } from "./cameraSender.ts";
import { ClipboardSync } from "./clipboardSync.ts";
import { connectionLabel } from "./connectionLabel.ts";
import {
  applyCursorCss,
  cursorImage,
  MIN_POINTER_CSS_PX,
  type RemoteCursor,
  unownedCursor,
} from "./cursorCss.ts";
import { desktopCanvasGeometry } from "./desktopCanvas.ts";
import {
  type DesktopPainter,
  desktopPainterFor,
  type PainterHandlers,
} from "./desktopPainter.ts";
import { onFullscreenChange } from "./fullscreen.ts";
import {
  gatewayDisplaySocketUrl,
  gatewayFetch,
  gatewayScoped,
  gatewaySocketUrl,
} from "./gateway.ts";
import { versionMismatch } from "./gatewayVersion.ts";
import { HeldModifiers, modifierFlags } from "./heldModifiers.ts";
import { halvesHevcColour, keepsHevcColour } from "./hevcColour.ts";
import { t } from "./i18n/index.ts";
import { layoutKey } from "./layoutKey.ts";
import { tightMemory } from "./memoryBudget.ts";
import { type MicSender, startMicSender } from "./micSender.ts";
import "./keyboardLock.ts";
import {
  APPLE_ELD_CODEC,
  appleSoundProbed,
  decodesAppleMedia,
  decodesAppleSound,
} from "./appleMedia.ts";
import { type LinkWatch, watchLink } from "./linkWatch.ts";
import { macGestures } from "./macGestures.ts";
import {
  isMacHost,
  MacKeyboardTranslator,
  type TranslatedKey,
} from "./macKeys.ts";
import type {
  AudioBlock,
  AudioStreamInfo,
  HostPicture,
  VideoStreamInfo,
} from "./mediaLabel.ts";
import {
  type MosaicView,
  mosaicDensity,
  mosaicSender,
  mosaicView,
} from "./mosaic.ts";
import { createSender } from "./outbound.ts";
import { advancePaintGeneration, sendPaintAck } from "./paintAck.ts";
import { createRectCache } from "./pointerRect.ts";
import { decodesAudio } from "./preflight.ts";
import {
  binaryFrameKind,
  type ClientMsg,
  type ClipboardOutcome,
  type ClipboardSnapshot,
  type ControlMsg,
  clickCount,
  type DisplayInfo,
  decodeAudioFrame,
  type HoldCause,
  MAX_CLIPBOARD_BYTES,
  type MosaicRegion,
  type MouseButton,
  mouseButtonBit,
  mouseButtonFromEvent,
  type RemoteClipboard,
  wheelFromEvent,
} from "./protocol.ts";
import { composesRdpGraphics } from "./rdpGraphics.ts";
import { decodesRdpH264 } from "./rdpH264.ts";
import { createRegionMarks, domMarkLayer } from "./regionMarks.ts";
import { remotePoint } from "./remotePoint.ts";
import { pageModuleFor } from "./softwareDecoder.ts";
import { runnableDecoders } from "./softwareSupport.ts";
import { tabletGuestSize } from "./tabletGuestSize.ts";
import type { Choices } from "./targetChoices.ts";
import {
  attachTouchGestures,
  MAX_ZOOM,
  MIN_ZOOM,
  type Point,
} from "./touchGestures.ts";
import { decodesRdpVideo } from "./videoCodecs.ts";

// The WebSocket/claim connection-flow state machine (independent of the
// picker-vs-desktop `mode` the attached socket carries):
//
//   connecting ──► connected ──(drop)──► reconnecting ──► connected …
//        │              │                     │
//     (409) busy     (4001) takenOver      (409) busy
//        │              │
//     takeOver()     takeOver()
//
// Reconnects are automatic with capped backoff; busy/takenOver wait for the
// user (takeOver). A fatal engine error is no longer a connection state — the
// socket stays up and the session returns to the picker with the error shown
// there (see `connectError`).
export type ConnectionStatus =
  | "connecting"
  | "connected"
  | "reconnecting"
  // Another browser holds the session slot (claim answered 409), or, on a page
  // showing a display in a tab of its own, another tab shows that display (4003).
  | "busy"
  // This socket was evicted by a takeover (close code 4001), or, on a page showing
  // a display in a tab of its own, another tab took that display over (4004).
  | "takenOver"
  // The session could not be opened for a reason waiting cannot change, so nothing
  // is in flight and nothing is scheduled. Its own state because the alternative was
  // leaving "Connecting…" up over a connection that had stopped being attempted,
  // with no way out but a reload; the overlay offers Retry on this one.
  | "failed"
  // A page showing a display in a tab of its own (`/display/2`) whose display the
  // session does not show there: All Displays is not chosen, the target has none,
  // or there is no session in this browser. Nothing is attempted until Retry.
  | "unavailable"
  // A page showing a display in a tab of its own that was asked to stop, by its
  // menu's Disconnect: nothing is attempted until Connect.
  | "idle"
  // The gateway is another version than this page (gatewayVersion.ts). Apart from
  // "failed" because trying again cannot change it: the overlay offers Reload.
  | "stale";

// Which post-login state the attached session is in, driven by the server's
// `picker`/`connected` status messages: the target picker, or a live desktop.
export type SessionMode = "picker" | "desktop";

export interface RemoteSize {
  w: number;
  h: number;
  // How many of those pixels the remote draws per point of its own desktop: 1 for
  // VNC, RDP and a 1x Mac, 2 for a Retina one. Here rather than alongside because
  // neither number presents the desktop without the other.
  scale: number;
}

// Per-tab session identity: lets this tab reclaim its own slot after a drop
// without the takeover prompt (sessionStorage is per-tab, so two tabs of the
// same browser still contend like two browsers — as intended). Under the
// gateway's name, as the two below are: a tab that visits another gateway on the
// origin comes back still holding its claim here. Exported so logout (App.tsx)
// can drop it.
export const SESSION_KEY = gatewayScoped("zdesk.sessionId");
// This tab's name for itself on the sockets of a display it shows in a tab of
// its own, per tab like the claim: a reload keeps it, so the gateway lets the
// tab back in, and another tab has another.
const TAB_KEY = gatewayScoped("zdesk.displayTab");

// How long a page waits for the lock on a name it found in its storage: a
// reload's last document may not have let go of it yet, and a duplicated tab's
// original never will.
const TAB_LOCK_WAIT_MS = 500;

// Whether `id` is this page's alone: a duplicated tab starts with a copy of the
// storage it was made from, the name included, and the page it was copied from
// still holds the name's lock. Held for the page's life, so a reload, whose last
// document lets go of it, gets it again. True only once the lock is this page's:
// where there are no locks to ask (a page not served securely has none), or
// asking fails, a name found in storage is not known to be this tab's, and the
// page takes a new one.
function tabIdIsFree(id: string): Promise<boolean> {
  return new Promise((resolve) => {
    try {
      navigator.locks
        .request(
          `${TAB_KEY}.${id}`,
          { signal: AbortSignal.timeout(TAB_LOCK_WAIT_MS) },
          () => {
            resolve(true);
            // Never settles: the lock goes with the page.
            return new Promise<void>(() => {});
          },
        )
        // Still held when the wait ran out, so another page's, or not answered.
        .catch(() => resolve(false));
    } catch {
      resolve(false);
    }
  });
}

function makeTabId(): string {
  try {
    return crypto.randomUUID();
  } catch {
    // No secure context: a name only has to differ from another tab's.
    return `${Date.now().toString(36)}-${Math.random().toString(36).slice(2)}`;
  }
}

async function nameTab(): Promise<string> {
  let kept: string | null = null;
  try {
    kept = sessionStorage.getItem(TAB_KEY);
  } catch {
    // Storage blocked: a name for this page load, so a reload is another tab's.
  }
  if (kept && (await tabIdIsFree(kept))) {
    return kept;
  }
  const made = makeTabId();
  await tabIdIsFree(made);
  try {
    sessionStorage.setItem(TAB_KEY, made);
  } catch {
    // Storage blocked: kept in `tabName` for as long as this page is.
  }
  return made;
}

// Named once for the page, so every socket it opens presents the same name.
let tabName: Promise<string> | null = null;

function tabId(): Promise<string> {
  tabName ??= nameTab();
  return tabName;
}
// The Mac-host Command-to-Control preference, default on. localStorage rather
// than sessionStorage: unlike the session identity this is a lasting choice about
// how this machine's keyboard behaves, and it should survive a new tab.
const MAC_KEYS_KEY = "zdesk.macKeyboardOverrides";
// What this tab last chose for the session it is on, Mute or Unmute. Whether a
// session carries the remote's sound is chosen at the picker and held by the
// gateway; this is only whether this tab is listening to it, which the menu's
// Mute and Unmute change. Unset is the browser's default (`STARTS_MUTED`).
// sessionStorage, like the session identity: it belongs to this tab's session, so
// a reload or a dropped socket comes back as it was left, and every Start clears
// it. Exported so a display's tab (App.tsx) can drop the copy it was opened with.
export const MUTED_KEY = gatewayScoped("zdesk.muted");
// Evaluated once: the host OS cannot change under a running tab, and the input
// effect must not pay for it per keystroke.
const IS_MAC_HOST = isMacHost();

// Whether Command chords should be translated for a non-Mac guest, as last set
// here. Absent means on, matching the viewer's default-on menu item.
// CapsLock as an event reports it. A touch event has no `getModifierState`,
// and a release — the only key a touch sends here — ignores it anyway.
function capsOf(e: KeyboardEvent | MouseEvent | TouchEvent): boolean {
  return "getModifierState" in e && e.getModifierState("CapsLock");
}

function readMacKeyOverridesPreference(): boolean {
  try {
    return localStorage.getItem(MAC_KEYS_KEY) !== "off";
  } catch {
    return true; // storage disabled or blocked; the default is still the default
  }
}
function readMuted(): boolean {
  try {
    const stored = sessionStorage.getItem(MUTED_KEY);
    return stored === null ? STARTS_MUTED : stored === "on";
  } catch {
    return STARTS_MUTED; // storage disabled or blocked; the default is still the default
  }
}
// `null` forgets the choice, which is what a new session starts from.
function writeMuted(muted: boolean | null): void {
  try {
    if (muted === null) {
      sessionStorage.removeItem(MUTED_KEY);
    } else {
      sessionStorage.setItem(MUTED_KEY, muted ? "on" : "off");
    }
  } catch {
    // Storage blocked: the choice still holds for this page.
  }
}
// Touch clients keep a fixed guest size and use fit-to-width plus pinch zoom.
export const CAN_PINCH_ZOOM = (navigator.maxTouchPoints || 0) >= 2;
// Whether a session with sound comes up muted here, until Unmute is pressed: on
// a touch client, where a phone or tablet starting to play is seldom wanted, and
// in a browser that starts an AudioContext only inside a gesture, where sound
// could not come back from a reload anyway. Elsewhere it comes up playing.
const STARTS_MUTED = CAN_PINCH_ZOOM || AUDIO_NEEDS_GESTURE;

// Tablets request their screen's landscape dimensions less the band a status
// bar or browser bar keeps above the page; phones request nothing, and are
// offered no session that would ask. See tabletGuestSize. Read when sent rather than at load: the band is measured
// off the page as it is at that moment.
function mobileGuestSize(): { w: number; h: number } | null {
  return tabletGuestSize({ w: screen.width, h: screen.height }, windowSize());
}

// What of this client a desktop can follow, for the picker (targetChoices.ts): a
// pointer client's window, which it reports on every change; a tablet's screen,
// which it asks for once; nothing on a phone, whose portrait screen is no
// desktop's shape and which is offered sizes the desktop keeps instead.
export function sizeFollows(): "window" | "screen" | null {
  if (!CAN_PINCH_ZOOM) {
    return "window";
  }
  return mobileGuestSize() ? "screen" : null;
}

// The touch view transform: the pinch zoom and pan offset the
// gestures drive, layered on top of the fit-to-width base scale. One object
// per hook instance, mutated in place; applyCanvasCss clamps it on every
// repaint (a framebuffer resize or viewport rotation can strand a stale pan).
interface TouchViewState {
  zoom: number;
  pan: Point;
}

// Touch base scale: scale the desktop down (never up) to fit the viewport
// width.
function touchFitScale(size: RemoteSize): number {
  return Math.min(document.documentElement.clientWidth / size.w, 1);
}
const clipboardEncoder = new TextEncoder();

// Whether `text` exceeds one clipboard transfer's ceiling.
//
// The length test comes first and is not just a fast path: UTF-8 never spends
// fewer bytes than the string has UTF-16 code units, so anything longer than the
// ceiling is already over it — and that decides the huge cases without encoding
// a copy of the string to measure it.
function overClipboardLimit(text: string): boolean {
  return (
    text.length > MAX_CLIPBOARD_BYTES ||
    clipboardEncoder.encode(text).byteLength > MAX_CLIPBOARD_BYTES
  );
}

// Close code sent when another browser force-claims the slot.
const CLOSE_EVICTED = 4001;
// Close codes a display socket opened in a tab of its own is refused or let go
// with: not this browser's session (4000), or a display the session no longer
// shows in a tab (4002), as well as 4001 above — or one another tab shows (4003)
// or took over (4004).
const CLOSE_INVALID = 4000;
const CLOSE_UNSUPPORTED = 4002;
const CLOSE_IN_USE = 4003;
const CLOSE_TAKEN = 4004;
// The display a page shows unless it is one opened in a tab of its own.
const FIRST_DISPLAY = 1;

// A camera or microphone socket that closed by itself — its heartbeat lost,
// say, while the session's own socket held — is opened again, plugging its
// device back: after a second, doubling while it keeps closing up to half a
// minute, and back to a second once the remote has used the device.
const REPLUG_FIRST_MS = 1_000;
const REPLUG_LONGEST_MS = 30_000;

interface Replug {
  timer: ReturnType<typeof setTimeout> | undefined;
  delay: number;
}

function scheduleReplug(replug: Replug, start: () => void) {
  clearTimeout(replug.timer);
  replug.timer = setTimeout(start, replug.delay);
  replug.delay = Math.min(replug.delay * 2, REPLUG_LONGEST_MS);
}
const MAX_RETRY_DELAY_MS = 15_000;
// How many failed attempts in a row are reported as nothing but "Reconnecting…"
// before the reason is shown as well. Four, because the backoff above reaches its
// cap at the fourth attempt: about half a minute, which is long enough that a
// gateway coming up would have come up, and short enough that nobody has gone to
// read DNS records yet.
const ATTEMPTS_BEFORE_REPORTING = 4;

// How long `requestClipboard` and `sendClipboard` wait for the server's answer
// before giving up. Generous rather than tight: the engines answer a fetch from an
// engine-side buffer and a send within a round trip to the remote, but a slow link
// or a request made mid-reconnect can still leave one unanswered.
const CLIPBOARD_FETCH_TIMEOUT_MS = 5000;

// One instance for the one desktop canvas a page has: `applyCanvasCss` is a
// module-level function, and this is how it reaches the cache the pointer
// mapping reads. See pointerRect.ts for why invalidation has two triggers.
const pointerRectCache = createRectCache((clear) =>
  requestAnimationFrame(clear),
);

// The canvas bitmap remains the full remote framebuffer; only its CSS box is
// sized here, in the remote's own points. This is the same high-density canvas
// split used by ordinary DPR-aware renderers, except the guest has already drawn
// the high-density pixels, so the 2D context needs no scale transform.
function applyCanvasCss(
  canvas: HTMLCanvasElement | null,
  graphics: HTMLCanvasElement | null,
  marks: HTMLElement | null,
  size: RemoteSize | null,
  view: TouchViewState,
  bottomInset = 0,
): void {
  if (!canvas || !size) {
    return;
  }
  const box = (w: number, h: number, transform?: string) => {
    canvas.style.width = `${w}px`;
    canvas.style.height = `${h}px`;
    if (transform !== undefined) {
      canvas.style.transform = transform;
      // The pipeline's canvas fills the surface, which is this canvas's box
      // before its transform: so it is moved the same way, and so is the layer
      // of wlshare's marks (regionMarks.ts).
      if (graphics) {
        graphics.style.transform = transform;
      }
      if (marks) {
        marks.style.transform = transform;
      }
    }
  };
  // Every write below moves or resizes the canvas box, and a pointer event in
  // the same frame must not map through the box it replaced.
  pointerRectCache.invalidate();
  if (CAN_PINCH_ZOOM) {
    // Touch: fit-to-width base scale with the pinch zoom on top;
    // the pan offset (≤ 0 per axis) slides the scaled desktop under the
    // viewport. Zoom and pan are clamped here — the one place every repaint
    // funnels through — and the clamped values are written back so gesture
    // math continues from what is actually on screen.
    const vw = document.documentElement.clientWidth;
    // bottomInset (the docked soft keyboard's height) shrinks the usable
    // height, so the desktop can pan up until its bottom rests just above the
    // keyboard instead of being pinned under it.
    const vh = Math.max(1, document.documentElement.clientHeight - bottomInset);
    view.zoom = Math.min(Math.max(view.zoom, MIN_ZOOM), MAX_ZOOM);
    const scale = touchFitScale(size) * view.zoom;
    const w = size.w * scale;
    const h = size.h * scale;
    view.pan = {
      x: Math.min(Math.max(view.pan.x, Math.min(0, vw - w)), 0),
      y: Math.min(Math.max(view.pan.y, Math.min(0, vh - h)), 0),
    };
    box(w, h, `translate3d(${view.pan.x}px, ${view.pan.y}px, 0)`);
    return;
  }
  let { w, h } = desktopCanvasGeometry(size, size.scale).layout;
  // When the remote matched the viewport (dynamic resize), snap to it
  // exactly so fractional-dpr rounding can't spawn phantom scrollbars. The
  // ≤1px scale this introduces is imperceptible.
  const vw = document.documentElement.clientWidth;
  const vh = document.documentElement.clientHeight;
  if (Math.abs(w - vw) <= 1 && Math.abs(h - vh) <= 1) {
    w = vw;
    h = vh;
  }
  box(w, h);
}

// Push the pointer state to the DOM: the CSS cursor on the input overlay (it
// tracks the hardware pointer with no lag) and the image element the touch
// gesture layer's virtual pointer rides on. `touchAt` is that virtual position
// in remote pixels, null while a hardware mouse is driving.
function paintCursor(
  els: {
    overlay: HTMLElement | null;
    canvas: HTMLCanvasElement | null;
    pointer: HTMLImageElement | null;
  },
  size: RemoteSize | null,
  remote: RemoteCursor | null,
  touchAt: Point | null,
): void {
  const image = cursorImage(remote);
  // Through the shared rect cache: this is the same measurement the pointer
  // mapping needs, and a gesture frame that wrote canvas styles pays for at
  // most one layout flush between the two of them.
  const rect = els.canvas ? pointerRectCache.read(els.canvas) : undefined;
  // The desktop's on-screen scale, framebuffer pixels to CSS pixels: both
  // pointers are sized through it. 1:1 until the first resize names a size.
  const view = rect && size && size.w > 0 ? rect.width / size.w : 1;
  // What one cursor-image pixel covers on screen. A point-sized image (Apple's
  // density-independent pixmaps) follows the desktop's points, so it keeps its
  // size when the framebuffer goes Retina; a framebuffer-pixel image follows
  // the pixels it was cut from.
  const points = view * (size?.scale ?? 1);
  const imageView = image?.pointSized ? points : view;
  if (els.overlay) {
    // The hardware pointer is never hidden: with no shape handed over it wears
    // the X. The virtual pointer below is: it would sit on a pointer the
    // remote drew itself.
    if (image) {
      applyCursorCss(els.overlay, image, imageView);
    } else {
      applyCursorCss(els.overlay, unownedCursor(), points);
    }
  }
  const pointer = els.pointer;
  if (!pointer) {
    return;
  }
  if (!image || !touchAt || !rect || !size || size.w <= 0) {
    pointer.style.display = "none";
    return;
  }
  // `view` places the virtual pointer on its remote position and sizes it to
  // match the desktop under it, floored at a minimum size so it stays visible
  // when the desktop is scaled down to fit.
  //
  // The floor is an on-screen size, not one CSS pixel per cursor pixel: pinning
  // a 2x shape to 1:1 drew a pointer several times the size of everything
  // around it on a phone.
  const extent = Math.max(image.w, image.h);
  const draw =
    extent > 0 ? Math.max(imageView, MIN_POINTER_CSS_PX / extent) : imageView;
  if (pointer.src !== image.url) {
    pointer.src = image.url;
  }
  pointer.style.width = `${image.w * draw}px`;
  pointer.style.height = `${image.h * draw}px`;
  pointer.style.transform = `translate3d(${
    rect.left + touchAt.x * view - image.hx * draw
  }px, ${rect.top + touchAt.y * view - image.hy * draw}px, 0)`;
  pointer.style.display = "block";
}

// Why an attempt to open the session did not open it, and whether waiting could
// change that.
//
// `retryable` is the whole distinction: a fetch that never got an answer could get
// one a second from now, while a 502, an answer that could not be read, or a
// refused request are facts that stand still. Retrying the second kind is how every
// failure came to be reported as "Reconnecting…" forever — see `scheduleRetry`.
//
// `stale` marks the one failure that is this page's own: the gateway answered, as
// another version.
type ClaimFailure = { reason: string; retryable: boolean; stale?: true };

// POST /api/session (the slot claim). A rejected fetch is the only retryable
// outcome, and its own message says what happened far better than "network error"
// would — including the cases that are not the network at all.
//
// A claim answered by a gateway of another version is a failure too, found here
// before the token is kept or a socket opened with it: a session is not started
// on a gateway this page was not built for.
async function postClaim(
  force: boolean,
): Promise<Response | { failure: ClaimFailure }> {
  try {
    const res = await gatewayFetch("/api/session", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        force,
        sessionId: sessionStorage.getItem(SESSION_KEY) ?? undefined,
      }),
    });
    // Before a 409 or a 401 is read: a stale page is offered neither a takeover
    // nor the login, only the reload.
    const mismatch = versionMismatch(res);
    return mismatch
      ? { failure: { reason: mismatch, retryable: false, stale: true } }
      : res;
  } catch (cause) {
    return {
      failure: {
        reason: cause instanceof Error ? cause.message : t("session.noAnswer"),
        retryable: true,
      },
    };
  }
}

// This screen's density in hundredths, the unit the wire carries.
//
// Rounded because that wire is an integer, and defaulted rather than clamped: a
// fractional-DPI screen is ordinary, a `devicePixelRatio` of 0 or Infinity is not
// a screen at all, and 1x is the answer that asks the remote for the least.
function hostScaleHundredths(): number {
  const dpr = window.devicePixelRatio;
  return Number.isFinite(dpr) && dpr > 0 ? Math.round(dpr * 100) : 100;
}

// A density as a menu reads it: `2x`, `1x`, `1.5x` for the fractional screens
// that exist. Hundredths in, because that is what both ends of this speak.
export function densityLabel(hundredths: number): string {
  return `${Number((hundredths / 100).toFixed(2))}x`;
}

// This window's size in CSS pixels. The picker and the desktop both scroll inside
// the page rather than scrolling it, so this reads the same on either.
function windowSize(): { w: number; h: number } {
  const el = document.documentElement;
  return { w: el.clientWidth, h: el.clientHeight };
}

// The size this client asks for and its screen's density in hundredths, as the
// wire carries them. The size is the one the `viewport` after `connected` states,
// a pointer client's window or a tablet's screen, so a session that follows it
// opens at that size and the report changes nothing: a desktop opened at another
// size and then resized has its windows moved and shrunk to fit both. A phone is
// offered no session that follows it, and its window is read by none.
function hostDisplayMsg(): Extract<ClientMsg, { type: "hostDisplay" }> {
  const size = (CAN_PINCH_ZOOM && mobileGuestSize()) || windowSize();
  const { w, h } = viewportMsg(size);
  return { type: "hostDisplay", w, h, scale: hostScaleHundredths() };
}

// Requested viewport in points (CSS pixels), clamped to wire `u16`. No density
// is applied here: the engine renders points at its own, which is the only
// reading that is right straight after a (re)connect, before any `resize` has
// told this window what scale the remote draws at.
function viewportMsg(size: {
  w: number;
  h: number;
}): Extract<ClientMsg, { type: "viewport" }> {
  const dim = (cssPx: number) =>
    Math.min(65535, Math.max(1, Math.round(cssPx)));
  return { type: "viewport", w: dim(size.w), h: dim(size.h) };
}

// Own the single-session claim, WebSocket lifecycle, picker/desktop state,
// rendering, and input forwarding. `onUnauthorized` must be referentially stable
// because it participates in the connection effects.
export function useRemoteDesktop(
  canvasRef: React.RefObject<HTMLCanvasElement | null>,
  graphicsRef: React.RefObject<HTMLCanvasElement | null>,
  marksRef: React.RefObject<HTMLElement | null>,
  overlayRef: React.RefObject<HTMLElement | null>,
  pointerRef: React.RefObject<HTMLImageElement | null>,
  onUnauthorized: () => void,
  // The display this page shows in a tab of its own (`/display/N`), or null on the
  // page that holds the session. Such a page claims nothing: it opens that
  // display's socket, which carries its picture and the input made over it, and
  // nothing else.
  tabDisplay: number | null = null,
) {
  const [status, setStatus] = useState<ConnectionStatus>("connecting");
  const [size, setSize] = useState<RemoteSize | null>(null);
  // This screen's density, kept in state only so the menu can show it beside the
  // remote's. Nothing about how the desktop is presented reads it — see
  // applyCanvasCss. Seeded from the screen rather than left null, so the readout
  // is right from the first paint instead of after the first send.
  const [hostScale, setHostScale] = useState(hostScaleHundredths);
  // Picker vs desktop. `connectError` holds the last engine error to show
  // against the picker after a failed connect.
  const [mode, setMode] = useState<SessionMode>("picker");
  // The desktop canvases' key: bumped when a session's end takes the paint worker
  // they were transferred to, so the next session paints on new ones
  // (desktopPainter.ts).
  const [canvasGeneration, setCanvasGeneration] = useState(0);
  const [connectError, setConnectError] = useState<string | null>(null);
  // The target a connect() is waiting on, so the picker can show progress
  // until the server answers with `connected` (or an error).
  const [pendingTarget, setPendingTarget] = useState<string | null>(null);
  // Whether this session carries the remote's sound, which it was started with or
  // without; this says nothing about activity.
  const [canAudio, setCanAudio] = useState(false);
  // Whether this browser is listening to it, per attachment. A session started
  // with sound comes up unmuted, or muted where `STARTS_MUTED`, and stays as the
  // menu's Mute and Unmute leave it (`seedAudioForAttachment`), except that a
  // browser that needs a click for every AudioContext always comes back muted.
  const [audioEnabled, setAudioEnabled] = useState(false);
  // Why this browser cannot play this session's sound at all: no audio decoder for
  // what it is sent, or a High Performance Mac's AAC-ELD in a browser that decoded
  // it in neither form. Decided at `connected` where it can be, before any socket
  // opens, and otherwise when the format arrives. The menu greys its Audio button
  // with it, and the audio socket stays shut.
  const [audioBlock, setAudioBlock] = useState<AudioBlock | null>(null);
  // Why there is no sound, when there should be. One string, and what is behind it is
  // a decoder that refused or failed — what `audioBlock` knows in advance is not
  // among the possibilities, because such a session never opens the audio socket.
  // A refusal is
  // reported rather than worked around: the codec is the gateway's to choose and
  // there is no second representation to fall back to (audioPlayer.ts).
  const [audioError, setAudioError] = useState<string | null>(null);
  // What the sound actually is, from `audioFormat`, for the session card: which of
  // the two audio paths this target chose and at what shape. Null whenever no
  // player is up, which is every state the card already words for itself. The
  // `OpusHead` is deliberately not kept — only a decoder wants it, and it is built
  // by the time this is set.
  const [audioStream, setAudioStream] = useState<AudioStreamInfo | null>(null);
  // Whether this session offers the remote the browser's camera: the picker's
  // Camera tick, as `connected` reports it.
  const [canCamera, setCanCamera] = useState(false);
  // Whether the camera is plugged into the remote: the camera socket is open,
  // which a session with the tick does as it connects. This browser's camera is
  // opened only while the remote consumes it (`cameraStreaming`).
  const [cameraPlugged, setCameraPlugged] = useState(false);
  // Why the camera is not working, when the session offers it: no H.264
  // encoder or the target refusing the socket, which leave it unplugged, or the
  // browser's camera refusing to open, which leaves it plugged for the next try.
  // Named, never worked around — the gateway passes H.264 through and there is
  // no second codec to fall back to.
  const [cameraError, setCameraError] = useState<string | null>(null);
  // Whether the remote is consuming the camera right now — an application over
  // there has it open, and with it this browser's camera.
  const [cameraStreaming, setCameraStreaming] = useState(false);
  // The microphone, the camera's twin: whether the session offers it (the
  // picker's Microphone tick), whether it is plugged in — the mic socket is
  // open, which a session with the tick does as it connects — why it is not
  // working, and whether the remote is recording from it right now, which is
  // when this browser's microphone is open.
  const [canMic, setCanMic] = useState(false);
  const [micPlugged, setMicPlugged] = useState(false);
  const [micError, setMicError] = useState<string | null>(null);
  const [micStreaming, setMicStreaming] = useState(false);
  // Why this browser is showing nothing for a video target, or null.
  //
  // Kept apart from `connectError` because the session is fine — it is this client
  // that cannot decode what is arriving — and apart from `audioError` because of
  // what it costs. No audio decoder means silence beside a working desktop; no video
  // decoder means no desktop at all, so this needs a surface that stays up while
  // `status` is "connected", which the status overlay does not.
  const [videoError, setVideoError] = useState<string | null>(null);
  // The configuration string the video decoder this attachment holds was built
  // with, and whether the stream is the remote's own passed through or one the
  // gateway encoded — the card's Video row, and the counterpart of `audioStream`.
  //
  // Kept here as well as in the worker because they are two different uses of the
  // same fact: the worker configures a `VideoDecoder` with it, and this reports what
  // was configured. Emptied with the decoder itself in `clearDesktop`, so it never
  // describes a desktop that has ended.
  const [videoStream, setVideoStream] = useState<VideoStreamInfo | null>(null);
  // What an RDP host's pipeline has drawn with (`hostPicture`), for the card's
  // Host's picture row: null on any other session, and emptied with the desktop.
  const [hostPicture, setHostPicture] = useState<HostPicture | null>(null);
  // The render plan this session resolved to, from `connected`. Empty in the picker.
  const [renderPlan, setRenderPlan] = useState("");
  // Why the desktop has no picture, from `oversize`: past what a video stream
  // encodes. Null in the picker and at
  // every `connected`, until the gateway says otherwise.
  const [oversize, setOversize] = useState<HoldCause | null>(null);
  // Whether it is held, which is what input and focus follow.
  const held = oversize !== null;
  // What this session is speaking, from `connected`: the protocol and the target's
  // subtype where it has one. Empty in the picker, and read only by the card — no
  // behaviour hangs off it, because every capability that varies by subtype already
  // arrives as its own flag on the same message. See connectionLabel.ts.
  const [connection, setConnection] = useState("");
  // The remote's displays and which one it is sharing, as the remote last
  // reported them. Empty for every engine that cannot offer a choice, which is
  // what hides the picker rather than a separate capability flag: a list of one
  // is nothing to choose between either.
  //
  // Never written optimistically. A click sends a "selectDisplay" and the
  // checkmark moves only when the remote says it moved, so a refused selection
  // leaves the panel agreeing with what is on screen.
  const [displays, setDisplays] = useState<DisplayInfo[]>([]);
  const [activeDisplayId, setActiveDisplayId] = useState<number | null>(null);
  // Whether another display is shown beside this page's, in a tab of its own
  // (remotePoint.ts): a page showing the second display in a tab has the first
  // beside it for as long as it is shown at all, and the session's page has the
  // second while the remote lists it for a tab. A ref because the pointer
  // handlers read it at pointer rate.
  const besideRef = useRef(tabDisplay !== null);
  // Whether the remote reported itself as a Mac, which is the only thing that
  // decides whether a local Command chord stays Command or becomes remote
  // Control. Reset to false on every disconnect (see the "picker" case), because
  // a target that never reports makes the question moot and the last answer must
  // not carry over to it.
  const [remoteIsMac, setRemoteIsMac] = useState(false);
  const [macKeyOverridesEnabled, setMacKeyOverridesEnabled] = useState(
    readMacKeyOverridesPreference,
  );
  // A High Performance resize is settling — the gateway's `resizing`. Reset on
  // every connect and disconnect: a reattach mid-resize is told again.
  const [remoteResizing, setRemoteResizing] = useState(false);
  // A High Performance Mac's media stream has sent no picture of this display —
  // the gateway's `screenUnavailable`. Reset as `remoteResizing` is.
  const [screenUnavailable, setScreenUnavailable] = useState(false);
  // The Mac has said it sends no picture of this display at its size — the
  // gateway's `pictureWithheld`, which says why the screen is not available.
  // Reset as `remoteResizing` is.
  const [pictureWithheld, setPictureWithheld] = useState(false);
  // With it, whether the session passes the H.264 to this browser, which takes
  // the HEVC as well: the gateway's word, the display's tab's as much as the
  // canvas's, for the notice to suggest the HEVC.
  const [withheldHevc, setWithheldHevc] = useState(false);
  // The remote has said nothing for longer than its own beat allows — the
  // gateway's `hostSilent`. Reset at every attach and with the desktop: a
  // reattach while it holds is told again.
  const [hostSilent, setHostSilent] = useState(false);
  // The session's page is away from the gateway — the gateway's `pageAway`,
  // said to a display's tab alone. Reset with each display socket: one that
  // attaches while it holds is told again. Nothing is held back for it, since
  // the picture is live and input still lands where it shows.
  const [pageAway, setPageAway] = useState(false);
  // This page's own link to the gateway has stopped answering (linkWatch.ts).
  const [linkStopped, setLinkStopped] = useState(false);
  const linkWatchRef = useRef<LinkWatch | null>(null);
  // Either way the picture on screen is the last one that arrived, and what is
  // typed or clicked at it reaches nothing, now or all at once later. Input and
  // focus follow this as they follow a notice.
  const stalled = hostSilent || linkStopped;
  // Either notice is over the desktop, which is what input and focus follow: a
  // key or a click sent to a Mac whose picture is not on screen lands wherever
  // the display that comes back happens to put it.
  const covered = remoteResizing || screenUnavailable;
  // For what sends without a listener on the desktop: the menu's keys, which
  // stay in reach above either cover.
  const heldBackRef = useRef(covered || stalled);
  useEffect(() => {
    heldBackRef.current = covered || stalled;
  }, [covered, stalled]);
  // The floating menu is over the desktop, which it reports here (see
  // FloatingMenu). The desktop keeps painting and stops taking input: no
  // listener is attached at all, so the page keeps the keys — ⌘C and Ctrl+C
  // included — and the clipboard bridge lets go of the browser's own, which is
  // the only moment there is something on it that did not come from the remote.
  const [viewOnly, setViewOnly] = useState(false);
  // All three conditions, which the toolbar shows and the input effect obeys: a
  // Mac keyboard to translate from, a guest that is not a Mac to translate for,
  // and the user's consent. Off on a non-Mac host means the physical `code` goes
  // out untouched, which is what this client has always done.
  const macKeyOverridesActive =
    IS_MAC_HOST && macKeyOverridesEnabled && !remoteIsMac;
  // Read by the key handlers, which must not re-subscribe when it changes: a
  // teardown mid-chord would strand whatever is held.
  const macKeyOverridesActiveRef = useRef(macKeyOverridesActive);
  // The mirror of the condition above, and the whole of what turns the left Alt
  // key into Command: a keyboard with no Command key of its own, driving a Mac
  // that wants one (see altAsCommand.ts). No preference — a PC keyboard has no
  // use for the left Option key that is worth the control.
  const altAsCommandActive = !IS_MAC_HOST && remoteIsMac;
  const altAsCommandActiveRef = useRef(altAsCommandActive);
  // Read by the clipboard handlers, which must not re-subscribe — or push the
  // browser's clipboard a second time — to learn that the menu opened.
  const viewOnlyRef = useRef(viewOnly);
  // The last remote clipboard snapshot, whether fetched or pushed, and a
  // counter that ticks on every arrival. Fetching the same text twice must
  // still register as an answer, and a null-vs-string flag cannot express that.
  const [remoteClipboard, setRemoteClipboard] =
    useState<RemoteClipboard | null>(null);
  // What the automatic sync remembers of the last value each way (see
  // clipboardSync.ts). One object for the hook's life, read by handlers that
  // must not re-run when it changes.
  const [clipboardSync] = useState(() => new ClipboardSync());
  // Callers of `requestClipboard` waiting on the server's requested reply.
  // Unsolicited pushes update the snapshot and automatic sync but deliberately
  // leave these pending, so a push racing a panel open cannot masquerade as the
  // read that button requested.
  const clipboardWaitersRef = useRef<
    ((snapshot: ClipboardSnapshot | null) => void)[]
  >([]);
  // Panel sends waiting on the engine's `clipboardSent`, by the id each went
  // out with, and the id the next takes.
  const clipboardSendsRef = useRef(
    new Map<number, (outcome: ClipboardOutcome | null) => void>(),
  );
  const nextClipboardSendRef = useRef(1);

  // Either translation changing mid-session sweeps what is held: the codes that
  // went out under the old one are the codes the remote is holding, and the
  // handlers would otherwise release them under the new one.
  useEffect(() => {
    if (
      macKeyOverridesActiveRef.current === macKeyOverridesActive &&
      altAsCommandActiveRef.current === altAsCommandActive
    ) {
      return;
    }
    macKeyOverridesActiveRef.current = macKeyOverridesActive;
    altAsCommandActiveRef.current = altAsCommandActive;
    releaseKeysRef.current?.();
  }, [macKeyOverridesActive, altAsCommandActive]);

  // Persist the preference as it changes rather than in the toggle callback, so
  // the stored value follows the state whatever set it.
  useEffect(() => {
    try {
      localStorage.setItem(MAC_KEYS_KEY, macKeyOverridesEnabled ? "on" : "off");
    } catch {
      // Storage blocked: the preference still holds for this tab.
    }
  }, [macKeyOverridesEnabled]);

  useEffect(() => {
    viewOnlyRef.current = viewOnly;
  }, [viewOnly]);

  // Settle everyone waiting on a fetch. `null` means "no answer came". Sends
  // waiting on an answer are settled with it: whatever ends a fetch's wait
  // ends theirs, since the same engine owed both.
  const settleClipboardWaiters = useCallback(
    (snapshot: ClipboardSnapshot | null) => {
      const waiters = clipboardWaitersRef.current;
      clipboardWaitersRef.current = [];
      for (const settle of waiters) {
        settle(snapshot);
      }
      if (snapshot === null) {
        const sends = [...clipboardSendsRef.current.values()];
        clipboardSendsRef.current.clear();
        for (const settle of sends) {
          settle(null);
        }
      }
    },
    [],
  );

  const wsRef = useRef<WebSocket | null>(null);
  // The painter survives connection-effect reruns on the same canvas, so its
  // attachment epoch must survive them too. Otherwise both the old and new
  // effects start at one and a late old completion can acknowledge the new
  // socket. Starts and teardowns both advance it; no value is reused.
  const paintGenerationRef = useRef(0);
  // Releases every key the input effect has sent as pressed and clears the
  // Command translator with them. Set by that effect; called from here when the
  // translation rules change under a chord that is part way through — the guest
  // has already been told those keys are down, and the new rules would send the
  // releases for different codes.
  //
  // Keys only, deliberately: the mouse and the gesture layer have nothing to do
  // with which chord a Command means, and a held button or an in-flight pinch is
  // not the toolbar's business to cancel. Focus loss is the case that releases
  // everything.
  const releaseKeysRef = useRef<(() => void) | null>(null);
  // The same arrangement for the other direction the chrome reaches into a chord:
  // a shortcut the SPA took for itself, with Command in it. Set by the input
  // effect, called by the toolbar. Null while nothing is subscribed, which is also
  // when there is no chord to unwind.
  const localShortcutRef = useRef<(() => void) | null>(null);
  // Kept in a ref (not just state) so input handlers read the latest size
  // without re-subscribing.
  const sizeRef = useRef<RemoteSize | null>(null);
  // The touch pinch-zoom/pan state, shared by the repaint paths (connection
  // effect) and the gesture handlers (input effect). Inert on desktop.
  const viewRef = useRef<TouchViewState>({ zoom: 1, pan: { x: 0, y: 0 } });
  // CSS pixels of canvas covered along the bottom edge by the docked soft
  // keyboard (0 when it's closed or floating). Read by every applyCanvasCss
  // call and by the gesture layer's visible-bounds math. Only meaningful on
  // touch — the non-pinch branch scrolls natively.
  const bottomInsetRef = useRef(0);
  // Lets the takeOver/retry callbacks reach into the connection driver that
  // lives inside the effect below.
  const startRef = useRef<((force: boolean) => void) | null>(null);
  // The same way in for a tab giving its display up.
  const releaseTabRef = useRef<(() => void) | null>(null);
  // Whether this window drives the remote's size — the session's `resize`, off
  // on a pinch-zoom device whatever the target allows (see CAN_PINCH_ZOOM).
  // There is no client-side mode beside it: the gateway names the policy on
  // `connected` and this client obeys. A ref because the viewport sender lives
  // inside the connection effect and must not re-subscribe when it changes.
  const followWindowRef = useRef(false);
  // Whether the remote takes a trackpad's gestures as a Mac's own, from
  // `remoteOs`, which a display's own tab hears too. A ref for the same reason: the input listeners read it.
  const takesGesturesRef = useRef(false);

  // Open and close the audio socket from outside the connection effect, which is
  // where the toggle lives. A ref rather than state for the same reason `startRef` is
  // one: the effect owns the sockets, and everything else only asks it to act.
  const audioSocketRef = useRef<{
    open: () => void;
    close: () => void;
  } | null>(null);

  // The camera sender, while one is live, and the way to a camera socket URL.
  // The sender itself lives *outside* the connection effect — it owns a device
  // and an encoder, not the session socket — but the claim token lives inside
  // it, so the effect publishes a URL getter `startCamera` reads.
  const cameraSenderRef = useRef<CameraSender | null>(null);
  const cameraUrlRef = useRef<(() => string | null) | null>(null);
  // Bumped by every stop, so a sender still being built can tell it has been
  // overtaken — by a target switch or the session ending — and put itself
  // straight down.
  const cameraGenerationRef = useRef(0);
  // The generation of a sender still being built (its encoder support check),
  // or null when none is. What keeps a second `connected` from starting a
  // second sender while the first is unresolved — `cameraSenderRef` cannot,
  // because it is only set once the build finishes.
  const cameraPendingRef = useRef<number | null>(null);
  // A camera socket's reopening after it closed by itself, and the way to it
  // from the sender's own callbacks.
  const cameraReplugRef = useRef<Replug>({
    timer: undefined,
    delay: REPLUG_FIRST_MS,
  });
  const startCameraRef = useRef<() => void>(() => {});

  // Unplug the camera, idempotently: the sender's own `onStopped` also lands
  // here, so a server-side close and the session ending meet at one place.
  const stopCamera = useCallback(() => {
    cameraGenerationRef.current += 1;
    // A build still in flight is overtaken by the bump above and stops itself
    // on arrival; clearing the pending mark is what lets the next one start.
    cameraPendingRef.current = null;
    clearTimeout(cameraReplugRef.current.timer);
    const sender = cameraSenderRef.current;
    cameraSenderRef.current = null;
    sender?.stop();
    setCameraPlugged(false);
    setCameraStreaming(false);
  }, []);

  // Plug the camera into the remote, for a session started with the picker's
  // Camera tick: called on its `connected`, and a no-op while a sender is live
  // or being built, so a reattach that finds one keeps it.
  //
  // Opening the socket is the whole of the plug — its first message announces
  // what the encoder will produce, and the gateway plugs a virtual camera into
  // the remote on its arrival. Nothing here opens this browser's camera: the
  // sender does when an application on the remote opens the plugged one, and
  // closes it when that application lets go.
  const startCamera = useCallback(() => {
    const url = cameraUrlRef.current?.();
    if (!url || cameraSenderRef.current || cameraPendingRef.current !== null) {
      return;
    }
    setCameraError(null);
    const generation = cameraGenerationRef.current;
    cameraPendingRef.current = generation;
    void startCameraSender(url, {
      onStopped: (reason) => {
        // A sender put down for being overtaken must not touch the live
        // state: the generation it belonged to is over.
        if (cameraGenerationRef.current !== generation) {
          return;
        }
        // The sender is already stopped; what is left is the state saying so.
        // `stopCamera` is safe here — its `stop` finds nothing to do.
        stopCamera();
        if (reason) {
          setCameraError(reason);
        } else {
          scheduleReplug(cameraReplugRef.current, () =>
            startCameraRef.current(),
          );
        }
      },
      onStreaming: (streaming) => {
        if (cameraGenerationRef.current === generation) {
          setCameraStreaming(streaming);
          if (streaming) {
            cameraReplugRef.current.delay = REPLUG_FIRST_MS;
          }
        }
      },
      onCaptureError: (reason) => {
        if (cameraGenerationRef.current === generation) {
          setCameraError(reason);
        }
      },
    }).then(
      (sender) => {
        if (cameraPendingRef.current === generation) {
          cameraPendingRef.current = null;
        }
        // Overtaken while the support check ran — a target switch, an
        // unmount. The session it belonged to is over.
        if (cameraGenerationRef.current !== generation) {
          sender.stop();
          return;
        }
        cameraSenderRef.current = sender;
        setCameraPlugged(true);
      },
      (e: unknown) => {
        if (cameraPendingRef.current === generation) {
          cameraPendingRef.current = null;
        }
        if (cameraGenerationRef.current === generation) {
          setCameraError(
            e instanceof Error ? e.message : t("session.noCamera"),
          );
        }
      },
    );
  }, [stopCamera]);
  startCameraRef.current = startCamera;

  // The microphone sender, with the camera's refs and guards.
  const micSenderRef = useRef<MicSender | null>(null);
  const micUrlRef = useRef<(() => string | null) | null>(null);
  const micGenerationRef = useRef(0);
  const micPendingRef = useRef<number | null>(null);
  const micReplugRef = useRef<Replug>({
    timer: undefined,
    delay: REPLUG_FIRST_MS,
  });
  const startMicRef = useRef<() => void>(() => {});

  const stopMic = useCallback(() => {
    micGenerationRef.current += 1;
    micPendingRef.current = null;
    clearTimeout(micReplugRef.current.timer);
    const sender = micSenderRef.current;
    micSenderRef.current = null;
    sender?.stop();
    setMicPlugged(false);
    setMicStreaming(false);
  }, []);

  // Plug the microphone into the remote, for a session started with the
  // picker's Microphone tick: `startCamera`'s twin, guard for guard. Nothing
  // here opens this browser's microphone: the sender does when an application
  // on the remote starts recording, and closes it when the recording ends.
  const startMic = useCallback(() => {
    const url = micUrlRef.current?.();
    if (!url || micSenderRef.current || micPendingRef.current !== null) {
      return;
    }
    setMicError(null);
    const generation = micGenerationRef.current;
    micPendingRef.current = generation;
    void startMicSender(url, {
      onStopped: (reason) => {
        if (micGenerationRef.current !== generation) {
          return;
        }
        stopMic();
        if (reason) {
          setMicError(reason);
        } else {
          scheduleReplug(micReplugRef.current, () => startMicRef.current());
        }
      },
      onStreaming: (streaming) => {
        if (micGenerationRef.current === generation) {
          setMicStreaming(streaming);
          if (streaming) {
            micReplugRef.current.delay = REPLUG_FIRST_MS;
          }
        }
      },
      onCaptureError: (reason) => {
        if (micGenerationRef.current === generation) {
          setMicError(reason);
        }
      },
    }).then(
      (sender) => {
        if (micPendingRef.current === generation) {
          micPendingRef.current = null;
        }
        if (micGenerationRef.current !== generation) {
          sender.stop();
          return;
        }
        micSenderRef.current = sender;
        setMicPlugged(true);
      },
      (e: unknown) => {
        if (micPendingRef.current === generation) {
          micPendingRef.current = null;
        }
        if (micGenerationRef.current === generation) {
          setMicError(
            e instanceof Error ? e.message : t("session.noMicrophone"),
          );
        }
      },
    );
  }, [stopMic]);
  startMicRef.current = startMic;

  // The engine's latest pointer state, and where the touch gesture layer's
  // virtual pointer sits (null while a hardware mouse is driving). Both are
  // refs: they are pushed straight to the DOM by syncCursor, and no React
  // output depends on them — pointer motion must not re-render.
  const cursorRef = useRef<RemoteCursor | null>(null);
  const touchCursorRef = useRef<Point | null>(null);

  // Re-apply the pointer to the DOM. Called whenever the shape, the virtual
  // pointer position, or the canvas geometry (resize, zoom, pan, dpr) changes.
  //
  // Coalesced to one paint per frame, at the frame boundary: `paintCursor`
  // reads the canvas rect, and its callers — a pinch's applyView above all —
  // have usually just written canvas styles, so an inline read was a forced
  // layout per gesture event. A rAF callback runs after the writes and before
  // the paint, so nothing on screen ever shows the deferral.
  const cursorSyncArmed = useRef(false);
  const syncCursor = useCallback(() => {
    if (cursorSyncArmed.current) {
      return;
    }
    cursorSyncArmed.current = true;
    requestAnimationFrame(() => {
      cursorSyncArmed.current = false;
      paintCursor(
        {
          overlay: overlayRef.current,
          canvas: canvasRef.current,
          pointer: pointerRef.current,
        },
        sizeRef.current,
        cursorRef.current,
        touchCursorRef.current,
      );
    });
  }, [canvasRef, overlayRef, pointerRef]);

  // The overlay's pointer is set only from here, so the X of a session that
  // has no shape yet needs one paint that no message prompts.
  useEffect(() => {
    syncCursor();
  }, [syncCursor]);

  // The composition the canvas presents, while a Mac's mixed-density combined
  // view is on screen (mosaic.ts); null otherwise.
  const mosaicViewRef = useRef<MosaicView | null>(null);

  // The single choke point for everything sent to the server, including the
  // touch gesture layer's synthesized events. Pointer motion is coalesced here
  // while the socket is backed up; see `createSender`. Every position is taken
  // on the canvas as presented, so a composed one goes back into the Mac's
  // framebuffer here, once, for the mouse and the gestures alike.
  const sendRef = useRef(
    mosaicSender(
      createSender(() => wsRef.current),
      () => mosaicViewRef.current,
    ),
  );

  // The audio context, from the click that enabled audio until the decoder is built
  // around it, and null after that — the player owns it from then on. Two refs
  // rather than one because they are created a round trip apart and for different
  // reasons: the context has to be born inside the gesture, and the decoder cannot
  // exist until `audioFormat` says what to decode.
  const audioContextRef = useRef<AudioContext | null>(null);
  const audioPlayerRef = useRef<AudioPlayer | null>(null);

  // Give up the audio hardware, telling the server nothing.
  //
  // Separate from the toggle because most of the ways audio ends are not the user
  // deciding: the target disconnected, the socket dropped, another browser took the
  // session. In all of those the gateway has already stopped, so a message back
  // would be answering a question nobody asked — and on a closed socket it would go
  // nowhere anyway.
  const releaseAudio = useCallback(() => {
    // Exactly one of these holds the context, which is what keeps this from calling
    // `close()` on an already-closed one.
    audioPlayerRef.current?.close();
    audioPlayerRef.current = null;
    void audioContextRef.current?.close();
    audioContextRef.current = null;
    // The card describes the player, so it goes with it: a format left behind would
    // have the row naming a codec nothing is decoding.
    setAudioStream(null);
  }, []);

  // The connection driver: claim -> WebSocket -> render, with auto-reconnect.
  useEffect(() => {
    let disposed = false;
    // The session socket: the claim's, carrying everything but the picture. None
    // on a page showing a display in a tab of its own.
    let ws: WebSocket | null = null;
    // The display socket: the picture, its size and pointer, and the paint
    // acknowledgments that pace it (src/ws.rs). Opened beside the session socket,
    // and on a page showing a display in a tab of its own, alone — input then
    // goes on it too.
    let displayWs: WebSocket | null = null;
    // Sound has a socket of its own, so that it never queues behind a picture — see
    // src/ws.rs. Opening it *is* the subscription; there is no message for audio.
    let audioWs: WebSocket | null = null;
    // A Mac's `audioFormat` held until the page's sound question is answered.
    let awaitedAudioFormat: Extract<
      ControlMsg,
      { type: "audioFormat" }
    > | null = null;
    // The claim the sockets attach with, kept so audio can be opened and closed at any
    // point in the session rather than only when the session socket is built.
    let session: string | null = null;
    // The parse→decode→paint path — the video decoder and the batch draw loop — runs in a worker that owns this canvas's bitmap, so a
    // batch neither draws nor reaches the screen through this thread's input and
    // React work (desktopPainterWorker.ts says what that is and is not worth). This
    // effect only posts to it; the worker itself outlives the effect (see
    // desktopPainter.ts), and `bind` points its callbacks at this run. It is
    // asked for each time, of the canvases mounted then: a session's end may
    // take the worker and its canvases, and the next session's painter is
    // another, bound in its turn. `bound` is the one bound last, which a clear
    // goes to rather than building a worker to clear.
    let bound: DesktopPainter | null = null;
    const painter = (): DesktopPainter | null => {
      const next =
        canvasRef.current && graphicsRef.current
          ? desktopPainterFor(canvasRef.current, graphicsRef.current)
          : null;
      if (next && next !== bound) {
        next.bind(handlers);
        bound = next;
      }
      return next;
    };
    // Resizes in flight to the worker, by sequence number. The state half of a
    // resize — the CSS box, `size`, the cursor — waits for the worker's echo
    // (see `onResized` in desktopPainter.ts for why), and `clearDesktop`
    // abandons whatever is pending so a late echo cannot resurrect a size the
    // attachment it belonged to has already left behind.
    let resizeSeq = 0;
    // The gateway's latest word on `screenUnavailable`, numbered. The notice
    // goes up on arrival, and comes down only when the paint worker has drawn
    // the picture sent ahead of that word (`mark`, `onReached`): the picture
    // is still in the worker's queue when the word arrives, and lifting the
    // notice then would show the old display or an empty canvas. A later word
    // or a new display socket takes a new number, so a late echo lifts nothing.
    let unavailableSeq = 0;
    const screenUnavailableSaid = (active: boolean) => {
      unavailableSeq += 1;
      const p = painter();
      if (active || !p) {
        setScreenUnavailable(active);
      } else {
        p.mark(unavailableSeq);
      }
    };
    // Each queued resize with the composition it presents, so the two are
    // presented together.
    const pendingResizes = new Map<
      number,
      { size: RemoteSize; view: MosaicView | null }
    >();
    // The queued resize whose presentation ends a hold: the `oversize` without a
    // cause comes behind the resize that brought the desktop within, and the
    // notice stays up until that size is on the canvas, or the held desktop,
    // which a Mac's own picture goes on painting under it, would show for a
    // moment with input mapped to it.
    let releaseAt: number | null = null;
    const release = () => {
      releaseAt = null;
      setOversize(null);
    };
    // The regions of the last `mosaic`, and the framebuffer the last `resize`
    // named: what a composition is recomputed from when either changes, or when
    // this window moves to a display of another density.
    let mosaicRegions: MosaicRegion[] | null = null;
    // A `mosaic` whose resize is still to come, adopted with that resize.
    let stagedMosaic: MosaicRegion[] | null | undefined;
    let framebufferSize: RemoteSize | null = null;
    // The worker outlives socket reconnects, so a completion can return after
    // the socket that posted its frame has died. A generation travels through
    // the worker with each batch; only the live generation may acknowledge on
    // the live socket. Batch sequences alone are insufficient because each new
    // attachment starts them over.
    let paintSocket: WebSocket | null = null;
    const handlers: PainterHandlers = {
      onVideoError: setVideoError,
      // A repaint is what re-announces the stream's format and arms a keyframe on
      // it (`reset_render` in src/encode.rs). Logged rather than
      // shown — the recovery is a frame away and nothing asked the person for it.
      onVideoNeedsKeyframe: (reason) => {
        console.warn(`video: ${reason}; asking for a repaint`);
        sendRef.current({ type: "refresh" });
      },
      onPainted: (sequence, generation, queuedMs, drawMs) => {
        sendPaintAck(
          paintGenerationRef,
          generation,
          paintSocket,
          displayWs,
          sequence,
          queuedMs,
          drawMs,
        );
      },
      onResized: (seq) => {
        const applied = pendingResizes.get(seq);
        if (applied) {
          pendingResizes.delete(seq);
          presentResize(applied.size, applied.view);
          if (releaseAt !== null && seq >= releaseAt) {
            release();
          }
        }
      },
      onReached: (seq) => {
        if (seq === unavailableSeq) {
          setScreenUnavailable(false);
        }
      },
    };
    painter();
    // The session's picture is over, its clear posted: what it alone loaded goes,
    // and a worker that goes takes the canvases with it, the next session
    // painting on new ones. Every way a session leaves this page comes here: the
    // picker, a takeover, and the page leaving the session.
    // Every engine numbered up to this has ended, as the last `picker` said. The
    // display socket outlives a session and is not ordered against the session
    // socket, so an ended engine's format or picture start can arrive after its
    // `picker`; numbered by its engine, it is told from the next session's, and
    // must load nothing again.
    let endedEngines = 0;
    // The outlines of wlshare's marks, over the canvas and none of its picture.
    const regionMarks = createRegionMarks(
      domMarkLayer(() => marksRef.current),
      () => sizeRef.current,
    );
    const endPicture = () => {
      if (bound?.endSession()) {
        bound = null;
        setCanvasGeneration((generation) => generation + 1);
      }
    };
    let retryTimer: ReturnType<typeof setTimeout> | undefined;
    let attempts = 0;

    // Drop any retained framebuffer. Every interstitial (connecting,
    // reconnecting, busy, taken over) and the picker fully hide the canvas
    // behind a solid overlay, and the desktop is always rebuilt from a full
    // repaint (the server's Refresh) on the next connect — so there is nothing
    // worth keeping behind the overlay, and holding stale pixels would only
    // flash on the way back.
    const clearDesktop = () => {
      regionMarks.clear();
      sizeRef.current = null;
      mosaicViewRef.current = null;
      mosaicRegions = null;
      stagedMosaic = undefined;
      framebufferSize = null;
      setSize(null);
      // A resize still waiting on its echo belongs to the attachment this is
      // ending; letting it land later would resurrect that desktop's size
      // under the next one's overlay.
      pendingResizes.clear();
      releaseAt = null;
      // Pointer ownership is per-engine: the next target may well composite
      // its own cursor, so drop back to the X until it says otherwise. A
      // reattach to the same engine gets the shape replayed.
      cursorRef.current = null;
      touchCursorRef.current = null;
      // One message: the worker zeroes the canvas bitmap it owns and drops the
      // decoder with it. The next attachment starts its stream from a keyframe.
      bound?.clear();
      // The decoder went with it, so what the card says about it goes too. The
      // next attachment re-announces its stream, and what its host drew with.
      setVideoStream(null);
      setHostPicture(null);
      // Sound's own socket goes with this one. The gateway would keep the
      // subscription alive across a reattach — it belongs to the claim now — but this
      // browser cannot: rebuilding a decoder needs an AudioContext, and a context
      // built outside a gesture is the thing iOS Safari suspends with no way back. So
      // the next `connected` starts from off, and getting it back is a click.
      releaseAudio();
      closeAudioSocket();
      setAudioEnabled(false);
      syncCursor();
    };

    // `reason` is what went wrong, when the caller knows: shown once the retries
    // have stopped explaining themselves (see `ATTEMPTS_BEFORE_REPORTING`), and the
    // retries carry on either way — a laptop that was asleep for ten minutes still
    // has to recover by itself, which is what retrying forever is for. What was
    // wrong was never the retrying; it was that "Reconnecting…" was the only thing
    // anybody was ever told, so a server answering 502 and a slow network looked
    // identical for as long as you cared to watch.
    const scheduleRetry = (reason?: string) => {
      if (disposed) {
        return;
      }
      clearDesktop();
      setStatus("reconnecting");
      if (reason && attempts >= ATTEMPTS_BEFORE_REPORTING) {
        setConnectError(reason);
      }
      const delay = Math.min(1000 * 2 ** attempts, MAX_RETRY_DELAY_MS);
      attempts += 1;
      retryTimer = setTimeout(() => void connect(false), delay);
    };

    // Claim the session slot. Returns the token, "busy" when another browser
    // holds the slot (409), "unauthorized" when the login is gone (401), or the
    // reason it failed — which the caller reports rather than swallowing.
    const claim = async (
      force: boolean,
    ): Promise<string | "busy" | "unauthorized" | ClaimFailure> => {
      const res = await postClaim(force);
      if ("failure" in res) {
        return res.failure;
      }
      if (res.status === 409) {
        return "busy";
      }
      if (res.status === 401) {
        return "unauthorized";
      }
      // Not retryable, and this is the case that hurt most: a gateway answering
      // 502 or 500 was reported as a connection problem forever, with the status
      // code visible nowhere.
      if (!res.ok) {
        return {
          reason: t("session.answered", { status: res.status }),
          retryable: false,
        };
      }
      try {
        const { sessionId } = (await res.json()) as { sessionId: string };
        return sessionId;
      } catch {
        return {
          reason: t("session.unreadable"),
          retryable: false,
        };
      }
    };

    // An attempt that did not open a session. One place for it, so the rule about
    // what is worth waiting for is written once: a failure that could pass is
    // retried, and one the server has already decided is said and left alone —
    // retrying that is what made a definite answer look like weather.
    const failed = (failure: ClaimFailure) => {
      if (failure.retryable) {
        scheduleRetry(failure.reason);
        return;
      }
      clearDesktop();
      setConnectError(failure.reason);
      // Not left as "connecting"/"reconnecting": nothing is, and saying so is the
      // whole point — the reason is shown beside a Retry button instead of under a
      // status that promises an attempt nobody is making.
      setStatus(failure.stale ? "stale" : "failed");
    };

    // A page showing a display in a tab of its own claims nothing — a claim would
    // take the session from the tab that holds it — and opens that display's
    // socket. Every other page claims the session.
    const connect = async (force: boolean) => {
      if (disposed) {
        return;
      }
      if (tabDisplay !== null) {
        const tab = await tabId();
        if (!disposed) {
          openDisplay(tabDisplay, { id: tab, takeover: force });
        }
        return;
      }
      await claimAndOpen(force);
    };

    // Claim the session slot, then open the WebSocket with the token.
    const claimAndOpen = async (force: boolean) => {
      const claimed = await claim(force);
      if (disposed) {
        return;
      }
      if (claimed === "busy") {
        clearDesktop();
        // Whatever the last attempt failed with is not why this one stopped: the slot
        // is simply somebody else's, which the status says on its own.
        setConnectError(null);
        setStatus("busy");
        return;
      }
      if (claimed === "unauthorized") {
        onUnauthorized(); // unmounts this hook's component
        return;
      }
      if (typeof claimed !== "string") {
        failed(claimed);
        return;
      }
      sessionStorage.setItem(SESSION_KEY, claimed);
      open(claimed);
    };

    // Viewport reports (dynamic resize), deduped per connection: a resize that
    // settles on the same size sends nothing. One gate: nothing goes out unless
    // the target handed its size to this window — an engine drops the request
    // otherwise, and there is no manual control that could ask for one.
    let lastViewport: { w: number; h: number } | null = null;
    const sendViewport = () => {
      if (!ws || ws.readyState !== WebSocket.OPEN) {
        return;
      }
      if (!followWindowRef.current) {
        return;
      }
      const msg = viewportMsg(windowSize());
      if (
        lastViewport &&
        lastViewport.w === msg.w &&
        lastViewport.h === msg.h
      ) {
        return;
      }
      lastViewport = { w: msg.w, h: msg.h };
      sendRef.current(msg);
    };
    // A tablet's one size request, sent once on `connected`; rotations do not
    // revise it. The session opened at it where the engine states an opening
    // size, and is asked for it here where it does not. A phone sends nothing: the
    // picker offers it only sizes the desktop keeps.
    const sendMobileSize = () => {
      if (!ws || ws.readyState !== WebSocket.OPEN) {
        return;
      }
      const guest = mobileGuestSize();
      if (guest) {
        sendRef.current(viewportMsg(guest));
      }
    };
    // The density of the screen this window is on, deduped the same way. It is all
    // that is acted on mid-session — an RDP target that allows resize matches it,
    // and re-sending an unchanged value would be a full RDP reactivation for
    // nothing — and the window's size is `viewport`'s to report. The size rides
    // along so the message stays the shape `connect` carries, where it is what the
    // session opens at.
    let lastHostDisplay: number | null = null;
    // Which display the remote is sharing, as its last `displays` reported it.
    // Only so a switch can be told from the first list of a session.
    let sharedDisplay: number | null = null;
    const sendHostDisplay = () => {
      const msg = hostDisplayMsg();
      // Recorded before either guard below, and whether or not it is sent: the
      // menu shows this number, and a density this screen has that the remote
      // does not is exactly what someone reading it is trying to see.
      setHostScale(msg.scale);
      // A tab of its own states its screen on its display's socket, the one
      // socket it has: a display that is a connection of its own takes its
      // density from the window it is shown in.
      const socket = tabDisplay === null ? ws : displayWs;
      if (!socket || socket.readyState !== WebSocket.OPEN) {
        return;
      }
      if (lastHostDisplay === msg.scale) {
        return;
      }
      lastHostDisplay = msg.scale;
      sendRef.current(msg);
    };

    const dispatchControl = (text: string) => {
      let msg: ControlMsg;
      try {
        msg = JSON.parse(text) as ControlMsg;
      } catch {
        return;
      }
      // An ended engine's format or start, late on the display socket, starts
      // nothing (`endedEngines`).
      if (
        (msg.type === "videoFormat" ||
          msg.type === "graphicsStart" ||
          msg.type === "standardStart" ||
          msg.type === "tilesStart" ||
          msg.type === "regionFormat" ||
          msg.type === "regionEnd" ||
          msg.type === "regionMark") &&
        msg.engine <= endedEngines
      ) {
        return;
      }
      handleControlMsg(msg);
    };

    const closeDisplay = () => {
      if (displayWs) {
        const old = displayWs;
        displayWs = null; // silence its onclose before closing
        if (paintSocket === old) {
          paintSocket = null;
        }
        if (tabDisplay !== null) {
          wsRef.current = null;
        }
        old.close();
      }
    };

    // A display socket closed.
    const displayClosed = (socket: WebSocket, code: number) => {
      if (disposed || displayWs !== socket) {
        return; // superseded by a newer connection
      }
      displayWs = null;
      if (paintSocket === socket) {
        paintSocket = null;
      }
      if (tabDisplay !== null) {
        tabClosed(tabDisplay, code);
        return;
      }
      // The session's picture went with its socket, so the session socket goes
      // too, and the reattach brings both back — the one path that rebuilds what
      // a socket that held nothing needs. An eviction is the session socket's
      // to report.
      if (code !== CLOSE_EVICTED) {
        ws?.close();
      }
    };

    // Why the display a tab of its own shows is not available, by the code its
    // socket closed with; null for a close worth reconnecting after.
    const unavailableReason = (display: number, code: number) => {
      switch (code) {
        case CLOSE_INVALID:
          return t("session.tab.noSession");
        case CLOSE_EVICTED:
        case CLOSE_UNSUPPORTED:
          return t("session.tab.notShown", { display });
        default:
          return null;
      }
    };

    // The socket of the display a tab of its own shows closed.
    const tabClosed = (display: number, code: number) => {
      wsRef.current = null;
      // Another tab shows this display, or took it from this one, as a claim
      // holds or takes the session: this tab takes it only when asked to.
      if (code === CLOSE_IN_USE || code === CLOSE_TAKEN) {
        clearDesktop();
        // Nothing reconnects from here, so the tab holds nothing it decoded with.
        endPicture();
        setConnectError(null);
        setStatus(code === CLOSE_IN_USE ? "busy" : "takenOver");
        return;
      }
      const reason = unavailableReason(display, code);
      if (reason === null) {
        scheduleRetry();
        return;
      }
      // Nothing to wait for: opening it again is the Retry.
      clearDesktop();
      endPicture();
      setConnectError(reason);
      setStatus("unavailable");
    };

    // The window a tab of its own shows its display in, deduped like the session's
    // viewport: the display follows it on a session that follows the window, and
    // the gateway drops it on one that does not. Not on a pinch-zoom client, which
    // never lets its window reach the remote.
    let lastTabViewport: { w: number; h: number } | null = null;
    const sendTabViewport = () => {
      if (
        tabDisplay === null ||
        CAN_PINCH_ZOOM ||
        !displayWs ||
        displayWs.readyState !== WebSocket.OPEN
      ) {
        return;
      }
      const msg = viewportMsg(windowSize());
      if (lastTabViewport?.w === msg.w && lastTabViewport.h === msg.h) {
        return;
      }
      lastTabViewport = { w: msg.w, h: msg.h };
      displayWs.send(JSON.stringify(msg));
    };

    // The display socket the gateway has said something on. A tab's display is
    // up from then: a socket it refuses opens too, and closes straight after with
    // the reason.
    let attachedSocket: WebSocket | null = null;

    // One message on display socket `socket`, whose batches carry `generation`.
    const displayMessage = (
      socket: WebSocket,
      generation: number,
      data: unknown,
    ) => {
      if (disposed || displayWs !== socket) {
        return;
      }
      if (attachedSocket !== socket) {
        attachedSocket = socket;
        tabAttached();
      }
      if (typeof data === "string") {
        dispatchControl(data);
      } else if (data instanceof ArrayBuffer) {
        // Sound is on its own socket, so this one carries batches and nothing
        // else; the worker still reads the kind byte rather than assuming it.
        painter()?.draw(data, generation);
      }
    };

    // The gateway let a tab's display socket in: the display is up, and told the
    // window it is shown in.
    const tabAttached = () => {
      if (tabDisplay === null) {
        return;
      }
      setStatus("connected");
      setMode("desktop");
      lastHostDisplay = null;
      sendHostDisplay();
      lastTabViewport = null;
      sendTabViewport();
    };

    // A display's socket, which carries no claim: the gateway lets it in by the
    // login cookie this browser carries (src/session.rs, `attach_display`).
    const openDisplay = (
      display: number,
      tab: { id: string; takeover: boolean } | null = null,
    ) => {
      const socket = new WebSocket(gatewayDisplaySocketUrl(display, tab));
      const generation = advancePaintGeneration(paintGenerationRef);
      // A new socket carries no ended engine's start, and may be to a gateway
      // that came back numbering its engines from one again.
      endedEngines = 0;
      // What a display socket says of its picture starts over with the socket,
      // here and not at the session socket's `connected`: the two sockets are
      // not ordered against each other, and a reattach's replay of either word
      // can arrive ahead of that `connected`.
      unavailableSeq += 1;
      setRemoteResizing(false);
      setScreenUnavailable(false);
      setPictureWithheld(false);
      setPageAway(false);
      paintSocket = socket;
      socket.binaryType = "arraybuffer";
      displayWs = socket;
      if (tabDisplay !== null) {
        // The input made over this page goes on its one socket.
        wsRef.current = socket;
      }
      socket.onclose = (ev) => displayClosed(socket, ev.code);
      // Binary frames go straight to the paint worker, buffer transferred, in
      // arrival order — postMessage order *is* the draw order, so the promise
      // queue that used to hold draws and draw-ordered control messages in
      // line on this thread lives in the worker now. The control messages
      // whose effects touch what draws touch still keep their place there:
      // `resize` and `videoFormat` post commands behind the frames already
      // sent, and `picker` posts `clear` the same way (see
      // desktopPainterWorker.ts for why the clear must hold its place too).
      // Their *state* halves run on arrival now rather than behind the
      // backlog, which is fine because every mode they switch to hides the
      // canvas behind an overlay until the worker's queue has caught up.
      // Everything else always ran on arrival: a cursor shape or a clipboard
      // answer gains nothing by queueing behind the worker's draws.
      //
      // Ownership is checked at dispatch — a superseded socket keeps firing
      // `onmessage` until its close lands, and its frames and control messages
      // must not reach the new attachment's worker or state. That check is
      // also what lets the worker run on order alone: a dead socket's frames
      // stop being posted before `clearDesktop` posts the clear that ends
      // their attachment, so nothing can arrive there out of place.
      socket.onmessage = (ev) => displayMessage(socket, generation, ev.data);
    };

    const open = (sessionId: string) => {
      session = sessionId;
      // The URL names this window's screen and what its decoder takes, so a
      // reattach that has to start the session over can start it for them — the
      // attach happens before this client could send anything.
      const socket = new WebSocket(
        gatewaySocketUrl("/ws", sessionId, {
          screen: hostDisplayMsg(),
          appleMedia: decodesAppleMedia(),
          pageHevc: runnableDecoders().hevc,
          hevcColour: keepsHevcColour(),
          rdpGraphics: composesRdpGraphics(),
          rdpH264: decodesRdpH264(),
          rdpVideo: decodesRdpVideo(),
          tightMemory: tightMemory(),
        }),
      );
      ws = socket;
      wsRef.current = socket;
      // Opened together; the gateway holds the picture for the display's socket
      // when it is the slower of the two.
      openDisplay(FIRST_DISPLAY);

      socket.onopen = () => {
        if (disposed || ws !== socket) {
          return;
        }
        setStatus("connected");
        // Told again by a gateway whose engine still finds its host silent.
        setHostSilent(false);
        // The viewport is (re)sent from the `connected` handler, once the
        // protocol is known — a running RDP engine must not be resized by an
        // automatic report fired blindly on reconnect.
        lastViewport = null;
      };
      socket.onclose = (ev) => {
        if (disposed || ws !== socket) {
          return; // superseded by a newer connection
        }
        ws = null;
        wsRef.current = null;
        closeDisplay();
        // Before either branch below: the link that owed us a clipboard reply
        // is gone, so fail any fetch now rather than leaving the button on
        // "Fetching…" until its timeout expires for an answer that cannot come.
        settleClipboardWaiters(null);
        if (ev.code === CLOSE_EVICTED) {
          clearDesktop();
          // The session goes on in another browser, and this page may be left on
          // "taken over" for good: a take-back starts its picture over.
          endPicture();
          setStatus("takenOver");
          return;
        }
        // Anything else — network drop, server restart, stale token (4000) —
        // goes through the reclaim + reconnect path. (An engine that ends no
        // longer closes the socket; the server returns it to the picker.)
        scheduleRetry();
      };
      // Text only: the picture is the display socket's.
      socket.onmessage = (ev) => {
        if (disposed || ws !== socket || typeof ev.data !== "string") {
          return;
        }
        dispatchControl(ev.data);
      };
    };

    // Sound arrives on its own socket, so nothing it does can be delayed by a repaint
    // and nothing it does can delay one. No promise queue either, unlike the messages
    // above: there is nothing here to keep in order with a frame draw, and the packets
    // are handed straight to WebCodecs, which decodes off-thread and calls back.
    // The only control message this socket carries. Anything else is a gateway that
    // has changed under this build.
    const handleAudioControl = (text: string) => {
      let msg: ControlMsg;
      try {
        msg = JSON.parse(text) as ControlMsg;
      } catch {
        return;
      }
      if (msg.type === "audioFormat") {
        startAudio(msg);
      }
    };

    const handleAudioFrame = (data: ArrayBuffer) => {
      if (binaryFrameKind(data) !== "audio") {
        return;
      }
      const frame = decodeAudioFrame(data);
      if (frame?.gap) {
        audioPlayerRef.current?.gap();
      }
      if (frame && frame.packets.length > 0) {
        audioPlayerRef.current?.push(frame.packets);
      }
    };

    const handleAudioMessage = (data: unknown) => {
      if (typeof data === "string") {
        handleAudioControl(data);
      } else if (data instanceof ArrayBuffer) {
        handleAudioFrame(data);
      }
    };

    // Subscribe to the remote's sound by opening its socket, and unsubscribe by
    // closing it. Idempotent in both directions, because every caller is some form of
    // "make it so" rather than "toggle".
    const openAudioSocket = () => {
      closeAudioSocket();
      if (disposed || !session) {
        return;
      }
      const socket = new WebSocket(gatewaySocketUrl("/ws/audio", session));
      socket.binaryType = "arraybuffer";
      audioWs = socket;
      socket.onmessage = (ev) => {
        if (audioWs === socket) {
          handleAudioMessage(ev.data);
        }
      };
      // Nothing to do on close, and deliberately nothing: the session socket owns
      // reconnection, and it will reopen this one through `seedAudioForAttachment`
      // when it comes back. Retrying here as well would race that.
      socket.onclose = () => {
        if (audioWs === socket) {
          audioWs = null;
        }
      };
    };

    const closeAudioSocket = () => {
      const socket = audioWs;
      audioWs = null;
      socket?.close();
    };

    // A Mac's sound is configured in the form this browser was found to decode it
    // in, a question asked at load and not waited for there. While it is still
    // out the format is held, and started when the answer comes unless its socket
    // or a later format replaced it. Returns whether it was held.
    const heldForAppleSound = (
      msg: Extract<ControlMsg, { type: "audioFormat" }>,
    ): boolean => {
      awaitedAudioFormat = null;
      const probed = msg.codec === APPLE_ELD_CODEC ? appleSoundProbed() : null;
      if (!probed) {
        return false;
      }
      const socket = audioWs;
      awaitedAudioFormat = msg;
      void probed.then(() => {
        if (!disposed && audioWs === socket && awaitedAudioFormat === msg) {
          startAudio(msg);
        }
      });
      return true;
    };

    // A format in a browser with no audio decoder, which plays none: not one its
    // picker offers, so a session started elsewhere with sound. Said as what it
    // is rather than as the decoder's absence surfacing as an error.
    const blockedWithoutDecoder = (): boolean => {
      if (decodesAudio()) {
        return false;
      }
      setAudioBlock("decoder");
      closeAudioSocket();
      setAudioEnabled(false);
      return true;
    };

    // Build the decoder the format describes, around the context the click made.
    //
    // A *second* format on the same socket is a new desktop — the audio socket
    // outlives a target switch, and the gateway re-announces when it arms the next
    // engine. The decoder built for the previous stream describes something that has
    // ended, so it goes, and its timeline starts over with it.
    const startAudio = (msg: Extract<ControlMsg, { type: "audioFormat" }>) => {
      if (audioPlayerRef.current) {
        releaseAudio();
      }
      if (blockedWithoutDecoder() || heldForAppleSound(msg)) {
        return;
      }
      // The click's context when there is one, which is the first format after the
      // toggle. Otherwise a fresh one: either a second format on a socket a click
      // opened, when the page has certainly been interacted with, or a remembered
      // choice reapplied with no click at all, which `seedAudioForAttachment` only
      // does where the browser lets a context start without one — and which
      // `createAudioContext` resumes on the page's next interaction if it has to.
      const context = audioContextRef.current ?? createAudioContext();
      audioContextRef.current = context;
      try {
        const player = createAudioPlayer(
          {
            codec: msg.codec,
            sampleRate: msg.sampleRate,
            channels: msg.channels,
            packetFrames: msg.packetFrames,
            head: decodeAudioHead(msg.head),
          },
          context,
          {
            onError: (reason) => {
              releaseAudio();
              setAudioEnabled(false);
              setAudioError(reason);
              // And stop the packets, which would otherwise keep arriving for a
              // decoder that has gone. Closing the socket is how that is said.
              closeAudioSocket();
            },
            // Only the trims, and they earn a warning: audio was thrown away to
            // stay near live, which is the ceiling doing its job and also the one
            // event in this path that should be rare. A steady-state lead needs no
            // logging — it cannot leave the range the schedule defines (see
            // audioSchedule.ts), which is the point: if the sound is still late with
            // no trims recurring, the delay is upstream of this browser.
            onLead: (lead, trimmed) => {
              if (trimmed > 0) {
                console.warn(
                  `audio: trimmed ${trimmed.toFixed(3)}s to stay near live (lead ${lead.toFixed(3)}s)`,
                );
              }
            },
          },
        );
        audioPlayerRef.current = player;
        // The player owns the context now, so this must not also close it.
        audioContextRef.current = null;
        setAudioError(null);
        // Only once the decoder is up, so the row never names a format that was
        // refused — the catch below is what that case reads as.
        setAudioStream({
          codec: msg.codec,
          sampleRate: msg.sampleRate,
          channels: msg.channels,
          passthrough: msg.passthrough,
        });
      } catch (e) {
        releaseAudio();
        setAudioEnabled(false);
        setAudioError(e instanceof Error ? e.message : t("session.noAudio"));
        closeAudioSocket();
      }
    };

    // The state half of a resize, run when the worker's echo says the bitmap
    // it describes is real. Running it on the control message's arrival
    // instead would read as a glimpse of the previous desktop: the overlay
    // hides the canvas only while `size` is null, and the worker could still
    // be painting the old attachment's backlog onto the old bitmap.
    const presentResize = (s: RemoteSize, view: MosaicView | null) => {
      mosaicViewRef.current = view;
      applyCanvasCss(
        canvasRef.current,
        graphicsRef.current,
        marksRef.current,
        s,
        viewRef.current,
        bottomInsetRef.current,
      );
      sizeRef.current = s;
      setSize(s);
      // wlshare's marks lie by the framebuffer's size, this one from here.
      regionMarks.resized();
      syncCursor();
    };

    // What the canvas presents for `framebuffer`: the framebuffer itself at
    // its own density, or — under a mosaic — the composition at this window's.
    const presentation = (framebuffer: RemoteSize) => {
      const view = mosaicRegions
        ? mosaicView(mosaicRegions, mosaicDensity(window.devicePixelRatio))
        : null;
      const size = view
        ? { w: view.w, h: view.h, scale: view.scale }
        : framebuffer;
      return { size, view };
    };

    const handleResize = (msg: Extract<ControlMsg, { type: "resize" }>) => {
      const s = { w: msg.w, h: msg.h, scale: msg.scale > 0 ? msg.scale : 1 };
      if (stagedMosaic !== undefined) {
        mosaicRegions = stagedMosaic;
        stagedMosaic = undefined;
      }
      framebufferSize = s;
      const { size, view } = presentation(s);
      const p = painter();
      if (!p) {
        // No canvas, so nothing queues either; the state may as well be true.
        presentResize(size, view);
        return;
      }
      // The bitmap belongs to the worker; this command queues behind the
      // frames already posted, which is the place the old draw-ordered queue
      // gave a resize — the previous desktop finishes painting before its
      // canvas is replaced and filled black.
      const seq = ++resizeSeq;
      pendingResizes.set(seq, { size, view });
      p.resize(desktopCanvasGeometry(s, s.scale).bitmap, seq, view);
    };

    // A new composition over the framebuffer already on screen: a `mosaic`, or
    // this window reaching a display of another density. Nothing is repainted;
    // the worker recomposes what it holds.
    const recompose = () => {
      if (!framebufferSize) {
        // Nothing presented yet: the next resize carries it.
        return;
      }
      const { size, view } = presentation(framebufferSize);
      const p = painter();
      if (!p) {
        presentResize(size, view);
        return;
      }
      const seq = ++resizeSeq;
      pendingResizes.set(seq, { size, view });
      p.setView(view, seq);
    };

    // A layout for a framebuffer still to come waits for its resize, so it is
    // never laid over the pixels on screen; one around the same framebuffer
    // recomposes it now.
    const handleMosaic = (msg: Extract<ControlMsg, { type: "mosaic" }>) => {
      const regions = msg.regions.length > 0 ? msg.regions : null;
      if (msg.resize) {
        stagedMosaic = regions;
        return;
      }
      stagedMosaic = undefined;
      mosaicRegions = regions;
      recompose();
    };

    // The remote's display list, and the one follow-up a change of display needs:
    // this screen's density again. Standard macOS Screen Sharing sends its physical
    // displays here; High Performance mode reports its single virtual display; a
    // wlshare desktop sends the compositor's outputs and captures the chosen one.
    const handleDisplays = (msg: Extract<ControlMsg, { type: "displays" }>) => {
      setDisplays(msg.displays);
      setActiveDisplayId(msg.active);
      if (tabDisplay === null) {
        besideRef.current = msg.displays.some((d) => d.tab !== null);
      }
      const switched = sharedDisplay !== null && sharedDisplay !== msg.active;
      sharedDisplay = msg.active;
      if (switched) {
        lastHostDisplay = null;
        sendHostDisplay();
      }
    };

    // Audio belongs to one attachment: whatever was playing was on a socket that
    // is gone, so a subscription has to be asked for again. A session that
    // carries sound comes up as this tab left it — from the picker's Start, a
    // reattach after a dropped socket and a reload alike — and, where it has
    // chosen nothing, unmuted or muted as `STARTS_MUTED` says.
    // Where `connect` primed a context inside the Start click, `startAudio` adopts
    // it; otherwise it builds one with no gesture, which a browser that needs a
    // gesture for every context (AUDIO_NEEDS_GESTURE) would leave suspended, so
    // there every attachment comes up muted and Unmute is the click. A session
    // without sound is silent, and so is one this browser cannot play
    // (`settleAudioBlock`).
    const seedAudioForAttachment = (hasAudio: boolean) => {
      setAudioError(null);
      const playable = audioContextRef.current !== null || !AUDIO_NEEDS_GESTURE;
      if (hasAudio && playable && !readMuted()) {
        setAudioEnabled(true);
        openAudioSocket();
      } else {
        releaseAudio();
        closeAudioSocket();
        setAudioEnabled(false);
      }
    };

    // Whether this browser can play the sound of the session `msg` announces, set
    // as `audioBlock` and returned. A High Performance Mac's sound is always its
    // AAC-ELD, passed as it came whatever was chosen (src/session.rs), so whether
    // this browser decodes it is known before a format arrives: not at all without
    // an audio decoder, and otherwise from the question asked at load, which the
    // page does not mount behind and may still be out. Then the session starts as
    // playable, and a "no" closes what it opened.
    let connectedSeq = 0;
    // The Mac's sound question answered after `connected`: a "no" for the session
    // it was asked for closes what that session opened.
    const blockLateAacEld = (seq: number) => {
      if (disposed || seq !== connectedSeq || decodesAppleSound()) {
        return;
      }
      setAudioBlock("aac-eld");
      releaseAudio();
      closeAudioSocket();
      setAudioEnabled(false);
    };
    const audioBlockFor = (
      msg: Extract<ControlMsg, { type: "connected" }>,
      seq: number,
    ): AudioBlock | null => {
      // Any other session's sound is Opus or FLAC, as chosen at this browser's
      // picker, which offers neither where there is no audio decoder.
      if (!msg.audio || msg.subtype !== "ard-high-performance") {
        return null;
      }
      if (!decodesAudio()) {
        return "decoder";
      }
      const probed = appleSoundProbed();
      if (probed) {
        void probed.then(() => blockLateAacEld(seq));
        return null;
      }
      return decodesAppleSound() ? null : "aac-eld";
    };
    const settleAudioBlock = (
      msg: Extract<ControlMsg, { type: "connected" }>,
    ): AudioBlock | null => {
      connectedSeq += 1;
      const block = audioBlockFor(msg, connectedSeq);
      setAudioBlock(block);
      return block;
    };

    const handleConnected = (
      msg: Extract<ControlMsg, { type: "connected" }>,
    ) => {
      // A target session started (picker connect or reattach): switch to the
      // desktop.
      setConnectError(null);
      setPendingTarget(null);
      setMode("desktop");
      setCanAudio(msg.audio);
      const block = settleAudioBlock(msg);
      seedAudioForAttachment(msg.audio && block === null);
      // A session started with the Camera tick plugs the camera as it connects;
      // this browser's camera opens only once an application on the remote
      // opens the plugged one. An owner's reattach to the same engine finds its
      // sender still live and keeps it, and every session's end has already
      // unplugged it in `endDesktop`, so a new engine is plugged afresh. A
      // session without the tick ends any camera still plugged.
      setCanCamera(msg.camera);
      if (msg.camera) {
        startCamera();
      } else {
        stopCamera();
        setCameraError(null);
      }
      // The microphone the same way, under the Microphone tick.
      setCanMic(msg.microphone);
      if (msg.microphone) {
        startMic();
      } else {
        stopMic();
        setMicError(null);
      }
      // What this session is, for the card. Nothing is checked here: whether this
      // browser can decode what a streaming target sends is answered by `configure`
      // refusing it, once, with the configuration in hand.
      setRenderPlan(msg.render);
      setOversize(null);
      setConnection(connectionLabel(msg.protocol, msg.subtype));
      lastViewport = null;
      if (CAN_PINCH_ZOOM) {
        // Mobile has one rule and it does not vary by protocol: ask once, here,
        // and never let this window's shape reach the remote again — the window
        // it would resize to is the one this client deliberately does not ask
        // the remote to be.
        //
        // The one-shot is still gated on the session's `resize`, because there is
        // nothing to say otherwise: an engine drops the request without it.
        followWindowRef.current = false;
        if (msg.resize) {
          sendMobileSize();
        }
      } else {
        // The session's one switch, chosen before it started: `resize` means
        // this window drives the remote's size, and there is nothing to toggle
        // beside it. Report at once rather than waiting for the next window
        // resize: the window may have changed since the connect named it, and a
        // reattach or an engine that states no opening size has not been told it.
        // The engine drops a size the desktop already has.
        followWindowRef.current = msg.resize;
        sendViewport();
      }
      // And this window's screen, so a resizable remote uses the browser's
      // backing/logical ratio rather than whatever density it last used.
      lastHostDisplay = null;
      sharedDisplay = null;
      sendHostDisplay();
    };

    // Everything a live desktop put on this page, taken back off: what the picker
    // starts from.
    const endDesktop = () => {
      // No engine to resize: the next target states its own policy.
      followWindowRef.current = false;
      // No engine, so no queue to subscribe to: the row goes away rather than
      // offering a control that would be answered with a warning in the log.
      setCanAudio(false);
      connectedSeq += 1;
      setAudioBlock(null);
      releaseAudio();
      closeAudioSocket();
      setAudioEnabled(false);
      setAudioError(null);
      // The camera and the microphone go with the session they were plugged
      // into.
      setCanCamera(false);
      stopCamera();
      setCameraError(null);
      setCanMic(false);
      stopMic();
      setMicError(null);
      // The stream itself goes with `clearDesktop` below; what has to be said
      // here is that the complaint goes too. Whatever this browser could not
      // decode is no longer on the screen, and the next target may not send
      // video at all.
      setVideoError(null);
      setRenderPlan("");
      setOversize(null);
      // Back to the default rather than left as the last target's answer: the
      // next one may not report at all, and inheriting "the remote is a Mac"
      // would silently stop translating Command for a Windows guest.
      setRemoteIsMac(false);
      takesGesturesRef.current = false;
      unavailableSeq += 1;
      setRemoteResizing(false);
      setScreenUnavailable(false);
      setPictureWithheld(false);
      setHostSilent(false);
      setDisplays([]);
      setActiveDisplayId(null);
      if (tabDisplay === null) {
        besideRef.current = false;
      }
      sharedDisplay = null;
      setRemoteClipboard(null);
      clipboardSync.reset();
      // No engine left to answer a fetch that is still in flight.
      settleClipboardWaiters(null);
      clearDesktop();
    };

    const mirrorRemoteClipboard = (text: string) => {
      // Not while the menu is up. The browser's clipboard then holds whatever was
      // copied off a panel, and a remote copy arriving behind the card would take
      // it straight back off again.
      if (!clipboardSync.received(text) || viewOnlyRef.current) {
        return;
      }
      const written = clipboardSync.startWrite();
      void navigator.clipboard.writeText(text).then(
        () => written(text),
        () => {},
      );
    };

    // The part of a passed pipeline's picture this display is. Queued in the
    // worker behind the resize it came with. On the page that composes the
    // pipeline, the part of its picture to show; in a tab showing a display of
    // its own, the part of the session page's picture this tab is painted from,
    // which is the only picture such a tab gets.
    const handleGraphicsView = (
      msg: Extract<ControlMsg, { type: "graphicsView" }>,
    ) => {
      const part = { x: msg.x, y: msg.y, w: msg.w, h: msg.h };
      if (tabDisplay === null) {
        painter()?.setGraphicsView(part);
        return;
      }
      painter()?.mirrorGraphics(tabDisplay, part);
      setVideoStream({ decode: "", composed: true });
    };

    // Both paths update the panel, but only unsolicited pushes mirror into the
    // browser's OS clipboard. Opening/revealing the panel is a read action; its
    // explicit Copy button is the consent boundary for changing the local
    // clipboard.
    const handleClipboard = (
      msg: Extract<ControlMsg, { type: "clipboard" }>,
    ) => {
      const { text, changedAtMs, requested, oversizedBytes, unconfirmed } = msg;
      const snapshot = { text, changedAtMs, oversizedBytes, unconfirmed };
      setRemoteClipboard((prev) => ({
        ...snapshot,
        seq: (prev?.seq ?? 0) + 1,
      }));
      if (requested) {
        // Release anyone blocked on this Fetch; a racing unsolicited push
        // remains an automatic-sync event and does not open the panel before
        // the actual response arrives.
        settleClipboardWaiters(snapshot);
      } else {
        // A copy on the remote is immediately pastable here. Best effort by
        // design: `writeText` rejects when the tab is unfocused, which is
        // exactly when a remote copy is most likely to arrive. Never mirror an
        // empty push, which would wipe the local clipboard for a non-text
        // remote copy — a refused oversized copy arrives as one of those, and
        // the panel is where its size is reported.
        mirrorRemoteClipboard(text);
      }
    };

    const handleOversize = (msg: Extract<ControlMsg, { type: "oversize" }>) => {
      if (msg.cause) {
        releaseAt = null;
        setOversize(msg.cause);
      } else if (pendingResizes.size > 0) {
        releaseAt = resizeSeq;
      } else {
        release();
      }
    };

    const handleControlMsg = (msg: ControlMsg) => {
      // Any control message proves the socket attached to the slot, so reset
      // the reconnect backoff (an onopen-time reset would let a slot that
      // closes right after connecting retry at full speed forever).
      attempts = 0;
      switch (msg.type) {
        case "resize":
          handleResize(msg);
          break;
        case "cursor":
          // The engine hands over the pointer shape, which means its server is
          // not drawing one — from here the browser owns pointer rendering. A
          // null image is the remote hiding it; fallbackCursor stands in.
          cursorRef.current = {
            image: msg.image
              ? {
                  url: `data:image/png;base64,${msg.image}`,
                  hx: msg.hx,
                  hy: msg.hy,
                  w: msg.w,
                  h: msg.h,
                  pointSized: msg.pointSized,
                }
              : null,
          };
          syncCursor();
          break;
        case "error":
          // The engine failed (or a connect was refused); show the message
          // against the picker rather than a dead-end error screen, and end any
          // pending connect so the picker re-enables. An engine failure is
          // followed by `picker`; a refusal leaves the slot already there.
          console.error("remote session error:", msg.message);
          setConnectError(msg.message);
          setPendingTarget(null);
          break;
        case "connected":
          handleConnected(msg);
          break;
        case "audioFormat":
          startAudio(msg);
          break;
        case "videoFormat":
          // Straight to the painter, which owns the decoders — queued in the
          // worker behind the frames already posted, because a changed decode
          // string drops a live decoder that queued units still need. A browser
          // that cannot decode what it names finds out from the decoder's own
          // error, which arrives at `onVideoError` naming the configuration.
          painter()?.setVideoFormat({ decode: msg.decode, colour: msg.colour });
          regionMarks.clear();
          // And the same string for the card, which is the only place the exact
          // configuration is written down while the picture is working, with whose
          // stream it is: only the gateway knows whether it encoded it.
          setVideoStream({
            decode: msg.decode,
            software:
              pageModuleFor(msg.decode, {
                nativeHevc: decodesAppleMedia(),
              }) !== undefined,
            // Range Extensions, which is the 4:4:4 a Mac and wlshare send.
            colourHalved:
              msg.decode.startsWith("hev1.4.") && halvesHevcColour(),
            strips: msg.strips,
          });
          break;
        case "graphicsStart":
          // Queued in the worker like a format, behind the frames already posted:
          // the pipeline's first run must find a compositor with nothing in it.
          painter()?.startGraphics();
          regionMarks.clear();
          setVideoStream({ decode: "", composed: true });
          setHostPicture({ lossless: true, codecs: [], h264Chroma: null });
          break;
        case "standardStart":
          // Queued the same way: the picture's first rectangle must find a
          // decoder with nothing in it.
          painter()?.startStandard();
          regionMarks.clear();
          setVideoStream({ decode: "", standard: true });
          break;
        case "tilesStart":
          // Queued the same way: the picture's first tile must find no decoder or
          // compositor standing, a moving region's of the tiles before included.
          painter()?.startTiles();
          // Every region of the tiles before is gone, and its mark with it.
          regionMarks.clear();
          // wlshare's tiles started over on a resize or a reattach move their
          // regions as the last ones did, so what the card says of them stands.
          setVideoStream((prev) =>
            prev?.tiles && prev.regions ? prev : { decode: "", tiles: true },
          );
          break;
        case "regionFormat":
          // Queued the same way, behind the frames already posted: the region's
          // decoder is built ahead of its first unit, in its place among the
          // records.
          painter()?.setRegionFormat(msg.stream, { decode: msg.decode });
          // The card names the first region's configuration: every region is
          // H.264, at another size.
          setVideoStream((prev) =>
            prev?.tiles && !prev.regions
              ? { ...prev, regions: msg.decode }
              : prev,
          );
          break;
        case "regionEnd":
          // And retired in its place, after its last unit is drawn.
          painter()?.endRegion(msg.stream);
          regionMarks.end(msg.stream);
          break;
        case "regionMark":
          // wlshare's mark of the region, outlined over the canvas at once: it
          // is none of the picture, so it waits on nothing the painter draws.
          regionMarks.set(msg.stream, msg);
          break;
        case "hostPicture":
          setHostPicture({
            lossless: msg.lossless,
            codecs: msg.codecs,
            h264Chroma: msg.h264Chroma,
          });
          break;
        case "graphicsView":
          handleGraphicsView(msg);
          break;
        case "clipboard":
          handleClipboard(msg);
          break;
        case "clipboardSent":
          clipboardSendsRef.current.get(msg.id)?.(msg.outcome);
          break;
        case "mosaic":
          handleMosaic(msg);
          break;
        case "displays":
          handleDisplays(msg);
          break;
        case "remoteOs":
          // Decides one keyboard convention: does a local Command shortcut stay
          // Command or become remote Control. Only meaningful on a Mac host, and
          // only for the Command chords in macKeys.ts.
          setRemoteIsMac(msg.macos);
          takesGesturesRef.current = msg.gestures;
          break;
        case "hostSilent":
          setHostSilent(msg.active);
          break;
        case "pageAway":
          setPageAway(msg.active);
          break;
        case "pong":
          linkWatchRef.current?.pong(msg.n);
          break;
        case "resizing":
          setRemoteResizing(msg.active);
          break;
        case "screenUnavailable":
          screenUnavailableSaid(msg.active);
          break;
        case "pictureWithheld":
          setPictureWithheld(msg.active);
          setWithheldHevc(msg.hevc);
          break;
        case "oversize":
          handleOversize(msg);
          break;
        case "picker":
          // No target selected (idle attach, switch-target, a takeover, or an
          // engine that ended): show the picker. Drop any retained framebuffer so a later
          // connect starts from a clean "waiting for the desktop" state.
          setPendingTarget(null);
          setMode("picker");
          setConnection("");
          endDesktop();
          endedEngines = Math.max(endedEngines, msg.engines);
          endPicture();
          break;
      }
    };

    // User-driven (re)start: initial connect, takeover, take-back.
    const start = (force: boolean) => {
      clearTimeout(retryTimer);
      attempts = 0;
      clearDesktop();
      // The budget refills and last time's reason goes with it: it belonged to the
      // attempt the user just replaced, and leaving it up would blame this attempt
      // for the previous one's failure.
      setConnectError(null);
      setStatus("connecting");
      if (ws) {
        const old = ws;
        ws = null; // silence its onclose before closing
        wsRef.current = null;
        old.close();
      }
      closeDisplay();
      void connect(force);
    };
    startRef.current = start;
    // A tab stops showing its display: its socket closes, and nothing opens
    // another until it is asked to.
    releaseTabRef.current = () => {
      if (tabDisplay === null) {
        return;
      }
      clearTimeout(retryTimer);
      closeDisplay();
      clearDesktop();
      endPicture();
      setConnectError(null);
      setStatus("idle");
    };
    audioSocketRef.current = { open: openAudioSocket, close: closeAudioSocket };
    cameraUrlRef.current = () =>
      session ? gatewaySocketUrl("/ws/camera", session) : null;
    micUrlRef.current = () =>
      session ? gatewaySocketUrl("/ws/mic", session) : null;
    // A display in a tab of its own opens on load, as the session's page claims:
    // it is this tab's when no other shows it, and otherwise the gateway refuses
    // and the page asks before taking it.
    start(false);

    // Recheck the viewport after window resizes and fullscreen transitions.
    // Debounce both signals so they share one measurement after layout settles.
    // The CSS size is re-derived too: snap-to-viewport depends on these dimensions.
    let resizeTimer: ReturnType<typeof setTimeout> | undefined;
    const onViewportChange = () => {
      clearTimeout(resizeTimer);
      resizeTimer = setTimeout(() => {
        applyCanvasCss(
          canvasRef.current,
          graphicsRef.current,
          marksRef.current,
          sizeRef.current,
          viewRef.current,
          bottomInsetRef.current,
        );
        syncCursor();
        sendViewport();
        sendTabViewport();
        // A window that just resized may have been dragged to another display,
        // and the dedupe makes an unchanged density free.
        sendHostDisplay();
      }, 250);
    };
    window.addEventListener("resize", onViewportChange);
    const stopWatchingFullscreen = onFullscreenChange(onViewportChange);

    // A devicePixelRatio change affects what a resizable remote is asked to
    // render, not the canvas's layout: the bitmap and CSS box describe the
    // guest's pixels and points, while the browser rasterizes them for the host.
    // There is no devicePixelRatio event, so this is the standard
    // trick: a media query pinned to the current ratio, which stops matching the
    // moment the ratio changes, re-armed each time from the new value.
    let dprQuery: MediaQueryList | null = null;
    const watchDpr = () => {
      dprQuery?.removeEventListener("change", onDprChange);
      dprQuery = window.matchMedia(
        `(resolution: ${window.devicePixelRatio}dppx)`,
      );
      dprQuery.addEventListener("change", onDprChange);
    };
    function onDprChange() {
      sendHostDisplay();
      if (mosaicRegions) {
        recompose();
      }
      watchDpr();
    }
    watchDpr();

    return () => {
      disposed = true;
      advancePaintGeneration(paintGenerationRef);
      paintSocket = null;
      startRef.current = null;
      releaseTabRef.current = null;
      audioSocketRef.current = null;
      audioWs?.close();
      cameraUrlRef.current = null;
      stopCamera();
      micUrlRef.current = null;
      stopMic();
      // The socket is going away, so nothing will answer a pending fetch.
      settleClipboardWaiters(null);
      clearTimeout(retryTimer);
      window.removeEventListener("resize", onViewportChange);
      stopWatchingFullscreen();
      dprQuery?.removeEventListener("change", onDprChange);
      clearTimeout(resizeTimer);
      ws?.close();
      displayWs?.close();
      // The worker outlives this effect — its canvas element can only be
      // transferred once, and StrictMode reruns the effect on the same element
      // (see desktopPainter.ts) — but what it holds must not: that includes a
      // `VideoDecoder`, hardware rather than just memory. `clearDesktop` frees it on every path
      // *through* the session; this is the one that leaves.
      bound?.clear();
      bound?.unbind();
      // The outlines are this effect's, in a layer that outlives it.
      regionMarks.clear();
      // A logout or the login screen leaves the page holding nothing, and a rerun
      // on the same canvas, StrictMode's, finds new canvases if the worker went.
      endPicture();
      releaseAudio();
    };
  }, [
    canvasRef,
    graphicsRef,
    marksRef,
    onUnauthorized,
    syncCursor,
    settleClipboardWaiters,
    clipboardSync,
    releaseAudio,
    startCamera,
    stopCamera,
    startMic,
    stopMic,
    tabDisplay,
  ]);

  // Force-claim the slot: the takeover confirmation (busy) and the take-back
  // action after being evicted (takenOver).
  const takeOver = useCallback(() => startRef.current?.(true), []);
  /// Try again after a failure that stopped the retries. Unforced, unlike
  /// `takeOver`: nothing here is holding the slot, so there is nobody to evict.
  const retry = useCallback(() => startRef.current?.(false), []);
  /// Stop showing the display this page shows in a tab of its own. Connecting
  /// again is `retry`.
  const releaseTab = useCallback(() => releaseTabRef.current?.(), []);
  /// Stop showing a failed connect's message: the picker has moved on from the
  /// attempt it belongs to.
  const dismissConnectError = useCallback(() => setConnectError(null), []);

  // Start a target from the picker, with what was chosen under it: its session
  // is started over the live socket. The server answers `connected` (→ desktop)
  // or `error` (shown on the picker). `sound` is whether that session will carry
  // the remote's sound.
  const connect = useCallback(
    (target: string, choices: Choices, sound: boolean) => {
      setConnectError(null);
      setPendingTarget(target);
      // A new session starts from the default: a mute or an unmute was the last
      // one's.
      writeMuted(null);
      // Where the session will carry sound and comes up playing, spend this
      // click's gesture on an AudioContext now (see setAudio). The
      // `connected` that confirms it arrives a round trip later, long past any
      // gesture, so it cannot make one then: `handleConnected` adopts this primed
      // context. Primed without asking whether this browser can decode: that
      // depends on the target's codec, which the `audioFormat` a round trip later
      // is the first thing to say — and a context that turns out unusable is
      // released there at no cost.
      releaseAudio();
      if (sound && !STARTS_MUTED) {
        audioContextRef.current = createAudioContext();
      }
      // The connect names the size this client asks for, so a session that
      // follows the window opens at it, before any message this client could
      // send after the fact.
      const { w, h, scale } = hostDisplayMsg();
      sendRef.current({
        type: "connect",
        target,
        display: { w, h, scale },
        choices,
      });
    },
    [releaseAudio],
  );

  // End session: tear the current session down and return to the picker. The
  // server answers `picker`, which flips `mode` back.
  const switchTarget = useCallback(() => {
    sendRef.current({ type: "disconnect" });
  }, []);

  // Share a different one of the remote's displays (the Display panel). Fire
  // and forget, and deliberately not optimistic: the answer is the remote's
  // next `displays`, which is what moves the checkmark. A no-op while the
  // socket is down.
  const selectDisplay = useCallback((id: number) => {
    sendRef.current({ type: "selectDisplay", id });
  }, []);

  // Mute or unmute the remote's sound (the floating menu's Audio button), in a
  // session that was started with it.
  //
  // **Must be called from a click**, and the AudioContext is why: a context created
  // inside a user gesture may play, and one created outside it is suspended on iOS
  // Safari with no way back. The decoder cannot be built here — `audioFormat` has not
  // arrived yet — so the context is what the gesture is spent on, and `startAudio`
  // wraps a decoder around it a round trip later.
  //
  // Opening the socket is the whole of the request; there is no message for audio any
  // more, and there is nothing to acknowledge one. The honest reading of "enabled" is
  // that this browser asked and is holding a context open for the answer. A gateway
  // with nothing to send simply sends nothing on a socket that stays open.
  const setAudio = useCallback(
    (enabled: boolean) => {
      // Remembered for this tab's session, so a reattach or a reload comes back
      // as it was left rather than unmuting a session somebody muted.
      writeMuted(!enabled);
      setAudioError(null);
      setAudioEnabled(enabled);
      releaseAudio();
      if (enabled) {
        // Asked for without checking whether this browser can decode this target's
        // codec, because that is not answerable yet: only the `audioFormat` that
        // comes back names one. `startAudio` is where the question can be asked, and
        // the decoder's own `onError` reports the answer a round trip later.
        audioContextRef.current = createAudioContext();
        audioSocketRef.current?.open();
      } else {
        audioSocketRef.current?.close();
      }
    },
    [releaseAudio],
  );

  // Inject a key chord from the floating toolbar — keys the browser swallows
  // (F5, Ctrl+W, Alt+F4…) or a bare modifier tap. Each DOM `code` is pressed in
  // order then released in reverse; transient, so nothing joins the held-key
  // set the input effect tracks. A no-op while the socket is down, and while a
  // notice covers the desktop or it has stopped answering, as every other key is.
  const sendKeyCombo = useCallback((codes: string[]) => {
    if (heldBackRef.current) {
      return;
    }
    const send = sendRef.current;
    // Synthetic sends have no CapsLock state; case is expressed by including an
    // explicit Shift code in `codes` (the soft keyboard's one-shot modifier).
    for (const code of codes) {
      send({ type: "key", code, pressed: true, caps: false, key: "" });
    }
    for (let i = codes.length - 1; i >= 0; i -= 1) {
      send({
        type: "key",
        code: codes[i],
        pressed: false,
        caps: false,
        key: "",
      });
    }
  }, []);

  // Ask the server for the remote's clipboard and wait for the answer, which
  // also lands in `remoteClipboard` on its way past. Resolves with the snapshot,
  // or `null` when nothing came back — the socket was down, the session
  // returned to the picker, or the engine never answered.
  //
  // Awaitable so the toolbar can hold the panel closed until there is something
  // current to show, rather than opening on stale text that updates a moment
  // later. Every engine answers exactly one `clipboard` message per request
  // (from an engine-side buffer for VNC and RDP), so this behaves the same on
  // both.
  const requestClipboard =
    useCallback((): Promise<ClipboardSnapshot | null> => {
      const ws = wsRef.current;
      if (!ws || ws.readyState !== WebSocket.OPEN) {
        return Promise.resolve(null);
      }
      sendRef.current({ type: "clipboardRequest" });
      return new Promise((resolve) => {
        let timer: ReturnType<typeof setTimeout>;
        const waiter = (snapshot: ClipboardSnapshot | null) => {
          clearTimeout(timer);
          resolve(snapshot);
        };
        timer = setTimeout(() => {
          clipboardWaitersRef.current = clipboardWaitersRef.current.filter(
            (w) => w !== waiter,
          );
          resolve(null);
        }, CLIPBOARD_FETCH_TIMEOUT_MS);
        clipboardWaitersRef.current.push(waiter);
      });
    }, []);

  // Put `text` on the remote's clipboard and wait for the engine's word on it:
  // `taken` or `refused` where the remote says (a Windows host, wlshare),
  // `unconfirmed` where its protocol says nothing (RFB, a Mac's pasteboard), and
  // `null` when no answer came — the socket was down or went, or the engine said
  // nothing in time.
  const sendClipboard = useCallback(
    (text: string): Promise<ClipboardOutcome | null> => {
      const ws = wsRef.current;
      if (!ws || ws.readyState !== WebSocket.OPEN) {
        return Promise.resolve(null);
      }
      // The Clipboard panel's Send. Recorded because some VNC servers echo a cut
      // straight back as ServerCutText, and without this the round trip would
      // overwrite the local clipboard with what we just sent.
      clipboardSync.sent(text);
      const id = nextClipboardSendRef.current++;
      sendRef.current({ type: "clipboard", text, id });
      return new Promise((resolve) => {
        const sends = clipboardSendsRef.current;
        const timer = setTimeout(() => {
          sends.delete(id);
          resolve(null);
        }, CLIPBOARD_FETCH_TIMEOUT_MS);
        sends.set(id, (outcome) => {
          clearTimeout(timer);
          sends.delete(id);
          resolve(outcome);
        });
      });
    },
    [clipboardSync],
  );

  // The Clipboard panel's Copy is putting text on this browser's clipboard: what
  // this returns records it once accepted, so the next focus does not take it for
  // something copied here and send it over what the remote holds. Taken before
  // the write, so one finishing after a disconnect is not recorded against the
  // next connection (see clipboardSync.ts).
  const clipboardCopying = useCallback(
    () => clipboardSync.startWrite(),
    [clipboardSync],
  );

  // Best-effort clipboard push on focus, when reads are permitted. Oversized
  // values are skipped locally; the explicit panel reports the limit. A display
  // in a tab of its own pushes too, on its display socket: the browser lets only
  // the focused page read the clipboard, and with two windows that is often the
  // tab's. Only while connected: a desktop stays up through a reconnect, and a
  // value sent then would be dropped yet still be recorded as sent
  // (clipboardSync.ts), which keeps it from going out once the socket is back.
  useEffect(() => {
    if (mode !== "desktop" || status !== "connected") {
      return;
    }
    // Cleared when the connection changes, which a read can outlast.
    let live = true;
    const pushBrowserClipboardOnFocus = () => {
      // The menu check is the ref rather than the dependency it looks like: a
      // re-run calls this once itself, so gating the effect would push the
      // browser's clipboard the moment the menu closed — the one value the
      // remote has no business being given.
      if (document.hidden || !document.hasFocus() || viewOnlyRef.current) {
        return;
      }
      void (async () => {
        // Before the read, so a change while it waits, or a newer read taken
        // first, drops it (clipboardSync.ts).
        const ticket = clipboardSync.startRead();
        let text: string;
        try {
          text = await navigator.clipboard.readText();
        } catch {
          return; // no permission, or the user declined
        }
        if (
          // Asked again on the far side of the await, which is where the menu can
          // have opened: the read sits on a permission prompt for as long as the
          // user takes to answer it, and what it then resolves with may be what was
          // copied off a panel. Sending it would also record it as sent, which is
          // the mirror's echo guard. The connection is asked again for the same
          // reason.
          !live ||
          viewOnlyRef.current ||
          // Last: nothing copied here since the last look, the remote has it
          // already, or it cannot go (empty, or over the limit, which the panel
          // reports). Recorded either way, unless it was dropped as stale; a
          // `true` records it as sent. See clipboardSync.ts.
          !clipboardSync.read(text, !overClipboardLimit(text), ticket)
        ) {
          return;
        }
        sendRef.current({ type: "clipboard", text });
      })();
    };
    window.addEventListener("focus", pushBrowserClipboardOnFocus);
    document.addEventListener("visibilitychange", pushBrowserClipboardOnFocus);
    // Also once now: the tab may already be focused when the session starts.
    pushBrowserClipboardOnFocus();
    return () => {
      live = false;
      window.removeEventListener("focus", pushBrowserClipboardOnFocus);
      document.removeEventListener(
        "visibilitychange",
        pushBrowserClipboardOnFocus,
      );
    };
  }, [mode, status, clipboardSync]);

  // Tell the gateway whether this page is hidden, so a Standard Mac's picture
  // pauses while nobody can see it, as Apple's viewer does. Once at every connect
  // too: a page that reattaches, or takes the session over, says where it stands
  // in place of the one before it, which may have gone hidden. The page holding
  // the session only: a display's tab of its own has no session socket, and the
  // sessions that have one are not paused by it.
  useEffect(() => {
    if (tabDisplay !== null || mode !== "desktop" || status !== "connected") {
      return;
    }
    const report = () =>
      sendRef.current({ type: "visibility", hidden: document.hidden });
    document.addEventListener("visibilitychange", report);
    report();
    return () => document.removeEventListener("visibilitychange", report);
  }, [tabDisplay, mode, status]);

  // Report the height (CSS px) of chrome docked over the bottom of the canvas
  // — the on-screen keyboard. Re-clamps the touch view so the covered strip is
  // excluded: the desktop can pan up above it and the gesture cursor won't
  // stray under it. A no-op on desktop (no pan model); 0 clears the inset.
  const setBottomInset = useCallback(
    (px: number) => {
      bottomInsetRef.current = Math.max(0, px);
      applyCanvasCss(
        canvasRef.current,
        graphicsRef.current,
        marksRef.current,
        sizeRef.current,
        viewRef.current,
        bottomInsetRef.current,
      );
      syncCursor();
    },
    [canvasRef, graphicsRef, marksRef, syncCursor],
  );

  // The toolbar took a chord that had Command in it. Stable, so the handler that
  // reports it does not resubscribe, and a no-op unless a Command is pending.
  const onLocalShortcut = useCallback(() => {
    localShortcutRef.current?.();
  }, []);

  // Capture input over the overlay element and forward it to the server,
  // scaling pointer coordinates from the displayed size to the remote size.
  useEffect(() => {
    const el = overlayRef.current;
    // View-only is the absence of every listener below rather than a flag each
    // of them tests, so there is no path left that could forward a key or a
    // click while the menu has the screen. A held desktop is the same: the
    // remote is not on screen to see what a key does to it, and the notice over
    // it wants Tab for its own buttons. So is one a High Performance notice
    // covers, and the teardown that takes the listeners away lets go of what
    // was held when the notice went up. And so is one that has stopped
    // answering, the remote or this page's link to the gateway: what is sent
    // at it does nothing now, and all of it at once when it comes back.
    if (!el || viewOnly || held || covered || stalled) {
      return;
    }

    const send = sendRef.current;
    // Track what's held so we can release it if focus/pointer leaves the surface,
    // avoiding keys/buttons that stick down on the remote host.
    const pressedButtons = new Set<MouseButton>();
    // Codes as *sent*, which is not the same as the codes typed: a translated
    // Command chord sends ControlLeft and swallows Meta, so releasing what was
    // typed would leave the guest holding a Control it was never told about.
    const pressedKeys = new Set<string>();
    // Command translation is always on. An installed app window or a tab with
    // Keyboard Lock can deliver browser-reserved chords and uses the same fixed
    // table. A windowed browser tab still keeps those keydowns before the page can
    // see them, but there is no client mode to toggle around that browser boundary.
    const macKeys = new MacKeyboardTranslator();
    // The physical modifiers, so one whose keyup the local system kept is
    // released on the next event that reports it up (see heldModifiers.ts).
    const heldModifiers = new HeldModifiers();

    // Client point to remote pixels, through the canvas rect and clamped to the
    // framebuffer unless a display is shown beside this one (remotePoint.ts).
    const toRemotePoint = (clientX: number, clientY: number) =>
      remotePoint(
        clientX,
        clientY,
        pointerRectCache.read(canvasRef.current ?? el),
        sizeRef.current,
        besideRef.current,
      );

    // Touch gestures, only on pinch-zoom-capable devices — they
    // drive the same view transform applyCanvasCss renders.
    const gestures = CAN_PINCH_ZOOM
      ? attachTouchGestures(el, {
          send,
          remoteSize: () => sizeRef.current,
          view: () => {
            const size = sizeRef.current;
            return {
              fit: size ? touchFitScale(size) : 1,
              zoom: viewRef.current.zoom,
              pan: viewRef.current.pan,
            };
          },
          applyView: (zoom, pan) => {
            viewRef.current.zoom = zoom;
            viewRef.current.pan = pan;
            applyCanvasCss(
              canvasRef.current,
              graphicsRef.current,
              marksRef.current,
              sizeRef.current,
              viewRef.current,
              bottomInsetRef.current,
            );
            syncCursor();
          },
          bottomInset: () => bottomInsetRef.current,
          // The virtual pointer moved: redraw it at its new spot. A hardware
          // mouse (`real`) needs no image — the CSS cursor already sits under
          // it — so it clears the position instead.
          onCursor: (x, y, real) => {
            touchCursorRef.current = real ? null : { x, y };
            syncCursor();
          },
        })
      : null;

    // Scroll and window resize move the canvas without going through
    // `applyCanvasCss`, so they invalidate the pointer rect cache themselves —
    // scroll on capture, because the scrolling element is whichever ancestor
    // overflowed, and scroll events do not bubble.
    const invalidatePointerRect = () => pointerRectCache.invalidate();

    const toRemote = (e: MouseEvent) => toRemotePoint(e.clientX, e.clientY);

    // The pointer's position as this event finds it. A press or a wheel sends
    // it first: a scroll, a reflow or a new composition can move the desktop
    // under a pointer that has not moved, and the remote would otherwise act at
    // the last position it was sent — or, over a composed canvas, the sender
    // would still judge the pointer by the gap or screen it was last over.
    const moveTo = (e: MouseEvent) => {
      const { x, y } = toRemote(e);
      // Keep the gesture cursor in sync with real mouse input on hybrid
      // touch+mouse devices.
      gestures?.notePointer(x, y);
      send({ type: "mouseMove", x, y });
    };

    // A button held on the remote that this event reports up. Its mouseup went
    // elsewhere: a system window can take the release without the page losing
    // focus, so neither the window's mouseup nor the overlay's blur saw it.
    // Released before the event that exposed it, as a lapsed modifier is.
    const releaseLiftedButtons = (e: MouseEvent) => {
      for (const button of pressedButtons) {
        if ((e.buttons & mouseButtonBit(button)) === 0) {
          pressedButtons.delete(button);
          send({ type: "mouseButton", button, pressed: false, clicks: 1 });
        }
      }
    };

    // On the window, for a held drag: a browser hit-tests every mousemove — a
    // mouse gets no implicit capture, as a touch does — so a drag that leaves
    // the overlay, over the toolbar or past the window onto the next screen, is
    // delivered to whatever is under it, and only the window sees them all. A
    // move with nothing held is the overlay's own: a hover elsewhere on the page
    // is not the remote's.
    const onMouseMove = (e: MouseEvent) => {
      if (pressedButtons.size === 0 && !el.contains(e.target as Node | null)) {
        return;
      }
      releaseLiftedButtons(e);
      releaseLapsedPointer(e);
      moveTo(e);
    };
    const onMouseDown = (e: MouseEvent) => {
      el.focus(); // take keyboard focus on pointer interaction
      releaseLiftedButtons(e);
      releaseLapsedPointer(e);
      const button = mouseButtonFromEvent(e.button);
      if (!button) {
        return;
      }
      pressedButtons.add(button);
      moveTo(e);
      send({
        type: "mouseButton",
        button,
        pressed: true,
        clicks: clickCount(e.detail),
      });
    };
    // Release on window so a press that ends outside the overlay still reports
    // the button up. Only buttons we saw pressed on the surface are released.
    const onMouseUp = (e: MouseEvent) => {
      const button = mouseButtonFromEvent(e.button);
      if (!button || !pressedButtons.delete(button)) {
        return;
      }
      releaseLapsedPointer(e);
      send({
        type: "mouseButton",
        button,
        pressed: false,
        clicks: clickCount(e.detail),
      });
    };
    const trackpad = macGestures(send);
    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      releaseLiftedButtons(e);
      releaseLapsedPointer(e);
      moveTo(e);
      if (
        takesGesturesRef.current &&
        trackpad.wheel(e, heldModifiers.holds("control"))
      ) {
        return;
      }
      // Chrome 151 and later mark a trackpad's coasting after the fingers lift
      // `momentum`; no other browser says where they lifted, and there the
      // coasting goes as more of the glide. Read ahead of the notch test: a
      // coasting is never a wheel's notch, whatever its legacy delta says.
      const momentum = (e as WheelEvent & { momentum?: boolean }).momentum;
      if (
        momentum === true &&
        e.deltaMode === WheelEvent.DOM_DELTA_PIXEL &&
        takesGesturesRef.current
      ) {
        send({ type: "coast", dx: e.deltaX, dy: e.deltaY });
      } else {
        send({
          type: "wheel",
          ...wheelFromEvent(e, window.visualViewport?.scale),
        });
      }
    };
    const onContextMenu = (e: MouseEvent) => e.preventDefault();
    // WebKit's page zoom, which it fires as non-standard `gesture*` events that
    // `touch-action: none` does not always reach. Refused on this element and
    // not on the document: the desktop is the only surface with a zoom of its
    // own, and everywhere else the browser's is the way back out of iOS's
    // focus zoom. These are separate from the touch events the gesture layer
    // reads, so refusing them costs its pinch nothing.
    //
    // On a Mac, where no touch makes them, they are a trackpad's pinch and
    // rotation, which a session that takes gestures is sent.
    const onGesture = (e: Event) => {
      e.preventDefault();
      if (takesGesturesRef.current && navigator.maxTouchPoints === 0) {
        trackpad.webkit(e as Event & { scale?: number; rotation?: number });
      }
    };
    // A finger takes keyboard focus exactly as a mouse press does. It cannot
    // arrive through the compatibility mouse events: the gesture layer
    // preventDefaults every touch, so the browser never synthesises them, and
    // on a tablet the overlay then stayed unfocused with a hardware keyboard
    // typing into nothing while the gestures themselves worked.
    const onTouchStart = (e: TouchEvent) => {
      el.focus({ preventScroll: true });
      releaseLapsedPointer(e);
    };
    // A hardware keyboard's modifiers ride touches too, and the gesture layer
    // turns fingers into mouse events without reading them.
    const onTouchFlags = (e: TouchEvent) => releaseLapsedPointer(e);
    // Release everything still held so nothing sticks on the remote when focus
    // leaves the surface.
    const releaseKeys = () => {
      for (const code of pressedKeys) {
        // caps is irrelevant on release: the backend releases the keysym it
        // recorded at press time.
        send({ type: "key", code, pressed: false, caps: false, key: "" });
      }
      pressedKeys.clear();
      // After the releases, not before: the translator holds no state the sweep
      // above needs, and resetting it first would say a chord is over while its
      // codes are still going out.
      macKeys.reset();
      heldModifiers.clear();
    };
    const releaseAll = () => {
      releaseKeys();
      for (const button of pressedButtons) {
        // A sweep, not a gesture: one click is what an unclick is worth.
        send({ type: "mouseButton", button, pressed: false, clicks: 1 });
      }
      pressedButtons.clear();
      gestures?.release();
      // A WebKit gesture whose end went elsewhere, as when the window loses focus.
      trackpad.release();
    };
    // Every key goes through the Command translator, which is a pass-through
    // unless this is a Mac host driving a non-Mac guest. `pressedKeys` follows what
    // it emits rather than what arrived, so releaseAll can undo a chord the guest
    // was told about in different codes than the user typed.
    //
    // Taken apart from the DOM event so the translation and the held-key
    // bookkeeping have one home. In an installed app window the chords a normal
    // browser tab keeps — ⌘W, ⌘T and the rest — arrive here as ordinary key events.
    // `typed` is what the layout typed for the event's own key, which only that
    // key's press and release carry: the Control or Command the translator
    // adds around it typed nothing.
    const sendWire = (
      translated: TranslatedKey[],
      typed?: { code: string; key: string },
    ) => {
      for (const key of translated) {
        // The code on the wire, which on a PC keyboard driving a Mac is not the
        // code that was typed: the left Alt key is Command there
        // (altAsCommand.ts). `pressedKeys` follows the substitution for the same
        // reason it follows the translator — a sweep must release what the
        // remote was told about.
        const wire = altAsCommandActiveRef.current
          ? altAsCommand(key.code)
          : key.code;
        if (key.pressed) {
          pressedKeys.add(wire);
        } else {
          pressedKeys.delete(wire);
        }
        send({
          type: "key",
          ...key,
          code: wire,
          key: key.code === typed?.code ? typed.key : "",
        });
      }
    };
    const emitKey = (
      code: string,
      pressed: boolean,
      caps: boolean,
      meta: boolean,
      key = "",
    ) => {
      sendWire(
        macKeys.translate(
          { code, key, pressed, caps, meta },
          macKeyOverridesActiveRef.current,
        ),
        { code, key },
      );
    };
    // A lapsed modifier goes out as the keyup it stands in for, through the
    // translator, so a translated Command lifts its synthetic Control with it.
    // Before the event that exposed it: the click or key that follows must not
    // arrive wearing a modifier nobody is holding.
    const releaseLapsed = (
      lapsed: string[],
      e: KeyboardEvent | MouseEvent | TouchEvent,
    ) => {
      for (const code of lapsed) {
        emitKey(code, false, capsOf(e), e.metaKey);
      }
    };
    // A pointer event's flags end a Command the translator still holds as well
    // (a key event's are read inside `translate`), for the same reason and in
    // the same place: before the click or scroll that exposed it.
    const releaseLapsedPointer = (e: MouseEvent | TouchEvent) => {
      releaseLapsed(heldModifiers.lapsed(modifierFlags(e)), e);
      sendWire(macKeys.lapse(e.metaKey, capsOf(e)));
    };
    const sendTranslated = (e: KeyboardEvent, pressed: boolean) => {
      e.preventDefault();
      releaseLapsed(heldModifiers.key(e.code, pressed, modifierFlags(e)), e);
      emitKey(
        e.code,
        pressed,
        e.getModifierState("CapsLock"),
        e.metaKey,
        layoutKey(e, IS_MAC_HOST),
      );
    };
    const onKeyDown = (e: KeyboardEvent) => sendTranslated(e, true);
    const onKeyUp = (e: KeyboardEvent) => sendTranslated(e, false);
    const onBlur = () => releaseAll();
    releaseKeysRef.current = releaseKeys;
    localShortcutRef.current = () => macKeys.noteCommandUsedLocally();

    window.addEventListener("mousemove", onMouseMove);
    el.addEventListener("mousedown", onMouseDown);
    window.addEventListener("mouseup", onMouseUp);
    window.addEventListener("scroll", invalidatePointerRect, {
      capture: true,
      passive: true,
    });
    window.addEventListener("resize", invalidatePointerRect);
    el.addEventListener("wheel", onWheel, { passive: false });
    el.addEventListener("contextmenu", onContextMenu);
    for (const type of ["gesturestart", "gesturechange", "gestureend"]) {
      el.addEventListener(type, onGesture, { passive: false });
    }
    // Capture phase: the gesture listeners consume touches with
    // stopImmediatePropagation, which would skip a later bubble listener on
    // this same element.
    el.addEventListener("touchstart", onTouchStart, {
      capture: true,
      passive: true,
    });
    for (const type of ["touchmove", "touchend"] as const) {
      el.addEventListener(type, onTouchFlags, { capture: true, passive: true });
    }
    // Keyboard is scoped to the focused overlay (not window) so the remote
    // surface only grabs keys when the user is interacting with it.
    el.addEventListener("keydown", onKeyDown);
    el.addEventListener("keyup", onKeyUp);
    el.addEventListener("blur", onBlur);

    return () => {
      // Let go of whatever the remote is holding while the listeners that would
      // have released it are still here: opening the menu is one of the ways
      // this teardown runs, and a key held into it would stick on the guest.
      releaseAll();
      gestures?.detach();
      releaseKeysRef.current = null;
      localShortcutRef.current = null;
      window.removeEventListener("mousemove", onMouseMove);
      el.removeEventListener("mousedown", onMouseDown);
      window.removeEventListener("mouseup", onMouseUp);
      window.removeEventListener("scroll", invalidatePointerRect, {
        capture: true,
      });
      window.removeEventListener("resize", invalidatePointerRect);
      el.removeEventListener("wheel", onWheel);
      el.removeEventListener("contextmenu", onContextMenu);
      for (const type of ["gesturestart", "gesturechange", "gestureend"]) {
        el.removeEventListener(type, onGesture);
      }
      el.removeEventListener("touchstart", onTouchStart, { capture: true });
      for (const type of ["touchmove", "touchend"] as const) {
        el.removeEventListener(type, onTouchFlags, { capture: true });
      }
      el.removeEventListener("keydown", onKeyDown);
      el.removeEventListener("keyup", onKeyUp);
      el.removeEventListener("blur", onBlur);
    };
  }, [
    overlayRef,
    canvasRef,
    graphicsRef,
    marksRef,
    syncCursor,
    viewOnly,
    held,
    covered,
    stalled,
  ]);

  // The desktop takes the keyboard as soon as it is on screen, so the first
  // thing typed reaches the remote — the surface is the only thing on it worth
  // focusing, and a keyboard is not obliged to wait for a pointer to arrive
  // first. Not on the picker, whose own controls own focus there.
  //
  // And takes it back the moment nothing is over it any more, which is the same
  // sentence: the key listeners live on the surface, so reattaching them to an
  // unfocused surface is a live desktop that nothing types into. Every way out of
  // view-only lands here — the ✕, the chord that hides the whole menu, a button
  // that closed the drawer behind it — rather than each of them remembering. The
  // one panel that wants the keys for itself still gets them: the clipboard editor
  // opens only once its fetch has answered, which is a later commit than the one
  // that closed the drawer, so its own focus lands after this.
  useEffect(() => {
    if (mode !== "desktop" || viewOnly || held || covered || stalled) {
      return;
    }
    overlayRef.current?.focus({ preventScroll: true });
  }, [mode, viewOnly, held, covered, stalled, overlayRef]);

  // The page's own check on the socket its input leaves by, for as long as a
  // desktop is up on it. A second display's tab sends on its display socket and
  // is not watched.
  useEffect(() => {
    if (mode !== "desktop" || status !== "connected" || tabDisplay !== null) {
      return;
    }
    const watch = watchLink({
      send(msg) {
        const ws = wsRef.current;
        if (ws?.readyState !== WebSocket.OPEN) {
          return false;
        }
        // Not through `sendRef`: a ping is no reason to flush a pointer move the
        // sender is holding for the next frame.
        ws.send(JSON.stringify(msg));
        return true;
      },
      onChange: setLinkStopped,
    });
    linkWatchRef.current = watch;
    return () => {
      linkWatchRef.current = null;
      watch.stop();
    };
  }, [mode, status, tabDisplay]);

  return {
    status,
    mode,
    connectError,
    pendingTarget,
    size,
    hostScale,
    renderPlan,
    oversize,
    connection,
    canAudio,
    audioEnabled,
    audioBlock,
    audioError,
    videoError,
    // What the sound and the picture actually are, for the card's Audio and Video
    // rows: the codec each decoder was built with, which the render plan does not
    // say and which nothing else on screen writes down.
    audioStream,
    videoStream,
    hostPicture,
    canCamera,
    cameraPlugged,
    cameraError,
    cameraStreaming,
    canMic,
    micPlugged,
    micError,
    micStreaming,
    displays,
    activeDisplayId,
    remoteClipboard,
    // The preference and the three-way verdict, which the toolbar shows
    // separately: a Mac guest or a non-Mac host makes translation inapplicable
    // without the user having turned anything off.
    macKeyOverridesEnabled,
    macKeyOverridesActive,
    isMacHost: IS_MAC_HOST,
    remoteIsMac,
    setMacKeyOverridesEnabled,
    // The cover over a settling High Performance resize.
    remoteResizing,
    screenUnavailable,
    pictureWithheld,
    withheldHevc,
    // The remote, or this page's link to the gateway, has stopped answering.
    hostSilent,
    linkStopped,
    // A display's tab whose session's page is away from the gateway.
    pageAway,
    viewOnly,
    setViewOnly,
    onLocalShortcut,
    takeOver,
    retry,
    releaseTab,
    dismissConnectError,
    connect,
    switchTarget,
    selectDisplay,
    setAudio,
    sendKeyCombo,
    requestClipboard,
    sendClipboard,
    clipboardCopying,
    setBottomInset,
    canvasGeneration,
  };
}
