//! The native multi-instance control plane.
//!
//! One TUI owns one public loopback port and one subprocess per running instance.
//! The subprocesses keep their endpoints private — see [`super::transport`]; this
//! process routes raw HTTP connections by `Host`, so ordinary requests and
//! WebSocket upgrades follow exactly the same path without reimplementing either
//! protocol.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context as _;
use base64::Engine as _;
use crossterm::cursor::{Hide, MoveTo, Show};
use crossterm::event::{Event, EventStream, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::style::{Attribute, Color, Print, ResetColor, SetAttribute, SetForegroundColor};
use crossterm::terminal::{self, Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen};
use crossterm::{execute, queue};
use futures_util::StreamExt as _;
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _};
use tokio::process::{Child, Command};
use tokio::sync::RwLock;

use super::access::{Access, LOGIN_COOKIE_PREFIX, MAX_WRONG, PinState, pin_problem};
use super::configure::{Configure, Outcome};
use super::line_input::LineInput;
use super::{Handshake, transport};
use crate::config::{Audience, ConfigFile, DEFAULT_BRANDING, DEFAULT_SIZE, Protocol, TargetConfig};
use crate::language::Language;
use crate::vault::{Key, MasterPassword};

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(20);
const STOP_GRACE: Duration = Duration::from_millis(1500);
const REQUEST_HEAD_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_REQUEST_HEAD: usize = 64 * 1024;
pub(super) const MASTER_HOST: &str = "zdesk.localhost";
/// The binary's version, so the header answers what `--version` would without
/// leaving the TUI. Every instance is a worker of this same binary.
pub(super) const VERSION: &str = env!("CARGO_PKG_VERSION");

/// A first launch's complete instance config: no server block and no pretend
/// target. The TUI creates this atomically before adding the instance to its list.
pub const INSTANCE_TEMPLATE: &str = r#"# A zdesk local instance.
#
# There is no [server] block. The TUI control plane owns the shared loopback
# listener, this instance's subdomain, its private endpoint, and its launch
# token. [branding], [meter], [hevc_wasm] and [[targets]] belong here, and
# [passwords] with its [master], which the TUI writes. Press e in the TUI to
# configure them on its screens, or f there to edit this file.

# [branding]
# text = "zDesk"
# logo = "/path/to/logo.png"

# A target names its password; [passwords] keeps it encrypted under the
# master password in your keychain. Set one from a target's password ref row,
# or on the passwords screen.

# [[targets]]
# name = "work"
# protocol = "rdp"
# host = "192.168.1.20"
# username = "andrew"
# password_ref = "work"
# domain = "CORP"

# [[targets]]
# name = "pi"
# protocol = "vnc"
# host = "192.168.1.30"
# vnc_password_ref = "pi"
"#;

/// The TUI's own settings, kept in the instances directory beside the instances
/// they arrange. A file there is never taken for an instance, which is a
/// directory.
const SETTINGS_FILE: &str = "tui.toml";

/// What E creates a missing [`SETTINGS_FILE`] with; until then the defaults
/// stand.
const SETTINGS_TEMPLATE: &str = r#"# zDesk TUI settings. Edit them with E in the TUI, which applies them on
# saving; after editing this file elsewhere, press R.

# The order the TUI and its landing page list instances in, by name. Instances
# not named here follow in alphabetical order, and a name with no instance is
# passed over. K and J in the TUI move the selected instance and write it here.
#
# order = ["work", "home"]

# The language of the TUI and of every page it serves: en, zh-CN or zh-TW. The
# TUI asks for it on its first start, and L changes it.
#
# language = "en"
"#;

/// The TUI's settings, read from [`SETTINGS_FILE`].
#[derive(Debug, Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    /// The instances listed first, in this order.
    #[serde(default)]
    order: Vec<String>,
    /// The TUI's language and its pages'; `None` until it has been chosen, which
    /// the TUI asks for before anything else.
    #[serde(default)]
    language: Option<Language>,
}

impl Settings {
    /// The settings in `root`, or the defaults when it holds no settings file.
    /// Also the file's text, or `None` when there is no file, for
    /// [`Self::store_order`] to tell whether it changed since.
    fn load(root: &Path) -> anyhow::Result<(Self, Option<String>)> {
        let path = root.join(SETTINGS_FILE);
        let Some(text) = read_settings(&path)? else {
            return Ok((Self::default(), None));
        };
        let settings = Self::parse(&text).with_context(|| {
            rust_i18n::t!("tui.settings.invalid", path = path.display()).into_owned()
        })?;
        Ok((settings, Some(text)))
    }

    /// Write `order` into the settings file in `root`, creating it from the
    /// template when missing. Only `order` changes: the file's comments and its
    /// other settings stay as they are. A file that does not parse is left
    /// alone, so a move never overwrites what somebody is half way through, and
    /// so is one whose text is not `seen`, the text the TUI last read or wrote:
    /// `order` is the list as the TUI shows it, and a file saved since may hold
    /// another. Returns the text written, the next `seen`.
    fn store_order(root: &Path, order: &[String], seen: Option<&str>) -> anyhow::Result<String> {
        let mut array: toml_edit::Array = order.iter().collect();
        array.fmt();
        Self::store(root, "order", array.into(), seen)
    }

    /// Write `language` into the settings file in `root`, as [`Self::store_order`]
    /// writes the order, under the same conditions.
    fn store_language(
        root: &Path,
        language: Language,
        seen: Option<&str>,
    ) -> anyhow::Result<String> {
        Self::store(root, "language", language.id().into(), seen)
    }

    /// Set top-level `key` to `value` in the settings file, keeping the rest of
    /// it; see [`Self::store_order`].
    fn store(
        root: &Path,
        key: &str,
        value: toml_edit::Value,
        seen: Option<&str>,
    ) -> anyhow::Result<String> {
        let path = root.join(SETTINGS_FILE);
        let current = read_settings(&path)?;
        let text = current.as_deref().unwrap_or(SETTINGS_TEMPLATE);
        Self::parse(text).with_context(|| {
            rust_i18n::t!("tui.settings.invalid_edit", path = path.display()).into_owned()
        })?;
        anyhow::ensure!(
            current.as_deref() == seen,
            "{}",
            rust_i18n::t!("tui.settings.changed", path = path.display())
        );
        let mut document: toml_edit::DocumentMut = text.parse().with_context(|| {
            rust_i18n::t!("tui.settings.invalid", path = path.display()).into_owned()
        })?;
        let updated = match document
            .get_mut(key)
            .and_then(toml_edit::Item::as_value_mut)
        {
            // In place, keeping the comment after it.
            Some(old) => {
                let decor = old.decor().clone();
                *old = value;
                *old.decor_mut() = decor;
                document.to_string()
            }
            // At the end: a key toml_edit adds goes above the comments that
            // end the file, which here are the ones explaining it.
            None => {
                let mut text = text.to_owned();
                if !text.is_empty() && !text.ends_with('\n') {
                    text.push('\n');
                }
                text.push_str(&format!("{key} = {value}\n"));
                text
            }
        };
        write_file(&path, &updated)?;
        Ok(updated)
    }

    fn parse(text: &str) -> anyhow::Result<Self> {
        let settings: Self = toml::from_str(text)?;
        let mut seen = BTreeSet::new();
        for name in &settings.order {
            valid_instance_name(name).with_context(|| {
                rust_i18n::t!("tui.settings.order_names", name = format!("{name:?}")).into_owned()
            })?;
            anyhow::ensure!(
                seen.insert(name),
                "{}",
                rust_i18n::t!("tui.settings.order_twice", name = format!("{name:?}"))
            );
        }
        Ok(settings)
    }
}

/// The settings file's text, or `None` when there is none.
fn read_settings(path: &Path) -> anyhow::Result<Option<String>> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error)
            .with_context(|| rust_i18n::t!("tui.cannot_read", path = path.display()).into_owned()),
    }
}

/// Inputs resolved by the CLI before terminal state is changed.
#[derive(Clone, Debug)]
pub struct TuiOptions {
    pub port: u16,
    pub instances_dir: PathBuf,
}

/// The platform's private application-data directory for local instances.
pub fn default_instances_dir() -> anyhow::Result<PathBuf> {
    // Local rather than roaming: the configs hold credentials, and a roaming
    // profile would copy them to every machine the account signs in to.
    #[cfg(windows)]
    {
        let data = std::env::var_os("LOCALAPPDATA")
            .filter(|value| !value.is_empty())
            .context("LOCALAPPDATA is not set; pass --instances-dir")?;
        Ok(PathBuf::from(data).join("zdesk").join("instances"))
    }
    #[cfg(target_os = "macos")]
    {
        let home =
            std::env::home_dir().context("cannot find the home directory; pass --instances-dir")?;
        Ok(home.join("Library/Application Support/zdesk/instances"))
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(data) = std::env::var_os("XDG_DATA_HOME").filter(|value| !value.is_empty()) {
            return Ok(PathBuf::from(data).join("zdesk/instances"));
        }
        let home =
            std::env::home_dir().context("cannot find the home directory; pass --instances-dir")?;
        Ok(home.join(".local/share/zdesk/instances"))
    }
}

/// Run the terminal UI and its shared-port router until `q` or a shutdown signal.
pub async fn run_tui(options: TuiOptions) -> anyhow::Result<()> {
    // The language first, so that everything said from here on is in it; the
    // supervisor reads the file again below, and says what is wrong with it.
    let configured = Settings::load(&options.instances_dir)
        .ok()
        .and_then(|(settings, _)| settings.language);
    configured.unwrap_or_default().activate();
    let mocked = crate::keychain::mocked()?;
    let mut master = Master::default();
    let keychain = master
        .get()
        .map(|_| ())
        .map_err(|error| format!("{error:#}"));
    let binary = std::env::current_exe()
        .with_context(|| rust_i18n::t!("tui.cannot_locate_binary").into_owned())?;
    let mut supervisor = Supervisor::open(options.instances_dir.clone(), binary).await?;
    let settings = supervisor
        .reload_settings()
        .await
        .map_err(|error| format!("{error:#}"));
    let current = supervisor.language().unwrap_or_default();
    if Some(current) != configured {
        current.activate();
    }
    let access = Access::open(options.port);
    let router = SharedPort::bind(options.port, supervisor.routes(), access.clone()).await?;
    let opening = Opening {
        keychain: keychain.err(),
        settings: settings.as_ref().err().cloned(),
        mocked,
        port: router.port(),
    };

    let mut terminal = TerminalSession::enter()?;
    let mut screen = Screen::default();
    let mut events = EventStream::new();
    let mut ticks = tokio::time::interval(Duration::from_millis(250));
    ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut interrupt = Box::pin(tokio::signal::ctrl_c());
    let mut selected = 0usize;
    // Whether `message` answers the last key, any but the arrows, and so
    // outranks the selected instance's detail on the status line; the next key
    // gives the line back.
    let mut notice = false;
    let mut view = opening_view(settings.is_ok(), supervisor.language());
    let mut message = opening.message();

    loop {
        let instances = supervisor.instances();
        selected = selected.min(instances.len().saturating_sub(1));
        let size =
            terminal::size().with_context(|| rust_i18n::t!("tui.cannot_read_size").into_owned())?;
        screen.draw(
            render(
                size,
                &options,
                &access.pin(),
                &instances,
                selected,
                &view,
                &status_line(&instances, selected, &message, notice),
            )?,
            &mut std::io::stdout().lock(),
        )?;

        tokio::select! {
            _ = ticks.tick() => {
                if let Some(ended) = supervisor.poll_exits().await? {
                    message = ended;
                }
            }
            result = &mut interrupt => {
                result.with_context(|| rust_i18n::t!("tui.cannot_listen_interrupt").into_owned())?;
                break;
            }
            event = events.next() => {
                let Some(event) = event else {
                    anyhow::bail!("{}", rust_i18n::t!("tui.input_ended"));
                };
                let event = event.with_context(|| rust_i18n::t!("tui.cannot_read_input").into_owned())?;
                let Event::Key(key) = event else { continue };
                if key.kind != KeyEventKind::Press { continue; }
                notice = false;

                if let View::Language { selected: chosen, first } = &mut view {
                    if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
                        break;
                    }
                    let first = *first;
                    let language = match key.code {
                        KeyCode::Up | KeyCode::Char('k') => {
                            *chosen = chosen.saturating_sub(1);
                            continue;
                        }
                        KeyCode::Down | KeyCode::Char('j') => {
                            *chosen = (*chosen + 1).min(Language::ALL.len() - 1);
                            continue;
                        }
                        KeyCode::Enter => Language::ALL[*chosen],
                        // Asked once: leaving the first question keeps English.
                        KeyCode::Esc if first => Language::En,
                        KeyCode::Esc => {
                            view = View::List;
                            continue;
                        }
                        _ => continue,
                    };
                    // Spoken from now on even when it cannot be kept, which the
                    // status line then says.
                    language.activate();
                    message = match supervisor.set_language(language) {
                        Err(error) => format!("{error:#}"),
                        Ok(()) if first => opening.message(),
                        Ok(()) => {
                            notice = true;
                            rust_i18n::t!("tui.language.switched", language = language.label()).into_owned()
                        }
                    };
                    view = View::List;
                    continue;
                }

                // Asked because quitting stops what is running: y alone goes
                // on, and any other key is back on the list.
                if let View::Quitting { .. } = view {
                    if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
                        break;
                    }
                    if key.code == KeyCode::Char('y') && key.modifiers.is_empty() {
                        break;
                    }
                    view = View::List;
                    continue;
                }

                if let View::Prompt(prompt) = &mut view {
                    if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
                        break;
                    }
                    prompt.error = None;
                    match key.code {
                        KeyCode::Esc => {
                            message = prompt.cancelled();
                            notice = true;
                            view = View::List;
                        }
                        KeyCode::Enter => match prompt.purpose.clone() {
                            Purpose::Create => {
                                let requested = prompt.input.text().to_owned();
                                match supervisor.create(&requested).await {
                                    Ok(index) => {
                                        selected = index;
                                        let mut configure = Configure::open(
                                            &requested,
                                            &supervisor.instances()[index].dir,
                                            editor(),
                                        );
                                        configure.say(
                                            rust_i18n::t!("tui.created", name = requested).into_owned(),
                                            false,
                                        );
                                        view = View::Configure(Box::new(configure));
                                    }
                                    Err(error) => {
                                        prompt.error = Some(
                                            rust_i18n::t!("tui.cannot_create_instance", error = format!("{error:#}"))
                                                .into_owned(),
                                        );
                                    }
                                }
                            }
                            Purpose::Rename(from) => {
                                let to = prompt.input.text().to_owned();
                                let renamed = supervisor.rename(&from, &to).await;
                                // Kept in the prompt only when nothing changed, to be
                                // put right there; a rename that went through and then
                                // could not keep the list's order says so on the list.
                                match renamed {
                                    Err(error) if supervisor.position(&from).is_some() => {
                                        prompt.error = Some(format!("{error:#}"));
                                    }
                                    renamed => {
                                        message = match renamed {
                                            Ok(()) => rust_i18n::t!("tui.renamed", from = from, to = to).into_owned(),
                                            Err(error) => format!("{error:#}"),
                                        };
                                        notice = true;
                                        selected = supervisor.position(&to).unwrap_or(selected);
                                        view = View::List;
                                    }
                                }
                            }
                            Purpose::Delete(name) if prompt.input.text() == DELETE_WORD => {
                                message = match supervisor.delete(&name).await {
                                    Ok(()) => rust_i18n::t!("tui.deleted", name = name).into_owned(),
                                    Err(error) => format!("{error:#}"),
                                };
                                notice = true;
                                view = View::List;
                            }
                            Purpose::Delete(_) => {
                                prompt.error = Some(
                                    rust_i18n::t!("tui.delete.type_exactly", word = DELETE_WORD).into_owned(),
                                );
                            }
                        },
                        _ => {
                            prompt.input.key(key);
                        }
                    }
                    continue;
                }

                if let View::Configure(configure) = &mut view {
                    if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
                        break;
                    }
                    let name = configure.instance().to_owned();
                    let instance = instances.iter().find(|instance| instance.name == name);
                    let running = instance.is_some_and(|instance| {
                        matches!(instance.status, InstanceStatus::Running | InstanceStatus::Starting)
                    });
                    match configure.key(key, &mut master, running) {
                        Outcome::Stay => {}
                        Outcome::Leave(said) => {
                            if !said.is_empty() {
                                message = said;
                                notice = true;
                            }
                            view = View::List;
                        }
                        Outcome::EditFile => {
                            let path = configure.path();
                            let editor = editor();
                            terminal.hand_to_editor(&editor, &path)?;
                            let edited = edit_config(&editor, &path).await;
                            terminal.resume()?;
                            screen.invalidate();
                            events = EventStream::new();
                            configure.edited(edited);
                        }
                        Outcome::Restart => {
                            let restarted = match instance {
                                Some(instance) => match master.key_for(&instance.config_path()) {
                                    Ok(key) => supervisor.restart(&name, key.as_ref()).await,
                                    Err(error) => Err(error),
                                },
                                None => Err(anyhow::anyhow!(
                                    "{}",
                                    rust_i18n::t!("tui.no_longer_listed", name = name)
                                )),
                            };
                            match restarted {
                                Ok(()) => configure.say(rust_i18n::t!("tui.restarted", name = name).into_owned(), false),
                                Err(error) => configure.say(about(&name, &error), true),
                            }
                        }
                    }
                    if let View::Configure(configure) = &mut view
                        && configure.take_written()
                    {
                        supervisor.recheck(&name);
                    }
                    continue;
                }

                // A page is a reader, so it takes only the keys that move within
                // it or leave it: acting on an instance is the list's, and a stop
                // pressed over a page of text is one nobody aimed.
                if let View::Page { lines, offset, .. } = &mut view {
                    match key.code {
                        KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => break,
                        KeyCode::Up | KeyCode::Char('k') => *offset = offset.saturating_sub(1),
                        KeyCode::Down | KeyCode::Char('j') => {
                            *offset = (*offset + 1).min(lines.len().saturating_sub(1));
                        }
                        KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q' | '?') => view = View::List,
                        _ => {}
                    }
                    continue;
                }

                if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
                    break;
                }
                let Some(action) = action_for(key.code) else { continue };
                notice = !matches!(action, Action::Up | Action::Down);
                match action {
                    Action::Quit => {
                        let running = instances
                            .iter()
                            .filter(|instance| {
                                matches!(instance.status, InstanceStatus::Running | InstanceStatus::Starting)
                            })
                            .count();
                        if running == 0 {
                            break;
                        }
                        view = View::Quitting { running };
                    }
                    Action::Up => selected = selected.saturating_sub(1),
                    Action::Down => {
                        selected = (selected + 1).min(instances.len().saturating_sub(1));
                    }
                    Action::NewPin => {
                        access.generate();
                        message = match access.pin() {
                            PinState::Open { expires_at, .. } => {
                                rust_i18n::t!("tui.pin.new_expires", time = expires_at).into_owned()
                            }
                            _ => rust_i18n::t!("tui.pin.new").into_owned(),
                        };
                    }
                    Action::CopyPin => {
                        message = match access.pin() {
                            PinState::Open { digits, .. } => match copy_pin(&dashed(&digits)).await {
                                Ok(()) => rust_i18n::t!("tui.pin.copied").into_owned(),
                                Err(error) => {
                                    rust_i18n::t!("tui.pin.cannot_copy", error = format!("{error:#}")).into_owned()
                                }
                            },
                            _ => rust_i18n::t!("tui.pin.none_open").into_owned(),
                        };
                    }
                    Action::Keys => {
                        view = View::Page {
                            title: rust_i18n::t!("tui.keys.title").into_owned(),
                            lines: key_lines(),
                            offset: 0,
                        };
                    }
                    Action::Language => {
                        let current = supervisor.language().unwrap_or_default();
                        view = View::Language {
                            selected: Language::ALL
                                .iter()
                                .position(|language| *language == current)
                                .unwrap_or(0),
                            first: false,
                        };
                    }
                    Action::New => view = View::Prompt(Prompt::new(Purpose::Create)),
                    Action::Rename | Action::Delete => {
                        if let Some(instance) = instances.get(selected) {
                            let name = instance.name.clone();
                            if matches!(instance.status, InstanceStatus::Running | InstanceStatus::Starting) {
                                message = rust_i18n::t!("tui.busy", name = name, state = instance.status.shown())
                                    .into_owned();
                            } else {
                                view = View::Prompt(Prompt::new(if action == Action::Rename {
                                    Purpose::Rename(name)
                                } else {
                                    Purpose::Delete(name)
                                }));
                            }
                        }
                    }
                    Action::Rescan => {
                        let kept = instances.get(selected).map(|instance| instance.name.clone());
                        supervisor.rescan().await?;
                        // The language first: the settings just read may change it.
                        let reloaded = supervisor.reload_settings().await;
                        follow_language(&supervisor);
                        message = match reloaded {
                            Ok(()) => rust_i18n::t!("tui.rescanned").into_owned(),
                            Err(error) => format!("{error:#}"),
                        };
                        selected = kept.and_then(|name| supervisor.position(&name)).unwrap_or(selected);
                    }
                    Action::MoveUp | Action::MoveDown => {
                        if let Some(instance) = instances.get(selected) {
                            let name = instance.name.clone();
                            let up = action == Action::MoveUp;
                            message = match supervisor.move_instance(&name, up).await {
                                Ok(true) => {
                                    rust_i18n::t!("tui.moved", name = name, file = SETTINGS_FILE).into_owned()
                                }
                                Ok(false) if up => rust_i18n::t!("tui.already_first", name = name).into_owned(),
                                Ok(false) => rust_i18n::t!("tui.already_last", name = name).into_owned(),
                                Err(error) => format!("{error:#}"),
                            };
                            selected = supervisor.position(&name).unwrap_or(selected);
                        }
                    }
                    Action::OpenDirectory => {
                        let dir = options.instances_dir.display();
                        message = match open_directory(&options.instances_dir) {
                            Ok(()) => rust_i18n::t!("tui.opening", target = dir).into_owned(),
                            Err(error) => {
                                rust_i18n::t!("tui.cannot_open", target = dir, error = format!("{error:#}"))
                                    .into_owned()
                            }
                        };
                    }
                    Action::EditSettings => {
                        let kept = instances.get(selected).map(|instance| instance.name.clone());
                        let path = options.instances_dir.join(SETTINGS_FILE);
                        message = match bootstrap_file(&path, SETTINGS_TEMPLATE) {
                            Err(error) => format!("{error:#}"),
                            Ok(()) => {
                                let editor = editor();
                                terminal.hand_to_editor(&editor, &path)?;
                                let edited = edit_config(&editor, &path).await;
                                terminal.resume()?;
                                screen.invalidate();
                                events = EventStream::new();
                                // Read whatever the editor left, even when it failed: the file
                                // may have been created above or saved before it failed.
                                let reloaded = supervisor.reload_settings().await;
                                follow_language(&supervisor);
                                match (edited, reloaded) {
                                    (Ok(()), Ok(())) => rust_i18n::t!("tui.settings.applied").into_owned(),
                                    (Err(error), _) | (Ok(()), Err(error)) => format!("{error:#}"),
                                }
                            }
                        };
                        selected = kept.and_then(|name| supervisor.position(&name)).unwrap_or(selected);
                    }
                    Action::StartAll => {
                        let stopped: Vec<_> = supervisor
                            .instances()
                            .into_iter()
                            .filter(|i| !matches!(i.status, InstanceStatus::Running | InstanceStatus::Starting))
                            .collect();
                        let mut failed = false;
                        for instance in stopped {
                            let name = instance.name.clone();
                            let started = match master.key_for(&instance.config_path()) {
                                Ok(key) => supervisor.start(&name, key.as_ref()).await,
                                Err(error) => Err(error),
                            };
                            if let Err(error) = started {
                                message = about(&name, &error);
                                failed = true;
                            }
                        }
                        if !failed {
                            message = rust_i18n::t!("tui.started_all").into_owned();
                        }
                    }
                    Action::Start => {
                        if let Some(instance) = instances.get(selected) {
                            let name = instance.name.clone();
                            message = if instance.status == InstanceStatus::Running {
                                rust_i18n::t!("tui.already_running", name = name).into_owned()
                            } else {
                                let started = match master.key_for(&instance.config_path()) {
                                    Ok(key) => supervisor.start(&name, key.as_ref()).await,
                                    Err(error) => Err(error),
                                };
                                match started {
                                    Ok(()) => rust_i18n::t!("tui.started", name = name).into_owned(),
                                    Err(error) => about(&name, &error),
                                }
                            };
                        }
                    }
                    Action::Specs => {
                        if let Some(instance) = instances.get(selected) {
                            view = View::Page {
                                title: rust_i18n::t!("tui.specs.title", name = instance.name).into_owned(),
                                lines: describe_instance(instance, router.port()),
                                offset: 0,
                            };
                        }
                    }
                    Action::Stop => {
                        if let Some(instance) = instances.get(selected) {
                            let name = instance.name.clone();
                            message = match supervisor.stop(&name).await {
                                Ok(()) => rust_i18n::t!("tui.stopped", name = name).into_owned(),
                                Err(error) => about(&name, &error),
                            };
                        }
                    }
                    Action::Restart => {
                        if let Some(instance) = instances.get(selected) {
                            let name = instance.name.clone();
                            let restarted = match master.key_for(&instance.config_path()) {
                                Ok(key) => supervisor.restart(&name, key.as_ref()).await,
                                Err(error) => Err(error),
                            };
                            message = match restarted {
                                Ok(()) => rust_i18n::t!("tui.restarted", name = name).into_owned(),
                                Err(error) => about(&name, &error),
                            };
                        }
                    }
                    Action::Open => {
                        if let Some(instance) = instances.get(selected) {
                            let url = instance_url(&instance.name, router.port());
                            message = if instance.status != InstanceStatus::Running {
                                rust_i18n::t!(
                                    "tui.not_running",
                                    name = instance.name,
                                    state = instance.status.shown()
                                )
                                .into_owned()
                            } else {
                                match open_browser(&url) {
                                    Ok(()) => rust_i18n::t!("tui.opening", target = url).into_owned(),
                                    Err(error) => {
                                        rust_i18n::t!("tui.cannot_open", target = url, error = format!("{error:#}"))
                                            .into_owned()
                                    }
                                }
                            };
                        }
                    }
                    Action::Configure => {
                        if let Some(instance) = instances.get(selected) {
                            view = View::Configure(Box::new(Configure::open(
                                &instance.name,
                                &instance.dir,
                                editor(),
                            )));
                        }
                    }
                }
            }
        }
    }

    terminal.suspend()?;
    supervisor.shutdown().await;
    drop(router);
    println!("zdesk: {}", rust_i18n::t!("tui.every_instance_stopped"));
    Ok(())
}

/// What the status line says when the TUI opens: what is wrong, if anything,
/// else where it listens. Kept to be said again in the language chosen on a
/// first start.
struct Opening {
    keychain: Option<String>,
    settings: Option<String>,
    mocked: bool,
    port: u16,
}

impl Opening {
    fn message(&self) -> String {
        let mut problems = Vec::new();
        if let Some(error) = &self.keychain {
            problems
                .push(rust_i18n::t!("tui.startup.keychain_problem", error = error).into_owned());
        }
        if let Some(error) = &self.settings {
            problems
                .push(rust_i18n::t!("tui.startup.settings_problem", error = error).into_owned());
        }
        if !problems.is_empty() {
            problems.join(" · ")
        } else if self.mocked {
            rust_i18n::t!("tui.startup.mock", variable = crate::keychain::MOCK_ENV).into_owned()
        } else {
            rust_i18n::t!(
                "tui.startup.listening",
                url = format!("http://{MASTER_HOST}:{}", self.port)
            )
            .into_owned()
        }
    }
}

/// What the TUI opens on: the language chooser when the settings name no
/// language, so it is asked before anything else and only until it is answered,
/// else the list. Settings that cannot be read open the list, which says why.
fn opening_view(settings_read: bool, language: Option<Language>) -> View {
    if settings_read && language.is_none() {
        View::Language {
            selected: 0,
            first: true,
        }
    } else {
        View::List
    }
}

/// `error` said of instance `name`, on the status line.
fn about(name: &str, error: &anyhow::Error) -> String {
    rust_i18n::t!(
        "tui.instance_error",
        name = name,
        error = format!("{error:#}")
    )
    .into_owned()
}

/// Speak the language the settings just read name: an edit of tui.toml can
/// change it as `L` does. Settings that name none are English, as the pages
/// the control plane serves and the workers it starts from now on are.
fn follow_language(supervisor: &Supervisor) {
    supervisor.language().unwrap_or_default().activate();
}

/// The master password this control plane opens its instances' configs with:
/// the account's, kept in the keychain.
///
/// Generated the first time the account needs one and kept there from then on,
/// as Chrome's and Slack's Safe Storage keys are, so nobody types or knows it
/// and every instance opens under the same one. Never asked for at the terminal,
/// and never `[server].master_password_file`: an instance has no `[server]`
/// block. Read from the keychain once per run, when the TUI starts and before
/// it takes the screen, so a keychain that asks the user with a system prompt
/// asks then rather than at the first start of an instance; a read that failed
/// is tried again by the next thing that needs it.
#[derive(Default)]
pub(super) struct Master(Option<MasterPassword>);

impl Master {
    /// The keychain's master password, generated and kept there when it keeps
    /// none. A keychain that would not answer is the error, so the TUI says so.
    pub(super) fn get(&mut self) -> anyhow::Result<&MasterPassword> {
        if self.0.is_none() {
            let _one_at_a_time = Self::lock()?;
            let master = match crate::keychain::load()
                .with_context(|| rust_i18n::t!("tui.master.cannot_read").into_owned())?
            {
                Some(master) => master,
                None => {
                    let master = MasterPassword::generate();
                    crate::keychain::save(&master)
                        .with_context(|| rust_i18n::t!("tui.master.cannot_keep").into_owned())?;
                    master
                }
            };
            self.0 = Some(master);
        }
        Ok(self.0.as_ref().expect("set just above"))
    }

    /// The account's lock on first-time generation, so two control planes
    /// started together (each with its own port and instances directory) do not
    /// both find the keychain empty and each keep a master the other's save
    /// replaces. The keychain has no create-if-absent, so a file beside the
    /// account's default instances directory stands in, whichever directory
    /// either was given. On the mock store, under test or `ZDESK_KEYCHAIN=mock`,
    /// the store is the process's own and there is nothing to share.
    fn lock() -> anyhow::Result<Option<std::fs::File>> {
        if crate::keychain::mocked()? {
            return Ok(None);
        }
        let instances = default_instances_dir()?;
        let root = instances
            .parent()
            .with_context(|| rust_i18n::t!("tui.master.no_parent").into_owned())?;
        std::fs::create_dir_all(root).with_context(|| cannot("tui.cannot_create", root))?;
        let path = root.join("master.lock");
        let file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .with_context(|| cannot("tui.cannot_open_file", &path))?;
        file.lock()
            .with_context(|| cannot("tui.cannot_lock", &path))?;
        Ok(Some(file))
    }

    /// The key a start of the instance whose config is at `path` hands its worker:
    /// `None` for a config that names no passwords. A `[master]` block the
    /// keychain's master password does not open was made under another account's,
    /// and is told as one.
    fn key_for(&mut self, path: &Path) -> anyhow::Result<Option<Key>> {
        let text =
            std::fs::read_to_string(path).with_context(|| cannot("tui.cannot_read", path))?;
        // The whole check a worker starts with, before a running one is stopped
        // for a restart that could not start again.
        crate::worker::check(&text).with_context(|| cannot("tui.in_file", path))?;
        let file = ConfigFile::parse_with(&text, Audience::Worker)?;
        // The one thing the start opens that the check above cannot see: the
        // meter's database, which an existing file has to be.
        if let Some(meter) = file.meter.as_ref().filter(|meter| meter.enabled) {
            let database = meter.database_in(&crate::config::state_dir(path));
            crate::throughput::ThroughputStore::check(&database)?;
        }
        if !file.needs_master() {
            return Ok(None);
        }
        let master = self.get()?;
        file.key(master)
            .map(Some)
            .with_context(|| foreign_master(path))
    }
}

/// What a config whose `[master]` the keychain's master password does not open
/// is told: it was made under another account's, and nothing here can derive
/// that key again.
pub(super) fn foreign_master(path: &Path) -> String {
    cannot("tui.master.foreign", path)
}

/// The text at `key`, which names a file as `%{path}`: what could not be done
/// to it, as the context of the error that says why.
pub(super) fn cannot(key: &str, path: &Path) -> String {
    rust_i18n::t!(key, path = path.display()).into_owned()
}

/// The operator's editor: `VISUAL`, else `EDITOR`, else the platform's own.
fn editor() -> String {
    std::env::var("VISUAL")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .or_else(|| {
            std::env::var("EDITOR")
                .ok()
                .filter(|value| !value.trim().is_empty())
        })
        .unwrap_or_else(|| String::from(DEFAULT_EDITOR))
}

/// Opens the instance config in `editor` and waits for it.
///
/// `VISUAL` and `EDITOR` hold a shell command line, not a program path: `subl -w`
/// and `code --wait` are ordinary values, and every tool that honours these
/// variables lets the shell split them. So the value is handed to the platform's
/// shell with the path kept out of the words it splits.
async fn edit_config(editor: &str, path: &Path) -> anyhow::Result<()> {
    let status = editor_command(editor, path)
        .status()
        .await
        .with_context(|| rust_i18n::t!("tui.editor.cannot_start", editor = editor).into_owned())?;
    anyhow::ensure!(
        status.success(),
        "{}",
        rust_i18n::t!("tui.editor.failed", editor = editor, status = status)
    );
    Ok(())
}

#[cfg(unix)]
const DEFAULT_EDITOR: &str = "vi";
#[cfg(windows)]
const DEFAULT_EDITOR: &str = "notepad";

/// `sh -c`, with the path as a positional argument.
#[cfg(unix)]
fn editor_command(editor: &str, path: &Path) -> Command {
    let mut command = Command::new("sh");
    command
        .arg("-c")
        .arg(format!("{editor} \"$@\""))
        .arg("sh")
        .arg(path);
    command
}

/// `cmd /c`, with the path quoted after the editor's own words.
///
/// The line is handed over raw, because cmd does not split its command line the
/// way a program's `argv` is split and an escaped argument would reach it with
/// its escapes. `/s` strips exactly the outer pair of quotes, leaving
/// `<editor> "%ZDESK_EDIT_PATH%"`. The path arrives in that variable rather than
/// in the line, because cmd expands `%NAME%` inside quotes too and a directory may
/// be called `%TEMP%`; what a variable expands to is not expanded again, and a
/// Windows path cannot hold a `"` to break out of its quotes. `/v:off` keeps a `!`
/// literal whatever the registry says about delayed expansion, and `/d` skips any
/// AutoRun it sets.
#[cfg(windows)]
fn editor_command(editor: &str, path: &Path) -> Command {
    let mut command = Command::new("cmd.exe");
    command.env("ZDESK_EDIT_PATH", path).raw_arg(format!(
        "/d /v:off /s /c \"{editor} \"%ZDESK_EDIT_PATH%\"\""
    ));
    command
}

/// The instance's origin on the shared port. A browser without a login there is
/// asked for the PIN on it.
fn instance_url(name: &str, port: u16) -> String {
    format!("http://{name}.{MASTER_HOST}:{port}")
}

/// Hands `url` to the desktop's default browser without waiting for it: some
/// launchers stay until the browser exits. None of them gets the terminal, which
/// the TUI is drawing on.
fn open_browser(url: &str) -> anyhow::Result<()> {
    detach(browser_command(url))
        .with_context(|| rust_i18n::t!("tui.cannot_start_browser").into_owned())
}

/// Shows `dir` in the desktop's file manager, without waiting for it, as
/// [`open_browser`] hands over a URL.
fn open_directory(dir: &Path) -> anyhow::Result<()> {
    detach(directory_command(dir))
        .with_context(|| rust_i18n::t!("tui.cannot_start_file_manager").into_owned())
}

fn detach(mut command: Command) -> std::io::Result<()> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Ok(())
}

#[cfg(target_os = "macos")]
fn directory_command(dir: &Path) -> Command {
    let mut command = Command::new("open");
    command.arg(dir);
    command
}

#[cfg(all(unix, not(target_os = "macos")))]
fn directory_command(dir: &Path) -> Command {
    let mut command = Command::new("xdg-open");
    command.arg(dir);
    command
}

/// Explorer itself rather than `start`, so the path is an argument and never
/// passes through `cmd.exe`'s parsing.
#[cfg(windows)]
fn directory_command(dir: &Path) -> Command {
    let mut command = Command::new("explorer.exe");
    command.arg(dir);
    command
}

#[cfg(target_os = "macos")]
fn browser_command(url: &str) -> Command {
    let mut command = Command::new("open");
    command.arg(url);
    command
}

#[cfg(all(unix, not(target_os = "macos")))]
fn browser_command(url: &str) -> Command {
    let mut command = Command::new("xdg-open");
    command.arg(url);
    command
}

/// `start`, whose first quoted word is a window title, so the empty one keeps
/// the URL from being taken for it.
#[cfg(windows)]
fn browser_command(url: &str) -> Command {
    let mut command = Command::new("cmd.exe");
    command.raw_arg(format!("/d /c start \"\" \"{url}\""));
    command
}

/// Whether the worker's strict check refuses the config in instance `dir`.
fn refused(dir: &Path) -> bool {
    validate_config(&super::Instance::new(dir).config_path()).is_err()
}

fn validate_config(path: &Path) -> anyhow::Result<()> {
    let text = std::fs::read_to_string(path).with_context(|| cannot("tui.cannot_read", path))?;
    super::check(&text)
}

struct TerminalSession {
    state: Terminal,
}

/// Who has the terminal.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Terminal {
    /// The TUI, drawing on the alternate screen in raw mode.
    Drawn,
    /// Something else, on the screen the TUI was started from.
    Suspended,
    /// An editor, on the alternate screen under a notice saying what it is
    /// editing: a window of its own (`code --wait`, Notepad) leaves the notice
    /// up while the TUI waits for it, and one in the terminal draws over it.
    Editing,
}

impl TerminalSession {
    fn enter() -> anyhow::Result<Self> {
        anyhow::ensure!(
            std::io::IsTerminal::is_terminal(&std::io::stdin())
                && std::io::IsTerminal::is_terminal(&std::io::stdout()),
            "{}",
            rust_i18n::t!("tui.needs_terminal")
        );
        terminal::enable_raw_mode()
            .with_context(|| rust_i18n::t!("tui.terminal.raw_mode").into_owned())?;
        if let Err(error) = execute!(std::io::stdout(), EnterAlternateScreen, Hide) {
            let _ = terminal::disable_raw_mode();
            return Err(error).with_context(|| rust_i18n::t!("tui.terminal.enter").into_owned());
        }
        Ok(Self {
            state: Terminal::Drawn,
        })
    }

    fn suspend(&mut self) -> anyhow::Result<()> {
        match self.state {
            Terminal::Suspended => {}
            Terminal::Drawn | Terminal::Editing => {
                execute!(std::io::stdout(), Show, LeaveAlternateScreen)
                    .with_context(|| rust_i18n::t!("tui.terminal.leave").into_owned())?;
                terminal::disable_raw_mode()
                    .with_context(|| rust_i18n::t!("tui.terminal.restore").into_owned())?;
                self.state = Terminal::Suspended;
            }
        }
        Ok(())
    }

    /// Hands the terminal to `editor`, opening `path`, with a notice of it left
    /// on the screen rather than whatever the TUI was started from, which would
    /// look as if the TUI had quit.
    fn hand_to_editor(&mut self, editor: &str, path: &Path) -> anyhow::Result<()> {
        if self.state == Terminal::Drawn {
            let (width, _) = terminal::size().unwrap_or((80, 24));
            let mut notice = Vec::new();
            editing_notice(&mut notice, width, editor, path)?;
            let mut stdout = std::io::stdout();
            stdout
                .write_all(&notice)
                .and_then(|()| stdout.flush())
                .with_context(|| rust_i18n::t!("tui.terminal.write").into_owned())?;
            terminal::disable_raw_mode()
                .with_context(|| rust_i18n::t!("tui.terminal.restore").into_owned())?;
            self.state = Terminal::Editing;
        }
        Ok(())
    }

    fn resume(&mut self) -> anyhow::Result<()> {
        if self.state == Terminal::Editing {
            discard_typed_ahead()?;
        }
        if self.state != Terminal::Drawn {
            terminal::enable_raw_mode()
                .with_context(|| rust_i18n::t!("tui.terminal.raw_mode").into_owned())?;
            // Entered again from `Editing` too: an editor in the terminal leaves the
            // alternate screen as it exits, whether or not it found the TUI there.
            execute!(std::io::stdout(), EnterAlternateScreen, Hide)
                .with_context(|| rust_i18n::t!("tui.terminal.enter").into_owned())?;
            self.state = Terminal::Drawn;
        }
        Ok(())
    }
}

impl Drop for TerminalSession {
    fn drop(&mut self) {
        if self.state != Terminal::Suspended {
            let _ = execute!(std::io::stdout(), Show, LeaveAlternateScreen);
            let _ = terminal::disable_raw_mode();
        }
    }
}

/// Drops what was typed at the terminal while an editor in a window of its own
/// had the file and the TUI waited, which it would otherwise read as its keys
/// once back: an `x` meant for the editor would stop an instance. A terminal
/// editor has read its own keys, and leaves nothing.
#[cfg(unix)]
fn discard_typed_ahead() -> anyhow::Result<()> {
    // SAFETY: tcflush only discards the queue of the descriptor it is given.
    if unsafe { libc::tcflush(libc::STDIN_FILENO, libc::TCIFLUSH) } != 0 {
        return Err(std::io::Error::last_os_error())
            .with_context(|| rust_i18n::t!("tui.terminal.discard").into_owned());
    }
    Ok(())
}

#[cfg(windows)]
fn discard_typed_ahead() -> anyhow::Result<()> {
    use windows_sys::Win32::System::Console::{
        FlushConsoleInputBuffer, GetStdHandle, STD_INPUT_HANDLE,
    };
    // SAFETY: both take and return plain handles; the input handle is this
    // process's console, which outlives the call.
    if unsafe { FlushConsoleInputBuffer(GetStdHandle(STD_INPUT_HANDLE)) } == 0 {
        return Err(std::io::Error::last_os_error())
            .with_context(|| rust_i18n::t!("tui.terminal.discard").into_owned());
    }
    Ok(())
}

/// What the screen shows while an editor has `path` open: the file, the editor,
/// and the way back. The path is not clipped, since it is what to look for in
/// the editor's window; it wraps instead.
fn editing_notice(
    out: &mut impl Write,
    width: u16,
    editor: &str,
    path: &Path,
) -> std::io::Result<()> {
    queue!(out, MoveTo(0, 0), Clear(ClearType::All))?;
    line(
        out,
        0,
        width,
        &rust_i18n::t!("tui.editing.title", version = VERSION, editor = editor),
        Some(Color::Cyan),
        true,
    )?;
    let path = path.display().to_string();
    queue!(out, MoveTo(0, 2), Print(&path))?;
    let rows = columns(&path).div_ceil(usize::from(width.max(1))).max(1);
    let next = 2 + u16::try_from(rows).unwrap_or(u16::MAX - 4);
    line(
        out,
        next.saturating_add(1),
        width,
        &rust_i18n::t!("tui.editing.back"),
        None,
        false,
    )?;
    queue!(out, MoveTo(0, next.saturating_add(3)), Show)
}

/// The frame currently on the terminal, so an identical one is not written again.
///
/// The loop wakes on a 250 ms tick whether or not anything moved, and a frame
/// begins by erasing the display. Repainting that unchanged frame four times a
/// second is what stops a terminal that anchors a selection to the text under it —
/// VS Code's — from letting anyone select a URL off this screen: the selection is
/// dropped by the next tick's erase. So the frame is built into a buffer and
/// compared, and an idle control plane writes nothing at all.
#[derive(Default)]
struct Screen {
    shown: Vec<u8>,
}

impl Screen {
    fn draw(&mut self, frame: Vec<u8>, out: &mut impl Write) -> anyhow::Result<()> {
        if frame == self.shown {
            return Ok(());
        }
        out.write_all(&frame)
            .with_context(|| rust_i18n::t!("tui.terminal.write").into_owned())?;
        out.flush()
            .with_context(|| rust_i18n::t!("tui.terminal.write").into_owned())?;
        self.shown = frame;
        Ok(())
    }

    /// Forget what is on screen, for when something else has been writing to it.
    fn invalidate(&mut self) {
        self.shown.clear();
    }
}

/// What the screen is showing. One value rather than a flag per overlay, because
/// the list, a prompt and a page each take the keyboard whole.
enum View {
    List,
    /// A line being typed under the list.
    Prompt(Prompt),
    /// The list, asked whether to stop its `running` instances and quit.
    Quitting {
        running: usize,
    },
    /// A page to read — one instance's specs, or the keys — as built when it was
    /// opened, scrolled by `offset` lines.
    Page {
        title: String,
        lines: Vec<String>,
        offset: usize,
    },
    /// The selected instance's configure screens.
    Configure(Box<Configure>),
    /// The languages to choose from, `selected` the one the cursor is on: the
    /// first thing a TUI with no language chosen shows, and `L`'s.
    Language {
        selected: usize,
        first: bool,
    },
}

/// A line typed under the list, and what Enter does with it.
struct Prompt {
    purpose: Purpose,
    input: LineInput,
    /// Why the last Enter did not go through, shown until the next key.
    error: Option<String>,
}

/// What a [`Prompt`] is for.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Purpose {
    /// A new instance's name.
    Create,
    /// The new name of the instance named here.
    Rename(String),
    /// The word [`DELETE_WORD`], to delete the instance named here.
    Delete(String),
}

/// What the delete prompt takes before Enter deletes an instance: a word typed
/// out, so that no slip of the keys takes an instance and its passwords with it.
const DELETE_WORD: &str = "delete";

impl Prompt {
    fn new(purpose: Purpose) -> Self {
        // A rename starts from the name it changes, which is often most of the
        // new one.
        let text = match &purpose {
            Purpose::Rename(from) => from.clone(),
            Purpose::Create | Purpose::Delete(_) => String::new(),
        };
        Self {
            purpose,
            input: LineInput::new(text),
            error: None,
        }
    }

    /// The prompt's two rows, `width` columns wide, their colour, and the
    /// cursor's column in the second: what it asks, naming the instance whole,
    /// and then the text typed, after what it is. A name is one DNS label, so
    /// the first row fits 80 columns; the text typed can be longer than its
    /// row, which then shows the part the cursor is in.
    fn rows(&self, width: u16) -> (String, String, Color, u16) {
        let (question, label, color) = match &self.purpose {
            Purpose::Create => (
                rust_i18n::t!("tui.prompt.create"),
                rust_i18n::t!("tui.prompt.name"),
                Color::Yellow,
            ),
            Purpose::Rename(from) => (
                rust_i18n::t!("tui.prompt.rename", name = from),
                rust_i18n::t!("tui.prompt.new_name"),
                Color::Yellow,
            ),
            Purpose::Delete(name) => (
                rust_i18n::t!("tui.prompt.delete", name = name),
                rust_i18n::t!("tui.prompt.delete_word", word = DELETE_WORD),
                Color::Red,
            ),
        };
        let lead = columns(&label);
        let (shown, column) = self
            .input
            .window((width as usize).saturating_sub(lead), false);
        (
            question.into_owned(),
            format!("{label}{shown}"),
            color,
            (lead + column) as u16,
        )
    }

    /// The word Enter's key is shown with.
    fn enter(&self) -> String {
        match self.purpose {
            Purpose::Create => rust_i18n::t!("tui.prompt.enter_create"),
            Purpose::Rename(_) => rust_i18n::t!("tui.prompt.enter_rename"),
            Purpose::Delete(_) => rust_i18n::t!("tui.prompt.enter_delete"),
        }
        .into_owned()
    }

    /// What the status line says when Esc leaves the prompt.
    fn cancelled(&self) -> String {
        match &self.purpose {
            Purpose::Create => rust_i18n::t!("tui.prompt.create_cancelled"),
            Purpose::Rename(from) => rust_i18n::t!("tui.prompt.not_renamed", name = from),
            Purpose::Delete(name) => rust_i18n::t!("tui.prompt.not_deleted", name = name),
        }
        .into_owned()
    }
}

/// What a key does on the instance list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Up,
    Down,
    Specs,
    Start,
    Stop,
    Restart,
    Open,
    Configure,
    Rename,
    Delete,
    New,
    StartAll,
    Rescan,
    MoveUp,
    MoveDown,
    OpenDirectory,
    EditSettings,
    NewPin,
    CopyPin,
    Language,
    Keys,
    Quit,
}

/// Which heading of the keys page a binding is listed under.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Group {
    Selected,
    Instances,
    ControlPlane,
}

impl Group {
    const ALL: [Self; 3] = [Self::Selected, Self::Instances, Self::ControlPlane];

    fn heading(self) -> String {
        match self {
            Self::Selected => rust_i18n::t!("tui.group.selected"),
            Self::Instances => rust_i18n::t!("tui.group.instances"),
            Self::ControlPlane => rust_i18n::t!("tui.group.control_plane"),
        }
        .into_owned()
    }
}

/// One action's keys and the words the screen says about it.
struct Binding {
    action: Action,
    codes: &'static [KeyCode],
    /// The key of the word the key bar shows after the key.
    label: &'static str,
    /// The key of the keys page's sentence.
    about: &'static str,
    group: Group,
    /// Where the key bar under the list ranks it, if the bar shows it at all.
    /// The bar names every ranked key a terminal has room for; one too narrow
    /// for them all loses the highest rank first, the last listed of a rank
    /// before the rest. Every binding is on the keys page; the arrows go without
    /// saying, and the access panel names P and c.
    bar: Option<u8>,
}

/// Every key the list takes. The key bar and the keys page are drawn from this
/// and the key loop looks its actions up here, so an action added here is one
/// the screen already explains.
const BINDINGS: &[Binding] = &[
    Binding {
        action: Action::Up,
        codes: &[KeyCode::Up, KeyCode::Char('k')],
        label: "tui.key.up.label",
        about: "tui.key.up.about",
        group: Group::Instances,
        bar: None,
    },
    Binding {
        action: Action::Down,
        codes: &[KeyCode::Down, KeyCode::Char('j')],
        label: "tui.key.down.label",
        about: "tui.key.down.about",
        group: Group::Instances,
        bar: None,
    },
    Binding {
        action: Action::Configure,
        codes: &[KeyCode::Enter],
        label: "tui.key.configure.label",
        about: "tui.key.configure.about",
        group: Group::Selected,
        bar: Some(2),
    },
    Binding {
        action: Action::Start,
        codes: &[KeyCode::Char('s')],
        label: "tui.key.start.label",
        about: "tui.key.start.about",
        group: Group::Selected,
        bar: Some(2),
    },
    Binding {
        action: Action::Stop,
        codes: &[KeyCode::Char('x')],
        label: "tui.key.stop.label",
        about: "tui.key.stop.about",
        group: Group::Selected,
        bar: Some(2),
    },
    Binding {
        action: Action::Restart,
        codes: &[KeyCode::Char('r')],
        label: "tui.key.restart.label",
        about: "tui.key.restart.about",
        group: Group::Selected,
        bar: Some(3),
    },
    Binding {
        action: Action::Open,
        codes: &[KeyCode::Char('o')],
        label: "tui.key.open.label",
        about: "tui.key.open.about",
        group: Group::Selected,
        bar: Some(2),
    },
    Binding {
        action: Action::Specs,
        codes: &[KeyCode::Char('i')],
        label: "tui.key.specs.label",
        about: "tui.key.specs.about",
        group: Group::Selected,
        bar: Some(2),
    },
    Binding {
        action: Action::Rename,
        codes: &[KeyCode::Char('m')],
        label: "tui.key.rename.label",
        about: "tui.key.rename.about",
        group: Group::Selected,
        bar: Some(3),
    },
    Binding {
        action: Action::Delete,
        codes: &[KeyCode::Char('D')],
        label: "tui.key.delete.label",
        about: "tui.key.delete.about",
        group: Group::Selected,
        bar: Some(3),
    },
    Binding {
        action: Action::New,
        codes: &[KeyCode::Char('n')],
        label: "tui.key.new.label",
        about: "tui.key.new.about",
        group: Group::Instances,
        bar: Some(2),
    },
    Binding {
        action: Action::StartAll,
        codes: &[KeyCode::Char('a')],
        label: "tui.key.start_all.label",
        about: "tui.key.start_all.about",
        group: Group::Instances,
        bar: Some(3),
    },
    Binding {
        action: Action::Rescan,
        codes: &[KeyCode::Char('R')],
        label: "tui.key.rescan.label",
        about: "tui.key.rescan.about",
        group: Group::Instances,
        bar: Some(3),
    },
    Binding {
        action: Action::MoveUp,
        codes: &[KeyCode::Char('K')],
        label: "tui.key.move_up.label",
        about: "tui.key.move_up.about",
        group: Group::Instances,
        bar: Some(3),
    },
    Binding {
        action: Action::MoveDown,
        codes: &[KeyCode::Char('J')],
        label: "tui.key.move_down.label",
        about: "tui.key.move_down.about",
        group: Group::Instances,
        bar: Some(3),
    },
    Binding {
        action: Action::OpenDirectory,
        codes: &[KeyCode::Char('d')],
        label: "tui.key.open_directory.label",
        about: "tui.key.open_directory.about",
        group: Group::Instances,
        bar: Some(3),
    },
    Binding {
        action: Action::EditSettings,
        codes: &[KeyCode::Char('E')],
        label: "tui.key.edit_settings.label",
        about: "tui.key.edit_settings.about",
        group: Group::Instances,
        bar: Some(3),
    },
    Binding {
        action: Action::NewPin,
        codes: &[KeyCode::Char('P')],
        label: "tui.key.new_pin.label",
        about: "tui.key.new_pin.about",
        group: Group::ControlPlane,
        bar: None,
    },
    Binding {
        action: Action::CopyPin,
        codes: &[KeyCode::Char('c')],
        label: "tui.key.copy_pin.label",
        about: "tui.key.copy_pin.about",
        group: Group::ControlPlane,
        bar: None,
    },
    Binding {
        action: Action::Language,
        codes: &[KeyCode::Char('L')],
        label: "tui.key.language.label",
        about: "tui.key.language.about",
        group: Group::ControlPlane,
        bar: Some(3),
    },
    Binding {
        action: Action::Keys,
        codes: &[KeyCode::Char('?')],
        label: "tui.key.keys.label",
        about: "tui.key.keys.about",
        group: Group::ControlPlane,
        bar: Some(1),
    },
    Binding {
        action: Action::Quit,
        codes: &[KeyCode::Char('q')],
        label: "tui.key.quit.label",
        about: "tui.key.quit.about",
        group: Group::ControlPlane,
        bar: Some(0),
    },
];

fn action_for(code: KeyCode) -> Option<Action> {
    BINDINGS
        .iter()
        .find(|binding| binding.codes.contains(&code))
        .map(|binding| binding.action)
}

fn key_name(code: KeyCode) -> String {
    match code {
        KeyCode::Up => "↑".to_owned(),
        KeyCode::Down => "↓".to_owned(),
        KeyCode::Enter => "Enter".to_owned(),
        KeyCode::Esc => "Esc".to_owned(),
        KeyCode::Char(character) => character.to_string(),
        other => format!("{other:?}"),
    }
}

/// The keys page: every binding under its heading.
fn key_lines() -> Vec<String> {
    let mut lines = Vec::new();
    for group in Group::ALL {
        if !lines.is_empty() {
            lines.push(String::new());
        }
        lines.push(group.heading());
        for binding in BINDINGS.iter().filter(|binding| binding.group == group) {
            let keys: Vec<_> = binding.codes.iter().map(|code| key_name(*code)).collect();
            lines.push(format!(
                "  {} {}",
                pad(&keys.join(" "), 10),
                rust_i18n::t!(binding.about)
            ));
        }
    }
    lines
}

/// The key bar under the list, in the order the bindings are listed, as much of
/// it as fits `width`. What does not fit goes by [`Binding::bar`]: the keys
/// only the keys page names otherwise, then the everyday instance keys, then
/// the keys page, so quitting is the last key named.
fn list_bar(width: u16) -> Vec<(String, String)> {
    let mut shown: Vec<_> = BINDINGS
        .iter()
        .filter(|binding| binding.bar.is_some())
        .collect();
    while bar_width(&shown) > width as usize {
        // `max_by_key` keeps the last of equal ranks, the last listed.
        let Some((drop, _)) = shown
            .iter()
            .enumerate()
            .max_by_key(|(_, binding)| binding.bar)
        else {
            break;
        };
        shown.remove(drop);
    }
    shown
        .iter()
        .map(|binding| {
            (
                key_name(binding.codes[0]),
                rust_i18n::t!(binding.label).into_owned(),
            )
        })
        .collect()
}

/// The columns a key bar of these bindings takes: each key, a space and its
/// word, two spaces between pairs.
fn bar_width(bindings: &[&Binding]) -> usize {
    let pairs: usize = bindings
        .iter()
        .map(|binding| {
            columns(&key_name(binding.codes[0])) + 1 + columns(&rust_i18n::t!(binding.label))
        })
        .sum();
    pairs + 2 * bindings.len().saturating_sub(1)
}

/// A run of text in its colour and weight, as a row of the screen is drawn.
type Run = (String, Option<Color>, bool);

/// The bytes that put `text` on the clipboard through the terminal: OSC 52,
/// which the terminal emulator answers, so it reaches the clipboard of the
/// machine whose screen this is, through SSH. iTerm2, kitty, WezTerm, Ghostty,
/// Alacritty, foot and Windows Terminal take it; Apple's Terminal.app drops it,
/// which is what the plain PIN on screen is for.
fn clipboard_write(text: &str) -> Vec<u8> {
    let encoded = base64::engine::general_purpose::STANDARD.encode(text);
    format!("\x1b]52;c;{encoded}\x07").into_bytes()
}

/// Put `text` on the clipboard. Inside tmux, through a tmux buffer: tmux's
/// default `set-clipboard external` drops an application's OSC 52 but sends
/// tmux's own copies on to the outer terminal, which `set-buffer -w` asks for.
/// Elsewhere, OSC 52 straight to the terminal.
async fn copy_pin(text: &str) -> anyhow::Result<()> {
    if std::env::var_os("TMUX").is_some_and(|value| !value.is_empty()) {
        let output = Command::new("tmux")
            .args(["set-buffer", "-w", "--", text])
            .stdin(Stdio::null())
            .output()
            .await
            .context("cannot run tmux")?;
        anyhow::ensure!(
            output.status.success(),
            "tmux set-buffer -w failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
        return Ok(());
    }
    let mut out = std::io::stdout().lock();
    out.write_all(&clipboard_write(text))
        .and_then(|()| out.flush())
        .with_context(|| rust_i18n::t!("tui.terminal.write").into_owned())
}

/// A six-digit PIN as it is read out and typed: `123-456`. The dash keeps it one
/// word for a double-click, and the PIN field drops it.
fn dashed(digits: &str) -> String {
    match digits.split_at_checked(3) {
        Some((first, second)) => format!("{first}-{second}"),
        None => digits.to_owned(),
    }
}

/// The access panel's three rows: the PIN a browser logs in with, in a colour
/// of its own beside its label, or why no new browser can log in with one. A
/// PIN that has logged a browser in leaves the panel, and the panel says so.
fn access_rows(pin: &PinState) -> [Vec<Run>; 3] {
    let hint = (
        rust_i18n::t!("tui.access.hint").into_owned(),
        Some(Color::DarkGrey),
        false,
    );
    // Browsers already logged in stay in whatever the PIN's state; only a new
    // login needs it.
    let refused = rust_i18n::t!("tui.access.refused").into_owned();
    let (heading, detail) = match pin {
        PinState::Open {
            digits,
            expires_at,
            minutes_left,
        } => (
            vec![
                ("PIN ".to_owned(), Some(Color::Green), true),
                (dashed(digits), Some(Color::Magenta), true),
                // The PIN form takes it either way, as its own hint says.
                (
                    rust_i18n::t!("tui.access.dash").into_owned(),
                    Some(Color::DarkGrey),
                    false,
                ),
            ],
            rust_i18n::t!(
                "tui.access.expires",
                time = expires_at,
                minutes = minutes_left
            )
            .into_owned(),
        ),
        PinState::Used { at } => (
            vec![(
                rust_i18n::t!("tui.access.used", time = at).into_owned(),
                Some(Color::Green),
                true,
            )],
            refused,
        ),
        PinState::Expired => (
            vec![(
                rust_i18n::t!("tui.access.expired").into_owned(),
                Some(Color::Yellow),
                true,
            )],
            refused,
        ),
        PinState::Withdrawn => (
            vec![(
                rust_i18n::t!("tui.access.withdrawn", count = MAX_WRONG).into_owned(),
                Some(Color::Red),
                true,
            )],
            refused,
        ),
    };
    [heading, vec![(detail, None, false)], vec![hint]]
}

/// The rows above the list: the title, the instances directory, a blank row,
/// the access panel's five, a blank row and the column headings.
const LIST_TOP: u16 = 10;
/// The rows below it: a blank row, the rule, the message and the key bar.
const LIST_BOTTOM: u16 = 4;

/// The line above the key bar: the selected instance's detail, saying how it
/// ended, unless `message` is a `notice` answering the last key, or there is no
/// detail.
fn status_line(instances: &[InstanceInfo], selected: usize, message: &str, notice: bool) -> String {
    let instance = instances.get(selected).filter(|_| !notice);
    if let Some(detail) = instance.and_then(|instance| instance.detail.as_deref()) {
        return detail.to_owned();
    }
    match instance.filter(|instance| instance.refused()) {
        Some(instance) => rust_i18n::t!("tui.refused_config", name = instance.name).into_owned(),
        None => message.to_owned(),
    }
}

fn render(
    size: (u16, u16),
    options: &TuiOptions,
    pin: &PinState,
    instances: &[InstanceInfo],
    selected: usize,
    view: &View,
    status: &str,
) -> anyhow::Result<Vec<u8>> {
    let mut frame = Vec::new();
    queue!(frame, MoveTo(0, 0), Clear(ClearType::All))?;
    // The terminal's own cursor is where text is typed, so that a line edited
    // in its middle shows where, and an input method composes there.
    match draw(
        &mut frame, size, options, pin, instances, selected, view, status,
    )? {
        Some((column, row)) => queue!(frame, MoveTo(column, row), Show)?,
        None => queue!(frame, Hide)?,
    }
    Ok(frame)
}

/// Draw `view` into `frame`, and say where the cursor goes if it types text.
#[allow(clippy::too_many_arguments)]
fn draw(
    frame: &mut Vec<u8>,
    size: (u16, u16),
    options: &TuiOptions,
    pin: &PinState,
    instances: &[InstanceInfo],
    selected: usize,
    view: &View,
    status: &str,
) -> anyhow::Result<Option<(u16, u16)>> {
    let (width, height) = size;
    let port = options.port;
    if let View::Page {
        title,
        lines,
        offset,
    } = view
    {
        render_page(frame, width, height, title, lines, *offset)?;
        return Ok(None);
    }
    if let View::Configure(configure) = view {
        let running = instances.iter().any(|instance| {
            instance.name == configure.instance()
                && matches!(
                    instance.status,
                    InstanceStatus::Running | InstanceStatus::Starting
                )
        });
        return Ok(configure.render(frame, width, height, running)?);
    }
    if let View::Language { selected, first } = view {
        render_languages(frame, width, height, *selected, *first)?;
        return Ok(None);
    }
    line(
        frame,
        0,
        width,
        &format!("zDesk {VERSION} · http://{MASTER_HOST}:{port}"),
        Some(Color::Cyan),
        true,
    )?;
    line(
        frame,
        1,
        width,
        &rust_i18n::t!("tui.list.directory", path = options.instances_dir.display()),
        Some(Color::DarkGrey),
        false,
    )?;
    let access = access_rows(pin);
    panel(frame, 3, width, &rust_i18n::t!("tui.access.title"), &access)?;
    line(
        frame,
        LIST_TOP - 1,
        width,
        &format!(
            "  {}{}{}",
            pad(&rust_i18n::t!("tui.list.instance"), 21),
            pad(&rust_i18n::t!("tui.list.state"), 11),
            rust_i18n::t!("tui.list.url")
        ),
        Some(Color::DarkGrey),
        false,
    )?;

    let available = height.saturating_sub(LIST_TOP + LIST_BOTTOM) as usize;
    let start = if selected >= available && available > 0 {
        selected + 1 - available
    } else {
        0
    };
    for (row, (index, instance)) in instances
        .iter()
        .enumerate()
        .skip(start)
        .take(available)
        .enumerate()
    {
        let marker = if index == selected { '›' } else { ' ' };
        let chosen = index == selected;
        let color = chosen.then_some(Color::Yellow);
        let name = format!("{marker} {} ", pad(&instance.name, 20));
        let (state, state_color) = if instance.refused() {
            (rust_i18n::t!("tui.state.invalid").into_owned(), Color::Red)
        } else {
            (instance.status.shown(), instance.status.color())
        };
        let state = format!("{} ", pad(&state, 10));
        let url = instance_url(&instance.name, port);
        spans(
            frame,
            LIST_TOP + row as u16,
            width,
            &[
                (&name, color, chosen),
                (&state, Some(state_color), chosen),
                (&url, color, chosen),
            ],
        )?;
    }
    if instances.is_empty() {
        line(
            frame,
            LIST_TOP,
            width,
            &rust_i18n::t!("tui.list.empty"),
            Some(Color::Yellow),
            false,
        )?;
    }

    // A prompt takes the blank row under the list as well.
    let rule = height.saturating_sub(if matches!(view, View::Prompt(_)) {
        4
    } else {
        3
    });
    line(
        frame,
        rule,
        width,
        &"─".repeat(width as usize),
        Some(Color::DarkGrey),
        false,
    )?;
    let cancel = || {
        (
            "Esc".to_owned(),
            rust_i18n::t!("tui.bar.cancel").into_owned(),
        )
    };
    match view {
        View::Prompt(prompt) => {
            let (question, input, color, column) = prompt.rows(width);
            line(frame, rule + 1, width, &question, Some(color), true)?;
            line(frame, rule + 2, width, &input, Some(color), false)?;
            match &prompt.error {
                Some(error) => line(frame, rule + 3, width, error, Some(Color::Red), false)?,
                None => key_bar(
                    frame,
                    rule + 3,
                    width,
                    &[("Enter".to_owned(), prompt.enter()), cancel()],
                )?,
            }
            Ok(Some((column.min(width.saturating_sub(1)), rule + 2)))
        }
        View::Quitting { running } => {
            let question = match running {
                1 => rust_i18n::t!("tui.quit.ask_one"),
                count => rust_i18n::t!("tui.quit.ask_many", count = count),
            };
            line(frame, rule + 1, width, &question, Some(Color::Yellow), true)?;
            key_bar(
                frame,
                rule + 2,
                width,
                &[
                    (
                        "y".to_owned(),
                        rust_i18n::t!("tui.key.quit.label").into_owned(),
                    ),
                    cancel(),
                ],
            )?;
            Ok(None)
        }
        _ => {
            line(frame, rule + 1, width, status, None, false)?;
            key_bar(frame, rule + 2, width, &list_bar(width))?;
            Ok(None)
        }
    }
}

fn render_page(
    frame: &mut Vec<u8>,
    width: u16,
    height: u16,
    title: &str,
    lines: &[String],
    offset: usize,
) -> anyhow::Result<()> {
    line(frame, 0, width, title, Some(Color::Cyan), true)?;
    let available = height.saturating_sub(4) as usize;
    for (row, text) in lines.iter().skip(offset).take(available).enumerate() {
        line(frame, 2 + row as u16, width, text, None, false)?;
    }
    let mut keys = vec![
        ("↑↓", rust_i18n::t!("tui.bar.scroll")),
        ("Esc", rust_i18n::t!("tui.bar.back")),
    ];
    if offset + available < lines.len() {
        keys.push(("…", rust_i18n::t!("tui.bar.more_below")));
    }
    key_bar(frame, height.saturating_sub(1), width, &keys)?;
    Ok(())
}

/// The language chooser: the three languages, each named in itself. The first
/// time it is shown no language has been chosen, so its words are in all three.
fn render_languages(
    frame: &mut Vec<u8>,
    width: u16,
    height: u16,
    selected: usize,
    first: bool,
) -> std::io::Result<()> {
    // Each text in every language, or in the TUI's once it has one.
    let said = |key: &str| -> String {
        if first {
            Language::ALL
                .iter()
                .map(|language| rust_i18n::t!(key, locale = language.id()).into_owned())
                .collect::<Vec<_>>()
                .join(" · ")
        } else {
            rust_i18n::t!(key).into_owned()
        }
    };
    line(
        frame,
        0,
        width,
        &format!("zDesk {VERSION}"),
        Some(Color::Cyan),
        true,
    )?;
    line(
        frame,
        2,
        width,
        &said("tui.language.question"),
        Some(Color::Yellow),
        true,
    )?;
    for (index, language) in Language::ALL.iter().enumerate() {
        let chosen = index == selected;
        let marker = if chosen { '›' } else { ' ' };
        line(
            frame,
            4 + index as u16,
            width,
            &format!("{marker} {}", language.label()),
            chosen.then_some(Color::Yellow),
            chosen,
        )?;
    }
    let row = 5 + Language::ALL.len() as u16;
    let note = if first {
        said("tui.language.later")
    } else {
        rust_i18n::t!("tui.language.next_start").into_owned()
    };
    line(frame, row, width, &note, Some(Color::DarkGrey), false)?;
    let escape = if first {
        said("tui.language.keep_english")
    } else {
        rust_i18n::t!("tui.bar.cancel").into_owned()
    };
    // Narrow enough for the words of all three, one key to a row.
    let keys = [
        ("↑↓", said("tui.bar.select")),
        ("Enter", said("tui.bar.choose")),
        ("Esc", escape),
    ];
    if first {
        let bottom = height.saturating_sub(keys.len() as u16);
        for (index, key) in keys.iter().enumerate() {
            key_bar(
                frame,
                bottom + index as u16,
                width,
                std::slice::from_ref(key),
            )?;
        }
        Ok(())
    } else {
        key_bar(frame, height.saturating_sub(1), width, &keys)
    }
}

/// The columns inside a panel's borders on a screen `width` wide.
fn panel_inner(width: u16) -> usize {
    (width as usize).saturating_sub(4)
}

/// A box from row `top`, its title in the top border and `rows` inside, each
/// cut to fit. Too narrow for the border, the rows alone.
fn panel(
    frame: &mut Vec<u8>,
    top: u16,
    width: u16,
    title: &str,
    rows: &[Vec<Run>],
) -> std::io::Result<()> {
    let inner = panel_inner(width);
    let border = 4 + columns(title);
    let bordered = inner > 0 && border < width as usize;
    if bordered {
        let top_border = format!("┌ {title} {}┐", "─".repeat(width as usize - border));
        line(frame, top, width, &top_border, Some(Color::DarkGrey), false)?;
    }
    for (index, row) in rows.iter().enumerate() {
        let at = top + 1 + index as u16;
        let runs: Vec<_> = row
            .iter()
            .map(|(text, color, bold)| (text.as_str(), *color, *bold))
            .collect();
        if !bordered {
            spans(frame, at, width, &runs)?;
            continue;
        }
        let mut left = inner;
        let mut cut = Vec::new();
        for (text, color, bold) in runs {
            let clipped = clip(text, left);
            left -= columns(clipped);
            cut.push((clipped, color, bold));
        }
        let padding = " ".repeat(left);
        let mut boxed = vec![("│ ", Some(Color::DarkGrey), false)];
        boxed.extend(cut.iter().map(|(text, color, bold)| (*text, *color, *bold)));
        boxed.push((&padding, None, false));
        boxed.push((" │", Some(Color::DarkGrey), false));
        spans(frame, at, width, &boxed)?;
    }
    if bordered {
        let bottom = format!("└{}┘", "─".repeat(width as usize - 2));
        line(
            frame,
            top + 1 + rows.len() as u16,
            width,
            &bottom,
            Some(Color::DarkGrey),
            false,
        )?;
    }
    Ok(())
}

/// Keys and what they do, the key bold and its word dim. A pair that would not
/// fit whole is left off rather than cut through.
pub(super) fn key_bar(
    frame: &mut Vec<u8>,
    row: u16,
    width: u16,
    keys: &[(impl AsRef<str>, impl AsRef<str>)],
) -> std::io::Result<()> {
    let mut parts = Vec::new();
    let mut used = 0;
    for (key, label) in keys {
        let (key, label) = (key.as_ref(), label.as_ref());
        let gap = if parts.is_empty() { "" } else { "  " };
        let length = columns(gap) + columns(key) + 1 + columns(label);
        if used + length > width as usize {
            break;
        }
        used += length;
        parts.push((gap, key, label));
    }
    let words: Vec<_> = parts
        .iter()
        .map(|(_, _, label)| format!(" {label}"))
        .collect();
    let mut runs = Vec::new();
    for ((gap, key, _), word) in parts.iter().zip(&words) {
        runs.push((*gap, None, false));
        runs.push((*key, None, true));
        runs.push((word.as_str(), Some(Color::DarkGrey), false));
    }
    spans(frame, row, width, &runs)
}

/// Everything known about one instance, as the specs page's lines: its own state
/// and paths, then what its config says each target will do.
///
/// Read from the file when the page is opened rather than from the child process,
/// because there is nothing to ask a child — the gateway parses this config at
/// launch and keeps no channel back. So for a running instance this is the config
/// it *would* start on, which is exactly what somebody who has just edited it
/// wants to check, and the same reason the configure screens say to restart.
fn describe_instance(instance: &InstanceInfo, port: u16) -> Vec<String> {
    let mut lines = vec![
        spec("tui.specs.state", &instance.status.shown()),
        spec("tui.specs.url", &instance_url(&instance.name, port)),
        spec(
            "tui.specs.config",
            &instance.config_path().display().to_string(),
        ),
        spec("tui.specs.log", &instance.log_path().display().to_string()),
    ];
    if let Some(detail) = &instance.detail {
        lines.push(spec("tui.specs.detail", detail));
    }

    let file = match super::Instance::new(&instance.dir).load() {
        Ok(file) => file,
        Err(error) => {
            lines.push(String::new());
            lines.push(
                rust_i18n::t!("tui.specs.will_not_start", error = format!("{error:#}"))
                    .into_owned(),
            );
            return lines;
        }
    };
    let branding = file
        .branding
        .as_ref()
        .and_then(|branding| branding.text.as_deref())
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .unwrap_or(DEFAULT_BRANDING);
    lines.push(spec("tui.specs.shown_as", branding));
    lines.push(spec("tui.specs.targets", &file.targets.len().to_string()));

    if file.targets.is_empty() {
        lines.push(String::new());
        lines.push(rust_i18n::t!("tui.specs.no_targets").into_owned());
    }
    for target in &file.targets {
        lines.push(String::new());
        lines.push(rust_i18n::t!("tui.specs.target", name = target.name).into_owned());
        lines.extend(target_specs(target));
    }
    lines
}

/// One `[[targets]]` profile as sentences: what this target will do, not which
/// keys were written. Credentials are reported as present, never printed — this
/// page is on somebody's screen, and the passwords are the reason the instance
/// directory is `0700`.
fn target_specs(target: &TargetConfig) -> Vec<String> {
    let mut lines = Vec::new();
    let protocol = match target.subtype {
        None => target.protocol.name().to_owned(),
        Some(subtype) => format!("{} {}", target.protocol.name(), subtype.name()),
    };
    lines.push(spec("tui.specs.protocol", &protocol));
    lines.push(spec(
        "tui.specs.address",
        &crate::engine::host_port(&target.host, target.port),
    ));

    let mut credentials = Vec::new();
    if !target.username.is_empty() {
        credentials.push(rust_i18n::t!("tui.specs.user", name = target.username).into_owned());
    }
    if let Some(domain) = target.domain.as_deref().filter(|domain| !domain.is_empty()) {
        credentials.push(rust_i18n::t!("tui.specs.domain", name = domain).into_owned());
    }
    if let Some(name) = &target.password_ref {
        credentials.push(rust_i18n::t!("tui.specs.account_password", name = name).into_owned());
    }
    if let Some(name) = &target.vnc_password_ref {
        credentials.push(rust_i18n::t!("tui.specs.vnc_password", name = name).into_owned());
    }
    if credentials.is_empty() {
        credentials.push(rust_i18n::t!("tui.specs.no_credentials").into_owned());
    }
    lines.push(spec("tui.specs.sign_in", &listed(&credentials)));

    lines.push(spec("tui.specs.size", &describe_size(target)));
    lines.push(spec("tui.specs.picker", &describe_offers(target)));

    if target.protocol == Protocol::Rdp {
        lines.push(spec("tui.specs.security", &rust_i18n::t!("tui.specs.nla")));
        lines.push(spec(
            "tui.specs.graphics",
            &if target.egfx() {
                rust_i18n::t!("tui.specs.egfx")
            } else {
                rust_i18n::t!("tui.specs.bitmap")
            },
        ));
    }

    // Beside the clipboard rather than inside the block above: sound is the
    // protocol's own question, and it is VNC that answers it today.
    lines.push(spec("tui.specs.audio", &describe_audio(target)));
    // The plan's own words, which the page's session card shares, in English.
    lines.push(spec("tui.specs.render", &target.render_summary()));
    lines
}

/// The size a session on this target has: the one it keeps, and the window where
/// the picker offers following it.
fn describe_size(target: &TargetConfig) -> String {
    if !target.sized() {
        return rust_i18n::t!("tui.size.remote").into_owned();
    }
    let (w, h) = DEFAULT_SIZE;
    match (target.size, target.offers().resize) {
        (Some((w, h)), true) => rust_i18n::t!("tui.size.fixed_or_window", w = w, h = h),
        (Some((w, h)), false) => rust_i18n::t!("tui.size.fixed", w = w, h = h),
        (None, true) => rust_i18n::t!("tui.size.window", w = w, h = h),
        (None, false) => rust_i18n::t!("tui.size.default", w = w, h = h),
    }
    .into_owned()
}

/// What whoever starts a session on this target chooses at the picker, which is
/// its type's to offer and not a key of the file.
pub(super) fn describe_offers(target: &TargetConfig) -> String {
    let choices = offered(target);
    if choices.is_empty() {
        rust_i18n::t!("tui.specs.offers_nothing").into_owned()
    } else {
        rust_i18n::t!("tui.specs.offers", choices = listed(&choices)).into_owned()
    }
}

/// The choices [`describe_offers`] names, each in the TUI's language.
pub(super) fn offered(target: &TargetConfig) -> Vec<String> {
    let offers = target.offers();
    let mut choices = Vec::new();
    if offers.resize {
        choices.push(rust_i18n::t!("tui.offer.resize").into_owned());
    }
    if offers.audio {
        choices.push(rust_i18n::t!("tui.offer.sound").into_owned());
    }
    if offers.camera {
        choices.push(rust_i18n::t!("tui.offer.camera").into_owned());
    }
    if offers.microphone {
        choices.push(rust_i18n::t!("tui.offer.microphone").into_owned());
    }
    // One passed in every session is no choice, and the render line names it;
    // one passed where no other is named, wlshare's video, is part of the choice.
    let chosen = offers.passthrough.len() > 1;
    for passthrough in offers
        .passthrough
        .iter()
        .filter(|passthrough| chosen || passthrough.chosen())
    {
        choices.push(
            rust_i18n::t!("tui.offer.passed", stream = stream_name(*passthrough)).into_owned(),
        );
    }
    if offers.placement {
        choices.push(rust_i18n::t!("tui.offer.placement").into_owned());
    }
    if offers.pipeline {
        choices.push(rust_i18n::t!("tui.offer.pipeline").into_owned());
    }
    choices
}

/// What a passed picture is, as [`crate::config::Passthrough::stream`] says it
/// in English, in the TUI's language.
fn stream_name(passthrough: crate::config::Passthrough) -> String {
    use crate::config::Passthrough;
    let key = match passthrough {
        Passthrough::RdpGraphics => "tui.stream.rdp_graphics",
        Passthrough::AppleMedia => "tui.stream.apple_media",
        Passthrough::AppleH264 => "tui.stream.apple_h264",
        Passthrough::AppleAdaptive => "tui.stream.apple_adaptive",
        Passthrough::WlshareVideo => "tui.stream.wlshare_video",
        Passthrough::Wlshare444 => "tui.stream.wlshare_444",
        Passthrough::WlshareTilesMotion => "tui.stream.wlshare_tiles_motion",
        Passthrough::WlshareTilesLossless => "tui.stream.wlshare_tiles_lossless",
    };
    rust_i18n::t!(key).into_owned()
}

/// `items` as a list in a sentence, in the TUI's language: commas in English,
/// the enumeration comma in Chinese.
pub(super) fn listed(items: &[impl AsRef<str>]) -> String {
    let separator = rust_i18n::t!("tui.list_separator");
    items
        .iter()
        .map(AsRef::as_ref)
        .collect::<Vec<_>>()
        .join(&separator)
}

/// A target's audio as it will sound on the wire, in a session that takes it as
/// Opus. Kilobits because a person reads them, and the codec named the way
/// `ServerMsg::AudioFormat` names it. Lossless is the picker's other format and
/// has no key to describe.
fn describe_audio(target: &TargetConfig) -> String {
    if target.media_stream() {
        return rust_i18n::t!("tui.audio.aac_eld").into_owned();
    }
    if !target.offers().audio {
        return rust_i18n::t!("tui.audio.none").into_owned();
    }
    rust_i18n::t!(
        "tui.audio.opus",
        ceiling = crate::config::AUDIO_BITRATE_KBPS,
        floor = sound_opus::walk::BITRATE_FLOOR / 1000
    )
    .into_owned()
}

/// One `label   value` row of a specs page, indented under its heading; `label`
/// is the key of its text.
fn spec(label: &str, value: &str) -> String {
    format!("  {} {value}", pad(&rust_i18n::t!(label), 10))
}

pub(super) fn line(
    stdout: &mut impl Write,
    row: u16,
    width: u16,
    text: &str,
    color: Option<Color>,
    bold: bool,
) -> std::io::Result<()> {
    spans(stdout, row, width, &[(text, color, bold)])
}

/// One row of runs, each in its own colour and weight, clipped to `width` as a
/// whole.
pub(super) fn spans(
    stdout: &mut impl Write,
    row: u16,
    width: u16,
    runs: &[(&str, Option<Color>, bool)],
) -> std::io::Result<()> {
    queue!(stdout, MoveTo(0, row))?;
    let mut left = width as usize;
    for (text, color, bold) in runs {
        let clipped = clip(text, left);
        left -= columns(clipped);
        if let Some(color) = color {
            queue!(stdout, SetForegroundColor(*color))?;
        }
        if *bold {
            queue!(stdout, SetAttribute(Attribute::Bold))?;
        }
        queue!(
            stdout,
            Print(clipped),
            SetAttribute(Attribute::Reset),
            ResetColor
        )?;
    }
    Ok(())
}

/// The columns `text` takes on a terminal: a Chinese character takes two.
pub(super) fn columns(text: &str) -> usize {
    unicode_width::UnicodeWidthStr::width(text)
}

/// The longest start of `text` that fits in `room` columns. A wide character
/// that would straddle the edge is left off whole.
///
/// What it returns takes at most `room` as [`columns`] measures it, which the
/// callers subtract from what they have left. Adding up each character's width
/// is not that measure: an emoji presentation sequence (`☺️`, U+263A U+FE0F)
/// takes two columns where its characters add up to one, so the cut found that
/// way backs off a character while the whole still takes too many.
pub(super) fn clip(text: &str, room: usize) -> &str {
    let mut used = 0;
    let mut end = text.len();
    for (at, character) in text.char_indices() {
        let wide = unicode_width::UnicodeWidthChar::width(character).unwrap_or(0);
        if used + wide > room {
            end = at;
            break;
        }
        used += wide;
    }
    let mut cut = &text[..end];
    while columns(cut) > room {
        let last = cut.char_indices().next_back().map_or(0, |(at, _)| at);
        cut = &cut[..last];
    }
    cut
}

/// `text` followed by the spaces that make it `room` columns wide, as
/// `{:<room}` pads by characters.
pub(super) fn pad(text: &str, room: usize) -> String {
    let mut padded = text.to_owned();
    padded.push_str(&" ".repeat(room.saturating_sub(columns(text))));
    padded
}

/// Stable state shown by both the TUI and the master landing page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstanceStatus {
    Stopped,
    Starting,
    Running,
    /// The gateway ended cleanly without this manager asking: exit code 0, or a
    /// SIGINT/SIGTERM/SIGHUP from outside. Nothing about it failed.
    Exited,
    /// The gateway could not start, exited with a non-zero code, or died on a
    /// crash signal.
    Failed,
}

impl InstanceStatus {
    /// The state as the TUI says it, in its language.
    fn shown(self) -> String {
        rust_i18n::t!(self.word()).into_owned()
    }

    /// The state as a page the control plane serves says it, in `language`.
    fn shown_in(self, language: Language) -> String {
        rust_i18n::t!(self.word(), locale = language.id()).into_owned()
    }

    /// The state's colour in the list, on the selected row as well, so none of
    /// them is the selection's yellow.
    fn color(self) -> Color {
        match self {
            Self::Stopped => Color::DarkGrey,
            Self::Starting => Color::Cyan,
            Self::Running => Color::Green,
            Self::Exited => Color::Magenta,
            Self::Failed => Color::Red,
        }
    }

    /// The state's key in the TUI's table.
    fn word(self) -> &'static str {
        match self {
            Self::Stopped => "tui.state.stopped",
            Self::Starting => "tui.state.starting",
            Self::Running => "tui.state.running",
            Self::Exited => "tui.state.exited",
            Self::Failed => "tui.state.failed",
        }
    }

    /// The state as the landing page is told it, a word of its wire.
    fn label(self) -> &'static str {
        match self {
            Self::Stopped => "stopped",
            Self::Starting => "starting",
            Self::Running => "running",
            Self::Exited => "exited",
            Self::Failed => "failed",
        }
    }
}

/// One row of the manager's public state, with no launch token or endpoint.
#[derive(Clone, Debug)]
pub struct InstanceInfo {
    pub name: String,
    pub status: InstanceStatus,
    /// The instance directory, which is where every path this instance has comes
    /// from — see [`super::Instance`] for the ones the gateway itself uses.
    pub dir: PathBuf,
    pub detail: Option<String>,
    /// Whether the worker's strict check refuses its `zdesk.toml`, as of the last
    /// scan or change made through the TUI.
    pub invalid: bool,
}

impl InstanceInfo {
    /// Whether the list says `invalid`: a refused config on an instance not
    /// running, since a running one runs the config it started with.
    fn refused(&self) -> bool {
        self.invalid
            && !matches!(
                self.status,
                InstanceStatus::Running | InstanceStatus::Starting
            )
    }

    /// The one file a user edits.
    pub fn config_path(&self) -> PathBuf {
        super::Instance::new(&self.dir).config_path()
    }

    /// Where a gateway that ended said why.
    pub fn log_path(&self) -> PathBuf {
        self.dir.join("gateway.log")
    }
}

enum InstanceState {
    Stopped,
    Starting,
    /// Boxed because a Windows child process carries its handles and job state
    /// inline, which makes this variant many times the size of the others.
    Running(Box<RunningGateway>),
    /// A clean exit this manager did not request; the string says how it ended.
    Exited(String),
    Failed(String),
}

struct ManagedInstance {
    name: String,
    dir: PathBuf,
    state: InstanceState,
    invalid: bool,
}

struct RunningGateway {
    child: Child,
    endpoint: String,
    token: String,
}

/// Owns every instance subprocess. Dropping the process closes every child's
/// liveness pipe; [`Self::shutdown`] is the polite path on top of that guarantee.
pub struct Supervisor {
    /// The lock that makes this the one control plane on `root`; see [`own`].
    _owner: std::fs::File,
    root: PathBuf,
    binary: PathBuf,
    instances: Vec<ManagedInstance>,
    routes: RouteTable,
    /// The instances listed first, from [`Settings::order`].
    order: Vec<String>,
    /// The settings file's text as the TUI last read or wrote it, `None` for no
    /// file: what a move checks the file against before replacing it.
    settings_seen: Option<String>,
    /// The language the settings name, `None` until one is chosen.
    language: Option<Language>,
}

impl Supervisor {
    pub async fn open(root: PathBuf, binary: PathBuf) -> anyhow::Result<Self> {
        create_private_dir(&root)?;
        let owner = own(&root)?;
        let mut manager = Self {
            _owner: owner,
            root,
            binary,
            instances: Vec::new(),
            routes: RouteTable::default(),
            order: Vec::new(),
            settings_seen: None,
            language: None,
        };
        manager.rescan().await?;
        Ok(manager)
    }

    pub fn routes(&self) -> RouteTable {
        self.routes.clone()
    }

    pub fn instances(&self) -> Vec<InstanceInfo> {
        self.instances
            .iter()
            .map(|instance| {
                let (status, detail) = match &instance.state {
                    InstanceState::Stopped => (InstanceStatus::Stopped, None),
                    InstanceState::Starting => (InstanceStatus::Starting, None),
                    InstanceState::Running(_) => (InstanceStatus::Running, None),
                    InstanceState::Exited(how) => (InstanceStatus::Exited, Some(how.clone())),
                    InstanceState::Failed(error) => (InstanceStatus::Failed, Some(error.clone())),
                };
                InstanceInfo {
                    name: instance.name.clone(),
                    status,
                    dir: instance.dir.clone(),
                    detail,
                    invalid: instance.invalid,
                }
            })
            .collect()
    }

    pub async fn rescan(&mut self) -> anyhow::Result<()> {
        let mut names = BTreeSet::new();
        for entry in std::fs::read_dir(&self.root)
            .with_context(|| format!("cannot list {}", self.root.display()))?
        {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                continue;
            }
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if valid_instance_name(&name).is_ok() {
                names.insert(name);
            }
        }

        let mut previous: BTreeMap<_, _> = std::mem::take(&mut self.instances)
            .into_iter()
            .map(|instance| (instance.name.clone(), instance))
            .collect();
        for name in names {
            if let Some(mut instance) = previous.remove(&name) {
                instance.invalid = refused(&instance.dir);
                self.instances.push(instance);
            } else {
                let dir = self.root.join(&name);
                // A directory made or copied in by hand keeps whatever access it came
                // with until it is made private here, the files already in it included.
                transport::make_private(&dir)?;
                bootstrap_config(&dir)?;
                self.instances.push(ManagedInstance {
                    name,
                    invalid: refused(&dir),
                    dir,
                    state: InstanceState::Stopped,
                });
            }
        }
        // A running process stays manageable even if its directory was renamed or
        // removed behind the TUI. Stopped vanished entries simply leave the list.
        self.instances
            .extend(previous.into_values().filter(|instance| {
                matches!(
                    instance.state,
                    InstanceState::Running(_) | InstanceState::Starting
                )
            }));
        self.arrange().await;
        Ok(())
    }

    /// Check `name`'s config again, after the TUI changed or edited it.
    pub fn recheck(&mut self, name: &str) {
        if let Some(instance) = self
            .instances
            .iter_mut()
            .find(|instance| instance.name == name)
        {
            instance.invalid = refused(&instance.dir);
        }
    }

    /// Read the settings file again and list the instances by its order. Settings
    /// that cannot be read leave the order as it was, and are the error.
    pub async fn reload_settings(&mut self) -> anyhow::Result<()> {
        let (settings, text) = Settings::load(&self.root)?;
        self.order = settings.order;
        self.settings_seen = text;
        self.language = settings.language;
        self.routes
            .language
            .set(settings.language.unwrap_or_default());
        self.arrange().await;
        Ok(())
    }

    /// The language the settings name, `None` until one has been chosen.
    pub fn language(&self) -> Option<Language> {
        self.language
    }

    /// Make `language` the TUI's and its pages', and keep it in the settings
    /// file. A worker is handed it at its next start; one running keeps the
    /// language it started with. The pages the control plane serves itself
    /// change at once, and so does this run when the file cannot be written,
    /// which is then the error.
    pub fn set_language(&mut self, language: Language) -> anyhow::Result<()> {
        self.language = Some(language);
        self.routes.language.set(language);
        self.settings_seen = Some(Settings::store_language(
            &self.root,
            language,
            self.settings_seen.as_deref(),
        )?);
        Ok(())
    }

    /// Move `name` one place up the list, or down, and keep the whole list's
    /// order in the settings file. An instance already at that end stays, and
    /// says so by returning false.
    pub async fn move_instance(&mut self, name: &str, up: bool) -> anyhow::Result<bool> {
        let from = self.index(name)?;
        let to = if up {
            from.checked_sub(1)
        } else {
            Some(from + 1).filter(|to| *to < self.instances.len())
        };
        let Some(to) = to else { return Ok(false) };
        // The file's order with every listed instance added after it, so a name
        // with no instance just now (a share not mounted) keeps its place; the
        // list is this order without such names, so swapping the two in it
        // swaps them on screen.
        let mut order = self.order.clone();
        for instance in &self.instances {
            if !order.contains(&instance.name) {
                order.push(instance.name.clone());
            }
        }
        let place = |name: &str| order.iter().position(|named| named == name);
        let (Some(a), Some(b)) = (place(name), place(&self.instances[to].name)) else {
            unreachable!("every listed instance was just added to the order");
        };
        order.swap(a, b);
        self.settings_seen = Some(Settings::store_order(
            &self.root,
            &order,
            self.settings_seen.as_deref(),
        )?);
        self.order = order;
        self.arrange().await;
        Ok(true)
    }

    /// Where an instance is listed, if it is.
    pub fn position(&self, name: &str) -> Option<usize> {
        self.instances
            .iter()
            .position(|instance| instance.name == name)
    }

    /// Sort the instances: those [`Self::order`] names first, in its order, then
    /// the rest by name.
    async fn arrange(&mut self) {
        let order = &self.order;
        self.instances.sort_by_cached_key(|instance| {
            let rank = order
                .iter()
                .position(|name| *name == instance.name)
                .unwrap_or(usize::MAX);
            (rank, instance.name.clone())
        });
        self.publish().await;
    }

    pub async fn create(&mut self, name: &str) -> anyhow::Result<usize> {
        valid_instance_name(name)?;
        let dir = self.root.join(name);
        std::fs::create_dir(&dir).with_context(|| cannot("tui.cannot_create", &dir))?;
        transport::make_private(&dir)?;
        if let Err(error) = bootstrap_config(&dir) {
            let _ = std::fs::remove_dir(&dir);
            return Err(error);
        }
        self.rescan().await?;
        self.position(name)
            .with_context(|| rust_i18n::t!("tui.create.not_listed").into_owned())
    }

    /// Rename the stopped instance `from` to `to`: its directory, and its name
    /// in the order the settings file keeps, where it keeps its place. An error
    /// with `from` still listed changed nothing; one with `to` listed is the
    /// order, which could not be kept after the directory was renamed.
    pub async fn rename(&mut self, from: &str, to: &str) -> anyhow::Result<()> {
        valid_instance_name(to)?;
        let index = self.index(from)?;
        anyhow::ensure!(
            from != to,
            "{}",
            rust_i18n::t!("tui.rename.same", name = to)
        );
        // Listed with no directory is a running instance whose directory went
        // behind the TUI's back; a name the order alone keeps is free.
        anyhow::ensure!(
            self.position(to).is_none(),
            "{}",
            rust_i18n::t!("tui.rename.taken", name = to)
        );
        let (dir, changes) = self.idle_dir(index).await?;
        let renamed = self.root.join(to);
        // Asked first, since a rename on Unix replaces an empty directory.
        anyhow::ensure!(
            std::fs::symlink_metadata(&renamed).is_err(),
            "{}",
            cannot("tui.rename.exists", &renamed)
        );
        std::fs::rename(&dir, &renamed).with_context(|| {
            rust_i18n::t!(
                "tui.rename.cannot",
                from = dir.display(),
                to = renamed.display()
            )
            .into_owned()
        })?;
        drop(changes);
        self.instances[index].name = to.to_owned();
        self.instances[index].dir = renamed;
        // A name with no instance just now gives way to the instance that takes it.
        let order = self
            .order
            .iter()
            .filter(|named| *named != to)
            .map(|named| {
                if named == from {
                    to.to_owned()
                } else {
                    named.clone()
                }
            })
            .collect();
        let kept = self.keep_order(order).with_context(|| {
            rust_i18n::t!("tui.rename.order_lost", from = from, to = to).into_owned()
        });
        self.arrange().await;
        kept
    }

    /// Delete the stopped instance `name`: its directory, with everything in it,
    /// and its name in the order the settings file keeps. An error with `name`
    /// still listed left the directory, though perhaps not everything in it; one
    /// without is the order, which could not be kept after the delete.
    pub async fn delete(&mut self, name: &str) -> anyhow::Result<()> {
        let index = self.index(name)?;
        let (dir, changes) = self.idle_dir(index).await?;
        let removed = std::fs::remove_dir_all(&dir);
        drop(changes);
        if let Err(error) = removed {
            // What is left may no longer hold a config.
            self.instances[index].invalid = refused(&dir);
            return Err(error).with_context(|| cannot("tui.cannot_delete", &dir));
        }
        self.instances.remove(index);
        let order = self
            .order
            .iter()
            .filter(|named| *named != name)
            .cloned()
            .collect();
        let kept = self
            .keep_order(order)
            .with_context(|| rust_i18n::t!("tui.delete.order_lost", name = name).into_owned());
        self.arrange().await;
        kept
    }

    /// The directory of instance `index`, once nothing serves it: neither this
    /// control plane nor another, nor a worker started by hand. With it the lock
    /// that keeps it so, to hold until the directory is renamed or deleted.
    async fn idle_dir(&self, index: usize) -> anyhow::Result<(PathBuf, super::Changes)> {
        let instance = &self.instances[index];
        anyhow::ensure!(
            matches!(
                instance.state,
                InstanceState::Stopped | InstanceState::Exited(_) | InstanceState::Failed(_)
            ),
            "{}",
            rust_i18n::t!(
                "tui.busy",
                name = instance.name,
                state = InstanceStatus::Running.shown()
            )
        );
        let changes = super::Instance::new(&instance.dir).unserved().await?;
        Ok((instance.dir.clone(), changes))
    }

    /// Make `order` the list's order, and the settings file's too when it is not
    /// the order already.
    fn keep_order(&mut self, order: Vec<String>) -> anyhow::Result<()> {
        if order != self.order {
            self.settings_seen = Some(Settings::store_order(
                &self.root,
                &order,
                self.settings_seen.as_deref(),
            )?);
            self.order = order;
        }
        Ok(())
    }

    /// Start an instance, handing its worker `key` — the one that opens its
    /// config's `[passwords]`, or `None` for a config that names none.
    pub async fn start(&mut self, name: &str, key: Option<&Key>) -> anyhow::Result<()> {
        let index = self.index(name)?;
        if matches!(
            self.instances[index].state,
            InstanceState::Running(_) | InstanceState::Starting
        ) {
            return Ok(());
        }
        let dir = self.instances[index].dir.clone();
        let instance = super::Instance::new(&dir);
        validate_config(&instance.config_path()).with_context(|| {
            rust_i18n::t!("tui.invalid_config", name = format!("{name:?}")).into_owned()
        })?;
        // Asked here as well as by the worker, which holds the claim, so an
        // instance another control plane is serving says so instead of ending in a
        // handshake that never comes. A start that races past this one still meets
        // the worker's.
        drop(instance.claim().await?);
        self.instances[index].state = InstanceState::Starting;
        self.publish().await;

        let language = self.routes.language.get();
        match spawn_gateway(&self.binary, &dir, key, language).await {
            Ok(gateway) => {
                self.instances[index].state = InstanceState::Running(Box::new(gateway));
                self.publish().await;
                Ok(())
            }
            Err(error) => {
                // The state carries a rendering because the TUI prints it; the
                // caller gets the error itself, cause chain intact.
                self.instances[index].state = InstanceState::Failed(format!("{error:#}"));
                self.publish().await;
                Err(error)
            }
        }
    }

    pub async fn stop(&mut self, name: &str) -> anyhow::Result<()> {
        let index = self.index(name)?;
        let state = std::mem::replace(&mut self.instances[index].state, InstanceState::Stopped);
        if let InstanceState::Running(gateway) = state {
            stop_gateway(*gateway).await;
        }
        self.publish().await;
        Ok(())
    }

    pub async fn restart(&mut self, name: &str, key: Option<&Key>) -> anyhow::Result<()> {
        self.stop(name).await?;
        self.start(name, key).await
    }

    /// Notice gateways that ended without being asked. Returns a one-line
    /// account of the last one for the status line, or `None` when nothing
    /// changed.
    pub async fn poll_exits(&mut self) -> anyhow::Result<Option<String>> {
        let mut ended = None;
        for instance in &mut self.instances {
            let InstanceState::Running(gateway) = &mut instance.state else {
                continue;
            };
            if let Some(status) = gateway
                .child
                .try_wait()
                .context("cannot inspect gateway child")?
            {
                let exit = ExitKind::of(status);
                let detail = rust_i18n::t!(
                    "tui.exit.see_log",
                    exit = exit,
                    path = instance.dir.join("gateway.log").display()
                )
                .into_owned();
                ended = Some(
                    rust_i18n::t!("tui.instance_error", name = instance.name, error = exit)
                        .into_owned(),
                );
                instance.state = if exit.is_clean() {
                    InstanceState::Exited(detail)
                } else {
                    InstanceState::Failed(detail)
                };
            }
        }
        if ended.is_some() {
            self.publish().await;
        }
        Ok(ended)
    }

    pub async fn shutdown(&mut self) {
        for instance in &mut self.instances {
            let state = std::mem::replace(&mut instance.state, InstanceState::Stopped);
            if let InstanceState::Running(gateway) = state {
                stop_gateway(*gateway).await;
            }
        }
        self.publish().await;
    }

    fn index(&self, name: &str) -> anyhow::Result<usize> {
        self.position(name).with_context(|| {
            rust_i18n::t!("tui.unknown_instance", name = format!("{name:?}")).into_owned()
        })
    }

    async fn publish(&self) {
        let mut published = BTreeMap::new();
        for (rank, instance) in self.instances.iter().enumerate() {
            let (status, target) = match &instance.state {
                InstanceState::Stopped => (InstanceStatus::Stopped, None),
                InstanceState::Starting => (InstanceStatus::Starting, None),
                InstanceState::Exited(_) => (InstanceStatus::Exited, None),
                InstanceState::Failed(_) => (InstanceStatus::Failed, None),
                InstanceState::Running(gateway) => (
                    InstanceStatus::Running,
                    Some(RouteTarget {
                        endpoint: gateway.endpoint.clone(),
                        token: gateway.token.clone(),
                    }),
                ),
            };
            published.insert(
                instance.name.clone(),
                PublishedInstance {
                    rank,
                    status,
                    target,
                },
            );
        }
        *self.routes.inner.write().await = published;
    }
}

/// How a gateway this manager did not stop came to end.
///
/// The gateway exits 0 on SIGINT or SIGTERM after logging "shutdown signal
/// received", and on its stdin closing; a `pkill` aimed at some other zdesk
/// therefore shows up here as a clean exit, not a crash. Only a non-zero code
/// or a crash is a failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExitKind {
    /// Exit code 0.
    Clean,
    /// Exit code other than 0.
    Code(i32),
    /// Ended from outside on purpose: SIGINT, SIGTERM or SIGHUP on Unix, and on
    /// Windows the status of a process a Ctrl+C or Ctrl+Break ended.
    Stopped(Termination),
    /// Anything else that ended it: SIGSEGV, SIGABRT, SIGKILL and so on, or on
    /// Windows an exception status such as an access violation or a fail-fast.
    Crashed(Termination),
}

/// What ended a gateway that did not exit by itself: a signal number on Unix, an
/// `NTSTATUS` on Windows.
#[cfg(unix)]
type Termination = i32;
#[cfg(windows)]
type Termination = u32;

impl ExitKind {
    #[cfg(unix)]
    fn of(status: std::process::ExitStatus) -> Self {
        use std::os::unix::process::ExitStatusExt as _;
        match (status.code(), status.signal()) {
            (Some(0), _) => Self::Clean,
            (Some(code), _) => Self::Code(code),
            (None, Some(signal))
                if [libc::SIGINT, libc::SIGTERM, libc::SIGHUP].contains(&signal) =>
            {
                Self::Stopped(signal)
            }
            (None, Some(signal)) => Self::Crashed(signal),
            (None, None) => Self::Crashed(0),
        }
    }

    /// Windows has one number for all of it. An exit code with both severity bits
    /// set is an `NTSTATUS` error, which a process does not choose to exit with:
    /// the system ended it. A `TerminateProcess` from outside is not among them —
    /// it exits with whatever code its caller named — and reads as that code.
    #[cfg(windows)]
    fn of(status: std::process::ExitStatus) -> Self {
        match status.code().map(|code| code as u32) {
            Some(0) => Self::Clean,
            Some(status @ STATUS_CONTROL_C_EXIT) => Self::Stopped(status),
            Some(status) if status & 0xC000_0000 == 0xC000_0000 => Self::Crashed(status),
            Some(code) => Self::Code(code as i32),
            None => Self::Crashed(0),
        }
    }

    fn is_clean(self) -> bool {
        matches!(self, Self::Clean | Self::Stopped(_))
    }
}

#[cfg(unix)]
fn termination_name(signal: i32) -> String {
    let name = match signal {
        libc::SIGHUP => "SIGHUP",
        libc::SIGINT => "SIGINT",
        libc::SIGQUIT => "SIGQUIT",
        libc::SIGILL => "SIGILL",
        libc::SIGTRAP => "SIGTRAP",
        libc::SIGABRT => "SIGABRT",
        libc::SIGBUS => "SIGBUS",
        libc::SIGFPE => "SIGFPE",
        libc::SIGKILL => "SIGKILL",
        libc::SIGSEGV => "SIGSEGV",
        libc::SIGPIPE => "SIGPIPE",
        libc::SIGALRM => "SIGALRM",
        libc::SIGTERM => "SIGTERM",
        _ => return rust_i18n::t!("tui.exit.uncommon_signal").into_owned(),
    };
    name.to_owned()
}

#[cfg(windows)]
const STATUS_CONTROL_C_EXIT: u32 = 0xC000_013A;

#[cfg(windows)]
fn termination_name(status: u32) -> String {
    let name = match status {
        0xC000_0005 => "STATUS_ACCESS_VIOLATION",
        0xC000_0017 => "STATUS_NO_MEMORY",
        0xC000_001D => "STATUS_ILLEGAL_INSTRUCTION",
        0xC000_0094 => "STATUS_INTEGER_DIVIDE_BY_ZERO",
        0xC000_00FD => "STATUS_STACK_OVERFLOW",
        STATUS_CONTROL_C_EXIT => "STATUS_CONTROL_C_EXIT",
        0xC000_0374 => "STATUS_HEAP_CORRUPTION",
        // What a Rust panic under `panic = "abort"` ends in: `abort` is a fail-fast.
        0xC000_0409 => {
            return rust_i18n::t!("tui.exit.fail_fast", name = "STATUS_STACK_BUFFER_OVERRUN")
                .into_owned();
        }
        _ => return rust_i18n::t!("tui.exit.uncommon_status").into_owned(),
    };
    name.to_owned()
}

impl std::fmt::Display for ExitKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = match *self {
            #[cfg(unix)]
            Self::Clean => rust_i18n::t!("tui.exit.clean_unix"),
            // A worker has a console of its own on Windows, so no Ctrl+C typed
            // anywhere reaches it: there is no outside hand to name.
            #[cfg(windows)]
            Self::Clean => rust_i18n::t!("tui.exit.clean"),
            Self::Code(code) => rust_i18n::t!("tui.exit.code", code = code),
            #[cfg(unix)]
            Self::Stopped(signal) => rust_i18n::t!(
                "tui.exit.stopped_signal",
                signal = signal,
                name = termination_name(signal)
            ),
            #[cfg(windows)]
            Self::Stopped(status) => rust_i18n::t!(
                "tui.exit.stopped_status",
                status = format!("{status:#010X}"),
                name = termination_name(status)
            ),
            #[cfg(unix)]
            Self::Crashed(signal) => rust_i18n::t!(
                "tui.exit.crashed_signal",
                signal = signal,
                name = termination_name(signal)
            ),
            #[cfg(windows)]
            Self::Crashed(status) => rust_i18n::t!(
                "tui.exit.crashed_status",
                status = format!("{status:#010X}"),
                name = termination_name(status)
            ),
        };
        f.write_str(&text)
    }
}

/// The worker's command line: the instance it serves, and the language its
/// pages speak, the TUI's as it is when the worker starts.
fn worker_command(binary: &Path, dir: &Path, language: Language) -> Command {
    let mut command = Command::new(binary);
    command
        .arg("serve-worker")
        .arg("--instance-dir")
        .arg(dir)
        .arg("--language")
        .arg(language.id());
    command
}

async fn spawn_gateway(
    binary: &Path,
    dir: &Path,
    key: Option<&Key>,
    language: Language,
) -> anyhow::Result<RunningGateway> {
    let log_path = dir.join("gateway.log");
    let mut log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .with_context(|| cannot("tui.cannot_open_file", &log_path))?;
    writeln!(log, "\n--- gateway launch ---")?;
    let stderr = log.try_clone()?;
    let mut command = worker_command(binary, dir, language);
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::from(stderr))
        .kill_on_drop(true);
    // A console of its own, which nobody sees. Sharing this one would hand every
    // worker the Ctrl+C typed into an editor this TUI runs, and the close event of
    // the window — each a stop the TUI did not ask for. Closing the window still
    // stops them, by ending this process and so closing their stdin.
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);
    let mut child = command
        .spawn()
        .with_context(|| cannot("tui.gateway.cannot_start", dir))?;
    // The key line, first and only: see `super::read_key`. The pipe then stays open
    // for as long as this process wants the worker to live.
    let line = format!("{}\n", key.map(Key::to_line).unwrap_or_default());
    let stdin = child
        .stdin
        .as_mut()
        .context("gateway stdin was not piped")?;
    stdin
        .write_all(line.as_bytes())
        .await
        .with_context(|| rust_i18n::t!("tui.gateway.cannot_hand_key").into_owned())?;
    stdin
        .flush()
        .await
        .with_context(|| rust_i18n::t!("tui.gateway.cannot_hand_key").into_owned())?;
    let stdout = child
        .stdout
        .take()
        .context("gateway stdout was not piped")?;
    let mut stdout = tokio::io::BufReader::new(stdout);
    let mut line = String::new();
    let bytes = tokio::time::timeout(HANDSHAKE_TIMEOUT, stdout.read_line(&mut line))
        .await
        .with_context(|| {
            rust_i18n::t!(
                "tui.gateway.no_handshake",
                seconds = HANDSHAKE_TIMEOUT.as_secs()
            )
            .into_owned()
        })??;
    anyhow::ensure!(
        bytes != 0,
        "{}",
        cannot("tui.gateway.exited_early", &log_path)
    );
    let handshake: Handshake = serde_json::from_str(line.trim_end()).with_context(|| {
        rust_i18n::t!("tui.gateway.malformed", line = format!("{line:?}")).into_owned()
    })?;
    transport::check_endpoint(dir, &handshake.endpoint)?;
    anyhow::ensure!(
        !handshake.token.is_empty(),
        "{}",
        rust_i18n::t!("tui.gateway.empty_token")
    );
    Ok(RunningGateway {
        child,
        endpoint: handshake.endpoint,
        token: handshake.token,
    })
}

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

async fn stop_gateway(mut gateway: RunningGateway) {
    drop(gateway.child.stdin.take());
    if tokio::time::timeout(STOP_GRACE, gateway.child.wait())
        .await
        .is_err()
    {
        let _ = gateway.child.start_kill();
        let _ = gateway.child.wait().await;
    }
}

/// `tui.lock` in the instances directory `root`, locked for as long as this
/// control plane manages it. One control plane to a directory: a list another
/// one changes under it would rename or delete what its own list no longer
/// names, and create where the other renames.
fn own(root: &Path) -> anyhow::Result<std::fs::File> {
    let path = root.join("tui.lock");
    let file = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(&path)
        .with_context(|| cannot("tui.cannot_open_file", &path))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(std::fs::TryLockError::WouldBlock) => {
            anyhow::bail!("{}", cannot("tui.already_managed", root))
        }
        Err(std::fs::TryLockError::Error(error)) => {
            Err(error).with_context(|| cannot("tui.cannot_lock", &path))
        }
    }
}

fn valid_instance_name(name: &str) -> anyhow::Result<()> {
    anyhow::ensure!(!name.is_empty(), "{}", rust_i18n::t!("tui.name.empty"));
    anyhow::ensure!(name.len() <= 63, "{}", rust_i18n::t!("tui.name.too_long"));
    anyhow::ensure!(
        name.bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-'),
        "{}",
        rust_i18n::t!("tui.name.characters")
    );
    anyhow::ensure!(
        !name.starts_with('-') && !name.ends_with('-'),
        "{}",
        rust_i18n::t!("tui.name.hyphen")
    );
    Ok(())
}

fn create_private_dir(path: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(path).with_context(|| cannot("tui.cannot_create", path))?;
    transport::make_private(path)
}

fn bootstrap_config(dir: &Path) -> anyhow::Result<()> {
    bootstrap_file(&dir.join("zdesk.toml"), INSTANCE_TEMPLATE)
}

/// Create `path` holding `contents`, all at once, unless it exists.
fn bootstrap_file(path: &Path, contents: &str) -> anyhow::Result<()> {
    if path.exists() {
        return Ok(());
    }
    write_file(path, contents)
}

/// Replace `path` with `contents` all at once: written beside it and renamed
/// over it, so a reader never sees half of either. A file already there is
/// somebody's, so a link is followed to the file it names, which is the one
/// replaced, and the replacement keeps its permissions.
pub(super) fn write_file(path: &Path, contents: &str) -> anyhow::Result<()> {
    let (path, permissions) = match std::fs::canonicalize(path) {
        Ok(target) => {
            let permissions = std::fs::metadata(&target)
                .with_context(|| cannot("tui.cannot_read", &target))?
                .permissions();
            (target, Some(permissions))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => (path.to_owned(), None),
        Err(error) => {
            return Err(error).with_context(|| cannot("tui.cannot_resolve", path));
        }
    };
    let path = path.as_path();
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(format!(".{}.new", std::process::id()));
    let temporary = PathBuf::from(temporary);
    let result = (|| {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        // On Windows the file takes the directory's owner-only DACL by inheritance.
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o600);
        }
        let mut file = options
            .open(&temporary)
            .with_context(|| cannot("tui.cannot_create", &temporary))?;
        file.write_all(contents.as_bytes())?;
        file.sync_all()?;
        if let Some(permissions) = permissions {
            std::fs::set_permissions(&temporary, permissions)
                .with_context(|| cannot("tui.cannot_set_permissions", &temporary))?;
        }
        std::fs::rename(&temporary, path).with_context(|| cannot("tui.cannot_install", path))
    })();
    let _ = std::fs::remove_file(&temporary);
    result
}

#[derive(Clone, Default)]
pub struct RouteTable {
    inner: Arc<RwLock<BTreeMap<String, PublishedInstance>>>,
    /// The TUI's language, which the pages the control plane serves itself
    /// speak, and which a worker is started with.
    language: SharedLanguage,
}

/// A [`Language`] the TUI sets and the router's tasks read, as an index into
/// [`Language::ALL`].
#[derive(Clone, Default)]
struct SharedLanguage(Arc<std::sync::atomic::AtomicU8>);

impl SharedLanguage {
    fn get(&self) -> Language {
        let index = self.0.load(std::sync::atomic::Ordering::Relaxed);
        Language::ALL[usize::from(index)]
    }

    fn set(&self, language: Language) {
        let index = Language::ALL
            .iter()
            .position(|known| *known == language)
            .expect("every language is in ALL");
        self.0.store(
            u8::try_from(index).expect("three languages"),
            std::sync::atomic::Ordering::Relaxed,
        );
    }
}

#[derive(Clone)]
struct PublishedInstance {
    /// Where the TUI lists it, which the landing page lists it by too.
    rank: usize,
    status: InstanceStatus,
    target: Option<RouteTarget>,
}

#[derive(Clone)]
struct RouteTarget {
    endpoint: String,
    token: String,
}

/// The one loopback port shared by the landing page and every instance origin.
pub struct SharedPort {
    port: u16,
    tasks: Vec<tokio::task::JoinHandle<()>>,
}

impl SharedPort {
    /// Take both loopbacks at `port`, under `serve`'s binding policy.
    ///
    /// The port is the caller's and is never asked of the kernel: `zdesk.localhost`
    /// and every instance subdomain are typed into a browser, and a port the operator
    /// did not choose is one nobody can type. That is why there is no ephemeral path
    /// here even for tests — a test picks a concrete free port the way `serve`'s do,
    /// so the code under test is the code that ships.
    ///
    /// [`crate::server::bind_all`] is the same all-or-nothing it applies to
    /// `localhost:52380`, and for the same reason one level up: the browser picks the
    /// family, so a master left holding `[::1]:port` from an earlier run would keep
    /// answering and keep routing to *its* instance workers, and which one a page
    /// reached would be the resolver's choice.
    pub async fn bind(port: u16, routes: RouteTable, access: Access) -> anyhow::Result<Self> {
        anyhow::ensure!(
            port != 0,
            "the control plane needs a port a browser can be told"
        );
        let addrs = [
            SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), port),
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port),
        ];
        let mut tasks = Vec::new();
        for listener in crate::server::bind_all(&addrs, &format!("{MASTER_HOST}:{port}"))? {
            listener
                .set_nonblocking(true)
                .context("cannot make a control-plane listener non-blocking")?;
            let listener = tokio::net::TcpListener::from_std(listener)
                .context("cannot hand the control-plane listener to the runtime")?;
            let routes = routes.clone();
            let access = access.clone();
            tasks.push(tokio::spawn(async move {
                loop {
                    let Ok((stream, _peer)) = listener.accept().await else {
                        break;
                    };
                    let routes = routes.clone();
                    let access = access.clone();
                    tokio::spawn(async move {
                        let _ = route_connection(stream, routes, access, port).await;
                    });
                }
            }));
        }
        Ok(Self { port, tasks })
    }

    pub fn port(&self) -> u16 {
        self.port
    }
}

impl Drop for SharedPort {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

async fn route_connection(
    mut client: tokio::net::TcpStream,
    routes: RouteTable,
    access: Access,
    public_port: u16,
) -> anyhow::Result<()> {
    client.set_nodelay(true)?;
    let request = read_request_head(&mut client).await?;
    let Some(request) = request else {
        return Ok(());
    };
    let parsed = parse_request(&request)?;
    // What the master writes itself is in the TUI's language.
    let language = routes.language.get();
    let locale = language.id();

    // The master answers only the names it gives out, at its own port, as a
    // development server's allowed hosts do: a tunnel or forward that reaches the
    // port under any other host is refused before anything is read.
    let Some(host) = host_at(&parsed.host, public_port) else {
        write_response(
            &mut client,
            "403 Forbidden",
            "text/plain; charset=utf-8",
            format!(
                "{}\n",
                rust_i18n::t!("tui.served.blocked_host", locale = locale)
            ),
            &[],
        )
        .await?;
        return Ok(());
    };

    // A cookie set on a bare loopback name would be sent to every server on the
    // machine reached by that name, whatever its port: this master's login is
    // set only under its own name.
    if matches!(host.as_str(), "localhost" | "127.0.0.1" | "[::1]") {
        let location = format!("http://{MASTER_HOST}:{public_port}{}", parsed.target);
        write_response(
            &mut client,
            "307 Temporary Redirect",
            "text/plain; charset=utf-8",
            "",
            &[("Location", location.as_str())],
        )
        .await?;
        return Ok(());
    }
    let landing = host == MASTER_HOST;
    let instance = if landing {
        None
    } else {
        match host.strip_suffix(&format!(".{MASTER_HOST}")) {
            Some(name) if valid_instance_name(name).is_ok() => Some(name.to_owned()),
            Some(_) => {
                write_response(
                    &mut client,
                    "404 Not Found",
                    "text/plain; charset=utf-8",
                    format!(
                        "{}\n",
                        rust_i18n::t!("tui.served.unknown_instance", locale = locale)
                    ),
                    &[],
                )
                .await?;
                return Ok(());
            }
            None => {
                write_response(
                    &mut client,
                    "403 Forbidden",
                    "text/plain; charset=utf-8",
                    format!(
                        "{}\n",
                        rust_i18n::t!("tui.served.blocked_host", locale = locale)
                    ),
                    &[],
                )
                .await?;
                return Ok(());
            }
        }
    };

    let login = access.login_in(parsed.cookie.as_deref());
    let path = parsed.target.split('?').next().unwrap_or_default();

    // The PIN is entered on whichever origin the browser is at, and its login is
    // set for the landing origin's domain, so one entry reaches them all.
    if path == PIN_PATH {
        return log_in(
            client,
            &access,
            login.is_some(),
            &parsed,
            &request,
            language,
        )
        .await;
    }

    // The master answers the page's questions on the landing origin, and on an
    // instance origin until the browser is in: then they are its worker's.
    if landing || login.is_none() {
        match (parsed.method.as_str(), path) {
            ("GET", "/api/auth/status") => {
                let status = serde_json::json!({
                    "authenticated": login.is_some(),
                    "login": "pin",
                    "problem": pin_problem(&access.pin()),
                });
                return write_json(&mut client, "200 OK", &status, &[]).await;
            }
            ("GET", "/api/config") => {
                let config = serde_json::json!({
                    "branding": DEFAULT_BRANDING,
                    "logo": false,
                    "throughput": false,
                    "language": routes.language.get().id(),
                });
                return write_json(&mut client, "200 OK", &config, &[]).await;
            }
            _ => {}
        }
    }

    if login.is_none() {
        // The refusal states the version, as a worker's does, since it is the
        // same build's: a page takes a refusal without one for a gateway it
        // was not loaded from, and asks to be reloaded rather than logged in.
        if is_api(path) {
            let refusal = serde_json::json!({ "error": "not logged in" });
            let version = [("X-Zdesk-Version", env!("CARGO_PKG_VERSION"))];
            return write_json(&mut client, "401 Unauthorized", &refusal, &version).await;
        }
        // Any origin's page is the PIN form until the browser is in. On an
        // instance origin its reload is then the worker's page, at the same
        // address. A name with no instance is shown the form too, so the form
        // does not say which instances exist.
        return write_bundle(&mut client, &parsed, path).await;
    }

    let Some(name) = instance else {
        if parsed.method == "GET" && path == "/api/instances" {
            let mut snapshot: Vec<_> = routes.inner.read().await.clone().into_iter().collect();
            snapshot.sort_by_key(|(_, instance)| instance.rank);
            let instances: Vec<_> = snapshot
                .iter()
                .map(|(name, instance)| {
                    serde_json::json!({
                        "name": name,
                        "state": instance.status.label(),
                        "open": (instance.status == InstanceStatus::Running).then(|| instance_url(name, public_port)),
                    })
                })
                .collect();
            return write_json(
                &mut client,
                "200 OK",
                &serde_json::Value::from(instances),
                &[],
            )
            .await;
        }
        if is_api(path) {
            return write_json(
                &mut client,
                "404 Not Found",
                &serde_json::json!({ "error": "not found" }),
                &[],
            )
            .await;
        }
        return write_bundle(&mut client, &parsed, path).await;
    };

    let published = routes.inner.read().await.get(&name).cloned();
    let Some(published) = published else {
        write_response(
            &mut client,
            "404 Not Found",
            "text/plain; charset=utf-8",
            format!(
                "{}\n",
                rust_i18n::t!("tui.served.unknown_instance", locale = locale)
            ),
            &[],
        )
        .await?;
        return Ok(());
    };
    let Some(target) = published.target else {
        let state = published.status.shown_in(language);
        let not_running = rust_i18n::t!(
            "tui.served.not_running",
            locale = locale,
            name = name,
            state = state
        );
        let body = format!("{not_running}\n");
        write_response(
            &mut client,
            "503 Service Unavailable",
            "text/plain; charset=utf-8",
            &body,
            &[],
        )
        .await?;
        return Ok(());
    };

    let mut gateway = match transport::connect(&target.endpoint).await {
        Ok(stream) => stream,
        Err(error) => {
            write_response(
                &mut client,
                "502 Bad Gateway",
                "text/plain; charset=utf-8",
                &format!(
                    "{}\n",
                    rust_i18n::t!(
                        "tui.served.gateway_unavailable",
                        locale = locale,
                        error = error
                    )
                ),
                &[],
            )
            .await?;
            return Ok(());
        }
    };
    gateway
        .write_all(&forwarded(&request, &parsed, &target.token)?)
        .await?;
    tokio::io::copy_bidirectional(&mut client, &mut gateway).await?;
    Ok(())
}

/// Where the page posts the PIN, on any of the master's origins.
const PIN_PATH: &str = "/api/auth/pin";
/// The most a PIN entry's body may be. It holds six digits and a field name.
const MAX_LOGIN_BODY: usize = 1024;

/// Whether a path is the gateway's API or a socket rather than the page.
fn is_api(path: &str) -> bool {
    path.starts_with("/api/") || path == "/ws" || path.starts_with("/ws/")
}

/// The page's PIN entry.
#[derive(serde::Deserialize)]
struct PinEntry {
    pin: String,
}

/// `POST /api/auth/pin` with `{"pin": "123456"}` on any of the master's origins:
/// a login cookie for the landing origin's domain, and so for it and every
/// instance origin, or what was wrong with the entry.
///
/// A post is taken only with its own origin's `Origin`, which a browser always
/// sends on one: otherwise any page on the web could post wrong entries until the
/// PIN is withdrawn. A local process can claim any origin, as it can post at all,
/// and then it can only use up the PIN's tries, not get in.
///
/// A browser already in is answered as in and its entry is not checked, so a
/// stale tab cannot use up the one-time PIN meant for another browser.
async fn log_in(
    mut client: tokio::net::TcpStream,
    access: &Access,
    logged_in: bool,
    parsed: &ParsedRequest,
    request: &[u8],
    language: Language,
) -> anyhow::Result<()> {
    let locale = language.id();
    if parsed.method != "POST" {
        let refusal = rust_i18n::t!("tui.served.pin_not_posted", locale = locale);
        return write_json(
            &mut client,
            "405 Method Not Allowed",
            &serde_json::json!({ "error": refusal }),
            &[],
        )
        .await;
    }
    if parsed.origin.as_deref() != Some(format!("http://{}", parsed.host).as_str()) {
        let refusal = rust_i18n::t!("tui.served.pin_other_origin", locale = locale);
        let refusal = serde_json::json!({ "error": refusal });
        return write_json(&mut client, "403 Forbidden", &refusal, &[]).await;
    }
    let body = read_body(&mut client, request, parsed.content_length).await?;
    let Ok(entry) = serde_json::from_slice::<PinEntry>(&body) else {
        let refusal = rust_i18n::t!("tui.served.pin_body", locale = locale);
        let refusal = serde_json::json!({ "error": refusal });
        return write_json(&mut client, "400 Bad Request", &refusal, &[]).await;
    };
    if logged_in {
        return write_json(
            &mut client,
            "200 OK",
            &serde_json::json!({ "ok": true }),
            &[],
        )
        .await;
    }
    match access.log_in(&entry.pin) {
        Ok(login) => {
            let cookie = access.set_cookie(&login);
            write_json(
                &mut client,
                "200 OK",
                &serde_json::json!({ "ok": true }),
                &[("Set-Cookie", cookie.as_str())],
            )
            .await
        }
        Err(refusal) => {
            write_json(
                &mut client,
                "401 Unauthorized",
                &serde_json::json!({ "refusal": refusal.to_json() }),
                &[],
            )
            .await
        }
    }
}

/// The bundle's file for `path`, as a gateway serves it: the page for any path
/// that is not a file, isolated, with its validator.
async fn write_bundle(
    stream: &mut tokio::net::TcpStream,
    parsed: &ParsedRequest,
    path: &str,
) -> anyhow::Result<()> {
    if parsed.method != "GET" {
        write_response(
            stream,
            "405 Method Not Allowed",
            "text/plain; charset=utf-8",
            "",
            &[],
        )
        .await?;
        return Ok(());
    }
    // The software HEVC decoder is a worker's, and the page with it never loads
    // before a login; the document here would read as having found it.
    if path.starts_with("/hevc/") {
        write_response(
            stream,
            "404 Not Found",
            "text/plain; charset=utf-8",
            "",
            &[],
        )
        .await?;
        return Ok(());
    }
    let asset = crate::assets::asset(path);
    let etag = asset
        .etag
        .to_str()
        .context("an embedded file's validator is ASCII")?;
    let content_type = asset
        .content_type
        .to_str()
        .context("an embedded file's type is ASCII")?;
    let mut headers = crate::assets::ISOLATION.to_vec();
    headers.push(("ETag", etag));
    if parsed.if_none_match.as_deref() == Some(etag) {
        write_response(stream, "304 Not Modified", content_type, "", &headers).await?;
    } else {
        write_response(stream, "200 OK", content_type, &*asset.data, &headers).await?;
    }
    Ok(())
}

async fn write_json(
    stream: &mut tokio::net::TcpStream,
    status: &str,
    body: &serde_json::Value,
    extra: &[(&str, &str)],
) -> anyhow::Result<()> {
    write_response(stream, status, "application/json", body.to_string(), extra).await?;
    Ok(())
}

/// A request's body of `length` bytes, the part already read with its head first.
async fn read_body(
    stream: &mut tokio::net::TcpStream,
    request: &[u8],
    length: usize,
) -> anyhow::Result<Vec<u8>> {
    anyhow::ensure!(
        length <= MAX_LOGIN_BODY,
        "a login body exceeds {MAX_LOGIN_BODY} bytes"
    );
    let start = head_end(request)? + 4;
    let mut body = request[start..].to_vec();
    tokio::time::timeout(REQUEST_HEAD_TIMEOUT, async {
        let mut chunk = [0u8; 1024];
        while body.len() < length {
            let read = stream.read(&mut chunk).await?;
            anyhow::ensure!(read > 0, "the login body ended early");
            body.extend_from_slice(&chunk[..read]);
        }
        Ok(())
    })
    .await
    .context("the login body did not arrive within 10 seconds")??;
    body.truncate(length);
    Ok(body)
}

/// The request head as the worker is given it: with the worker's token as its
/// only zDesk cookie, and closing the connection after one response.
///
/// The token is the master's to present, never the browser's. The browser's
/// cookies go through except the logins of this master and of any other on
/// another port, which the worker has no use for, and any `zdesk_session`, which on this host can only be a served
/// gateway's opened under the same name — a cookie ignores the port —
/// or a stale one.
///
/// One response per connection, because the master reads only the first request
/// on a connection before handing the rest to the worker. A browser keeping the
/// connection would send its next request past the master's check of its login.
/// A WebSocket upgrade keeps
/// its `Connection` header; it is one request and then the socket.
fn forwarded(request: &[u8], parsed: &ParsedRequest, token: &str) -> anyhow::Result<Vec<u8>> {
    let end = head_end(request)?;
    let head = std::str::from_utf8(&request[..end]).context("HTTP headers are not UTF-8")?;
    let mut lines = head.split("\r\n");
    let mut out = String::with_capacity(head.len() + 128);
    out.push_str(lines.next().context("missing HTTP request line")?);
    out.push_str("\r\n");
    let mut cookies = Vec::new();
    for line in lines {
        let name = line.split_once(':').map_or(line, |(name, _)| name).trim();
        if name.eq_ignore_ascii_case("cookie") {
            cookies.extend(
                line.split_once(':')
                    .into_iter()
                    .flat_map(|(_, value)| value.split(';'))
                    .map(str::trim)
                    .filter(|pair| {
                        let key = pair.split_once('=').map_or(*pair, |(key, _)| key);
                        !pair.is_empty()
                            && !key.starts_with(LOGIN_COOKIE_PREFIX)
                            && key != crate::auth::COOKIE_NAME
                    }),
            );
            continue;
        }
        if !parsed.upgrade
            && ["connection", "keep-alive", "proxy-connection"]
                .iter()
                .any(|hop| name.eq_ignore_ascii_case(hop))
        {
            continue;
        }
        out.push_str(line);
        out.push_str("\r\n");
    }
    let session = format!("{}={token}", crate::auth::COOKIE_NAME);
    cookies.push(&session);
    out.push_str(&format!("Cookie: {}\r\n", cookies.join("; ")));
    if !parsed.upgrade {
        out.push_str("Connection: close\r\n");
    }
    out.push_str("\r\n");
    let mut bytes = out.into_bytes();
    bytes.extend_from_slice(&request[end + 4..]);
    Ok(bytes)
}

struct ParsedRequest {
    method: String,
    host: String,
    target: String,
    cookie: Option<String>,
    origin: Option<String>,
    content_length: usize,
    if_none_match: Option<String>,
    /// Whether it asks to upgrade the connection, as a WebSocket does.
    upgrade: bool,
}

async fn read_request_head(stream: &mut tokio::net::TcpStream) -> anyhow::Result<Option<Vec<u8>>> {
    tokio::time::timeout(REQUEST_HEAD_TIMEOUT, async {
        let mut request = Vec::with_capacity(4096);
        let mut chunk = [0u8; 4096];
        loop {
            let read = stream.read(&mut chunk).await?;
            if read == 0 {
                return Ok((!request.is_empty()).then_some(request));
            }
            request.extend_from_slice(&chunk[..read]);
            anyhow::ensure!(
                request.len() <= MAX_REQUEST_HEAD,
                "request headers exceed 64 KiB"
            );
            if request.windows(4).any(|window| window == b"\r\n\r\n") {
                return Ok(Some(request));
            }
        }
    })
    .await
    .context("request headers did not arrive within 10 seconds")?
}

/// Where the head's closing blank line starts.
fn head_end(request: &[u8]) -> anyhow::Result<usize> {
    request
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .context("incomplete HTTP request headers")
}

fn parse_request(request: &[u8]) -> anyhow::Result<ParsedRequest> {
    let end = head_end(request)?;
    let head = std::str::from_utf8(&request[..end]).context("HTTP headers are not UTF-8")?;
    let mut lines = head.split("\r\n");
    let request_line = lines.next().context("missing HTTP request line")?;
    let mut pieces = request_line.split_whitespace();
    let method = pieces.next().context("missing HTTP method")?.to_owned();
    let target = pieces
        .next()
        .context("missing HTTP request target")?
        .to_owned();
    let version = pieces.next().context("missing HTTP version")?;
    anyhow::ensure!(version.starts_with("HTTP/"), "invalid HTTP version");
    anyhow::ensure!(
        target.starts_with('/'),
        "only origin-form HTTP requests are accepted"
    );

    let mut host = None;
    let mut cookies = Vec::new();
    let mut origin = None;
    let mut content_length = 0;
    let mut if_none_match = None;
    let mut upgrade = false;
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            anyhow::bail!("malformed HTTP header");
        };
        let value = value.trim();
        if name.eq_ignore_ascii_case("host") {
            host = Some(value.to_owned());
        } else if name.eq_ignore_ascii_case("cookie") {
            cookies.push(value);
        } else if name.eq_ignore_ascii_case("origin") {
            origin = Some(value.to_owned());
        } else if name.eq_ignore_ascii_case("content-length") {
            content_length = value.parse().context("invalid Content-Length")?;
        } else if name.eq_ignore_ascii_case("if-none-match") {
            if_none_match = Some(value.to_owned());
        } else if name.eq_ignore_ascii_case("upgrade") {
            upgrade = true;
        }
    }
    Ok(ParsedRequest {
        method,
        host: host.context("request has no Host header")?,
        target,
        cookie: (!cookies.is_empty()).then(|| cookies.join("; ")),
        origin,
        content_length,
        if_none_match,
        upgrade,
    })
}

/// A `Host` header's name, lowercased, when the header names `port`; a browser
/// leaves the port out only for 80.
fn host_at(host: &str, port: u16) -> Option<String> {
    let lowercase = host.trim().to_ascii_lowercase();
    let split = if lowercase.starts_with('[') {
        lowercase.find(']')? + 1
    } else {
        lowercase.rfind(':').unwrap_or(lowercase.len())
    };
    let (name, rest) = lowercase.split_at(split);
    let given = match rest.strip_prefix(':') {
        Some(digits) => digits.parse::<u16>().ok()?,
        None if rest.is_empty() => 80,
        None => return None,
    };
    (given == port).then(|| name.to_owned())
}

async fn write_response(
    stream: &mut tokio::net::TcpStream,
    status: &str,
    content_type: &str,
    body: impl AsRef<[u8]>,
    extra: &[(&str, &str)],
) -> std::io::Result<()> {
    let body = body.as_ref();
    let mut head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n",
        body.len()
    );
    for (name, value) in extra {
        head.push_str(name);
        head.push_str(": ");
        head.push_str(value);
        head.push_str("\r\n");
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(body).await?;
    stream.shutdown().await
}

#[cfg(test)]
mod tests {
    use super::*;

    /// While an editor has a config open the screen names the editor and the
    /// whole path, however narrow the terminal, and the way back.
    #[test]
    fn the_editing_notice_names_the_whole_path() {
        let path = Path::new("/home/someone/.local/share/zdesk/instances/office/zdesk.toml");
        let mut notice = Vec::new();
        editing_notice(&mut notice, 40, "code --wait", path).unwrap();
        let notice = String::from_utf8(notice).unwrap();
        assert!(notice.contains(&path.display().to_string()), "{notice}");
        assert!(notice.contains("editing in"), "{notice}");
        assert!(notice.contains("Save it and"), "{notice}");
    }

    /// The tick is not a reason to touch the terminal. A repaint that changes
    /// nothing still erases the display, and a selection made over this screen
    /// does not survive that.
    #[test]
    fn an_unchanged_frame_is_not_written_again() {
        let mut screen = Screen::default();
        let mut out = Vec::new();

        screen.draw(b"first".to_vec(), &mut out).unwrap();
        assert_eq!(out, b"first");

        for _ in 0..4 {
            screen.draw(b"first".to_vec(), &mut out).unwrap();
        }
        assert_eq!(out, b"first", "four idle ticks wrote nothing");

        screen.draw(b"second".to_vec(), &mut out).unwrap();
        assert_eq!(out, b"firstsecond", "a frame that differs is written");

        // Something else — the editor — has had the screen since the last frame.
        screen.invalidate();
        screen.draw(b"second".to_vec(), &mut out).unwrap();
        assert_eq!(out, b"firstsecondsecond");
    }

    /// The key loop, the key bar and the keys page read one table, so it must
    /// bind every action once and no key twice.
    #[test]
    fn every_action_has_one_binding_and_every_key_one_action() {
        let mut seen = Vec::new();
        for binding in BINDINGS {
            assert!(
                BINDINGS
                    .iter()
                    .filter(|other| other.action == binding.action)
                    .count()
                    == 1,
                "{:?} is bound twice",
                binding.action
            );
            for code in binding.codes {
                assert!(!seen.contains(code), "{code:?} is bound twice");
                seen.push(*code);
                assert_eq!(action_for(*code), Some(binding.action));
            }
        }
        assert_eq!(action_for(KeyCode::Char('z')), None);
        // Enter opens the selected instance, as it opens a row on every screen
        // under it, and Esc, which only ever goes back, has nothing to go back
        // to here: it does not quit.
        assert_eq!(action_for(KeyCode::Enter), Some(Action::Configure));
        assert_eq!(action_for(KeyCode::Char('i')), Some(Action::Specs));
        assert_eq!(action_for(KeyCode::Char('q')), Some(Action::Quit));
        assert_eq!(action_for(KeyCode::Esc), None);
        assert_eq!(action_for(KeyCode::Char('e')), None);

        let page = key_lines().join("\n");
        for binding in BINDINGS {
            // Each names texts the table has, rather than printing its key.
            for key in [binding.label, binding.about] {
                assert!(
                    crate::_rust_i18n_try_translate("en", key).is_some(),
                    "{key} is not in the table"
                );
            }
            assert!(
                page.contains(&*rust_i18n::t!(binding.about)),
                "the keys page lists {:?}: {page}",
                binding.action
            );
        }
    }

    /// Every state has a colour of its own, which the selected row keeps.
    #[test]
    fn each_state_is_listed_in_its_own_color() {
        let statuses = [
            InstanceStatus::Stopped,
            InstanceStatus::Starting,
            InstanceStatus::Running,
            InstanceStatus::Exited,
            InstanceStatus::Failed,
        ];
        for (index, status) in statuses.iter().enumerate() {
            assert_ne!(status.color(), Color::Yellow, "{status:?}");
            for other in &statuses[index + 1..] {
                assert_ne!(status.color(), other.color(), "{status:?} {other:?}");
            }
        }

        let options = TuiOptions {
            port: 52380,
            instances_dir: PathBuf::from("/instances"),
        };
        let instances = statuses.map(|status| InstanceInfo {
            name: "work".to_owned(),
            status,
            dir: PathBuf::from("/instances/work"),
            detail: None,
            invalid: false,
        });
        for selected in 0..instances.len() {
            let frame = render(
                (80, 24),
                &options,
                &PinState::Withdrawn,
                &instances,
                selected,
                &View::List,
                "",
            )
            .unwrap();
            let frame = String::from_utf8(frame).unwrap();
            for (index, status) in statuses.iter().enumerate() {
                let mut state = Vec::new();
                spans(
                    &mut state,
                    0,
                    80,
                    &[(
                        &format!("{} ", pad(&status.shown(), 10)),
                        Some(status.color()),
                        index == selected,
                    )],
                )
                .unwrap();
                let state = String::from_utf8(state).unwrap();
                let run = state.split_once('H').unwrap().1;
                assert!(frame.contains(run), "{status:?}: {frame:?}");
            }
        }
    }

    /// The list screen at the smallest common terminal: the access panel says who
    /// can reach an instance, and the key bar keeps the everyday keys on its one
    /// line.
    #[test]
    fn the_list_screen_fits_an_80_column_terminal() {
        // A wide terminal names every ranked key.
        let every: Vec<_> = BINDINGS
            .iter()
            .filter(|binding| binding.bar.is_some())
            .collect();
        assert_eq!(list_bar(u16::MAX).len(), every.len());
        for action in [
            Action::Restart,
            Action::StartAll,
            Action::Rescan,
            Action::MoveUp,
            Action::MoveDown,
            Action::OpenDirectory,
            Action::EditSettings,
            Action::Rename,
            Action::Delete,
        ] {
            assert!(
                every.iter().any(|binding| binding.action == action),
                "{action:?}"
            );
        }

        // At 80 columns the rarer keys give way first, and every everyday key stays.
        let everyday: Vec<_> = every
            .iter()
            .copied()
            .filter(|binding| binding.bar <= Some(2))
            .collect();
        assert!(
            bar_width(&everyday) <= 80,
            "the everyday key bar is {} columns",
            bar_width(&everyday)
        );
        let at_80 = list_bar(80);
        assert!(at_80.len() < every.len());
        for binding in &everyday {
            assert!(
                at_80.contains(&(
                    key_name(binding.codes[0]),
                    rust_i18n::t!(binding.label).into_owned()
                )),
                "{at_80:?}"
            );
        }

        // Narrower, the instance keys give way and the keys page stays named.
        let narrow = list_bar(40);
        assert!(narrow.len() < every.len());
        assert!(
            narrow.contains(&("?".to_owned(), "help".to_owned())),
            "{narrow:?}"
        );
        assert!(
            narrow.contains(&("q".to_owned(), "quit".to_owned())),
            "{narrow:?}"
        );

        let options = TuiOptions {
            port: 52380,
            instances_dir: PathBuf::from("/instances"),
        };
        let instances = [InstanceInfo {
            name: "work".to_owned(),
            status: InstanceStatus::Running,
            dir: PathBuf::from("/instances/work"),
            detail: None,
            invalid: false,
        }];
        let pin = PinState::Open {
            digits: "123456".to_owned(),
            expires_at: "14:32".to_owned(),
            minutes_left: 10,
        };
        let frame = render(
            (80, 24),
            &options,
            &pin,
            &instances,
            0,
            &View::List,
            "started work",
        )
        .unwrap();
        let frame = String::from_utf8(frame).unwrap();
        assert!(frame.contains("123-456") && !frame.contains('█'), "{frame}");
        assert!(
            frame.contains("press P for a new PIN · c copies it"),
            "{frame}"
        );
        assert!(frame.contains("expires 14:32 · 10 min left"), "{frame}");
        assert!(frame.contains("┌ access PIN "), "{frame}");
        assert!(
            frame.contains("http://work.zdesk.localhost:52380"),
            "{frame}"
        );
        assert!(frame.contains("instances directory /instances"), "{frame}");
        for (key, label) in list_bar(80) {
            assert!(
                frame.contains(&key) && frame.contains(&format!(" {label}")),
                "{key} {label}: {frame}"
            );
        }

        // An answer to the last key outranks a failed instance's detail, which
        // the next key brings back.
        let failed = [InstanceInfo {
            status: InstanceStatus::Failed,
            detail: Some("exit code 1".to_owned()),
            ..instances[0].clone()
        }];
        assert_eq!(
            status_line(&failed, 0, "work is already first", false),
            "exit code 1"
        );
        assert_eq!(
            status_line(&failed, 0, "work is already first", true),
            "work is already first"
        );
        assert_eq!(
            status_line(&instances, 0, "started work", false),
            "started work"
        );

        // A refused config shows on a stopped instance, never on a running one,
        // which runs the config it started with.
        let refused = [InstanceInfo {
            status: InstanceStatus::Stopped,
            invalid: true,
            ..instances[0].clone()
        }];
        let frame = render((80, 24), &options, &pin, &refused, 0, &View::List, "").unwrap();
        assert!(String::from_utf8(frame).unwrap().contains("invalid"));
        assert_eq!(
            status_line(&refused, 0, "", false),
            "work: its zdesk.toml is refused; Enter shows why"
        );
        let running = [InstanceInfo {
            invalid: true,
            ..instances[0].clone()
        }];
        let frame = render((80, 24), &options, &pin, &running, 0, &View::List, "").unwrap();
        assert!(!String::from_utf8(frame).unwrap().contains("invalid"));

        // Too narrow for the keys page and quitting together, the screen still
        // names quitting.
        assert_eq!(list_bar(10), vec![("q".to_owned(), "quit".to_owned())]);
        let frame = render((10, 24), &options, &pin, &instances, 0, &View::List, "").unwrap();
        let frame = String::from_utf8(frame).unwrap();
        assert!(
            frame.contains(" quit") && !frame.contains(" help"),
            "{frame}"
        );
    }

    /// The PIN is shown in a colour of its own, apart from its label, and a PIN
    /// that cannot log anyone in says that only new logins are refused.
    #[test]
    fn the_access_panel_sets_the_pin_apart() {
        let open = PinState::Open {
            digits: "123456".to_owned(),
            expires_at: "14:32".to_owned(),
            minutes_left: 10,
        };
        let [heading, ..] = access_rows(&open);
        assert_eq!(
            heading,
            vec![
                ("PIN ".to_owned(), Some(Color::Green), true),
                ("123-456".to_owned(), Some(Color::Magenta), true),
                (
                    " · enter it with or without the dash".to_owned(),
                    Some(Color::DarkGrey),
                    false
                ),
            ]
        );
        let used = PinState::Used {
            at: "14:25".to_owned(),
        };
        let [heading, ..] = access_rows(&used);
        assert_eq!(heading[0].0, "PIN used: a browser logged in at 14:25");
        assert!(
            !format!("{:?}", access_rows(&used)).contains("123"),
            "the used PIN leaves the panel"
        );
        for pin in [used, PinState::Expired, PinState::Withdrawn] {
            let [_, detail, _] = access_rows(&pin);
            assert_eq!(
                detail[0].0,
                "no new browser can log in · logged-in ones stay in"
            );
        }
    }

    /// The clipboard write is OSC 52 for the system clipboard, its text in
    /// standard base64, ended by BEL: the form every emulator that takes the
    /// sequence takes.
    #[test]
    fn the_pin_is_copied_through_the_terminal() {
        assert_eq!(dashed("123456"), "123-456");
        assert_eq!(
            clipboard_write(&dashed("123456")),
            b"\x1b]52;c;MTIzLTQ1Ng==\x07"
        );
    }

    /// The specs page answers from the config the instance would start on, and
    /// what it says about credentials is never the credentials.
    #[test]
    fn the_specs_page_describes_an_instance_without_printing_its_passwords() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("work");
        std::fs::create_dir(&dir).unwrap();
        let instance = InstanceInfo {
            name: "work".to_owned(),
            status: InstanceStatus::Running,
            dir,
            detail: None,
            invalid: false,
        };
        std::fs::write(
            instance.config_path(),
            crate::config::vaulted(
                "[branding]\ntext = \"work laptop\"\n\n\
             [[targets]]\nname = \"win\"\nprotocol = \"rdp\"\nhost = \"192.168.1.20\"\n\
             username = \"andrew\"\npassword_ref = \"win11\"\n\n\
             [[targets]]\nname = \"desk\"\nprotocol = \"vnc\"\nsubtype = \"wlshare\"\n\
             host = \"192.168.1.21\"\n",
            ),
        )
        .unwrap();

        let page = describe_instance(&instance, 52380).join("\n");
        assert!(page.contains(&spec("state", "running")), "{page}");
        assert!(page.contains("http://work.zdesk.localhost:52380"), "{page}");
        assert!(page.contains(&spec("shown as", "work laptop")), "{page}");
        assert!(page.contains("target win"), "{page}");
        assert!(
            page.contains("192.168.1.20:3389"),
            "the standard port is filled in: {page}"
        );
        assert!(
            page.contains("account password [passwords].win11"),
            "{page}"
        );
        assert!(
            page.contains("opus ≤192 kbit/s, adaptive down to 24 kbit/s"),
            "an unset switch is named with the one rate, walk included: {page}"
        );
        assert!(
            page.contains(&spec(
                "render",
                "the host's graphics pipeline, passed through"
            )),
            "the render plan describes itself: {page}"
        );
        assert!(
            page.contains(&spec(
                "picker",
                "offers resize, sound, camera, microphone, high quality or adaptive H.264"
            )),
            "what a session's starter chooses is the type's to offer, and the pipeline is passed unasked: {page}"
        );
        assert!(
            page.contains(&spec("picker", "offers resize, sound, camera, microphone, wlshare's H.264 video passed through, wlshare's video at 4:4:4 passed through, wlshare's tiles with motion passed through")),
            "a wlshare target's picture is one of its own, the video where none is named: {page}"
        );

        // A config the gateway would refuse says so, instead of a page of
        // defaults for a start that will not happen.
        std::fs::write(instance.config_path(), "[server]\n").unwrap();
        let page = describe_instance(&instance, 52380).join("\n");
        assert!(page.contains("will not start"), "{page}");
        assert!(page.contains("[server]"), "it names what is wrong: {page}");
    }

    /// A clean exit this manager did not request is not a failure, and the
    /// account of it says which it was, so a `pkill` aimed at some other zdesk
    /// is not read as a crash.
    #[cfg(unix)]
    #[test]
    fn an_unrequested_exit_is_only_a_failure_when_the_gateway_says_so() {
        use std::os::unix::process::ExitStatusExt as _;
        let status = |raw: i32| std::process::ExitStatus::from_raw(raw);

        let clean = ExitKind::of(status(0));
        assert_eq!(clean, ExitKind::Clean);
        assert!(clean.is_clean());
        assert!(clean.to_string().contains("exit code 0"), "{clean}");

        let code = ExitKind::of(status(2 << 8));
        assert_eq!(code, ExitKind::Code(2));
        assert!(!code.is_clean());
        assert!(code.to_string().contains("exit code 2"), "{code}");

        let term = ExitKind::of(status(libc::SIGTERM));
        assert_eq!(term, ExitKind::Stopped(libc::SIGTERM));
        assert!(term.is_clean());
        assert!(term.to_string().contains("SIGTERM"), "{term}");
        assert!(ExitKind::of(status(libc::SIGINT)).is_clean());
        assert!(ExitKind::of(status(libc::SIGHUP)).is_clean());

        let segv = ExitKind::of(status(libc::SIGSEGV));
        assert_eq!(segv, ExitKind::Crashed(libc::SIGSEGV));
        assert!(!segv.is_clean());
        assert!(segv.to_string().contains("SIGSEGV"), "{segv}");
        assert!(!ExitKind::of(status(libc::SIGKILL)).is_clean());
    }

    /// Windows says all of it with the exit code: a status the system ended the
    /// process with is a crash however it is spelled, and a code the gateway chose
    /// is that code — `TerminateProcess` included, which names one.
    #[cfg(windows)]
    #[test]
    fn an_unrequested_exit_is_only_a_failure_when_the_gateway_says_so() {
        use std::os::windows::process::ExitStatusExt as _;
        let status = |raw: u32| std::process::ExitStatus::from_raw(raw);

        let clean = ExitKind::of(status(0));
        assert_eq!(clean, ExitKind::Clean);
        assert!(clean.is_clean());
        assert!(clean.to_string().contains("exit code 0"), "{clean}");

        let code = ExitKind::of(status(2));
        assert_eq!(code, ExitKind::Code(2));
        assert!(!code.is_clean());
        assert!(code.to_string().contains("exit code 2"), "{code}");
        assert_eq!(
            ExitKind::of(status(1)),
            ExitKind::Code(1),
            "what TerminateProcess leaves"
        );

        let interrupted = ExitKind::of(status(STATUS_CONTROL_C_EXIT));
        assert_eq!(interrupted, ExitKind::Stopped(STATUS_CONTROL_C_EXIT));
        assert!(interrupted.is_clean());
        assert!(
            interrupted.to_string().contains("0xC000013A"),
            "{interrupted}"
        );

        let violation = ExitKind::of(status(0xC000_0005));
        assert_eq!(violation, ExitKind::Crashed(0xC000_0005));
        assert!(!violation.is_clean());
        assert!(
            violation.to_string().contains("STATUS_ACCESS_VIOLATION"),
            "{violation}"
        );
        let abort = ExitKind::of(status(0xC000_0409));
        assert!(!abort.is_clean());
        assert!(
            abort.to_string().contains("abort"),
            "a panic's end is named: {abort}"
        );
    }

    #[test]
    fn instance_names_are_exactly_one_lowercase_dns_label() {
        for valid in ["one", "work-2", "a"] {
            valid_instance_name(valid).unwrap();
        }
        for invalid in ["", "UPPER", "two.words", "-first", "last-", "has space"] {
            assert!(valid_instance_name(invalid).is_err(), "{invalid:?}");
        }
    }

    #[test]
    fn request_parsing_separates_host_target_and_cookie() {
        let parsed = parse_request(
            b"GET /api/targets?q=1 HTTP/1.1\r\nHost: Work.zdesk.localhost:52380\r\nCookie: other=1; zdesk_session=secret\r\n\r\n",
        )
        .unwrap();
        assert_eq!(
            host_at(&parsed.host, 52380).as_deref(),
            Some("work.zdesk.localhost")
        );
        assert_eq!(parsed.target, "/api/targets?q=1");
        assert_eq!(parsed.method, "GET");
        assert!(!parsed.upgrade);
        assert_eq!(
            parsed.cookie.as_deref(),
            Some("other=1; zdesk_session=secret")
        );
    }

    /// The worker is given its token by the master, in place of whatever zDesk
    /// cookies the browser sent, and one response per connection unless the
    /// request is an upgrade.
    #[test]
    fn a_forwarded_request_carries_the_token_and_not_the_browsers_logins() {
        let request = b"POST /api/x HTTP/1.1\r\nHost: work.zdesk.localhost:52380\r\nConnection: keep-alive\r\nCookie: zdesk_login_52380=mine; zdesk_login_52381=theirs; theme=dark\r\nCookie: zdesk_session=served\r\nContent-Length: 2\r\n\r\nhi";
        let parsed = parse_request(request).unwrap();
        let given =
            String::from_utf8(forwarded(request, &parsed, "worker-token").unwrap()).unwrap();
        assert!(
            given.starts_with("POST /api/x HTTP/1.1\r\nHost: work.zdesk.localhost:52380\r\n"),
            "{given}"
        );
        assert!(
            given.contains("\r\nCookie: theme=dark; zdesk_session=worker-token\r\n"),
            "{given}"
        );
        assert!(
            !given.contains("mine") && !given.contains("theirs") && !given.contains("served"),
            "{given}"
        );
        assert!(!given.contains("keep-alive"), "{given}");
        assert!(given.contains("\r\nConnection: close\r\n"), "{given}");
        assert!(
            given.ends_with("\r\n\r\nhi"),
            "the body read with the head follows it: {given}"
        );

        let upgrade = b"GET /ws HTTP/1.1\r\nHost: work.zdesk.localhost:52380\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\r\n";
        let parsed = parse_request(upgrade).unwrap();
        assert!(parsed.upgrade);
        let given =
            String::from_utf8(forwarded(upgrade, &parsed, "worker-token").unwrap()).unwrap();
        assert!(given.contains("\r\nConnection: Upgrade\r\n"), "{given}");
        assert!(!given.contains("Connection: close"), "{given}");
        assert!(
            given.contains("\r\nCookie: zdesk_session=worker-token\r\n"),
            "{given}"
        );
    }

    #[test]
    fn a_new_instance_gets_the_worker_config_shape() {
        let temp = tempfile::tempdir().unwrap();
        bootstrap_config(temp.path()).unwrap();
        let text = std::fs::read_to_string(temp.path().join("zdesk.toml")).unwrap();
        assert!(!text.lines().any(|line| line.trim() == "[server]"));
        super::super::check(&text).unwrap();
    }

    /// The settings file lists the instances it names first, in its order, the
    /// rest by name after them, and the landing page in the same order; a file
    /// that does not parse leaves the order as it was.
    #[tokio::test]
    async fn the_settings_order_arranges_the_list_and_the_landing_page() {
        let temp = tempfile::tempdir().unwrap();
        for name in ["alpha", "beta", "delta", "gamma"] {
            std::fs::create_dir(temp.path().join(name)).unwrap();
        }
        let mut supervisor = Supervisor::open(temp.path().to_owned(), PathBuf::from("zdesk"))
            .await
            .unwrap();
        let settings = temp.path().join(SETTINGS_FILE);
        Settings::parse(SETTINGS_TEMPLATE).unwrap();
        // No settings file is the defaults: every instance by name.
        supervisor.reload_settings().await.unwrap();
        let names = |supervisor: &Supervisor| -> Vec<String> {
            supervisor
                .instances()
                .into_iter()
                .map(|instance| instance.name)
                .collect()
        };
        assert_eq!(names(&supervisor), ["alpha", "beta", "delta", "gamma"]);

        std::fs::write(&settings, "order = [\"gamma\", \"gone\", \"beta\"]\n").unwrap();
        supervisor.reload_settings().await.unwrap();
        let arranged = ["gamma", "beta", "alpha", "delta"];
        assert_eq!(names(&supervisor), arranged);
        let published = supervisor.routes().inner.read().await.clone();
        let mut landing: Vec<_> = published.iter().collect();
        landing.sort_by_key(|(_, instance)| instance.rank);
        assert_eq!(
            landing
                .iter()
                .map(|(name, _)| name.as_str())
                .collect::<Vec<_>>(),
            arranged
        );

        // A new instance the order does not name joins the rest by name.
        supervisor.create("beta2").await.unwrap();
        assert_eq!(
            names(&supervisor),
            ["gamma", "beta", "alpha", "beta2", "delta"]
        );

        for broken in [
            "order = [\"beta\", \"beta\"]\n",
            "order = [\"Beta\"]\n",
            "sort = \"name\"\n",
        ] {
            std::fs::write(&settings, broken).unwrap();
            supervisor.reload_settings().await.unwrap_err();
            assert_eq!(
                names(&supervisor),
                ["gamma", "beta", "alpha", "beta2", "delta"],
                "{broken}"
            );
        }
    }

    /// K and J move an instance and write the whole order into the settings
    /// file, keeping its comments and other lines; a file that does not parse
    /// is left alone and the order with it.
    #[tokio::test]
    async fn moving_an_instance_keeps_the_order_in_the_settings_file() {
        let temp = tempfile::tempdir().unwrap();
        for name in ["alpha", "beta", "gamma"] {
            std::fs::create_dir(temp.path().join(name)).unwrap();
        }
        let mut supervisor = Supervisor::open(temp.path().to_owned(), PathBuf::from("zdesk"))
            .await
            .unwrap();
        supervisor.reload_settings().await.unwrap();
        let names = |supervisor: &Supervisor| -> Vec<String> {
            supervisor
                .instances()
                .into_iter()
                .map(|instance| instance.name)
                .collect()
        };

        // No file yet: the first move creates it from the template.
        assert!(
            !supervisor.move_instance("alpha", true).await.unwrap(),
            "already first"
        );
        assert!(supervisor.move_instance("gamma", true).await.unwrap());
        assert_eq!(names(&supervisor), ["alpha", "gamma", "beta"]);
        let settings = temp.path().join(SETTINGS_FILE);
        let text = std::fs::read_to_string(&settings).unwrap();
        assert_eq!(
            text,
            format!("{SETTINGS_TEMPLATE}order = [\"alpha\", \"gamma\", \"beta\"]\n")
        );
        assert_eq!(
            Settings::parse(&text).unwrap().order,
            ["alpha", "gamma", "beta"]
        );

        // A file somebody wrote keeps its own lines.
        std::fs::write(&settings, "# mine\norder = [\"beta\"] # trailing\n").unwrap();
        supervisor.reload_settings().await.unwrap();
        assert_eq!(names(&supervisor), ["beta", "alpha", "gamma"]);
        assert!(supervisor.move_instance("beta", false).await.unwrap());
        let text = std::fs::read_to_string(&settings).unwrap();
        assert_eq!(
            text,
            "# mine\norder = [\"alpha\", \"beta\", \"gamma\"] # trailing\n"
        );
        assert_eq!(
            Settings::parse(&text).unwrap().order,
            ["alpha", "beta", "gamma"]
        );
        assert_eq!(names(&supervisor), ["alpha", "beta", "gamma"]);
        assert!(
            !supervisor.move_instance("gamma", false).await.unwrap(),
            "already last"
        );

        // A file saved elsewhere since is not overwritten until R reads it.
        std::fs::write(&settings, "order = [\"gamma\"]\n").unwrap();
        let error = supervisor.move_instance("beta", true).await.unwrap_err();
        assert!(
            format!("{error:#}").contains("changed since the TUI read it"),
            "{error:#}"
        );
        assert_eq!(
            std::fs::read_to_string(&settings).unwrap(),
            "order = [\"gamma\"]\n"
        );
        assert_eq!(names(&supervisor), ["alpha", "beta", "gamma"]);
        supervisor.reload_settings().await.unwrap();
        assert!(supervisor.move_instance("beta", true).await.unwrap());
        assert_eq!(names(&supervisor), ["gamma", "beta", "alpha"]);
        // So is a removed one.
        std::fs::remove_file(&settings).unwrap();
        supervisor.move_instance("beta", true).await.unwrap_err();
        assert!(!settings.exists());
        supervisor.reload_settings().await.unwrap();
        assert_eq!(names(&supervisor), ["alpha", "beta", "gamma"]);

        // A name with no instance just now keeps its place.
        std::fs::write(&settings, "order = [\"gamma\", \"away\", \"alpha\"]\n").unwrap();
        supervisor.reload_settings().await.unwrap();
        assert_eq!(names(&supervisor), ["gamma", "alpha", "beta"]);
        assert!(supervisor.move_instance("alpha", true).await.unwrap());
        assert_eq!(names(&supervisor), ["alpha", "gamma", "beta"]);
        let text = std::fs::read_to_string(&settings).unwrap();
        assert_eq!(
            Settings::parse(&text).unwrap().order,
            ["alpha", "away", "gamma", "beta"]
        );

        // A file that is a link stays one, and the file it names keeps its mode.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let elsewhere = temp.path().join("dotfiles-tui.toml");
            std::fs::rename(&settings, &elsewhere).unwrap();
            std::fs::set_permissions(&elsewhere, std::fs::Permissions::from_mode(0o644)).unwrap();
            std::os::unix::fs::symlink(&elsewhere, &settings).unwrap();
            assert!(supervisor.move_instance("beta", true).await.unwrap());
            assert!(
                std::fs::symlink_metadata(&settings)
                    .unwrap()
                    .file_type()
                    .is_symlink()
            );
            let text = std::fs::read_to_string(&elsewhere).unwrap();
            assert_eq!(
                Settings::parse(&text).unwrap().order,
                ["alpha", "away", "beta", "gamma"]
            );
            assert_eq!(
                std::fs::metadata(&elsewhere).unwrap().permissions().mode() & 0o777,
                0o644
            );
            std::fs::remove_file(&settings).unwrap();
            std::fs::rename(&elsewhere, &settings).unwrap();
            supervisor.reload_settings().await.unwrap();
        }

        // Whatever the order is by now, which the link above changes on Unix
        // alone, a file that does not parse keeps it.
        let before = names(&supervisor);
        std::fs::write(&settings, "order = [\"beta\", \"beta\"]\n").unwrap();
        supervisor.move_instance("beta", true).await.unwrap_err();
        assert_eq!(
            std::fs::read_to_string(&settings).unwrap(),
            "order = [\"beta\", \"beta\"]\n"
        );
        assert_eq!(names(&supervisor), before);
    }

    /// A path cmd would read as variables — `%TEMP%`, `!x!` — or as operators
    /// reaches the editor exactly as it is.
    #[cfg(windows)]
    #[tokio::test]
    async fn the_editor_gets_the_path_exactly_as_it_is() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("%TEMP% & !PATH! ^ (x)");
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("zdesk.toml");
        std::fs::write(&path, "the-right-file").unwrap();

        let output = editor_command("type", &path).output().await.unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{stderr}");
        assert!(stdout.contains("the-right-file"), "{stdout}");
    }

    /// An instance something else serves — another control plane on the same
    /// directory, or a worker started by hand — is refused before any worker is
    /// spawned, and says why.
    #[tokio::test(start_paused = true)]
    async fn an_instance_another_gateway_holds_is_refused_before_spawning() {
        let root = tempfile::tempdir().unwrap();
        let mut supervisor =
            Supervisor::open(root.path().to_path_buf(), PathBuf::from("no-such-zdesk"))
                .await
                .unwrap();
        supervisor.create("alpha").await.unwrap();
        let _held = super::super::Instance::new(root.path().join("alpha"))
            .claim()
            .await
            .unwrap();

        let error = supervisor.start("alpha", None).await.unwrap_err();
        assert!(
            format!("{error:#}").contains("already served by another gateway"),
            "{error:#}"
        );
        assert_eq!(supervisor.instances()[0].status, InstanceStatus::Stopped);
    }

    /// m renames an instance's directory and its name in the settings file's
    /// order, where it keeps its place; a name taken, invalid or unchanged
    /// changes nothing.
    #[tokio::test]
    async fn renaming_an_instance_renames_its_directory_and_keeps_its_place() {
        let temp = tempfile::tempdir().unwrap();
        let mut supervisor = Supervisor::open(temp.path().to_owned(), PathBuf::from("zdesk"))
            .await
            .unwrap();
        for name in ["alpha", "beta", "gamma"] {
            supervisor.create(name).await.unwrap();
        }
        let settings = temp.path().join(SETTINGS_FILE);
        std::fs::write(&settings, "order = [\"gamma\", \"away\", \"beta\"]\n").unwrap();
        supervisor.reload_settings().await.unwrap();
        let names = |supervisor: &Supervisor| -> Vec<String> {
            supervisor
                .instances()
                .into_iter()
                .map(|instance| instance.name)
                .collect()
        };
        assert_eq!(names(&supervisor), ["gamma", "beta", "alpha"]);

        // A file is no instance, but its name is taken all the same.
        std::fs::write(temp.path().join("taken"), "").unwrap();
        for (to, why) in [
            ("alpha", "another instance's name"),
            ("taken", "already exists"),
            ("beta", "its name already"),
            ("Beta2", "lowercase"),
            ("", "empty"),
        ] {
            let error = supervisor.rename("beta", to).await.unwrap_err();
            assert!(format!("{error:#}").contains(why), "{to}: {error:#}");
            assert_eq!(names(&supervisor), ["gamma", "beta", "alpha"]);
        }
        let error = supervisor.rename("delta", "epsilon").await.unwrap_err();
        assert!(
            format!("{error:#}").contains("unknown instance"),
            "{error:#}"
        );

        let config = std::fs::read_to_string(temp.path().join("beta/zdesk.toml")).unwrap();
        supervisor.rename("beta", "work").await.unwrap();
        assert_eq!(names(&supervisor), ["gamma", "work", "alpha"]);
        assert!(!temp.path().join("beta").exists());
        assert_eq!(
            std::fs::read_to_string(temp.path().join("work/zdesk.toml")).unwrap(),
            config
        );
        assert_eq!(
            supervisor.instances()[1].config_path(),
            temp.path().join("work/zdesk.toml")
        );
        assert_eq!(
            std::fs::read_to_string(&settings).unwrap(),
            "order = [\"gamma\", \"away\", \"work\"]\n"
        );
        // The landing page and the router know it by its new name.
        let routes = supervisor.routes();
        let published = routes.inner.read().await;
        assert!(published.contains_key("work") && !published.contains_key("beta"));
        drop(published);

        // Taking the name of one the order lists with no instance, it keeps its
        // own place and the other entry goes.
        supervisor.rename("work", "away").await.unwrap();
        assert_eq!(
            std::fs::read_to_string(&settings).unwrap(),
            "order = [\"gamma\", \"away\"]\n"
        );
        assert_eq!(names(&supervisor), ["gamma", "away", "alpha"]);

        // One the order does not name leaves the file as it is.
        supervisor.rename("alpha", "home").await.unwrap();
        assert_eq!(
            std::fs::read_to_string(&settings).unwrap(),
            "order = [\"gamma\", \"away\"]\n"
        );
        assert_eq!(names(&supervisor), ["gamma", "away", "home"]);

        // A file saved elsewhere since is left alone, and the error says the
        // directory was renamed all the same.
        std::fs::write(&settings, "order = [\"gamma\"]\n").unwrap();
        let error = supervisor.rename("gamma", "games").await.unwrap_err();
        assert!(
            format!("{error:#}").contains("renamed gamma to games, but not its place"),
            "{error:#}"
        );
        assert!(supervisor.position("games").is_some() && supervisor.position("gamma").is_none());
        assert!(temp.path().join("games/zdesk.toml").exists());
        assert_eq!(
            std::fs::read_to_string(&settings).unwrap(),
            "order = [\"gamma\"]\n"
        );
    }

    /// D deletes an instance's directory, everything in it, and its name in the
    /// settings file's order.
    #[tokio::test]
    async fn deleting_an_instance_removes_its_directory_and_its_place() {
        let temp = tempfile::tempdir().unwrap();
        let mut supervisor = Supervisor::open(temp.path().to_owned(), PathBuf::from("zdesk"))
            .await
            .unwrap();
        for name in ["alpha", "beta"] {
            supervisor.create(name).await.unwrap();
        }
        std::fs::create_dir(temp.path().join("beta/state")).unwrap();
        std::fs::write(temp.path().join("beta/gateway.log"), "log").unwrap();
        let settings = temp.path().join(SETTINGS_FILE);
        std::fs::write(&settings, "# mine\norder = [\"beta\", \"alpha\"]\n").unwrap();
        supervisor.reload_settings().await.unwrap();

        supervisor.delete("beta").await.unwrap();
        assert!(!temp.path().join("beta").exists());
        assert!(supervisor.position("beta").is_none());
        assert_eq!(
            std::fs::read_to_string(&settings).unwrap(),
            "# mine\norder = [\"alpha\"]\n"
        );
        assert!(!supervisor.routes().inner.read().await.contains_key("beta"));
        // A rescan does not bring it back.
        supervisor.rescan().await.unwrap();
        assert_eq!(supervisor.instances().len(), 1);

        let error = supervisor.delete("beta").await.unwrap_err();
        assert!(
            format!("{error:#}").contains("unknown instance"),
            "{error:#}"
        );
        supervisor.delete("alpha").await.unwrap();
        assert!(supervisor.instances().is_empty());
        assert_eq!(
            std::fs::read_to_string(&settings).unwrap(),
            "# mine\norder = []\n"
        );
    }

    /// An instance something else serves is neither renamed nor deleted.
    #[tokio::test(start_paused = true)]
    async fn an_instance_another_gateway_holds_is_neither_renamed_nor_deleted() {
        let root = tempfile::tempdir().unwrap();
        let mut supervisor =
            Supervisor::open(root.path().to_path_buf(), PathBuf::from("no-such-zdesk"))
                .await
                .unwrap();
        supervisor.create("alpha").await.unwrap();
        let held = super::super::Instance::new(root.path().join("alpha"))
            .claim()
            .await
            .unwrap();

        for error in [
            supervisor.rename("alpha", "beta").await.unwrap_err(),
            supervisor.delete("alpha").await.unwrap_err(),
        ] {
            assert!(
                format!("{error:#}").contains("already served by another gateway"),
                "{error:#}"
            );
        }
        assert!(root.path().join("alpha/zdesk.toml").exists());
        assert_eq!(supervisor.position("alpha"), Some(0));

        drop(held);
        supervisor.rename("alpha", "beta").await.unwrap();
        supervisor.delete("beta").await.unwrap();
        assert!(supervisor.instances().is_empty());
    }

    /// A name a listed instance has is refused even when no directory has it:
    /// a running instance whose directory went behind the TUI's back keeps it.
    /// A name the order alone keeps is free.
    #[tokio::test]
    async fn a_rename_never_takes_a_listed_instances_name() {
        let temp = tempfile::tempdir().unwrap();
        let mut supervisor = Supervisor::open(temp.path().to_owned(), PathBuf::from("zdesk"))
            .await
            .unwrap();
        supervisor.create("alpha").await.unwrap();
        supervisor.instances.push(ManagedInstance {
            name: "beta".to_owned(),
            dir: temp.path().join("beta"),
            state: InstanceState::Starting,
            invalid: false,
        });

        let error = supervisor.rename("alpha", "beta").await.unwrap_err();
        assert!(
            format!("{error:#}").contains("another instance's name"),
            "{error:#}"
        );
        assert!(temp.path().join("alpha").exists() && !temp.path().join("beta").exists());
        assert_eq!(supervisor.instances().len(), 2);
    }

    /// One control plane to an instances directory: a second is refused while
    /// the first runs, and starts once it has gone.
    #[tokio::test]
    async fn a_second_control_plane_on_one_directory_is_refused() {
        let temp = tempfile::tempdir().unwrap();
        let first = Supervisor::open(temp.path().to_owned(), PathBuf::from("zdesk"))
            .await
            .unwrap();
        let Err(error) = Supervisor::open(temp.path().to_owned(), PathBuf::from("zdesk")).await
        else {
            panic!("a second control plane opened the directory");
        };
        assert!(
            format!("{error:#}").contains("another zdesk tui already manages"),
            "{error:#}"
        );
        drop(first);
        Supervisor::open(temp.path().to_owned(), PathBuf::from("zdesk"))
            .await
            .unwrap();
    }

    /// A claim asked for on another thread while `changes` is held; whether it
    /// was still waiting a moment later, and then how it ended once `change`
    /// ran and the lock was dropped.
    fn claim_during(
        instance: super::super::Instance,
        changes: super::super::Changes,
        change: impl FnOnce(),
    ) -> (bool, anyhow::Result<()>) {
        // On a thread of its own, since the lock is waited for in place.
        let (asked, asking) = std::sync::mpsc::channel();
        let claimer = std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap();
            asked.send(()).unwrap();
            runtime.block_on(instance.claim()).map(drop)
        });
        asking.recv().unwrap();
        std::thread::sleep(Duration::from_millis(200));
        let waited = !claimer.is_finished();
        change();
        drop(changes);
        (waited, claimer.join().unwrap())
    }

    /// A gateway that asks for an instance while it is being renamed or deleted
    /// waits for the change, and then finds no directory to serve.
    #[tokio::test]
    async fn a_claim_waits_out_a_change_to_the_directory() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("alpha");
        std::fs::create_dir(&dir).unwrap();
        let instance = super::super::Instance::new(&dir);
        let changes = instance.unserved().await.unwrap();

        let (waited, claimed) = claim_during(instance, changes, || {
            std::fs::remove_dir_all(&dir).unwrap();
        });
        assert!(waited, "claimed during the change");
        let error = claimed.unwrap_err();
        assert!(format!("{error:#}").contains("cannot open"), "{error:#}");
        assert!(!dir.exists());
    }

    /// A worker given a path through a link elsewhere waits on the same lock as
    /// one given the directory's own.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_claim_through_a_link_waits_out_a_change_too() {
        let root = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        let dir = root.path().join("alpha");
        std::fs::create_dir(&dir).unwrap();
        let link = elsewhere.path().join("linked");
        std::os::unix::fs::symlink(&dir, &link).unwrap();
        let changes = super::super::Instance::new(&dir).unserved().await.unwrap();

        let renamed = root.path().join("beta");
        let (waited, claimed) = claim_during(super::super::Instance::new(&link), changes, || {
            std::fs::rename(&dir, &renamed).unwrap();
        });
        assert!(waited, "claimed during the change");
        claimed.unwrap_err();
        assert!(!elsewhere.path().join("instances.lock").exists());
    }

    /// A lock this account cannot have, a lock file it may not write or a
    /// directory it cannot add one to, refuses a claim and a change alike.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_lock_that_cannot_be_had_refuses_claims_and_changes() {
        use std::os::unix::fs::PermissionsExt as _;
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("alpha");
        std::fs::create_dir(&dir).unwrap();
        let instance = super::super::Instance::new(&dir);
        let lock = root.path().join("instances.lock");
        let refused = |result: anyhow::Result<()>| {
            let error = result.unwrap_err();
            assert!(format!("{error:#}").contains("cannot open"), "{error:#}");
        };

        std::fs::write(&lock, "").unwrap();
        std::fs::set_permissions(&lock, std::fs::Permissions::from_mode(0o400)).unwrap();
        // An account the mode does not hold back, such as root, proves nothing here.
        if std::fs::OpenOptions::new().write(true).open(&lock).is_err() {
            refused(instance.claim().await.map(drop));
            refused(instance.unserved().await.map(drop));
        }

        std::fs::remove_file(&lock).unwrap();
        std::fs::set_permissions(root.path(), std::fs::Permissions::from_mode(0o555)).unwrap();
        let unwritable = std::fs::write(root.path().join("probe"), "").is_err();
        let claimed = instance.claim().await.map(drop);
        let changed = instance.unserved().await.map(drop);
        std::fs::set_permissions(root.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
        if unwritable {
            refused(claimed);
            refused(changed);
        }
    }

    /// The prompts under the list, at the smallest common terminal: the
    /// instance named whole however long its name, the text typed shown up to
    /// the cursor however long it grows, and a refused Enter saying why in place
    /// of the keys.
    #[test]
    fn the_prompts_say_what_enter_does() {
        let options = TuiOptions {
            port: 52380,
            instances_dir: PathBuf::from("/instances"),
        };
        let draw = |prompt: Prompt| {
            let frame = render(
                (80, 24),
                &options,
                &PinState::Expired,
                &[],
                0,
                &View::Prompt(prompt),
                "",
            )
            .unwrap();
            String::from_utf8(frame).unwrap()
        };
        let longest = "a".repeat(62) + "z";
        valid_instance_name(&longest).unwrap();

        // A rename starts from the name it changes.
        let frame = draw(Prompt::new(Purpose::Rename(longest.clone())));
        assert!(frame.contains(&format!("rename {longest}")), "{frame}");
        assert!(frame.contains(&format!("new name: {longest}")), "{frame}");
        // The cursor is the terminal's own, shown after the name.
        let cursor = format!("{}{}", MoveTo(10 + 63, 22), Show);
        assert!(frame.ends_with(&cursor), "{frame:?}");
        assert!(
            frame.contains(" rename") && frame.contains(" cancel"),
            "{frame}"
        );

        let frame = draw(Prompt::new(Purpose::Delete(longest.clone())));
        assert!(frame.contains(&format!("delete {longest}")), "{frame}");
        assert!(
            frame.contains("type delete to delete it and everything in its directory: "),
            "{frame}"
        );
        let mut refused = Prompt::new(Purpose::Delete(longest.clone()));
        refused.input = LineInput::new("delet");
        refused.error = Some("type delete exactly, or Esc to keep it".to_owned());
        let frame = draw(refused);
        assert!(frame.contains("directory: delet"), "{frame}");
        assert!(
            frame.contains("type delete exactly") && !frame.contains(" cancel"),
            "{frame}"
        );

        // Text longer than its row shows its end, with a column for the cursor.
        let mut long = Prompt::new(Purpose::Create);
        long.input = LineInput::new("x".repeat(100) + "end");
        let (_, input, _, column) = long.rows(80);
        assert_eq!((input.chars().count(), column), (79, 79), "{input}");
        assert!(
            input.starts_with("name: …") && input.ends_with("xend"),
            "{input}"
        );
        // And its start once the cursor is moved there.
        long.input.key(KeyCode::Home.into());
        let (_, input, _, column) = long.rows(80);
        assert_eq!((input.chars().count(), column), (80, 6), "{input}");
        assert!(
            input.starts_with("name: xxx") && input.ends_with("x…"),
            "{input}"
        );

        // Quitting asks first while instances run, on the list's own rows, and
        // no cursor shows where nothing is typed.
        let frame = render(
            (80, 24),
            &options,
            &PinState::Expired,
            &[],
            0,
            &View::Quitting { running: 2 },
            "",
        )
        .unwrap();
        let frame = String::from_utf8(frame).unwrap();
        assert!(
            frame.contains("2 instances are running. Stop them and quit?"),
            "{frame}"
        );
        assert!(
            frame.contains(" quit") && frame.contains(" cancel"),
            "{frame}"
        );
        assert!(frame.ends_with(&Hide.to_string()), "{frame:?}");

        assert_eq!(
            Prompt::new(Purpose::Delete("work".to_owned())).cancelled(),
            "work not deleted"
        );
    }

    #[tokio::test]
    async fn two_subdomains_share_one_port_and_reach_different_gateways() {
        let routes = RouteTable::default();
        let first = fake_gateway("one").await;
        let second = fake_gateway("two").await;
        routes.inner.write().await.extend([
            (
                "one".to_owned(),
                PublishedInstance {
                    rank: 0,
                    status: InstanceStatus::Running,
                    target: Some(RouteTarget {
                        endpoint: first.0.clone(),
                        token: "token-one".to_owned(),
                    }),
                },
            ),
            (
                "two".to_owned(),
                PublishedInstance {
                    rank: 1,
                    status: InstanceStatus::Running,
                    target: Some(RouteTarget {
                        endpoint: second.0.clone(),
                        token: "token-two".to_owned(),
                    }),
                },
            ),
        ]);
        let port = free_port();
        let access = Access::open(port);
        let login = format!(
            "{}={}",
            access.cookie_name(),
            access.log_in(&pin_of(&access)).unwrap()
        );
        let router = SharedPort::bind(port, routes, access).await.unwrap();

        let first_response = request(router.port(), "one.zdesk.localhost", Some(&login)).await;
        let second_response = request(router.port(), "two.zdesk.localhost", Some(&login)).await;
        assert_eq!(
            body_of(&first_response).lines().next(),
            Some("one"),
            "{first_response}"
        );
        assert_eq!(
            body_of(&second_response).lines().next(),
            Some("two"),
            "{second_response}"
        );
        assert!(
            first_response.contains("zdesk_session=token-one"),
            "the worker got its own token: {first_response}"
        );
        assert!(
            second_response.contains("zdesk_session=token-two"),
            "{second_response}"
        );
        first.1.await.unwrap();
        second.1.await.unwrap();
    }

    /// A browser without a login is asked for the PIN where it is: every origin's
    /// page is the PIN form, and an instance origin gives nothing of the
    /// instance — no API, and never a worker's token.
    #[tokio::test]
    async fn a_browser_without_a_login_is_asked_for_the_pin_where_it_is() {
        let routes = RouteTable::default();
        routes.inner.write().await.insert(
            "one".to_owned(),
            PublishedInstance {
                rank: 0,
                status: InstanceStatus::Running,
                target: Some(RouteTarget {
                    endpoint: transport::endpoint(Path::new("/no/such/instance")),
                    token: "launch-token".to_owned(),
                }),
            },
        );
        // The pages the control plane serves itself speak the TUI's language.
        routes.language.set(Language::ZhTw);
        let port = free_port();
        let router = SharedPort::bind(port, routes, Access::open(port))
            .await
            .unwrap();

        for host in [
            "zdesk.localhost",
            "one.zdesk.localhost",
            "nothing.zdesk.localhost",
        ] {
            for path in ["/", "/display/2?x=1"] {
                let page = get(port, host, path, Some("zdesk_session=launch-token")).await;
                assert!(page.starts_with("HTTP/1.1 200 OK"), "{host}{path}: {page}");
                assert!(
                    page.contains("Content-Type: text/html; charset=utf-8\r\n"),
                    "{host}{path}: {page}"
                );
                assert!(
                    page.contains("<div id=\"root\">"),
                    "the bundle's document: {host}{path}: {page}"
                );
                assert!(
                    page.contains("Cross-Origin-Embedder-Policy: require-corp\r\n"),
                    "isolated as a gateway's: {page}"
                );
                assert!(
                    !page.contains("launch-token") && !page.contains("Set-Cookie"),
                    "{host}{path}: {page}"
                );
                assert!(
                    !page.contains("Location"),
                    "never sent elsewhere: {host}{path}: {page}"
                );
            }
            let status = get(
                port,
                host,
                "/api/auth/status",
                Some("zdesk_session=launch-token"),
            )
            .await;
            assert_eq!(
                body_of(&status),
                "{\"authenticated\":false,\"login\":\"pin\",\"problem\":null}",
                "{host}: {status}"
            );
            let config = get(
                port,
                host,
                "/api/config",
                Some("zdesk_session=launch-token"),
            )
            .await;
            assert!(
                body_of(&config).contains(&format!("\"branding\":\"{DEFAULT_BRANDING}\"")),
                "{host}: {config}"
            );
            assert!(
                body_of(&config).contains("\"language\":\"zh-TW\""),
                "{host}: {config}"
            );
            for path in ["/api/targets", "/api/instances", "/ws", "/ws/audio"] {
                let refused = get(port, host, path, Some("zdesk_session=launch-token")).await;
                assert!(
                    refused.starts_with("HTTP/1.1 401 Unauthorized"),
                    "{host}{path}: {refused}"
                );
                let version = format!("\r\nX-Zdesk-Version: {}\r\n", env!("CARGO_PKG_VERSION"));
                assert!(refused.contains(&version), "{host}{path}: {refused}");
            }
        }
        drop(router);
    }

    /// A bare loopback name is sent to `zdesk.localhost`, keeping the path, and
    /// never shown the PIN form: a login set there would reach every local server.
    #[tokio::test]
    async fn a_bare_loopback_name_is_sent_to_the_masters_own() {
        let port = free_port();
        let router = SharedPort::bind(port, RouteTable::default(), Access::open(port))
            .await
            .unwrap();
        for host in ["localhost", "127.0.0.1", "[::1]"] {
            let response = send(
                port,
                &format!("GET /display/2?x=1 HTTP/1.1\r\nHost: {host}:{port}\r\n\r\n"),
            )
            .await;
            assert!(
                response.starts_with("HTTP/1.1 307 Temporary Redirect"),
                "{host}: {response}"
            );
            assert!(
                response.contains(&format!(
                    "Location: http://zdesk.localhost:{port}/display/2?x=1\r\n"
                )),
                "{host}: {response}"
            );
            assert!(!response.contains("Set-Cookie"), "{host}: {response}");
        }
        drop(router);
    }

    #[test]
    fn a_host_counts_only_at_the_masters_port() {
        assert_eq!(host_at("[::1]:52380", 52380).as_deref(), Some("[::1]"));
        assert_eq!(
            host_at("zdesk.localhost", 80).as_deref(),
            Some("zdesk.localhost")
        );
        for other in [
            "zdesk.localhost",
            "zdesk.localhost:8080",
            "zdesk.localhost:x",
            "[::1]x",
            "::1",
        ] {
            assert_eq!(host_at(other, 52380), None, "{other}");
        }
    }

    /// Only `zdesk.localhost` and its subdomains at the master's own port are
    /// answered, so a tunnel or a forward to another port is refused outright.
    #[tokio::test]
    async fn any_other_host_or_port_is_blocked() {
        let port = free_port();
        let router = SharedPort::bind(port, RouteTable::default(), Access::open(port))
            .await
            .unwrap();
        for host in [
            "example.trycloudflare.com".to_owned(),
            format!("zdesk.localhost.example.com:{port}"),
            format!("evil.localhost:{port}"),
            "zdesk.localhost".to_owned(),
            format!("zdesk.localhost:{}", port.wrapping_add(1)),
            "work.zdesk.localhost:8080".to_owned(),
            "localhost:8080".to_owned(),
        ] {
            let response = send(
                port,
                &format!("GET /api/auth/status HTTP/1.1\r\nHost: {host}\r\n\r\n"),
            )
            .await;
            assert!(
                response.starts_with("HTTP/1.1 403 Forbidden"),
                "{host}: {response}"
            );
            assert!(
                !response.contains("Set-Cookie") && !response.contains("Location"),
                "{host}: {response}"
            );
        }
        drop(router);
    }

    /// The page's PIN logs the browser in, on the landing origin or an instance's,
    /// for the landing origin's domain; a post from another origin is not taken,
    /// and does not count against the PIN.
    #[tokio::test]
    async fn the_pin_logs_a_browser_in_from_its_own_origin_only() {
        let port = free_port();
        let access = Access::open(port);
        let _router = SharedPort::bind(port, RouteTable::default(), access.clone())
            .await
            .unwrap();
        let post = |host: &str, origin: String, pin: &str| {
            let body = format!("{{\"pin\":\"{pin}\"}}");
            format!(
                "POST {PIN_PATH} HTTP/1.1\r\nHost: {host}:{port}\r\nOrigin: {origin}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
        };

        for host in ["zdesk.localhost", "one.zdesk.localhost"] {
            // A PIN logs one browser in, so each host is entered with its own.
            access.generate();
            let pin = pin_of(&access);
            for origin in [
                "http://evil.example".to_owned(),
                format!("http://{host}"),
                format!("http://other.zdesk.localhost:{port}"),
            ] {
                let response = send(port, &post(host, origin.clone(), "000000")).await;
                assert!(
                    response.starts_with("HTTP/1.1 403 Forbidden"),
                    "{host} from {origin}: {response}"
                );
                assert!(response.contains("its own origin"), "{response}");
            }

            let wrong = if pin == "000000" { "000001" } else { "000000" };
            let response = send(port, &post(host, format!("http://{host}:{port}"), wrong)).await;
            assert!(
                response.starts_with("HTTP/1.1 401 Unauthorized"),
                "{host}: {response}"
            );
            let left = MAX_WRONG - 1;
            assert!(
                response.contains(&format!(
                    r#"{{"refusal":{{"kind":"wrong","left":{left}}}}}"#
                )),
                "only this one counted: {host}: {response}"
            );

            let response = send(port, &post(host, format!("http://{host}:{port}"), &pin)).await;
            assert!(
                response.starts_with("HTTP/1.1 200 OK"),
                "{host}: {response}"
            );
            let cookie = response
                .lines()
                .find_map(|line| line.strip_prefix("Set-Cookie: "))
                .expect("a login cookie");
            assert!(
                cookie.starts_with(&format!("zdesk_login_{port}=")),
                "{cookie}"
            );
            assert!(
                cookie.contains("; Domain=zdesk.localhost;")
                    && cookie.contains("; HttpOnly; SameSite=Lax;"),
                "{cookie}"
            );
            let login = cookie.split(';').next().unwrap();

            let again = send(port, &post(host, format!("http://{host}:{port}"), &pin)).await;
            assert!(
                again.starts_with("HTTP/1.1 401 Unauthorized")
                    && again.contains(r#"{"refusal":{"kind":"used"}}"#),
                "{host}: {again}"
            );

            // A browser already in, as a stale tab, is answered as in and leaves
            // the next browser's PIN open.
            access.generate();
            let next = pin_of(&access);
            let stale = post(host, format!("http://{host}:{port}"), &next).replacen(
                "Connection: close\r\n",
                &format!("Cookie: {login}\r\nConnection: close\r\n"),
                1,
            );
            let response = send(port, &stale).await;
            assert!(
                response.starts_with("HTTP/1.1 200 OK") && !response.contains("Set-Cookie"),
                "{host}: {response}"
            );
            assert_eq!(
                pin_of(&access),
                next,
                "the PIN is not used by a browser already in"
            );

            let status = get(port, "zdesk.localhost", "/api/auth/status", Some(login)).await;
            assert!(
                body_of(&status).starts_with("{\"authenticated\":true,\"login\":\"pin\","),
                "{host}: {status}"
            );
            let instances = get(port, "zdesk.localhost", "/api/instances", Some(login)).await;
            assert!(
                instances.starts_with("HTTP/1.1 200 OK") && body_of(&instances) == "[]",
                "{host}: {instances}"
            );
        }
    }

    /// A login, wherever its PIN was entered, lists the instances on the landing
    /// origin and reaches each instance's worker with the worker's token in its
    /// place.
    #[tokio::test]
    async fn a_login_reaches_the_landing_origin_and_every_instance() {
        let routes = RouteTable::default();
        let worker = fake_gateway("one").await;
        routes.inner.write().await.insert(
            "one".to_owned(),
            PublishedInstance {
                rank: 0,
                status: InstanceStatus::Running,
                target: Some(RouteTarget {
                    endpoint: worker.0.clone(),
                    token: "token-one".to_owned(),
                }),
            },
        );
        let port = free_port();
        let access = Access::open(port);
        let login = format!(
            "{}={}",
            access.cookie_name(),
            access.log_in(&pin_of(&access)).unwrap()
        );
        let _router = SharedPort::bind(port, routes, access).await.unwrap();

        let listed = get(port, "zdesk.localhost", "/api/instances", Some(&login)).await;
        assert_eq!(
            body_of(&listed),
            format!(
                "[{{\"name\":\"one\",\"open\":\"http://one.zdesk.localhost:{port}\",\"state\":\"running\"}}]"
            ),
            "{listed}"
        );
        let unknown = get(port, "two.zdesk.localhost", "/", Some(&login)).await;
        assert!(unknown.starts_with("HTTP/1.1 404 Not Found"), "{unknown}");

        let reached = request(port, "one.zdesk.localhost", Some(&login)).await;
        let seen = body_of(&reached);
        assert_eq!(seen.lines().next(), Some("one"), "{reached}");
        assert!(
            seen.contains("Cookie: zdesk_session=token-one\r\n"),
            "{seen}"
        );
        assert!(seen.contains("Connection: close\r\n"), "{seen}");
        worker.1.await.unwrap();
    }

    /// What the master writes in place of an instance's page is in the TUI's
    /// language, as the pages it serves are.
    #[tokio::test]
    async fn a_stopped_instance_is_reported_in_the_tuis_language() {
        let routes = RouteTable::default();
        routes.language.set(Language::ZhCn);
        routes.inner.write().await.insert(
            "one".to_owned(),
            PublishedInstance {
                rank: 0,
                status: InstanceStatus::Stopped,
                target: None,
            },
        );
        let port = free_port();
        let access = Access::open(port);
        let login = format!(
            "{}={}",
            access.cookie_name(),
            access.log_in(&pin_of(&access)).unwrap()
        );
        let _router = SharedPort::bind(port, routes, access).await.unwrap();

        let stopped = get(port, "one.zdesk.localhost", "/", Some(&login)).await;
        assert!(
            stopped.starts_with("HTTP/1.1 503 Service Unavailable"),
            "{stopped}"
        );
        assert_eq!(
            body_of(&stopped),
            "实例 one 已停止；请在 zDesk TUI 中启动它\n",
            "{stopped}"
        );
        let unknown = get(port, "two.zdesk.localhost", "/", Some(&login)).await;
        assert_eq!(body_of(&unknown), "未知的 zDesk 实例\n", "{unknown}");
    }

    /// The language is a setting like the order: read from tui.toml, written
    /// back into it without touching the rest, and asked for while it is absent.
    #[tokio::test]
    async fn the_language_is_chosen_once_and_kept_in_the_settings_file() {
        let temp = tempfile::tempdir().unwrap();
        let mut supervisor = Supervisor::open(temp.path().to_owned(), PathBuf::from("zdesk"))
            .await
            .unwrap();
        // No file, and a file that names none, ask for it first.
        supervisor.reload_settings().await.unwrap();
        assert_eq!(supervisor.language(), None);
        assert!(matches!(
            opening_view(true, supervisor.language()),
            View::Language { first: true, .. }
        ));
        // Settings that cannot be read open the list, which says why.
        assert!(matches!(opening_view(false, None), View::List));
        let path = temp.path().join(SETTINGS_FILE);
        std::fs::write(&path, "# mine\norder = [\"b\", \"a\"] # kept\n").unwrap();
        supervisor.reload_settings().await.unwrap();
        assert_eq!(supervisor.language(), None);
        assert_eq!(supervisor.routes().language.get(), Language::En);

        supervisor.set_language(Language::ZhCn).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            text,
            "# mine\norder = [\"b\", \"a\"] # kept\nlanguage = \"zh-CN\"\n"
        );
        assert_eq!(supervisor.routes().language.get(), Language::ZhCn);
        supervisor.set_language(Language::ZhTw).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            text,
            "# mine\norder = [\"b\", \"a\"] # kept\nlanguage = \"zh-TW\"\n"
        );
        supervisor.reload_settings().await.unwrap();
        assert_eq!(supervisor.language(), Some(Language::ZhTw));
        assert!(matches!(
            opening_view(true, supervisor.language()),
            View::List
        ));
        assert_eq!(supervisor.order, ["b", "a"]);

        // A file saved since the TUI read it is not written over.
        std::fs::write(&path, "language = \"en\"\n").unwrap();
        supervisor.set_language(Language::ZhCn).unwrap_err();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "language = \"en\"\n"
        );

        // Missing, the file is made from the template, its comments kept, and the
        // template's own commented line explains the key.
        std::fs::remove_file(&path).unwrap();
        supervisor.reload_settings().await.unwrap();
        supervisor.set_language(Language::En).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with(SETTINGS_TEMPLATE), "{text}");
        assert!(text.contains("# language = \"en\""), "{text}");
        assert!(text.ends_with("\nlanguage = \"en\"\n"), "{text}");
        assert_eq!(Settings::parse(&text).unwrap().language, Some(Language::En));
        Settings::parse("language = \"zh\"").unwrap_err();
    }

    /// A worker is started speaking the TUI's language.
    #[test]
    fn a_worker_is_handed_the_language() {
        let command = worker_command(
            Path::new("/bin/zdesk"),
            Path::new("/instances/work"),
            Language::ZhTw,
        );
        let args: Vec<_> = command.as_std().get_args().collect();
        assert_eq!(
            args,
            [
                "serve-worker",
                "--instance-dir",
                "/instances/work",
                "--language",
                "zh-TW"
            ]
        );
        // As serve-worker reads it.
        let cli = <crate::cli::Cli as clap::Parser>::try_parse_from(
            std::iter::once("zdesk").chain(args.iter().map(|arg| arg.to_str().unwrap())),
        )
        .unwrap();
        assert!(matches!(
            cli.command,
            crate::cli::Commands::ServeWorker {
                language: Language::ZhTw,
                ..
            }
        ));
    }

    /// A Chinese character takes two columns, so it is clipped and padded by
    /// what it takes on the screen.
    #[test]
    fn wide_characters_are_measured_by_their_columns() {
        assert_eq!(columns("运行中"), 6);
        assert_eq!(columns("› 運行"), 6);
        assert_eq!(clip("執行個體", 5), "執行");
        assert_eq!(clip("執行個體", 8), "執行個體");
        assert_eq!(clip("ab執行", 3), "ab");
        // An emoji presentation sequence takes two columns, though its
        // characters add up to one: what is clipped never takes more than room.
        let smile = "ab\u{263A}\u{FE0F}";
        assert_eq!(columns(smile), 4);
        assert_eq!(clip(smile, 4), smile);
        for room in 0..4 {
            assert!(columns(clip(smile, room)) <= room, "{room}");
        }
        // Drawn with one column left for it, the row and the box around it
        // stay in their width rather than running out of columns to subtract.
        let mut frame = Vec::new();
        spans(
            &mut frame,
            0,
            3,
            &[(smile, None, false), ("c", None, false)],
        )
        .unwrap();
        let mut frame = Vec::new();
        panel(
            &mut frame,
            0,
            7,
            "t",
            &[vec![(smile.to_owned(), None, false)]],
        )
        .unwrap();
        assert_eq!(pad("实例", 6), "实例  ");
        assert_eq!(pad("instance", 6), "instance");

        // A key bar of Chinese words leaves off a pair it has no columns for.
        let mut frame = Vec::new();
        key_bar(&mut frame, 0, 13, &[("s", "启动"), ("x", "停止")]).unwrap();
        let frame = String::from_utf8(frame).unwrap();
        assert!(frame.contains("启动") && !frame.contains("停止"), "{frame}");
        let mut frame = Vec::new();
        key_bar(&mut frame, 0, 14, &[("s", "启动"), ("x", "停止")]).unwrap();
        let frame = String::from_utf8(frame).unwrap();
        assert!(frame.contains("启动") && frame.contains("停止"), "{frame}");
    }

    /// Asked before a language is chosen, the chooser says what it is in all
    /// three; asked again with `L`, in the TUI's own.
    #[test]
    fn the_first_language_question_is_asked_in_every_language() {
        let mut frame = Vec::new();
        render_languages(&mut frame, 100, 24, 1, true).unwrap();
        let frame = String::from_utf8(frame).unwrap();
        for language in Language::ALL {
            assert!(frame.contains(language.label()), "{frame}");
            let question = rust_i18n::t!("tui.language.question", locale = language.id());
            assert!(frame.contains(&*question), "{question}: {frame}");
        }
        assert!(frame.contains("› 简体中文"), "{frame}");
        assert!(
            frame.contains("Choose a language · 选择语言 · 選擇語言"),
            "{frame}"
        );

        let mut frame = Vec::new();
        render_languages(&mut frame, 100, 24, 0, false).unwrap();
        let frame = String::from_utf8(frame).unwrap();
        assert!(frame.contains("› English"), "{frame}");
        assert!(!frame.contains("选择语言"), "{frame}");
    }

    fn pin_of(access: &Access) -> String {
        let PinState::Open { digits, .. } = access.pin() else {
            panic!("a new PIN is open");
        };
        digits
    }

    fn body_of(response: &str) -> &str {
        response.split_once("\r\n\r\n").map_or("", |(_, body)| body)
    }

    /// A port nothing is listening on, found by taking one and letting it go —
    /// `free_port` in `src/server.rs`, for its reason. A test needs a port the rest
    /// of the machine is not using; the control plane needs a port its operator
    /// chose, and asking the kernel for one is not a thing it may do.
    fn free_port() -> u16 {
        std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    }

    /// A meter database the start would refuse, a directory or a file that is
    /// not one, is refused before a running instance would be stopped for it.
    #[test]
    fn a_meter_database_the_start_refuses_is_refused_before_it() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("data")).unwrap();
        std::fs::write(dir.path().join("notes.txt"), "plain text").unwrap();
        let path = dir.path().join("zdesk.toml");
        let target = "[[targets]]\nname = \"w\"\nprotocol = \"vnc\"\nhost = \"h\"\n";
        for (database, says) in [
            ("data", "is a directory"),
            ("notes.txt", "is not a zdesk throughput database"),
        ] {
            std::fs::write(
                &path,
                format!("[meter]\nenabled = true\ndatabase = \"{database}\"\n\n{target}"),
            )
            .unwrap();
            let err = Master::default().key_for(&path).unwrap_err();
            assert!(format!("{err:#}").contains(says), "{err:#}");
        }
    }

    /// The master password is the keychain's, made once: a second control plane
    /// finds the one the first generated, and a config made under another
    /// account's is told as one.
    #[test]
    fn the_master_password_is_generated_once_and_kept_in_the_keychain() {
        let _store = crate::keychain::empty_test_store();
        let mut first = Master::default();
        let generated = first.get().unwrap().clone();
        assert_eq!(generated.as_str().len(), 44, "32 random bytes, base64");
        assert_eq!(first.get().unwrap().as_str(), generated.as_str());
        let mut second = Master::default();
        assert_eq!(second.get().unwrap().as_str(), generated.as_str());
        assert_eq!(
            crate::keychain::load().unwrap().unwrap().as_str(),
            generated.as_str()
        );

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("zdesk.toml");
        let target = "[[targets]]\nname = \"w\"\nprotocol = \"rdp\"\nhost = \"h\"\nusername = \"u\"\npassword_ref = \"w\"\n";
        let foreign = MasterPassword::new("another account's".to_owned()).unwrap();
        let (_, orphan) = Key::create(&foreign).unwrap();
        let value = orphan.encrypt("hunter2").unwrap();
        std::fs::write(&path, format!("{target}[passwords]\nw = \"{value}\"\n")).unwrap();
        let err = second.key_for(&path).unwrap_err();
        assert!(format!("{err:#}").contains("no [master]"), "{err:#}");

        crate::vault::init_file(&path, &foreign).unwrap();
        crate::vault::set_file(&path, "w", "hunter2", &foreign).unwrap();
        let err = second.key_for(&path).unwrap_err();
        assert!(
            format!("{err:#}").contains("another account's master password"),
            "{err:#}"
        );

        std::fs::write(&path, target).unwrap();
        crate::vault::init_file(&path, &generated).unwrap();
        crate::vault::set_file(&path, "w", "hunter2", &generated).unwrap();
        let key = second
            .key_for(&path)
            .unwrap()
            .expect("a config naming passwords has a key");
        let mut file =
            ConfigFile::parse_with(&std::fs::read_to_string(&path).unwrap(), Audience::Worker)
                .unwrap();
        file.unlock(Some(&key)).unwrap();
        assert_eq!(file.targets[0].password, "hunter2");
    }

    /// A master left holding one family of the shared port is not something to
    /// start beside: the browser picks the family, so half its page loads would
    /// reach the old process and its old instance workers.
    #[tokio::test]
    async fn a_port_half_taken_by_an_earlier_master_refuses_the_start() {
        let port = free_port();
        // The earlier master is simulated by holding one family, so a machine with
        // IPv6 off has no half to take: `bind_all` skips `::1` there and the start
        // it would refuse is one that legitimately succeeds. Any other bind error is
        // still the test failing.
        let squatter = match std::net::TcpListener::bind((Ipv6Addr::LOCALHOST, port)) {
            Ok(listener) => listener,
            Err(error) if error.kind() == std::io::ErrorKind::AddrNotAvailable => return,
            Err(error) => panic!("cannot hold the v6 half of {port}: {error}"),
        };

        let Err(error) = SharedPort::bind(port, RouteTable::default(), Access::open(port)).await
        else {
            panic!("the v6 half of this port is already served");
        };
        let text = format!("{error:#}");
        assert!(text.contains("already in use"), "{text}");
        assert!(
            text.contains(&port.to_string()),
            "it must name the port: {text}"
        );

        // And the refusal took nothing: the v4 half it bound on the way through is
        // released, so a retry after stopping the other master works.
        drop(squatter);
        SharedPort::bind(port, RouteTable::default(), Access::open(port))
            .await
            .expect("the refused attempt must not have kept a socket");
    }

    /// The port is typed into a browser, so there is no code path that lets the
    /// kernel choose it — including the one the tests take.
    #[tokio::test]
    async fn an_ephemeral_port_is_not_something_the_control_plane_can_be_asked_for() {
        let Err(error) = SharedPort::bind(0, RouteTable::default(), Access::open(0)).await else {
            panic!("port 0 is a control plane nobody can be told how to reach");
        };
        assert!(
            format!("{error:#}").contains("a browser can be told"),
            "{error:#}"
        );
    }

    /// A worker's endpoint answering one request with `body` and, on the next
    /// lines, the request head it was given, over the transport a real worker
    /// listens on.
    async fn fake_gateway(
        body: &'static str,
    ) -> (String, tokio::task::JoinHandle<()>, tempfile::TempDir) {
        // The instance inside a directory of its own, which takes the
        // instances.lock beside it away with it.
        let directory = tempfile::tempdir().unwrap();
        let instance = directory.path().join("instance");
        std::fs::create_dir(&instance).unwrap();
        let endpoint = transport::endpoint(&instance);
        let claim = super::super::Instance::new(&instance)
            .claim()
            .await
            .unwrap();
        let mut listener = transport::WorkerListener::bind(&endpoint, &claim).unwrap();
        let task = tokio::spawn(async move {
            let _claim = claim;
            let (mut stream, _) = axum::serve::Listener::accept(&mut listener).await;
            let mut request = Vec::new();
            let mut chunk = [0u8; 1024];
            loop {
                let read = stream.read(&mut chunk).await.unwrap();
                request.extend_from_slice(&chunk[..read]);
                if request.windows(4).any(|window| window == b"\r\n\r\n") {
                    break;
                }
            }
            let body = format!("{body}\n{}", String::from_utf8_lossy(&request));
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(response.as_bytes()).await.unwrap();
        });
        (endpoint, task, directory)
    }

    async fn request(port: u16, host: &str, cookie: Option<&str>) -> String {
        get(port, host, "/", cookie).await
    }

    async fn get(port: u16, host: &str, path: &str, cookie: Option<&str>) -> String {
        let cookie = cookie.map_or(String::new(), |cookie| format!("Cookie: {cookie}\r\n"));
        send(
            port,
            &format!(
                "GET {path} HTTP/1.1\r\nHost: {host}:{port}\r\n{cookie}Connection: close\r\n\r\n"
            ),
        )
        .await
    }

    async fn send(port: u16, raw: &str) -> String {
        let mut stream = tokio::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port))
            .await
            .unwrap();
        stream.write_all(raw.as_bytes()).await.unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).await.unwrap();
        response
    }
}
