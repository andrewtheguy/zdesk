//! A managed local gateway: one browser instance, one private socket, one token.
//!
//! `zdesk serve-worker --instance-dir <dir>` is not a deployment. It is
//! started by an instance manager, serves that browser instance alone, and dies
//! with its parent. Everything that makes a `serve` gateway configurable is
//! therefore decided here instead: it listens on its private transport —
//! `<instance-dir>/gateway.sock`, or a named pipe on Windows, see [`transport`] —
//! and there is no login to offer — see [`crate::config::Audience::Worker`].
//!
//! The SPA it serves is the same browser client as `zdesk serve`. The token below
//! is the master's credential to this process, never a browser's: a browser logs in
//! to the master with the TUI's PIN ([`access`]), and the master adds the token to
//! each request it forwards here, in the `zdesk_session` cookie the gateway reads
//! on any request, so the manager needs no session protocol of its own.
//!
//! Two pipes carry the whole arrangement, in opposite directions, and neither one
//! carries the other's job:
//!
//! - **stdout, once**: the [`Handshake`] line, printed after the endpoint is bound
//!   so its name in it is a fact rather than an intention. It is how the parent
//!   learns the endpoint is ready and receives the token, and it is the only thing
//!   this process writes to stdout — logging goes to stderr for the parent to
//!   retain.
//! - **stdin, once**: the [`Key`] line the parent writes as soon as this process
//!   starts — the key that opens the config's `[passwords]`, or an empty line for a
//!   config that names none; see [`read_key`]. Nothing follows it. The pipe then
//!   exists so this process can notice that its parent is gone; see
//!   [`parent_closed`].
//!
//! The key and the token are handed over that way rather than through `argv` (which `ps` shows
//! to every process on the machine), the environment (inherited by anything either
//! side spawns), or a file (which outlives the process that made it). A pipe's read
//! end belongs to this process and its write end to the parent, and both disappear
//! when they do.

use std::io::Read as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::Context as _;
use log::info;
use serde::{Deserialize, Serialize};

use crate::auth::WorkerToken;
use crate::config::{Audience, ConfigFile};
use crate::vault::Key;

#[doc(hidden)]
pub mod access;
mod configure;
mod line_input;
#[doc(hidden)]
pub mod manager;
#[cfg(windows)]
mod owner_only;
#[doc(hidden)]
pub mod transport;

pub use manager::{TuiOptions, default_instances_dir, run_tui};

/// The line this process prints on stdout once, before serving.
///
/// Serialized as JSON rather than as two lines of text so the parent can tell a
/// complete handshake from a truncated one by parsing it, which matters because the
/// alternative — reading fields until they run out — cannot distinguish "still
/// coming" from "this build does not send it".
#[derive(Serialize, Deserialize, PartialEq, Eq)]
pub struct Handshake {
    /// The private endpoint the control plane proxies to: the Unix socket's path,
    /// or the named pipe's name on Windows.
    pub endpoint: String,
    /// The token the master listener adds, as the `zdesk_session` cookie, to
    /// every request and `/ws` upgrade it forwards for a logged-in browser.
    pub token: String,
}

// Manual Debug, for the reason [`WorkerToken`]'s is manual: this is the other
// holder of the same secret, and the one that exists to be *written somewhere*. A
// derived Debug would put the token in any log line that ever formats a handshake,
// which is a mistake nobody would notice making.
impl std::fmt::Debug for Handshake {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Handshake")
            .field("endpoint", &self.endpoint)
            .finish_non_exhaustive()
    }
}

impl Handshake {
    /// The line to print, newline included.
    ///
    /// Never fails in practice — an endpoint and base64 string always serialize — and
    /// a handshake that could not be built is a gateway the parent cannot reach, so
    /// the error is returned rather than swallowed into an empty line.
    pub fn line(&self) -> anyhow::Result<String> {
        let json = serde_json::to_string(self).context("cannot encode the handshake")?;
        Ok(format!("{json}\n"))
    }
}

/// The managed instance directory: its config and future per-instance state.
///
/// Everything about a worker is under here, and nothing outside it is
/// read — in particular not the installed gateway's global config, which belongs
/// to the server install. Multiple instances can therefore coexist without being
/// able to change what another does, which is the point of naming the
/// directory on the command line rather than deriving it from the executable's
/// location the way [`crate::config::installed_config_path`] does.
#[derive(Clone, Debug)]
pub struct Instance {
    dir: PathBuf,
}

impl Instance {
    /// Name an instance directory. Does not touch the filesystem: the parent owns
    /// creating the directory and writing any config template.
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// `<dir>/zdesk.toml` — the one file a user edits.
    pub fn config_path(&self) -> PathBuf {
        self.dir.join("zdesk.toml")
    }

    /// Read and check this instance's config.
    ///
    /// The error carries the path so a manager can put the right file in front of
    /// somebody who is about to edit it.
    pub fn load(&self) -> anyhow::Result<ConfigFile> {
        let path = self.config_path();
        let text = std::fs::read_to_string(&path)
            .with_context(|| said("tui.config.cannot_read", &path))?;
        ConfigFile::parse_with(&text, Audience::Worker)
            .with_context(|| said("tui.config.in", &path))
    }

    /// Claim this instance for one gateway: an exclusive lock on
    /// `<dir>/gateway.lock`, held until the claim is dropped.
    ///
    /// The operating system releases the lock when its holder ends, however it
    /// ends, so a killed gateway leaves nothing to clear, and a second gateway is
    /// refused before it touches the instance's endpoint, log or state. It is the
    /// same lock on every platform: `flock` on Unix, `LockFileEx` on Windows.
    ///
    /// A held lock is asked again for [`CLAIM_PATIENCE`] before it counts as
    /// another gateway's: Windows releases a lock whose holder has just ended
    /// "depending upon available system resources", not at the moment it ends,
    /// and a restart asks the moment the previous gateway has.
    ///
    /// It is taken under [`Self::unserved`]'s lock, so a claim never lands on a
    /// directory while it is being renamed or deleted.
    pub async fn claim(&self) -> anyhow::Result<Claim> {
        let (_changes, claim) = self.claimed().await?;
        Ok(claim)
    }

    /// The lock under which this instance is claimed, held once no gateway
    /// serves it, for a change to the directory itself: no gateway can claim it
    /// until the lock is dropped, and one that claims it after a rename or a
    /// delete finds no directory at its path.
    ///
    /// It is `instances.lock` beside the directory rather than a file in it,
    /// because Windows renames or deletes no directory with a file open in it,
    /// and on Unix a lock on a file goes with the file, not its old name.
    pub async fn unserved(&self) -> anyhow::Result<Changes> {
        let (changes, _claim) = self.claimed().await?;
        Ok(changes)
    }

    /// The instance claimed, under the lock that a change to it holds.
    async fn claimed(&self) -> anyhow::Result<(Changes, Claim)> {
        let deadline = tokio::time::Instant::now() + CLAIM_PATIENCE;
        loop {
            // Resolved, so a path through a link takes the lock of the directory it
            // names. Opened under the lock: a directory renamed or deleted since it
            // was resolved is no longer there to claim.
            let dir = std::fs::canonicalize(&self.dir)
                .with_context(|| said("tui.cannot_resolve", &self.dir))?;
            let changes = changes(&dir)?;
            let path = dir.join("gateway.lock");
            let file = std::fs::OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(false)
                .open(&path)
                .with_context(|| said("tui.cannot_open_file", &path))?;
            match file.try_lock() {
                Ok(()) => return Ok((changes, Claim { _file: file })),
                Err(std::fs::TryLockError::WouldBlock) => {}
                Err(std::fs::TryLockError::Error(error)) => {
                    return Err(error).with_context(|| said("tui.cannot_lock", &path));
                }
            }
            // Let go while waiting, so a change waits on a claim being asked for
            // no longer than one try.
            drop(changes);
            anyhow::ensure!(
                tokio::time::Instant::now() < deadline,
                "{}",
                said("tui.instance.served", &self.dir)
            );
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    }
}

/// `instances.lock` beside the resolved instance directory `dir`, locked; see
/// [`Instance::unserved`]. Waited for, since its holders hold it only for one try
/// at a claim or for one rename or delete.
fn changes(dir: &Path) -> anyhow::Result<Changes> {
    let parent = dir
        .parent()
        .with_context(|| said("tui.instance.no_parent", dir))?;
    let path = parent.join("instances.lock");
    let file = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(&path)
        .with_context(|| said("tui.cannot_open_file", &path))?;
    file.lock()
        .with_context(|| said("tui.cannot_lock", &path))?;
    Ok(Changes { _file: file })
}

/// The text at `key` about the file at `path`, in the TUI's language: these are
/// said on its status line. A worker, which sets no language, says them in
/// English in its log.
fn said(key: &str, path: &Path) -> String {
    rust_i18n::t!(key, path = path.display()).into_owned()
}

/// The lock a rename or delete of an instance directory holds; see
/// [`Instance::unserved`].
pub struct Changes {
    _file: std::fs::File,
}

/// How long [`Instance::claim`] waits out a lock before calling it held.
const CLAIM_PATIENCE: std::time::Duration = std::time::Duration::from_secs(2);

/// An instance held by this process; see [`Instance::claim`].
pub struct Claim {
    _file: std::fs::File,
}

/// Serve an instance until something stops us, printing the handshake to `stdout`.
///
/// The order is the contract: bind, *then* announce. An endpoint announced before it
/// is bound is a promise this process might not keep, and the parent would race a
/// connection against a listener that does not exist yet. It serves the instance
/// `claim` holds, and holds it until it returns.
pub async fn serve(
    instance: &Instance,
    claim: Claim,
    key: Option<Key>,
    language: crate::language::Language,
) -> anyhow::Result<()> {
    let mut file = instance.load()?;
    file.unlock(key.as_ref())
        .with_context(|| format!("in config file {}", instance.config_path().display()))?;
    let token = WorkerToken::generate();
    let endpoint = transport::endpoint(&instance.dir);
    let config = file.resolve_worker(
        token.clone(),
        transport::listen_addr(&endpoint),
        &instance.dir,
        &crate::config::data_dir(&instance.dir),
        language,
    )?;

    // Before the handshake too, so a throughput database the gateway cannot use is a refused
    // start the launcher reports rather than a gateway that silently records nothing.
    let throughput = crate::throughput::start(
        config.meter.as_ref(),
        config
            .targets
            .iter()
            .map(|target| target.name.clone())
            .collect(),
    )
    .context("cannot record websocket throughput ([meter].database)")?;
    // Before the handshake for the same reason: an archive it cannot serve is a
    // refused start.
    let hevc_decoder = config
        .hevc_wasm
        .as_deref()
        .map(crate::hevc_wasm::HevcDecoder::load)
        .transpose()?;

    // Removes a Unix socket file when it is dropped, whichever way this returns.
    let listener = transport::WorkerListener::bind(&endpoint, &claim)?;

    let handshake = Handshake {
        endpoint: endpoint.clone(),
        token: token.as_str().to_owned(),
    };
    // Written and flushed before serving: the parent is blocked on this line, and
    // a buffered stdout would deadlock the pair of us.
    let mut stdout = std::io::stdout().lock();
    stdout
        .write_all(handshake.line()?.as_bytes())
        .and_then(|()| stdout.flush())
        .context("cannot write the handshake to stdout")?;
    drop(stdout);

    info!("worker listening on {}", config.listen);
    info!("config: {}", instance.config_path().display());
    info!(
        "{} target(s) available in the picker:",
        config.targets.len()
    );
    for target in &config.targets {
        info!(
            "  target {:?}: {}:{} ({:?})",
            target.name, target.host, target.port, target.protocol
        );
    }

    let app = crate::server::router(config, throughput, hevc_decoder);
    axum::serve(listener, app).await.context("server error")?;
    Ok(())
}

/// Read the line the parent writes first on stdin: the key to this instance's
/// `[passwords]`, derived by the control plane from the master password, or an
/// empty line when the config names no passwords. A stdin already closed gives no
/// key either: the parent is gone, and [`parent_closed`] stops this process once
/// the config has been read and any refusal of it reported.
///
/// The key and not the master password, so a worker holds what opens its own
/// config and nothing that opens another's. Read before [`parent_closed`] starts
/// reading, which never sees the line.
pub fn read_key() -> anyhow::Result<Option<Key>> {
    let mut line = String::new();
    let read = std::io::stdin()
        .read_line(&mut line)
        .context("cannot read the key line from stdin")?;
    if read == 0 {
        return Ok(None);
    }
    let line = line.trim_end_matches(['\r', '\n']);
    if line.is_empty() {
        Ok(None)
    } else {
        Key::from_line(line)
            .map(Some)
            .context("the key line on stdin is malformed")
    }
}

/// Resolve when the process that started us is gone.
///
/// Nothing is sent on stdin after the key line, and that is what makes this work: the read cannot
/// return data, so the only thing it can return is end-of-file — which happens when
/// the last write end of the pipe closes. The parent holds that write end for
/// exactly as long as it is alive, so this fires however the parent exits, without
/// requiring its shutdown code to run.
///
/// This is the layer the "the gateway always stops with its manager" guarantee
/// rests on, and it is the same on every platform: on Windows a read from a pipe
/// whose writer is gone ends too.
///
/// On a `serve-worker` run started by hand from a terminal, stdin is that
/// terminal and this simply never fires — which is the right answer for a run
/// nobody is parenting.
pub async fn parent_closed() {
    // A blocking read on a dedicated thread, not `tokio::io::stdin`: this future is
    // one arm of a `select!`, and the losing arm is dropped. Tokio's stdin is
    // backed by a blocking pool task that cannot be cancelled mid-read, so a
    // dropped read there can hold the runtime open at shutdown. A detached thread
    // that outlives the process by a few microseconds costs nothing.
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let mut byte = [0u8; 1];
        loop {
            match std::io::stdin().read(&mut byte) {
                // EOF: the write end is gone, so the parent is gone.
                Ok(0) => break,
                // Nothing follows the key line on this pipe, so a byte can only be
                // somebody driving this by hand — ignored rather than treated as a
                // signal, since a stray keystroke in a terminal must not stop a
                // gateway.
                Ok(_) => continue,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                // A broken pipe or a closed descriptor means the same thing as EOF.
                Err(_) => break,
            }
        }
        let _ = tx.send(());
    });
    // The sender is only dropped without sending if that thread panics, which would
    // mean stdin cannot be read at all. Never firing is the safe direction: the
    // signal handlers and the parent's own termination still stop this process.
    if rx.await.is_err() {
        std::future::pending::<()>().await
    }
}

/// Validate candidate config text the way a worker will read it.
///
/// An instance manager can call this through the binary on unsaved editor text, so
/// what it accepts is by construction what the gateway accepts. A second parser in
/// a manager would be a second opinion, and the one that mattered would be whichever
/// ran last.
pub fn check(text: &str) -> anyhow::Result<()> {
    let file = ConfigFile::parse_with(text, Audience::Worker)?;
    // Parsing alone would accept a file the gateway then refuses to start on, so
    // the check goes all the way through resolution. The endpoint is the worker's
    // to place and is not in the file, so any one is sufficient here, and so is
    // any instance or data directory: nothing is opened in either.
    file.resolve_worker(
        WorkerToken::generate(),
        transport::listen_addr(&transport::endpoint(Path::new(""))),
        Path::new(""),
        Path::new(""),
        Default::default(),
    )
    .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The handshake is one line, and it survives the round trip a parent makes.
    #[test]
    fn a_handshake_is_one_parseable_line() {
        let handshake = Handshake {
            endpoint: "/tmp/zdesk/gateway.sock".to_owned(),
            token: "abc-123".to_owned(),
        };
        let line = handshake.line().unwrap();
        assert!(line.ends_with('\n'), "{line:?}");
        assert_eq!(line.matches('\n').count(), 1, "exactly one line: {line:?}");
        assert_eq!(
            serde_json::from_str::<Handshake>(line.trim_end()).unwrap(),
            handshake
        );
        // The field names the parent reads, spelled out so renaming one here fails
        // here rather than at launch.
        assert!(
            line.contains("\"endpoint\":\"/tmp/zdesk/gateway.sock\""),
            "{line}"
        );
        assert!(line.contains("\"token\":\"abc-123\""), "{line}");
    }

    #[test]
    fn an_instance_names_its_config_beside_itself() {
        let instance = Instance::new("/tmp/inst");
        assert_eq!(
            instance.config_path(),
            Path::new("/tmp/inst").join("zdesk.toml")
        );
    }

    /// A worker's config is `[branding]` and `[[targets]]`, and an empty one is a
    /// new instance rather than an error.
    #[test]
    fn the_worker_audience_accepts_a_config_with_nothing_in_it() {
        check("").expect("a first launch has no targets yet");
        let served = crate::config::check("").expect_err("a served gateway needs a target");
        assert!(format!("{served:#}").contains("[[targets]]"), "{served:#}");
    }

    /// The block the launcher owns is refused where it cannot mean anything, with a
    /// message that says which keys belong instead.
    #[test]
    fn the_worker_audience_refuses_a_server_block() {
        for text in ["[server]\n", "[server]\nlisten = \"0.0.0.0:1234\"\n"] {
            let error = check(text).expect_err("[server] is the launcher's");
            let message = format!("{error:#}");
            assert!(message.contains("[server]"), "{message}");
            assert!(
                message.contains("[[targets]]"),
                "it must say what does belong: {message}"
            );
        }
    }

    /// One table, one place, both audiences — including a worker, whose
    /// config has no `[server]` block a name could have lived in.
    #[test]
    fn branding_is_one_top_level_table_for_both_audiences() {
        check("[branding]\ntext = \"work laptop\"\n")
            .expect("the instance names itself with the top-level table");

        let file = ConfigFile::parse_with(
            "[branding]\ntext = \"work laptop\"\nlogo = \"/tmp/logo.png\"\n",
            Audience::Worker,
        )
        .unwrap();
        let resolved = file
            .resolve_worker(
                WorkerToken::generate(),
                transport::listen_addr(&transport::endpoint(Path::new("/i"))),
                Path::new("/i"),
                Path::new("/i"),
                Default::default(),
            )
            .unwrap();
        assert_eq!(resolved.branding.text, "work laptop");
        assert_eq!(resolved.branding.logo.unwrap().mime, "image/png");
    }

    /// A target is a target: the same rules, the same messages, either audience.
    #[test]
    fn target_rules_do_not_depend_on_the_audience() {
        let text = "[[targets]]\nname = \"win\"\nprotocol = \"rdp\"\nhost = \"\"\n";
        for error in [
            check(text).expect_err("an empty host is an empty host"),
            crate::config::check(text).expect_err("an empty host is an empty host"),
        ] {
            assert!(format!("{error:#}").contains("empty host"), "{error:#}");
        }
    }

    /// The whole point of `check`: it refuses what the gateway would refuse to
    /// start on, not merely what fails to parse. Two displays on an RDP target
    /// with its pipeline off is well-formed TOML and a refused config — two
    /// displays are passed as the pipeline, which it does not have.
    #[test]
    fn checking_goes_as_far_as_starting_would() {
        let text = "[[targets]]\nname = \"box\"\nprotocol = \"rdp\"\nhost = \"::1\"\nusername = \"a\"\npassword_ref = \"b\"\negfx = false\nvirtual_displays = 2\n";
        let error = check(&crate::config::vaulted(text))
            .expect_err("two displays are refused without the pipeline");
        assert!(
            format!("{error:#}").contains("virtual_displays = 2 with egfx = false"),
            "{error:#}"
        );
    }
}
