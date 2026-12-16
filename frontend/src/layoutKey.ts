// What the browser's own keyboard layout typed, as the `key` of a key message.
//
// RFB sends characters rather than keys, so a `wlshare` target is sent the
// character a press typed here — `KeyboardEvent.key` — and not the one a US
// keyboard would type at that place (src/vnc_layout.rs). This is the page's half
// of it: the one thing only the page knows is that it is on a Mac.
//
// On a Mac, Option is both Alt and the key that picks a layout's extra
// characters: a German Mac types @ with Option-L, a US one ƒ with Option-F. Option
// is reported as `AltGraph`, the layout's level key, as AltGr is elsewhere, so
// the gateway holds it back while what is typed under it is a character. Only an
// ASCII one is reported as typed: a German Mac's @ [ ] { } | \ reach the remote,
// while a US Mac's Option characters, every one of them non-ASCII, are reported
// as none, and Option goes out as the Alt of Alt-F or Alt-period.

/// The `key` a key message carries for this event.
export function layoutKey(
  event: Pick<KeyboardEvent, "code" | "key" | "altKey">,
  mac: boolean,
): string {
  if (!mac) {
    return event.key;
  }
  if (event.code === "AltLeft" || event.code === "AltRight") {
    return "AltGraph";
  }
  if (event.altKey && !isAsciiCharacter(event.key)) {
    return "";
  }
  return event.key;
}

/// A printable ASCII character other than the space: what Option may type.
function isAsciiCharacter(key: string): boolean {
  return key.length === 1 && key >= "!" && key <= "~";
}
