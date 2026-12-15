# Roadmap

What is merely *designed* belongs in the architecture docs; what is *planned*,
or under consideration, belongs here. A defect that has been fixed needs no entry anywhere — the commit
that fixed it, and the test that holds it fixed, are the record. The limitations
imposed on us from outside are recorded beside the mechanism they constrain, which
is the only place they can be read in context.

## Planned

### An official way to have Windows rate-control its H.264 over TCP

An adaptive session has the host rate-control its H.264 by taking the network
detection and claiming reliable UDP in `CS_MULTITRANSPORT`, then turning the
host's offer of UDP down (`E_ABORT`) and staying on TCP
([The connection sequence](rdp-client.md#the-connection-sequence)). It works
against the hosts measured, but it depends on host behaviour the specification
does not promise: nothing in MS-RDPBCGR or MS-RDPEMT says a claim of UDP that is
then refused changes how the host codes for TCP, and a Windows update may stop
doing it. What is to be found out is whether there is a cleaner or official way
to the same rate control:

- What Microsoft's clients actually send: mstsc, the iOS and macOS apps, and
  the web client over its gateway, read through a recording proxy — whether
  they claim UDP with UDP turned off, which connection type and detection
  results they state, and which graphics capability sets and flags they
  advertise.
- Whether a capability, a connection type or a detection result alone does it,
  without the claim of UDP.
- Whether a group policy or registry setting on the host does it, for an
  operator who can set one.
- What the RDP 10.x graphics capability sets (MS-RDPEGFX) and the MS-RDPBCGR and
  MS-RDPEMT text on network detection and multitransport say of it, read from
  the specifications rather than recalled.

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

### A second display's tab that says when the session's page is gone

On `rdp`, `ard-high-performance` and `wlshare` targets with two displays
([Windows](https://zdesk.dev/guides/zdesk#windows)), when the session's page goes — closed,
reloading, or its socket dropped — the tab showing the second display carries on
with no word of it: its input still reaches the remote through the reattach
grace, and only the engine ending takes the display away. The tab's display
socket already carries one thing that is the session's rather than the
display's, the clipboard ([Clipboard](architecture.md#clipboard)). The plan is
for it to carry whether the session's page is attached too, and for the tab to
say so over its desktop until the page is back.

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

### The login left to a proxy in front, by a static secret header

A served gateway logs its user in itself: the password of `site_passwd_hash`,
then a login cookie ([Session lifecycle](architecture.md#session-lifecycle)).
Behind a proxy that already signs its user in through an identity provider,
such as oauth2-proxy with Auth0, that is a second login. The idea is to let such
a gateway leave the login to the proxy. The proxy would add a fixed secret to
every request it sends on, the handshake of each WebSocket included, in a
header of the gateway's own, `Zdesk-Auth-Secret`. The gateway would compare it
in constant time with the secret in its configuration, sealed by the master key
as its other secrets are ([Target passwords](architecture.md#target-passwords)).
A request with it is the user's. One without it, or with another value, is
refused with a plain `403`, never with `WWW-Authenticate`, which would have the
browser ask for a password of its own.

The secret proves the request came through the proxy, not who signed in. That
is enough because zDesk is for one person
([Direction](architecture.md#direction)): the proxy is set to let that one
account through, and the gateway trusts the proxy for it. The header is the
gateway's own rather than `Authorization` because a proxy may already use that
for something else: oauth2-proxy can send `Basic` credentials or the provider's
ID token in it, and basic auth on a proxy in front uses it too. Anything that
can add a fixed request header can send it: oauth2-proxy's
`injectRequestHeaders` with a `secretSource`, nginx, Caddy, Traefik, a CloudFront
origin header, a Cloudflare request header transform rule. An AWS Application
Load Balancer cannot add a header, so behind one a proxy that can goes between
it and the gateway.

The method only stands with HTTPS in front, as Rails' `force_ssl` holds an
application to it. The gateway speaks only HTTP, so it learns the browser's
scheme from the proxy's `X-Forwarded-Proto`, which it already reads to mark its
cookie `Secure`. That header is believed only on a request that also carries
the right secret: Rails believes it from anyone, but here the secret is what
says the proxy wrote it. On such a request:

- `X-Forwarded-Proto` exactly `https`: let in. The response carries
  `Strict-Transport-Security`, without `includeSubDomains`, since the gateway
  knows nothing of the operator's other hosts. A chain of proxies has to pass
  the browser's scheme on as that one value.
- Anything else, the header missing included: a `GET` or `HEAD` page load is
  redirected to the same address over `https`, as Rails' redirect does; any
  other request, a WebSocket handshake among them, is refused with a `403` that
  says the proxy must serve HTTPS and set `X-Forwarded-Proto`. The user is not
  let in over HTTP either way.

What the HTTPS check does not cover is the hop from the proxy to the gateway,
where the secret travels in plain HTTP and, unlike a token, never expires. The
gateway would be reached only over loopback, its Unix socket, or a private
network such as a pod's, and the guide would say so. The gateway never logs the
header. The proxy must set it, replacing any value a client sent, never append
to it; oauth2-proxy replaces it unless `preserveRequestValue` is set.

Questions to settle first:

- Whether a gateway set up this way keeps its password login. Kept, it is a way
  in the proxy does not guard; dropped, an operator whose provider is down fixes
  the proxy or the configuration to get back in.
- What the page's log-out does, when the session it would end is the proxy's:
  most likely a link to the proxy's sign-out, such as oauth2-proxy's
  `/oauth2/sign_out`, which the configuration would name.
- With the secret on every request, the gateway needs no login cookie of its
  own, and a WebSocket opened late in a session, for sound or the microphone,
  carries the secret like the first. What `HeldLogin` (`src/auth.rs`) does for
  the password login would not be needed here.

Verifying the provider's ID token, which oauth2-proxy sends as
`Authorization: Bearer` with `--pass-authorization-header`, against its published
keys would make the proxy-to-gateway hop safe to cross a network. It is left for
later: it needs an HTTP client in the gateway to fetch the keys, and the token
expiring while the proxy's session still holds it, which the proxy's refresh
interval has to be set against.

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
  also sets its rate from the delay it sees, and TCP turns the link's losses
  into queueing delay first. Over UDP the excess is lost, the gateway asks for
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

### A mouse wheel told from a trackpad on a zoomed page

Chromium and WebKit report a mouse wheel in pixels, as the distance a notch is
worth locally, and the page sends it as the notches it was by its legacy
`wheelDelta`: a wheel's is whole notches of 120, a trackpad's three times its
pixels on macOS (`wheelFromEvent` in `frontend/src/protocol.ts`). On a page the
browser has zoomed, Chromium scales the pixels with the zoom and leaves the
legacy delta as it was, so a trackpad's event can come out as whole notches of
120 that are not three times its pixels, and is sent as a wheel's notch: a
discrete step where the glide moved a few pixels. It touches every target's
glide, on wlshare and plain VNC its coasting too; on a Mac, Chrome's marked
coasting is read ahead of the test and is spared. What is to be found out is a
test that holds at any zoom: whether the zoom can be read back out of the
pixels, or whether something else in the event tells a notch apart.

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

### Multiple sessions

Concurrent sessions, shared sessions and a session broker are not planned. One
gateway instance has one active session slot, as defined by the
[session constraints](architecture.md#sessions). This keeps engine ownership,
input state and per-session media choices attached to one browser claim.
