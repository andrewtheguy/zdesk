//! Helpers shared by every protocol engine.
//!
//! Deliberately *not* a `trait Engine`: the engines have very little in common
//! beyond their `run(config, input_rx, frame_tx)` signature — which is the seam
//! (see [`crate::session`]). This module holds only the few things they genuinely
//! share.
//!
//! It also owns the socket policy, which is not just formatting: it is where a
//! remote host that has *gone away* is made noticeable. See [`tcp_connect`]'s
//! comments for what the kernel can and cannot tell us. Every engine's socket
//! comes from there, so a silent host is noticed on the same schedule whichever
//! protocol is carrying it, and the number [`keepalive_budget`] quotes to the user
//! cannot drift from any of them.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use log::warn;
use tokio::io::{AsyncRead, ReadBuf};
use tokio::net::TcpStream;
use tokio::time::Instant;

use crate::encode::VideoSink;
use crate::protocol::ServerMsg;

/// Idle time before the kernel starts probing a silent peer.
const KEEPALIVE_IDLE: Duration = Duration::from_secs(10);
/// Gap between probes once they have started.
const KEEPALIVE_INTERVAL: Duration = Duration::from_secs(5);
/// Unanswered probes before the socket fails.
const KEEPALIVE_RETRIES: u32 = 3;

/// Linux only in effect, and the half that is easy to leave out.
///
/// Keepalive probes are sent on an *idle* connection: with unacknowledged data
/// outstanding, the retransmission timer owns the socket instead, and its budget
/// (`tcp_retries2`) runs to roughly fifteen minutes. That is exactly the state a
/// user puts the socket in by clicking at a desktop that has frozen — so
/// keepalive alone would cover the session nobody is touching and miss the one
/// somebody is. `TCP_USER_TIMEOUT` bounds any unacknowledged byte, and while it
/// is set it also bounds the keepalive failure, so one number covers both.
///
/// Set above [`keepalive_budget`] so the idle case is still reported as a
/// keepalive timeout. macOS has no equivalent option; a gateway running there
/// keeps the retransmission budget for a busy socket, which runs to about fifteen
/// minutes.
#[cfg(target_os = "linux")]
const WRITE_TIMEOUT: Duration = Duration::from_secs(30);

/// How long the TCP connect itself may take.
///
/// A host that is switched off swallows SYNs, and the kernel's own retry budget
/// runs to about two minutes with the client showing "Connecting…" for all of
/// it — no client has a timeout of its own. Generous enough to cross a slow VPN.
///
/// Public because the RDP engine's first-desktop deadline is this plus
/// [`HANDSHAKE_TIMEOUT`]: its client connects on a thread of its own, so the two
/// budgets are summed there rather than run one after the other here.
pub const TCP_CONNECT_TIMEOUT: Duration = Duration::from_secs(20);

/// How long a protocol handshake may take once the TCP connect has succeeded.
///
/// A host that accepts the connection and then says nothing is a hang no socket
/// timeout catches. Long enough for CredSSP or a DES challenge on a loaded server.
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(30);

/// How long a silent host takes to be noticed: idle, then every probe.
///
/// Exposed so an error message quoting the number cannot drift from the
/// constants behind it.
pub fn keepalive_budget() -> Duration {
    KEEPALIVE_IDLE + KEEPALIVE_INTERVAL * KEEPALIVE_RETRIES
}

/// Connect to a remote, with the socket settings every engine wants.
///
/// `dest` arrives already formatted by [`host_port`] because each caller keeps it
/// for its own later error messages.
///
/// The keepalive is the point of this function. Without it a host that vanishes
/// without a FIN — powered off, or cut from the network — leaves the engine
/// blocked on a read forever, and the client holds a frozen desktop with nothing
/// to say. What it proves is narrow but real: that the peer's *kernel* is still
/// answering. For a plain RFB server that is the whole of it — a server process
/// that wedges behind a kernel which still answers reads as an idle desktop, and
/// RFB offers no probe to close that gap. An RDP host and a Mac have a beat of
/// their own, which [`Silence`] listens for.
pub async fn tcp_connect(dest: &str) -> anyhow::Result<TcpStream> {
    let stream = tokio::time::timeout(TCP_CONNECT_TIMEOUT, TcpStream::connect(dest))
        .await
        .map_err(|_| {
            anyhow::anyhow!(
                "TCP connect to {dest}: no answer after {}s",
                TCP_CONNECT_TIMEOUT.as_secs()
            )
        })?
        .map_err(|e| anyhow::anyhow!("TCP connect to {dest}: {e}"))?;
    // Input events are tiny and latency-critical; never coalesce them.
    stream.set_nodelay(true).ok();
    if let Err(e) = arm_liveness_probes(&stream) {
        // Not a reason to refuse a session that otherwise works, but said out
        // loud rather than swallowed: this is a guarantee we no longer have.
        warn!("engine: could not arm TCP keepalive for {dest}: {e}");
    }
    Ok(stream)
}

/// Connect to a remote and run its handshake, reporting any failure to the client.
///
/// The two engines that need this had the same fifteen lines each: bound the
/// handshake, warn, send the `ServerMsg::Error` the picker will show, and give up.
/// `None` means the caller has nothing left to do — it has already been reported.
///
/// The budgets are sequential on purpose, and this is the reason the helper takes
/// a closure rather than a future: the TCP connect has its own deadline inside
/// [`tcp_connect`], and wrapping both in one timeout meant a slow connect ate the
/// handshake's time and was then reported as a handshake that took the full
/// budget. Now a host that is slow to answer is a connect failure, and only what
/// happens after the socket is up is measured against `budget`.
///
/// `protocol` is the log-line prefix (`"rdp"`); the client-facing message
/// uppercases it, which is the form both engines already used.
pub async fn connect_and_handshake<T, F, Fut>(
    protocol: &str,
    dest: &str,
    budget: Duration,
    sink: &VideoSink,
    handshake: F,
) -> Option<T>
where
    F: FnOnce(TcpStream) -> Fut,
    Fut: Future<Output = anyhow::Result<T>>,
{
    let report = async |message: String| {
        let _ = sink.msg(ServerMsg::Error { message }).await;
    };
    let stream = match tcp_connect(dest).await {
        Ok(stream) => stream,
        Err(e) => {
            warn!("{protocol}: connect failed: {e:#}");
            report(format!("{} connect failed: {e}", protocol.to_uppercase())).await;
            return None;
        }
    };
    match tokio::time::timeout(budget, handshake(stream)).await {
        Ok(Ok(value)) => Some(value),
        Ok(Err(e)) => {
            warn!("{protocol}: connect failed: {e:#}");
            report(format!("{} connect failed: {e}", protocol.to_uppercase())).await;
            None
        }
        Err(_) => {
            warn!("{protocol}: handshake with {dest} timed out");
            report(format!(
                "{} connect failed: {dest} did not finish the handshake within {}s",
                protocol.to_uppercase(),
                budget.as_secs()
            ))
            .await;
            None
        }
    }
}

/// For how long a host's socket has been asked for bytes and had none, as its
/// reader saw it: what a [`Silence`] is judged from.
///
/// Not the time since the last byte. A reader that is elsewhere, waiting on the
/// browser to take what it already read, is not listening, and what the host sent
/// meanwhile sits in the kernel unread. So the clock runs from a read that came
/// back empty-handed, stands still while the reader is [away](Ear::away), and is
/// stopped by a read that returns and by nothing else: a reader's absence is
/// neither the host's silence nor its word.
#[derive(Clone, Default)]
pub struct Ear(Arc<Mutex<Hearing>>);

#[derive(Default)]
struct Hearing {
    /// When the socket was first asked and had nothing, moved later by the time
    /// the reader has since spent away.
    quiet_since: Option<Instant>,
    /// When the reader stopped asking, while it has not asked again.
    away_since: Option<Instant>,
}

impl Ear {
    /// `reader` with this ear on it, which is how it hears.
    pub fn on<R>(&self, reader: R) -> Heard<R> {
        Heard {
            reader,
            ear: self.clone(),
        }
    }

    /// The reader has stopped asking, of its own accord, until its next read:
    /// a read it holds back, or leaves for other work, is not a host that says
    /// nothing. The clock stands where it was. Said again while away, it changes
    /// nothing.
    pub fn away(&self) {
        self.0
            .lock()
            .unwrap()
            .away_since
            .get_or_insert_with(Instant::now);
    }

    /// For how long the socket has had nothing for a reader that was asking.
    fn quiet_for(&self, now: Instant) -> Option<Duration> {
        let hearing = self.0.lock().unwrap();
        let until = hearing.away_since.unwrap_or(now);
        hearing
            .quiet_since
            .map(|since| until.saturating_duration_since(since))
    }
}

/// A host's reader, with an [`Ear`] on it.
pub struct Heard<R> {
    reader: R,
    ear: Ear,
}

impl<R: AsyncRead + Unpin> AsyncRead for Heard<R> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let this = self.get_mut();
        let read = Pin::new(&mut this.reader).poll_read(cx, buf);
        let mut hearing = this.ear.0.lock().unwrap();
        // Asking again: the time away was not the host's to fill.
        let away = hearing.away_since.take();
        match read {
            Poll::Pending => {
                let now = Instant::now();
                hearing.quiet_since = Some(match (hearing.quiet_since, away) {
                    (Some(since), Some(away)) => since + now.saturating_duration_since(away),
                    (Some(since), None) => since,
                    (None, _) => now,
                });
            }
            // Bytes, the end or an error: each is the socket answering.
            Poll::Ready(_) => hearing.quiet_since = None,
        }
        read
    }
}

/// How often a [`Silence`] looks at its [`Ear`] while the host is answering.
const SILENCE_LOOK: Duration = Duration::from_secs(1);
/// And while it is not, so that the host's first word lifts the notice.
const SILENCE_LOOK_SILENT: Duration = Duration::from_millis(200);

/// Whether a host that speaks at least every so often has stopped.
///
/// The kernel's probes take [`keepalive_budget`] to end a session whose host has
/// gone, and for all of it the browser shows the last picture and sends input at
/// nothing. A host with a beat of its own — one that says something on a quiet
/// connection at an interval it keeps — can be found silent sooner than that, and
/// said to be: [`ServerMsg::HostSilent`]. The session is not ended here. The
/// kernel still does that, and a host that answers again is said to have.
///
/// Watches nothing until [`Silence::expect`] names the longest the host goes
/// without a word, since a host with no beat is silent whenever its screen is
/// still.
pub struct Silence {
    ear: Ear,
    limit: Option<Duration>,
    silent: bool,
    look: Instant,
}

impl Silence {
    pub fn new(ear: Ear) -> Self {
        Self {
            ear,
            limit: None,
            silent: false,
            look: Instant::now(),
        }
    }

    /// The reader has stopped asking, of its own accord ([`Ear::away`]).
    pub fn reader_away(&self) {
        self.ear.away();
    }

    /// Whether the host has been said to speak at all.
    pub fn expects(&self) -> bool {
        self.limit.is_some()
    }

    /// The host says something at least every `limit`, short of which nothing is
    /// made of its silence.
    pub fn expect(&mut self, limit: Duration) {
        if self.limit.is_none() {
            self.look = Instant::now() + SILENCE_LOOK;
        }
        self.limit = Some(limit);
    }

    /// When to [`Self::look`] next, or `None` for a host nothing is expected of.
    pub fn next_look(&self) -> Option<Instant> {
        self.limit.map(|_| self.look)
    }

    /// Look at the ear: `Some` when the host has just gone silent (`true`) or has
    /// just answered again (`false`).
    ///
    /// A look that comes a whole interval late was kept from looking, and what
    /// kept it may have kept the reader from reading too, so it concludes nothing
    /// new of a host that was answering and looks again.
    pub fn look(&mut self, now: Instant) -> Option<bool> {
        let limit = self.limit?;
        let late = now.saturating_duration_since(self.look) >= SILENCE_LOOK;
        let quiet = self.ear.quiet_for(now).is_some_and(|quiet| quiet >= limit);
        let silent = quiet && (self.silent || !late);
        self.look = now
            + if silent {
                SILENCE_LOOK_SILENT
            } else {
                SILENCE_LOOK
            };
        (silent != self.silent).then(|| {
            self.silent = silent;
            silent
        })
    }
}

/// Ask the kernel to notice a peer that has stopped answering.
fn arm_liveness_probes(stream: &TcpStream) -> std::io::Result<()> {
    let socket = socket2::SockRef::from(stream);
    // No `cfg` around these three: socket2 supports all of them on both targets
    // this gateway ships for (`with_time` is `TCP_KEEPALIVE` on macOS and
    // `TCP_KEEPIDLE` elsewhere). Whole seconds, because some platforms truncate.
    socket.set_tcp_keepalive(
        &socket2::TcpKeepalive::new()
            .with_time(KEEPALIVE_IDLE)
            .with_interval(KEEPALIVE_INTERVAL)
            .with_retries(KEEPALIVE_RETRIES),
    )?;
    #[cfg(target_os = "linux")]
    socket.set_tcp_user_timeout(Some(WRITE_TIMEOUT))?;
    Ok(())
}

/// Format a `host:port` destination for `TcpStream::connect`, bracketing bare
/// IPv6 literals (e.g. `fdb8::20` -> `[fdb8::20]:3389`).
pub fn host_port(host: &str, port: u16) -> String {
    if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

/// Clamp a browser pointer coordinate into the protocol's `u16` range.
///
/// [`crate::protocol::ClientMsg::MouseMove`] carries `i32` because that is what
/// the DOM produces, and a drag off the canvas edge legitimately reports
/// negative or oversized values. Clamping — rather than dropping the event —
/// keeps a drag that leaves the canvas pinned to the edge instead of freezing.
pub fn clamp_u16(v: i32) -> u16 {
    v.clamp(0, i32::from(u16::MAX)) as u16
}

/// One display of a remote's arrangement, in the space its pointer positions are
/// addressed in: where it starts, and its size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// `point`, made on display `from` of `displays` and already offset into their
/// arrangement, held on a display: as it is where it lies on one, and otherwise
/// at the nearest point of the nearest, `from` where two are as near.
///
/// The union of displays of different sizes is not its bounding rectangle, so a
/// position held only inside that rectangle can lie on no display: below the
/// shorter of two side by side, or beside the narrower of two stacked. The page
/// lets a held drag's positions through past any edge while another display is
/// shown beside it (`frontend/src/remotePoint.ts`), so which of them are on a
/// display is decided here.
pub fn hold_on_display(point: (i32, i32), displays: &[DisplayRect], from: usize) -> (i32, i32) {
    let held = |display: &DisplayRect| {
        let last = |start: i32, length: i32| start.saturating_add(length.max(1) - 1);
        (
            point.0.clamp(display.x, last(display.x, display.w)),
            point.1.clamp(display.y, last(display.y, display.h)),
        )
    };
    let away = |at: (i32, i32)| {
        let (dx, dy) = (
            i64::from(at.0) - i64::from(point.0),
            i64::from(at.1) - i64::from(point.1),
        );
        dx * dx + dy * dy
    };
    displays
        .iter()
        .enumerate()
        .map(|(index, display)| (held(display), index != from))
        .min_by_key(|&(at, other)| (away(at), other))
        .map_or(point, |(at, _)| at)
}

#[cfg(test)]
mod tests {
    use tokio::sync::mpsc;

    use super::*;

    const LIMIT: Duration = Duration::from_secs(8);

    /// A watched host, the writing end of its socket, and a task reading whatever
    /// it sends, a byte at a time, as an engine's read loop does.
    fn watched() -> (Silence, tokio::io::DuplexStream) {
        use tokio::io::AsyncReadExt as _;
        let (host, here) = tokio::io::duplex(64);
        let ear = Ear::default();
        let mut reader = ear.on(here);
        tokio::spawn(async move { while reader.read_u8().await.is_ok() {} });
        (Silence::new(ear), host)
    }

    /// Look every time the watcher asks to, for `span`, and say what it found.
    async fn looked(silence: &mut Silence, span: Duration) -> Vec<bool> {
        let until = Instant::now() + span;
        let mut found = Vec::new();
        while let Some(at) = silence.next_look().filter(|at| *at <= until) {
            tokio::time::sleep_until(at).await;
            found.extend(silence.look(Instant::now()));
        }
        tokio::time::sleep_until(until).await;
        found
    }

    #[tokio::test(start_paused = true)]
    async fn a_host_that_misses_its_beat_is_silent_until_its_next_word() {
        use tokio::io::AsyncWriteExt as _;
        let (mut silence, mut host) = watched();
        silence.expect(LIMIT);
        // A beat every four seconds is a host that is there.
        for _ in 0..3 {
            assert_eq!(
                looked(&mut silence, Duration::from_secs(4)).await,
                [false; 0]
            );
            host.write_all(&[0]).await.unwrap();
        }
        // And one that stops is found out at its limit, by the next look.
        assert_eq!(
            looked(&mut silence, LIMIT - Duration::from_secs(1)).await,
            [false; 0]
        );
        assert_eq!(
            looked(&mut silence, Duration::from_secs(2)).await,
            [true],
            "said once"
        );
        assert_eq!(
            looked(&mut silence, Duration::from_secs(30)).await,
            [false; 0]
        );
        host.write_all(&[0]).await.unwrap();
        assert_eq!(
            looked(&mut silence, Duration::from_secs(1)).await,
            [false],
            "and taken back at its next word"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn nothing_is_made_of_a_host_with_no_beat() {
        let (mut silence, _host) = watched();
        assert_eq!(silence.next_look(), None);
        tokio::time::sleep(LIMIT * 4).await;
        assert_eq!(silence.look(Instant::now()), None);
    }

    /// A reader the test asks with, a read at a time: `ask` reads for `span` and
    /// gives up, as a read loop does whose other work won.
    struct Asked(Heard<tokio::io::DuplexStream>);

    impl Asked {
        async fn ask(&mut self, span: Duration) -> bool {
            use tokio::io::AsyncReadExt as _;
            tokio::time::timeout(span, self.0.read_u8()).await.is_ok()
        }
    }

    /// A watched host and the reader on it, with the same ear.
    fn asked() -> (Silence, Ear, Asked, tokio::io::DuplexStream) {
        let (host, here) = tokio::io::duplex(64);
        let ear = Ear::default();
        let mut silence = Silence::new(ear.clone());
        silence.expect(LIMIT);
        let reader = Asked(ear.on(here));
        (silence, ear, reader, host)
    }

    /// The clock runs while the reader waits on the socket, and stands still
    /// while it is elsewhere with what it has read: the host's beat, unread in
    /// the kernel for as long as the browser holds the reader up, is heard when
    /// the reader is back, and the host was never silent.
    #[tokio::test(start_paused = true)]
    async fn time_a_reader_spends_away_is_not_its_hosts_silence() {
        use tokio::io::AsyncWriteExt as _;
        let (mut silence, ear, mut reader, mut host) = asked();
        // Nothing has read yet, so nothing has come back empty-handed.
        assert_eq!(looked(&mut silence, LIMIT * 2).await, [false; 0]);

        let (asking, found) = tokio::join!(
            reader.ask(Duration::from_secs(5)),
            looked(&mut silence, Duration::from_secs(5))
        );
        assert!(!asking, "five seconds of quiet");
        assert_eq!(found, [false; 0]);
        // Other work wins the read loop and waits on the browser, far past the
        // limit, while the host keeps its beat.
        ear.away();
        host.write_all(&[0]).await.unwrap();
        assert_eq!(looked(&mut silence, LIMIT * 3).await, [false; 0]);
        assert!(reader.ask(Duration::from_secs(1)).await, "the beat it kept");
        assert_eq!(
            looked(&mut silence, Duration::from_secs(1)).await,
            [false; 0]
        );
    }

    /// The quiet before the reader left still counts when it is back to more of
    /// the same, so work that keeps taking it away does not hide a host that has
    /// stopped.
    #[tokio::test(start_paused = true)]
    async fn the_quiet_either_side_of_time_away_adds_up() {
        let (mut silence, ear, mut reader, _host) = asked();
        for _ in 0..3 {
            let (_, found) = tokio::join!(
                reader.ask(Duration::from_secs(2)),
                looked(&mut silence, Duration::from_secs(2))
            );
            assert_eq!(found, [false; 0]);
            ear.away();
            assert_eq!(looked(&mut silence, LIMIT * 2).await, [false; 0]);
        }
        // Six seconds asked so far, and the limit falls in the next three.
        let (_, found) = tokio::join!(
            reader.ask(Duration::from_secs(3)),
            looked(&mut silence, Duration::from_secs(3))
        );
        assert_eq!(found, [true]);
    }

    /// A host found silent is not said to be back because its reader went
    /// elsewhere: only its own word says that.
    #[tokio::test(start_paused = true)]
    async fn a_silent_host_stays_silent_while_its_reader_is_away() {
        use tokio::io::AsyncWriteExt as _;
        let (mut silence, ear, mut reader, mut host) = asked();
        let (_, found) = tokio::join!(
            reader.ask(LIMIT + Duration::from_secs(1)),
            looked(&mut silence, LIMIT + Duration::from_secs(1))
        );
        assert_eq!(found, [true]);
        ear.away();
        assert_eq!(looked(&mut silence, LIMIT * 2).await, [false; 0]);
        // Back to a socket that still has nothing.
        let (_, found) = tokio::join!(
            reader.ask(Duration::from_secs(2)),
            looked(&mut silence, Duration::from_secs(2))
        );
        assert_eq!(found, [false; 0]);
        host.write_all(&[0]).await.unwrap();
        assert!(reader.ask(Duration::from_secs(1)).await);
        assert_eq!(looked(&mut silence, Duration::from_secs(1)).await, [false]);
    }

    /// A watcher kept from looking concludes nothing from the look it finally
    /// gets: whatever kept it may have kept the reader from the socket too.
    #[tokio::test(start_paused = true)]
    async fn a_late_look_does_not_find_a_host_silent() {
        let (mut silence, _host) = watched();
        silence.expect(LIMIT);
        tokio::time::sleep(LIMIT * 3).await;
        assert_eq!(
            silence.look(Instant::now()),
            None,
            "late, so it looks again"
        );
        assert_eq!(looked(&mut silence, Duration::from_secs(2)).await, [true]);
    }

    /// A position past the edge between two displays lands on the other, and one
    /// that would lie on neither is held on the nearest.
    #[test]
    fn a_position_is_held_on_a_display_and_not_only_inside_their_bounding_rectangle() {
        let beside = [
            DisplayRect {
                x: 0,
                y: 0,
                w: 1600,
                h: 900,
            },
            DisplayRect {
                x: 1600,
                y: 0,
                w: 1024,
                h: 1200,
            },
        ];
        assert_eq!(hold_on_display((800, 450), &beside, 0), (800, 450));
        assert_eq!(
            hold_on_display((1700, 1100), &beside, 0),
            (1700, 1100),
            "onto the second"
        );
        // Below the first, which is shorter than the second: on neither.
        assert_eq!(hold_on_display((800, 1100), &beside, 0), (800, 899));
        assert_eq!(
            hold_on_display((1500, 1100), &beside, 1),
            (1600, 1100),
            "nearer the second"
        );
        // Past the arrangement's own edge, at it.
        assert_eq!(hold_on_display((9000, -5), &beside, 0), (2623, 0));
        assert_eq!(hold_on_display((-5, -5), &beside, 1), (0, 0));
        // Stacked, the second narrower: beside it is on neither.
        let stacked = [
            DisplayRect {
                x: 0,
                y: 700,
                w: 1600,
                h: 900,
            },
            DisplayRect {
                x: 0,
                y: 0,
                w: 1024,
                h: 700,
            },
        ];
        assert_eq!(hold_on_display((1300, 650), &stacked, 0), (1300, 700));
        assert_eq!(hold_on_display((1300, 300), &stacked, 1), (1023, 300));
        // As near to both: the one it was made on.
        let equal = [
            DisplayRect {
                x: 0,
                y: 0,
                w: 100,
                h: 100,
            },
            DisplayRect {
                x: 201,
                y: 0,
                w: 100,
                h: 100,
            },
        ];
        assert_eq!(hold_on_display((150, 50), &equal, 0), (99, 50));
        assert_eq!(hold_on_display((150, 50), &equal, 1), (201, 50));
        assert_eq!(hold_on_display((7, 7), &[], 0), (7, 7));
    }

    /// A sink and the channel behind it. `VideoSink` forwards through a task of its
    /// own, so a test reads the channel only after [`VideoSink::flush`].
    fn sink() -> (VideoSink, mpsc::Receiver<ServerMsg>) {
        let (frame_tx, frame_rx) = mpsc::channel(4);
        let feedback = std::sync::Arc::new(crate::feedback::LinkFeedback::new());
        (
            VideoSink::new("test", frame_tx, feedback, crate::encode::Oversize::Refuse),
            frame_rx,
        )
    }

    // The detection itself is not testable here, and the reason is the same one
    // that bounds what this feature can promise: any peer you can reach has a
    // kernel that answers keepalive probes, which is precisely the case these
    // options do *not* cover. What is testable — and what silently regresses if
    // the `all` feature or the call order changes — is that they reached the
    // socket at all.
    #[tokio::test]
    async fn tcp_connect_arms_the_liveness_probes_it_promises() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let dest = listener.local_addr().unwrap().to_string();
        let accept = tokio::spawn(async move { listener.accept().await.unwrap() });

        let stream = tcp_connect(&dest).await.unwrap();
        let socket = socket2::SockRef::from(&stream);
        assert!(socket.keepalive().unwrap(), "SO_KEEPALIVE is off");
        // socket2 sets these through `SIO_KEEPALIVE_VALS` on Windows, which has no getter;
        // the retries one reads back everywhere.
        #[cfg(not(windows))]
        assert_eq!(socket.tcp_keepalive_time().unwrap(), KEEPALIVE_IDLE);
        #[cfg(not(windows))]
        assert_eq!(socket.tcp_keepalive_interval().unwrap(), KEEPALIVE_INTERVAL);
        assert_eq!(socket.tcp_keepalive_retries().unwrap(), KEEPALIVE_RETRIES);
        #[cfg(target_os = "linux")]
        assert_eq!(socket.tcp_user_timeout().unwrap(), Some(WRITE_TIMEOUT));
        assert!(stream.nodelay().unwrap(), "input events must not coalesce");

        let _ = accept.await.unwrap();
    }

    /// A listener that accepts one connection and holds it, so a handshake can be
    /// exercised without a real server behind it.
    ///
    /// The returned handle owns the accepted socket and parks: dropping the socket
    /// would race the handshake with an EOF. Abort the handle to release both.
    async fn accepting_listener() -> (String, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let dest = listener.local_addr().unwrap().to_string();
        let accept = tokio::spawn(async move {
            let _stream = listener.accept().await.unwrap();
            std::future::pending::<()>().await;
        });
        (dest, accept)
    }

    #[tokio::test]
    async fn a_completed_handshake_passes_its_value_through() {
        let (dest, accept) = accepting_listener().await;
        let (sink, mut frame_rx) = sink();

        let value = connect_and_handshake("test", &dest, HANDSHAKE_TIMEOUT, &sink, |_stream| {
            std::future::ready(Ok(7u8))
        })
        .await;

        assert_eq!(value, Some(7));
        sink.flush().await;
        assert!(frame_rx.try_recv().is_err(), "nothing to report");
        accept.abort();
    }

    // The bug this helper's shape exists for: with one timeout around both
    // phases, a slow connect ate the handshake's budget and was then reported as
    // a handshake that had run for the whole of it.
    #[tokio::test]
    async fn a_stalled_handshake_is_reported_against_its_own_budget() {
        let (dest, accept) = accepting_listener().await;
        let (sink, mut frame_rx) = sink();

        let value: Option<()> =
            connect_and_handshake("test", &dest, Duration::from_millis(50), &sink, |_stream| {
                std::future::pending()
            })
            .await;

        assert!(value.is_none());
        sink.flush().await;
        let ServerMsg::Error { message } = frame_rx.try_recv().unwrap() else {
            panic!("expected an error for the picker");
        };
        assert!(
            message.contains("did not finish the handshake"),
            "{message}"
        );
        // Uppercased for the client, as both engines already spelled it.
        assert!(message.starts_with("TEST connect failed:"), "{message}");
        accept.abort();
    }

    #[tokio::test]
    async fn a_connect_that_never_lands_is_not_reported_as_a_handshake_failure() {
        // A port that was just released, so the connect is refused rather than
        // being left to the connect timeout.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let dest = listener.local_addr().unwrap().to_string();
        drop(listener);
        let (sink, mut frame_rx) = sink();

        let value: Option<()> =
            connect_and_handshake("test", &dest, HANDSHAKE_TIMEOUT, &sink, |_stream| {
                std::future::ready(Ok(()))
            })
            .await;

        assert!(value.is_none());
        sink.flush().await;
        let ServerMsg::Error { message } = frame_rx.try_recv().unwrap() else {
            panic!("expected an error for the picker");
        };
        assert!(message.contains("TCP connect to"), "{message}");
        assert!(
            !message.contains("handshake"),
            "a connect failure must not read as a handshake one: {message}"
        );
    }

    #[test]
    fn the_keepalive_budget_is_the_sum_of_its_parts() {
        // The number an error message quotes to the user.
        assert_eq!(keepalive_budget(), Duration::from_secs(25));
        // A silent host must be reported well inside the browser's reattach
        // grace, or the session layer would expire the engine first and the user
        // would never see the reason.
        assert!(keepalive_budget() < crate::session::REATTACH_GRACE_PERIOD);
    }

    #[test]
    fn host_port_brackets_bare_ipv6_literals_only() {
        assert_eq!(host_port("10.0.0.2", 3389), "10.0.0.2:3389");
        assert_eq!(host_port("mac.local", 52381), "mac.local:52381");
        assert_eq!(host_port("fdb8::20", 5900), "[fdb8::20]:5900");
        assert_eq!(
            host_port("fdb8:d92a:f690:3d7f:97a4:120a:2:20", 3389),
            "[fdb8:d92a:f690:3d7f:97a4:120a:2:20]:3389"
        );
        // An address the user already bracketed is left alone.
        assert_eq!(host_port("[fdb8::20]", 5900), "[fdb8::20]:5900");
    }

    #[test]
    fn clamp_u16_pins_out_of_range_coordinates_to_the_edge() {
        assert_eq!(clamp_u16(0), 0);
        assert_eq!(clamp_u16(1279), 1279);
        assert_eq!(clamp_u16(-1), 0);
        assert_eq!(clamp_u16(i32::MIN), 0);
        assert_eq!(clamp_u16(65535), u16::MAX);
        assert_eq!(clamp_u16(70000), u16::MAX);
        assert_eq!(clamp_u16(i32::MAX), u16::MAX);
    }
}
