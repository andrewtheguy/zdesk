# Apple RFB 003.889, as measured

How a Mac's Screen Sharing behaves on the wire, as far as zDesk depends on it.
None of this is documented by Apple. It was measured on Apple Virtualization
guests and on physical Macs through 2026, and read from the binaries those guests
ship where the wire could not show a server's rules. Most of it was measured
again on 2026-12-28 on macOS 26.7.1, and each figure gives the Mac and the date
it was measured on: "the virtual Mac" is an Apple Virtualization guest, "the Mac
mini" a headless one. A macOS update is free to invalidate any of it.

This document states behaviour and the rules zDesk follows because of it. What a
remeasurement could not confirm is not stated here: it is listed in
[Unconfirmed findings](apple-vnc-889-unconfirmed.md).

The implementation is `src/vnc_record.rs` (the 003.889 record layer),
`src/vnc_apple.rs` (Apple's messages and encodings), `src/vnc_apple_media.rs`
(High Performance's media stream), `src/aac_eld.rs` (what its sound is) and
the two Apple paths in `src/vnc.rs`.

"High Performance" below is Apple's mode: a virtual display and the media stream.
Both modes speak RFB 003.889, Apple's own revision, inside its encrypted record
layer.

| Subtype | Mode | Picture | Sound |
|---|---|---|---|
| `ard` | Standard, the physical displays | the gateway's tiles of the Mac's Full quality, its zlib inflated here; or, started with Adaptive, the Mac's own 8×8 tiles passed | none; the Mac's own output is left alone |
| `ard-high-performance` | High Performance, one virtual display, or two with `virtual_displays = 2` (beta) | HEVC, or H.264 (beta), over the media stream alone, a leg per display; until it is up the page says the screen is not available | AAC-ELD over the media stream |
| `ard` with `virtual_display = true` | Unofficial: Standard's picture on High Performance's one virtual display, resizes included | as `ard` | none; the Mac's own output is left alone |

`ard-high-performance` is High Performance as Apple's viewer has it. Its picture
and its sound are always passed, for the browser to decode: the picture as the
Mac's HEVC, or as the H.264 (beta) it sends where it is asked for that.

**Unofficial:** `virtual_display = true` on an `ard` target keeps that row's
picture and sound — the Mac's own, none — and takes the display from the other: the same
`SetDisplayConfiguration` at setup and on every resize, with no media stream
offered. Apple's viewer never offers a virtual display without the stream, so
nothing but zDesk exercises the Mac's side of this combination. It was tested
against macOS 26.7.1, and against macOS 27.3.1 only riding another viewer's
display (2026-12-28), and a macOS update is free to break it while leaving both
official modes alone.

## Summary

| | |
|---|---|
| Two subtypes | Both speak RFB 003.889 with an encrypted record layer, as Apple's viewer answers every Mac. `subtype = "ard"` is Standard mode, sharing the Mac's physical displays at a fixed size. `ard-high-performance` is High Performance mode, sharing one virtual display the Mac creates at the size the client asks for, or two. |
| Density | A virtual display is asked for at 1x or 2x only; a fractional ratio comes back as a 2x display of the points asked for. Standard mode is scaled by the Mac to the browser's density, and a mixed-density Combined Display view is composed at its points as Apple's viewer composes it: by the gateway for a 1x browser, by the browser for a 2x one. |
| Picture and sound | `ard` inflates the Mac's Full quality and sends it as the gateway's tiles, or passes the Mac's own Adaptive picture where that was chosen, and carries no sound: Standard mode never touches the Mac's sound output. `ard-high-performance` takes both from the media stream, as Apple's viewer does — HEVC and AAC-ELD over SRTP. Its ZRLE rectangles are stepped over unread and never shown, so nothing of them is decoded: until the stream is up and across display changes the page says the screen is not available and sends the Mac no input. |
| Not implemented | Apple's fixed resolution presets; logins other than SRP in type 33's envelope and type 30. |

## Remote Management access

Rule out the Mac's Remote Management permissions before treating an
authentication failure as a protocol fault. When the account lacks permission,
the login completes before the Mac refuses, exactly as it does for a wrong
password: over type 30, an account taken off Screen Sharing's access list got the same
`result 1`, with no reason and the connection left open, and the Mac logged both
the same way (virtual Mac, macOS 26.7.1, 2026-12-28). Both Apple subtypes then
report `VNC authentication failed: the Mac refused the login (result 1)`, which
does not tell the two causes apart, and nor does how long the refusal took (see
[Other login types](#other-login-types)).

Remote Management's default **All users** setting rejects valid account
credentials (2026-09-19). Add the account to the per-user access list and grant at least
**Observe** and **Control** (the Mac records this as `ARD_AllLocalUsers = 0` in
`/Library/Preferences/com.apple.RemoteManagement`). Configure it under System
Settings → General → Sharing → Remote Management (ⓘ) → the account, or over SSH:

```sh
sudo /System/Library/CoreServices/RemoteManagement/ARDAgent.app/Contents/Resources/kickstart \
  -configure -access -on -users <account> -privs -all -restart -agent
```

**VNC viewers may control screen with password** is for RFB security type 2.
zDesk logs in with the account's own password, so it does not need that setting:
by SRP where the Mac lists it, as Apple's viewer does, and by type 30 where it
does not (see [Other login types](#other-login-types)).

## The two modes in Apple's viewer

Apple's viewer's connection sheet offers **Standard**, with a choice of Adaptive
or Full quality, or **High Performance**, with one or two virtual displays. The
choice is made after ServerInit; the handshake before it is the same in both
modes (see [Connecting](#connecting)).

| | Standard | High Performance |
|---|---|---|
| Encodings | Adaptive: Apple's private `0x3f3` and `0x3ea`, then zlib and ZRLE. Full: zlib, then ZRLE. | The media stream (1010), then as Adaptive. |
| Displays | The physical ones, selected with `SetDisplay`, scaled with `SetServerScaling`. | One or two virtual displays from `SetDisplayConfiguration`, 60 Hz unless a preference says otherwise. |
| Quality menu | Adaptive or Full, selecting RFB framebuffer encodings. | No choice. The control is disabled while the media stream runs; its separate rate controller is automatic. |
| Refused beside it | A virtual display, dynamic resolution, HDR. | No virtual display, or a screen other than the virtual ones. |

Standard's **Adaptive** label does not name a High Performance setting. The
High Performance video profile always enables AVConference's rate adaptation,
with fixed 20 and 60 Mbit/s bounds on its target, whether or not its reports can make the
encoder move between them. The viewer exposes no switch for it. See
[Rate control](#rate-control).

- **A Mac without High Performance.** Apple's viewer offers the mode only when the
  Mac's ServerInit lists `SetDisplayConfiguration` and a feature flag of the
  viewer's own is on. Otherwise it asks whether to continue, then connects in
  Standard mode with no virtual display. It never runs High Performance on the
  physical displays. `ard-high-performance` has no one to ask, so it refuses the
  session and names `ard`.
- **A media-stream failure.** An error from the Mac (message 3) makes Apple's
  viewer show an alert and close the session. So does a stream that has not
  started after three RTCP timeouts on a leg, and one that has run and then
  reaches 16, and the media stack sets that timeout to 3 s for screen sharing.
  It has no fallback to RFB pixels, and `ard-high-performance` has none either (see
  [Liveness](#the-stream)).

zDesk matches the split, on the same handshake: `ard` shares the physical
displays, offers no resize and never creates a virtual display, and
`ard-high-performance` creates one, the "1 Virtual Display" choice, or with
`virtual_displays = 2` the "2 Virtual Displays" one
([Two virtual displays](#two-virtual-displays)), and
never selects a physical screen or sends `SetServerScaling`. It departs in two
places, and a third unofficially — `ard` with `virtual_display = true` creates
the one virtual display the way High Performance does and then runs Standard's
session on it, a combination the viewer never offers (above):
- **Encryption.** Apple's viewer asks for the record layer only when its
  `encryptionLevel` preference is 2. The default is 0, which leaves the whole
  session in cleartext after authentication, keystrokes and the media stream's
  keys included. zDesk always asks, in both modes.
- **Standard's picture.** A session started with the picker's Adaptive,
  the first it offers, asks as Adaptive quality does, for the 8×8 tiles first
  ([private codecs](#apples-own-framebuffer-encodings)), and leaves out `0x3ea`
  and zlib, which the Mac would not send after them; its page decodes the tiles.
  Every other Standard session asks as Full quality does, zlib then ZRLE, and
  the Mac sends zlib alone, which the gateway inflates and codes as its tiles
  ([Full quality's zlib](#full-qualitys-zlib)). The gateway decodes nothing of
  the Adaptive picture and encodes nothing of it.

## Connecting

Both modes connect the same way until the record layer is up.

1. **Version.** `RFB 003.889`, as Apple's viewer answers every Mac. It sends
   `003.003` to a server that is not a Mac.
2. **The login.** SRP, in type 33's envelope where the Mac lists 36 beside 33;
   it ends with the first key the record layer's rekey is wrapped under (see
   [Other login types](#other-login-types)). Any other Mac gets **type 30**, a Diffie-Hellman exchange. The Mac
   sends a `u16` generator, a `u16` key length, the prime and its public key;
   macOS 26 sends RFC 5054's 4096-bit prime with generator 5, so both keys are
   512 bytes (virtual Mac, macOS 26.7.1, 2026-12-28), not the 1024-bit group with
   generator 2 a published description gives. Apple's viewer takes key lengths
   from 64 to 1024 bytes and refuses any other; zDesk takes the same. The viewer
   answers with the 128-byte credential block (username at 0, password at 64),
   then its public key. `MD5(shared secret)` is the AES-128 key that encrypts the
   block in **ECB** mode, again not the published CBC. It is also the first key
   the record layer's rekey is wrapped under. A refusal is the result word alone
   (see [Other login types](#other-login-types)).
3. **ClientInit** `0x81`: `0x80` asks for Apple's extended ServerInit, and `0x40`,
   never set, would ask for a session-select exchange zDesk does not implement.
4. **ServerInit**, extended (see below). High Performance ends here, before sending
   anything, when the Mac does not list `SetDisplayConfiguration`.
5. **A cleartext prelude:** `ViewerInfo`, `SetMode(control)` and
   `AutoPasteboard(start)`, then `SetEncryption` commands 1
   and 2. The Mac answers with the rekey, and everything after it travels in
   records.
6. **The mode.** High Performance sends `SetDisplayConfiguration` and
   `SetEncodings`, then arms `AutoFrameBufferUpdate`, and sets its pixel format
   at each layout ([RFB while the stream runs](#rfb-while-the-stream-runs)).
   Standard sends `SetPixelFormat` and `SetEncodings`, naming its quality's
   codec. The unofficial virtual display under `ard` sends
   `SetDisplayConfiguration` ahead of them too, and arms at 0. Standard on the physical
   displays arms it when the first layout names the screen being sent: at 0, as
   Apple's viewer does, where High Performance arms one push a second (see
   [Other messages](#other-messages)).

### Other login types

zDesk speaks 33 (its SRP form) and 30. The list, type 30 and both SRP forms, 33's
and 36, were measured; the rest is what the Mac's code
does.

**The list.** To an `RFB 003.889` viewer the Mac lists, in this order:
- 30, always;
- 33 (RSA), always;
- 36 (SRP), unless the Mac has network directory nodes and a preference does not
  allow SRP for them;
- 31 and 32 (asking the Mac's user), when **Anyone may request permission to
  control screen** is on;
- 2 (the VNC password), when **VNC viewers may control screen with password** is
  on, or before the Mac's first setup has finished;
- 35 (Kerberos), when the Mac can do Kerberos and a preference does not disable it.

The virtual Mac sent `04 1e 21 24 23`: 30, 33, 36 and 35 (macOS 26.7.1,
2026-12-28). A Remote Management
preference can replace the list with one type, and a connection the Mac was told
to expect gets 34 alone. The Mac refuses a type it did not list.

**The result.** On success the Mac sends SecurityResult `u32` 0. A refusal is the
`u32` alone: the Mac sends its reason string only to an RFB 3.8 viewer. The Mac
then left the connection open for the 90 s a test waited (virtual Mac, macOS
26.7.1, 2026-12-28); its code closes it when the viewer next writes. An SRP
login it refuses ends without the fourth message (see [SRP](#srp)).

**The delay.** The Mac holds every refusal back, the longer the more times the
same viewer has failed: 1 s, and 1.5 s more for each earlier failure, less the
time the check itself took, and longer while several viewers are failing at
once. Three refusals in a row came about 1.2, 2.7 and 4.2 s after the
credentials, whether the password was wrong or the account lacked access
(virtual Mac, macOS 26.7.1, 2026-12-28). A wrong password over SRP counts as two
failures, so the first came 3.5 s after the proof over 36 and 2.5 s over 33. A
successful login clears the count. After eight failures the Mac locked the viewer
out for about a minute, closing each new connection at once without its version
greeting (virtual Mac, macOS 26.7.1, 2027-01-01).

**Each type**:
- **31 and 32** run type 30's exchange, but the Mac ignores the name and password
  and asks its user to let the viewer in, to observe (31) or to control (32). The
  Mac refuses keyboard and mouse input from a viewer let in by 31.
- **33** starts with a `u32` length, then an envelope: a non-zero `u16` version,
  `RSA1`, a `u16` kind, and the kind's body.
  - **Kind 0** asks for the Mac's RSA public key, with a `u16` 0 for a body. The
    Mac answers with a `u32` length, a `u16` version 1, a `u32` n, n bytes of
    DER (a SubjectPublicKeyInfo, 2048 bits) and a zero byte. When it cannot
    decrypt a later envelope, it answers with the key in the same form, without
    the zero byte.
  - **Kind 1** is a plain login. Its body is type 30's 128-byte credential block,
    under AES-128-ECB with a key the viewer chose, then a little-endian `u16` 256
    and that key encrypted to the Mac's public key. The Mac answers `u32` 0, then
    the result. The viewer's key is the one the record layer's rekey is wrapped
    under.
  - **Kind 2** carries SRP, and the Mac takes it only when it also listed 36.
    The body is a `u16` length and SRP's first message under the Mac's key with
    PKCS#1 v1.5; the third message goes in clear in the same envelope. The Mac
    answers each with a `u32` length, `00 00 00 02`, a `u16` n and n bytes of
    SRP. Refusing the proof, it answers `00 00 00 02 00 00` and then sends the
    result. zDesk zero-pads the two envelopes to 650 and 1076 bytes, which the
    Mac took (virtual Mac, macOS 26.7.1, 2027-01-01).
- **36** is the same SRP without RSA: after the selector, each message is a `u32`
  length and SRP bytes in clear, both ways. Refusing the proof, the Mac sends no
  fourth message, and the next word is the result.
- **34** is for a connection the Mac was told to expect, with a 16-byte key
  both sides hold beforehand. The Mac sends a 16-byte challenge under AES-ECB
  with that key, checks the viewer's 16-byte answer, sends 16 bytes back, and
  then sends the result.
- **35** starts with the viewer's `u32` 0 and the Mac's `u32` answer. Kerberos
  tokens follow (not traced), for the service `vnc`. On success the Mac makes a
  random 16-byte key and sends it as a `u32` length and the key, wrapped by the
  Kerberos context. That key is the one the rekey is wrapped under.

The Mac reads the selector and the first message of 33 or 36 as one, and zDesk
sends 33's in one write.

#### SRP

Each SRP message is a `u32` length that repeats the message's, then fields:
- a `u8`;
- big numbers with a `u16` length;
- opaque values with a `u8` length;
- strings with a `u16` length;
- a `u64` and a `u32`.

The messages:
1. The viewer sends an empty string, the user name, an empty string and an
   opaque value, empty or 16 bytes. With the name in the first string instead,
   the Mac answered as for an account that does not exist.
2. The Mac answers a zero byte, N, g, the salt, B, the PBKDF2 iteration count
   and an options string (`mda=SHA-512,replay_detection,conf+int=ChaCha20-Poly1305,kdf=SALTED-SHA512-PBKDF2`).
   N and g are RFC 5054's 4096-bit group, the salt is 32 bytes, and an account
   was asked 125,000 iterations (virtual Mac, macOS 26.7.1, 2027-01-01) and
   another 156,250 (Mac mini, macOS 27.3.1, 2027-01-01). An account that does
   not exist still gets an answer, with a random salt (19,417 iterations).
3. The viewer sends A, its proof M1, the options string again, and a 16-byte
   opaque value. Without `replay_detection` in the string, the Mac checked the
   proof and then refused the login (`abort: SRP not using replay detection`).
4. The Mac answers its proof M2, a 16-byte opaque value, an empty string and a
   `u32` 0.

The SRP is SRP-6a with SHA-512 (H), every number padded to the length of N, and
an empty identity in both x and M1:

```text
x  = H(salt || H(":" || PBKDF2-HMAC-SHA512(password, salt, iterations, 128 bytes)))
k  = H(N || g)    u = H(A || B)    S = (B - k·g^x)^(a + u·x)    K = H(S)
M1 = H(H(N) xor H(g) || H("") || salt || A || B || K)
M2 = H(A || M1 || K)
```

A matching M2 shows the Mac holds the account's password verifier. The rekey is
then wrapped under the first 16 bytes of the SHA-256 of K, and the session goes
on as after type 30. The ChaCha20-Poly1305 in the options string plays no part
in the record layer. Both forms logged in this way and their record layers came
up (virtual Mac, macOS 26.7.1, and Mac mini, macOS 27.3.1, 2027-01-01), and
zDesk's Standard and High Performance sessions did so over 33 (virtual Mac).

**Apple's viewer**, logging in with a name and password, tries 33, then 36, then
30, with Kerberos first or after them depending on its own preference. Asking
for permission, it tries 32, then 31. Of 33 it sends the SRP form to a Mac that
lists 36, and the plain login to one that does not. zDesk takes 33's SRP form
where 36 is listed beside it and type 30 otherwise, without Kerberos, kind 1 or
36, which both Macs listed beside 33; it does not try another login after a
refusal.

### ServerInit's name field is not a name

In the extended ServerInit, the "name" is 22 bytes of structure and then the
UTF-8 name: a zero `u16`, a `u32` of server flags, a 16-byte capability bitmap,
the name. Read as a name, it prints as mojibake.

The bitmap lists the client message types the Mac accepts, one bit each, most
significant bit first: type `t` is bit `7 − t % 8` of byte `t / 8`. The virtual
Mac sends `bf f6 e7 2f ec` and zeros (macOS 26.7.1, 2026-12-28), which lists `SetDisplayConfiguration`
(`0x1d`), the media stream's `0x1c`, `SetEncryption` (`0x12`) and `ViewerInfo`
(`0x21`) among others. Apple's viewer offers High Performance only to a Mac that
lists `0x1d`, and `ard-high-performance` refuses the session on one that does not
(see [The two modes in Apple's viewer](#the-two-modes-in-apples-viewer)).

The flags:

| Bit | Meaning |
|---|---|
| `0x01` | Observe only; control is refused. |
| `0x02` | The user holds the control privilege. |
| `0x04` | A session-select block follows (only when the client set `0x40`). |
| `0x08` | Screen capture is not permitted. |
| `0x10` | Set in the extended ServerInit. |
| bits 5+ | The maximum number of virtual displays: 2 on the virtual Mac and the Mac mini, flags `0x52` (2026-12-28). |

### Which encodings make the Mac report its displays

The Mac reports its screens according to which of two encodings the client's
`SetEncodings` lists. Order and duplicates make no difference, and every
`SetEncodings` that lists `DisplayInfo` produces another report (virtual Mac,
macOS 26.7.1, 2026-12-28).

| `SetEncodings` lists | the Mac sends |
|---|---|
| `AppleDisplayLayout` (`0x451`) and `DisplayInfo` (`0x44d`) | the layout |
| `DisplayInfo` without `AppleDisplayLayout` | the older `DisplayInfo` |
| neither | nothing about its displays |

Every list zDesk opens with names the layout. High Performance's
(`vnc_apple::ENCODINGS`) names ZRLE as its one codec, and no zlib; a Standard
session's names its quality's codec ahead of ZRLE, `0x3f3` for Adaptive and zlib
for Full (`vnc_apple::encodings`).

Advertising is a promise: every advertised encoding must be decodable, or at least
steppable. `CursorPos` (`0x44c`) has no payload. `DisplayInfo` is 10 bytes of
header, then `0x1c` bytes per screen. The other metadata encodings each start with
a `u16` giving how much follows.

## The record layer

Every message after the rekey, in both directions, is a record:

```text
u16 ciphertext_len
AES-128-CBC( u16 body_len || body || filler || 20-byte integrity )
```

- **Chaining.** One CBC context per direction for the whole session: a record's
  last ciphertext block is the next record's IV.
- **Filler.** `(−(2 + body_len + 20)) mod 16` bytes; zero filler is accepted.
- **Integrity.** `SHA1(u32_be(seq) || the plaintext before it)`, with an
  independent sequence counter per direction starting at 0.

A message can span records: a full-screen zlib rectangle runs to many times a
record's ceiling of 65,520 bytes (virtual Mac, macOS 26.7.1, 2026-12-28), so
records are reassembled by concatenation, never read one message per record. zDesk frames its own messages
the same way: a pasteboard archive past one record's 65,498-byte body goes out as
full records and then the rest.

**The rekey** arrives as a one-rectangle framebuffer update with encoding `0x44f`
and zero geometry. Its body is a `u32` generation, then a wrapped key and a
wrapped IV, each one AES-128 block decrypted under the wrap key. The Mac rotates
keys only when the viewer asks with `SetEncryption` command 1, and it switches
both of its ciphers the moment it sends a rekey. zDesk asks once, during setup.
It closes the session on any later rekey rather than follow it, because records
it had already framed under the old key would fail the Mac's check.

**`SetEncryption` (`0x12`)** is a type, a pad byte, a `u16` command and command
words:
- **Command 1** is followed by a `u16`, a `u16` count of at most 100, and that
  many `u32` methods. One of them must be 1, and the Mac then draws a fresh random
  key and IV and sends the rekey. zDesk sends `12 00 0001 0001 0001 00000001`.
- **Command 2** is followed by a `u16` and a pad. A 1 makes the Mac decrypt what
  it receives from then on; any other value turns that off. It does not stop the
  Mac encrypting what it sends. zDesk sends `12 00 0002 0001 0000`.

A published description reads the two commands as start and stop.

zDesk steps over a `MiscStatus` that comes in the cleartext window between
`SetEncryption` and the rekey. Whether a Mac sends one there is
[not confirmed](apple-vnc-889-unconfirmed.md#not-reproduced).

**ZRLE** (`0x10`) is standard RFB: one deflate stream for the life of the
connection, each rectangle a `u32` length and a chunk of it holding 64×64 tiles,
each raw, run-length encoded, palettised or both, with three-byte CPIXELs in the
pixel format `SetPixelFormat` asks for. The Mac encodes it whenever it is the first
of zlib, ZRLE and its own codecs listed.

**zlib** (`0x06`), listed only for Full quality, is the same stream holding raw
`w × h × 4` pixels.

**The cursor cache** (`0x450`) stores a shape when its compressed length is nonzero
and selects a stored one when it is zero. A shape is a `w·h·4` BGRA pixmap followed
by a separate `w·h` alpha plane. Each stored shape is its own zlib stream, so a bad
one can be skipped without disturbing the next or the framebuffer's stream.

**The cursor can stay the arrow while a selection tool is up on the Mac.** A
tool that takes over the screen to let the user pick something gives the Mac's
own cursor a new shape, and a remote session keeps showing the shape from before
it. The tool itself still works: clicks and moves go in as usual. Apple's own
viewer does the same (Apple's viewer on a physical Mac viewing the virtual Mac,
macOS 26, 2026-10-03), so this is not a zDesk fault and there is nothing to fix.

The cause is on the Mac. Its cursor changes as soon as the tool starts, but it
sends no cursor shape while the tool is up, though the pointer moves. The new
shape goes out only when the tool ends, after `MiscStatus` 12, with the ordinary
shape right behind it (virtual Mac, macOS 26.7.1, 2026-12-28). The Mac re-reads
its cursor when it sees the mouse move, and by all appearances such a tool keeps
those moves to itself. Nothing a viewer sends makes the Mac send the shape
sooner. Cursors that change on hover, such as the hand over a link, are
unaffected.

Seen so far with the camera of Shift-Command-4's window selection (virtual Mac,
macOS 26.7.1, 2026-12-28) and of QuickTime's screen recording (virtual Mac,
macOS 26, 2026-10-03). The screenshot toolbar's own recording selection is not
one of them: cursor shapes came while it was up (virtual Mac, macOS 26.7.1,
2026-12-28). For another tool, check Apple's viewer first: if the cursor stays
the same there too, it is this.

## Displays

### The display layout

`AppleDisplayLayout` (`0x451`) is how the Mac says which screens it has, which one
it is sending, and at what size. It arrives whenever that changes — including at
every login and lock (virtual Mac, macOS 26.7.1, 2026-12-28) and user switch
(virtual Mac, macOS 26, 2026-09-24 to 2026-09-25) — as a one-rectangle framebuffer update. A
Control-Command-Q lock and its unlock bring a layout of the same display, its
flags unchanged.

**Arming.** A layout drops the Mac's update arming. The client must re-send `AutoFrameBufferUpdate`
after each one, or the Mac sends neither pixels nor cursor shapes from then on,
only its heartbeat, while the screen and the pointer go on changing. A client
that also polls with incremental requests keeps getting both (virtual Mac, macOS
26.7.1, 2026-12-28).

**A physical display is captured only once armed.** On the physical display, a
Standard session that asks with `FramebufferUpdateRequest`s and never sends
`AutoFrameBufferUpdate` gets every update all black: for an Apple viewer the Mac
starts capturing the screen only when it is armed. Armed at 0 after the layout,
the same session got the desktop. A virtual display asked for with
`SetDisplayConfiguration` drew without arming (virtual Mac, macOS 26.7.1,
2026-12-28). zDesk arms at every layout.

**The layout is authoritative.** zDesk moves a display selection's checkmark
only when a layout confirms it.

### A layout's length counts what follows it

The payload starts with a `u16` counting the bytes after itself:
`0x14 + displays × 0x38`. A reader that counts the prefix in its own length
starts every field two bytes out and leaves four bytes on the stream, where they
parse as a phantom empty update.

The header, after that prefix:

| Offset | Field |
|---|---|
| `+0x00` | `u16` version, 5 |
| `+0x02` | `u16` × 2: the whole desktop's size in points |
| `+0x06` | `u16` × 2: the framebuffer's size in pixels, which changes with the selection |
| `+0x0a` | `u32`: the screen being sent, or `0xffffffff` for all of them |
| `+0x0e` | `u32` flags: bit 0 the session is on a virtual display, or off console, or on a headless Mac's frame buffer, bit 1 the viewer may switch it between virtual and physical, bit 2 on console, bit 3 the login window's lock screen, bit 4 at the login window. High Performance sends `0x5`, and `0x15` at the login window; Standard sends `0x4`, and `0x14` at the login window (virtual Mac, macOS 26.7.1, 2026-12-28). |
| `+0x12` | `u16`: display count, 1–25 |

### A display record, as sent

Each record is `0x38` bytes:

| Offset | Field |
|---|---|
| `+0x00` | `f64` BE: this screen's native density, 1.0 or 2.0; 0.0 if the Mac could not look its mode up |
| `+0x08` | `f64` BE: the server-side scale applied to it, 1.0 unless the client asked for scaling |
| `+0x10` | `u32`: the display id |
| `+0x14` | logical bounds in points, as `(top, left, bottom, right)` `i16`s: a screen left of or above the main one has negative points |
| `+0x1c` | backing bounds in framebuffer pixels, the same way, never negative |
| `+0x24` | `u32` flags: bit 0 main, bit 1 in a mirror set, bit 2 dynamic virtual display, which clears when the Mac's Dynamic resolution setting is turned off |
| `+0x28` | 16-byte pixel format |

Bounds are edges, not an origin and size: a size is a difference of edges.
Members of a mirror set share an origin, and zDesk offers the first. When the
density field is 0.0, zDesk derives the density from the two rects rather than
dropping the screen. For High Performance's single record, dropping it would end
the session.

### Picking a physical screen in Standard mode

`SetDisplay` (`0x0d`) selects one physical screen, or all of them combined. The
next layout names the screen being sent, and the framebuffer becomes that
screen's own pixels or the union of all of them. On the virtual Mac, its 1280×800
1x screen with a 1600×900-point 2x one to its right, these were (macOS 26.7.1,
2026-12-28):

| Sent | The layout's current screen | The framebuffer |
|---|---|---|
| all displays | `0xffffffff` | 4480×1800, the union |
| the 2x screen | its id | 3200×1800 |
| display 1 (the 1x screen) | `1` | 1280×800 |

A screen's id is not fixed: the 2x one's changed each time it was recreated.

### Server-side scaling in Standard mode

Standard shares physical displays at a fixed size: it offers no resize and
never sends a viewport size. It does honour a scale.

**`SetServerScaling`** is ten bytes: `0x08`, a reserved zero, then a factor in
(0, 1] as a big-endian `f64`. The Mac renders the framebuffer at that factor
before encoding it, and the answering layout reports the factor in each record's
second `f64`.

**What Apple's viewer asks for.** A factor from two densities, its own window's
screen's and the shown screen's, times its window's own scale, which is 1 at 100%
and less when the window is shrunk with scaling to fit on. At 100% that is
`min(1, its density / the screen's)`: 0.5 for a 2x screen on a 1x display, 1.0
otherwise (Apple's viewer on the Mac mini, macOS 27.3.1, viewing the virtual
Mac, 2026-12-28). A window shrunk to fit asks the Mac for that much less again,
so the Mac renders at the window's size. The quality, Adaptive or Full, plays no
part.

**What zDesk asks for.** `min(1, browser density / screen density)`, as Apple's
viewer does at 100%, at which zDesk always presents. A 1440×900 Retina screen
(2880×1800 native) then reaches a 1x browser as 1440×900 at effective density 1,
and a 2x browser at native resolution. The Mac cannot enlarge, so a 1x screen
reaches a 2x browser at 1x.

**Pointer positions.** The Mac still reads pointer events in the *unscaled*
framebuffer's pixels. So zDesk divides each browser position by the factor in
force; without that, the pointer lands at a fraction of its distance from the
origin: at factor 0.5 on a 1600×900-point 2x screen starting at x 1280, a move to
(800, 450) in the scaled framebuffer landed at (1680, 225), half its offset into
the screen (virtual Mac, macOS 26.7.1, 2026-12-28).

**When zDesk asks.** A browser density change or a new selection can send a new
factor. Only an answering layout confirms it, and a request left unanswered for
ten seconds is given up. The Mac handles the request at once, and its answer
came within milliseconds to a fraction of a second, a display switch sent just
before it included (virtual Mac, macOS 26.7.1, 2026-12-28).

### Combined Display over mixed densities

No single factor renders a 1x screen beside a 2x one. Apple's viewer does not try.
In Combined Display over mixed densities it asks for its window's own scale alone,
whatever its own density, so at 100% it keeps factor 1.0 and sends no
`SetServerScaling` (2026-12-15). A window fitted to a screen narrower than the
combined view sends that fit alone: on a 1920-point screen, 1920 / 2720 (Apple's
viewer on the Mac mini, macOS 27.3.1, 2026-12-28). It takes the native combined
framebuffer and draws each
screen's region at that screen's size in points:
- at medium interpolation;
- over a dark grey background where the screens leave gaps;
- with pointer input over a gap dropped.

It does this the same way in Adaptive and in Full quality: the quality chooses
only the encodings the Mac is asked for, and the scale, the composition and the
pointer's mapping never read it. Adaptive's tiles are decoded into the one
combined framebuffer as Full's zlib is.

Its menu names the view by the points the screens span ("Both Displays:
2720 × 900"). Its Separate Windows option is the same single connection, with
each window drawing one screen out of the same framebuffer, in either quality
(Apple's viewer on the Mac mini, macOS 27.3.1, 2026-12-28).

"Mixed" is what Apple's viewer treats as mixed: at least one screen at 1x and at
least one that is not. Screens that are all HiDPI, whatever their densities, are not
mixed.

zDesk matches it, in the Combined Display session it is chosen for at the
picker; a session of one screen at a time asks for the main screen over the
combined view the Mac opens on, and never shows it. For a mixed combined layout
the gateway asks for factor 1.0, in either picture, and the Mac sends the
combined framebuffer unscaled to a 1x and a 2x browser alike (virtual Mac, macOS
26.7.1, 2026-12-28). In the Full quality, which it
decodes, and for a browser no denser than any screen, a 1x one, it composes the
regions itself at that density, each composed pixel the mean of the Mac's pixels
it covers, over the same grey, maps pointer positions back through them as below,
and sends the composition as its tiles, a plain desktop with no mosaic: a 2x
screen costs the link a quarter of its pixels. Otherwise, for a denser browser or
in the Adaptive picture at any density, it sends a `ServerMsg::Mosaic`, each
screen's rectangle in framebuffer pixels and in points, ahead of the `Resize`
(flagged so the browser adopts it with that framebuffer, not over the one on
screen), and the Mac's own pixels: the tiles of them, or the Adaptive rectangles
passed, which the page decodes into that framebuffer. The browser then:
- composes the regions at its own density, at medium smoothing, over the same
  grey;
- maps pointer positions back through the regions, re-mapping the position
  before each press and wheel and dropping them in gaps (a button release still
  goes, so a drag cannot leave a button held).

These are the only places remote pixels are rescaled, the gateway's downward
alone (see [Input and display](architecture.md#input-and-display)).

At factor 1.0 the combined framebuffer is the screens' native pixels laid out by
the screens' arrangement: beside each other their widths add in pixels while a
vertical offset between them stays in points, and stacked their heights add
(virtual Mac, macOS 26.7.1, 2026-12-28). Standard never resizes, so the
gateway cannot ask for less, and need not: the Mac's rectangles are no video
stream, so Combined Display has no picture ceiling and is shown whole at
whatever its screens come to.

### The High Performance virtual display

High Performance hides the Mac's physical screens and moves every window to a
virtual display. Like Apple's client, zDesk first creates every requested
display at the same canonical 1920×1080-point, 2x mode, without dynamic
resolution. Once that layout has arrived and the Mac has answered the media
stream's offer for those displays, it sends a second configuration, with
dynamic resolution, whose dynamic mode is the size the session keeps, the target's `size` or the default, or in a session
started with resize the window's size, as Apple's viewer sizes its displays from
its window (a tablet's screen in landscape), at the client's screen's density
either way. This stable creation phase lets macOS restore the displays'
saved arrangement and window placement before their live sizes are applied: on
the virtual Mac, a window left on the second display under Apple's viewer came
back there under zDesk (macOS 26.7.1, Apple's viewer on the Mac mini,
2026-12-28). In a session started with resize, each later viewport report asks for a new size,
and the next layout confirms it. Everything in this section and the next holds as well
for the unofficial `virtual_display = true` under `ard`, which sends the same
messages, its second configuration following the first layout since no media
stream is offered there; the virtual Mac answered them the same way (macOS
26.7.1, 2026-12-28), and the Mac mini answered such a session's sizes (macOS
27.3.1, 2026-12-28).

`SetDisplayConfiguration` (`0x1d`) carries a display count and, for each display,
one descriptor with five modes:

| Descriptor field | Value zDesk sends |
|---|---|
| name | 120 bytes, UTF-8 and zero-filled: `Screen Sharing Virtual Display`, and `Screen Sharing Virtual Display #2` for the second, which are the names Apple's viewer's displays have. It is what the Mac calls the display, in its Displays settings and to its applications; left empty, the displays have no name: two are listed as ` (2)` for the first and ` (1)` for the second, and one alone by an empty name (virtual Mac, macOS 26.7.1, 2026-12-28). |
| display flags | 0 in the opening configuration, then 1: dynamic resolution. Bit 1, never sent, tells the Mac to leave the refresh rate alone and ignore the mode's. |
| display type | 0, as Apple's viewer sends |
| physical size | millimetres, as big-endian `f32`: the maximum backing size at 264 dpi, 369.45×207.82 |
| maximum backing size | each side's largest mode: 3840×2160, which the presets reach |
| current and preferred mode | index 0 |
| rotations | 7, Apple's captured value. The agent hands it unchanged to macOS as the virtual display's rotations setting. |
| mode count | 5 |

Each mode holds:
- a backing size;
- a logical ("scaled") size;
- a refresh rate: 30 Hz (see the media stream's rate below);
- flags (bit 0 HDR).

Mode 0 is the requested dynamic mode. The remaining table matches Apple's
viewer and stays fixed across setup and resize: 2880×1800 over 1440×900,
3840×2160 over 1920×1080, 2880×1620 over 1440×810, and 2624×1696 over
1312×848. A backing size twice the logical one makes a 2x display. zDesk's
request differs from Apple's viewer's in three ways:
- **Refresh rate.** Native asks for 60 Hz unless its preference or display
  capability says otherwise; zDesk asks for 30 Hz in all five modes.
- **Density.** Native's dynamic mode is always 2x, whatever the density of the
  screen its window is on; zDesk's is 1x for a 1x screen.
- **Second display.** Native gives both displays the window's size, and its
  window offered no dynamic resolution with two displays on macOS 26. zDesk
  sizes the second display from its own tab ([Two virtual
  displays](#two-virtual-displays)).

**Rules that follow from the measurements:**
- **The maximum is a ceiling.** A display refuses any size larger than the
  maximum it was created with, even when a later descriptor names a larger
  maximum, and the Mac restarts the media stream for the refused request all the
  same. With 3840×2160 it accepted every size asked for, a burst of four sent back
  to back included, carried out in turn (virtual Mac, macOS 26.7.1, 2026-12-28).
- **The physical and maximum sizes are required.** With either left at zero the
  Mac creates no display: macOS refuses the configuration as an invalid size, and
  the session stays on the Mac's own display, answering no resize, though the
  media stream is still offered and answered for that display (virtual Mac, macOS
  26.7.1, 2026-12-28). Apple's viewer fills both from its largest mode.
- **The window's size waits for the media stream.** Apple's viewer opens at the
  canonical displays with dynamic resolution off unless the session was started
  with it, and then sends no window size until the user turns it on (Apple's
  viewer on the Mac mini, macOS 27.3.1, viewing the virtual Mac, 2026-12-28); zDesk
  always follows the window. A viewer started with it switches to
  dynamic resolution only once its media stream is set up, so the stream is
  offered first for the canonical displays, and the size goes out when the Mac
  answers that offer. Its change then stops the stream, which is offered again
  for the new displays as soon as their layout and port announcement arrive.
  zDesk keeps the same ordering: it never bypasses media negotiation to apply
  the window's size. Missing ports or an unanswered offer end the session at
  the media stream's deadline. A login at the Mac during the wait ends it,
  and the size goes out to the new agent at once.
- **The session-ready size goes even when it is the canonical one,** since it
  is what turns dynamic resolution on. A configuration asking for the mode
  showing changes no display, so no changed layout answers it. The Mac
  restarts the media stream for it all the same, as for any configuration in
  High Performance: it stops the stream at once and, about 1.5 s later, sends the
  unchanged layout again together with message 1 announcing its ports (virtual
  Mac, macOS 26.7.1, 2026-12-28). The next size
  waits for the restarted stream, as Apple's viewer's does: the announcement's
  one offer is for the display showing, and the size goes at its answer.
- **800×600 points is the least Apple's viewer asks for,** at 1x (Apple's viewer
  on the Mac mini, macOS 27.3.1, 2026-12-28) and at 2x (2026-10-13) alike: its
  window goes no smaller. zDesk's gateway asks a Mac for no display under
  800×600 points either: a window under it is raised to it side by side,
  and a smaller window scrolls the display. A configured `size` under it fails
  `check-config`. What the Mac says
  of a display it sends no picture of is still read
  ([In strips](#in-strips)).
- **Ask for 1x or 2x only.** A fractional ratio is rounded up: 1.5x and 1.25x
  modes made 2x displays of the points asked for, so the Mac sent more pixels
  than the mode named (virtual Mac, macOS 26.7.1, 2026-12-28).
- **Every descriptor after the opening one is dynamic,** even in a session
  started without resize, so a reconnect re-enables the Mac's Dynamic resolution
  setting, as Apple's viewer's does. Resize controls only whether zDesk acts on
  later viewport reports. Turning Dynamic resolution off on the Mac clears bit 2
  of the display's record flags, and the next dynamic configuration turns it on
  again (virtual Mac, macOS 26.7.1, 2026-12-28).
- **A virtual display asked for without the stream outlives its session
  briefly.** The Mac keeps such a display 15 s after its last viewer leaves. A
  reconnect within that finds it still there with the same id; after it the Mac
  is back on its physical display, and a reconnect makes a new display. A
  Standard session that asks for no display, started inside those 15 s, is shown
  the lingering display and keeps it for as long as it stays. The new session's
  own layout arrives either way (virtual Mac, macOS 26.7.1, 2026-12-28). A High
  Performance session's display goes within milliseconds of the session closing,
  so a reconnect always gets a fresh display, its Dynamic resolution off (virtual
  Mac, macOS 26.7.1, 2026-12-28).
- **Another viewer's stream holds the display.** While one viewer's media
  stream runs, the Mac ignores the display configurations of every other viewer,
  the opening one included, and lays out the first viewer's display for them
  ([Negotiation](#negotiation)). A High Performance session is refused its stream
  there and ends. An `ard` session with `virtual_display = true` has no stream
  to be refused, so its first layout is what tells it. When that layout is not
  the canonical display it asked for, the session shows the other viewer's
  display at that viewer's size and follows its changes (virtual Mac, macOS
  26.7.1, 2026-12-28). So does a change of
  the display the session did not ask for, past its opening: another viewer's,
  such as a High Performance viewer connecting after the session took the
  display back from the last, which gets its displays from the Mac as no stream
  runs then. Nothing is asked for at that change. After a login at a headless
  Mac that sends its frame buffer's layout twice (the Mac mini, 2026-12-20),
  the session's own display arriving behind the second is taken for such a
  change. The session's next window resize then goes out uncovered, answered in
  about 1.5 s with no stream running (virtual Mac, macOS 26.7.1, and the Mac
  mini, macOS 27.3.1, 2026-12-28), and that ends the ride. A request left
  unanswered for 30 s also starts the ride. While riding, the session still asks
  for its window's size at each window report and each change of the display,
  uncovered, waiting 5 s for the answer with the picture held to one pixel, as
  for any change it sends. The Mac answered in about 1.5 s whenever it answered
  at all. While the other viewer's stream runs, nothing answers, and the picture
  is held for those 5 s. A layout at the size asked for ends the ride.

  The owner leaving is not always announced. On a Mac with a physical display,
  the Mac moves the session to that display within about a second, with no
  `MiscStatus` 17 (virtual Mac, macOS 26.7.1, 2026-12-28). The session asks for
  a display of its own at its window's size, on that layout's bit 0 clear after
  it was set: zDesk's own rule, beyond Apple's viewer, which asks again only on
  the status ([A login or logout at the Mac](#a-login-or-logout-at-the-mac)). On a headless
  Mac mini no `MiscStatus` 17 comes, and no `MiscStatus` 5 or 6: within two
  seconds of the owner leaving the Mac sends a layout of a fresh display, a new
  id at 1920×1080 at 1x with the virtual-display bit still set, whether or not
  its screen was moving (macOS 27.3.1, 2026-12-28). The session asks for its
  window's size at that change, and the Mac answers it. A window report while
  the displays sleep (`MiscStatus` 5) waits for an update to go out after, which
  does not come, and is given up on after the 5 s.

  With no stream running, the Mac takes every viewer's configurations, and the
  last one sizes the display they all show.

### Two virtual displays

Apple's viewer's High Performance sheet offers "2 Virtual Displays", and a
target's `virtual_displays = 2` (beta) asks the Mac for the same. What that
changes, as read from Apple's viewer and daemon and as macOS 26 answered:

- **The Mac says how many it creates.** Its ServerInit flags carry the count
  above bit 4: 2, unless a managed preference holds the Mac to 1. It holds a
  configuration that names more to that many without saying so. zDesk refuses
  a session that asks for more than the Mac states, before it sends one.
- **One configuration names both.** The display count is 2 and the descriptors
  follow back to back, each led by its own length, which is how the Mac steps
  from one to the next. zDesk sends the five-mode descriptor above for each
  display, in the opening configuration and in every resize, the second's at
  the density of the screen its tab's window is on once that tab has reported
  one, and at the first's until then. The Mac creates the
  second display to the right of the first, top-aligned: 1440×900 beside
  1440×900 put it at 1440 points across, and 1366×768 beside 1024×700 at 1366.
  Nothing known in the descriptor says where; the arrangement is changed on the
  Mac, in System Settings → Displays → Arrange, or by any program in its desktop
  session through `CGConfigureDisplayOrigin`. A later configuration keeps an
  arrangement made that way. A new session opens with the second display on the
  right again, unless it configures sizes whose arrangement macOS saved from an
  earlier session, which restores that arrangement (virtual Mac, macOS 26.7.1,
  2026-12-28).
- **The layout lists both under the combined sentinel,** the first display
  first, and its framebuffer is the span of the two: 2880×900 over two 1440×900
  displays. The records stay in that order however the displays are arranged,
  and their backing corners are the framebuffer's, never negative: with the
  second display dragged above a 1440×900 first, the first's backing rectangle
  was at 0,900 and the second's at 0,0, while the second's logical bounds were
  at 0,−900. Each record's backing rectangle is where that display sits in the
  span, and pointer positions are addressed in the span too. A position of
  100,200 on the second of those displays, sent as 1540,200, put the Mac's
  pointer at 1540,200; over two 1280×800 displays at 2x, 2660,200 put it at
  1330,100 in points. A position sent less than a second after the layout moved
  nothing, on one display as on two: moves 0.0 and 0.3 s after it were dropped
  and those from 0.7 s on taken (virtual Mac, macOS 26.7.1, 2026-12-28). The Mac
  ignores pointer input for 2 s after its agent reports where the cursor is,
  which it does when it starts watching the screen.
- **The media stream has a video leg per display.** Message 1 enables video 2,
  on the port after video 1's; the offer carries the second display's keys and
  offer behind the first's; the answer has a blob for each
  ([Negotiation](#negotiation)). The legs follow the Mac's arrangement, not the
  order the displays were asked for in: video 1 is the display that starts the
  spanned framebuffer. With the second display where the Mac creates it, to the
  right, that is the first: asked for 1366×768 beside 1024×700, each leg's
  pictures were its own display's size. With the second dragged to the left of
  the first or above it, in the Mac's Displays settings, video 1 carried the
  second display's pictures, whichever order the offer listed them in (virtual
  Mac, macOS 26.7.1, 2026-12-28), and zDesk reads each leg as the display the
  layout places there (`MediaStream::arrange`). A diagonal arrangement has not
  been tried. Each leg has its own keys, SSRC, reports, rate feedback and
  keyframe requests, and the offers carry the session's one call id, as Apple's
  viewer's do. The legs are offered, answered, stopped by a display change and
  offered again together, in one message each time, so the rule of one offer at
  a time is unchanged.
- **zDesk shows one display on a page.** The picker lists `Display 1`,
  `Display 2` and *All Displays*, which two displays start on and which keeps the first on the session's page
  and shows the second in a browser tab of its own, where Apple's viewer opens a
  window for each. The choice is answered in the gateway: the Mac sends both legs
  whatever is chosen, and the leg of a display nobody is shown is authenticated,
  counted for liveness and dropped. A display coming into view starts at a
  keyframe the Mac is asked for with a PLI on its leg, which brings one on that
  leg only (virtual Mac, macOS 26.7.1, 2026-12-28). In a session started with
  resize the tab's window sizes the second display, and otherwise both are the
  size the session keeps. See
  [Display geometry](architecture.md#display-geometry).
- **Each display owes its first picture.** An offer for two displays ends the
  session when either leg brings none within the 10 s, or goes silent
  ([Liveness](#the-stream)). The first packet of a picture stands for the first
  picture of a display nobody is shown, since none of its pictures is put
  together.

Checked on the virtual Mac only, passed, at 1x and 2x (macOS 26.7.1,
2026-12-28). HDR on either display, a physical Mac, and what Apple's viewer does
beside it have not been.

### Resizing a High Performance display, as measured

Apple's viewer sends the new dimensions when a live window resize ends. It
adds no debounce after that event and no quiet interval after a display layout
before negotiating the new stream. It still has one change out at a time: a
resize that ends while a change is outstanding is dropped, not queued. The next
can go once the answering layout changes the window's size or the new stream
is ready, and the window is then refitted to the Mac's size. Nothing in that
waits on a timer. Each drag sent one request, at its release; a second drag
released soon after the first sent nothing, and the window snapped back to the
first one's size when it settled (Apple's viewer on the Mac mini, macOS 27.3.1,
viewing the virtual Mac, 2026-12-28).

A browser has no equivalent resize-end event, so zDesk's page debounces window
reports for 250 ms. The gateway keeps the latest report rather than dropping
it, since a browser cannot refit its window to the Mac's size, and applies it
as soon as the preceding change and any media offer have answered. Waiting for
the offer is zDesk's own: Apple's viewer can send the next size while an offer
is out. zDesk holds the size because the Mac is then starting a capture of the
display the change would replace, and the answer ends an update, at which the
size goes. A density report waits 400 ms for the viewport report a window
moved onto a screen of another density sends 250 ms after it, so the move is
one change. A duplicate layout starts no timer and permits no additional offer.

Three behaviours of the Mac shape how zDesk resizes:

- **A display change stops the Mac's media stream.** The Mac restarts nothing until
  it is offered again, so there is no picture until the new display's stream
  delivers: zDesk sends `screenUnavailable`, and the page says the screen is
  not available — see [Display changes](#display-changes).
- **A read racing a shrink crashes the Mac's capture agent.** Serving a pixel read
  sized for the old display after the display shrank crashes `ScreensharingAgent`.
  The session then loses its virtual display: the Mac lays out its physical one
  and never answers the shrink. The update arming counts as such a read. On the
  virtual Mac every shrink with the screen moving crashed the agent, arming alone
  enough, and a still screen, with no read in progress, crashed nothing (macOS
  26.7.1, 2026-12-28). Whether the crash can also cost the connection is
  [not confirmed](apple-vnc-889-unconfirmed.md#not-reproduced). So zDesk:
  - sends a change only with no full-size request outstanding: at the end of
    an update, or at once while the media stream holds polling to one pixel,
    unless an update is being read;
  - first re-arms updates for the single pixel at the origin, which every mode
    has;
  - polls that pixel incrementally until the answering layout;
  - never has two changes outstanding.

  With the one-pixel arming first, every change was answered and nothing
  crashed (virtual Mac, macOS 26.7.1, 2026-12-28).
- **zDesk lists the media stream first from its opening `SetEncodings`,** as
  Apple's viewer does, so the Mac sends no image repaints before media
  negotiation starts. Whether a large update the Mac is writing leaves a
  client's own messages unread is
  [not confirmed](apple-vnc-889-unconfirmed.md#not-reproduced): on the virtual
  Mac its input was read as it came while a large update was blocked (macOS
  26.7.1, 2026-12-28).

## Input

### Apple's revision reads the pointer mask as CGMouseButton numbers

RFB's mask is bit 1 left, bit 2 middle, bit 3 right. The Mac swaps bits 2 and 3
for every protocol version except 3.888 and 3.889, and its agent reads the mask as
macOS button numbers (left, right, center). So on 003.889 a by-the-book
right-click arrives as a middle-click, which macOS does nothing visible with, in
either mode (virtual Mac, macOS 26.7.1, 2026-12-28). `Buttons` in `src/vnc.rs`
swaps the two bits for both Apple subtypes.

### A Mac scrolls by a distance

The wheel bits of the pointer mask are a poor scroll on a Mac. It scrolls only for
a mask of exactly `0x08` (up) or `0x10` (down), one point a pulse. Any other
combination is posted as buttons: a wheel bit with a button held becomes Back or
Forward, and the horizontal bits `0x20`/`0x40` become clicks on buttons 5 and 6
(virtual Mac, macOS 26.7.1, 2026-12-28, in both modes).

Apple's viewer sends a scroll in a message of its own instead, the scroll-wheel
event of the second event message (`0x17`), and so does zDesk, in both modes
(`vnc_apple::scroll_wheel`). It is 58 bytes, numbers big-endian:

| Bytes | |
|---|---|
| 0 | type, `0x17` |
| 1 | flags, 0 |
| 2–3 | `u16` size of what follows, 54 |
| 4–5 | `u16` version, 1 |
| 6–7 | `u16` kind, 11: a scroll-wheel event |
| 8–13 | three `i16` line deltas |
| 14–25 | three `i32` line deltas in 16.16 fixed point |
| 26–37 | three `i32` point deltas |
| 38–41 | `u32` scroll phase |
| 42–45 | `u32` momentum phase |
| 46–49 | `u32` scroll count |
| 50–53 | `u32` flags: 1 instant mouser, 2 continuous, 4 inverted from the device |
| 54–57 | `u16` x and `u16` y, the pointer's position |

Each group of three is horizontal, vertical, then a third axis, and a scroll up or
to the left is positive, the opposite of the DOM's. The agent copies every field
into the `CGEvent` it posts, so an application receives what was sent: zDesk
sends the distance as the point delta, a tenth of it as the line delta, and the
continuous flag, which an application reads as a precise scroll. Checked in both
modes with a window that logs its scroll events: 40 points right and 25 up arrive
as exactly that, at the pointer (virtual Mac, macOS 26.7.1, 2026-12-28).

The scroll phase is macOS's own: 1 for a gesture's first scroll, 2 for each one
after it, 4 for its end, which carries no distance, and 0 for a scroll in no
gesture. Apple's viewer copies its trackpad's phases into the message, and the Mac
posts them as they come, so an application reads them as its own trackpad's.
A browser's wheel events carry no phase, so zDesk sends a glide's scrolls, those
measured in pixels, as a gesture of its own making. The first of its scrolls to
make a whole point opens one, and the gesture ends once no scroll has come for 150 ms, or before a wheel's
scroll or a click. A wheel's scroll, in notches, lines or pages, goes with no
phase. The momentum phase and the scroll count stay 0: a browser's own glide
after the fingers lift reaches the page as more of the same scrolls. While the Mac
is not reading as fast as scrolls come, the gateway holds them back as one sum per
unit and sends it when the Mac catches up. Its gesture then goes by when that sum is
sent rather than when the scrolls came: a swipe held past 150 ms goes on as a
second gesture, a held glide's axis is that of its sum rather than of its first
scroll, and a glide held behind a wheel's scroll goes out first.

A gesture does not hold a scroll to one axis on a Mac. A scroll view that keeps to
the predominant axis, as AppKit's do by default, keeps to it event by event: each
scroll moves only on the axis it moves more on, inside a gesture or not. A
touchpad's swipe as a browser reports it is rarely straight. On a Windows
precision touchpad most of a swipe's events move on both axes, the smaller one
now and then outweighing the larger (2026-12-06), so a sideways swipe stalls
sideways and steps up and down. zDesk therefore holds each gesture to one axis and sends nothing on
the other until the gesture ends. Until a gesture opens, each scroll is spent on
the axis it moves more on (the vertical one on a tie), and the gesture opens on the
axis of the first scroll that makes a whole point. This also takes a diagonal scroll away from the views that allow
one. Checked on the virtual Mac, macOS 26.7.1, in a Standard session, against a
window logging its scroll events and its scroll view's position (2026-12-28). The phases arrived as
sent, as AppKit's own phase values, in both directions. A sideways swipe whose
every third event moved more vertically than sideways scrolled the view vertically
on those events, with phases or without. Held to its axis, the same swipe moved
the view sideways only.

Apple's viewer sends this message only to a Mac whose ServerInit lists `0x17`
([the command bitmap](#serverinits-name-field-is-not-a-name)), and falls back to
wheel bits otherwise. zDesk has no such fallback: an Apple subtype refuses the
session on a Mac that does not list it.

### A trackpad's gestures

A trackpad's smart zoom, pinch and rotation are further kinds of the same second
event message, each at a point in framebuffer pixels like the scroll's. The Mac
posts each as the gesture's own event, the one its own trackpad makes. Apple's
viewer sends one for each such event its window receives, only to a Mac that lists
`0x17`.

```text
smart zoom  0x17 flags:u8 size:u16=8  version:u16=1 kind:u16=4  x:u16 y:u16
pinch       0x17 flags:u8 size:u16=32 version:u16=2 kind:u16=3  by:f64 x:u16 y:u16 phase:u64 mask:u64
rotation    0x17 flags:u8 size:u16=32 version:u16=2 kind:u16=5  by:f64 x:u16 y:u16 phase:u64 mask:u64
```

A smart zoom is a two-finger double-tap and carries nothing else. A pinch's `by`
is how much larger since the last event, as AppKit's magnification counts it
(0.1 a tenth larger, negative smaller); a rotation's is degrees since the last,
counterclockwise positive. Their `phase` takes the scroll's values (1 began,
2 changed, 4 ended), which reach an application as AppKit's own. Apple's viewer
copies the phase and the mask from its trackpad's event; zDesk sends mask 4, the
one the Mac gives a version 1 message, which has neither. Each gesture ends a
glide's open gesture before it, as a click does.

The page learns of them only as each browser reports them, and sends them only
to a session whose `remoteOs` says `gestures`, which is a Mac's on either Apple
subtype (on `remoteOs` because a display's own tab hears it and not `connected`); any other session is sent a pinch as the wheel it came as.

- Chromium takes a two-finger double-tap for itself and gives the page a single
  Ctrl-wheel event with no distance in its place. It sends a pinch as Ctrl-wheel
  events whose distance is −100 ln(scale). Its own end, one more of no distance
  marked ended, Blink drops before the page, so a Ctrl-wheel of no distance is
  always a smart zoom and the page ends a pinch after 300 ms without another.
  It gives the page nothing for a rotation.
- Safari sends a pinch and a rotation as WebKit's `gesture…` events, whose scale
  and rotation (clockwise) count from the gesture's start, and no wheel beside
  them. It sends a page nothing for the double-tap.
- Firefox sends a pinch as Ctrl-wheel events with no end; the page ends one after
  300 ms without another. Its deltaY is linear, -100 times the magnification,
  which the page reads with Chromium's inverse, so a Firefox pinch zooms the Mac
  a little further than the fingers did (a deltaY of -30 is sent as 0.35, not
  0.30). It sends nothing for a smart zoom or a rotation.

So a smart zoom passes from Chromium, a rotation from Safari, and a pinch from
any of them. Read in Chrome 159, Safari 27.0 and Firefox 162 on the virtual Mac
(macOS 26.7.1, 2026-12-28).

Checked on the virtual Mac, macOS 26.7.1, in a Standard session, against a
window holding a scroll view that allows magnification and logging the events it
receives (2026-12-28). Each smart zoom arrived as a smart magnify at the point it
was sent. A pinch arrived in AppKit's began, changed and ended phases and zoomed
the view; a rotation arrived in the same phases. Sent while a glide was open, a
gesture arrived after that glide's end. A pinch that came within about a second
of a scroll gesture's end arrived in full but did not zoom the scroll view, which
AppKit's scroll view does on its own after a scroll.

In a High Performance session the Mac merges a pinch's and a rotation's steps,
two of them arriving as one of their sum, and often posts no end for a pinch,
though a rotation's always came. The zoom's total still came out right, but an
application that waits for a pinch's end gets none. The same messages in a
Standard session arrived step by step, each with its end (virtual Mac, macOS
26.7.1, 2026-12-28).

"Swipe between pages" is no message of its own: an application builds it from a
sideways scroll's gesture through AppKit's swipe tracking, which follows the
scroll by the trackpad's own gesture events beside it. A trackpad's scroll is
both: a series of gesture events (a start and an end, kind 1 and 2, naming the
series' type, 6 for a scroll) and, inside it, a gesture scroll (kind 8) beside each
scroll. Apple's viewer forwards both as its trackpad makes them.

```text
series start 0x17 flags:u8 size:u16=12 version:u16=1 kind:u16=1 type:u32 x:u16 y:u16
series end   0x17 flags:u8 size:u16=12 version:u16=1 kind:u16=2 type:u32 x:u16 y:u16
gesture scroll 0x17 flags:u8 size:u16=32 version:u16=1 kind:u16=8
             dx:f32 dy:f32 dz:f32 natural:u32 phase:u32 mask:u32 x:u16 y:u16
```

zDesk sends a glide's gesture the same way: the series' start before its first
scroll, a gesture scroll of the same distance before each scroll, in the same
phase, and the series' end after the last. A wheel's scroll, which has no
gesture, goes alone. Offered to the swipe tracking, a sideways glide with only its
scrolls was cancelled at its first one; inside the series the tracking followed
it, and a swipe of 800 points went back a page, or forward, in either direction.
A vertical glide arrived as the same scrolls as without the series (virtual
Mac, macOS 26.7.1, 2026-12-28).

A trackpad's gesture ends when the fingers lift, and the coasting after it is
the Mac's momentum: scrolls in no gesture, with momentum phases (1 began, 2
changed, 3 ended) in the message's momentum field. Ended any later, a swipe's
gesture keeps Chrome's back and forward arrow on the Mac up through the
coasting, which runs a second or more after a flick (2026-12-07). Chrome 151 and
later mark the coasting's wheel events `momentum`, as Chrome 159 did on the
virtual Mac, where Safari 27.0 and Firefox 162 had no such property (macOS
26.7.1, 2026-12-28), and the page sends those as `coast`.
The gateway then ends the glide's gesture series, keeps its axis, and sends the
rest as momentum until the coasting stops for 150 ms or the fingers are back.
Safari and Firefox say nothing of where the fingers lifted and send the
coasting as more of the glide, so there a swipe's gesture ends 150 ms after the
coasting does, and Chrome on the Mac keeps its arrow up that long. Telling the
coasting apart by its smoothly shrinking steps was tried and dropped: each
guess at where a glide turns or ends had cases it got wrong.

No browser says either when fingers that stopped are still on the touchpad: the
wheel events stop as they do at a lift, and Chromium's own event at the lift,
marked ended, Blink drops before the page. So fingers held still mid-swipe end
the gesture 150 ms after they stop. Under Apple's viewer, or locally, Chrome's
back arrow stays put while they rest; through zDesk it slides back slowly, the
swipe cancelling, with the fingers still down (2026-12-07). A longer idle would keep it up
longer, and keep it up that much longer after every slow swipe that lifts as
well, which is the common case.

Checked on the same Mac, in both modes: a sideways flick's swipe ended at the
lift and still went back a page, and a vertical flick's coasting arrived as
momentum, began, changed and ended, after its gesture's end (virtual Mac, macOS
26.7.1, 2026-12-28).

### Keys

Each of these was read in both modes on the virtual Mac (macOS 26.7.1,
2026-12-28).

- **Modifiers follow the keysym.** An uppercase letter brings Shift with it, and a
  held Shift is stripped from a lowercase one. A shortcut under Caps Lock must
  therefore be sent as the lowercase keysym, or Command-Z arrives as
  Command-Shift-Z.
- **Keys with no mapping.** Insert, Pause, Scroll Lock, Print and Menu have none on
  the Mac, and Num Lock arrives as Keypad Clear.
- **Option.** Option is stripped from ordinary keys unless Command is also held.
- **Modifier keysyms.** The agent maps modifiers by its own table, in both modes.
  `Meta_L`/`Meta_R` land on Option. `Alt_L`/`Alt_R`, `Super_L`/`Super_R` and
  `Hyper_L`/`Hyper_R` all land on Command. Each keeps its side. A by-the-book Alt
  therefore arrives as Command, so zDesk sends a keyboard's Alt keys as Meta
  (`keymap::apple_keysym`, and [VNC](architecture.md#vnc)).

### A click carries its count

The plain pointer event carries no click count. Given none, the Mac chains
clicks itself: presses on the same spot within its double-click interval become
a double-click. That interval is the one the Mac's agent read when it started.
An agent lives only as long as its session's daemon, which ends some seconds
after its last viewer leaves, so a session that starts after a pause gets a new
agent and a fresh reading, and a running session keeps the one it started with
(virtual Mac, macOS 26.7.1, 2026-12-28). So through the plain pointer event, a
Mac with a stale or very short threshold does not double-click.

Apple's viewer sends its clicks in `EncryptedInputEvent` (`0x10`) instead, with
the click count AppKit gave the press. Given a count, the Mac posts the event
with it and chains nothing. zDesk does the same in both modes: a press or a
release goes as `0x10` with the browser's click count, and a move stays a plain
pointer event. The Mac posted exactly the counts given, a double-click 0.76 s
apart and a triple included (virtual Mac, macOS 26.7.1, 2026-12-28). A session
is refused on a Mac whose ServerInit does not list `0x10`.

A release repeats its press's count, as AppKit's mouse-up does, so the release
of a button the page or the session lost track of still matches its press.

One case is not covered: in Combined Display a press between screens reaches no
screen, but the browser still counts it. A press just inside a screen soon after
can therefore arrive as the second click of a double-click.

`0x10` is 18 bytes, numbers big-endian:

| Bytes | |
|---|---|
| 0 | `0x10` |
| 1 | The click count: bit 0 set when a count is given, bits 1–3 the count (at most 7). |
| 2–17 | One AES-128 block, which the Mac decrypts in ECB under the record layer's key. |

The Mac keys that decryptor twice: at authentication with `MD5(shared secret)`,
and again when it sends the rekey, with the key the rekey carries. So once the
record layer is up, the block goes under the record key. Under `MD5(shared
secret)` every one fails the Mac's marker check, is logged as a decryption
error and posts nothing (virtual Mac, macOS 26.7.1, 2026-12-28).

Two markers in the block say what it carries, and a marker other than 0 or
`0xff` is a decryption error:

- **A key**, when byte 0 is `0xff`: byte 1 is the down flag and bytes 2–5 the
  keysym. zDesk sends keys as plain key events.
- **A pointer event**, when byte 10 is `0xff`: byte 11 is the button mask and
  bytes 12–15 are x and y as `u16`s. Bytes 6–9 are a time on the viewer's
  clock, which the Mac chains clicks by when no count is given. zDesk sends all
  ones there, which has the Mac time the event itself, as it does a plain
  pointer event.

The Mac also takes the same block as kind 12 of the second event message
(`0x17`), with the count byte at body offset 5 and an optional timestamp after
the block. zDesk does not send that form.

## Other messages

**`AutoFrameBufferUpdate` (`0x09`) makes the Mac push while the screen changes.**
Its body is a `u16` version (1), a `u32` interval in microseconds and the armed
rectangle.
- **A still screen gets nothing unrequested,** armed or not. Armed, the next
  change is pushed at once however long the screen was still: the virtual Mac
  armed at 0 and never asked again pushed a change after 59.5 s of a still
  screen (macOS 26.7.1, 2026-12-28). The Mac keeps no schedule of its own for a
  still screen.
- **A changing screen is pushed as fast as the Mac captures and codes it** when
  the interval is 0. Unarmed, the same screen, a video playing, drew nothing
  after the update asked for (virtual Mac, macOS 26.7.1, 2026-12-28).
- **The interval paces the pushes.** At 1,000,000 the Mac pushed one update
  about every second plus the time the update took to send (virtual Mac, macOS
  26.7.1, 2026-12-28). The daemon pushes once the interval has passed since its
  last update finished, so any interval above 0 leaves its sender idle that long
  after each one.
- **Apple's viewer arms a running session with 0,** in both of its modes. It
  sends the all-ones value below only while the session is paused, and no
  interval in between (in Standard mode, Apple's viewer on the Mac mini, macOS
  27.3.1, viewing the virtual Mac, 2026-12-28).
- **The Mac throttles itself, by what the connection drains.** Each time it
  sends, the daemon estimates the link's bytes a second from how fast its socket
  empties, and holds the next update, pushed or asked for, while more than a
  tenth of that is still queued. The viewer does no pacing of its own.
- **Requests alone get half the pushes' updates on a Mac.** In Standard mode,
  armed at 1,000,000 with an incremental request after every update, a Mac
  mini's panel drew a full-screen animation at 27–30 updates a second where 0
  drew 57–60, and a scrolling window at 21–47 where 0 drew 59–80, with waits of
  up to a third of a second. A virtual display on the same Mac did the same:
  28–30 against 57–61 for the animation, 31–38 against 116–134 for the scroll.
  The panel was no slower than the virtual display, and the Mac never fell
  silent for a second (Mac mini with a display connected, macOS 27.3.1,
  2026-12-28). The virtual Mac's own display keeps up with requests alone (macOS
  26.7.1, 2026-12-28).
- **Each update carries one rectangle, read off the screen as it is sent.** The
  daemon keeps the rectangles the screen changed in, merging one into another
  only where their union is hardly larger than the two, and sends the first of
  them in each update, read off the screen at that moment. A moving window
  changes in many strips at each capture, a minimising one in a staircase of
  them. Pushed at 0, the strips of one capture follow one another within a few
  milliseconds and show one moment of the animation (virtual Mac, macOS 26.7.1,
  2026-12-28, every update one rectangle, in Full and Adaptive). Any wait
  between updates, an interval above 0 or a request per update, has each strip
  read off a later capture. There is no frame boundary on the wire for a client
  to put them back together.
- **A Standard session is armed as Apple's viewer arms one.** Adaptive and Full
  quality arm 0 and send no request after an update, so the page paints the
  strips as the Mac reads them. The Mac's own throttle paces them, held by the
  page's paint acknowledgments while it falls behind.
- **High Performance arms 1,000,000 and keeps it.** Its picture is the media
  stream, and the Mac's pixel updates are stepped over unread, so one a second
  is the least it can be made to push while still arming the cursor shapes.
- **`0xffffffff` turns the pushes off.** The daemon records whether the word is
  the all-ones value and pushes nothing while it is. Apple's viewer arms it when
  it pauses its session: its window minimised or fully covered, its view hidden,
  the viewing Mac's lid closed or its Space left. It arms 0 again when the
  window shows, with no request (Apple's viewer on the Mac mini, macOS 27.3.1,
  viewing the virtual Mac, 2026-12-28). Armed again, the Mac pushes what changed
  while the word was all-ones only some time later, with no request and no other
  change of the screen: arming queues no refresh, and the change goes out when
  the Mac's sender next wakes, on no schedule. How long that takes is
  [not established](apple-vnc-889-unconfirmed.md#seen-not-established). An
  incremental request does not hurry the Mac, and a non-incremental one is
  answered at once (virtual Mac, 2026-12-18). A Standard session in zDesk arms the word while its page is
  hidden and arms 0 when the page shows, with no request, as Apple's viewer
  does. A published description reads the word as a screen id, with all-ones
  meaning all displays. It is not one: `SetDisplay` selects the screen.

At interval 0 pushed updates follow one another for as long as the screen
changes, and a client that drains the connection more slowly than the Mac
captures holds the Mac's send queue full. Whether that leaves the client's own
clicks, keys and display changes unread is
[not confirmed](apple-vnc-889-unconfirmed.md#not-reproduced). On the virtual Mac
it did not: a gateway sending its tiles while held to 15% of a core, and a
session passing the Adaptive picture to a page held to 300 kbit/s, had their
input read as it came while a full-window animation played and the Mac's send
queue backed up (macOS 26.7.1, 2026-12-28). Nor on the Mac mini: the pointer
moved 60 times a second through full-screen noise in Adaptive and Full, with the
browser's link or the Mac's held to 20, 5 and 1 Mbit/s, and the Mac never had
more than 34 bytes of it unread (macOS 27.3.1, 2026-12-28). A Standard session passing the
Adaptive picture decodes none of it, so the gateway only forwards, and the
page's link is what holds the connection. Apple's viewer in High Performance
mode takes the picture from the media stream (encoding `0x3f2`), and the
daemon's framebuffer sender skips such a viewer. zDesk does too once the stream
is up — see [RFB while the stream runs](#rfb-while-the-stream-runs).

Arming the full framebuffer at setup and after every layout is still required,
because it keeps pixel and cursor updates alive across logins and locks. Its
rectangle is not a flow-control knob. Changing it mid-session corrupts nothing,
but from then on the Mac clips each change to it, grown 2 pixels a side within
the display and, for `0x3f3`, rounded out to an 8-pixel grid with 8 more: armed
over 640×400, Full came as 642×402 and Adaptive as 656×416. A change outside it
is lost, and not sent when the whole framebuffer is armed again, until the screen
changes there again or a non-incremental request asks for it (virtual Mac, macOS
26.7.1, 2026-12-28). zDesk changes it only for the one-pixel arming around a
High Performance resize and while the media stream carries the picture.

**`ViewerInfo` (`0x21`) is 66 bytes of numbers.** The published description
implies version strings; the body is two numeric version triples:

| Field | Value zDesk sends |
|---|---|
| application class | 1 |
| application id | 2 |
| application version | 6.1.0 |
| OS version | 26.6.2 |
| capability bitmap | 32 bytes: the server message types the viewer handles |

The Mac reads a `ViewerInfo` only once 66 bytes are buffered. A body shorter
than its declared length leaves it waiting for the rest: it sends nothing more,
and the connection stays open. One that declares more than it holds takes the
next message's bytes for the rest, so a following `SetEncryption` pair is lost
and no rekey comes, though the heartbeats go on. A version other than 1 is only
logged (virtual Mac, macOS 26.7.1, 2026-12-28).

The daemon reads two bits of the capability bitmap, and reads both as clear until
a `ViewerInfo` arrives:
- **Bit 20:** it checks this bit before sending every `MiscStatus` (`0x14`)
  except command 17.
- **Bit 21:** it checks this bit before forwarding an accessibility message from
  the agent.

A published description says it reads bit 20 alone.

**`MiscStatus` (`0x14`)** is `14 00 00 04 00 01` and a `u16` command:

| Command | Sent when |
|---|---|
| 1 | the Mac's user ends the session, just before the Mac closes it |
| 2 | the Mac's pasteboard changed |
| 3 | the Mac needs data for a flavor the viewer promised |
| 4 | a 2.1 s timer finds nothing sent to the connection for 2 s |
| 5, 6 | the Mac's displays go to sleep, and wake |
| 9 | control is allowed, on a `FramebufferUpdateRequest` |
| 10 | only observing is allowed, on `ViewerInfo` |
| 11, 12 | the pointer is hidden, and shown again |
| 13, 14 | the Mac's two busy-cursor notifications |
| 17 | the Mac's user session changed: a login or a logout ([A login or logout at the Mac](#a-login-or-logout-at-the-mac)) |

A published description has 12 as the heartbeat and 11 as the user session
changing. The heartbeat is 4, 11 is the pointer hiding, and the session change is
17 (`0x11`). zDesk acts on 2 and 3 and steps over the rest. Command 4 it reads
past like the others, and it is what keeps a still Mac's connection from ever
being quiet for long: a Mac that has sent nothing at all for eight seconds, two
of them missed, is said to be not responding and is sent no input until its
next byte (`HEARTBEAT_SILENCE` in `src/vnc_apple.rs`,
[Liveness](architecture.md#liveness)). On a still screen the Mac sends one every
2.1 s, on Standard and High Performance alike (virtual Mac, macOS 26.7.1,
2026-12-28).

**`SetMode` (`0x0a`)** is a type, a pad byte and a `u16` mode:
- **0:** observe;
- **1:** control;
- **2:** control with the Mac's own keyboard and mouse inhibited, where the
  connection may do that.

The Mac refuses a mode above 2, and ignores 1 and 2 on a connection limited to
observing. The mode also sets how the Mac's Screen Sharing menu shows the session:
observed, assisted or controlled. zDesk sends 1.

**The pasteboard.** `AutoPasteboard` (`0x15`) is eight bytes with a `u16` at
byte 2: 1 starts the agent watching the Mac's pasteboard, 2 stops it, and any
other value is ignored. Change notifications need `ViewerInfo` and
`AutoPasteboard(start)`, in either order, in the cleartext prelude or inside the
record layer; `SetMode` plays no part. `AutoPasteboard` stays started in the
Mac's agent after its session ends, so a later session the same agent serves is
notified without asking, until the agent exits (virtual Mac, macOS 26.7.1,
2026-12-28). zDesk sends `ViewerInfo`, `SetMode(control)` and
`AutoPasteboard(start)` in the cleartext prelude in both modes, and a session on
a virtual display, High Performance or `ard` with `virtual_display = true`,
repeats `AutoPasteboard(start)` after each layout. The Mac then signals with `MiscStatus`:
- command 2: its pasteboard changed, which it checks for every 1.5 s;
- command 3: it needs data for a promised flavor.

Contents travel as a zlib archive (level 9, one sync flush, capped at 100 MB) of
every flavor of every item. A short text selection can therefore arrive inside
megabytes of other flavors, as a short text copied beside an image did (virtual
Mac, macOS 26.7.1, 2026-12-28). zDesk streams the archive, keeps only the text, and
sends empty text as an item with no flavors, which clears the Mac's pasteboard.

- **The fetch** (`0x0b`) is eight bytes. Bit 0 of byte 1 asks for promises only,
  and the Mac honours it only while `AutoPasteboard` is started. Bytes 4–7 are
  the viewer's to choose; the Mac echoes them (virtual Mac, macOS 26.7.1,
  2026-12-28).
- **The Mac's reply** (`0x1f`) has a 16-byte header:
  - `1f 00`, then the fetch's promises bit in byte 2 and a pad byte;
  - the echoed four bytes;
  - big-endian `u32` uncompressed and compressed sizes;
  - then the compressed archive.

  A published description calls bytes 4–7 reserved.
- **The viewer's `0x1f`** has the same header. Bit 0 of byte 2 marks the contents
  as promises, again only while `AutoPasteboard` is started, and the Mac ignores
  bytes 4–7. A size over 100 MiB closes the connection.
- **The archive** is a run of items. Each item is a `u32` flavor count, then
  that many flavors. A flavor is a counted name, a reserved `u32`, a `u32` count
  of counted key and value tags, and counted data, every count a big-endian
  `u32`. A flavor with no data is a promise, and an empty archive clears the
  pasteboard. A published description reads the first count as the number of
  items, each holding one flavor.

**Polling pauses behind a fetch.** Framebuffer and pasteboard replies share one
ordered stream. While a pasteboard fetch is pending, zDesk pauses incremental
polling, so the fetch is not stuck behind a stream of updates.

**Metadata arrives only as rectangles.** The layout, keyboard source, vendor
keysyms and device information are each a one-rectangle framebuffer update.
Apple's viewer closes the connection on a server message type it does not know,
so a reader that falls out of step sees "messages" that are really fragments of
these. zDesk reads two of them only to step over them:
- **Vendor keysyms** (`0x453`) are a fixed table: `u16` 20, then a `u16` version
  (1), a `u16` count (4), and the keysyms `0x1008FD00` to `0x1008FD03`.
- **Keyboard source** (`0x455`) is a `u16` giving the name's length plus 8, then
  a `u16` version (1) and a `u32` flag. After those come a `u16` length and the
  Mac's current input source as UTF-8, such as `com.apple.keylayout.ABC`. The
  flag is 1 while the Mac's keyboard focus is in a secure text field, such as a
  password prompt.

### Messages zDesk does not use

Read from the daemon, for a reader of Apple's viewer's captures:
- **`DeviceInfo` (`0x456`)** is a metadata rectangle of zero geometry. It holds,
  in order:
  - a `u16` size of what follows, then `u16` 2, `u32` 1 and a `u32` 0;
  - three `u16` string lengths, each counting its NUL;
  - the Mac's model identifier (`hw.model`, or `unknown`) and two colour strings;
  - a big-endian `u32` housing colour, when the Mac reports one.

  A published description has the housing colour always present.
- **`SetKeyboardInputSource` (`0x1a`)**, from the viewer, holds:
  - a type and a pad byte;
  - a `u16` size of what follows and a `u16` version;
  - a `u16` length and an input source ID, which the Mac hands to its agent.

  A published description leaves out the pad byte.

Read from Apple's viewer, two server messages that `ViewerInfo`'s capability
bitmap says the viewer takes, which zDesk reads to their end and drops:
- **`ServerSentDrag` (`0x20`)** is a drag on the Mac: its file paths and image.
  It comes for a drag that stays on the Mac, as the drag starts, and an empty
  one, of length 0, follows at the release. The Mac sends it only to a viewer
  whose press came as `0x10`, as zDesk's do: a press as a plain pointer event
  got none (virtual Mac, macOS 26.7.1, 2026-12-28). It is a 16-byte
  header, then the number of bytes its `u32` at offset 12 says. Apple's viewer
  closes the connection when that `u32`, or the one at offset 8, is 100 MiB or
  more.
- **`UserRequest` (`0x23`)** is an 18-byte header whose `u16` at offset 2 is a
  size, then all of that size past 14.

### Apple's own framebuffer encodings

Adaptive quality lists `0x3f3` and `0x3ea` first, so a capture of Apple's
viewer is full of them, and zDesk lists `0x3f3` in a session started with the
picker's Adaptive, whose page decodes it. This is read from the Mac's encoders
and the viewer's decoders, and
[what the Mac sends](#what-a-mac-sends-a-viewer-that-lists-them) from a probe's
captures of a virtual Mac, every rectangle of which zDesk's decoder
(`frontend/wasm/apple-adaptive`) decodes with each stream ending on its mark.

**The Mac sends one codec.** Of the encodings a `SetEncodings` lists, it takes
the first of zlib, ZRLE, `0x3e8`–`0x3ea` and `0x3f3` as the one it codes every
rectangle in, and the last of zlib, ZRLE and `0x3e8`–`0x3ea` as a lossless one.
Nothing changes the first but another `SetEncodings`. So a viewer listing
Adaptive's four is sent `0x3f3` and nothing else, and one listing Full's zlib.
Listing the same codecs again, or ZRLE alone and then Adaptive's again, does not
start the tiles over: the Mac sends no new quantization tables (virtual Mac,
macOS 26.7.1, 2026-12-28).

**`0x3e8`, `0x3e9` and `0x3ea` are zlib with fewer bits per pixel.** A rectangle
is a `u32` length and that many bytes of zlib. Each encoding keeps its own deflate
stream from one rectangle to the next, as RFB's zlib (`0x06`, the fourth row)
keeps one. It inflates to packed rows, each starting on a byte:

| Encoding | Pixel | Row | Deflate level |
|---|---|---|---|
| `0x3e8` | 1 bit, most significant first: 1 is white, 0 black | (w + 7) / 8 bytes | 9 |
| `0x3e9` | 4-bit grey, high nibble first: 15 is white | (w + 1) / 2 bytes | 6 |
| `0x3ea` | big-endian `u16`, RGB 5-5-5 below an unused top bit | 2w bytes | 1 |
| `0x06` | the negotiated pixel format | w × bytes per pixel | 1 |

The Mac's grey is (5R + 9G + 2B) / 16. For `0x3e8` it thresholds that grey along
each row and carries half the error to the next pixel, so the picture is dithered.

**`0x3f3` codes the picture in 8×8 tiles.** A rectangle is a `u32` length, at
most 100,000,000, then a body whose first byte says what it is:
- **0, a full update.**
  - Bytes 1 and 2 are two precisions, and each DCT tile says which it was coded
    at. The Mac sends 3 and 5 until the first of its sends that leaves more than
    15,000 bytes queued on the connection. It then picks the pair once, from
    the link's rate it estimates at that send: 3 and 5 under 130,000 bytes a
    second, 9 and 12 under 260,000, and 15 and 25 from there up. A screen whose
    updates never queue that much stays at 3 and 5. On the virtual Mac a
    detailed screen went to 15 and 25 after its first picture and a screen of
    flat blocks stayed at 3 and 5, read freely and at 500 kbit/s alike (macOS
    26.7.1, 2026-12-28).
  - Bytes 3–5 are a big-endian `u24` offset from the body's start to a data stream.
  - A command stream starts at byte 6.
- **1, a partial update,** which refines the tiles of the last full update.
  - Bytes 1 and 2 are how many chroma coefficients a refined tile gets, for Cr
    and for Cb, and at most 64; the Mac always sends 14 and 19 (virtual Mac,
    macOS 26.7.1, 2026-12-28).
  - One bit stream starts at byte 3 and gives each tile a 2-bit code: 0 leaves the
    tile alone, 1 refines its DCT coefficients, 2 repeats the copy the full update
    made for it, and 3 takes a cached tile.
  - The stream ends with `mvs` (`0x6d 0x76 0x73`).
- **2, the quantization tables:** exactly 129 bytes. The 2 is followed by 64
  luminance entries and 64 chrominance entries, one byte each, in a 0×0 rectangle
  at 0,0.

The viewer decodes `0x3f3` only into 32-bit pixels, and reads each stream most
significant bit first.

A full update's command stream starts with one bit the viewer skips. Then it runs
through the rectangle's tiles in rows, left to right and top to bottom, and edge
tiles are clipped. Each step is a 3-bit command followed by a repeat count, and
the command covers that many tiles:
- **a `0` bit:** one tile;
- **a `1` bit and a 4-bit n below 15:** n + 2 tiles;
- **`1`, `1111` and a base-128 number v:** v + 17 tiles. The number is least
  significant group first, with bit 7 continuing, in at most three bytes.

A command's operands come from the data stream:

| Command | Tile |
|---|---|
| 0 | white |
| 1 | a copy of the previous tile |
| 2 | a copy of the tile above |
| 3 | black and white: an 8-bit row mask, then an 8-bit pixel mask for each row whose bit is clear. A set bit is white. |
| 4 | one or two colours. The first bit says two; the second says to reuse the colours last read in this update instead of reading new ones: one tile's colour and two tiles' pair are kept apart, and start as black and as white and (254, 213, 181). A colour is 8-bit Y, then the top six bits of Cb and of Cr. Two colours are followed by command 3's masks, a set bit taking the first colour. |
| 5 | DCT-coded |
| 6 | a cached tile, by a 16-bit index |
| 7 | the cached tile after the last one used |

Both streams end with `0x6d`.

**A DCT tile is three 8×8 blocks, Y, Cb and Cr, and a full update sends the
luminance coarsely and the chrominance flat.** The blocks hold quantized
coefficients in JPEG's zigzag order. The viewer multiplies them by the tables of
message 2, inverts them with the JPEG reference library's integer transform, and
converts with JPEG's YCbCr. A tile's operands are, in order:
- **a copy bit.** Set, the tile is the previous DCT tile of this update over
  again, and nothing follows.
- **a bit that keeps the previous DCT tile's chrominance,** and **a bit that
  picks the precision** n: byte 1 of the body when clear, byte 2 when set.
- **the Cb and then the Cr DC,** unless they were kept, each a
  [signed number](#signed-number) v: the value is 2 × (p / 2 − v), where p is
  the previous DCT tile's and the division rounds towards zero. A full update
  sends no other chroma coefficient.
- **the Y DC,** a signed number taken from the previous DCT tile's.
- **the Y AC coefficients,** from position 1, each step starting with a bit:
  - **`0` and two bits:** `00` is a zero here, `10` is one unit and `11` minus
    one unit. `01` is followed by a bit: clear, the block ends; set, two bits r
    follow and r + 3 positions are zero. When r is 3, three-bit groups follow,
    each adding its value to the run, until one is below 7.
  - **`1`, k further `1` bits and a `0`:** a larger value, its last bit the
    sign, set for negative, and the bits before that added to a base:

    | Position | k | Bits before the sign | Base |
    |---|---|---|---|
    | 1–5 | 0–3 | 2 | 2 + 4k |
    | 1–5 | 4 and up | 3 | 18 + 8(k − 4) |
    | 6–63 | 0 | 1 | 2 |
    | 6–63 | 1 | 2 | 4 |
    | 6–63 | 2 and up | 3 | 8(k − 1) |

  Every AC value is sent short of its low bits: a unit is 1 shifted left by s,
  and a larger value is shifted the same.

  | Precision n | s below position n | s from position n |
  |---|---|---|
  | under 15 | 3 | 4 |
  | 15 and over | 1 | 3 |

<a id="signed-number"></a>**A signed number** is k `1` bits and a `0`, then:
- **k = 0:** a bit. Clear is 0; set is 1, and a sign bit follows.
- **k = 1:** 2 plus one bit, then the sign.
- **k = 2:** 4 plus two bits, then the sign.
- **k of 3 and up:** 8(k − 2) plus three bits, then the sign.

The viewer keeps, for every tile of the framebuffer, the precision and the
coefficients its last full update gave it, each in one signed byte. A partial
update works on those.

**A partial update's code 1 sends the bits the full update left out.**
- **Six bits, plus one, are how many Y coefficients the tile now has,** c. The
  DC stays. Each position from 1 up to c − 1 is brought to full precision:
  - **a coefficient that was not zero** takes s more bits, the s it was sent
    short by, and moves that far from zero;
  - **a zero** takes a whole signed number. Below position n of a tile sent at
    15 or over it takes less: a bit that leaves it zero when clear, and when set
    a sign bit for 1 or −1.
- **Cr and then Cb** each take one bit for the DC, which moves it one from zero,
  or for a zero DC leaves it or is followed by a sign bit. Then come the AC
  coefficients up to the count in byte 1 for Cr and byte 2 for Cb, as JPEG codes
  them: a Huffman symbol for a run of zeros and a size, from JPEG's standard
  table for luminance AC coefficients, then that many value bits.
- **The refined tile goes into a cache,** as 64 Y, 15 Cr and 20 Cb coefficients
  under the next index. Indices run from 1 and wrap after 64,999. A full
  update's commands 6 and 7, and a partial update's code 3, draw a tile from
  it; code 3 is followed by a bit that takes the entry after the last one used,
  or when clear by a 16-bit index.
- **Code 2** copies from where the full update's command 1 or 2 copied, when the
  tile copied from still belongs to that full update.

### What a Mac sends a viewer that lists them

A probe listed `0x3f3`, `0x3ea`, zlib and ZRLE, as Adaptive does, to the
virtual Mac in Standard mode at 1280×800, with pushes armed at 0, and read its
socket no faster than a set rate, a detailed picture panning for three seconds
and then still (macOS 26.7.1, 2026-12-28).
- **Only `0x3f3` came.** One quantization message, before the first picture,
  then full and partial updates.
- **The first picture is the coarsest,** at 3 and 5.
- **A changed area comes as a full update, and its refinement after it.** With
  the socket read freely, partial updates over the moving area came right after
  a full one, though not after every one, and cost more than it did.
- **On a link too slow for that, the refinement waits for the motion.** At
  500 kbit/s the full updates took the link while the picture moved, and the
  refinement came once it stopped, as large partial updates over the area that
  had moved. How the refinement comes on a slow link beyond that is
  [not confirmed](apple-vnc-889-unconfirmed.md#not-reproduced).
- **A full update costs the same on any link.** The precisions did not change
  with the rate. What a slow link changes is how many updates there are and
  when the refinement comes.
- **A physical Mac does the same, whichever link is slow.** Through zDesk to the
  Mac mini's 1920×1080 panel, full-screen noise, with either the browser's link
  or the Mac's held to 20, 5 and 1 Mbit/s, the Mac sent what the slower link
  carried and no more, and each update was the same size at every rate, about
  370 KB: 7 updates a second at 20 Mbit/s, under 2 at 5 and one every 3 s at 1
  (macOS 27.3.1, 2026-12-28).
- **Through zDesk, paced by a browser's painting,** the same: behind a
  300 kbit/s browser, a screen in constant motion came as a small fraction of
  the updates the same screen came as read freely, full ones with their
  refinement among them
  ([A Standard Mac's own picture, passed through](architecture.md#a-standard-macs-own-picture-passed-through)).

### Full quality's zlib

Full quality is RFB's zlib, which the Mac codes the way the standard has it, so
nothing about it is Apple's own, and the gateway inflates it (`vnc_encodings`)
and codes it as its tiles, as it does any VNC server's picture; it is what every
Standard session not started with Adaptive asks for. Listed as Apple's viewer
lists it, zlib then ZRLE, the Mac logs `preferred codec 6` and keeps both as
lossless codecs, and sends zlib alone. That was read from `screensharingd`'s
log, and with a probe and a headless browser that inflated every rectangle a
virtual Mac sent, on its physical display and on a virtual one across a resize.
- **One stream for the session.** A rectangle is a `u32` length and that many
  bytes of one deflate stream, the zlib header at the first, flushed at each
  rectangle's end and never finished. Each rectangle is inflated on the window
  the ones before it left, so a viewer that missed one cannot go on.
- **It inflates to the client's pixel format.** Row after row of the rectangle,
  four bytes a pixel in the format the session set: blue, green, red and an
  unused byte, for zDesk's little-endian 32-bit one.
- **A resize does not restart it.** On the virtual display, the rectangles of the
  new size went on inflating where the old size's left the stream (virtual Mac,
  macOS 26.7.1, 2026-12-28, as every point of this list).
- **Nothing in it adapts to the link.** zlib is lossless, so the Mac has nothing
  to make coarser: a slow connection takes the same bytes later. Through zDesk to
  the Mac mini's 1920×1080 panel, an update of full-screen noise was about 8 MB,
  and with the Mac's link held to 5 Mbit/s updates came up to 10 s apart; at
  1 Mbit/s none had come after 20 s of a still screen. A browser's slow link
  does not reach the Mac: the gateway reads the Mac as any VNC server, and it
  sent its 22 MB a second whatever the browser took (macOS 27.3.1,
  2026-12-28).

### The numbers, in both forms

Apple writes its encodings in hex, while the wire and RFB's registry use decimal,
so zDesk logs an unexpected encoding as `1105 (0x451)`.

| Encoding | Hex | Decimal | |
|---|---|---|---|
| `CursorPos` | `0x44c` | 1100 | |
| `DisplayInfo` | `0x44d` | 1101 | |
| `UserInfo` | `0x44e` | 1102 | not advertised |
| rekey | `0x44f` | 1103 | |
| cursor cache | `0x450` | 1104 | |
| `AppleDisplayLayout` | `0x451` | 1105 | |
| vendor keysyms | `0x453` | 1107 | |
| keyboard source | `0x455` | 1109 | |
| `DeviceInfo` | `0x456` | 1110 | not advertised |
| media stream | `0x3f2` | 1010 | first in High Performance's list |
| 1-bit zlib | `0x3e8` | 1000 | not advertised |
| 4-bit grey zlib | `0x3e9` | 1001 | not advertised |
| RGB 5-5-5 zlib | `0x3ea` | 1002 | not advertised |
| 8×8 tiles | `0x3f3` | 1011 | advertised in a session started with Adaptive |
| ZRLE | `0x10` | 16 | standard RFB |
| zlib | `0x06` | 6 | standard RFB, advertised in every Standard session not started with Adaptive, and inflated here |
| Raw | `0x00` | 0 | standard RFB |
| `DesktopSize` | — | −223 | pseudo-encoding |
| `LastRect` | — | −224 | pseudo-encoding |

Message types: `MiscStatus` `0x14`, `AutoFrameBufferUpdate` `0x09`, `ViewerInfo`
`0x21`, `SetDisplayConfiguration` `0x1d`, `SetDisplay` `0x0d`, `SetServerScaling`
`0x08`, the scroll-wheel event `0x17`, and the media-stream negotiation `0x1c`.

## The media stream: High Performance's picture and sound

In High Performance mode Apple's viewer takes neither its picture nor its sound
from RFB. RFB only negotiates a media stream: the viewer sends an offer, and
`ScreensharingAgent` then sends the screen and the system audio through
AVConference — the FaceTime media stack — as HEVC and AAC-ELD over UDP with SRTP,
straight to the viewer. zDesk does the same on an `ard-high-performance` target
(`src/vnc_apple_media.rs`). The stream alone is the picture. The Mac's ZRLE
rectangles are stepped over by their length, never inflated and never coded,
so a session codes no tile. Until the stream
delivers, at connect, across display changes and across a stream the Mac
restarts, the gateway sends `screenUnavailable` and the page says "Screen not
available" over the canvas and sends the Mac no input, since nobody can see
what it would do. The notice comes down behind the stream's first
picture of the display. A stream that fails ends the session, as it
ends Apple's viewer's: one the Mac refuses, one that brings no picture or no
sound, and one that stops (see [Liveness](#the-stream)).

zDesk passes the picture to the browser in every session, as the Mac's HEVC,
which the picker offers a browser that decodes it, in its own decoder or the
page's software one where the gateway serves it, or as its H.264, offered to
any browser with a `VideoDecoder`: each access unit goes to the browser as it
came, and a PLI is its repaint. The HEVC is described by the stream's own
parameter sets; the H.264's sequence parameter set is written out saying its
pictures come in decoding order (`h264_in_decoding_order`, below), and every
picture is the Mac's.
The sound is never decoded here either: in every session each sound unit goes on
`/ws/audio` as it came, described by the AudioSpecificConfig below. Either
way the stream's gaps show nothing: ZRLE's rectangles are stepped over, the
page says the screen is not available, and the stream comes back at an IDR. See
[Apple's media stream, passed through](architecture.md#apples-media-stream-passed-through).

### Negotiation

Apple's viewer lists encoding 1010 (`0x3f2`) first in the `SetEncodings` it
sends right behind its `SetDisplayConfiguration`, and sends the same list again
when the session is ready and once more when its media stream is up. zDesk opens without it and sends the list
naming it after the first layout. The Mac answers the first `SetEncodings`
naming 1010 with message 1, below, naming its ports, and the viewer makes its
offer only then. The Mac itself does not wait for message 1: it answers an offer
sent before it. The offer is message `0x1c`
(`RFBMediaStreamServerConfiguration`, version 3):

```text
+0x00 u8   0x1c
+0x01 u8   pad
+0x02 u16  body length (everything after this field)
+0x04 u16  version = 3
+0x06 u32  flags
+0x0a u16  audio offer length
+0x0c u16  video1 offer length
+0x0e u16  video2 offer length
+0x10 u32  zero
+0x14 16B  session UUID
+0x24 46B  audio SRTP master key, viewer -> server
+0x52 46B  audio SRTP master key, server -> viewer
+0x80      audio offer, then the video1 keys (46B v->s, 46B s->v) and offer,
           then for a second display the video2 keys and offer, the same way
```

The Mac answers with rectangles of encoding 1010, a `u16` size and then:

- **message 1**, a 36-byte body: `u16` type, `u16` version, `u32` flags, then a
  `u16` port and `u32` flags for audio at `+8`/`+10`, video 1 at `+14`/`+16`,
  and video 2 at `+20`/`+22`, followed by ten reserved zero bytes. Bit 0 enables
  a leg. Apple's viewer requires it on audio and video 1, and takes video 2's as
  the Mac having two displays to send; zDesk requires video 2 on exactly when the
  session asked for two. The measured ports were always
  5900 and 5901, the RFB port and the next, and 5902 for a second display
  (virtual Mac, macOS 26.7.1, 2026-12-28). The viewer receives on the same
  numbers. The Mac sends message 1 once a stream, for the first `SetEncodings`
  naming 1010, and a later one brings none. It sends it again after each display
  change while that stream lasts, and after each `SetDisplayConfiguration`, one
  asking for the displays already showing included, and never in reply to an
  offer. Two of its paths can each send it for one display change, so a second
  message 1 can follow the first within milliseconds, before or just after the
  answer, or come with the layout that follows the answer. Offered again for
  it, the Mac started the stream over with a new keyframe (virtual Mac, macOS
  26.7.1, 2026-12-28).
- **message 2**, AVConference's answer: the common eight-byte header, `u16`
  lengths for the audio, video 1, and video 2 answer blobs, a zero `u32`, then
  those blobs. zDesk checks that their lengths describe the whole body and
  that video 2 has a blob exactly when it was offered. Every offer got one answer
  (virtual Mac, macOS 26.7.1, 2026-12-28); a second answer to one offer is
  [not confirmed](apple-vnc-889-unconfirmed.md#not-reproduced). Apple's viewer
  disregards an answer that comes before message 1.
- **message 3**, a 16-byte error: the common header, then `u32` type and `u32`
  sub-code. Type 2 answers an offer the Mac could make no configuration
  from. Type 1 with sub-code 1 answers a `SetEncodings` naming 1010 from a
  second viewer: the Mac gives the stream to one viewer at a time, and ignores
  the display configurations of any other while it runs, so that viewer's
  layouts go on showing the first one's display. zDesk ends the session on
  either and names the other viewer for the second.

Each offer is a binary property list of four keys around a deflated
AVConference protobuf. zDesk rebuilds Apple's offers field by field and changes
one field, and others in a session that passes the picture:

| Field | Apple's viewer | zDesk | Why |
|---|---|---|---|
| `0x1c` flags | 0 | `0x5` | Bit 2 makes the agent capture without the pointer (`send cursor with video 0`). Without it the pointer is drawn into every picture, and a moving pointer brings pictures of its own (virtual Mac, macOS 26.7.1, 2026-12-28). Bit 0 is 60 fps, which the daemon sets anyway, with bit 1, for a message older than version 2; it does not bound the picture rate, the virtual display's refresh does. It sets the frame rate the stream is configured for, which is 30 or 60 and nothing above: 60 with it, for a display the Mac's encoder can take at 60, judged from its pixel rate over the display's pixels, and 30 without it or for a larger display. The virtual display's refresh rate does not enter it. That rate is what the encoder spaces four strips by ([Rate control](#rate-control)). |
| `tilesPerFrame` (video stream field 6) | 4 | 4 for the HEVC, whatever the display's size; 1 for the H.264, and for an HEVC session a probe asked it of | Four tiles split a frame into strips, each coded as a separate picture ([In strips](#in-strips)), which the page puts together. One tile is one picture of the whole display on the one SSRC. |
| The video stream's codecs (field 3) | H.264 (123) and HEVC (100) | Both, and H.264 alone for a session started with the H.264 passthrough | Offered both the Mac sends HEVC; offered 123 alone, H.264. |
| The picture's size (video stream fields 4 and 5) | The display's | The display's | Offered 1864×982 for a 1864×983 display, a physical Mac still sent no H.264 picture of it (2026-10-19): the fields do not size the picture, the virtual display does, so a session passing the H.264 asks for one with even sides ([The Mac's H.264](architecture.md#the-macs-h264)). |

The video offer names two codecs by their RTP payload numbers, 123 for H.264
and 100 for HEVC, each with its own feature string. Offered both, the Mac sends
HEVC (virtual Mac, macOS 26.7.1, 2026-12-28). Read from AVConference, which
both ends negotiate with:

- **HEVC comes first.** A screen stream prefers HEVC, then H.264, and the answer
  takes the first of them that both ends list.
- **Each end lists H.264 always, and HEVC only where its Mac decodes HEVC.**
  Apple's viewer offers what its own Mac lists, so between two Macs that both
  decode HEVC, as every Apple silicon Mac does, Apple's viewer is never sent
  H.264. It is sent H.264 only where one of the two Macs does not.
- **The codec does not enter the tile count.** Apple's viewer offers four tiles
  whatever the codec, and the count is negotiated without it
  ([In strips](#in-strips)). Where Apple's viewer is sent H.264, it is sent it in
  four strips, the layout zDesk does not ask for (below). Whether Apple's viewer
  then sees the strips stay busy on a still screen has not been tried.

Offered 123 alone, the Mac sends H.264 instead, as RTP payload type 123 on the
same leg and under the same keys, with the sound unchanged. At 1600×1000 with
one tile it was High profile, level 4.2, 8-bit 4:2:0, declaring 5 reference
frames and a 13-bit picture order count, and tagged with the HEVC stream's
colours: Display P3 primaries, sRGB transfer, BT.709 matrix, full range (virtual
Mac, macOS 26.7.1, 2026-12-28). Its
parameter sets do not come as NAL units of their own. A keyframe's first packet
is a unit of type 18 (first byte `0x92`), four bytes and then an MP4 `avc1`
sample description holding them in its `avcC` box, and the IDR follows as FU-A
fragments; the pictures after it come a packet each. zDesk asks for it, with
one tile, in a session started with the H.264 passthrough, and passes it to the
browser ([The Mac's H.264](architecture.md#the-macs-h264)).

The two encoders' least quantizers differ, 16 for the H.264 and 6 for the HEVC,
and with no rate reports both sat at them, so the same moving picture is coded
far finer in HEVC and can cost several times as much: a detailed picture
panning in one tile cost the HEVC 5 to 7 times the H.264, both at 30 pictures a
second (virtual Mac, macOS 26.7.1, 2026-12-28).

- **Not known:** whether the H.264 obeys the rate reports the HEVC does
  ([Rate control](#rate-control)).

Passed through the gateway, which acknowledges the HEVC's strips and sends the
rate reports, at 1440×900 with no input: on a still page the HEVC's strips went
silent within 5 s, and the H.264 in one tile sent one picture of a few hundred
bytes a second; on a loop of bars sliding across a quarter of the screen both
came at 30 frames a second (virtual Mac, macOS 26.7.1, 2026-12-28).

Offered 123 alone with `tilesPerFrame` 4, the Mac sends the H.264 in four
strips, laid out as the HEVC's are ([In strips](#in-strips)). zDesk offers the
H.264 one tile, for the reasons below, and rewrites what the Mac's parameter
sets leave out:

- **Nothing says the pictures come in decoding order.** The Mac's sequence
  parameter set has no bitstream restriction. zDesk writes it out with one
  saying no picture waits to be reordered (`h264_in_decoding_order`), so a
  decoder hands each picture on as it decodes it.
- **The H.264 acknowledgement is lost inside the Mac.** With H.264's
  long-term-reference mode on, the encoder marks a picture with an LTR-specific
  acknowledgement token, while the transmitter reads only the ordinary token.
  The return path has the same mismatch: the encoder listens for LTR-specific
  acknowledgements and the transmitter supplies only ordinary ones. Nothing
  between them, in the Mac's video processing or in VideoToolbox, turns one
  token into the other. The transmitter's own names call its ordinary
  acknowledgement path LTR, as the `LTR;` feature does; neither is the
  encoder's LTR-specific token. The transmitter
  therefore neither marks the picture with the RTP extension's `0x10` bit nor
  registers its token, and an APP-name-5 acknowledgement has no token to
  reach: no H.264 picture carried the bit (virtual Mac, macOS 26.7.1,
  2026-12-28). Only a host-side encoder property changes the mode; the
  transmitter never sets it, so no path from an offer or an RTCP packet does.
  On an Apple silicon Mac, only a host-only preference selects instead the
  legacy software H.264 encoder, which uses the ordinary token, but its
  behavior in strips was not read and a viewer cannot select it. zDesk
  consequently cannot acknowledge or request an acknowledged-reference
  refresh of H.264, so a loss costs a keyframe.
- **A refresh request brings no cheaper H.264 keyframe.** In one tile, at
  2880×1800 under a detailed still page with a small counter ticking, a PT 206
  format 2 request, naming the size or 0×0, and a PT 192 request naming the
  size each brought an IDR, and a PLI brought a coarser one, under a third of
  their size; no picture carried the refresh bit (virtual Mac, macOS 26.7.1,
  2026-12-28). The HEVC's answer to the same request is the smaller one
  ([The stream](#the-stream)); the H.264's is the larger burst, so zDesk asks
  for an H.264 keyframe with a PLI.
- **The H.264 in strips never settles on a still screen.** Unacknowledged, each
  strip goes on predicting from another's
  ([Repeats of a still screen](#repeats-of-a-still-screen)): a physical Mac's
  recorded long H.264 strip session averaged 27 Mbit/s and never had a second
  below 5 Mbit/s, while its HEVC strip session averaged 0.5 Mbit/s (a physical
  Mac, 2026-10-18 to 2026-10-19). With one tile the H.264 comes about a picture a second on a
  still screen, each a few hundred bytes (virtual Mac, macOS 26.7.1,
  2026-12-28), and so zDesk offers the H.264 one tile
  ([The Mac's H.264](architecture.md#the-macs-h264)).

Seen at 1600×1000 and 2880×1800. Chromium 156 on Linux decoded it in its
software decoder only, and Chrome 159 and Safari 27 on the virtual Mac decoded
it under every decoder preference (macOS 26.7.1, 2026-12-28). A second display
and whether the H.264 obeys the rate reports have not been tried.

The flags are a big-endian `u32`, like the rest of the header: Apple's viewer
sets its bits and then byte-swaps the word before sending it. A published
description has the word in host order, which would move every bit to another
byte. Two other bits exist:
- bit 1 is bit 0 for the second video stream, which zDesk sets beside it in an
  offer for two displays;
- bit 3 names Apple Remote Desktop, rather than Screen Sharing, as the video
  client, and zDesk never sets it.

**The picture and the sound go together.** A configuration with an empty audio
offer is refused (`unable to create audio config`, error type 2), and one with an
empty video offer (`unable to create video config`, the same type), neither
answered (virtual Mac, macOS 26.7.1, 2026-12-28). The Mac mutes its speaker when
the stream starts and unmutes it when the stream ends. So an
`ard-high-performance` session always carries sound and the picker offers no
choice of it. The stream takes over the Mac's sound, AirPlay included. Standard
mode never touches the sound output, so a Mac there plays to its speakers or to
an AirPlay receiver outside zDesk as usual; in a High Performance session it
plays nothing to one, which was confirmed on a physical Mac (2026-09-25).

**Ports first.** The Mac sends message 1 and the answer from separate paths, so
an offer sent before message 1 can be answered before it, and the Mac names its
ports once for the `SetEncodings` and once per display change, never again for an
offer made in its place (virtual Mac, macOS 26.7.1, 2026-12-28). zDesk therefore offers once for each message 1, as
Apple's viewer does. Apple's viewer offers as soon as message 1 arrives, for
the screen configuration it already holds. zDesk also waits until the current
display's layout is known and no display change or earlier offer is
outstanding.

**One offer at a time.** zDesk has one offer out at a time, as Apple's viewer
does, and sends no display change while an offer is unanswered. Apple's viewer
offers once per message 1 and never before the previous offer is answered
(Apple's viewer on the Mac mini, macOS 27.3.1, viewing the virtual Mac,
2026-12-28). Two offers close together were each answered on the virtual Mac
(macOS 26.7.1, 2026-12-28); what a second one sent while the first one's
capture was starting does to the Mac is
[not confirmed](apple-vnc-889-unconfirmed.md#not-reproduced). An offer left
unanswered ends the session with the other failures (see [Liveness](#the-stream)).

### The stream

- **RTP.** Payload type 100, with a one-word header extension under profile
  `0x9301` or `0x9311` holding the picture's packet count and a frame counter.
  Its second byte is bits: `0x01` when the count and the counter follow, `0x10`
  on a picture the Mac keeps for an acknowledgement, and `0x20` on a refresh
  picture (below), as in `0x9331`, which came on every refresh picture and on
  nothing else (virtual Mac, macOS 26.7.1, 2026-12-28). The refresh bit is all zDesk reads of it. The marker bit ends a picture. RFC 7798 packetization:
  single NAL units, aggregation packets, fragmentation units. A stream of
  four tiles differs: see [In strips](#in-strips).
- **HEVC.** Range Extensions profile, 8-bit 4:4:4, full-range BT.709 matrix, sRGB
  transfer, Display P3 primaries, with wavefront parallel processing
  (`entropy_coding_sync_enabled_flag`) and no HEVC tiles, whatever
  `tilesPerFrame` is. The parameter sets name a level by the display's size, not
  the picture's, and above what the picture needs: level 5.0 (`hev1.4.10.L150.BE.8`)
  at 1440×900 and 1600×1000, Main tier 5.1 (`L153`) at 2880×1800, whole or in
  strips, and High tier 5.1 (`H153`) at 3840×2160, the largest the virtual display
  makes, where each strip is 3840×544 (virtual Mac, macOS 26.7.1, 2026-12-28).
  The page asks its decoder about that largest string once, at load
  (`frontend/src/appleMedia.ts`); Chrome 159, in hardware only, and Safari 27 on
  the virtual Mac decoded the 4K strips under all three strings alike
  (2026-12-28). The browser decodes it, in its own decoder or the page's
  software one; a unit it fails to decode brings a keyframe request.
- **Rate.** A picture goes out when the screen changes, at most once per refresh
  of the virtual display. Under a full-screen animation, a 60 Hz display sent
  about 57 pictures a second, with the `0x1c` 60 fps flag or without it, and the
  Mac logged `viewer set refreshRate 60` either way, and `encode frame rate 60`,
  its encoder's capability rather than the stream's setting.
  A 30 Hz mode sent 30 a second, across resizes, and logged `viewer set
  refreshRate 30` (virtual Mac, macOS 26.7.1, 2026-12-28).
  zDesk asks for 30 Hz, because the browser is sent 30 frames a second and
  every picture has to be decoded whether it is shown or not. A still screen
  sends repeats for some 20 s after each change, as many as the stream does not
  drop, and then nothing
  ([Repeats of a still screen](#repeats-of-a-still-screen)), while the Mac's
  sender reports go on (virtual Mac, macOS 26.7.1, 2026-12-28). The receiver's
  debug log reports the pictures a second every 10 seconds.
- **Receiving.** The Mac sends each picture as one burst at the link's speed,
  and the burst outruns a socket's default receive buffer however promptly it is
  read. At 3200×2000, over video with two display changes, a receiver with
  Linux's default buffer lost 3.1% of the picture's datagrams, and one with 4 MB
  none (virtual Mac, macOS 26.7.1, 2026-12-28); a lost keyframe fragment can
  leave a display without its first picture, which ends the session. zDesk asks
  for 4 MB on the video's socket. Linux grants no more than `net.core.rmem_max`,
  and the log warns when it grants less.
- **SRTP.** AES-256 counter mode with an HMAC-SHA1-80 tag, keyed by RFC 3711 from
  the 46-byte masters in the offer. Received packets use the server-to-viewer
  key; this side's SRTCP uses viewer-to-server. The Mac's own reports are SRTCP
  under its key: a sender report on each leg once a second, media or not
  (virtual Mac, macOS 26.7.1, 2026-12-28), authenticated for liveness and never
  decrypted. An authentic packet no newer
  than one already received, a duplicate or a straggler, is dropped on both
  legs.
- **RTCP.** The viewer sends a receiver report on both legs every second. A PLI or
  FIR brings an IDR with the next frame the Mac's capture hands its encoder: on a
  screen still sending repeats that is within about a tenth of a second, and on
  one past its repeats it waits for the screen's next change (virtual Mac, macOS
  26.7.1, 2026-12-28). zDesk's request again every 500 ms, below, covers the
  wait. Besides sender and receiver reports, the
  Mac accepts a compound packet that starts with PT 192, 193, 204, 205 or 206.
  - **The Mac reads a datagram only from the viewer's SSRC.** The sender SSRC
    of its first packet must be the one the viewer's video offer names; a
    datagram naming any other, the Mac's own stream SSRC included, is dropped
    before its packets are read, and nothing is logged. This holds for every
    report and request, `RCTL` among them. Only the first packet is checked:
    the rest of a compound packet is read whatever SSRC it names (virtual Mac,
    macOS 26.7.1, 2026-12-28). A PLI sent in the clear is dropped the same way.
  - **The Mac does not retransmit.** Every stream it configures has
    retransmission off. It reads a Generic NACK (PT 205, FMT 1) from the
    viewer's SSRC and resends nothing: it resends a packet only while the
    round-trip time it holds for the picture leg is under 200 ms, and that time
    stays at the 250 ms it starts from. Nine NACKs of 17 packets each, in a
    session of four strips, brought no packet a second time, and the Mac logged
    that round-trip time throughout (virtual Mac, macOS 26.7.1, 2026-12-28).
    `RCTL` and receiver reports with report blocks did not move it either
    (virtual Mac, 2026-10-14). zDesk sends no NACK.
  - **The Mac drops a keyframe request made too soon.** It keeps the time of the
    last keyframe request it accepted and discards a PLI or FIR that comes
    sooner after it than a least gap: 1 s for a stream of one tile, 10 ms for
    one of more. It logs
    `Request key frame too soon, discard` and sends nothing, and nothing later
    makes up for the request. Several requests in one datagram therefore bring
    one keyframe, and the rest are discarded so (virtual Mac, macOS 26.7.1,
    2026-12-28).
  - **AVConference's FIR** has two forms, chosen by a per-stream setting: RFC
    5104's (PT 206, FMT 4) and its own PT 192. The PT 192 form is the sender's
    SSRC and a list of 16-bit values, not RFC 2032's FIR, which is what a
    published description calls it. The list may be empty: `80 c0 00 01` and
    the viewer's SSRC bring an IDR as a PLI does, with one tile and with four
    (virtual Mac, macOS 26.7.1, 2026-12-28).
    A published description sends the same packet with the Mac's stream SSRC
    and reports an IDR for it; the Mac drops that packet as above, and the IDR
    came from the FIR and PLI the description sends in the same datagram.
  - **A loss can be mended without a keyframe.** The viewer acknowledges each
    picture it has whole, with an APP packet alone in its datagram whose name
    is the number 5 and whose four bytes are the picture's RTP timestamp, and
    the Mac's encoder keeps the newest acknowledged picture as a long-term
    reference. After a loss the viewer asks with payload-specific feedback of
    format 2 (PT 206) carrying the stream's width and height as two `u16`s
    after the two SSRCs; the Mac takes its own size in their place, and only a
    PT 192 request is checked against its size. The Mac answers with a refresh
    picture: an ordinary picture predicted from the acknowledged one, marked by
    the header extension's refresh bit, which a decoder that kept every acknowledged picture goes on
    from. The pictures between the loss and it predict from what was lost. A
    PT 192 request naming the size brings the same refresh picture. The refresh
    picture came at a few hundred bytes where a PLI's and a FIR's IDR came at
    hundreds of KB, and a stream whose dropped pictures were each answered by
    one decoded with no error (virtual Mac, macOS 26.7.1, 2026-12-28).
    Without an acknowledged picture the same requests bring an IDR, and a
    smaller one than a PLI's or a FIR's: under half of theirs, on a detailed
    1600×1000 display (virtual Mac, macOS 26.7.1, 2026-12-28). The first
    refresh request of an acknowledged stream also brought an IDR, for a reason
    [not established](apple-vnc-889-unconfirmed.md#seen-not-established). The
    request is subject to the least gap above. A PLI, a FIR and an empty PT 192
    bring an IDR whatever was acknowledged.
  - **zDesk acknowledges every HEVC picture that it hands on,** a strip's by
    its decoding order number
    ([Repeats of a still screen](#repeats-of-a-still-screen)), and in a stream
    of one tile, after lost packets, asks for a refresh and drops pictures
    until the marked one or an IDR. A browser decoding a passed stream across
    a refresh has not been watched.
  - **zDesk sends a PLI** where whoever is shown the stream has nothing left
    to predict from: when a stream starts without an IDR (the first packets
    can arrive before the socket is bound), when a display comes back into
    view, when the browser's link falls 15 behind, which it warns about, and
    when the browser has to start over. It
    sends either request again every 500 ms until a picture it can go on from
    arrives, since the Mac may have dropped it and a still screen sends
    nothing else to show that. It also sends the rate reports described under
    [Rate control](#rate-control), every 50 ms on the picture's leg, as Apple's
    viewer does.
- **Liveness.** The `SetEncodings` naming 1010 owes message 1 within 10 s, and so
  does a display that has settled without one. Every offer owes its answer, its
  display's first picture, or the Mac's word that it sends none
  ([In strips](#in-strips)), and the first sound packet within 10 s, and the running
  stream an authentic
  packet, SRTP or SRTCP, on each leg every 48 s, 16 of Apple's 3-second
  timeouts. Apple's viewer times each leg from the last RTCP packet it
  received, not from pictures, which a still screen stops, and disconnects
  after more than two timeouts at the start and 16 in a running stream. The Mac
  itself never ends a stream for packets that stop coming from the viewer: its
  own timeout only logs. The Mac's
  once-a-second reports keep both legs alive, and the sound leg also sends a
  packet every 10 ms whether or not anything plays (virtual Mac, macOS 26.7.1,
  2026-12-28). Past any of them, the
  session ends, as it does when the Mac refuses the offer (message 3)
  and when the receiver fails, on a socket error or a browser link
  that stops. A display change stops the stream and owes nothing
  until its own offer, except the answer to an offer still out. When the Mac
  names its ports and nothing arrives on a leg within 5 s of its start, the log
  names the port and the likely firewall or NAT. A running stream whose packets
  stop is noticed only by the 48 s above, or at the next offer's 10 s wait: with
  the Mac's UDP dropped on the gateway's host, the session ended 10 s after the
  next offer, with the firewall-or-NAT message (2026-12-28).


#### In strips

Offered `tilesPerFrame` 4, as Apple's viewer offers it, the Mac answers 4 and
sends the display in four strips. Seen on the virtual Mac, at sizes from
1280×800 to 3840×2160 (macOS 26.7.1, 2026-12-28). The Mac's own count for Screen Sharing is 4, a constant that
neither the display's size, the Mac's hardware nor the codec enters, and it answers the
lesser of that and the offer's (virtual Mac, macOS 26.7.1, 2026-12-28):

| Offered `tilesPerFrame` | The Mac's answer | What it sends |
|---|---|---|
| 4, or more (5, 8, 9 and 16 seen) | 4 | Four strips |
| 2 or 3 | The same | That many strips, each under an SSRC of its own |
| 1, or the field left out | The field left out | One picture of the whole display on the one SSRC |
| 0 | No answer, and the media stream's error message | Nothing |

Offered 4, the Mac never answers or sends fewer, whatever the display.

- **The strips.** Each is the display's whole width and a quarter of its
  height, in whole rows, rounded up to a multiple of 16: 208, 240, 256 and 272
  rows for displays of 800, 900, 1000 and 1080. They lie top to bottom a
  strip's height apart, so the last runs past the display's last row, and what
  it holds there is not picture. The parameter sets give the strip's size and
  declare no cropping of its rows; a width that is not a multiple of 16 is
  coded to the next one and cropped, a 1334-wide strip as 1344 (virtual Mac,
  macOS 26.7.1, 2026-12-28).
- **A height one to three rows over a multiple of 64 is cut short.** The
  quarter is rounded down before it is rounded up to 16, so the strips of an
  834-row display are 208 rows and those of a 1730-row one 432, and the four
  end two rows above the display's last. A viewer that expects 224 or 448
  there takes none of the pictures for the display's.
- **One SSRC a strip.** A strip's pictures come under the display's SSRC plus
  the strip's number, from 0, on the display's port and under its key, each
  SSRC with sequence numbers of its own, and so a rollover counter of its own.
  The strips of one frame share its timestamp and the header extension's frame
  counter, and the marker bit ends each strip's picture (virtual Mac, macOS
  26.7.1, 2026-12-28).
- **A display too low for four strips gets no picture.** The Mac's encoder
  takes the count as it was negotiated and does not lower it for a display too
  low for it: it cuts each strip from the frame at the strip's number times the
  strip's height, and refuses a strip whose first row would lie past the
  frame's last. A strip is a quarter of the height rounded up by at most 15
  rows, so that can happen only under 180 rows, far below the least display
  Apple's viewer and zDesk ask for, 800×600 points
  ([The High Performance virtual display](#the-high-performance-virtual-display)).
  The gateway raises a size under 800×600 points to it, so such a display never
  comes in a session.
- **A picture the Mac withholds is said only in its reports.** A stream that
  sends pictures reports as a sender (RTCP type 200); one that has sent nothing
  reports as a receiver (type 201). At every supported size the picture's leg
  sent only sender reports, behind a still screen too (virtual Mac, macOS
  26.7.1, 2026-12-28); a receiver report from a working stream behind a still
  screen is [not confirmed](apple-vnc-889-unconfirmed.md#not-reproduced).
- **zDesk takes the Mac's word.** It offers four tiles at every size and
  holds no list of heights. A receiver's report on a display's leg, from a
  stream that has brought no picture of the display since its offer and has
  not reported as a sender since it either, is the Mac withholding it. A
  receiver's report speaks only of the second before it, so a stream that
  reported as a sender and then as a receiver sent pictures that were lost on
  the way, and is held to the 10 s like any other. For a withheld display
  the session stays open where a missing picture would end it
  ([Liveness](#the-stream)), the gateway sends `pictureWithheld`, and the page
  says "No picture at this size" in the place of "Screen not available" and
  suggests another size, and the HEVC to a session passing the H.264 to a
  browser that takes the HEVC as well, naming
  no direction to resize in: the one case seen at a supported size was a
  physical Mac's whole H.264 of a display with an odd side (2026-10-19), which
  a session passing the H.264 no longer asks for
  ([The Mac's H.264](architecture.md#the-macs-h264)). It lifts at the display's next offer, which a resize
  brings, at a picture, or at a sender's report. The leg still owes its
  reports.
- **Only what changed.** A frame carries the strips that changed and no
  others: under a moving pointer and a clock, acknowledged, the clock's strip
  came in every frame and the others only where the pointer passed (virtual
  Mac, macOS 26.7.1, 2026-12-28). Nothing in a packet says how many strips a
  frame has.
- **One HEVC stream.** The strips share one set of parameter sets and one
  decoding order (virtual Mac, macOS 26.7.1, 2026-12-28, as each point of this
  list below it).
  Every packet carries a 16-bit decoding order number, which counts each
  strip's picture across all four SSRCs without a gap, and a picture's order
  count is its place in that order. Merged in that order the pictures decode
  as one stream of strip-sized pictures, which is how the page decodes them:
  one decoder, the browser's or the page's own, each picture placed by the
  strip number the gateway passes it with.
- **Strips predict from each other at a keyframe.** A keyframe is an IDR of
  strip 0 followed by an intra picture of each other strip, not an IDR, at
  the same timestamp, and strips name each other's pictures as references.
  Strip 1 decoded on its own failed to the end of a capture that decoded clean
  as one stream. Four decoders, one a strip, do not decode it.
- **The numbers are not laid out as RFC 7798 says.** An aggregation packet has
  one `DONL`, after the payload header, and no `DOND` between its units. Every
  fragment of a fragmented unit has the `DONL` after its FU header, not the
  first fragment alone.
- **No refresh pictures.** The parameter sets declare no long-term reference
  pictures (`long_term_ref_pics_present_flag` 0), which is what a refresh
  predicts from in a stream of one tile, though a stream of one tile declares
  none either and its refresh pictures work. A PLI sent as SRTCP brought the
  keyframe above; one sent in the clear brought nothing.
- **zDesk takes any gap as the loss of everything since the last keyframe.**
  A packet missing from one strip's sequence, or a picture missing from the
  decoding order, drops every strip's pictures until strip 0's next IDR, and a
  PLI asks for it. It asks for no refresh, and acknowledges each picture it
  hands on, which is what stops a strip's repeats of a still screen
  ([Repeats of a still screen](#repeats-of-a-still-screen)).
- **The display is shown a frame at a time.** Nothing in a strip says how
  many its frame has, so the gateway holds the latest strip until the next
  frame's first strip arrives, the fourth strip of the frame is taken, or 8 ms
  pass with no strip, and passes it on marked as its frame's last: the Mac
  codes a frame's strips one after another, and they came in order, strip 0 to
  strip 3, in every frame (virtual Mac, macOS 26.7.1, 2026-12-28).
- **A passed stream is in strips too.** Each strip goes out as a unit of its
  own, in the decoding order, under the display's size, with its number and
  whether it is the last of its frame, decided by the strip that follows it or
  the wait above, and the page puts the display together and shows
  it at each frame's last strip: in its own decoder, where the browser's own
  refuses the HEVC, and otherwise from the pictures the browser's
  `VideoDecoder` outputs, one a strip, each drawn whole under a clip of the
  display: WebKit's canvas reads no source rectangle of a `VideoFrame`, a
  decoded one or one made from a canvas, and a last strip cut by one came
  squeezed, with the rows past the display in it, where Chrome honoured the
  rectangle (Safari 27 and Chrome 159 on the virtual Mac, 2026-12-28).
  A probe can ask for one tile instead (`Choices::whole`)
  ([Apple's media stream, passed through](architecture.md#apples-media-stream-passed-through)).

#### Repeats of a still screen

A still screen is not silent. After any change of the screen, the Mac's
capture hands its encoder the unchanged frame again, about 18 times a second,
until it has spent a fixed count of 300 such idle frames, some 20 s, and then
hands it nothing until the screen next changes. Each idle callback reuses the
last captured frame and marks it as a repeat. The count is the capture's own
default, not a limit negotiated with the viewer, and no offer or RTCP message
changes it. What goes out of the repeats is the encoder's to decide, and it
decides by the tile count. Read from the Mac's transmitter and encoders, and
measured on the virtual Mac at 1440×900 under a full-screen still page, from
the encoder's statistics, which the Mac logs once a second (macOS 26.7.1,
2026-12-28):

| The stream | Repeats sent |
|---|---|
| H.264, one tile | about one a second, each a few hundred bytes |
| HEVC, four strips, not acknowledged | every one, all four strips, refining to quantizer 6, for the 20 s |
| HEVC, four strips, acknowledged by their timestamps | the same as not acknowledged |
| HEVC, four strips, each strip picture acknowledged by its decoding order number | none, from a few seconds after the change |

- **A dropped repeat still counts as encoded in the Mac's statistics.** The
  encoder produces no coded picture for it, but its callback increments the
  encoded count and then the dropped count. Thus one-tile H.264's roughly 18
  encoded frames and one transmitted frame a second mean that about 17 were
  discarded before a picture existed; `Tx_fps`, not `Enc_fps`, says what left
  the encoder.
- **One tile drops them on a clock.** A repeat, with no keyframe or refresh
  owed, is dropped while the last picture sent came at a quantizer of 22 or
  finer and is under a second old; after a second one goes out. Nothing the
  viewer sends enters it.
- **Strips drop them once acknowledged.** A strip's repeat is dropped only
  when the strip's last picture sent came at a quantizer of 22 or finer, four
  of its repeats have gone out, and one of its pictures has been acknowledged;
  then all but one in a thousand are. Only a repeat actually sent below
  quantizer 23 is kept as a candidate whose acknowledgement can arm this drop.
  Unacknowledged, every repeat goes out, and the strips go on refining, to a
  quantizer of 6.
- **A strip is acknowledged by its decoding order number.** With more than one
  tile the Mac files each picture that asks to be acknowledged (the header
  extension's `0x10` bit) under its 16-bit decoding order number, not under its
  RTP timestamp, which the four strips of a frame share. The acknowledgement is
  the APP packet of [The stream](#the-stream) with the number, zero-extended,
  where one of one tile has the timestamp. One carrying the timestamp matches
  nothing and is dropped. Apple's viewer acknowledges each tile picture it
  decodes, by what the Mac filed it under.
- **An acknowledged still screen settles coarser** than the quantizer-6
  picture that unacknowledged strips refine the same screen to: its repeats
  stop once a picture of quantizer 22 or finer has gone out.
- **H.264 strips cannot be acknowledged.** The H.264 encoder asks with the
  LTR-specific token, but the transmitter reads only the ordinary token. None
  of the packets therefore carries the
  `0x10` bit or has its token registered, so nothing matches an
  acknowledgement, by either value; the reverse path has the same mismatch
  between LTR-specific and ordinary acknowledgements. The same encoder mode
  leaves one short-term reference, so each strip picture predicts from the
  picture before it in the decoding order, another strip's, and a repeat is
  coded mostly intra. One whole H.264 picture is the viewer-side escape.
- **zDesk acknowledges each HEVC strip picture it hands on by its decoding
  order number,** as it acknowledges a picture of one tile by its timestamp,
  and offers the H.264 one tile, whose repeats the Mac drops on its clock.

### Rate control

This is High Performance's automatic media-stream control, not the **Adaptive**
quality choice in Standard mode. Every measured High Performance video
configuration, including Apple's viewer's, enables rate adaptation; its audio
configuration does not. The viewer offers no setting for it.

The Mac's encoder follows a rate controller on the Mac that works from the
viewer's reports alone. Its target moves between a floor of 20 Mbit/s and a
ceiling of the offer's bitrate entries, capped at 60 Mbit/s. The floor and the
60 Mbit/s ceiling are fixed by the Mac's screen-sharing video profile. The Mac
sets the stream's least bitrate from that profile alone, with nothing of the
offer, so no offer field lowers the floor; it sets the most as the lesser of
the profile's 60 Mbit/s and the offer's entry. An entry can only lower the
ceiling, and nothing the viewer sends raises it. The controller's targets are
steps of a fixed table: the floor is its step at or above 20 Mbit/s, 20,771
kbit/s, and the highest target is 58,448 kbit/s, the top of the table for this
mode, with 24,080, 27,915, 32,362, 37,517, 43,493 and 50,421 between. The
daemon logs the controller's state every 5 s: target, cap, measured bitrate,
round-trip time, one-way delay and loss (virtual Mac, macOS 26.7.1,
2026-12-28).

- **The target is a bound.** It is the most the encoder may spend, not what
  the stream carries, and the floor is the lowest target, not the lowest rate.
  What the stream carries follows how much of the screen changes: a picture
  goes out only when something does ([The stream](#the-stream)), and codes
  only what changed. A screen with little movement, typing or a small
  animation as much as a still one, comes far under a target of 20 Mbit/s or
  more, and so did full-screen page animations, coded at the encoder's least
  quantizer; full-screen video spent the whole target (virtual Mac, macOS
  26.7.1, 2026-12-28). Whether a full-screen animation reaches the target is
  [not confirmed](apple-vnc-889-unconfirmed.md#not-reproduced).
- **The report.** An RTCP APP packet named `RCTL` with a 20-byte payload, sent
  on the picture's leg as SRTCP. It must be the only packet in its datagram: the
  Mac rejects one inside a compound packet as a bad APP packet, and its target
  then stays at the floor (virtual Mac, macOS 26.7.1, 2026-12-28). The payload is
  big-endian:

  ```text
  +0  u8   0x85
  +1  u8   0
  +2  u16  4, the payload's length in words after this field
  +4  u16  echo: the RTP timestamp of the newest picture's first packet >> 8
  +6  u32  zero
  +10 u16  milliseconds since that packet arrived
  +12 u16  the viewer's clock, in 1/1024 s
  +14 u16  one-way relative delay, seconds x 8192, at most 0xffff
  +16 u16  bursty loss, at most 15 (top 4 bits) | picture packets received
           before that packet, mod 4096
  +18 u16  bandwidth estimate, kbit/s
  ```

  Apple's viewer sends 0 in the second byte (Apple's code for macOS 26.7.1,
  read 2026-12-28). Read from the code, the Mac decodes that byte as a delay in
  20 ms units and leaves it out of what it hands its rate controller. The echo,
  the hold time, the clock, the one-way delay, the loss and count, and the
  bandwidth estimate all reach the controller.

- **The echo.** The Mac keeps a history of what it sent keyed by the picture
  leg's 24 kHz RTP timestamp shifted right by 8, about 94 entries a second, and
  takes the round-trip time from the echo and the hold time after it. An echo
  that matches nothing logs a missing send-history element and leaves the
  controller without a round-trip time or a measured bitrate, though the target
  still climbs. The received count is a running one: a count per report reads
  as total loss (virtual Mac, macOS 26.7.1, 2026-12-28).
- **What moves it.** Three fields: the one-way delay, the bursty-loss field and
  the bandwidth estimate. With the delay low, the target rose from the floor to
  the top tier by tier within a second of the first report. A delay held
  constant or growing walks it down: 300 ms held it at the floor from the
  start, and after a clean start walked it down a tier every 2 s to the floor,
  the encoder following each step. A bursty loss above 4 walks it down a tier a
  report, to the floor within a third of a second; one of 1, 3 or 4 moves
  nothing. The bandwidth estimate is a ceiling, down to the floor: the target
  steps down a tier every 2 s while the estimate is below the next tier up, so
  an estimate of 30,000 kbit/s settled it at 27,915 and one of 10,000 or 2,000
  took it to the floor. Once each stopped, the target climbed back a tier
  about every 2 s to the top (virtual Mac, macOS 26.7.1, 2026-12-28).
- **A delay that slowly falls does not move it.** A delay of 370 ms drifting
  down by about a millisecond a second left the target at the top. That is
  what the receiver's delay below reports for a queue standing at a
  bottleneck, its long average creeping toward the lag, so on a link shaped to
  30 Mbit/s, reports carrying the delay alone, with no loss and an estimate
  that never binds, let the target go back to the top and hold, while the
  encoder sent more than the link carried and the link dropped the rest
  (virtual Mac, macOS 26.7.1, 2026-12-28).
- **What does not move it.** Loss in the received count does not, nor the
  link's own loss. A count reporting 44% lost for 30 s, or 30% for two minutes,
  and 40% of the picture's datagrams dropped on the way left the target at the
  top, though the controller showed the loss. A TMMBR asking for 2 or 30 Mbit/s
  changed nothing and was not answered (virtual Mac, macOS 26.7.1, 2026-12-28).
- **Nothing takes it below the floor.** Read from the code, the controller
  stops at the floor on every way down: a growing delay, a bursty loss, a low
  bandwidth estimate or a loss event. A delay reported from the browser rather than the gateway would
  therefore move the target only while the browser's link carries more than
  about 21 Mbit/s. Only the offer's entry takes the stream lower, and it holds
  for the whole stream it offers, as below.
- **Without reports it stands still.** The controller computes a new target
  only when a report arrives; receiver reports do not count. Reports stopped
  mid-session left the target where it was, at the top for 30 s, and at
  32,362 kbit/s for 45 s when they stopped while a reported delay was walking
  it down, and the rest of the controller's state with it; the encoder went on
  at that target. It neither recovered nor fell to the floor (virtual Mac,
  macOS 26.7.1, 2026-12-28).
- **The receiver's delay.** Apple's receiver takes one sample per picture newer
  than the last, from its first packet: the lag is the packet's arrival, in whole
  milliseconds, less its RTP timestamp at 24 kHz, both counted from the stream's
  first picture, so no clock is shared with the Mac. The Mac's stream runs at
  24 kHz against the receiver's clock (Mac mini, macOS 27.3.1, 2026-12-28). A
  short average (0.9 of itself, 0.1 of the lag) follows the lag and a long one
  (0.9999 and 0.0001) settles on its floor, both starting at the second
  picture's lag; the delay reported is the short less the long, and when that
  goes negative the long one takes the short one's value and the delay is 0. A
  lag more than 30 s from either average is discarded, and more than 30 in a row
  start the estimate again from the next picture, unless a gap in the pictures
  comes with one: an interval more than ten times the average. It is the delay
  of a queue building between the sender and the receiver's socket, and nothing
  after the socket enters it (Apple's code for macOS 26.7.1, read 2026-12-28).
- **The bursty loss.** A picture packet whose sequence number is ahead of the
  highest seen by more than one counts the numbers it skipped as a run lost; one
  older than the highest, or a duplicate, counts nothing, so a packet that
  arrives late does not take its loss back. The report carries the longest run
  since the last report, at most 15, and each report starts it again (Apple's
  code for macOS 26.7.1, read 2026-12-28).
- **The bandwidth estimate.** Apple's viewer times one picture's packets as a
  train. A probe opens at a fragment of a NAL unit, a sequence parameter set (of
  the HEVC's parameter sets only that one) or the Mac's own probe packet, and
  goes on through the rest of that picture's packets; its sample is the bytes
  after its first packet, as received, over the time from the first to the
  last, once they are more than 250. A probe comes at most every 2 s from the
  end of the last. Samples are capped at 60 Mbit/s. The first becomes the
  estimate, at least 100 kbit/s. One within 200 kbit/s of the estimate, and
  between half of it and half as much again, moves it a tenth of the way; three
  in a row further above it, or further below, replace it with their mean, and
  a change of direction starts the three again. A train shorter than 8 ms counts
  only from the third such in a row. The report carries the estimate in kbit/s
  rounded down to a multiple of 8, one more when the last sample moved it a
  tenth of the way, and 0 before the first sample (Apple's code for macOS
  26.7.1, read 2026-12-28). A picture's packets leave the Mac as one burst, so
  behind a slower link they queue and the train reads the link's rate; over a
  LAN it reads more than 60 Mbit/s and the estimate settles at 60,000, under
  which the target held the top tier (Mac mini, macOS 27.3.1, 2026-12-28).
- **Which entry is the ceiling.** Each bitrate entry of the offer names, as
  bits of its third field, the connections and modes it applies to. Screen
  Sharing's stream matches one of Apple's entries, the 60 Mbit/s one whose
  third field is 262144; the 100 Mbit/s entry is for another mode, which is why
  offering more raises nothing. Lowering that entry, or every entry, to a cap
  makes the cap the ceiling, as measured at 40, 15 and 8 Mbit/s. Deleting it
  leaves a ceiling of 0, even with a 40 Mbit/s entry for other connections
  left: the encoder is given a bitrate of 0, fails every frame, and no picture
  comes (virtual Mac, macOS 26.7.1, 2026-12-28).
- **Below the floor.** An offer capped under 20 Mbit/s pins the controller at
  its floor, and the encoder runs at the cap whatever is reported: a video
  under an 8 Mbit/s cap came at about 8 Mbit/s with a delay of 0 and of 300 ms
  alike (virtual Mac, macOS 26.7.1, 2026-12-28).
- **Four strips can carry twice the target.** The encoder spaces a frame's
  strips 1/(4 × the stream's frame rate) apart in time, and charges bits by the
  time they span. With `0x1c` bit 0 clear the stream's frame rate is 30, so on
  a 60 Hz display the four strips span 25 ms of a frame captured every 17 ms,
  and under a screen that changes everywhere (a text flood) the stream ran at
  about twice its target under an 8 and a 15 Mbit/s cap, and against the top
  tier. One tile held its target. With bit 0 set, as zDesk sends it, the frame
  rate is 60 and the strips span 12.5 ms: four strips held the top tier, but
  ran a fifth over an 8 Mbit/s cap with the encoder's quantizer at its coarsest
  (virtual Mac, macOS 26.7.1, 2026-12-28). zDesk's 30 Hz display captures no
  faster than the stream's frame rate.
- **zDesk.** It offers Apple's entries unchanged and reports as Apple's viewer
  does: `RCTL` every 50 ms once a picture has been assembled, with the delay,
  the bursty loss and the bandwidth estimate made as above from when the
  receiver reads each picture packet, and all of them starting again with each
  stream's SSRC. A packet's size is its RTP packet as received, header included
  and authentication tag left out. Each strip's SSRC numbers its own packets,
  so the loss follows each strip's on its own. What the browser's link does, the
  passed stream's queue answers, not the Mac's controller.
- **A congested link.** With the Mac mini's picture UDP shaped on the gateway's
  side to 30 Mbit/s (a token bucket of 8 KB, 400 ms of queue) under a
  full-screen noise video, reports of the delay alone, with no loss and an
  estimate of 60,000, let the target go back to 58,448 and hold: the link
  dropped about half the packets and the picture stopped for 40 s and more. With
  the loss and the estimate as above, the estimate read about 29,000 kbit/s, the
  target settled between 24,080 and 32,362, and the link dropped nothing. A
  32 KB bucket, which lets the start of each picture through at the LAN's speed,
  made some samples read 39,000 to 49,000: the target climbed past the link for
  a few seconds each time, the link dropped packets and the picture paused, and
  the next samples took it back down. Shaped to 20 Mbit/s, below the floor, the
  target went to 20,771 within 10 s, where the noise came at about 14 Mbit/s,
  under the link (Mac mini, macOS 27.3.1, 2026-12-28).
- **Apple's viewer.** It offers four tiles, sends `RCTL` every 50 ms, and
  acknowledges each decoded tile picture
  ([Repeats of a still screen](#repeats-of-a-still-screen)). Its video
  configuration enables rate adaptation and its audio one does not. Its
  bandwidth estimate is not fixed: viewing the virtual Mac over a LAN, it
  reported about 30 Mbit/s as a session opened, which walked the target down,
  and then 60,000 kbit/s, under which the target sat at the top tier (Apple's
  viewer on the Mac mini, macOS 27.3.1, 2026-12-28). Its session was encrypted,
  so its reports were not read: the layout above comes from AVConference's code
  that builds and parses them, confirmed by a probe whose reports the Mac took as
  it takes the viewer's. This happens whenever High Performance runs; it is not
  selected by a quality control.

These are the virtual Mac's measurements, with synthetic reports except where
a shaped link is named, and the Mac mini's where it is named.

### The sound

- **Codec.** AAC-ELD (MPEG-4 object type 39), whatever the offer lists: an
  offer with AAC-ELD removed, or with only AMR-NB and EVS left, was agreed and
  streamed AAC-ELD anyway, and the answer lists the Mac's own codec entries,
  not the offer's. 48 kHz stereo, one 480-sample access unit per RTP packet
  (10 ms), payload type 101, at most 320 kbit/s. The decoder is configured out
  of band with AudioSpecificConfig `F8 E6 50 00`: object type 39, 48 kHz,
  stereo, 480-sample frames, no SBR, no resilience tools (virtual Mac, macOS
  26.7.1, 2026-12-28).
- **What the offer decides.**
  - **The payloads.** The codec list does not choose the payload; field 4 of the
    offer's audio stream does. That field is a bitmask of the RTP payload types
    the viewer takes, one bit each. `0x1000` is 101, and the Mac's screen-sharing
    sound prefers 101. Apple's viewer sends `0x5E7F` (24191), and so does zDesk.
    Without the `0x1000` bit the Mac picks another payload and sends no sound,
    though the offer is answered and the picture streams (virtual Mac, macOS
    26.7.1, 2026-12-28).
  - **Not the rate.** The rate is the Mac's own: its screen-sharing sound
    configuration sets 320,000 bit/s whatever the offer says.
  - **A published description** reads field 4 as a bitrate the Mac picks a tier
    from. It is not one.
- **Decoder.** The gateway does not decode AAC-ELD: it passes every unit as it
  came, in every session, and the browser decodes it (`src/aac_eld.rs` holds
  the configuration it is told).
  Chrome 159's WebCodecs, on macOS and on Windows, and Safari 27.0 on macOS
  decoded all 3450 units of a capture as `mp4a.40.2` with the bare
  AudioSpecificConfig above as the description. Both refuse `mp4a.40.39`, and
  both fail the same AudioSpecificConfig inside an MPEG-4 ES_Descriptor
  (`03 18 00 01 00 04 13 40 15 00 18 00`, eight zero bytes, `05 04 F8 E6 50 00`),
  Chrome at configure and Safari at every unit. Every browser's
  `isConfigSupported` says yes to both descriptions, the one it cannot decode
  included. Firefox 153 on Linux says yes to the bare AudioSpecificConfig and
  then produces no sound from it, without an error, and fails the ES_Descriptor
  with an `EncodingError`: it plays a session without sound. FFmpeg's native
  `aac` (libavcodec 63.24) decoded the capture cleanly at the same levels as
  Chrome and Safari (2026-12-28). How an earlier Safari read the configuration
  is [not confirmed](apple-vnc-889-unconfirmed.md#not-reproduced). The page
  decodes one of the Mac's units in the bare form and then in the
  ES_Descriptor, and keeps the first that produces sound.
- **Onward.** Each unit goes to the session's audio bridge as it came, and from
  there on `/ws/audio` to a browser that has the socket open, behind an
  `audioFormat` naming `mp4a.40.39` and the AudioSpecificConfig. A muted
  browser has no socket open, and nothing is sent or decoded for it.
- **Authentication.** Every packet is authenticated with its leg's own
  server-to-viewer key before it is decrypted, and the reports that keep the leg
  alive go out as SRTCP, as on the picture's leg. v0.0.249, which also decoded
  this sound, stripped the tag unread and sent plain RTCP.
- **Display changes.** A change stops the sound with the picture, and the next
  offer restarts both under new SSRCs on the same ports (virtual Mac, macOS
  26.7.1, 2026-12-28). The receiver carries on across it.
- **Judge sound on a physical Mac.** The virtual Mac is laggy whenever it plays
  sound, and under Apple's own viewer a looping tone at a 2x display went
  distorted after about a minute and then silent (virtual Mac viewed from a
  physical Mac, 2026-09-25). So sound quality, performance and long sessions are
  judged on a physical Mac. Whether zDesk's own stream fails the same way is
  [not confirmed](apple-vnc-889-unconfirmed.md#not-reproduced).

### RFB while the stream runs

The Mac keeps answering `FramebufferUpdateRequest`s with RFB pixels for the region
asked for, and pushes them unrequested inside the armed `AutoFrameBufferUpdate`
region.
From its opening `SetEncodings`, zDesk names the media stream first and polls
and arms one pixel (below).
That still brings every cursor shape and layout, and no pixels: moving over a
TextEdit window brought each cursor shape in full once and then by its id, and
not one pixel rectangle, through a login at the Mac too (virtual Mac, macOS
26.7.1, 2026-12-28). A rectangle that does come is stepped over.

The first `SetEncodings` lists the media stream first and is held for the whole
session, as Apple's viewer lists it. Apple's viewer sends that same list again
after every answer, and the Mac sends the layout again for each; zDesk does too,
with no offer out. Like Apple's viewer, zDesk sends no `SetPixelFormat` before
the first layout, and then one at every layout, at depth 32, ahead of its
`AutoFrameBufferUpdate`. The Mac forces an update of the whole screen for each,
which it serves with no pixels to a viewer preferring the media stream; zDesk
holds it while a display change is out, and the answering layout sends it. The
Mac's
preferred codec is the first it knows in the list, and its framebuffer sender
sends no pixels to a viewer whose preferred codec is the media stream: cursor
shapes, layouts and message 1 still come. That keeps the Mac's two framing
threads apart. Its sender frames updates under a lock, and the thread that reads
the viewer's messages frames the answer to an offer without it; a record from
each at once fails the record layer's integrity check and ends the session,
one of the two carrying the other's number. A probe that listed zlib ahead of
the media stream and asked for the whole display just before an offer met it
in 2 offers of 16, the update's record carrying the answer's number (virtual
Mac, macOS 26.7.1, 2026-12-28). Listing the media stream first, the gateway's
offers all went through, and the Mac logged a codec change once, at the first
`SetEncodings`. `SetEncodings` is acted on
under that lock, so an update being written is out before the first offer is
read, and none follows it or any later offer, across display changes too.
From that list on zDesk asks for and arms one pixel, so the Mac is left
holding no request for a display that may have shrunk,
and a resize goes out as it falls due: the update a resize otherwise waits for
never comes from a Mac that sends no pixels.
A cursor change can still meet the answer, as it can for Apple's viewer.

The Mac counts the media stream as a codec only in its Apple silicon build: the
Intel slice of the same daemon never prefers it. A record that fails its check
is reported with its number, its size, and whether its trailer is a neighbouring
record's, which is what a number drawn twice leaves.

With the stream carrying the picture, the Mac's receive queue of the gateway's
input stayed all but empty and its send queue empty behind a playing video, the
gateway held to 15% of a core (virtual Mac, macOS 26.7.1, 2026-12-28). Whether a
viewer reading pixels has its input left unread is
[not confirmed](apple-vnc-889-unconfirmed.md#not-reproduced)
([Other messages](#other-messages)).

### Display changes

Every display change stops both legs, so the sound drops out with the picture
until the new stream starts. The Mac then re-sends message 1 on its own,
with no stream behind it: nothing comes on either leg until the offer. The
offer it allows starts a new stream on the same ports, under new SSRCs, with an
IDR at the new size (virtual Mac, macOS 26.7.1, 2026-12-28). zDesk offers once message
1 and the answering display layout have come, with no extra quiet interval.
The resize's cover comes down at that layout, and `screenUnavailable` holds
the page at "Screen not available", with input held back, until that IDR is
on its way to the browser. Any rectangle the Mac sends meanwhile is stepped over.

### A login or logout at the Mac

The virtual display belongs to the Mac's user session it was made in: the login
window and each logged-in user have a capture agent of their own. When the
session on console changes, the Mac moves the connection to the agent of the
new one, which has only the physical display. The display configuration the
viewer sent is not replayed there. Measured on the virtual Mac, whose physical
display is 1280×800, with sessions asking for 1440×900, nine logins and nine
logouts typed into the session (macOS 26.7.1, 2026-12-28):

- **A login moves the session to the physical display.** The password was typed
  into a session at the login window, which logged in. In every run the viewer
  was then sent `MiscStatus` 17 and, 2 s later, a layout of the physical
  display, twice, a millisecond apart: its own id, its size, and the header
  flags `0x4`, bit 0 clear, where they had been `0x15`. The stream had stopped.
  No message 1 came while the session was on the physical display, but an offer
  was answered and streamed the physical display on the ports named at the
  start. The daemon also has a path that closes the login window's viewers as
  its agent goes, which can race the move; no run took it.
- **A new `SetDisplayConfiguration` brings a virtual display back.** It came
  about 1.5 s later, under a new id and with the flags `0x5`, and with a message
  1 behind its layout; an offer brought its stream.
- **The Mac can reset its stream state as it moves the session.** In 2 of 16
  logins, 10 through a gateway session and 6 with a probe holding the session,
  the Mac reset its record of the viewer's stream after the move, and the
  virtual display came back with no message 1 behind it. A session waiting for
  one got none and ended at the stream's 10 s deadline for its ports; an offer
  made without one was answered, and a message 1 followed it (virtual Mac, macOS
  26.7.1, 2026-12-28).
- **A logout ends the session.** No run kept a virtual display or a picture. In
  every one the session's agent closed the viewers it served as it went, and the
  connection closed about a second after the logout was confirmed, with no
  `MiscStatus` 17 and no move to another agent. The daemon then ends through a
  race of its own, after the connection is closed, which no viewer sees.
- **Unlocking a locked session and waking the Mac change no user session,** so,
  as read from the daemon, they move nothing. Neither was run.
- **No message 1 comes after a login** until the session asks for a display:
  the login leaves the stream neither started nor waiting to start, and the
  physical display brings none. The virtual display a new configuration brings
  back does, unless the Mac reset its stream state, as above.
- **Apple's viewer asks again.** Read from its code, `MiscStatus` 17 makes a
  High Performance session send its `SetDisplayConfiguration` again, at its
  window's current size. A change of the flags' bit 0 changes only its window's
  controls. It offers on message 1.

A published description saw the same switch on a 5K Mac, after "a login or
unlock at the Mac, the Mac waking".

- **A headless Mac's own display carries bit 0.** The agent sets the bit when
  the session is off console or on the virtual frame buffer, which a Mac with no
  screen attached runs on in place of a physical display. Through a login at a
  headless Mac mini, reached after FileVault was unlocked over SSH, the layout
  after `MiscStatus` 17 was the 1920×1080 frame buffer with the flags `0x5`,
  where the login window's virtual display had had `0x15`, and no message 1
  followed it (Mac mini, 2026-12-12). So bit 0 does not tell a headless Mac's own
  display from a virtual one; `MiscStatus` 17 does.
- **The frame buffer's layout can come twice.** Asked for the virtual display
  again on the status, the same Mac sent the frame buffer's layout once more at
  once, and then, 2 s later, the virtual display asked for, at that size, which
  an offer streamed (Mac mini, 2026-12-20).

zDesk asks again as Apple's viewer does. In a High Performance session,
`MiscStatus` 17 sends its `SetDisplayConfiguration` again at once, at the size
it had, and the page is told the screen is not available. The layout that
follows, the new agent's own display, is not its desktop and is not applied,
whatever its bit 0 says, nor is one with bit 0 clear while the session waits for
its display back, which is the Mac's second layout of its own display. The
virtual display that comes back is a display change like any other, and without
one within 30 s the session ends. It is offered the stream only on a message 1,
as Apple's viewer offers it; without one the session ends at the stream's 10 s
deadline, as in the reset above. An `ard` session, `virtual_display = true`
included, does not ask again, as Apple's viewer does not outside High
Performance, and shows the display the Mac lays out.

zDesk's own rule, beyond Apple's viewer: a layout with bit 0 clear after one with
it set, with no `MiscStatus` 17 before it, also takes the session off its virtual
display and asks for it again. The Mac moves a session riding another viewer's
display to its physical display about 1.1 s after that viewer leaves, and sends
no `MiscStatus` 17 (virtual Mac, macOS 26.7.1, 2026-12-28;
[The High Performance virtual display](#the-high-performance-virtual-display)).
Apple's viewer has no answer for that.

Run through three logouts and logins on the virtual Mac, the session asked for
its display as `MiscStatus` 17 arrived and the page was covered then. The Mac
took the request 2 s after sending the status, with the layout of its own
display, made the new 1440×900 virtual display about 1.5 s after that, and the
session streamed it on the one offer made after its message 1. A session riding
another viewer's display, whose owner left, asked for its own on the
unannounced move and was given it (macOS 26.7.1, 2026-12-28). A login while the
session waits for its display back moves it to a new agent, which inherits no
request, so the status asks for the display again.

This rule was not measured on a physical Mac. Whether a headless Mac mini sends
the message 1 for the display back is not known: its readings above were taken
while zDesk offered without one.

### Reaching the gateway

The Mac sends from its own address to the viewer's address on the TCP connection,
from each port it named to the same port number at the viewer, so a NAT between
them has to pass it. The viewer's reports go out from the same
ports every second, which opens a port-preserving NAT's mapping. Every Mac uses the
same port numbers, so zDesk binds them with address reuse, and port reuse on
Unix, and connects
each socket to its Mac. Several gateways on one host can then share the numbers,
unless one of them bound without reuse, as v0.0.249 did (virtual Mac, macOS
26.7.1, 2026-12-28). Nothing arriving within 5 s of message 1 is logged, and
the session ends when the offer's first picture is 10 s overdue.

## Still unknown

- **`0x3f3` on a physical Mac:** what the Mac measures to hold a refinement
  back is unknown, and nothing was captured from a physical Mac, or at a Retina
  density ([Apple's own framebuffer encodings](#apples-own-framebuffer-encodings)).
- **Other login types:** type 35's Kerberos tokens
  ([Other login types](#other-login-types)).
- **Four-tile frames**: whether anything short of a keyframe mends a loss,
  and whether a still screen's repeats stop as early on a physical Mac; a stream of them
  under loss, on a physical Mac and at 4K
  ([In strips](#in-strips)).
- **Cases the test Mac could not show:**
  - a non-console user;
  - hardware mirroring;
  - a display record whose density is 0.0.

## Reproducing any of this

The measurements came from throwaway probes that speak the protocol by hand and
never call into `src/`, so a misreading on one side could not be agreed with by
the other. Three instruments did most of the work:

1. **Listing the Mac's displays while a session was live** (`CGGetActiveDisplayList`,
   run in the Mac's desktop session), to check every layout against the Mac's own
   view.
2. **Bisecting one message or encoding at a time on a fresh connection,** with
   every other session closed; a stale session invalidates display-state
   observations.
3. **A rolling log of every byte handed upward, dumped on the first parse
   failure.** Framing bugs here surface many messages after their cause.

The Mac's own view is in its unified log:

```sh
/usr/bin/log show --last 1h --style compact --predicate 'process CONTAINS[c] "screenshar"'
```

Use the full path over SSH, because zsh's `log` builtin shadows it. It records
each display selection, scaling request and connection.
