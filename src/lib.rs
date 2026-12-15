//! zDesk — a single-user browser remote desktop gateway.
//!
//! The library exposes the pieces the binary wires together and that the
//! integration tests exercise at the protocol level. See docs/architecture.md.

// The string tables, locales/*.toml, for `t!` anywhere in the crate. See
// [`language`].
rust_i18n::i18n!("locales", fallback = "en");

pub mod aac_eld;
pub mod assets;
pub mod audio;
pub mod auth;
pub mod camera;
pub mod cli;
pub mod combined;
pub mod config;
pub mod encode;
pub mod engine;
pub mod error;
pub mod feedback;
pub mod h264;
#[cfg(feature = "wlshare")]
pub mod hevc;
pub mod hevc_wasm;
#[cfg(feature = "tui")]
pub mod keychain;
pub mod keymap;
pub mod language;
pub mod mic;
pub mod opus_stream;
pub mod pcm48;
#[cfg(feature = "wlshare")]
pub mod planes;
pub mod protocol;
pub mod rdp;
pub mod rdp_camera;
pub mod rdp_client;
pub mod rdp_clipboard;
pub mod rdp_mic;
pub mod server;
pub mod session;
pub mod shadow;
pub mod throughput;
pub mod tiles;
pub mod vault;
pub mod video;
pub mod vnc;
pub mod vnc_apple;
pub mod vnc_apple_clipboard;
pub mod vnc_apple_media;
pub mod vnc_audio;
#[cfg(feature = "wlshare")]
pub mod vnc_camera;
pub mod vnc_clipboard;
pub mod vnc_encodings;
#[cfg(feature = "wlshare")]
pub mod vnc_layout;
#[cfg(feature = "wlshare")]
pub mod vnc_mic;
pub mod vnc_record;
pub mod vnc_rsa_aes;
#[cfg(feature = "wlshare")]
pub mod wire;
#[cfg(feature = "tui")]
pub mod worker;
pub mod ws;
