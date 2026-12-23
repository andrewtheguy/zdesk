import { useCallback, useEffect, useRef } from "react";
import DisplayMenu from "./DisplayMenu.tsx";
import { displayLabel } from "./displayLabel.ts";
import FloatingMenu from "./FloatingMenu.tsx";
import { type PlainKey, t } from "./i18n/index.ts";
import { keepsEndedWorkers, saysOutOfMemory } from "./memoryBudget.ts";
import type { DisplayInfo, HoldCause } from "./protocol.ts";
import { asksToReconnect } from "./reconnect.ts";
import TargetPicker from "./TargetPicker.tsx";
import {
  CAN_PINCH_ZOOM,
  type ConnectionStatus,
  type RemoteSize,
  useRemoteDesktop,
} from "./useRemoteDesktop.ts";

const STATUS_LABEL: Record<ConnectionStatus, PlainKey> = {
  connecting: "common.connecting",
  // The gateway has given this browser the session and has yet to announce the
  // remote's desktop: it may still be dialling a remote that never answers.
  connected: "status.connected",
  reconnecting: "status.reconnecting",
  busy: "status.busy",
  takenOver: "status.takenOver",
  failed: "status.failed",
  unavailable: "status.unavailable",
  idle: "status.idle",
  stale: "status.stale",
};

// Why a High Performance Mac's display has no picture at this size: which
// picture it withheld, and of what size, as far as either is known.
function withheldHint(hevc: boolean, size: RemoteSize | null): string {
  if (size === null) {
    return hevc ? t("status.withheld.hevc") : t("status.withheld.any");
  }
  const sized = { w: size.w, h: size.h };
  return hevc
    ? t("status.withheld.hevcSized", sized)
    : t("status.withheld.anySized", sized);
}

// The notice over a desktop with no picture, offering every display but the one
// being sent, which is the one held: past the ceiling of the video stream that
// carries it, a wlshare output's video, in the pixels the remote sends (`size`
// here). The tiles the gateway codes and a Mac's own rectangles have no ceiling,
// so only a stream's desktop is ever held. A click sends a `selectDisplay` and
// nothing else: the notice comes down when the gateway says the desktop has a
// picture again.
function OversizeNotice({
  size,
  displays,
  activeDisplayId,
  onSelectDisplay,
}: {
  size: RemoteSize;
  displays: DisplayInfo[];
  activeDisplayId: number | null;
  onSelectDisplay: (id: number) => void;
}) {
  const others = displays.filter((display) => display.id !== activeDisplayId);
  return (
    <div className="oversize-overlay" role="alert">
      <span className="status">{t("status.oversize")}</span>
      <span className="status-hint">
        {t("status.oversize.why", { w: size.w, h: size.h })}
      </span>
      {others.length > 0 ? (
        <>
          <span className="status-hint">{t("status.oversize.choose")}</span>
          <div className="oversize-displays">
            {others.map((display) => (
              <button
                type="button"
                key={display.id}
                className="status-action"
                onClick={() => onSelectDisplay(display.id)}
              >
                {displayLabel(display)}
              </button>
            ))}
          </div>
        </>
      ) : (
        <span className="status-hint">{t("status.oversize.wait")}</span>
      )}
    </div>
  );
}

// What can lie over a live session's desktop, under the menu, which stays the way
// to another target from all of them.
function SessionCovers({
  resizing,
  unavailable,
  withheld,
  hevc,
  oversize,
  size,
  displays,
  activeDisplayId,
  onSelectDisplay,
  stopped,
}: {
  // What has stopped answering, null while everything does.
  stopped: "gateway" | "remote" | null;
  resizing: boolean;
  unavailable: boolean;
  withheld: boolean;
  // The session passes the Mac's H.264 to a browser that takes its HEVC as
  // well, which may come where the H.264 does not.
  hevc: boolean;
  oversize: HoldCause | null;
  size: RemoteSize | null;
  displays: DisplayInfo[];
  activeDisplayId: number | null;
  onSelectDisplay: (id: number) => void;
}) {
  return (
    <>
      {/* A High Performance resize that has not settled: the Mac's intermediate
          modes and repaints stay behind this, as they do behind Apple's own
          client's. It sits below the menu, so the menu stays reachable, and
          nothing is sent to the Mac while it is up; the gateway says when it
          comes down. */}
      {resizing && (
        <output className="resize-overlay">
          <span className="status">{t("status.resizing")}</span>
        </output>
      )}

      {/* A High Performance Mac whose media stream has sent no picture of this
          display: at connect, after a display change, and when the Mac restarts
          its stream. Nothing else is that session's picture, so the page says so
          rather than showing an empty or stale canvas. Like the resize notice it
          holds input back: a key or a click would land on a display nobody is
          looking at. The resize notice stands in front while both hold. */}
      {unavailable && !withheld && !resizing && (
        <output className="resize-overlay">
          <span className="status">{t("status.screenUnavailable")}</span>
          <span className="status-hint">
            {t("status.screenUnavailable.hint")}
          </span>
        </output>
      )}

      {/* The same gap, once the Mac has said it sends no picture of a display
          this size: waiting brings none, and another size may. The Mac gives no
          reason, and the one seen at a supported size is its H.264 sent whole,
          where the HEVC came, so the notice names no direction to resize in and
          offers the HEVC where the gateway says this browser takes it. */}
      {unavailable && withheld && !resizing && (
        <div className="resize-overlay" role="alert">
          <span className="status">{t("status.withheld")}</span>
          <span className="status-hint">{withheldHint(hevc, size)}</span>
        </div>
      )}

      {/* A desktop past its video stream's ceiling, a wlshare output's: no picture
          is shown, and the session stays up for the one way out, a smaller desktop
          from the remote. Choosing one of its displays is that way where it lists
          them, so they are offered here and not only in the menu. It takes the
          pointer, since the remote under it is not on screen. */}
      {oversize && size && (
        <OversizeNotice
          size={size}
          displays={displays}
          activeDisplayId={activeDisplayId}
          onSelectDisplay={onSelectDisplay}
        />
      )}

      {stopped && <NotResponding what={stopped} />}
    </>
  );
}

// The desktop while what it shows has stopped answering: the remote, by its own
// beat as the gateway heard it, or this page's link to the gateway, by the
// page's pings (linkWatch.ts). The picture under it is the last that arrived,
// and looks alive, which is what a second and a third click at it are made on.
// So it is dimmed and labelled as the menu's view-only cover is, takes the
// pointer as that does, and the hook sends nothing meanwhile. It comes down by
// itself.
function NotResponding({ what }: { what: "gateway" | "remote" }) {
  return (
    <div className="view-only not-responding" role="alert">
      <span className="view-only-label">
        <span className="not-responding-what">
          {what === "gateway"
            ? t("status.notResponding.gateway")
            : t("status.notResponding.remote")}
        </span>
        <span className="status-hint">{t("status.notResponding.hint")}</span>
      </span>
    </div>
  );
}

// Which of the two has stopped. The link to the gateway is named where both
// have: nothing the gateway says of the remote is arriving either.
function stoppedAnswering(linkStopped: boolean, hostSilent: boolean) {
  if (linkStopped) {
    return "gateway";
  }
  return hostSilent ? "remote" : null;
}

// What stands over the page while there is no desktop to show: the connection's
// lifecycle, a claim conflict, or the gap before the first frame.
function StatusOverlay({
  branding,
  status,
  connectError,
  tabDisplay,
  onTakeOver,
  onRetry,
}: {
  branding: string;
  status: ConnectionStatus;
  connectError: string | null;
  tabDisplay: number | null;
  onTakeOver: () => void;
  onRetry: () => void;
}) {
  return (
    <div className="status-overlay">
      <span className="status-brand">{branding}</span>
      <span className={`status status-${status}`}>
        {tabDisplay !== null && status === "takenOver"
          ? t("status.display.takenOver")
          : tabDisplay !== null && status === "busy"
            ? t("status.display.busy")
            : t(STATUS_LABEL[status])}
      </span>
      {/* Why the session is not up, when the reason is known. "Reconnecting…"
          is true and unhelpful next to "the server answered 502", and the
          picker is not on screen to carry it while the overlay is. */}
      {connectError && <span className="status-hint">{connectError}</span>}
      {status === "busy" && (
        <>
          <span className="status-hint">
            {tabDisplay === null
              ? t("status.busy.hint")
              : t("status.display.busy.hint", { display: tabDisplay })}
          </span>
          <button type="button" className="status-action" onClick={onTakeOver}>
            {t("status.takeOver")}
          </button>
        </>
      )}
      {(status === "failed" || status === "unavailable") && (
        <button type="button" className="status-action" onClick={onRetry}>
          {t("status.retry")}
        </button>
      )}
      {/* A display's tab that was disconnected from its menu: one tab shows the
          display at a time, and the one that connects takes it. */}
      {status === "idle" && (
        <>
          <span className="status-hint">
            {t("status.idle.hint", { display: tabDisplay ?? "" })}
          </span>
          <button type="button" className="status-action" onClick={onRetry}>
            {t("status.connect")}
          </button>
        </>
      )}
      {status === "stale" && (
        <button
          type="button"
          className="status-action"
          onClick={() => location.reload()}
        >
          {t("common.reload")}
        </button>
      )}
      {status === "takenOver" && (
        <>
          <span className="status-hint">
            {tabDisplay === null
              ? t("status.takenOver.hint")
              : t("status.display.takenOver.hint", { display: tabDisplay })}
          </span>
          <button type="button" className="status-action" onClick={onTakeOver}>
            {t("status.takeBack")}
          </button>
        </>
      )}
    </div>
  );
}

export default function RemoteDesktop({
  branding,
  tabDisplay,
  onLogout,
  onUnauthorized,
}: {
  /** Deployment display name shown on the interstitials. */
  branding: string;
  /** The display this page shows in a tab of its own (`/display/N`), beside the
   *  session another tab of this browser holds: its picture and input, a menu
   *  of its own for what is this tab's, and no picker. Null on the page that
   *  holds the session. */
  tabDisplay: number | null;
  onLogout: () => void;
  onUnauthorized: () => void;
}) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const graphicsRef = useRef<HTMLCanvasElement>(null);
  const marksRef = useRef<HTMLDivElement>(null);
  const overlayRef = useRef<HTMLDivElement>(null);
  const pointerRef = useRef<HTMLImageElement>(null);
  // The keyboard belongs to the overlay, whose key listeners are scoped to it
  // rather than the window; the menu calls this when a control of its own has
  // taken focus and is done with it. See FloatingMenu and useRemoteDesktop.
  const focusDesktop = useCallback(
    () => overlayRef.current?.focus({ preventScroll: true }),
    [],
  );
  const {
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
    macKeyOverridesEnabled,
    macKeyOverridesActive,
    isMacHost,
    remoteIsMac,
    setMacKeyOverridesEnabled,
    remoteResizing,
    screenUnavailable,
    pictureWithheld,
    withheldHevc,
    hostSilent,
    linkStopped,
    pageAway,
    setViewOnly,
    onLocalShortcut,
    takeOver,
    retry,
    dismissConnectError,
    releaseTab,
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
  } = useRemoteDesktop(
    canvasRef,
    graphicsRef,
    marksRef,
    overlayRef,
    pointerRef,
    onUnauthorized,
    tabDisplay,
  );

  // A speaker on the tab title while sound is playing, and a camera or a
  // microphone while the remote is using this browser's — the one place the desktop has room to say so, and for the camera and the
  // microphone it is also the honest little recording light. At the *front*,
  // not the end: a tab title is truncated from the right, so a suffix is the
  // first thing to vanish. Desktop only, so the picker's tab stays the plain
  // branding.
  useEffect(() => {
    const marks =
      mode === "desktop"
        ? `${cameraStreaming ? "🎥 " : ""}${micStreaming ? "🎤 " : ""}${audioEnabled ? "🔊 " : ""}`
        : "";
    const shown =
      tabDisplay === null
        ? ""
        : `${t("display.numbered", { display: tabDisplay })} · `;
    document.title = `${marks}${shown}${branding}`;
  }, [mode, audioEnabled, cameraStreaming, micStreaming, branding, tabDisplay]);

  // The status overlay covers the connection lifecycle (connecting/reconnecting)
  // and the claim conflicts (busy/takenOver); in the desktop it also covers the
  // gap before the first frame. The picker owns the screen once connected.
  const showStatus = status !== "connected" || (mode === "desktop" && !size);

  return (
    /* screen-touch swaps native scrolling for the gesture transform
       (pinch zoom + pan) and stretches the input overlay over the whole
       viewport so gestures land everywhere — see index.css. */
    <div className={`screen${CAN_PINCH_ZOOM ? " screen-touch" : ""}`}>
      <div className="surface">
        {/* Starts 0×0 so no ghost block shows before the first resize; the
            resize handler keeps the full pixel bitmap separate from its
            remote-point CSS size. Kept
            mounted in both modes so the hook's canvas ref stays stable, and
            replaced, with the one below, only when a session's end takes the
            paint worker they were transferred to (desktopPainter.ts). */}
        <canvas
          key={`picture-${canvasGeneration}`}
          ref={canvasRef}
          className="framebuffer"
          width={0}
          height={0}
        />
        {/* What is drawn on the GPU is drawn here and not on the canvas above:
            an RDP host's graphics pipeline, passed through, and a software
            decoder's pictures (glPicture.ts). The paint worker shows it
            while it holds one of them. It takes the canvas above's box, and
            lies under the input overlay like it. */}
        <canvas
          key={`graphics-${canvasGeneration}`}
          ref={graphicsRef}
          className="framebuffer graphics"
          width={0}
          height={0}
        />
        {/* The outlines of wlshare's marks of its moving regions, which only a
            wlshare set to look into them sends (regionMarks.ts): over the
            picture and none of it, in the canvas's box and under the input
            overlay. Its children are the hook's. */}
        <div ref={marksRef} className="region-marks" aria-hidden="true" />
        {/* Transparent overlay captures mouse + keyboard input. tabIndex
            makes the div focusable — without it, focus() in the mousedown
            handler is a no-op and the keydown/keyup listeners (scoped to
            the focused overlay, not window) never fire. */}
        <div
          ref={overlayRef}
          className="input-overlay"
          role="application"
          // biome-ignore lint/a11y/noNoninteractiveTabindex: the remote-desktop surface (role=application) must take focus to receive keyboard input
          tabIndex={0}
        />
        {/* The pointer for the touch gesture layer's virtual cursor, drawn
            only when the engine sends cursor shapes instead of compositing
            them (VNC). Sized and positioned imperatively by the hook; hidden
            by default, and decorative, so it carries no alt text. */}
        <img ref={pointerRef} className="remote-pointer" alt="" />
      </div>

      {/* The floating menu is desktop-only; its End session button returns to
          the picker (see FloatingMenu.tsx), and Log out ends the login. A second
          display's tab has a menu of its own instead, for this tab's full screen. */}
      {mode === "desktop" &&
        (tabDisplay !== null ? (
          <DisplayMenu
            display={tabDisplay}
            connected={status === "connected"}
            size={size}
            videoStream={videoStream}
            isMacHost={isMacHost}
            onLocalShortcut={onLocalShortcut}
            onFocusDesktop={focusDesktop}
            onViewOnlyChange={setViewOnly}
            onDisconnect={releaseTab}
          />
        ) : (
          <FloatingMenu
            onLogout={onLogout}
            onUnauthorized={onUnauthorized}
            onSwitchTarget={switchTarget}
            sendKeyCombo={sendKeyCombo}
            onKeyboardInset={setBottomInset}
            remoteClipboard={remoteClipboard}
            onFetchClipboard={requestClipboard}
            onSendClipboard={sendClipboard}
            onClipboardCopying={clipboardCopying}
            displays={displays}
            activeDisplayId={activeDisplayId}
            onSelectDisplay={selectDisplay}
            size={size}
            hostScale={hostScale}
            connection={connection}
            renderPlan={renderPlan}
            oversize={oversize}
            canAudio={canAudio}
            audioEnabled={audioEnabled}
            audioBlock={audioBlock}
            audioError={audioError}
            audioStream={audioStream}
            videoStream={videoStream}
            hostPicture={hostPicture}
            onAudioChange={setAudio}
            canCamera={canCamera}
            cameraPlugged={cameraPlugged}
            cameraError={cameraError}
            cameraStreaming={cameraStreaming}
            canMic={canMic}
            micPlugged={micPlugged}
            micError={micError}
            micStreaming={micStreaming}
            macKeyOverridesEnabled={macKeyOverridesEnabled}
            macKeyOverridesActive={macKeyOverridesActive}
            isMacHost={isMacHost}
            remoteIsMac={remoteIsMac}
            onMacKeyOverridesChange={setMacKeyOverridesEnabled}
            onLocalShortcut={onLocalShortcut}
            onFocusDesktop={focusDesktop}
            onViewOnlyChange={setViewOnly}
            desktopShown={!showStatus}
          />
        ))}

      {/* The post-login target picker: shown once the slot is held and no
          target is connected. */}
      {status === "connected" && mode === "picker" && tabDisplay === null && (
        <TargetPicker
          branding={branding}
          connect={connect}
          pendingTarget={pendingTarget}
          connectError={connectError}
          dismissConnectError={dismissConnectError}
          onLogout={onLogout}
          onUnauthorized={onUnauthorized}
        />
      )}

      {/* A video target this browser cannot decode. Its own banner rather than a
          line in the status overlay, because the overlay hides itself the moment the
          session is up — and this is a session that *is* up, showing nothing. It is
          also not `connectError`: nothing is wrong with the session or the gateway,
          it is this browser that cannot decode what is arriving. One that ran
          out of memory says so, and how to get the memory back: a reload, which
          the page reattaches to the session as it was after, or on an iPhone or
          an iPad, where a reload does not give it back, a new tab
          (`keepsEndedWorkers`). A picture that ended until a reload, such as
          one whose WebGL context the browser took away, offers that reload as
          a button (`asksToReconnect`). */}
      {videoError && mode === "desktop" && (
        <div className="video-banner" role="alert">
          {saysOutOfMemory(videoError) &&
            (keepsEndedWorkers() ? (
              <p className="video-banner-lead">
                {t("video.outOfMemory.newTab")}
              </p>
            ) : (
              <p className="video-banner-lead">
                {t("video.outOfMemory.reload")}
              </p>
            ))}
          {videoError}
          {(saysOutOfMemory(videoError)
            ? !keepsEndedWorkers()
            : asksToReconnect(videoError)) && (
            <button
              type="button"
              className="status-action video-banner-action"
              onClick={() => location.reload()}
            >
              {t("common.reload")}
            </button>
          )}
        </div>
      )}

      {mode === "desktop" && !showStatus && (
        <SessionCovers
          resizing={remoteResizing}
          unavailable={screenUnavailable}
          withheld={pictureWithheld}
          hevc={withheldHevc}
          oversize={oversize}
          size={size}
          displays={displays}
          activeDisplayId={activeDisplayId}
          onSelectDisplay={selectDisplay}
          stopped={stoppedAnswering(linkStopped, hostSilent)}
        />
      )}

      {/* A display's tab whose session's page has gone: closed, reloading, or
          its socket dropped. The display is live and takes input for as long as
          the gateway keeps the session for that page, so this covers none of it
          and takes no pointer, and says what ends it. It is up from the tab's
          socket attaching and not from its display's first size, which a tab
          opened while the page is away may wait on with the grace running. It
          stands down for the video banner, which is shown in the same place
          and has the one action the tab can take. */}
      {pageAway &&
        !videoError &&
        mode === "desktop" &&
        status === "connected" && (
          <div className="page-away" role="alert">
            <span className="page-away-what">{t("status.pageAway")}</span>
            <span className="status-hint">{t("status.pageAway.hint")}</span>
          </div>
        )}

      {showStatus && (
        <StatusOverlay
          branding={branding}
          status={status}
          connectError={connectError}
          tabDisplay={tabDisplay}
          onTakeOver={takeOver}
          onRetry={retry}
        />
      )}
    </div>
  );
}
