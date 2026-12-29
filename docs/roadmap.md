# Roadmap

What is merely *designed* belongs in the architecture docs; what is *planned*,
or under consideration, belongs here. A defect that has been fixed needs no entry anywhere — the commit
that fixed it, and the test that holds it fixed, are the record. The limitations
imposed on us from outside are recorded beside the mechanism they constrain, which
is the only place they can be read in context.

## Planned

### H.264 full screen out of beta, for a host that encodes on its GPU

A Windows host set up to encode its H.264 on its GPU
([Setting a host up for 4:4:4](rdp-client.md#setting-a-host-up-for-444)) sends
*H.264 full screen* at full chroma: AVC444v2's two pictures, which the page puts
back together with WebGL 2. The Info card's *Host's picture* row says which a
session gets: *H.264 at 4:4:4* once the first chroma view has come, and *H.264 at
4:2:0* before it and from a host that encodes in software. Full chroma is for
what is still: the host sends what moves at half chroma and coarser, a video
for as long as it plays, and the rest of its chroma within a few tenths of a
second of the picture stopping
([4:4:4 and the host's policy](rdp-client.md#444-and-the-hosts-policy)).

It is not the better picture of the two. From such a host, in Chrome on a Mac
(2026-12-11), a code editor at 4:4:4 was softer than High quality's picture of
the same screen, still and after scrolling, at every window size tried, and it
shows artifacts of its own: the samples furthest off are each 2x2's top-left,
the one AVC444v2 has a client work back from an average (MS-RDPEGFX 3.3.8.3.3).
High quality's has shown artifacts now and then too. What full screen has for it
is memory and processor: High quality is composed from the pipeline's codecs in
the page's WebAssembly, where full screen is played by the browser's own video
decoder.

The browsers' decoders are not what softens it. Against such a host (2026-12-10
and 11), a card of one-pixel colour stripes came back pixel for pixel, and its coloured text clean, in Chromium decoding in
software and in Chromium on Windows decoding on an Intel GPU; in Safari on a Mac
and on iOS the text looked clean too, and their decoders gave every sample of a
recorded stream exactly. Chrome on a Mac decodes it in hardware as exactly, and
shows the text clean, handed the stream saying limited range: left to the
stream's own word, VideoToolbox converts each picture for Chrome and moves its
chroma, which dotted the text ([4:4:4 and the host's
policy](rdp-client.md#444-and-the-hosts-policy)).

Scrolling leaves traces of the text that was there, from either kind of host,
until that part of the desktop is drawn again
([What a scroll leaves behind](rdp-client.md#what-a-scroll-leaves-behind)). A
keyframe asked of the host once the desktop goes still would clear them, at a
reset of the host's graphics and the whole desktop sent again each time, and is
not built.

Full screen stays in beta while it is tested further. Out of beta it stays
second in the picker, and High quality stays the choice for the picture, from a
host encoding on its GPU as from one encoding in software, which sends full
screen at 4:2:0. Leaving beta does not change that, because what holds full
screen's picture back is the host's encoder, which a client has no say over:
softer text, a coarser picture at half chroma for whatever moves, and the
traces a scroll leaves. Its note and the guide go on recommending it where
memory is short, on a phone or tablet. The choices offered and how one is
picked stay as they are.

### A Standard Mac's Adaptive picture at a fast link's rate

The connection a Mac's Adaptive picture comes on has a 32 KiB receive buffer
(`STANDARD_RECEIVE_BUFFER` in `src/vnc.rs`), which keeps a slow browser's
picture close behind the Mac but holds a fast link to 32 KiB a round trip to the
Mac ([A Standard Mac's own picture, passed through](architecture.md#a-standard-macs-own-picture-passed-through)).
Left to the system, the buffer lets the Mac's updates wait in the gateway behind
a slow browser. What fits is a buffer that follows the browser's painting, from 32 KiB
up, and two things stand in the way, both found on 2026-12-28:

- **On Linux a buffer set after connecting lowers the clamp on the window to
  fit it, and a larger one set later does not raise it again:** 32 KiB raised to
  4 MB kept a window of about 64 KB. Raising it takes `TCP_WINDOW_CLAMP` beside
  the buffer, a `libc` call socket2 does not make, and whether macOS and Windows
  honour a raised buffer is not known.
- **The painting's measure needs work.** A prototype that set both, to twice
  50 ms of painting, still sent only 11 MB/s on the open link, and let up to
  3 MB wait behind a slow browser as the motion began.

Until it comes, Adaptive is the choice for a slow link, and a fast one has Full
quality, which is not held to it.

## Under consideration

### Verifying an RDP host's certificate

The TLS handshake accepts any certificate, for the session only, and verifies the
handshake signature alone (`proto/tls.rs`). What stands in for the chain is
CredSSP: the credential exchange is bound to the public key of the certificate
that terminated this very handshake, so an interceptor holding a certificate of
its own cannot complete it. That argument is spelled out in the module's header
and holds only because plain TLS is never offered.

What it does not give an operator is a way to say *which* host they expect. A
Windows host's default listener certificate is self-signed and regenerated when
the machine is renamed, so a public CA chain is the wrong check for most targets;
a per-target pin — the certificate's public key or its SHA-256 fingerprint in the
target's configuration, compared against what the handshake presented — is the
one that fits. Absent a pin, today's behavior stands.

### An RDP host's socket after its pipeline closes

While an H.264 session's pipeline is open, zDesk gives its own connection to the
host a 32 KB receive buffer (`PASSED_RECEIVE_BUFFER`,
[The pipeline, passed on](rdp-client.md#the-pipeline-passed-on)), and when the
pipeline closes with the session still connected, it makes that connection's buffer
large again, asking for the size it read before. The size is a setting of that one
connection: it needs no root, changes nothing system-wide, and ends with the
connection, even if zDesk crashes. On Linux the connection is under two limits,
and neither returns to what it was while the connection lasts:

- **The buffer.** Linux reports a buffer as twice what was asked for and sets
  twice what it is given, up to its limit, so the size read back is not the one
  to give it, and the system's own sizing of this connection stays off once its
  buffer is set by hand.
- **The window.** Setting the small buffer lowers the clamp on the window
  offered the host, and a larger buffer set later does not raise it again
  ([A Standard Mac's Adaptive picture at a fast link's rate](#a-standard-macs-adaptive-picture-at-a-fast-links-rate)).

On this gateway's Linux, a connection whose buffer had grown to 12.8 MB, set to
32 KB and then to the size read back, was given 8 MB and kept a 48 KB window
(2026-12-28). Whether that holds a host that draws with bitmap updates after its
pipeline closes is to be checked against a Windows host.

### Licensing on a Remote Desktop Session Host

The licensing step accepts exactly one PDU: an `ERROR_ALERT` carrying
`STATUS_VALID_CLIENT`, which is what every Windows host this client has been
pointed at sends. Anything else is refused by name in
`proto/license.rs`, and the connection ends before `DemandActive`.

A Session Host with the Remote Desktop Session Host role and per-device CAL
licensing does not send that. It opens a real exchange: `LICENSE_REQUEST`, the
client's new or upgrade licence request, the platform challenge and its response,
and the issued licence. This client would disconnect at the first of those.
FreeRDP's `libfreerdp/core/license.c` is an implementation to compare while
writing the exchange; a temporary reference checkout belongs under
`tmp/references/`.

How many real deployments this reaches is not known, and no host in use has shown
it. What would settle it is one connection to an RDSH configured for per-device
CALs; the work is only worth taking once a host that needs it turns up.

### The pipeline compressed again for the browser

Taken up if a pipeline's bytes to the browser come to matter, a Lossless host
over anything short of a LAN first. A passed pipeline reaches the browser in the
host's own bulk compression
([RDP's graphics pipeline, passed through](architecture.md#rdps-graphics-pipeline-passed-through)),
whose history is 2.5 MB. Unwrapped and compressed again with zstd at level 1,
with a 32 MB window and long-distance matching, captures of a Windows 11 host
under the Lossless policy at 3456×1802 (2026-10-15) came out smaller than the
host's compression on every one: by 21% on a still desktop's opening paint, 25%
on a desktop busy about half the time, 19% with a video in a window, and 66% on
scrolling, where a scrolled page is mostly rows the host sent a frame or two
earlier, megabytes back. Compressing ran at 280 to 580 MB/s on one core,
against at most 25 MB/s from the host. The cost is another C library in every
gateway build and in its packaging, a zstd decoder in the page's WebAssembly
module, and 32 MB of window in the page per pipeline. A 64 MB window gained only
on scrolling, from 6.15 to 7.36 times smaller than
unwrapped. The record and its
acknowledgement would stay as they are: one stream per pipeline, started at
`graphicsStart` and flushed at each record, in place of the host's.

### The shared port in the TUI's settings

Taken up when passing the port on every start becomes a chore. The TUI's own
settings are already `tui.toml` in the instances directory
([Local multi-instance control plane](architecture.md#local-multi-instance-control-plane)),
and they hold only `order`. The shared port would move into it as `port`, with
`--port` and `ZDESK_TUI_PORT` still taking precedence. Unlike `order`, a change
would apply at the next start, since the master is already listening on the old
port.

### A passkey as the login

It builds on the TUI's PIN login
([Local multi-instance control plane](architecture.md#local-multi-instance-control-plane)).
The user registers a passkey once and presents it instead of a PIN or a
password. A served gateway needs it most, since its login is the one reached
from outside the machine. It would still start on the TUI, which has the
owner-only instances directory to keep the public keys in. The TUI is also the
only place with the one-ID-over-many-subdomains layout. A failed passkey is
recoverable there, because its PIN is still at the terminal.

One passkey covers every instance because of how WebAuthn scopes a credential,
not through any wildcard. A credential is bound to a relying-party ID: a bare
domain with no scheme or port. A page may use an ID equal to its own host, or
to a parent of that host that is not a public suffix. The ID `zdesk.localhost`
therefore works from the landing page and from every
`<instance>.zdesk.localhost`, provided both ceremonies name it explicitly:
`rp.id` in `navigator.credentials.create()` and `rpId` in
`navigator.credentials.get()`. Left out, either one defaults to the page's own
host, so a passkey registered on a subdomain is scoped to that subdomain alone,
and a login from a subdomain finds none of the ones registered on
`zdesk.localhost`. Plain `http` is enough on loopback in Chrome and Safari,
which treat `localhost` and its subdomains as a secure context. Other browsers
have not been checked, and one that does not do the same needs HTTPS for
WebAuthn. This was checked on 2026-10-27 with a small relying party on the
shared port. A passkey registered on `zdesk.localhost` logged in from two
levels of subdomain in Chrome and Safari. Chromium's virtual authenticator
(`WebAuthn.addVirtualAuthenticator` over CDP) drives the same ceremonies
headless, so a Playwright spec can hold the behaviour under the usual rules.

The master would serve the registration and login ceremonies wherever the PIN
is entered, naming `zdesk.localhost` as above, and its login cookie would carry
the result to every origin as the PIN's does. It would verify each ceremony itself before it
keeps a credential or logs a browser in, checking:

- `type` in the client data: `webauthn.create` for a registration and
  `webauthn.get` for a login.
- The challenge: one the master issued for this ceremony, at least 128 random
  bits, expiring after a few minutes, and consumed by its first use, whether
  that use succeeded or not.
- An origin of `http://zdesk.localhost:<port>`, and the ID's hash in the
  authenticator data.
- The user-present flag on every ceremony, and the user-verified flag too,
  with `userVerification: "required"` asked for. A passkey stands in for the
  PIN, so the authenticator must check its holder.
- On a registration, a discoverable credential: the master asks for one with
  `authenticatorSelection.residentKey: "required"`, so the passkey can be found
  without a username. It also asks for the `credProps` extension and refuses a
  registration whose `rk` is not `true`. The browser reports that, and nothing
  signs it. A login asks with an empty `allowCredentials`, so the authenticator
  offers every passkey it holds for the ID and returns its user handle.
- On a login, a credential ID the stored file holds and a user handle equal to
  the one it was registered with. The signature is then checked against that
  credential's stored public key.

The public keys would live in an owner-only file beside the instance folders,
so a control plane started with `--instances-dir` has its own. Only a browser
already logged in with the PIN could register a passkey. The TUI would list the
registered passkeys, with a key that removes one. Which of these settings belong
in the TUI's `tui.toml`
([Local multi-instance control plane](architecture.md#local-multi-instance-control-plane)),
if any, is decided when the passkeys exist.

A served gateway would follow the TUI. Its ID would be the operator's host
name. WebAuthn requires a secure context, and the HTTPS that the gateway
already needs from its reverse proxy provides one
([The client](https://zdesk.dev/guides/zdesk#the-client)). Two questions come first: where a gateway
running in a container keeps the public keys, and how an operator locked out by
a failed passkey gets back in from outside the machine. Its password login
stays as the way to register the first passkey, and as that way back in, until
something better exists.

### Verifying the proxy's ID token

A gateway whose login is the proxy's knows a request came through the proxy by a
fixed secret in a header
([The login left to the proxy](architecture.md#the-login-left-to-the-proxy)),
which travels from the proxy to the gateway in plain HTTP and never expires, so
the proxy has to reach the gateway over loopback, a Unix socket or a private
network. Verifying the provider's ID token instead, which oauth2-proxy sends on
as `Authorization: Bearer` with `--pass-authorization-header`, would let that hop
cross a network: the gateway would check its signature against the provider's
published keys, its `iss`, `aud` and `exp`, and the one `sub` configured.

Taken up if a proxy that cannot reach the gateway privately turns up. It costs an
HTTP client in the gateway, to fetch and refresh the keys, and the token expiring
while the proxy's session still holds it, which the proxy's refresh interval has
to be set shorter than. Cloudflare Access's `Cf-Access-Jwt-Assertion` is the same
check with another header, issuer and audience; an AWS Application Load
Balancer's `x-amzn-oidc-data` is signed by the load balancer, with its keys
fetched one at a time, and would be a form of its own.

### Touch on an RDP target (MS-RDPEI)

Taken up if the need for it shows. Nothing carries touch today: the RDP client
does not ask for MS-RDPEI, and the page treats fingers as a trackpad alone. The
touchscreen path an earlier engine had — a browser layer forwarding contacts, a
wire message for them and one announcing the channel — was removed with it, so
it would be written again on both sides. It would have no config key, since
whether touch exists is the host's answer.

MS-RDPEI is a *dynamic* channel and that transport is already here:
`proto/dvc.rs` carries Display Control over `drdynvc`, and the session answers
every Create Request it does not want with `NO_LISTENER` (`session.rs`).
Accepting a second name, the RDPEI PDUs — client ready, and a touch event's
contact frames — and the contact state machine are the client's part.

Above the channel: a message telling the page the host opened it, re-sent to
each client that attaches; a contact message — down, move, up, cancel, in
framebuffer pixels, named by small slot ids — that the session follows like a
held key, so contacts still down are cancelled when a client goes away, or the
remote keeps fingers down that no longer exist; and a page layer, offered only
after the announcement, that forwards fingers uninterpreted in place of the
trackpad gestures and adds no gesture recognition of its own: the guest
recognises them. A Windows host opens MS-RDPEI and xrdp never does, which is
the reason this would be an always-offered capability rather than a key.

### An RDP session in the browser's keyboard layout

Taken up if the need for it shows. An RDP host makes a character of each key's
place with the session's own layout, and the connection names none, so a session
it creates takes the layout of the user's account: right for a keyboard laid out
as the machine's owner set it up, and wrong from any other, where a German
keyboard on a US session types y for z, = for the dead acute and 2 for é, and
redoes for Ctrl+Z.

The client's half is a layout to name. Windows gives a session the one named in
the client core data and the input capability set when the logon creates it, even
one the account does not list, and ignores it when the logon takes over a session
that exists ([MS-RDPBCGR] 2.2.1.3.2); German and French named that way, checked
on a Windows 11 host with only US English, typed every key, AltGr, dead keys and
Ctrl+Z as their keyboards say. So it helps a new session only.

The page's half is knowing the layout, which no browser names. Chromium's
`navigator.keyboard.getLayoutMap()` gives what each key types at its base level,
which a table of Windows layouts could be matched against, though not between
layouts that differ only past that level; Safari and Firefox have nothing, so the
user would choose. A choice kept in the browser, filled in where Chromium can
tell, is what the gateway would name at each connect.

The other way is to send characters rather than places: the client already
advertises Unicode keyboard events ([MS-RDPBCGR] 2.2.8.1.2.2.2) and sends none.
What the browser's layout typed would go out as it is, in a session that exists
too, from any browser and with no layout to name. A shortcut still needs a
scancode, and the letter's place on a US keyboard is the one to send, since the
host does not say what layout its session has: right for a US session, and wrong
for some letters on another.

A gateway patched to do both, sent a German keyboard's keys, typed them right in a
Windows 11 host's US session: in Windows Terminal, the classic console, a text
box in Edge and the lock screen's password box, with Shift, a held key's repeat
and Ctrl+Z. It has two costs, so it would be a choice at the picker, off unless
taken:

- Notepad took the characters right at 20 ms a key and slower, but repeated some
  and lost others when they came with no gap, as keys held up by the network
  would. The same keys sent as scancodes lost letters there too, less often.
- A program that reads keys rather than text is told of no key it knows: a web
  page gets `keyCode` 231 and an empty `code`, so a game or a page's own
  single-key shortcuts may not answer.

What is left is the event itself, the rules a `wlshare` target's keys already
follow for AltGr, a Mac's Option and dead keys (`vnc_layout.rs`) shared with the
RDP engine, and the choice.

Neither is needed by someone who can add their keyboard to the remote's Windows
and switch to it there, with Win+Space or from the taskbar. A German keyboard
added that way to a Windows 11 session that already existed typed y, z, ß and
Ctrl+Z as its keys say, and still did after a reconnect.

### zdesk-relay beyond QA

[`zdesk-relay`](../crates/zdesk-relay/README.md) reaches a High Performance Mac
the gateway cannot reach itself. As it stands it is for QA: it authenticates
nobody, and it carries the Mac's media stream to the gateway over TCP. That
was checked on a LAN only, against a virtual Mac behind its host's NAT: 6 ms of
one-way delay and nothing dropped. Two things would take it past QA:

- **Authentication.** Something the gateway proves before the relay connects
  it anywhere, beyond the `--allow` networks that are the only limit today.
- **The media stream over UDP.** Over TCP, one lost segment holds back every
  datagram behind it until it is sent again, and a link slower than the Mac's
  20 Mbit/s floor ([Rate control](apple-vnc-889.md#rate-control)) queues the
  excess instead of losing it, so the picture falls seconds behind. The Mac
  also sets its rate from the delay, loss and rate the gateway sees, and TCP
  turns the link's losses into queueing delay first. Over UDP the excess is lost, the gateway asks for
  a keyframe, and the picture stays current.

  The plan is to keep the session on TCP and have the relay also listen on UDP
  at the same port number. The gateway would send the media there from one
  socket, each datagram prefixed by its session and port, and the relay would
  learn the gateway's address from the first one. Since the gateway sends
  first, its firewall or NAT lets the relay's datagrams back in, and its
  reports every second keep that open, so nothing has to be opened towards the
  gateway. The framed TCP media connection would stay as the route for a
  network that blocks outbound UDP. Only the media connection's two ends
  change, since the receiver reads every port through one type
  (`Datagrams` in src/vnc_apple_media.rs).

  QUIC on one UDP port, the session as a stream and the media as datagrams,
  would bring encryption and a place for the authentication. It would cost a
  QUIC library and certificates, and the RFB code reads a `TcpStream` directly.

## Not planned

### Decoding an RDP host's H.264 at the gateway

The gateway composes no graphics pipeline: every pipeline is passed to the
page, and a High quality session refuses H.264 with `AVC_DISABLED`
([RDP's graphics pipeline, passed through](architecture.md#rdps-graphics-pipeline-passed-through)).
Decoding H.264 here only to send it as tiles would be a second lossy pass, of a
stream the page already decodes.

### Encodings other than ZRLE on a plain VNC target

A plain `vnc` target advertises ZRLE, and Raw beside it: CopyRect, zlib, Hextile
and RRE are for servers without ZRLE, Tight and TightPNG are vendor encodings,
JPEG and H.264 are lossy, and advertising an encoding is a promise to decode
it. Decoding the Tight family, or handing a
lossy payload to the browser untouched, would remove upstream bytes and a
transcode at the cost of a decoder this repo would then own. That work is for a
server outside the three the project prioritizes, which is reached through the
RFB baseline and nothing more
([Constraints](architecture.md#constraints)). A stream of its own passed
through is what a `wlshare` target has.

The gateway does decode zlib, since a Standard Mac's Full quality is RFB's zlib
asked for ahead of ZRLE as Apple's viewer asks
([Full quality's zlib](apple-vnc-889.md#full-qualitys-zlib)); the decoder sits
beside ZRLE's and Raw's (`vnc_encodings`, `Payload::Zlib`). Listing it on a plain
target would cost only the entry and a test, and is still not planned: every
VNC server in use has ZRLE and prefers it when a client lists it first, so the
listing would be read by no server this project meets, and would be a path the
end-to-end tests against a real server never exercise.

### More than two virtual displays on a target

`virtual_displays` is held to two. A browser tab shows one display: the one on
the session's page, and on *All Displays* (beta) the second in a tab of its own
at `/display/2`. Nothing of either is encoded here: a Mac's streams are passed
only while their display is shown, and an RDP host's span is passed whole and
composed once in the page. Each
further display is a desktop the host renders for nobody but a further tab, and
two is the most the picker, the input offset, the tab's feed and the span the host
builds have been checked with. RDP would allow sixteen in a row (MS-RDPBCGR 2.2.1.3.6). A Mac's High
Performance mode advertises how many virtual displays it will create, which is
two, holds a configuration naming more to two, and has a video leg for a second
display and no third, so two is the limit there whatever this gateway asked for.
What holds the ceiling is that nothing shows more: a person at
a browser looks at one screen, and a third display that is never on it is work
the host does for a menu entry. Raising it means first wanting the view that
would use it, such as the Mac's All Displays composed across virtual displays,
which is not planned either.

### A page the browser has zoomed

A page zoomed by the browser, to anything but 100% with Ctrl or Command and +
or -, is not a way zDesk is meant to be run: a pointer client presents the
remote desktop at 100%
([Input and display](architecture.md#input-and-display)), and nothing is
designed or checked for a page the browser has scaled over that. What goes
wrong there is known, so that it is recognised and not investigated. Chromium
divides a wheel event's pixels and its legacy `wheelDelta` alike by the zoom,
the legacy delta cut to a whole number, so a wheel's notch of 120 is 109 at
110% and is sent as a distance, and at 50% is sent as two; a pinch sent to a
Mac is divided the same way (Chrome 159 on macOS; Safari 27 divides neither). A
glide is unharmed, its legacy delta still three times its pixels. Undoing the
division would take the zoom, which no property of the page is:
`devicePixelRatio` is the zoom times the screen's own density.

### Multiple sessions

Concurrent sessions, shared sessions and a session broker are not planned. One
gateway instance has one active session slot, as defined by the
[session constraints](architecture.md#sessions). This keeps engine ownership,
input state and per-session media choices attached to one browser claim.
