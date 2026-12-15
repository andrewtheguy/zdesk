//! The command line, as clap derives it, and its help in each [`Language`].
//!
//! The help text is not in doc comments here but in `locales/cli.toml`, keyed by
//! where it is shown: `cli.<subcommand>….about` and `long_about` for a command,
//! `cli.<subcommand>….<arg>.help` and `long_help` for an argument. [`command`]
//! reads them into the derived command, with clap's own headings and the help and
//! version flags, in the language `--lang` asked for. TOML table syntax and
//! `<prefix>` placeholders sit in the help unquoted: backticks would be printed
//! literally on somebody's terminal.

use std::borrow::Cow;
use std::ffi::OsString;
use std::path::PathBuf;

use clap::{Command, CommandFactory, Parser, Subcommand};

use crate::language::Language;

/// The optional cargo features this binary was built with, for `--help` and the log
/// of a starting gateway: the `tui` feature decides whether it accepts `tui`, and
/// `wlshare` whether it takes a `wlshare` target, and nothing else about the binary
/// says so. Not in `--version`, which packaging compares to the release's.
pub const FEATURES: &[&str] = &[
    #[cfg(feature = "tui")]
    "tui",
    #[cfg(feature = "wlshare")]
    "wlshare",
];

/// [`FEATURES`] as a terminal and the log spell them.
pub fn features_line() -> String {
    if FEATURES.is_empty() {
        "none".to_owned()
    } else {
        FEATURES.join(", ")
    }
}

/// The line atop every English help that tells a Chinese reader how to get theirs.
/// The same in every language, so it is not in the tables.
const CHINESE_HINT: &str = "中文说明：--lang zh-CN · 中文說明：--lang zh-TW";

#[derive(Parser)]
#[command(name = "zdesk", version)]
pub struct Cli {
    // The language of the help, and of nothing else: the browser page and the
    // TUI take theirs from their config.
    #[arg(long, global = true, value_name = "LANG", default_value_t)]
    pub lang: Language,

    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Subcommand)]
pub enum Commands {
    Serve {
        #[arg(short, long)]
        config: Option<PathBuf>,

        #[arg(short, long, env = "ZDESK_LISTEN")]
        listen: Option<String>,
    },

    #[cfg(feature = "tui")]
    Tui {
        #[arg(
            long,
            env = "ZDESK_TUI_PORT",
            default_value_t = crate::config::DEFAULT_PORT,
            value_parser = clap::value_parser!(u16).range(1..),
        )]
        port: u16,

        #[arg(long)]
        instances_dir: Option<PathBuf>,
    },

    /// Start one managed worker on its private endpoint — <instance-dir>/gateway.sock,
    /// or a named pipe on Windows — printing the endpoint and launch token on stdout
    /// for the TUI that started it. Hidden, so its help is not translated.
    ///
    /// Not for interactive use. It serves the one client it was started by, reads
    /// only <instance-dir>/zdesk.toml, and stops when its stdin closes — which
    /// is how it dies with its manager.
    #[cfg(feature = "tui")]
    #[command(hide = true)]
    ServeWorker {
        /// The managed instance directory. Nothing outside it is read.
        #[arg(long)]
        instance_dir: PathBuf,

        /// The language of the worker's browser page: the TUI's own, since an
        /// instance's config has no [server] to say one.
        #[arg(long, default_value_t)]
        language: Language,
    },

    CheckConfig {
        #[arg(short, long)]
        config: Option<PathBuf>,
        #[cfg(feature = "tui")]
        #[arg(long)]
        worker: bool,
    },

    Password {
        #[command(subcommand)]
        action: PasswordAction,
    },
}

#[derive(Subcommand)]
pub enum PasswordAction {
    Master {
        #[command(subcommand)]
        action: MasterAction,
    },
    Encrypt {
        #[arg(short, long)]
        config: Option<PathBuf>,
    },
    Hash {
        #[arg(short, long)]
        config: Option<PathBuf>,
    },
    AuthSecret {
        #[arg(short, long)]
        config: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
pub enum MasterAction {
    Show {
        #[arg(short, long)]
        config: Option<PathBuf>,
    },
    Create {
        #[arg(short, long)]
        config: Option<PathBuf>,
        #[arg(long)]
        force: bool,
    },
}

/// The language `--lang` asks for, read ahead of clap: clap prints the help while
/// it parses, so the help has to be in that language before it does. A value that
/// names no language is left for clap to refuse.
pub fn requested_language<I: IntoIterator<Item = OsString>>(args: I) -> Language {
    let mut args = args.into_iter().skip(1);
    while let Some(arg) = args.next() {
        let Some(arg) = arg.to_str() else { continue };
        if arg == "--" {
            break;
        }
        let value = if arg == "--lang" {
            args.next()
        } else if let Some(value) = arg.strip_prefix("--lang=") {
            Some(value.into())
        } else {
            continue;
        };
        return value
            .and_then(|v| v.to_str().and_then(Language::from_id))
            .unwrap_or_default();
    }
    Language::default()
}

/// The command line with its help in `language`.
pub fn command(language: Language) -> Command {
    let mut command = Cli::command();
    // Built first, so clap's own help and version flags and its help subcommand
    // are there to be translated too.
    command.build();
    localize(command, "cli", language)
        .after_help(text(language, "cli.features").replace("%{features}", &features_line()))
}

/// The text of `key`, or the key itself where there is none, which a test catches.
fn text(language: Language, key: &str) -> String {
    optional(language, key).unwrap_or_else(|| key.to_owned())
}

fn optional(language: Language, key: &str) -> Option<String> {
    crate::_rust_i18n_try_translate(language.id(), key).map(Cow::into_owned)
}

fn localize(command: Command, key: &str, language: Language) -> Command {
    let long_about = optional(language, &format!("{key}.long_about"));
    let long_helps: Vec<(String, String)> = command
        .get_arguments()
        .filter_map(|arg| {
            let id = arg.get_id().as_str();
            optional(language, &format!("{key}.{id}.long_help")).map(|long| (id.to_owned(), long))
        })
        .collect();
    // Whether `-h` and `--help` differ here, which clap's own help flag says.
    let long_help = long_about.is_some() || !long_helps.is_empty();

    let mut command = command.about(text(language, &format!("{key}.about")));
    if let Some(long) = long_about {
        command = command.long_about(long);
    }
    if language == Language::En {
        command = command.before_help(CHINESE_HINT);
    } else {
        // clap's own heading is English; the table's carries its own colon.
        let usage = *command.get_styles().get_usage();
        command = command.help_template(format!(
            "{{before-help}}{{about-with-newline}}\n{usage}{}{usage:#}{{usage}}\n\n{{all-args}}{{after-help}}",
            text(language, "cli.heading.usage")
        ));
    }

    let options = text(language, "cli.heading.options");
    let arguments = text(language, "cli.heading.arguments");
    // In place: `mut_arg` would move the argument to the end, behind the lookup
    // clap built for the command, and `-h` would print the version.
    command = command.mut_args(|arg| {
        if arg.is_hide_set() {
            return arg;
        }
        let id = arg.get_id().as_str().to_owned();
        let heading = if arg.is_positional() {
            arguments.clone()
        } else {
            options.clone()
        };
        let arg = arg.help_heading(heading);
        match id.as_str() {
            "help" if long_help => arg
                .help(text(language, "cli.flag.help_more"))
                .long_help(text(language, "cli.flag.help_summary")),
            "help" => arg.help(text(language, "cli.flag.help")),
            "version" => arg.help(text(language, "cli.flag.version")),
            // Its help names the three, in each language.
            "lang" => arg
                .help(text(language, "cli.lang.help"))
                .hide_default_value(true)
                .hide_possible_values(true),
            id => {
                let arg = arg.help(text(language, &format!("{key}.{id}.help")));
                match long_helps.iter().find(|(with, _)| with == id) {
                    Some((_, long)) => arg.long_help(long.clone()),
                    None => arg,
                }
            }
        }
    });

    if command.has_subcommands() {
        command = command
            .subcommand_help_heading(text(language, "cli.heading.commands"))
            .mut_subcommands(|sub| {
                if sub.is_hide_set() {
                    sub
                } else if sub.get_name() == "help" {
                    // clap's own: its subtree is a copy of this one for
                    // completions, and only its line in the list is shown.
                    sub.about(text(language, "cli.help_command.about"))
                } else {
                    let name = sub.get_name().to_owned();
                    localize(sub, &format!("{key}.{name}"), language)
                }
            });
    }
    command
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::{
        Cli, Commands, FEATURES, Language, MasterAction, PasswordAction, command, features_line,
        requested_language,
    };

    #[test]
    fn help_names_the_features_and_version_does_not() {
        let mut command = command(Language::En);
        let help = command.render_help().to_string();
        assert!(
            help.trim_end()
                .ends_with(&format!("Features: {}", features_line())),
            "{help}"
        );
        assert_eq!(FEATURES.contains(&"tui"), cfg!(feature = "tui"));
        assert_eq!(
            command.render_version(),
            format!("zdesk {}\n", env!("CARGO_PKG_VERSION"))
        );
    }

    #[test]
    fn serve_parses_config() {
        let cli = Cli::try_parse_from(["zdesk", "serve", "-c", "/etc/x.toml"]).unwrap();
        let Commands::Serve { config, .. } = cli.command else {
            panic!("expected the serve subcommand");
        };
        assert_eq!(config.as_deref(), Some(std::path::Path::new("/etc/x.toml")));
    }

    #[test]
    fn serve_config_is_optional() {
        let cli = Cli::try_parse_from(["zdesk", "serve"]).unwrap();
        let Commands::Serve { config, listen } = cli.command else {
            panic!("expected the serve subcommand");
        };
        assert!(config.is_none());
        assert!(listen.is_none(), "unset means the config file decides");
    }

    /// The listen address is one value on the command line as it is one key in
    /// the file: there is no `--host`/`--port` pair to disagree with each other.
    #[test]
    fn serve_takes_one_listen_address() {
        for argv in [
            vec!["zdesk", "serve", "--listen", "0.0.0.0:8080"],
            vec!["zdesk", "serve", "-l", "0.0.0.0:8080"],
        ] {
            let cli = Cli::try_parse_from(&argv).unwrap();
            let Commands::Serve { listen, .. } = cli.command else {
                panic!("expected the serve subcommand");
            };
            assert_eq!(listen.as_deref(), Some("0.0.0.0:8080"));
        }
        for gone in ["--host", "--port"] {
            assert!(
                Cli::try_parse_from(["zdesk", "serve", gone, "x"]).is_err(),
                "{gone} is half an address: the listen address is one option"
            );
        }
    }

    #[test]
    fn serve_rejects_the_removed_target_selector() {
        // Target selection is browser-side now: --target is gone.
        assert!(Cli::try_parse_from(["zdesk", "serve", "--target", "win"]).is_err());
    }

    /// The managed worker takes the one path only its supervisor knows — the
    /// instance it owns — and nothing else: the endpoint and secret are the
    /// gateway's to decide, and the SPA is in the binary.
    #[cfg(feature = "tui")]
    #[test]
    fn serve_worker_takes_the_one_path_the_launcher_knows() {
        let cli = Cli::try_parse_from(["zdesk", "serve-worker", "--instance-dir", "/i"]).unwrap();
        let Commands::ServeWorker { instance_dir, .. } = cli.command else {
            panic!("expected the serve-worker subcommand");
        };
        assert_eq!(instance_dir, std::path::Path::new("/i"));

        assert!(
            Cli::try_parse_from(["zdesk", "serve-worker"]).is_err(),
            "the instance directory has no default: the launcher names it"
        );
        for rejected in ["--port", "--gateway", "--token", "--web-root"] {
            assert!(
                Cli::try_parse_from([
                    "zdesk",
                    "serve-worker",
                    "--instance-dir",
                    "/i",
                    rejected,
                    "x"
                ])
                .is_err(),
                "{rejected} is not the launcher's to pass"
            );
        }
    }

    /// The shared port is `serve`'s: a default in the binary, an override on the
    /// command line or in the environment, and never a port the kernel picked —
    /// a browser is told this number.
    #[cfg(feature = "tui")]
    #[test]
    fn the_tui_port_defaults_and_refuses_an_ephemeral_one() {
        let cli = Cli::try_parse_from(["zdesk", "tui"]).expect("the port has a default");
        let Commands::Tui { port, .. } = cli.command else {
            panic!("expected the tui subcommand");
        };
        assert_eq!(port, crate::config::DEFAULT_PORT);
        assert!(
            Cli::try_parse_from(["zdesk", "tui", "--port", "0"]).is_err(),
            "0 is the kernel's choice, and nobody can be told it"
        );
    }

    #[cfg(feature = "tui")]
    #[test]
    fn tui_takes_its_port_and_instances_dir() {
        let cli = Cli::try_parse_from([
            "zdesk",
            "tui",
            "--port",
            "52380",
            "--instances-dir",
            "/instances",
        ])
        .unwrap();
        let Commands::Tui {
            port,
            instances_dir,
        } = cli.command
        else {
            panic!("expected the tui subcommand");
        };
        assert_eq!(port, 52380);
        assert_eq!(
            instances_dir.as_deref(),
            Some(std::path::Path::new("/instances"))
        );
        assert!(
            Cli::try_parse_from(["zdesk", "tui", "--web-root", "/web"]).is_err(),
            "the SPA is in the binary; there is no web root to name"
        );
    }

    /// `password master` is two commands, and only `create` replaces a file,
    /// when told to.
    #[test]
    fn password_master_shows_or_creates_and_forces_only_on_request() {
        assert!(
            Cli::try_parse_from(["zdesk", "password", "master"]).is_err(),
            "show or create"
        );
        let master = |args: &[&str]| {
            let cli =
                Cli::try_parse_from([&["zdesk", "password", "master"], args].concat()).unwrap();
            let Commands::Password {
                action: PasswordAction::Master { action },
            } = cli.command
            else {
                panic!("expected password master");
            };
            action
        };
        assert!(matches!(
            master(&["show", "-c", "z.toml"]),
            MasterAction::Show { config: Some(_) }
        ));
        assert!(matches!(
            master(&["create"]),
            MasterAction::Create {
                config: None,
                force: false
            }
        ));
        assert!(matches!(
            master(&["create", "--force"]),
            MasterAction::Create { force: true, .. }
        ));
        assert!(Cli::try_parse_from(["zdesk", "password", "master", "show", "--force"]).is_err());
    }

    #[cfg(feature = "tui")]
    #[test]
    fn check_config_reads_stdin_by_default_and_takes_an_audience() {
        let cli = Cli::try_parse_from(["zdesk", "check-config"]).unwrap();
        let Commands::CheckConfig { config, worker } = cli.command else {
            panic!("expected the check-config subcommand");
        };
        assert!(
            config.is_none(),
            "stdin, which is what an unsaved editor has"
        );
        assert!(!worker, "a served gateway's rules unless asked otherwise");

        let cli = Cli::try_parse_from(["zdesk", "check-config", "--worker", "-c", "/i/zdesk.toml"])
            .unwrap();
        let Commands::CheckConfig { config, worker } = cli.command else {
            panic!("expected the check-config subcommand");
        };
        assert_eq!(
            config.as_deref(),
            Some(std::path::Path::new("/i/zdesk.toml"))
        );
        assert!(worker);
    }

    #[cfg(not(feature = "tui"))]
    #[test]
    fn worker_cli_is_absent_without_the_feature() {
        assert!(Cli::try_parse_from(["zdesk", "serve-worker"]).is_err());
        assert!(Cli::try_parse_from(["zdesk", "tui", "--port", "52380"]).is_err());
        assert!(Cli::try_parse_from(["zdesk", "check-config", "--worker"]).is_err());

        let cli = Cli::try_parse_from(["zdesk", "check-config"]).unwrap();
        let Commands::CheckConfig { config } = cli.command else {
            panic!("expected the check-config subcommand");
        };
        assert!(config.is_none());
    }

    /// `--lang` is found wherever it stands, either spelling, and only before a
    /// `--`; anything that names no language leaves the help English for clap to
    /// refuse the value.
    #[test]
    fn the_help_language_is_read_ahead_of_clap() {
        let lang = |argv: &[&str]| requested_language(argv.iter().map(Into::into));
        assert_eq!(lang(&["zdesk", "--help"]), Language::En);
        assert_eq!(
            lang(&["zdesk", "--lang", "zh-TW", "--help"]),
            Language::ZhTw
        );
        assert_eq!(
            lang(&["zdesk", "serve", "--help", "--lang=zh-CN"]),
            Language::ZhCn
        );
        assert_eq!(lang(&["zdesk", "--lang", "fr", "--help"]), Language::En);
        assert_eq!(lang(&["zdesk", "--lang"]), Language::En);
        assert_eq!(lang(&["zdesk", "--", "--lang", "zh-CN"]), Language::En);
        assert!(
            command(Language::En)
                .try_get_matches_from(["zdesk", "--lang", "fr", "serve"])
                .is_err()
        );
        let matches = command(Language::En)
            .try_get_matches_from(["zdesk", "serve", "--lang", "zh-TW"])
            .unwrap();
        let cli = <Cli as clap::FromArgMatches>::from_arg_matches(&matches).unwrap();
        assert_eq!(cli.lang, Language::ZhTw);
    }

    /// Every command's help, short and long, in every language, is all table text:
    /// a key the tables lack would print as itself, `cli.…`.
    #[test]
    fn every_help_is_in_every_language() {
        fn walk(command: &mut clap::Command, path: &mut Vec<String>, seen: &mut usize) {
            if command.is_hide_set() || command.get_name() == "help" && !path.is_empty() {
                return;
            }
            *seen += 1;
            for help in [command.render_help(), command.render_long_help()] {
                let help = help.to_string();
                assert!(!help.contains("cli."), "{path:?}:\n{help}");
                assert!(help.trim_end().len() > 20, "{path:?}:\n{help}");
            }
            for sub in command.get_subcommands_mut() {
                path.push(sub.get_name().to_owned());
                walk(sub, path, seen);
                path.pop();
            }
        }
        for language in Language::ALL {
            let mut seen = 0;
            walk(&mut command(language), &mut Vec::new(), &mut seen);
            assert!(seen >= 8, "{language}: {seen} commands");
        }
        let english = command(Language::En).render_help().to_string();
        assert!(english.contains(super::CHINESE_HINT), "{english}");
        assert!(english.contains("Usage:"), "{english}");
        let chinese = command(Language::ZhTw).render_help().to_string();
        assert!(!chinese.contains(super::CHINESE_HINT), "{chinese}");
        assert!(!chinese.contains("Usage:"), "{chinese}");
        assert!(!chinese.contains("Options:"), "{chinese}");
    }
}
