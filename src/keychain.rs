//! The TUI's master password in the account's credential store.
//!
//! One entry per OS account — service `zdesk`, account `master` — opens every
//! local instance's config (see [`crate::vault`]): the Keychain on macOS,
//! Credential Manager on Windows, the Secret Service (GNOME Keyring, KWallet) on
//! Linux. Only the TUI reads it, so it is part of `tui`: a served
//! gateway and `zdesk password` take theirs from a file or the terminal.
//!
//! A store can be there and still not answer: Credential Manager refuses a network
//! logon (ssh) with `ERROR_NO_SUCH_LOGON_SESSION`, a locked macOS keychain refuses
//! a session that cannot show its unlock dialog, and a headless Linux has no Secret
//! Service at all. [`load`] tells that apart from an empty store, so whoever asked
//! can say why and what to do instead.
//!
//! `ZDESK_KEYCHAIN=mock` puts the process on keyring-core's in-memory store
//! instead, as `cargo test` always is: for an end-to-end test or a QA run of
//! `zdesk tui` on a machine whose store would answer with a system prompt, which
//! an unsigned build meets again after every rebuild. The master password is then
//! generated at start and gone at exit, so a password set in one such run does not
//! open in the next. It never reads or writes the account's store.

use std::ffi::OsStr;

use anyhow::Context as _;

use crate::vault::MasterPassword;

const SERVICE: &str = "zdesk";
const ACCOUNT: &str = "master";
/// The variable that, set to `mock`, keeps the master password in memory.
pub const MOCK_ENV: &str = "ZDESK_KEYCHAIN";

/// Whether this process keeps its master password in memory rather than in the
/// account's store: always under `cargo test`, and when `ZDESK_KEYCHAIN=mock`.
/// Any other value is refused rather than read as the real store.
pub fn mocked() -> anyhow::Result<bool> {
    if cfg!(test) {
        return Ok(true);
    }
    mock_value(std::env::var_os(MOCK_ENV).as_deref())
}

fn mock_value(value: Option<&OsStr>) -> anyhow::Result<bool> {
    match value {
        None => Ok(false),
        Some(value) if value == "mock" => Ok(true),
        Some(value) => {
            anyhow::bail!(
                "{}",
                rust_i18n::t!(
                    "tui.keychain.mock_value",
                    variable = MOCK_ENV,
                    value = format!("{value:?}")
                )
            )
        }
    }
}

/// The master password the store keeps: `Ok(None)` when it keeps none, an error
/// when there is no store to ask or it would not answer.
pub fn load() -> anyhow::Result<Option<MasterPassword>> {
    match entry()?.get_password() {
        Ok(password) => MasterPassword::new(password)
            .map(Some)
            .with_context(|| rust_i18n::t!("tui.keychain.empty").into_owned()),
        Err(keyring_core::Error::NoEntry) => Ok(None),
        Err(error) => {
            Err(error).with_context(|| rust_i18n::t!("tui.keychain.cannot_read").into_owned())
        }
    }
}

/// Keep `master` as the account's master password, replacing any kept before.
pub fn save(master: &MasterPassword) -> anyhow::Result<()> {
    entry()?
        .set_password(master.as_str())
        .with_context(|| rust_i18n::t!("tui.keychain.cannot_write").into_owned())
}

fn entry() -> anyhow::Result<keyring_core::Entry> {
    init_store()?;
    keyring_core::Entry::new(SERVICE, ACCOUNT)
        .with_context(|| rust_i18n::t!("tui.keychain.cannot_name").into_owned())
}

/// Install the store, once it installs: a store that would not install — a
/// Secret Service not yet up — is tried again by the next caller, so the TUI's
/// read at start does not decide for the rest of the run.
///
/// Under test, or [`mocked`], it is keyring-core's in-memory mock, never the
/// machine's own store: a locked keychain or Secret Service answers a write with an
/// unlock dialog, which hangs an unattended run, and a test has no business in the
/// developer's store.
fn init_store() -> anyhow::Result<()> {
    static INSTALLED: std::sync::Mutex<bool> = std::sync::Mutex::new(false);
    let mut installed = INSTALLED.lock().unwrap();
    if !*installed {
        if mocked()? {
            keyring_core::set_default_store(
                keyring_core::mock::Store::new()
                    .with_context(|| rust_i18n::t!("tui.keychain.no_mock").into_owned())?,
            );
        } else {
            native_store().map_err(|error| {
                anyhow::anyhow!("{}", rust_i18n::t!("tui.keychain.none", error = error))
            })?;
        }
        *installed = true;
    }
    Ok(())
}

fn native_store() -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let store = apple_native_keyring_store::keychain::Store::new();
    #[cfg(target_os = "windows")]
    let store = windows_native_keyring_store::Store::new();
    #[cfg(target_os = "linux")]
    let store = zbus_secret_service_keyring_store::Store::new();
    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    return Err(rust_i18n::t!("tui.keychain.unsupported").into_owned());
    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    {
        keyring_core::set_default_store(store.map_err(|error| error.to_string())?);
        Ok(())
    }
}

/// The mock store, emptied, held for one test at a time: every test in this
/// binary shares the one process-wide store, so two that write the master entry
/// would see each other's.
#[cfg(test)]
pub(crate) fn empty_test_store() -> std::sync::MutexGuard<'static, ()> {
    static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    match entry().unwrap().delete_credential() {
        Ok(()) | Err(keyring_core::Error::NoEntry) => {}
        Err(error) => panic!("cannot empty the mock store: {error}"),
    }
    guard
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Round-trips a throwaway entry through the machine's real store, under an
    /// account of its own so the master password kept there is never touched.
    ///
    /// Ignored because it writes the real store, and because only a desktop
    /// session's store answers: run it there (macsandbox on a Mac, a logged-on
    /// account on Windows, a Linux desktop with GNOME Keyring or KWallet).
    #[test]
    #[ignore = "writes the machine's real keychain; run from a desktop session"]
    fn the_real_store_round_trips_a_throwaway_entry() {
        /// Deletes the entry however the test ends.
        struct Cleanup(keyring_core::Entry);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = self.0.delete_credential();
            }
        }

        // Not `init_store`: under test that is the mock, and this is the real one.
        native_store().expect("a native store");
        let vendor = keyring_core::get_default_store().unwrap().vendor();
        assert!(!vendor.contains("Mock"), "{vendor}");
        let account = format!("test-{}", std::process::id());
        let entry = keyring_core::Entry::new(SERVICE, &account).unwrap();
        entry
            .set_password("correct horse battery staple")
            .expect("write the real store");
        let cleanup = Cleanup(entry);
        assert_eq!(
            cleanup.0.get_password().unwrap(),
            "correct horse battery staple"
        );
        cleanup
            .0
            .delete_credential()
            .expect("delete from the real store");
        assert!(matches!(
            cleanup.0.get_password(),
            Err(keyring_core::Error::NoEntry)
        ));
        eprintln!("round-tripped through {vendor}");
    }

    /// `ZDESK_KEYCHAIN` takes `mock` or nothing: a typo is not the real store.
    #[test]
    fn the_mock_is_asked_for_by_name_only() {
        assert!(!mock_value(None).unwrap());
        assert!(mock_value(Some(OsStr::new("mock"))).unwrap());
        for wrong in ["", "Mock", "memory", "1"] {
            let error = mock_value(Some(OsStr::new(wrong))).unwrap_err();
            assert!(
                format!("{error:#}").contains("only value it takes"),
                "{wrong:?}: {error:#}"
            );
        }
    }

    /// The guard for every test in this binary: the store a test reaches is the
    /// mock, and a round trip through it works.
    #[test]
    fn tests_reach_the_mock_store_and_round_trip() {
        let _store = empty_test_store();
        init_store().unwrap();
        let vendor = keyring_core::get_default_store().unwrap().vendor();
        assert!(
            vendor.contains("Mock"),
            "tests must not reach a real store, got {vendor}"
        );
        save(&MasterPassword::new("in memory only".to_owned()).unwrap()).unwrap();
        assert_eq!(load().unwrap().unwrap().as_str(), "in memory only");
    }
}
