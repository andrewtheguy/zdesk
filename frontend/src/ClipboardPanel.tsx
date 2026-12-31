import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useDockedHeight, useIsDesktop } from "./dockedPanel.ts";
import { language, t } from "./i18n/index.ts";
import {
  type ClipboardOutcome,
  MAX_CLIPBOARD_BYTES,
  type RemoteClipboard,
} from "./protocol.ts";

// Deliberately follows tmp/zdesk-old's clipboard state machine: the remote
// value starts as a metadata card, revealing it turns that same slot into the
// editable textarea, and closing the panel throws the manual state away. The
// difference is storage — the plaintext snapshot came from zdesk on Fetch;
// it is not encrypted into localStorage by this browser.

const NOTICE_MS = 1800;
const CRC32_POLYNOMIAL = 0xedb88320;
const encoder = new TextEncoder();

const CRC32_TABLE = (() => {
  const table = new Uint32Array(256);
  for (let i = 0; i < 256; i += 1) {
    let c = i;
    for (let j = 0; j < 8; j += 1) {
      c = (c & 1) === 1 ? CRC32_POLYNOMIAL ^ (c >>> 1) : c >>> 1;
    }
    table[i] = c >>> 0;
  }
  return table;
})();

function computeCrc32Hex(bytes: Uint8Array): string {
  let crc = 0xffffffff;
  for (const byte of bytes) {
    const tableIndex = (crc ^ byte) & 0xff;
    crc = (crc >>> 8) ^ CRC32_TABLE[tableIndex];
  }
  const normalized = (crc ^ 0xffffffff) >>> 0;
  return normalized.toString(16).padStart(8, "0");
}

interface ClipboardPanelProps {
  // Resolves with the engine's word on the send, or null when none came.
  onSend: (text: string) => Promise<ClipboardOutcome | null>;
  // Called as a Copy begins; what it returns is told the text once this browser
  // accepts it.
  onCopying: () => (text: string) => void;
  remoteClipboard: RemoteClipboard | null;
  onClose: () => void;
  onDockedHeightChange?: (px: number) => void;
}

export function ClipboardPanel({
  onSend,
  onCopying,
  remoteClipboard,
  onClose,
  onDockedHeightChange,
}: ClipboardPanelProps) {
  const [clipboardInput, setClipboardInput] = useState("");
  const [isManualInputActive, setIsManualInputActive] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  // Sends still waiting on the engine's answer. Shown apart from the notice,
  // which clears itself sooner than an answer may take.
  const [sending, setSending] = useState(0);
  const panelRef = useRef<HTMLDivElement>(null);
  const clipboardInputRef = useRef<HTMLTextAreaElement>(null);

  useDockedHeight(panelRef, !useIsDesktop(), onDockedHeightChange);

  const isRemoteMetadataMode = remoteClipboard !== null && !isManualInputActive;
  // The remote's clipboard was refused for its size, so there is nothing to
  // conceal, reveal or copy — only the size to report. Kept distinct from an
  // empty clipboard, which is what a truncating transfer would have looked like.
  const oversizedBytes =
    isRemoteMetadataMode && remoteClipboard
      ? remoteClipboard.oversizedBytes
      : null;
  // A plain VNC server that has shown no clipboard at all. Said for as long as
  // that holds, whichever view the panel is in: it bears on Send as much as on
  // the empty card, and the next reply or push that proves otherwise clears it.
  const unconfirmed = remoteClipboard?.unconfirmed ?? false;
  const remoteBytes = useMemo(
    () => encoder.encode(remoteClipboard?.text ?? ""),
    [remoteClipboard?.text],
  );
  const metadataLines = useMemo(() => {
    if (!remoteClipboard) {
      return [];
    }
    const changedAt =
      remoteClipboard.changedAtMs === null
        ? t("clipboard.meta.unknown")
        : new Date(remoteClipboard.changedAtMs).toLocaleString(language(), {
            dateStyle: "short",
            timeStyle: "medium",
          });
    if (remoteClipboard.oversizedBytes !== null) {
      return [
        t("clipboard.meta.length", { bytes: remoteClipboard.oversizedBytes }),
        t("clipboard.meta.limit", { bytes: MAX_CLIPBOARD_BYTES }),
        t("clipboard.meta.at", { at: changedAt }),
      ];
    }
    return [
      `CRC32 ${computeCrc32Hex(remoteBytes)}`,
      t("clipboard.meta.length", { bytes: remoteBytes.byteLength }),
      t("clipboard.meta.at", { at: changedAt }),
    ];
  }, [remoteClipboard, remoteBytes]);

  useEffect(() => {
    if (notice === null) {
      return;
    }
    const timer = setTimeout(() => setNotice(null), NOTICE_MS);
    return () => clearTimeout(timer);
  }, [notice]);

  // As in zdesk-old, only an already-manual/empty input gets focus. The
  // metadata card remains the first deliberate action for a fetched snapshot.
  useEffect(() => {
    if (!isRemoteMetadataMode) {
      clipboardInputRef.current?.focus();
    }
  }, [isRemoteMetadataMode]);

  const revealRemoteClipboard = useCallback(() => {
    if (!remoteClipboard) {
      return;
    }
    setClipboardInput(remoteClipboard.text);
    setIsManualInputActive(true);
  }, [remoteClipboard]);

  // The editor with nothing in it, for a remote clipboard there is no text for.
  const startManualInput = useCallback(() => {
    setClipboardInput("");
    setIsManualInputActive(true);
  }, []);

  // Why Copy has nothing to put on this browser's clipboard. The two cases look
  // identical from here — both are empty text — and only one of them means the
  // remote copied nothing.
  const emptyCopyNotice =
    oversizedBytes === null
      ? t("clipboard.nothingToCopy")
      : t("clipboard.tooLargeNotice");

  const selectClipboardText = useCallback((target: HTMLTextAreaElement) => {
    target.focus();
    target.select();
    target.setSelectionRange(0, target.value.length);
  }, []);

  const handleSend = useCallback(() => {
    const bytes = encoder.encode(clipboardInput).byteLength;
    if (bytes > MAX_CLIPBOARD_BYTES || isRemoteMetadataMode) {
      return;
    }
    // The remote takes ownership of whatever arrives, so an empty send would
    // wipe its clipboard rather than leave it alone.
    if (clipboardInput.length === 0) {
      setNotice(t("clipboard.enterFirst"));
      return;
    }
    setNotice(null);
    setSending((n) => n + 1);
    void onSend(clipboardInput).then((outcome) => {
      setSending((n) => n - 1);
      // Said only where the remote said it: a Windows host or wlshare. A server
      // whose protocol confirms nothing gets the weaker word, and the weakest
      // where it has shown no clipboard at all.
      if (outcome === "taken") {
        setNotice(t("clipboard.sent"));
      } else if (outcome === "refused") {
        setNotice(t("clipboard.sendRefused"));
      } else if (outcome === "unconfirmed") {
        setNotice(
          unconfirmed
            ? t("clipboard.sentUnconfirmed")
            : t("clipboard.sentNoConfirm"),
        );
      } else {
        setNotice(t("clipboard.sendNoAnswer"));
      }
    });
  }, [clipboardInput, isRemoteMetadataMode, onSend, unconfirmed]);

  const handleCopy = useCallback(async () => {
    const text =
      isRemoteMetadataMode && remoteClipboard
        ? remoteClipboard.text
        : clipboardInput;
    // Same reason in the other direction: writing an empty string is not a
    // no-op, it clears this browser's clipboard.
    if (text.length === 0) {
      setNotice(emptyCopyNotice);
      return;
    }
    // One path. `navigator.clipboard` exists here — a secure context is what this
    // client starts on — and this runs inside the Copy button's own click, which is
    // the gesture `writeText` asks for. A refusal is the browser or the user saying
    // no, and the honest answer to that is to say so: an `execCommand` fallback would
    // be a second implementation of Copy, kept alive for a case that no longer exists.
    const copied = onCopying();
    try {
      await navigator.clipboard.writeText(text);
      copied(text);
      setNotice(t("clipboard.copied"));
    } catch {
      setNotice(t("clipboard.copyRefused"));
    }
  }, [
    clipboardInput,
    emptyCopyNotice,
    isRemoteMetadataMode,
    onCopying,
    remoteClipboard,
  ]);

  const inputBytes = encoder.encode(clipboardInput).byteLength;
  const overCap = inputBytes > MAX_CLIPBOARD_BYTES;

  return (
    <div className="panel" ref={panelRef}>
      <div className="panel-header">
        <span className="panel-title">{t("menu.clipboard")}</span>
        <button
          type="button"
          className="panel-close"
          aria-label={t("clipboard.close")}
          onClick={onClose}
        >
          ✕
        </button>
      </div>

      <div className="cb-input-shell">
        {oversizedBytes !== null ? (
          /* Nothing was transferred, so there is no text behind this to
             reveal. It still switches to the editor, which is the one thing
             left to do from here — otherwise this state has no way out of
             metadata mode and Send stays disabled for the session. */
          <button
            type="button"
            className="cb-metadata-card"
            onClick={startManualInput}
            aria-label={t("clipboard.tooLargeLabel")}
          >
            {metadataLines.map((line) => (
              <span key={line} className="cb-metadata-primary">
                {line}
              </span>
            ))}
            <span className="cb-metadata-secondary">
              {t("clipboard.tooLarge")}
            </span>
          </button>
        ) : isRemoteMetadataMode ? (
          <button
            type="button"
            className="cb-metadata-card"
            onClick={revealRemoteClipboard}
            aria-label={t("clipboard.revealLabel")}
          >
            {metadataLines.map((line) => (
              <span key={line} className="cb-metadata-primary">
                {line}
              </span>
            ))}
            <span className="cb-metadata-secondary">
              {t("clipboard.reveal")}
            </span>
          </button>
        ) : (
          <textarea
            ref={clipboardInputRef}
            className="cb-text"
            value={clipboardInput}
            onChange={(event) => {
              setClipboardInput(event.currentTarget.value);
              setIsManualInputActive(true);
            }}
            onFocus={(event) => selectClipboardText(event.currentTarget)}
            onClick={(event) => selectClipboardText(event.currentTarget)}
            rows={6}
            aria-label={t("clipboard.text")}
            spellCheck={false}
          />
        )}
      </div>

      <div className="cb-actions">
        <button
          type="button"
          className="cb-btn"
          onClick={handleSend}
          disabled={
            isRemoteMetadataMode || overCap || clipboardInput.length === 0
          }
          title={
            overCap
              ? t("clipboard.tooLong", {
                  bytes: inputBytes,
                  limit: MAX_CLIPBOARD_BYTES,
                })
              : undefined
          }
        >
          {t("clipboard.send")}
        </button>
        <button type="button" className="cb-btn" onClick={handleCopy}>
          {t("clipboard.copy")}
        </button>
      </div>

      {unconfirmed && (
        <p className="cb-unconfirmed" role="note">
          {t("clipboard.unconfirmed")}
        </p>
      )}

      <div className="cb-status">
        {!isRemoteMetadataMode && (
          <span className={overCap ? "cb-count cb-count-over" : "cb-count"}>
            {t("clipboard.count", {
              bytes: inputBytes,
              limit: MAX_CLIPBOARD_BYTES,
            })}
          </span>
        )}
        <output className="cb-notice" aria-live="polite">
          {notice ?? (sending > 0 ? t("clipboard.sending") : "")}
        </output>
      </div>
    </div>
  );
}
