# The RDP client, written here

The gateway speaks RDP with its own client, `src/rdp_client/`, down to the wire
format. `rdp_client/proto/` encodes and decodes every PDU against [MS-RDPBCGR]
and its extensions; the modules above it own one thread per session, a complete
framebuffer painted from those decoders, and an event per damaged rectangle. The
engine that consumes those events — damage into tiles, `ClientMsg` into scancodes
— is `src/rdp.rs`, and the boundary between the two is the point of this document:
everything below it is protocol, everything above it is this gateway's.

What a host draws with is a crate of its own, `crates/zdesk-rdp-graphics`: the
graphics pipeline's PDUs and bulk compression, the codecs, the compositor and the
framebuffer. It is this client's all the same — `rdp_client` names the framebuffer
and that part of the wire as its own — and is apart because the page runs it too,
built to WebAssembly, for a session started with the pipeline passed. It holds no
connection or clock, so it builds for `wasm32-unknown-unknown`, and what it does
on threads is decode a Progressive region's tiles and convert a large H.264
rectangle's rows to RGB (`avc.rs`, `PARALLEL_FROM`), side by side on rayon's pool: the gateway's is the process's, and the page's is workers it starts. The files
[Graphics](#graphics) names are that crate's, under its `src/`.

The only protocol pieces under that boundary not written here are TLS
(`rustls`) and the CredSSP exchange itself (`sspi`), the latter because NLA is not optional on a current Windows host and NTLM is
the one mechanism a user name and a password can drive.

The target is the Remote Desktop server built into a current Windows and only
that: no xrdp or other RDP server's behavior, and no legacy fallbacks for older
hosts. Only what such a host was seen
to send is implemented, and anything else — a codec, subcodec or PDU this client
lacks — is refused by name in the log rather than guessed at, so it shows up as a
named refusal instead of a wrong picture. What "current" has been tested against
is Windows 10 and Windows 11. An older Windows and Linux RDP are not targets: one that
speaks what this client implements may happen to work, but that is neither
tested nor promised. Where [MS-RDPBCGR] is silent
or wrong about what such a host really does — and it is, in places, about both —
the reference is FreeRDP's `libfreerdp/core`, and the arbiter is a real host:
`examples/rdp_proto_probe.rs` and `examples/rdp_client_probe.rs` drive one named in the
operator's `tmp/test_uat.toml`. Several of the decisions below are marked as
measured rather than read, and each of those is a place where the specification
alone would have produced a client that connects and then quietly does nothing.

Every specification this client cites is kept, with its link and the revision
read, in [andrewtheguy/ms-rdp-specs](https://github.com/andrewtheguy/ms-rdp-specs).

[MS-RDPBCGR]: https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpbcgr/5073f4ed-1e93-45e1-b039-6e30c385867c
[MS-RDPEDISP]: https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpedisp/d2954508-f487-48bc-8731-39743e0854a9

## What it carries

The desktop, the pointer, keyboard, mouse, resize, the clipboard, sound, and the
browser's camera and microphone going the other way, over one monitor or two,
side by side or stacked ([Virtual displays](#virtual-displays-beta)). No touch: it does not ask
for MS-RDPEI. What it would take is in
[`roadmap.md`](roadmap.md#touch-on-an-rdp-target-ms-rdpei).

## The connection sequence

One long sequence, every step of it a question the host answers before the next
may be asked: the security negotiation, TLS, the credentials, the channels, the
logon, the licence, the capability exchange, and the four PDUs that make the share
live. `rdp_client/connect.rs` is that order, written as two functions on purpose:
`connect` takes it up to the first desktop and returns a live share, calling
`activate` for the capability exchange and the four PDUs after the host's Demand
Active — the steps share nothing but the socket and what the last one said.

The security negotiation offers `HYBRID` and nothing else, so a server that cannot
do NLA is refused rather than logged on to some other way. The TLS certificate
chain and host name are **not** verified, and there is no certificate prompt or
pin. TLS therefore proves possession of the private key for the certificate the
endpoint presented; it does not establish that the endpoint is the host the
operator intended.

CredSSP supplies a separate protection. [MS-CSSP sections 1.5 and
3.1.5](https://github.com/andrewtheguy/ms-rdp-specs/blob/main/MS-CSSP.pdf)
explicitly allow deployments without a common CA root, then bind the authenticated
SPNEGO exchange to the public key used by TLS before the client delegates its
credentials. A relay onto a TLS session with a different public key fails that
binding. This does not protect a user who was directed to an unintended server
that can itself complete authentication, or a server whose key is compromised.
Targets therefore have to be identified by the operator's network and name
configuration, not by this client's certificate handling. `proto/tls.rs` records
the implementation checks.

The socket comes from `engine::tcp_connect`, so an RDP host that goes silent is
noticed on the same keepalive schedule as every other engine's.

`ConnectionType` is declared a LAN rather than detected: the socket is the hop
between the host and a gateway near it, which is not the link a person is on, and
neither the declaration nor the detection alone changes what the host draws
(below). Every session asks a server that takes the extended client data for
the MCS message channel and claims `RNS_UD_CS_SUPPORT_HEARTBEAT_PDU`, for the
host's Heartbeat PDU
([MS-RDPBCGR sections 1.3.10 and
2.2.16.1](https://github.com/andrewtheguy/ms-rdp-specs/blob/main/MS-RDPBCGR.pdf)):
one on that channel in each interval the host sends nothing else, stating the
interval and how many missed should make a client warn its user, then
reconnect. The client answers none and reconnects on none. It warns at the
host's figures, `period` times `count1` with nothing at all from the host
(`proto/heartbeat.rs`, `Silence` in `src/engine.rs`), which the page shows over
the desktop; see [Liveness](architecture.md#liveness). A Windows 11 host states
a period of one second, a warning after 8 missed and a reconnection after 12
more. A session without the pipeline says nothing of multitransport, and does not
advertise network-characteristics detection. A session that passes its pipeline takes the detection, which
[MS-RDPBCGR section
2.2.1.3.2](https://github.com/andrewtheguy/ms-rdp-specs/blob/main/MS-RDPBCGR.pdf)
requires of a client that advertises the graphics-pipeline flag, and one that
passes it with H.264 says which UDP transports it takes as well, which is none, so
the host rate-controls it for the link it detects (below); a High quality session
says nothing of them. With `Connect::autodetect`
(`proto/autodetect.rs`) the
client claims the detection in the core data, leaves `connectionType` for the
host to detect, asks for and joins the message channel, and answers each
measurement. With `Connect::paced`, a session with H.264, it answers at the
page's pace (`Paced` in `session.rs`), or, when nothing waits for the page, with
what arrived on its own connection as far as the page has shown or the host
already believes, each round trip held for the page's distance either way. Without it, it answers at
once with what arrived on its own connection. Beside it,
`Connect::multitransport` sends `CS_MULTITRANSPORT`
([MS-RDPBCGR section
2.2.1.3.8](https://github.com/andrewtheguy/ms-rdp-specs/blob/main/MS-RDPBCGR.pdf))
with no transport in its flags, so the host offers no UDP and the session stays
on TCP. This is a deliberate
protocol boundary, not a general claim about what Windows will send: an
auto-detect PDU outside the traffic observed from the tested Windows 10 and 11
hosts is unsupported.

A Windows host does draw the graphics pipeline for a slow link, but for the one it
finds for itself and not for the one it is told of, unless the client also sends
`CS_MULTITRANSPORT` (*The block, not the claim* below). Measured against a Windows 11
host without a GPU, with the pipeline passed and one full-screen moving picture at
1280×800, which over a LAN is about 34 frames a second at 114 KB each in RemoteFX
Progressive, and about 32 a second at 9 KB each where H.264 is taken. The picture
is `tests/rdp_motion.ps1`'s animation, not a video: bands of flat colour sliding
and changing hue under a sweeping square, every pixel changing each frame, so
no tile is skipped, but each is flat colour rather than a video's texture.
Neither figure is what a video costs; a real one is the last case below:

- **Told, nothing changes.** A client that took the detection of [MS-RDPBCGR
  section 2.2.14](https://github.com/andrewtheguy/ms-rdp-specs/blob/main/MS-RDPBCGR.pdf)
  and reported every bandwidth window as 2 Mbit/s, or as 200 kbit/s, was sent the
  same frames as one that declared a LAN, and so was one that took no detection
  and declared `connectionType` a modem or low-speed broadband. The host's
  detection over TCP was only a Bandwidth Measure Start and Stop around each few
  kilobytes it sent: no round-trip request, no connect-time phase, and never a
  Network Characteristics Result.
- **Acknowledged late, only the rate changes.** With each frame's acknowledgement
  held 200 ms the host drew 20 frames a second, and held 1.5 s about 3, every one
  still 114 KB.
- **Read slowly, the frames get smaller.** Behind a relay that read the host's
  socket at 8 Mbit/s the host drew 8 frames a second at 115 KB for about fifteen
  seconds and then 15.6 a second at 62 KB, and stayed there; at 2 Mbit/s it took
  the same one step, to 3.8 a second at 63 KB, and no second one in ninety
  seconds. Taking the detection as well changed neither the step nor when it came.
  H.264 took no step, and has none to take. Its regions state their quantization
  parameter ([MS-RDPEGFX section
  2.2.4.4.2](https://github.com/andrewtheguy/ms-rdp-specs/blob/main/MS-RDPEGFX.pdf)),
  and what moves is sent at 41, the coarsest of the three the host uses, over a
  LAN already; 33 and 25 are what it refines a still region to. Read at 1 Mbit/s
  it drew 12 frames a second at 10 KB, and at 500 kbit/s under 3 at 23 KB, each
  carrying more of the motion, all still at 41.
- **H.264 for the whole desktop, only the rate changes.** With `AVC_THINCLIENT`
  ([The pipeline, passed on](#the-pipeline-passed-on)) a Windows 11 laptop drew a
  full-screen video at 1280×800 in AVC444v2 alone, luma views only, 32 frames a
  second at 9.6 KB and 2.4 Mbit/s, its regions at 22, 30 and 38. Behind a page on
  1 Mbit/s, and behind a relay reading its socket at 1 Mbit/s, it drew 13 frames a
  second at the same 9.6 KB and the same three quantizers. Taking the detection as
  well, answered with what arrived through the relay — 1,854 measurements over 45
  seconds, 1,001 kbit/s in all — left the quantizers unchanged. The detector did
  not cause a further change: with or without it, the constrained link made the
  host cut its output from 32 to 13 frames a second and hold the stream to the
  link. That is one of the [adaptive responses Microsoft
  documents](https://learn.microsoft.com/en-us/azure/virtual-desktop/rdp-bandwidth);
  a quality change, a frame-rate change, and a codec change are alternatives, not
  one required response. Nor is the absence of a Network Characteristics Result
  evidence of failure: [MS-RDPBCGR section
  1.3.9](https://github.com/andrewtheguy/ms-rdp-specs/blob/main/MS-RDPBCGR.pdf)
  does not include that message in the continuous exchange over the main TCP
  connection.
- **Offered UDP and told, the quantizers move.** The same laptop, the same video,
  whole-desktop AVC444v2 and the detection, with the client also claiming UDP and
  turning down the one offer of it the host made, so that everything stayed on
  TCP. The host's detection changed at once: round-trip requests, and about a
  hundred Network Characteristics Results in 45 seconds, the first saying 512
  kbit/s and 400 ms before any measurement, which a client that did not claim UDP
  was never sent. Its encoder changed with it. Over the LAN every region went out
  at 22, in 26 KB frames, 30 a second at 6.3 Mbit/s, where a control run
  beside it without the claim was 22, 30 and 38 in 9.6 KB frames at 2.4 Mbit/s.
  Behind the relay at 1 Mbit/s it drew 21 frames a second at 5.6 KB, 76% of
  its regions at 38, where without the claim it drew 12.5 at 9.5 KB with 52% at
  38: a coarser picture at a usable rate.
  The claim without the detection changed nothing: 22, 30 and 38 at 2.4 Mbit/s
  over the LAN, and no results. So the host rate-controls its H.264 for a client
  that both takes the detection and offers UDP, without the UDP being used. The
  cases below that say UDP was offered or claimed were measured with that claim,
  which the session no longer makes.
- **The block, not the claim.** What the host acts on is `CS_MULTITRANSPORT`
  being there, not a transport named in it. `windows-ent-sandbox` at 1920×980, the
  full-screen explosions clip, whole-desktop H.264 and the detection taken
  (2026-12-23). Sent with no transport in its flags, the block got round-trip
  requests and Network Characteristics Results as the claim did, and no offer of
  UDP to turn down. Over the LAN, one run each, its first five seconds left out:

  | `CS_MULTITRANSPORT` | Results | Frames a second | A frame | Mbit/s |
  |---|---|---|---|---|
  | not sent | none | 31.7 | 9 KB | 2.3 |
  | no transports, `0` | 115 | 19.2 | 65 KB | 9.9 |
  | reliable UDP and Soft-Sync, `0x201`, turned down | 81 | 25.6 | 59 KB | 12.0 |

  Behind a 4 Mbit/s page, two runs each, it drew 14.4 and 17.9 frames a second
  for `0` and 18.5 and 16.4 for `0x201`, all at 3.2 to 3.5 Mbit/s. Behind a
  1 Mbit/s page, four runs each, it drew 3.5 to 12.9 for `0` and 1.8 to 11.2 for
  `0x201`, the slow runs of both being ones where it was told several times the
  page's rate; one run without the block drew 12.7. The laptop also began the
  detection for `0`; its picture was not measured. By region over the LAN, `0`
  had every Progressive first pass sent at 255 and the H.264 regions at 25,
  where without the block they were mostly at 50 and at 33 and 41. With H.264
  refused it had about half the Progressive tiles sent at 255, where without it
  few were. Soft-Sync alone, `0x200`, began
  it as well, and claiming RDP 10.12 in the core data (`0x00080011`)
  without the block did nothing. An empty block is a true statement in a field
  2.2.1.3.8 defines, but no text of MS-RDPBCGR or
  [MS-RDPEMT](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpemt/d22b606c-32c4-4647-b356-86f75e23a22c)
  says a host rate-controls for it, so it stays something measured, which an
  update may change. What Microsoft's own clients send was not read.
- **Offered UDP behind a slow page, the wrong link is reported.** Same again, with
  the host's link fast and a page on 1 Mbit/s behind the gateway instead, which
  is the case of a passed pipeline. Answered from what reached this client's socket, the
  host was told 8 to 20 Mbit/s: each measurement is a short burst that lands in
  the receive buffer before the page's pace holds the socket back. The host
  answered with the LAN's quality, regions at 22 and 30 in 33 KB frames, and so
  only 3.7 frames a second, a second or two behind the desktop. Without the claim,
  the same page got 13 frames a second at 9.6 KB. For a passed session the
  detection has to report the page's link, not the socket's.
- **Answered at the page's pace, the host follows the page.** So a session that
  takes the detection answers at the caller's pace (`Paced` in `session.rs`). The
  pace is read from how fast the caller composes while it is behind, by the
  frame-composed signal a page already sends:
  - a bandwidth measurement says it took no less than the caller would take
    over its bytes;
  - a round trip is answered once the frames waiting for the caller would have
    gone through at that pace, and the caller's distance after them.

  The distance is what the frame-composed signal does not carry: the gateway
  says it with `Input::caller_distance`, from the smallest recent round trip of
  the browser socket's pings, and the session holds every round trip for it,
  with frames waiting or none. It also says when the caller is behind: while a
  frame still waiting for it was handed over at least its distance ago. Answered at once on an idle link, a round trip
  timed only the hop to the host, and a page far from the gateway read as next to
  the host. A bandwidth measurement for a caller with nothing waiting says what
  arrived here, up to a ceiling (below), and everything stays on TCP. Nothing
  waits on the host. A first
  version, which held each reply until the caller had composed the frames before it, stalled a
  host drawing H.264 by region: the host held a frame's end for the reply, and
  the reply waited for that frame.
  - **1 Mbit/s page:** the host was told about 1.2 Mbit/s. It drew 17.7 frames a
    second at 6.4 KB, 66% of regions at 38, 0.1 to 0.25 s behind the desktop.
  - **4 Mbit/s page:** it was told 4.3 to 5 Mbit/s and drew 20 frames a second
    at 20.6 KB, at 22 and 30 with none at 38.
  - **1 Mbit/s page, paced, UDP not offered:** no Network Characteristics
    Results, and 13.1 frames a second at 9.5 KB as before.
  - **On a second host, `windows-ent-sandbox`, with a full-screen video and a
    1 Mbit/s page.** It was told 1.0 to 1.4 Mbit/s. With whole-desktop H.264 it
    drew 17.5 frames a second at 6.4 KB, 70% of regions at 38, about 0.2 s
    behind the desktop. With the H.264 by region a session may choose, it drew
    4.4 frames a second at 25.7 KB, 0.56 s behind; without the change, 5.0 at
    24.7 KB, 1.6 s behind. By region the desktop is mostly RemoteFX Progressive
    and ClearCodec, which this does not rate-control: 81% of Progressive first
    passes were at quality 25 either way.
  - **On `windows-ent-sandbox`, a page 150 ms away and unlimited, with
    whole-desktop H.264** (`ZDESK_UAT_ACK_DELAY_MS=150` in the link probe).
    With round trips answered at once the host concluded a base round trip of
    0 to 2 ms and drew 10.5 frames a second at 6.8 KB. Held for the page's
    distance, it concluded 151 ms and drew 20.2 frames a second at 6.3 KB, a
    median 14 to 71 ms behind the desktop. But it was told a median of 0.9 and
    then 1.7 Mbit/s of bandwidth, not the page's unlimited link: the pace was
    read while any frame waited, and a page that far away keeps frames waiting
    for its distance on any link. So the page counts as behind only while a
    frame still waiting for it was handed over at least its distance ago. The
    host was then told a median of 8.2 Mbit/s and drew 24.1 frames a second at
    27.9 KB, a median 14 ms behind. Behind a 1 Mbit/s page 150 ms away it was
    told 1.3 Mbit/s and drew 14 frames a second at 7 KB. The frames in flight
    still counted against `PASSED_AHEAD` and `PASSED_HELD`, which held the host
    to about three frames in each 150 ms; counted only once past the distance
    ([The pipeline, passed on](#the-pipeline-passed-on)), the unlimited page got
    30 frames a second at 28.6 KB, every H.264 region at 22, with the host told
    a median of 83 Mbit/s, and the 1 Mbit/s page 16.5 a second at 6.3 KB.
  - **With no pace known, no more than the page has shown.** A page with
    nothing waiting has no pace to read, and that is not a page known to be
    fast. The host believes a fast answer at once and forgets it slowly. It
    opens with bursts that grow while each is answered quickly, 3 KB to 40 KB
    inside a second, before the page has composed anything. Answered as they
    arrived here, a millisecond each, on `windows-ent-sandbox` with a
    full-screen video at 1920x980 and a page on 1 Mbit/s it concluded up to
    24 Mbit/s before the video began, and was still at 4 after fourteen
    seconds of answers at the page's pace. The stream stayed near 1 Mbit/s
    whatever it believed. What changed was the frames: one or two a second of
    50 to 150 KB at 15 Mbit/s and over, twelve of 9 KB at 1 to 3. Ten sessions
    drew 3.3 to 12.7 frames a second, five of them under 8. So with no pace
    known a measurement says no more than the greater of two things. One is
    the fastest the page was seen to take anything in the last two seconds,
    each thing over no less than 20 ms, which is as finely as a page says when
    it composed. The other is the bandwidth the host last said it had
    concluded, while the connection was made or since. A frame handed over in
    several runs is timed from the first of them. No more to the millisecond,
    which is all an answer says: rounded to the faster one, 3 KB at 512 kbit/s
    said 520, the host said 519 back, and what it believed crept up answer by
    answer with nothing shown. What the host believes is then not raised on no
    evidence, and the page raises it by what it takes.
    - **1 Mbit/s page:** the host's bursts stayed at 3 to 6 KB and its conclusion
      rose from 512 kbit/s to 1.0 to 1.2 Mbit/s and stayed. Nineteen sessions
      drew 10.4 to 12.7 frames a second at 8.4 to 10.1 KB. 150 ms away, 10.3
      and 11.1.
    - **4 Mbit/s page:** 19.4 to 23.0 frames a second at 17 to 19 KB, where it
      had drawn 16.5 and 17.8 at 22 to 26 KB.
    - **Unlimited page:** the conclusion took a few seconds to pass 20 Mbit/s
      and reached 20 to 50, where it had passed 100 at once. In the sessions
      the host kept up in, the stream was the same either way: 12.6 to
      12.8 Mbit/s at 29 frames a second. In the others it drew 13 to 25 frames
      a second while it believed several times what it sent: three sessions of
      nine without the ceiling and five of eleven with it, too few to tell the
      two apart. A page
      that takes 30 ms to decode each frame got 28 to 30 frames a second at
      9.3 to 12.9 Mbit/s, and 150 ms away 30 at 12.9.
    - **The value a client may state is not taken.** A Network Characteristics
      Sync ([MS-RDPBCGR section
      2.2.14.2.3](https://github.com/andrewtheguy/ms-rdp-specs/blob/main/MS-RDPBCGR.pdf))
      states a bandwidth outright, for a client reconnecting. Sent in place of
      every answer with 3000 or 500 kbit/s, the host drew the same 1.4 to
      1.6 Mbit/s for an unlimited page either way.
    - **A frame that draws nothing still says where the page is.** It takes
      the page no time, but whether the page is behind after it is what the
      next frame is read by. Left out, a page that had caught up stayed behind
      through the quiet that followed, the next small frame read as seconds in
      the composing, one round trip was held 56 to 64 s for a pace of a few
      hundred bytes a second, and the host drew nothing more.
  - **The same host over a LAN, by region.** Without the change, its H.264
    regions were at 25 and 33 and its Progressive first passes mostly at quality
    50, at 7 Mbit/s. With it, every H.264 region was at 25 and every first pass
    at 255, at 12 Mbit/s. So the coarse picture by region on a fast link is the
    host's fixed-quality mode, which the detection and `CS_MULTITRANSPORT` lift.
- **Without H.264, the same two lift RemoteFX Progressive.** `windows-ent-sandbox`
  over a LAN, H.264 refused, the full-screen moving picture. Taking neither, the
  host sent every tile's first pass at the stage of quality 50 and refined what
  stayed still to 75 and then to full: 33 frames a second of 114 KB, 30 Mbit/s.
  Taking the detection and claiming UDP, answered with what arrived here, it
  sent every tile whole in its first pass (`progressiveQuality` 255, the full
  table): 31 frames a second of 280 KB, 70 Mbit/s, under the same quantization
  tables. Behind a page on 27 Mbit/s, with the socket read as it came, it sent
  12 frames a second of 282 KB, still every tile whole, a third of a second
  behind the desktop.
- **A real video, over a LAN.** `windows-ent-sandbox` at 1920×980, a video
  full screen in place of the animation: the first 150 s of the clip
  wlshare's captures play (`Multicolored_Explosions-4k.webm`), scaled to the
  desktop as H.264 so the host's CPU went on its encoder, and played looped by
  ffplay (`tests/rdp_video.ps1`), 60 s a run, taking neither the detection nor
  UDP (2026-10-27). With H.264 refused the host drew 38.7 frames a second of
  51 KB, 15.9 Mbit/s, every first pass at the stage of quality 50, refined to
  75, and about 2% to full. With H.264 by region it was still Progressive
  almost whole: 13.7 Mbit/s, of which H.264 was 0.7, its regions at 33 and
  41. Preferring H.264 for the whole desktop, it drew 37.8 frames a second of
  9.7 KB, 2.9 Mbit/s, in AVC444v2 luma views alone, about 70% of its regions
  at 38 and the rest at 30 and 22. Every run was a median 11 to 47 ms behind
  the desktop.

The detector's and the link probe's earlier defects are fixed: the
connect-time count includes each payload's header, malformed requests are
refused, a continuous measurement counts inside the framing, `timeDelta` is at
least a millisecond, and a zero frame timestamp gives no lag. The measurements
above were repeated with the fixes. Every session with the pipeline takes the detector. One started with the
picker's H.264 full screen or H.264 region sends `CS_MULTITRANSPORT` too, and
answers at the page's pace; a High quality session does not send it and answers
with what its own connection measures, so the host draws its Progressive first
passes coarser and refines what stays still.

So what makes this host spend fewer bytes on a Progressive frame is its own socket
backing up, and the regions say what it does then ([MS-RDPEGFX section
2.2.4.2.1.5](https://github.com/andrewtheguy/ms-rdp-specs/blob/main/MS-RDPEGFX.pdf)):
the first pass of each tile goes out at the progressive stage of quality 25 where
over a LAN it is the stage of quality 50, under the same quantization tables. Ten
seconds after the socket is read freely again the host is back at 50. Through a
2 MiB receive buffer the same relay showed the host nothing, and its frames stayed
full size. A session with H.264 is built on this, and a High quality session
keeps clear of it ([The pipeline,
passed on](#the-pipeline-passed-on)).

## The two threads

```text
  caller  ──  Session, Input                  Receiver<Event> (EVENT_QUEUE)  ──  caller
     │  command queue                                    ▲
     ▼                                                   │
  the "rdp" thread: a current-thread runtime, select! over the socket and the queue
```

Every session gets an OS thread of its own and keeps it until the session ends.
Decoding a desktop is real CPU work, and on its own thread it runs beside the
engine's encoding rather than in turns with it. Input goes onto a queue the thread
drains between PDUs, so nothing outside that thread ever touches the connection.
Events come back on a bounded queue (`EVENT_QUEUE`): while a caller that falls
behind has it full, painted rectangles fold together on the thread and anything
else waits for room, leaving the socket unread.
Dropping the `Session` asks the thread to disconnect and waits for it, bounded, so
a session that has gone out of scope has really stopped.

## Static virtual channels

Each is asked for by what the session needs: `drdynvc` with the pipeline on
(`egfx` left on), the camera, or the microphone, which is the transport Display Control,
the graphics pipeline, the camera's two channels, and the microphone's channel
ride on; `cliprdr` always, and `rdpsnd` with `rdpdr` for a session started with sound — see
[Sound](#sound-ms-rdpea).

`SC_NET` numbers the channels in the order `CS_NET` named them and says nothing
else about which is which, so `connect.rs` pairs the numbers back up with the
names and hands the session a `Joined` — a number, and the header flags that
channel's chunks wear.

Each channel's chunks carry the flags derived from its `CS_NET` options.
[MS-RDPBCGR sections 2.2.1.3.4.1 and
2.2.6.1.1](https://github.com/andrewtheguy/ms-rdp-specs/blob/main/MS-RDPBCGR.pdf)
say that the server ignores `CHANNEL_OPTION_SHOW_PROTOCOL`, while
`CHANNEL_FLAG_SHOW_PROTOCOL` determines whether the channel header is delivered to
the application endpoint. The client nevertheless keeps the option and the chunk
flag paired. On the Windows host used for the protocol probe, omitting the flag
from `cliprdr` made the clipboard stop responding, while adding it to `drdynvc`
prevented Display Control from opening. `channel::SHOW_PROTOCOL` and the adjacent
tests record those two interoperability observations; they are not asserted as a
rule for every Windows release.

Static-channel PDUs can arrive while the main share is still completing its
capability exchange. `connect::activate` retains them and gives them to the live
session in arrival order. This matters for messages with no generic recovery
mechanism: for example, if the clipboard's opening Monitor Ready PDU were discarded,
the clipboard conversation would never begin. Later clipboard data requests can
still be retried; the invariant here is only that activation must not discard an
already-received channel PDU.

A channel PDU of any length travels either way. Half a megabyte of clipboard text
is a megabyte of UTF-16 against a 1600-byte chunk floor, so `proto/channel.rs`
splits an outbound PDU into chunks that each carry the whole length, and
reassembles an inbound one. An inbound PDU announcing more than 4 MiB
(`channel::MAX_PDU`) is read past and dropped rather than gathered: a novel on the
far end's clipboard then costs a report of its size instead of the session.

## Graphics

Two paths, chosen by the target's `egfx` key, `true` by default: the graphics
pipeline, passed to the caller in every session, and bitmap updates, decoded
here, with `egfx = false`. They never mix. With the pipeline offered it is the
only picture: the framebuffer is left unsized, a bitmap update is dropped
undecoded and no `Event::Paint` is sent. A host that has not confirmed the
pipeline `PIPELINE_WAIT` (20 s) after the share began, or after it closed the
channel, ends the session, as does one that joined no dynamic channel to carry
it.

### The graphics pipeline (MS-RDPEGFX)

The client sets `RNS_UD_CS_SUPPORT_DYNVC_GFX_PROTOCOL` in the GCC core data, and a
Windows host answers by opening `Microsoft::Windows::RDS::Graphics` over `drdynvc`
— the same dynamic channel transport Display Control rides, so `drdynvc` is asked
for whenever `egfx` is on. The client accepts the channel and at once advertises
its capability sets (`proto/gfx.rs::caps_advertise`). A session started
High quality advertises three: version 8, and versions 10 and 10.7 with
`AVC_DISABLED`, so the host never sends H.264 and draws with the pipeline's other
codecs alone. A current Windows host confirms 10.7, as it does for Microsoft's own
clients, and draws with the same codecs it does under 10; 10.1 to 10.4 add only
H.264, so they are left out. The host confirms one set and then draws.

Every set that has the flag carries `SMALL_CACHE`, a 16 MiB bitmap cache rather
than the 100 MiB a host otherwise assumes ([MS-RDPEGFX section
2.2.3.1](https://github.com/andrewtheguy/ms-rdp-specs/blob/main/MS-RDPEGFX.pdf)),
only for a page whose memory is tight (`Connect::cache`, from the session
socket's `tight_memory`). The cache is the page's: the compositor holds what the
host lifts into it, so a phone is not asked for 100 MiB of it. A desktop's page
is not held to the small one, since a host draws a desktop's repeated content
from its cache rather than again, which a Lossless session, all planar, needs
most. The compositor sizes its own budget from the set the host confirmed (3.3.1.4:
version 10.3 implies the small cache), at twice that cache, and refuses an entry
past it.

High quality is not lossless unless the host is told to be
([Lossless, by the host's policy](#lossless-by-the-hosts-policy)). Of the codecs
the host draws with by default, planar and uncompressed rectangles and ClearCodec's
raw and RLEX subcodecs carry their pixels losslessly. ClearCodec's NSCodec subcodec
shifts chroma bits away by its colour loss level ([MS-RDPNSC section
2.2.2](https://github.com/andrewtheguy/ms-rdp-specs/blob/main/MS-RDPNSC.pdf),
[MS-RDPEGDI section
3.1.9.1.4](https://github.com/andrewtheguy/ms-rdp-specs/blob/main/MS-RDPEGDI.pdf)),
3 on the probed host, and RemoteFX Progressive, which it uses for pictures and
whatever moves, is lossy too: it extends the RemoteFX codec, "a lossy image codec" ([MS-RDPRFX section
1](https://github.com/andrewtheguy/ms-rdp-specs/blob/main/MS-RDPRFX.pdf)), by
sub-band diffing and progressive passes ([MS-RDPEGFX section
3.1.8.1](https://github.com/andrewtheguy/ms-rdp-specs/blob/main/MS-RDPEGFX.pdf)),
and a tile at full progressive quality is still quantized by its region's
tables (3.1.8.1.3, and MS-RDPRFX 3.1.8.1.5). No capability flag of any set asks
a host for a lossless codec in its place (MS-RDPEGFX 2.2.3.1 to 2.2.3.10): the
flags size the cache, swap Progressive for the RemoteFX codec, take or refuse
H.264, and refuse the scaled mappings. What a client can have by asking is every
tile whole at full quality in its first pass, which a Windows host sends to one
that takes its network detection and sends `CS_MULTITRANSPORT`
([The connection sequence](#the-connection-sequence)). Lossless is the host's
setting alone.

A session started with either H.264 choice advertises otherwise, with `Connect::h264`, for a
caller that decodes H.264 itself
([The pipeline, passed on](#the-pipeline-passed-on)).

Every PDU the host sends on the channel is wrapped in RDP 8 bulk compression
(`proto/zgfx.rs`), a port of FreeRDP's decoder: a fixed Huffman table over
literals, matches into a 2.5 MB history shared by every PDU for the channel's life,
and runs of unencoded bytes. One wrapper may hold several RDPGFX PDUs, each
eight-byte-headed with its own length, and `proto/gfx.rs` decodes them in order.
The client's own PDUs — the caps advertise, each frame acknowledgement — go out raw, as MS-RDPEGFX 2.1 specifies: "Client-to-server
graphics messages are not encapsulated within any external structure". A Windows
host reads the RDPGFX header straight off the channel and fails its graphics
subsystem when it finds a wrapper there instead.

The host does not paint the desktop; it paints *surfaces* it creates and sizes,
maps them onto the output at an origin, and brackets drawing in StartFrame and
EndFrame. The client composes none of it: the commands are passed to the caller
([The pipeline, passed on](#the-pipeline-passed-on)), and composed by the
graphics crate's compositor, which the page runs. There `gfx.rs` keeps each
surface's pixels and the rectangles drawn into since the last frame, and at the
EndFrame copies those rectangles of every mapped surface into the framebuffer —
the shape of FreeRDP's `gdi/gfx.c`. Each EndFrame is acknowledged (`queueDepth`
unavailable); on the probed Windows host, withholding acknowledgements first
throttled and then stopped drawing. The EndFrame reaches the engine as
`Event::Frame`, the explicit boundary that replaces the engine's timer-based
flush. A monitor layout is answered by ResetGraphics, which the session
announces as `Event::Resize` without rebuilding the channels.

The support boundary is the set below, not every command or codec a current
Windows release could send. `examples/rdp_client_probe.rs` prints the codec and
command tally for the particular host and session under test, so a newly observed
kind is visible instead of being inferred from an earlier run.

| Graphics input | Implementation and observed boundary |
| --- | --- |
| Uncompressed and planar rectangles | Implemented. Planar uses the same `proto/planar.rs` decoder as bitmap updates. |
| ClearCodec | Residual, band and glyph layers are implemented with their caches, including raw, RLEX and NSCodec subcodecs (`proto/clear.rs`, `proto/nsc.rs`). These were the principal desktop updates on the probed Windows host. |
| RemoteFX Progressive | Reduce-extrapolate wavelets and RLGR1 are implemented in `proto/progressive.rs`. A region selecting the classic RemoteFX wavelet is rejected by name. |
| Surface commands | Surface-to-surface copy, surface-to-cache, cache-to-surface and solid fill are implemented. |
| Unknown or malformed input | A rectangle whose supported command cannot be decoded is left unchanged and logged. Invalid PDU framing ends the session; an unsupported codec or command is reported by name. |

ClearCodec draws over the surface's existing contents. Pixels not covered by a
layer remain unchanged, glyph cache entries capture the surface after their layers
are applied, and band columns can extend beside the nominal rectangle; all affected
pixels are included in the invalidation.

Progressive state is also retained per tile and surface between PDUs, including
coefficients and signs, so an upgrade pass refines the earlier pass. A region is
painted from every tile decoded since the graphics frame began and clipped to the
region's rectangles. [MS-RDPEGFX section
2.2.4.2.1.5](https://github.com/andrewtheguy/ms-rdp-specs/blob/main/MS-RDPEGFX.pdf)
permits a region to refer to tiles carried by an earlier region or PDU in the same
frame. The probed Windows host uses that form when a moved or minimized window
reveals the desktop.

Surface-to-surface copy reads the complete source before writing, which preserves
overlapping scrolls. Cache commands retain rectangles by slot, and solid fills are
clipped to their surface. When a compositor's graphics channel ends, an `info` log
records the codecs and commands it composed; a session that passes the pipeline
logs the commands at its end, and each codec as the host first draws with it.

### Lossless, by the host's policy

A Windows host draws the pipeline losslessly when its policy says so, and
`egfx` stays on for it. The policy is *Configure image quality for RemoteFX
Adaptive Graphics*, under Computer Configuration > Administrative Templates >
Windows Components > Remote Desktop Services > Remote Desktop Session Host >
Remote Session Environment, enabled and set to Lossless. Its registry value is
`ImageQuality` under `HKLM\SOFTWARE\Policies\Microsoft\Windows NT\Terminal
Services`: 1 is Lossless, 2 High, 3 Medium, the default, and 4 Low
(`TS_SERVER_IMAGE_QUALITY` in `TerminalServer.admx`). A session started after
`gpupdate /force` draws by it.

Measured on the probed host (2026-10-14) with a still photograph on its
screen, each session composed as the page composes it and compared with the
same desktop drawn with bitmap updates:

| Policy | What the host drew with | Pixels of the composed desktop that differ | The opening desktop |
| --- | --- | --- | --- |
| Not configured (Medium) | RemoteFX Progressive, and ClearCodec with NSCodec at colour loss level 3 | 46%, by up to 73 | 0.52 MB |
| Lossless | planar alone, at full colour without subsampling | none, at the opening and after two resizes | 7.6 MB |

The opening desktop is the commands unwrapped. What reaches the browser is
smaller by the host's own bulk compression, which is passed with them
([The pipeline, passed on](#the-pipeline-passed-on)): measured on a 3456×1802
desktop under Lossless (2026-10-15), the opening paint went from 25.7 MB
unwrapped to 18.8 MB as the host sent it, a desktop busy about half the time
1.47 times smaller,
scrolling 2.07 times and a video in a window 1.45 times, at 17 MB a second.

Measured again on 2026-10-31 at 1920×1080, H.264 refused, with a Windows
Server 2025 host set to Lossless against a stock Windows 11 host, each with a
window dragged, a text box scrolled and a 960×600 video playing, 15 s each
after a 3 s settle (a qa build of a scratch probe; its rig is kept beside the
probes, `tmp/lossless-probe/`):

| Case | Lossless host | Stock host |
|---|---|---|
| A window dragged | planar slivers, SurfaceToSurface and the cache: 1.5 KB a frame at 15–21 frames/s | Progressive: 19 KB a frame at 35 |
| A text box scrolled | SurfaceToSurface and planar line strips, 2.8–18 KB a frame at 13–17 | SurfaceToSurface and ClearCodec, 6.8 KB at 17 |
| A video in a window | planar alone, 590–610 KB a frame, 76–106 Mbit/s as sent, at 16–21 | Progressive, 18.6 KB a frame, 5 Mbit/s, at 34 |

Its planar rectangles are whole changed regions rather than 64×64 tiles, of
arbitrary widths and heights often a multiple of 64, and only two format
headers ever came: run-length coded with no alpha plane (`0x30`), nine in ten,
and plain with no alpha plane (`0x20`) where coding would not shrink them; no
colour loss or subsampling. Desktop and text came to 0.5–0.73 bytes a pixel,
video to 2.56; the host's bulk compression took a fifth off the video and
about two fifths off the opening paint. SurfaceToSurface and the cache of
64×64 tiles are drawn with as much as on the stock host, and both stop
11 frames unacknowledged. The Lossless host drew no more than 21 frames a
second even where each was a kilobyte or two, against the stock host's 35;
the two differ in edition as well as policy, so which of them that is was not
separated. wlshare's lossless tiles model this picture where the desktop is
still, and send what moves as a median predictor's residuals instead
([The tiles encoding](https://github.com/andrewtheguy/wlshare/blob/main/docs/architecture.md#the-tiles-encoding)).

Lossless takes no H.264 either. A session that offered it, with something
moving on the host's screen, was drawn with planar and uncompressed rectangles
alone, so an H.264 session against such a host ends
([H.264 asked for and not drawn](#h264-asked-for-and-not-drawn)). High quality
needs nothing changed for it: every codec the host chose is one the
compositor decodes losslessly, and the pipeline keeps its resize, which bitmap
updates do not have. So a target that needs a lossless picture keeps `egfx` on
and has its host set to Lossless; `egfx = false` is not the way to it.

### 4:4:4 and the host's policy

A Windows host is to draw its H.264 at full chroma when its policy says so. The
policy is *Prioritize H.264/AVC 444 graphics mode for Remote Desktop
Connections*, in the same place as the image quality policy above; enabled, "the
server will use H.264/AVC 444 as the codec in an RDP 10 connection where both
the client and server can use H.264/AVC 444" (its explanation in
`TerminalServer.adml`). Its registry value is `AVC444ModePreferred` under the
same key, 1 enabled and 0 disabled (`TS_SERVER_AVC444_MODE_PREFERRED` in
`TerminalServer.admx`), read when the Remote Desktop service starts. It is not
configured by default, and Microsoft gives the default chroma as 4:2:0, with
this policy and the image quality policy at High as the way to 4:4:4
([Azure Virtual Desktop](https://learn.microsoft.com/en-us/azure/virtual-desktop/graphics-chroma-value-increase-4-4-4)).

A third policy in the same place decides whether the host encodes H.264 on its
GPU at all: *Configure H.264/AVC hardware encoding for Remote Desktop
Connections*, registry value `AVCHardwareEncodePreferred`
(`TS_SERVER_AVC_HW_ENCODE_PREFERRED`). Its explanation: "When you enable
hardware encoding, if an error occurs, we will attempt to use software encoding.
If you disable or do not configure this policy, we will always use software
encoding." So a host left at its defaults encodes in software, GPU or not.

The client is not what holds 4:4:4 back. From version 10 the capability sets it
advertises leave a host both YUV444 layouts, and *H.264 full screen* adds
`AVC_THINCLIENT`, which says the client prefers YUV444 (MS-RDPEGFX 2.2.3.6). A
host encoding in software answers that with AVC444v2 in name only: every unit
carries a luma view alone (LC 1, 2.2.4.6), which is a 4:2:0 picture. The
desktop's text goes through it, sharpened only by the lower quantizer of what
has gone still ([The pipeline, passed on](#the-pipeline-passed-on)). *High
quality*, and *H.264 region* under a host's default policy, keep text sharp
because the host draws it there with ClearCodec and RemoteFX Progressive.

On a host encoding in software the AVC 444 policy does not change that. Tested
against `windows-ent-sandbox` (Windows 11 Enterprise 26200, no GPU) on
2026-11-10 with `examples/rdp_link_probe.rs`, each
setting after a restart of the Remote Desktop service, over 20 s of a desktop
left still and 20 s of a full-screen animation, the policies removed again
afterwards:

| Policy | H.264 full screen | H.264 region |
|---|---|---|
| Not configured | AVC444v2, luma views alone | ClearCodec and Progressive |
| AVC 444 enabled | the same | AVC444v2 for everything, luma views alone, QP 38, 30 and 22 |
| AVC 444 enabled, image quality High | the same | the same, QP 35, 27 and 18 |

No setting brought a chroma view. By region the policy moved the whole desktop,
the still opening desktop included, from ClearCodec and Progressive to the same
luma views as full screen. The hardware encoding policy was not set, so the host
encoded in software throughout.

Three further tries against the same host on 2026-11-11, with both policies
enabled, brought none either:

- **The host restarted.** Microsoft's page asks for a restart of the host, not
  of the service alone. After one, both sessions drew as in the table's last
  row.
- **A still picture of fine colour.** One-pixel red and blue columns and
  coloured text on coloured grounds, full screen and left still for 40 s
  (20 s of an animation is a picture that never settles). Both sessions drew
  luma views for a few seconds, by region until every one stated QP 18, and
  then nothing.
- **Another client.** FreeRDP 3.33 with `/gfx:AVC444:on` over the same still
  picture, which the host logged as a version 10.7 session at initial profile
  2048.

What the host encoded is in its own log, whatever the client. Its encoder reads
an undocumented key when the Remote Desktop service starts, `H264Encoding` under
the Terminal Services policy key, and with `Enable264Log` at 1 and `RecordPath`
naming a directory NetworkService can write, it writes a line for each encode
with `IsLuma`, the average QP and the bits. Every line said `IsLuma:1`, 141 for
an H.264 region session and 64 for FreeRDP's, both with the same key's
`EnableAlwaysChroma` at 1. So the luma views alone are the software encoder's
choice, not an answer to what zDesk advertises.

A host encoding in hardware does send chroma views. Tested on 2026-12-03 against
a Windows 11 Pro 26300 desktop with Intel UHD Graphics 630, with the hardware
encoding, AVC 444 and image quality High policies all set, after a restart of
the Remote Desktop service, the policies removed again afterwards. The host
logged event 170, "AVC hardware encoder enabled: 1, encoder name is Intel®
Quick Sync Video H.264 Encoder MFT", and drew chroma views in every session,
over a still desktop and under a full-screen animation, about 25 s each:

| Session | Still desktop | Animation |
|---|---|---|
| H.264 region | 351 luma views alone, 297 chroma views alone, 14 both | 594, 364 and 44 |
| H.264 full screen | 343 luma views, 294 lost | 552 and 366 |

No command failed to read, so full screen's lost units are its chroma views. By
region nearly every region stated QP 18 at quality 100. The same three policies
on `windows-ent-sandbox`, whose only adapter is Hyper-V's, the same day, brought
no event 170 and luma views alone: 687 by region and 696 full screen under the
animation, none lost. With no hardware encoder the host fell back to software,
as the policy says. So the chroma views come from the hardware encoder.

The AVC 444 policy is not needed for them. With the hardware encoding policy
alone on the same hardware host, the same day, full screen sessions logged event
170 and lost 41 of 98 units over the still desktop and 280 of 580 under the
animation, every lost unit a chroma view. By region the host drew no H.264 at
all, still or animated, only ClearCodec and Progressive, and logged no event 170
and an initial profile of 2: as on the sandbox, it is the AVC 444 policy that
moves a region session to H.264.

The luma views do not stand alone. A full screen session against the same host
under the hardware encoding policy alone, under the animation, had each view's
bitstream written out in the decoder's order (`tmp/avc444-refs`): 360 luma views
and 172 chroma views. Every slice of both views had `nal_ref_idc` 1, so each is a
reference picture, and the first chroma view was an IDR of its own, with its own
SPS, four units after the luma view's. Decoded with FFmpeg, the whole stream
decoded without an error; the luma views alone decoded without an error too, but
wrongly, at a PSNR of 5 dB against the same pictures decoded in the whole stream,
with large areas black or smeared. So a host that sends chroma views cannot be
shown at 4:2:0 by leaving them out: the stream is the two views together, and a
decoder given a chroma view's IDR and the units after it starts there.

The encoder log does not see them. On the hardware host it wrote 3,620 lines,
every one `IsLuma:1`, while chroma views were sent, so it is no record of the
hardware encoder's chroma views.

The host's `Microsoft-Windows-RemoteDesktopServices-RdpCoreTS/Operational` log
does not tell 4:4:4 apart either. Its event 162 logged "Initial profile: 2048"
for every full screen session, policy or not, and 2 for sessions by region
without it. Guides read 2048 as AVC444 in use, but it came both with chroma views
from the hardware host and without them from the sandbox, so it shows the
AVC444v2 framing, not full chroma. Event 170 is what says the hardware encoder
is in use.

Both H.264 sessions show the chroma views:

- **H.264 full screen** passes each view on as a unit of the surface's stream,
  marked with its rectangles, and the page puts them back together on the GPU
  ([The whole desktop, handed on as video](#the-whole-desktop-handed-on-as-video)).
  Against the hardware host under its hardware encoding policy alone, a still
  pattern of one-pixel red and blue columns and green and magenta rows, shown in
  headless Chromium (`tmp/avc444-colour`), kept 0.98 of the colour difference
  between neighbouring columns and 1.00 between rows, with no keyframe asked for
  after the opening's. Before, it dropped each chroma view as a lost unit and
  kept none, each column's colour averaged with its neighbour's, and the
  display started again at a keyframe for 40 to 48% of the units.
- **H.264 region** composes them by the specification (`avc.rs`). Against the
  hardware host under all three policies, the same pattern kept 0.99 of both.
  After a stream's first chroma view, none of its luma views is shown from the
  GPU, so every picture is copied out of the decoder
  ([The pipeline, passed on](#the-pipeline-passed-on)).

Where the two views are put back together, the picture is still not exact at
every pixel. The top-left of each 2x2 is carried by neither view: it comes back
from the luma view's average of the four only where it differs from that
average by the cutoff of 30 or more (MS-RDPEGFX 3.3.8.3.3), so a 2x2 across an
edge between colours whose chroma differs by less keeps the average there: a
tint on every other pixel along the edge, where it falls inside a 2x2. Red and
blue pixels on grey are such an edge. The specification gives the cutoff as a
step a decoder should take and need not, against the artifacts of H.264's
quantization ("an optional step and is not required in decoding"), and the
compositor (`FILTER_CUTOFF` in `avc.rs`) and the page (`CUTOFF` in
`frontend/src/avc444View.ts`) both take it, so they show it alike. What the
picture is without it has not been measured.

A 4:4:4 session is at full chroma only where the desktop is still. A host
encoding in hardware sends what moves in luma views alone, coarsely at first,
and the chroma view for it once it stops. Measured on 2026-12-11 against a
laptop encoding on its Intel GPU, H.264 full screen at 1280×800 at 1x in Chrome
on a Mac, the Info card's row reading *H.264 at 4:4:4* throughout
(`tmp/ghost-live`). A place counts as at half chroma from a luma view's
rectangle over it until a chroma view's, which is how the page paints it:

- **A video playing.** A 1080p video at 24 frames a second in Media Player,
  maximised, over 17 s: 608 luma views, 36 a second, each over three quarters
  of the picture on average, and 58 chroma views, 3.4 a second, half of them
  over 6% of the picture or less and one over more than half. On average 91% of
  the video's area was at half chroma. Of the luma views' coded macroblocks 40%
  were at a quantizer of 38, 38% at 30 and 22% at 22; the chroma views' were
  all at 22.
- **The video paused.** Luma views went on for 0.3 s, most of their coded
  macroblocks at 22, and then one chroma view named all of the 65% of the
  picture still at half chroma, which left none of it so.
- **An editor scrolled.** VS Code scrolled by the wheel for 4 s: 109 luma views
  and 27 chroma views. The part that scrolled, a fifth to a quarter of the
  picture, was at half chroma nearly throughout, its coded macroblocks at 38,
  30 and 22 in 44%, 25% and 32% of them. The chroma view for it came 100 ms
  after the scroll's last luma view, and in the page's picture it moved the
  chroma of 38,804 pixels by more than 4 levels, 10,847 of them by more than
  16, and the luma of 126.

So coloured text is at half chroma, and coarser, for as long as it scrolls, and
sharpens within a few tenths of a second of stopping; a video is at half chroma
for as long as it plays. The row says what the host sends, not what each part
of the picture is at.

A host encoding in software does neither. `windows-ent-sandbox` in the same
kind of session, the same day, coded the same video and an editor scrolled with
every coded macroblock at 22, the finest of the three, which is what it does
over a LAN once it is told the link
([The connection sequence](#the-connection-sequence)), sent no chroma view, and
sent its last unit 69 ms after the pause. The laptop, in the same kind of
session over the same LAN, kept its three quantizers.

A picture that is still can also be shown at half chroma for a moment, by the
gateway's own doing. The page shows the picture at the end of each batch it is
sent, and the gateway ends a batch where a host's frame ends, but it also cuts
one at 256 KiB (`MAX_BATCH_BYTES` in `src/wire.rs`), without marking it
continued. The host sends a frame's luma and chroma views together: in 22 to 26
of the 115 to 219 batches of each 1280×800 capture. The largest of those
batches was 43 KB, but a 3840×2400 keyframe runs to some 390 KB. So there a
luma view can be shown alone, at half chroma, until the batch with its chroma
view lands a few milliseconds later. A host does the same of its own accord
when it sends the two views in frames of their own, so this is left as it is.
Holding a cut batch for the rest of its frame would touch more than it is
worth: the batching is shared with a Mac's units, which do not mark a frame's
end the same way, and the page shows each batch it held as it draws it.

The Info card's *Host's picture* row says whether a session's H.264 is at full
chroma: *H.264 at 4:4:4* from the first chroma view on, and *H.264 at 4:2:0*
before it, read off each AVC444 command's `LC` (MS-RDPEGFX 2.2.4.5 and 2.2.4.6).
The codec's name says nothing of it: AVC444v2 from a host encoding in software
is 4:2:0, as above. A session from a host encoding in hardware opens at 4:2:0
too, since its first luma views come before its first chroma view. A host with
no GPU, `windows-ent-sandbox`, stays at 4:2:0 whatever its policies, so a 4:4:4
check against it can only show 4:2:0.

What the page shows of a 4:4:4 picture depends on the browser's decoder. Tested
on 2026-12-10 against a Windows laptop encoding on its Intel GPU, H.264 full
screen at 1280×800 at 1x, the row reading *H.264 at 4:4:4*: a still card of
one-pixel columns, rows and checkers in four pairs of colours of equal
brightness, beside coloured text on grounds of equal brightness, shown on the
host, and each screenshot of the page scored pixel by pixel against the colour
the card drew there (the card is `tests/avc444/card.html`):

| Browser and decoder | Stripe pixels right | Coloured text |
|---|---|---|
| Chromium in WSL, software (2026-12-03) | 100% | clean |
| Chrome 159 on a Mac (M4), software (`--disable-accelerated-video-decode`) | 97.8% or more | clean |
| Chromium on Windows, Intel UHD Graphics 630 (`chrome://gpu`: video decode hardware accelerated) | 99.2% or more | clean |
| Chrome 159 on a Mac (M4), VideoToolbox, the stream as the host says it | 99% or more | dotted along its edges |
| Chrome 159 on a Mac (M4), VideoToolbox, the stream handed over saying limited range | 98.2% or more | clean |
| Safari 27.2 on a Mac and on iOS, VideoToolbox (2026-12-11, judged by eye) | | clean |

None of the stripe pixels came back as the other colour of its pair, which a
chroma view a pixel out of place would give. In Chrome on a Mac decoding in
hardware the text is where the stream as the host says it goes wrong: against
the Mac's software picture, 3,413 pixels of the text differ by more than 30 at
the top-left of a 2x2 and 1,804 on its odd row, the even columns, which take
their chroma from the chroma view's U and V planes, against 2 on the odd
columns, which take it from its luma plane. Windows' hardware picture differs
from the Mac's software one by more than 30 at 863 pixels of the text, every one
the top-left of a 2x2, the one place where the cutoff above can turn a small
difference between decoders into a large one.

The card's moving box, once still, showed two things in the grey around it.
Where VideoToolbox converted the stream, dotted one-pixel lines of the box's
colour lay where its edges had passed, some 300 pixels a shot. No other run has
them, not the software ones, Windows' hardware one, nor the Mac's hardware one
handed the stream saying limited range: they went with the conversion. And in
every run alike a dotted line lies against the box's own edge wherever that edge
falls inside a 2x2: every other pixel of the row or column beside it, each the
top-left of its 2x2, close to (174, 110, 174) where the ground is (128, 128,
128). That one is the cutoff above, and no decoder's fault. Across such a 2x2,
two grey pixels, a red and a blue, the average is 24.6 from grey in U and 29.0
in V, both under 30, so the top-left keeps the average, which is that colour.

The Mac's decode is exact; what goes wrong is a conversion after it. The host's
stream says it is full range, `video_full_range_flag` in its sequence parameter
set. Chrome on a Mac asks VideoToolbox for video-range NV12 whatever the stream
is, so VideoToolbox converts each picture it has decoded, and its conversion
moves the chroma a quarter of a sample down as it squeezes the range: each U
and V sample comes out as three quarters itself and a quarter the sample below
it. A 4:4:4 picture is put back together sample by sample from both views' U
and V planes, so the shift shows as dots along coloured text; a 4:2:0 picture
only has its colour blurred a little downwards.

The decode check in `tests/avc444` shows it. It decodes 64 units a host sent,
luma and chroma views in order, with the browser's `VideoDecoder` under each
`hardwareAcceleration` setting, and compares every sample with FFmpeg's decode
of them. Chrome 159 on the M4 decoding in hardware gave NV12 converted to
limited range. Allowing for that, its luma was right everywhere, within 1, in
both views, but about 2% of its U and V samples were more than 2 off, by up to
35, in luma views and chroma views alike, from the first picture with anything
in it and for as long as a picture stood still. That filter over FFmpeg's
samples accounts for every one of them, to within 1. A VideoToolbox session of
our own on the same Mac (`tests/avc444/vtdec.m`) says whose conversion it is:
asked for video-range NV12 it gives Chrome's samples, the same in every byte,
and asked for full-range NV12, or for no format, it gives every sample exactly,
which is what Safari 27.2 gets, on a Mac and on an iPhone, whatever setting it
is asked for. Chrome's software decoder gives I420, every sample exact.

A stream that says limited range leaves VideoToolbox nothing to convert. With
that one flag cleared in each sequence parameter set, the check's last run,
Chrome's hardware decoder on the M4 gave NV12 labelled limited range with every
sample of the 64 pictures exact. The colour space a decoder is configured with
changes none of this, either way.

So where the page finds its decoder converting, by the black of a stream it
decodes when it loads (`frontend/src/rdpH264.ts`), it hands the decoder every
unit of a host's H.264 with the flag cleared in its parameter sets
(`frontend/src/h264Range.ts`), in full screen and in the composed pipeline
alike, and reads the pictures as the full-range samples they are. Through a
session on 2026-12-10, the M4's Chrome decoding in hardware then showed the
card's text clean: 1,196 of its pixels more than 30 off the Mac's software
picture, all but 3 the top-left of a 2x2, as Windows' hardware picture is.
Other decoders are handed the stream as it came.

#### Setting a host up for 4:4:4

A host needs a GPU with an H.264 encoder that Windows uses for Remote Desktop,
and its policy to use it. A virtual machine without one, such as a Hyper-V
guest, cannot: the policy falls back to software and sends no chroma view.

1. In the Local Group Policy Editor (`gpedit.msc`), under *Computer
   Configuration > Administrative Templates > Windows Components > Remote
   Desktop Services > Remote Desktop Session Host > Remote Session
   Environment*, enable *Configure H.264/AVC hardware encoding for Remote
   Desktop Connections*. Its registry value is `AVCHardwareEncodePreferred`, a
   DWORD of 1, under
   `HKLM\SOFTWARE\Policies\Microsoft\Windows NT\Terminal Services`. This is
   all *H.264 full screen* needs.
2. For *H.264 region* as well, enable *Prioritize H.264/AVC 444 graphics mode
   for Remote Desktop Connections* in the same place (`AVC444ModePreferred`, 1).
   Without it a session by region draws no H.264 at all. With it, every session
   by region draws the whole desktop in H.264, the still desktop included.
3. Restart the Remote Desktop service (`Restart-Service TermService -Force`,
   which ends the sessions connected), or the host.
4. Check the host's `Microsoft-Windows-RemoteDesktopServices-RdpCoreTS/Operational`
   log after a session starts: event 170 names the hardware encoder in use, as
   "AVC hardware encoder enabled: 1, encoder name is …". Event 162's initial
   profile of 2048 does not show 4:4:4 on its own. From the client, start a
   session with *H.264 full screen*: the Info card's *Host's picture* row reads
   *H.264 at 4:4:4* once the first chroma view has come.

The image quality policy (`ImageQuality`) is not needed for chroma views. Both
policies are machine-wide and change every Remote Desktop client of the host.

*High quality* takes no H.264, so the AVC 444 policy does not touch it.

### H.264 asked for and not drawn

A session started with H.264, full screen or by region, ends with an error once
its host shows it will draw none, rather than going on in the pipeline's other
codecs, which the session was not started for. Two things show it:

- **The confirmed set.** A set that leaves no H.264 (version 8, 8.1 without
  `AVC420_ENABLED`, or a later one with `AVC_DISABLED`, MS-RDPEGFX 2.2.3.1 to
  2.2.3.10) ends the session at the confirmation (`proto/gfx.rs::confirms_h264`).
  So does one that leaves H.264 but not the whole desktop, in a full screen
  session: `AVC_THINCLIENT` starts in 10.3, below which full screen advertises
  what region does, and a host that takes it confirms it with the flag on
  (`confirms_whole_desktop`). That error says to start the session H.264 region.
- **The opening frame.** A Windows host set to Lossless says nothing of it in
  the confirmation: against both advertises it confirmed 10.7, with
  `AVC_THINCLIENT` for the whole desktop (flags `0xc2`) and without it by region
  (`0x82`), as a host at its default does (`windows-ci-build` against
  `windows-ent-sandbox`, 2026-11-01). What tells them apart is the first frame
  that draws anything, judged by its codecs once it ends (`no_h264` in
  `session.rs`). Asked for the whole desktop, a host at its default drew that
  frame in AVC444v2, so one drawn without H.264 ends the session. By region a
  host draws H.264 only where something moves like video, so the opening frame
  says nothing of H.264 itself; a Lossless host drew it with planar alone, and
  one at its default with ClearCodec and then RemoteFX Progressive, so an
  opening frame of nothing but planar, uncompressed and alpha rectangles
  (`Fidelity::as_lossless_host`) ends either kind.

The error says what the host drew and to start the session High quality. A
browser that said it decodes no H.264 is not started such a session at all
(`ConnectError::NoH264`); the picker greys both choices for it.

Whether a host draws losslessly is read off the codecs it draws with, by
`fidelity.rs` in the graphics crate, and shown in the Info card's *Host's
picture* row for every session with the pipeline: it says the codecs, and is
lossless only for uncompressed, planar, alpha and ClearCodec without NSCodec.

### The pipeline, passed on

`Connect::egfx` offers the pipeline and has the session hand its commands to its
caller, which composes them: every session with the pipeline on. The channel is
still this client's: the capability exchange is as above, and so is writing each
frame's acknowledgement, which the host stops drawing without. Each message is
still unwrapped here, out of the bulk compression, and `Graphics::passing` reads
the commands by their headers alone (`proto/gfx.rs::commands`) and decodes three:
the confirmation, the reset, whose size the session announces, and each
EndFrame. It also reads each WireToSurface's codec, and a ClearCodec rectangle's
subcodecs, for the menu's *Host's picture* row (`Event::Drawn`). What goes out as `Event::Graphics` is the message as the host sent it,
still compressed, every one of them in order: each is compressed against the
ones before it, so the caller unwraps them with a history of its own, started
where the pipeline is (`Compositor::unwrap`). What the session says of a
message goes ahead of it — `Event::FramesMarked` for a confirmation and
`Event::Resize` for a reset — and the message names the last frame it ends,
with an `Event::Frame` after it. A message is not cut: compressed, it has no
boundary between its commands. A Windows host ends one at a frame's end, so in
practice each names the frame it ends, and one that ended two would have both
acknowledged once it is composed. No pixels are decoded, no surface is kept, and
the session's framebuffer holds nothing of what the pipeline draws.

What the session no longer knows is when a frame is finished, so the caller
says: `Input::frame_composed` once it has composed the run, and the host is
acknowledged then. The host paces itself by that. Measured against a Windows 11
host, it draws until eleven of its frames are unacknowledged and then one for
each acknowledgement, evenly, at whatever rate they come — a reported
`queueDepth` changes nothing — so a caller that composes more slowly than the
host draws sets the rate itself, and every frame it composes is one the host
drew for it. Acknowledged as each is composed, though, such a caller is left
eleven frames behind the desktop for as long as it is slower. So the session
keeps the host a few frames ahead of the caller instead (`PASSED_AHEAD`): while
more wait to be composed than that, the frames already composed go
unacknowledged, and the host's count fills with those; at that many, one is
acknowledged for each composed; below it, two; and once nothing waits,
everything is. A caller that keeps up is acknowledged at once, and no
acknowledgement outlasts the frames in front of it.

A frame waits only once it was handed over at least the caller's distance ago
(`Input::caller_distance`, the browser socket's smallest recent ping). Until
then it is on its way: a caller 150 ms away has every frame of the last 150 ms
in flight on any link. Counted as waiting, those held the host to three frames
in each 150 ms and left its socket unread, and a page on an unlimited link that
far away got 24 frames a second where a near one got 30. Counted from its
distance, it got 30. The socket below is left by the same count.

Late acknowledgements slow the host's frames and leave each one full size: a host
sends smaller frames only to a client its own socket backs up behind ([The
connection sequence](#the-connection-sequence)), and a session that read the
socket as it came would
hide a slow caller from it. That is what a session without `Connect::paced`
does, a High quality one: the socket is read as it comes, through the buffer it
came with, and a slow caller gets fewer frames, none of them coarser. With
`Connect::paced`, a session with H.264, while two frames wait to be composed
(`PASSED_HELD`) the socket goes unread, through a receive buffer of 32 KB
(`PASSED_RECEIVE_BUFFER`), and what the host sends next stays at the host. The
host is then held by its socket, and `PASSED_AHEAD`, which two waiting never
reaches, has nothing to do. Everything else on the connection waits with the
frames while it is unread — the pointer, the sound, the clipboard — as it does
behind a slow link to any client.

Only frames averaging 32 KB or more are waited on that way (`PASSED_HELD_BYTES`). The
host stops at eleven unacknowledged frames whatever their size, so small ones
never fill its socket, and leaving it unread shows the host nothing and takes
`PASSED_AHEAD` away: with H.264 frames of 9 KB and a caller composing twenty a
second, a socket left at two waiting kept the caller half a second behind the
desktop, and read as it came, under `PASSED_AHEAD`, a sixth of one.

Measured against a Windows 11 host drawing one full-screen moving picture at
1280×800, with a caller that took the frames as a link of a given rate would
(`examples/rdp_link_probe.rs`):

| The caller's link | Socket read as it came | Socket left while two wait |
| --- | --- | --- |
| Unlimited | 34 frames/s of 114 KB, 20 ms behind | the same |
| 27 Mbit/s | 30 frames/s of 114 KB, 140 ms behind | 30 frames/s of 114 KB, 160 ms behind |
| 8 Mbit/s | 8.6 frames/s of 116 KB, 474 ms behind | 16 frames/s of 62 KB, 454 ms behind |
| 2 Mbit/s | 2.0 frames/s of 118 KB, 1.9 s behind | 4.0 frames/s of 63 KB, 2.0 s behind |

At 20 Mbit/s the host stayed at full-size frames either way. The buffer and the
count were chosen on that picture: at one frame waiting and 16 KB the 8 Mbit/s
caller was 394 ms behind at 15 frames a second, and the 27 Mbit/s caller lost a
seventh of its frames to the wait for each read; at 128 KB the 8 Mbit/s caller
was 640 ms behind. The receive buffer bounds what the host can send in one round
trip, so a gateway far from its host is limited by it: 32 KB carries the 31 Mbit/s
of that picture only while the round trip is under 8 ms. So the socket has that
buffer only in a session with `Connect::paced`, from the first graphics pipeline
the host opens to the end of the session (`PassedSocket`). A host that closes the
pipeline has no other picture to send: it opens another, or the session ends.

With `Connect::h264` set to `H264::ByRegion` or `H264::WholeDesktop`, a session
started with the picker's *H.264 region* or *H.264 full screen*, the session
tells the host it takes H.264, which nothing here decodes: the advertise is
every set from version 8 to 10.4, and 10.7, none with `AVC_DISABLED`; 10.1 only
with the large cache, since it has no flag to ask for the small one, and a host
that settles on 10 in its place draws the same. With the large cache, 10.3, which
implies the small one (2.2.3.6), is left out by region, where a host settles on
10.2 in its place and draws the same, and kept for the whole desktop, which
starts there. 8.1 carries `SMALL_CACHE` with either cache, since `AVC420_ENABLED`
without it is not a combination the set allows (2.2.3.2). 10.5 and 10.6 are left out and 10.7 carries
`SCALEDMAP_DISABLE`, since from 10.5 a host may map a surface through the scaled
mappings, which this client ignores, and only 10.7 has a flag to say so. Version
10.1's capability data is sixteen reserved bytes where every other set's is four
bytes of flags, in the advertise and in a confirmation of it. `AVC_THINCLIENT`,
which asks for the whole desktop in AVC444 (MS-RDPEGFX 2.2.3.6), is set only by
`H264::WholeDesktop`, on every set from 10.3; `examples/rdp_link_probe.rs` asks
for it with `ZDESK_UAT_H264=whole`. Measured against a
Windows 11 host without a GPU: it confirms 10.7 and goes on drawing with
ClearCodec, Progressive and the caches, and draws what moves like video with
AVC420 in the same frames — a Main-profile stream for the surface, about fifteen
access units a second, Annex B with the parameter sets at each keyframe, each
unit behind a metablock naming the rectangles of the picture to show
(`proto/avc.rs`). With `AVC_THINCLIENT` the same host drew the whole desktop
with AVC444v2 and nothing else, every unit a luma view alone. That is not a finer
picture of what moves: its regions stated a quantization parameter of 38 while
moving and 30 and then 22 once still, three below the 41, 33 and 25 of the
AVC420 it draws otherwise, in frames of the same 9 KB, and the text of the
desktop goes through H.264 with them. Over a full-screen video it is the cheaper
of the two by far: 2.4 Mbit/s at 32 frames a second, where by region the same
video took 7.2 Mbit/s, 5.7 of it RemoteFX Progressive and 0.6 AVC420. On a slow
link it gives up frames and keeps its quantizers, unless the client takes the
network detection and sends `CS_MULTITRANSPORT`, as an H.264 session does
([The connection sequence](#the-connection-sequence)).

By region, the access units ride in the commands handed on, and the caller composes a run
that has any in three steps (`avc.rs`): `avc::scan` finds the units and the
surfaces whose streams have ended, the caller decodes each unit through its
surface's decoder and supplies the picture (`Compositor::supply`), and the run is
composed, painting the masked rectangles from those samples as full-range BT.709.
A hardware picture the browser labels full-range BT.709 is not supplied: the page
draws its masked rectangles from the GPU (`Compositor::show_on_gpu`).
A unit whose picture was not supplied leaves its rectangles as they were.
`a_real_host_draws_video_with_h264` in `examples/rdp_client_probe.rs` checks what is
passed against a host playing a video.

`Compositor` (`compositor.rs`) is the other half: the same compositor, fed the
commands that were passed. The page's WebAssembly module is a binding around it
(`frontend/wasm/egfx`), and `examples/rdp_client_probe.rs` composes what a real
host's session passes with it, test-side (`Page`). It is right only for a
pipeline it has followed from
its first command, which is why `Event::FramesMarked` is where a caller starts
one.

### The whole desktop, handed on as video

With `H264::WholeDesktop` the pipeline is not handed on. A Windows host asked
for the whole desktop in H.264 draws nothing else: one surface for each monitor
of the layout, mapped where the monitor is, each surface one H.264 stream of its
whole picture, every command a WireToSurface1 in AVC444v2, carrying its luma
view alone from a host encoding in software. Measured against a Windows 11 host, at 1280×800 on one monitor and
on two, over a desktop in use and over a full-screen video, the commands were
CapsConfirm, ResetGraphics, CreateSurface, MapSurfaceToOutput, StartFrame,
WireToSurface1 and EndFrame, and nothing else. So `Graphics::streaming` reads
each message here, out of its bulk compression, and hands on what a video
stream needs (`Event::Video`): each frame's access units, each with its surface,
each view's bitstream as the host coded it, at the frame's end; where each
surface is mapped, and when one is deleted (`Event::Surface`). The picture is
not cropped, and is coded with its height in whole macroblocks and its width in
whole pairs of them: a 1896×902 surface is a 1920×912 picture, from a host
encoding in software and from one encoding in hardware alike, whose last rows
and columns the page clips (`h264::Whole::macroblocks`;
`a_real_host_codes_each_size_as_a_picture_that_fits` in
`examples/rdp_client_probe.rs` checks it at several sizes). Anything
drawn with another codec or command is not shown, said once in the log. A
command whose H.264 does not read is `Event::UnitLost`, the surface's stream
having lost its place, and not the end of the session; so is a command that
carries a chroma view in AVC444's first layout, also said once, which no host
has been seen to send. A chroma view is a picture of the same stream as the luma
views, each coded against the others (MS-RDPEGFX 2.2.4.5), so the luma views
without it are a stream with pictures missing. An AVC444v2 command's views are
each a unit, the luma view's first, each with which view it is and the
rectangles its metablock shows (`View`), for the caller to put back together. A
host encoding in software sends none under `AVC_THINCLIENT`, even under its
AVC 444 policy; one encoding in hardware sent them as 40 to 48% of its units,
with or without that policy
([4:4:4 and the host's policy](#444-and-the-hosts-policy)). A stream starts
again only at a luma view's IDR: the first chroma view of a stream is an IDR of
its own, which a page with no luma view to put it together with cannot start at. Each
frame is acknowledged as one handed on is, when the caller says it has shown it
(`Input::frame_composed`), with `PASSED_AHEAD` as above.

A unit's metablock still names the rectangles of the picture to show. What is
outside them is what the picture already held: over 788 units of a full-screen
video and 196 of a desktop in use, a picture painted only through each unit's
mask matched the whole decoded picture in every sample of all three planes,
decoded with FFmpeg. So the caller shows each picture whole. That held of luma
views alone, from a host encoding in software. Where chroma views come, the
rectangles are what say where the picture is a luma view alone, at half chroma,
and where it is put back together with a chroma view (MS-RDPEGFX 3.3.8.3.3),
which is why they go on with each view. There the masks are needed: from a host
encoding in hardware, over a code editor scrolled at 1280×800, the whole decoded
picture of 273 of 280 luma views was not the picture painted through the masks,
by up to 42 levels of luma, so the page paints such a host's views inside their
rectangles only (`frontend/src/avc444View.ts`).

A stream starts at an IDR picture, and the host sends one only where it creates
a surface: none in 40 s of a desktop in use. Asking for one is
`Input::keyframe`. Measured against the same host:

- A Refresh Rect, or Suppress Output off and on, is answered with a P picture of
  the whole surface, about 108 KB at 1280×800 after a 5.5 KB one: no IDR, so
  nothing a decoder starting afresh can begin at.
- The capability advertise sent again on the channel is answered with a
  confirmation, a new surface and an IDR of 141 KB, and then the end of the
  session, ERRINFO_GRAPHICSSUBSYSTEMFAILED (`0x0000112F`).
- A monitor layout on Display Control the same as the desktop's is answered with
  a ResetGraphics of the same size, the surfaces deleted and created again, and
  an IDR of each, 90 ms after the layout, and the picture whole in a P picture
  50 ms after that, every time, with nothing on the desktop moved.

So `Input::keyframe` sends the layout the desktop has: the last one sent, or,
where none has been, the monitors the host laid out at the scale the session
opened at.

### What a scroll leaves behind

In H.264 full screen, text that has scrolled away can leave a faint trace of
itself where the screen is now blank, and the trace stays until that part of
the desktop is drawn again. High quality shows none. The traces are in the
host's stream, and are not cleared, because the only thing that clears them is
not cheap.

Measured on 2026-12-11 in Chrome on a Mac, decoding in hardware, at 1280×800 at
1x (`tmp/ghost-live`). Against `windows-ent-sandbox`, which encodes in software
at 4:2:0: VS Code maximised in its dark theme, on a file of code with ten blank
lines in every forty, scrolled by the wheel twenty notches down, up and down
again, and the page's picture taken 0.5 s, 3.5 s and 8.5 s after the last
notch.

- **The picture a scroll ends on is the host's last word.** The three pictures
  were the same: the host's last unit came as the scroll ended, and none
  followed. Every unit, that one included, was coded at a quantizer of 22 in
  every macroblock (FFmpeg's `-debug qp+mb_type`): told a LAN's link, the
  software encoder takes none of the steps from 38 through 30 to 22
  ([The connection sequence](#the-connection-sequence)). In the last unit
  3,372 of the 4,000 macroblocks were skipped, 550 predicted from the picture
  before and 78 coded on their own.
- **What it leaves.** In the blank lines the luma was up to 12 levels off the
  background's 18, in the shapes of the text that had been there. Counted over
  the whole picture, in the 8×8 blocks that High quality's settled picture of
  the same screen shows flat, 14,737 pixels in 840 blocks were more than 4
  levels off their block's median. High quality's own count is 0.
- **It is the stream.** FFmpeg's decode of the units the page was sent gave the
  page's picture, and the picture painted through each unit's mask was the
  whole decoded picture in all 130 units. So it is neither the browser's
  decoder nor a rectangle the page should have left alone: the encoder predicts
  each block from the picture before, and what is left of that picture after a
  quantizer of 22 is small enough for it to send nothing more.

A picture coded without the one before it is what clears them, and the host
sends one only when asked in one of two ways:

- **A keyframe** (`Input::keyframe`, the desktop's own layout sent again). The
  host reset its graphics and sent the new surface's IDR, 3.4 KB of an empty
  surface, and then the desktop in a P picture of 198 KB with 3,800 of its
  4,000 macroblocks coded on their own. That left 833 pixels in 53 blocks. The
  picture came 0.65 s after the page asked, and the page was black for 0.6 s of
  it: the reset is said to the page as a resize, which clears its canvas, and
  the IDR is the surface before anything is drawn on it.
- **Suppress Output off and on** (`Input::refresh`). No reset: a P picture of
  the whole surface, every macroblock coded on its own, black, 5.5 KB, and the
  desktop 0.1 to 0.4 s later in one of 186 KB. That left 64 pixels in 4 blocks.
  A rectangle smaller than the desktop in the PDU that allows updates again
  brought the whole surface all the same. That PDU alone brought nothing, and
  so did a Refresh Rect.

Against a laptop encoding on its Intel GPU, at 4:4:4, over a Java file in
VS Code scrolled fifteen notches each way: 5,999 pixels in 1,341 blocks after
the scroll, and 2,950 in 593 after a keyframe, which is an IDR of 267 bytes,
the luma view's picture 84 ms later in 140 KB and the chroma view's IDR 118 ms
after that in 111 KB. What is left after it is around the text and at each
2x2's top-left ([4:4:4 and the host's policy](#444-and-the-hosts-policy)), not
where text had been. That host does step from 38 through 30 to 22 while the
editor scrolls, and after the scroll every macroblock it coded was at 22, as
the other host's are throughout: the traces are what 22 leaves on either.
Suppress Output off and on is no use there: the host
answered with five P pictures of the whole surface, 150 KB between them, and
4,447 of 5,544 pixels were left.

Each host answered a keyframe asked for every 5 s, ten times and eight, without
ending the session.

A video paused leaves no such trace. A 1080p video with subtitles, played for
17 s in Media Player and paused, on both hosts: the paused picture differed
from the picture a keyframe then brought by some 16 levels of luma at most, and
a picture of the differences showed the paused frame's own shapes, not a
frame's or a subtitle's from before it. On the host encoding in hardware the
picture went on changing for 0.3 s after the pause, as its luma views reached
22 and its chroma view came; on the other it was the same at 0.15 s, 3 s and 8
s.

So a client could clear the traces by asking for a keyframe once a desktop that
moved has gone still, and zDesk does not. Each one resets the host's graphics
and costs some 200 KB from a host encoding in software and 250 KB from one
encoding in hardware at 1280×800, more at a larger size, after every scroll
that pauses; a host made to reset too often ends the session
(`KEYFRAME_UNANSWERED` in `src/rdp.rs`); and the page would first have to keep
its picture up through the reset. What it would take, should it be built: the
gateway counting the macroblocks each unit's rectangles cover since the last
keyframe, and asking once they are many and no large unit has come for a
second, no more often than every few seconds; a reset to the same size not
said to the page as a resize; and the page decoding a keyframe of such a stream
without showing it until the unit after it. Until then it is a
[known issue](known-issues.md#traces-of-text-left-after-scrolling-in-h264-full-screen),
and High quality is the picture without it.

### Bitmap updates

With `egfx = false` the pipeline is not advertised, so the server draws with bitmap
updates, decoded by the planar bitmap codec (`proto/planar.rs`) into the
client's framebuffer, the only picture it decodes, which the gateway sends as
tiles ([The tiles](architecture.md#the-tiles)). The client announces no drawing
orders either, so the path is bitmaps
throughout. The desktop keeps its opening size: without the pipeline a resize is
the Deactivation-Reactivation Sequence, which this client does not implement, so
Display Control is not taken without it, and a target with `egfx = false` offers
no resize at the picker. A server without the pipeline takes this path only with
`egfx = false`: with the pipeline offered its bitmap updates are dropped, and the
session ends when it has not confirmed one in time.

That is a deliberate narrowing, not an oversight, and not a limit of the protocol.
MS-RDPEDISP 1.3 has a server without the pipeline answer a monitor layout with a
Deactivation-Reactivation Sequence (MS-RDPBCGR 1.3.1.3): a Deactivate All, then
the Capabilities Exchange and Connection Finalization phases again on the same
connection, the server's Demand Active naming the new size. The client's Bitmap
capability set already says it takes one (`desktopResizeFlag`, MS-RDPBCGR
2.2.7.1.2). On a Deactivate All the client disables only its graphics and input
handlers (MS-RDPBCGR 3.2.5.5.1): the static channels and the dynamic channel
transport are joined in phases the sequence does not re-run, and MS-RDPEA 1.5 and
MS-RDPEDISP 1.5 end sound and Display Control only when their transport ends, so
nothing in the specifications stops the clipboard and sound while the share is
rebuilt, and a Wave Confirm is still due at once (MS-RDPEA 3.2.5.2.1.6).
MS-RDPEDISP 1.5 keeps Display Control from a session drawn with the RemoteFX
codec, which this path never advertises. What the client lacks is a session loop
that re-runs the capability exchange and finalization mid-session — without the
Persistent Key List (MS-RDPBCGR 3.2.5.3.17), under a new share ID — while the
channels stay served, and resizes the framebuffer once the share is live again.

Measured on 2026-10-13 against a physical Windows 11 Enterprise host, with a
sound playing on it, through a probe build of this client that took Display
Control without the pipeline and answered each Deactivate All with a Confirm
Active and the finalization PDUs (a local patch, not kept). The host answered every layout with a Deactivate All and a Demand
Active naming the new size, 0.1 to 0.9 s after the layout, and repainted the
whole desktop at it; sizes went 1280×800 through 1600×900 and 1920×1080 and
back, six times a run. The sound did not keep up: the host's audio redirection,
on its `AUDIO_PLAYBACK_DVC` channel, stopped at one of the reactivations in eight
runs of nine — the first, the second or the third, at random — its two-second
training probes with it, and once at a close of the channel, and it never
returned for the rest of the connection, while the next connection had sound at
once. Under the pipeline the same host kept the sound through ten resizes of
ten, with a gap of at most 300 ms at each. Holding the client's channel replies
while the share was down, sending the last Wave Confirms again once it was live,
and skipping the repaint request after it changed nothing; no reply was ever in
flight during the gap. The loss is the host's. The probe's reactivation was
compared step by step with FreeRDP's, the reference client that resizes this way
when its pipeline is off (`libfreerdp/core/activation.c`, `connection.c` and
`rdp.c`): on a Deactivate All it sets a flag and waits for the Demand Active,
answers with its usual Confirm Active, skips the Persistent Key List, sends the
same four finalization PDUs, waits for the server's four, and leaves every
channel as it was — its sound, dynamic channel and Display Control plugins have
no hook for the sequence at all. Nothing in it differs from what the probe sent.

The host's own records, read over SSH (by a local script, not kept, with the
`RdpCoreTS/Debug`, `RdpSoundDriver/Playback` and `Audio/Informational` logs
enabled for one run and disabled again), say the same from its side. Its core
logged every reactivation as a clean run of its state machine — Demand Active,
Monitor Layout, Confirm Active received, Synchronize, Control, Font Map — with
no error at the one where the sound stopped; its sound driver logged the
negotiation at connect and nothing after, neither at the resize the sound
survived nor at the one it did not; its `Remote Audio` endpoints stayed present
and `OK` for the rest of the connection; and its audio engine was still
rendering the player's stream into that endpoint, positions advancing at 44.1
kHz, forty seconds after the last wave reached this end. The host had the
sound and chose not to send it. Nothing from this end revives it: a close of the
sound channel from the client is not answered with a new one, and the static
`rdpsnd` channel, taken instead of the dynamic one, stalls the same way on the
fifth resize. What does move the odds is the length of the gap: with the
Confirm Active held back 400 ms the sound died at the first reactivation in six
runs of six, where the immediate answer loses about half of them. Whatever the
host's audio sender does while its share is down, it does not survive doing it
for long, and the shortest gap a client can offer is the host's own turnaround.
A resize that silences the sound half the time is no resize to offer. That,
beside the loop above, is why the sequence is left out for a resize the pipeline
does with one graphics reset. MS-RDPBCGR also allows the
sequence when a logon is attached to an existing session. Windows does not use it
there on either graphics path, measured by reclaiming a session left at another
size, so a mid-session Deactivate All or second Demand Active ends the session with
an error naming it rather than being carried.

The path is 32 bits per pixel and nothing else: the planar codec is the only one
decoded, and the interleaved run-length coding a shallower session would use is
not. The depth is asked for in the GCC conference and in the Confirm Active, but
the server's listener has the last word, and a Demand Active naming any other depth
is refused during the capability exchange. Measured on Windows Server 2025
Datacenter: its `RDP-Tcp` listener limits colour depth to 16 bits out of the box,
so `egfx = false` against it ends with *a server Bitmap capability set carries a
colour depth 0x10*. The same host connects and paints under the pipeline, which
negotiates its own pixel formats and ignores that limit. A Windows workstation's
listener allows 32 bits and takes either path. Such a server is reached with
the pipeline on, or with its "Limit maximum color depth" setting raised to 32 bits.

Windows sends each bitmap as one 64×64 tile of device pixels on a grid anchored
at (0,0), at any density: its x and y are multiples of 64, and only the tiles
the desktop's right and bottom edges cut short are smaller. Every one was
compressed, and each paints exactly the size it is sent at. Measured on
windows-arm on 2026-10-15, 1,949 bitmaps at 1440×900 at 1x, whose edge tiles
are 32 wide and 4 high, and 6,550 at 2880×1800 at 2x, whose bottom tiles are 8
high. A Mac's ZRLE tiles are the same size but start at each rectangle's origin
([ZRLE](apple-vnc-889.md#the-record-layer)).

Bitmap updates carry no frame boundary, so the engine flushes damage on a guess:
the 16 ms coalescer (`DAMAGE_INTERVAL` in `src/rdp.rs`) reconstructs boundaries by
timing — a quiet screen's damage leaves on the spot, and everything within one
interval after it waits for the deadline, coalesced. Under the pipeline the
EndFrame is the flush signal and that interval demotes to a 100 ms safety net
(`FRAME_NET`) hung past any real frame.

### Either way

A server names the desktop, and the framebuffer is one allocation sized by what it
says, so a size past `bitmap::MAX_DESKTOP_BYTES` — named in a Demand Active, a
ResetGraphics or a CreateSurface — ends the session before anything is allocated
for it. One compressed rectangle is held to the same ceiling, before its planes
are.

## The pointer

The pointer is not part of the framebuffer. RDP servers send the cursor's shape
rather than drawing it, and each shape goes to the browser as `cursor`, which
draws it on its own hardware pointer. A mouse move therefore costs the session
nothing at all, where compositing the pointer into the framebuffer put every one
of them through damage, the flush interval, an encode, the socket, a decode and a
paint. The server's own pointer *positions* are dropped: the browser's pointer is
already where the mouse is, and nothing here can move a hardware pointer.

## Resize and density

The Display Control Virtual Channel is opened whenever the graphics pipeline is,
at a kept size too. In a session started with resize it applies explicit
desktop-size requests, and in every session it matches the client's display
density as the window crosses screens: a monitor
layout carries `DesktopScaleFactor` beside the geometry, so a Retina client gets
twice the pixels with the host's UI drawn at 200% rather than the same UI
stretched. Every session, at a kept size too, opens at the client's density: the
core data's `desktopScaleFactor` (with a `deviceScaleFactor` of 100) and a desktop
in pixels at it, taken from the size and density the connect names. A later layout would not do: a Windows
host applies its size and its scale factor as two steps, and in between the desktop
is drawn at twice the pixels and 100%, every window at half its final size. The
opening density counts as applied only when the desktop comes back at the size that
asked for it; otherwise the session is 1x and the client's `hostDisplay` asks again
through Display Control. RDP reports no scale factor back, so the density here is
declared rather than measured. A session at a kept size asks only for its points
at 1x or at 2x, never the live desktop re-expressed, so the size the host lays out
says which density it is at; one laid out at another density than its screen's,
answering a layout the screen has since moved on from, is asked for again.
Each monitor of a layout carries its own scale factor ([MS-RDPEDISP] 2.2.2.2.1,
`DISPLAYCONTROL_MONITOR_LAYOUT`), and a second monitor shown in a browser tab of
its own states the density of the screen that tab's window is on, with its
window's points in pixels at it. It states the first's until the tab reports one,
and again once *All Displays* is no longer chosen; a tab closing or reloading
changes nothing.
The layout always says a monitor is upright: a window taller than it is wide is not a rotated
screen, and a server told otherwise turns the desktop on its side.

A size change that is *real* costs a graphics reset, which the client reports as a
new desktop size. Asking twice for the same
size triggers one change, and a request equal to the current size never triggers
one. A layout is asked for on a bounded schedule rather than once, because a
Windows host discards one sent before the session it is starting has settled and
acknowledges nothing either way — measured against a Windows 11 host, a
byte-identical layout was discarded 400 ms after the server's own Display Control
capabilities PDU and honoured 6.7 s into the same session. The ladder lives in the
engine (`LAYOUT_RETRY_DELAYS`), because a retry needs a clock and a policy and the
client owns neither.

## Virtual displays (beta)

`Connect::monitors`, from the target's `virtual_displays`, asks the host for that
many monitors of the session's size, the first the primary and the second against
the edge of it that `Connect::placement` names, the session's choice at the
picker: to its right or left, top-aligned, or above or below it, left-aligned.
Positions are relative to the primary's corner, which is always (0, 0)
([MS-RDPBCGR] 2.2.1.3.6.1, [MS-RDPEDISP] 2.2.2.2.1), so a monitor to its left or
above it has negative ones. It goes out twice. At connect, as
a `CS_MONITOR` block in the GCC conference ([MS-RDPBCGR] 2.2.1.3.6, `TS_UD_CS_MONITOR`)
beside the three blocks every connection sends, with the core data's desktop set
to the monitors' union; it is an extended block, so it is sent only to a server whose
X.224 Connection Confirm carried `EXTENDED_CLIENT_DATA_SUPPORTED`, and a server
without the flag is asked for one monitor and the one desktop it always gave. And
in every monitor layout a resizing session sends ([MS-RDPEDISP] 2.2.2.2), one
`DISPLAYCONTROL_MONITOR_LAYOUT` per monitor, the first flagged primary, each at
the size and scale factor `Input::resize` names for it: the same for every
monitor unless a display shown in a tab of its own follows that tab's window, the
second placed against the first's edge as at connect. The server's `MaxNumMonitors` and area ceiling arrive in
its capabilities as before, and every layout is held to both: no more monitors
than the server lays out, and no more than fit its area together, since a layout
past either is one a conforming server ignores in silence, so monitors are dropped
from the right until the rest fit. A first monitor that does not fit alone is not
sent. `Event::ResizeReady` carries the area over every
monitor together.

The host answers with one desktop spanning the monitors: a Demand Active naming
the union at connect, and a `ResetGraphics` naming it, with its monitor
definitions, after each layout. The framebuffer is that span, and the host maps
one surface onto the output per monitor. The definitions say where each monitor
is (`arrangement` in the graphics crate's `proto/gfx.rs`): their edges are
relative to the primary's corner, and the output starts at the leftmost and
topmost of them, so `Event::Resize` carries each monitor's place in the output
and its size, the primary first, wherever the host put them — beside one
another or stacked, in whatever order it lists them. It carries the output as
one monitor when the definitions do not make it up: none or one, an empty one,
two that overlap, or a union that is not the output's size. At connect, where
there are no definitions, the caller reads the equal monitors and the placement
it asked for off the union's size. The client reports the span as it does any
desktop. Which part of it a browser sees, and the pointer offset into it, is
the engine's (`View` in `src/rdp.rs`), and so is *All Displays*, which two
monitors start on and which shows the second column on a socket of its own
(`Tab`): nothing of it reaches the RDP client, which handles the one span
either way. Under the pipeline the span is composed in the browser, which is
told the column to show (`ServerMsg::GraphicsView`) and paints the second
column's tab from the same picture
([Two displays, one picture](architecture.md#rdps-graphics-pipeline-passed-through)).

Measured 2026-10-03 against a Windows 11 host, through `tests/ws_probe.py`: a
kept-size session asked for two 1440×900 monitors opened a 2880×900 desktop,
`CreateSurface 2, MapSurfaceToOutput 2`; a resizing session opened at two
1280×800 and a 1366×768 layout came back as one `ResetGraphics` of 2732×768 over
two monitors; and asked for 1280×800 beside 1024×700, it answered a 2304×800
`ResetGraphics` defining those two monitors, top-aligned. On 2026-10-03 the
second monitor placed left of, above and below the first came back the same way,
at connect and after a layout, and a position sent in the span's coordinates
landed on the monitor it was made on. Beta: one host, and
nothing of the second display has been held
against Microsoft's own client.

## The clipboard (MS-RDPECLIP)

Three pieces, and the seam between them is a format id and a `Vec<u8>`:

- `proto/cliprdr.rs` is the wire — Monitor Ready, Clipboard Capabilities, Format
  List and its response, Format Data Request and Response — and decides nothing
  about what a clipboard holds.
- `src/rdp_clipboard.rs` is that decision: `CF_UNICODETEXT` alone, the UTF-16
  conversions, and the line endings each direction needs.
- `ClipboardState` in `src/rdp.rs` is the policy, and it is the same policy the
  VNC engines present to the browser.

Both directions are lazy on the wire. A copy announces *which formats* it can be
had in, and the bytes cost a second round trip that happens only when somebody
pastes:

```text
  remote copies  ──  Format List  ──▶  gateway asks at once  ──▶  browser sees it
  browser copies  ──  Format List  ──▶  the remote asks when a person pastes
```

The gateway hides the first half from the browser by asking the moment a format
list arrives, so a remote copy reaches the panel unprompted exactly as it does on
the two VNC engines. The second half it cannot hide, and must not get wrong: every
Format Data Request is answered, including with nothing, because a request left
unanswered is an application on the far end stopped inside its own paste handler —
on Windows a window that has stopped repainting rather than an error anybody sees.
A `CB_RESPONSE_FAIL`, which a Windows peer sends without saying why and often
answers a second ask for, is retried on a bounded ladder
(`CLIPBOARD_READ_RETRY_DELAYS`) rather than forwarded to the browser as empty
text, which would wipe the panel over a transient refusal.

Each list this end sends is answered with a Format List Response, success only
once the host's own clipboard holds the formats it advertised and failure
otherwise ([MS-RDPECLIP section
3.1.5.2.2](https://github.com/andrewtheguy/ms-rdp-specs/blob/main/MS-RDPECLIP.pdf)).
The engine numbers each list it advertises, and the client tells it of each
answer which list's it is, the oldest still unanswered. Only the answer to the
newest list advertised is the one the Clipboard panel's Send is told, since each
list replaced the one before it; an answer that arrives after a newer list was
asked for settles nothing. A host that left a list unanswered, which the
specification forbids, would leave every later Send unanswered, and the panel saying
no answer came; the lists still owed an answer are not bounded, one for each
clipboard change.

Monitor Ready is what opens the channel, and this end says nothing on it before
answering that with its own capabilities: the two capability sets are what settle
the shape of every format list after them. The browser can be told the session is
up before the channel is, so a copy that arrives early is held — the most recent
one, since each advertisement replaces the last — and sent when the channel opens.

The client does not offer `CB_USE_LONG_FORMAT_NAMES`. Under [MS-RDPECLIP sections
2.2.2.1.1.1 and
2.2.3.1](https://github.com/andrewtheguy/ms-rdp-specs/blob/main/MS-RDPECLIP.pdf),
that selects fixed 36-byte short-name entries in both directions. The parser also
has a compatibility heuristic for a peer that ignores the negotiation: a body
whose length is not divisible by 36 is attempted as variable-length, null-terminated
UTF-16 long-name entries. This is leniency, not an exhaustive identification; an
ambiguous body divisible by 36 is treated as short names. A truncated ID or an
unterminated long name is malformed and ends the session. The peer's capability
set is logged, but it does not change this policy.

Transfers are capped at 512 KiB (`protocol::MAX_CLIPBOARD_BYTES`) and refused
rather than truncated, in both directions — a partial paste cannot be told from a
whole one. A remote copy too large even to receive is reported as its size, which
is what the panel says instead of showing text that is not there.

`examples/rdp_client_probe.rs` drives the whole of it against a real host, including
the part no gateway can do for itself: it takes the remote clipboard over, has the
remote paste it and copy what it pasted, and compares the bytes that come back
with the bytes that went out.

The same round trip, one layer up — through a live gateway, in the messages a
browser actually exchanges — is `tests/ws_probe.py`:

```sh
uv run tests/ws_probe.py --port 52888 --target <rdp target> --user admin     --clipboard "probe — 画面 ☕" --key-delay 6     --chord MetaLeft+KeyR --chord ControlLeft+KeyA --chord ControlLeft+KeyV     --chord ControlLeft+KeyA --chord ControlLeft+KeyC --chord Escape
```

`--clipboard` fetches what the remote holds and then puts that text on it; the
chords open the remote's Run dialog, paste, copy the paste back and close it. What
comes back is a `clipboard` message the gateway pushed unprompted, carrying the
text that went out — the Fetch, the push, the paste and the copy, in one run.

## Camera (MS-RDPECAM)

**Experimental**, for the reason [Camera frames](architecture.md#camera-frames)
gives: no container host can be redirected to, so the channel is unit tested against
the specification's own examples and checked against a real host by the probe, and
the stream itself — an application on the host opening the camera — is checked by
hand.

A session started with the camera, the picker's Camera tick, has a camera to offer, and asks for `drdynvc` when
nothing else did: MS-RDPECAM is two dynamic channels, and the host opens both. The
first, `RDCamera_Device_Enumerator`, a Windows host creates by itself for a client
with the dynamic channel transport. A Windows Server without the Remote Desktop
Session Host role never creates it, and Microsoft's own client gets no camera
against such a host either. On it the client asks for version 2, the host answers
with the highest it speaks that is not higher, and nothing more is said until the
gateway plugs the camera, which it does as the session connects. That plug is what
sends the Device Added Notification —
a display name, `zDesk Camera`, and the name of a device channel — and the host
then opens that channel by name. A version the client does not speak ends the
protocol on that channel, as MS-RDPECAM 3.2.5.2 requires.

`proto/rdpecam.rs` owns the protocol state. The state rules come from
[MS-RDPECAM section
3.1.1](https://github.com/andrewtheguy/ms-rdp-specs/blob/main/MS-RDPECAM.pdf):

| State | Requests and transitions |
| --- | --- |
| Deactivated | Only Activate Device is accepted. Other requests receive `NotInitialized`. |
| Activated | Each Activate increments a device-wide count. Start Streams enters Streaming; Deactivate decrements the count and returns to Deactivated only when it reaches zero. A Sample Request before Start Streams receives `InvalidRequest`. |
| Streaming | Sample Requests are accepted. Stop Streams returns to Activated. Deactivate stops the stream and decrements the activation count. |

Malformed and unknown requests receive `InvalidMessage`; failures of a Sample
Request use the Sample Error Response required for that request. Messages that are
responses rather than requests are discarded without a reply, avoiding an error
exchange with no terminating message. Versions 1 and 2 are implemented. Version 1
has no property requests; in version 2 this device reports no properties.

The implementation keeps one device state across every dynamic-channel instance
opened with the advertised device-channel name. Each request is answered on the
instance that carried it. Activations from all instances contribute to the one
count; closing an instance removes the activations it contributed and stops a stream
owned by that instance. Samples are returned on the instance that started the stream
or most recently requested a sample.

That multi-instance policy is based on a dated interoperability observation, not a
requirement that every host follow the same sequence. On 2026-09-13, the probed
Windows Enterprise host kept several instances open: Device Initialization used the
first, Device Control Initialization opened another before the first closed, and the
Camera app started a stream on one instance but requested samples on an unactivated
second instance. The app then tore the initial stream down, reopened the device and
ran a second stream. On that host without a GPU, requests also arrived more slowly
than the announced frame rate, exercising the queue's drop-to-keyframe policy.

The device is one color stream in one media type: H.264 at the geometry and rate the
browser's encoder announced, decoded on the host. The host chooses from that list of
one, so a Start Streams naming any other type is `InvalidMediaType`. The stream
description says the stream cannot be shared, as FreeRDP's client tells a Windows
host, because one encoder is behind it. Samples are one Annex B access unit each and
are never looked inside.

Samples are metered by the host: each Sample Request is owed one Sample Response, a
sample that arrives with nothing owed waits in a queue of eight, and past that the
queue is dropped whole and only a keyframe is taken until one comes — H.264 cannot
resume mid-GOP — with the browser asked for one once per gap. A new stream opens the
same way, on a keyframe.

The requests are also the only sign that something on the host still wants the
camera. MS-RDPECAM 1.3.5 has the host send a Stop Streams Request when it needs no
more samples, and the Windows Enterprise host probed on 2026-10-24 does not: closing
the Camera app ends its Sample Requests and nothing else, the stream left started
for as long as the session lasts. So the session thread times the host while it is
owed nothing: three seconds without a Sample Request (`CAMERA_IDLE`) and the stream
is idle, the sink is told it stopped, and the samples waiting for it are dropped;
the next Sample Request resumes it, from a keyframe, and the sink is told it
started. Neither is a protocol state — the device stays Streaming throughout, as
the host has it — and a host owed a sample is waiting on this end, so it is not
timed, unless the caller has said its camera failed (`Rdpecam::unavailable`) and
nothing owed will come. Then it is timed all the same, and going idle answers each
request still owed with a Sample Error Response; against the same host on the same
day the Camera app then stopped the stream and started it again, which is the
caller's next try. `Rdpecam::idle` and `Output::Idle` / `Output::Resumed` are the
state machine's side of it; the clock is the session's.

Unplugging answers every Sample Request still owed with an
error before the Device Removed Notification, so no request is left without its
response. A sample is far longer than one dynamic channel PDU, so it goes as a Data
First announcing its length and the Data PDUs after it (`dvc::pieces`, MS-RDPEDYC
2.2.3.1); every other message this client sends fits one.

The session thread runs all of it beside everything else on the connection, fed from
`rdp_client/camera.rs`: two queues, because a plug or an unplug must never be lost and
a late sample is worthless, so the device's commands queue without limit and samples
wait in a bounded queue that drops to a keyframe when it fills. The host's decisions
go to a `CameraSink` on that thread. `src/rdp_camera.rs` is the gateway's adapter: the
sink becomes `CameraBridge` signals, and the bridge's control becomes the session's
feed.

`examples/rdp_client_probe.rs` plugs a camera into a real host and, under
`ZDESK_UAT_CAMERA=1`, asserts that the host agreed version 2 and opened the
announced device's channel; `RUST_LOG=zdesk=debug` shows the host's device queries
and this end's answers.

## Microphone (MS-RDPEAI)

**Experimental.** A session started with the microphone, the picker's Microphone tick, tells the logon that the client captures
audio, asks for `drdynvc` when nothing else did, and accepts the one dynamic
channel MS-RDPEAI uses, `AUDIO_INPUT`. A Windows host opens that channel only
once an application starts recording, and closes the recording when the
application stops (seen on Windows 11, 2026-10-24). The browser opens `/ws/mic`
as the session connects and opens its microphone only between the host's Open
and that close; closing the socket or ending the engine stops the feed.

The host speaks first at every step. It sends its version and this end answers at
no higher than version 2. It lists the PCM formats it can record, and this end
offers exactly one 16-bit format it can produce: mono where possible, at 16 kHz
where offered, otherwise the lowest rate above 16 kHz or the highest below. Only
one- or two-channel rates from 8 to 48 kHz that form exact 20 ms groups from
48 kHz are candidates. When the host sends Open it names that format and the
number of frames each packet must contain; this end confirms it, replies success,
and gathers decoded PCM into packets of exactly that size. Each packet travels
as an Incoming Data PDU followed by a Data PDU, split across dynamic-channel
pieces where necessary.

The browser encodes mono Opus in voice mode at 16 kbit/s in 60 ms packets. The
gateway's `MicBridge` (`src/mic.rs`) decodes them at 48 kHz, emits 20 ms groups,
resamples and duplicates channels as the chosen host format requires, and hands
the PCM to `rdp_client/microphone.rs`. That session-side queue holds sixteen
groups and drops the oldest when full, because stale microphone audio is worse
than a gap. A host channel close or socket close flushes queued and partial
audio, so a later Open begins with a fresh stream. The protocol state machine is
`rdp_client/proto/rdpeai.rs`; `src/rdp_mic.rs` is its bridge adapter.

`examples/rdp_client_probe.rs` drives a real host's Recording panel in
`a_real_host_records_the_microphone`. With `ZDESK_UAT_MICROPHONE=1` it asserts
version negotiation, then feeds a tone for the host's level meter while the
device is open. Like the camera probe it runs only when named on the probe's
command line, and does not automatically inspect what the remote application
heard.

## Sound (MS-RDPEA)

A session started with sound asks for two more static channels, `rdpsnd` and `rdpdr`, and leaves
`INFO_NOAUDIOPLAYBACK` out of the Client Info PDU. One started without it sets the
flag and names neither channel, so the host's own audio settings are not touched
and the session has no audio device to redirect. That is the whole of the choice:
redirect, or leave alone.

`rdpdr` is device redirection with no devices in it (`proto/rdpdr.rs`). A Windows
host redirects no sound to a client that did not name it — measured here as a
session numbered an `rdpsnd` channel the host never spoke on, and recorded in
FreeRDP as "rdpsnd requires rdpdr to be registered" — so the client walks the
channel's opening handshake, announce, name, capabilities and an empty device
list, sent again when the host says the user is logged on, and there is nothing
after it: no I/O request could arrive.

A current Windows host carries the conversation on a dynamic channel,
`AUDIO_PLAYBACK_DVC`, rather than the static one, and the client accepts it when
audio was asked for. `proto/rdpsnd.rs` is the conversation, fed whole PDUs from
whichever transport they arrive on. The host speaks first at every step: it sends
its format list, this end answers with 44.1 kHz 16-bit stereo PCM alone and asks
for high quality; the host sends a training probe, echoed back; then Wave2
buffers, each confirmed by block number and each handed to the engine's
`AudioSink` — from there to the same `AudioBridge` every other engine feeds, on the
client's thread, never through the event queue. Each confirm goes out once its
buffer is with the sink, its timestamp the host's plus the milliseconds that took,
as MS-RDPEA 3.2.5.2.1.6 has it. Close keeps the format: a Windows host sends its
format list once per channel and a Close after every stream.

The measured part: a Windows host negotiates nothing until something plays. A
session opened onto a quiet desktop shows the dynamic channel opened and not a byte
on it, for as long as the desktop stays quiet, and a probe that asserts on the
format list fails there through no fault in the client. `examples/rdp_client_probe.rs`
asserts the negotiation only under `ZDESK_UAT_AUDIO=1`, which is the run's word
that a sound is playing on the remote; without it the counts are printed.

## What a host will not tell you

Four of the decisions above are measured, and they share a shape: the host does
not refuse, it simply stops answering. `CHANNEL_FLAG_SHOW_PROTOCOL` on the wrong
channel, a monitor layout sent too early, a Format Data Request left unanswered,
and `rdpsnd` named without `rdpdr` all look from here exactly like a working
session in which nothing happens. That is why the probes assert on what the *host* does — that it opens a
channel, takes a format list, resets the graphics to the size that was asked for —
rather than on what this client sent.
