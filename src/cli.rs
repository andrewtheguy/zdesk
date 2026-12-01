//! The command line, as clap derives it.
//!
//! Every doc comment below is also this binary's `--help` text, which is why TOML
//! table syntax and `<prefix>` placeholders sit in them unquoted: backticks would be
//! printed literally on somebody's terminal. rustdoc reads `[server]` as a link and
//! `<prefix>` as an HTML tag and complains about both, so its two lints are off here
//! rather than the help text being bent to suit a renderer nobody reads it in.
#![allow(rustdoc::broken_intra_doc_links, rustdoc::invalid_html_tags)]

use std::path::PathBuf;

use clap::{Parser, Subcommand};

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

#[derive(Parser)]
#[command(
    name = "zdesk",
    version,
    about = "Single-user browser remote desktop gateway",
    after_help = format!("Features: {}", features_line())
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Subcommand)]
pub enum Commands {
    /// Start the web server. Every [[targets]] profile is served; the browser
    /// picks one after login (there is no --target selector).
    Serve {
        /// TOML config file (default: the installed global config; required
        /// when running from a checkout)
        #[arg(short, long)]
        config: Option<PathBuf>,

        /// Address to listen on — overrides [server].listen (default:
        /// 127.0.0.1:52380). Either host:port, bracketing an IPv6 literal
        /// ([::1]:52380), or unix:<path> for a socket a local reverse proxy
        /// connects to. A browser needs the host:port form
        #[arg(short, long, env = "ZDESK_LISTEN")]
        listen: Option<String>,
    },

    /// Run the local multi-instance control plane. The TUI supervises one gateway
    /// process per instance and serves every instance through one loopback port at
    /// <instance>.zdesk.localhost.
    #[cfg(feature = "tui")]
    Tui {
        /// Loopback port shared by zdesk.localhost and every instance
        /// subdomain (default: 52380, the same port `serve` listens on — they
        /// are two ways to serve, never two servers)
        #[arg(
            long,
            env = "ZDESK_TUI_PORT",
            default_value_t = crate::config::DEFAULT_PORT,
            value_parser = clap::value_parser!(u16).range(1..),
        )]
        port: u16,

        /// Directory whose immediate subdirectories are zdesk instances
        #[arg(long)]
        instances_dir: Option<PathBuf>,
    },

    /// Start one managed worker on its private endpoint — <instance-dir>/gateway.sock,
    /// or a named pipe on Windows — printing the endpoint and launch token on stdout
    /// for the TUI that started it.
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
    },

    /// Check a config file and say what is wrong with it, without starting
    /// anything. Reads stdin unless --config names a file.
    ///
    /// An instance manager can use this before saving so its editor accepts
    /// exactly what the gateway accepts.
    CheckConfig {
        /// The file to check (default: read the config from stdin)
        #[arg(short, long)]
        config: Option<PathBuf>,
        /// Apply managed-instance rules instead of a served gateway's: no
        /// [server] block, and no targets configured yet is not an error
        #[cfg(feature = "tui")]
        #[arg(long)]
        worker: bool,
    },

    /// Hash the web login's password and encrypt the targets', printing what to
    /// paste: the login's as [server].site_passwd_hash, and each target's under
    /// [passwords], by the name its password_ref or vnc_password_ref gives.
    ///
    /// The master password is the config's [server].master_password_file when
    /// it names one, else asked for here; `password master create` writes that
    /// file. The TUI writes its instances' configs itself, from a target's
    /// password ref row on its configure screen (e), under the keychain's
    /// master password.
    Password {
        #[command(subcommand)]
        action: PasswordAction,
    },
}

#[derive(Subcommand)]
pub enum PasswordAction {
    /// Make the master password, or print a [master] block under it, to paste
    /// into a config before its [passwords]. A served gateway reads the master
    /// password from the file its [server].master_password_file names
    Master {
        #[command(subcommand)]
        action: MasterAction,
    },
    /// Print a target's password encrypted under the config's [master], to paste
    /// under its [passwords] as NAME = "…", NAME being what a target's
    /// password_ref or vnc_password_ref says. Prompts for it (twice on a
    /// terminal; one line when piped)
    Encrypt {
        /// The config whose [master] to encrypt under; nothing in it is changed
        /// (default: the installed global config)
        #[arg(short, long)]
        config: Option<PathBuf>,
    },
    /// Print the web login's password as a bcrypt hash encrypted under the
    /// config's [master], to paste as [server].site_passwd_hash = "…". Prompts
    /// for it (twice on a terminal; one line when piped); it must be 8 characters
    /// to 71 bytes
    Hash {
        /// The config whose [master] to hash under; nothing in it is changed
        /// (default: the installed global config)
        #[arg(short, long)]
        config: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
pub enum MasterAction {
    /// Print a new [master] block under the master password already in the
    /// config's [server].master_password_file, for another config made under
    /// the same one
    Show {
        /// A config whose [server].master_password_file holds the master
        /// password; nothing in it is changed (default: the installed global
        /// config)
        #[arg(short, long)]
        config: Option<PathBuf>,
    },
    /// Ask for a new master password (twice on a terminal; one line when
    /// piped), write it to the config's [server].master_password_file,
    /// readable by this user alone, and print the [master] block under it. A
    /// config naming no such file gets the block alone
    Create {
        /// A config whose [server].master_password_file is to hold the master
        /// password; nothing in the config is changed (default: the installed
        /// global config, when there is one)
        #[arg(short, long)]
        config: Option<PathBuf>,
        /// Replace a master password file that already exists. Every value
        /// encrypted under the master password it held stops opening
        #[arg(long)]
        force: bool,
    },
}

#[cfg(test)]
mod tests {
    use clap::{CommandFactory, Parser};

    use super::{Cli, Commands, FEATURES, MasterAction, PasswordAction, features_line};

    #[test]
    fn help_names_the_features_and_version_does_not() {
        let mut command = Cli::command();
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
        let Commands::ServeWorker { instance_dir } = cli.command else {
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
}
