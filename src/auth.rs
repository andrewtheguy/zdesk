//! Who may talk to this gateway: the web login for a browser, or one minted
//! token for the client a worker was started by.
//!
//! A process has exactly one of them ([`GatewayAuth`], chosen at startup), which
//! is what keeps each mode free of the other's machinery.
//!
//! **The login.** `[server].site_username` names the one user, and
//! `[server].site_passwd_hash` holds a bcrypt hash of that user's password, as
//! htpasswd keeps one, encrypted at rest under the config's master key (see
//! [`crate::vault`]). `/api/auth/login` verifies a
//! username/password pair against them and mints a session token, and everything
//! guarded (the rest of `/api/*`, `/ws`) requires that token in the cookie.
//! Sessions live in memory only — a server restart logs every browser out,
//! which is fine for a single-user program.
//!
//! **The token.** `zdesk serve-worker` has no user to ask and nowhere to keep
//! a credential: it is started for one managed browser instance. So it mints an
//! [`WorkerToken`], hands it to its parent down a pipe (see [`crate::worker`]),
//! and takes it in the same `zdesk_session` cookie a login would have set. The
//! token is not a browser's way in: the browser logs in to the parent control
//! plane with the PIN its TUI shows, and the control plane adds the token to each
//! request it forwards, `/api/*` and the WebSocket upgrades alike. Such a gateway
//! still refuses `/api/auth/login` and `/api/auth/logout`: there is no credential
//! to check and no session to end.
//!
//! **The secret header.** A served gateway can leave its login to the proxy in
//! front of it instead, one that signs its user in through an identity provider.
//! `[server].auth_secret_hash` holds the SHA-256 of a secret that proxy adds to
//! every request in [`SECRET_HEADER`], sealed as the password's hash is. Every
//! request but the liveness probe must carry it, and must say through
//! `X-Forwarded-Proto` that the browser reached the proxy over HTTPS (see
//! `require_secret` in [`crate::server`]). The gateway still logs each browser in
//! with a session cookie of its own, minted by `/api/auth/status` without asking
//! for anything, because the session slot tells browsers apart by it.
//!
//! So a browser has three ways in, one per kind of gateway: a served gateway's
//! username and password, or the proxy in front of it, and the TUI's PIN.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::Context as _;
#[cfg(feature = "tui")]
use base64::Engine as _;
#[cfg(feature = "tui")]
use rand::RngExt as _;
use sha2::Digest as _;

/// Name of the auth session cookie.
pub const COOKIE_NAME: &str = "zdesk_session";

/// Sliding session lifetime: every validated request pushes the expiry out, and so
/// does each heartbeat of a page's open session socket ([`HeldLogin`]).
const SESSION_TTL: Duration = Duration::from_secs(6 * 60 * 60);

/// The fewest characters a web login's password may have: NIST SP 800-63B's
/// minimum for a password a person chooses.
pub const MIN_PASSWORD_CHARS: usize = 8;

/// Whether `password` is long enough to be a web login's.
fn long_enough(password: &str) -> bool {
    password.chars().count() >= MIN_PASSWORD_CHARS
}

/// Refuse a web login password shorter than [`MIN_PASSWORD_CHARS`]: checked where
/// the password is still plain, since a hash cannot tell its length.
fn check_password_length(password: &str) -> anyhow::Result<()> {
    anyhow::ensure!(
        long_enough(password),
        "the web login password must be at least {MIN_PASSWORD_CHARS} characters"
    );
    Ok(())
}

/// bcrypt's cost for a web login's hash: the crate's default, 2^12 rounds, what
/// `htpasswd -B` makes.
const BCRYPT_COST: u32 = bcrypt::DEFAULT_COST;

/// `password`'s bcrypt hash, for [`crate::vault::Key::hash`] to seal. A password
/// shorter than [`MIN_PASSWORD_CHARS`] is refused, and so is one past the 71 bytes
/// bcrypt reads rather than cut to them.
pub fn hash_password(password: &str) -> anyhow::Result<String> {
    hash_at(password, BCRYPT_COST)
}

fn hash_at(password: &str, cost: u32) -> anyhow::Result<String> {
    check_password_length(password)?;
    bcrypt::non_truncating_hash(password, cost)
        .context("cannot hash the web login password (bcrypt takes at most 71 bytes)")
}

/// A served gateway's web login: the one username allowed to log in,
/// `[server].site_username`, and the bcrypt hash `[server].site_passwd_hash`
/// opens to under the config's key, given by
/// [`crate::config::ConfigFile::unlock`].
///
/// The username is kept as a SHA-256 digest, so it is compared at one length
/// whatever was typed. The password is checked by bcrypt, so each guess costs
/// what htpasswd makes it cost, and nothing the gateway holds is the password.
#[derive(Clone)]
pub struct SiteLogin {
    username: String,
    username_digest: [u8; 32],
    /// `None` when the config was only checked, never unlocked: such a login lets
    /// nobody in.
    hash: Option<String>,
}

// Manual Debug, so an AppConfig dump prints the username and nothing else.
impl std::fmt::Debug for SiteLogin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SiteLogin")
            .field("username", &self.username)
            .finish_non_exhaustive()
    }
}

impl SiteLogin {
    /// The login for `username`, whose password has the bcrypt `hash`, or `None`
    /// when the config holding it was not unlocked.
    pub fn new(username: &str, hash: Option<String>) -> anyhow::Result<Self> {
        anyhow::ensure!(!username.is_empty(), "the login username is empty");
        if let Some(hash) = &hash {
            hash.parse::<bcrypt::HashParts>().map_err(|_| {
                anyhow::anyhow!(
                    "the login password hash is not bcrypt: paste what \
                     `zdesk password hash` prints"
                )
            })?;
        }
        Ok(Self {
            username: username.to_owned(),
            username_digest: digest(username),
            hash,
        })
    }

    /// The login for `username` and `password` made in memory: for a gateway built
    /// without a config file. Hashed at bcrypt's lowest cost, since no file keeps
    /// it for anyone to guess against.
    pub fn with_password(username: &str, password: &str) -> anyhow::Result<Self> {
        Self::new(username, Some(hash_at(password, 4)?))
    }

    /// The username allowed to log in (for startup logging).
    pub fn username(&self) -> &str {
        &self.username
    }

    /// Check a login attempt: one bcrypt verify, a fraction of a second by
    /// design, so call it off the async workers. Both halves are compared in full
    /// whatever the other said, so a wrong username and a wrong password take the
    /// same time; and a password shorter than [`MIN_PASSWORD_CHARS`], the empty
    /// one included, or longer than bcrypt's 71 bytes, is never right.
    pub fn verify(&self, username: &str, password: &str) -> bool {
        let username_ok = bytes_match(&digest(username), &self.username_digest);
        let password_ok = self
            .hash
            .as_deref()
            .is_some_and(|hash| bcrypt::non_truncating_verify(password, hash).unwrap_or(false));
        username_ok & password_ok & long_enough(password)
    }
}

fn digest(text: &str) -> [u8; 32] {
    sha2::Sha256::digest(text.as_bytes()).into()
}

/// The request header a proxy in front sends this gateway's secret in, on a
/// [`GatewayAuth::Header`] gateway. A header of the gateway's own rather than
/// `Authorization`, which a proxy may already fill with something else: basic
/// auth's credentials, or the provider's ID token.
pub const SECRET_HEADER: axum::http::HeaderName =
    axum::http::HeaderName::from_static("zdesk-auth-secret");

/// [`SECRET_HEADER`] as a person writes it in a proxy's configuration.
pub const SECRET_HEADER_NAME: &str = "Zdesk-Auth-Secret";

/// A served gateway whose login is the proxy's in front of it: the SHA-256 of the
/// secret that proxy sends in [`SECRET_HEADER`], which
/// `[server].auth_secret_hash` opens to, and where the page's log out goes after
/// ending the session, `[server].sign_out_url`.
///
/// Only the digest is kept, so nothing the gateway holds is the secret. It is
/// compared at one length whatever was sent. Not bcrypt as a password is: the
/// secret is 32 random bytes nobody can guess at any cost, and it is checked on
/// every request.
#[derive(Clone)]
pub struct HeaderSecret {
    /// `None` when the config was only checked, never unlocked: such a secret lets
    /// nobody in.
    digest: Option<[u8; 32]>,
    sign_out: Option<String>,
}

// Manual Debug, so a config dump prints where log out goes and nothing else.
impl std::fmt::Debug for HeaderSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HeaderSecret")
            .field("sign_out", &self.sign_out)
            .finish_non_exhaustive()
    }
}

impl HeaderSecret {
    /// How many random bytes a secret [`Self::generate`] makes carries.
    const BYTES: usize = 32;

    pub fn new(digest: Option<[u8; 32]>, sign_out: Option<String>) -> Self {
        Self { digest, sign_out }
    }

    /// A new secret for a proxy to send: 32 random bytes, base64url, so it sits in
    /// a header as it is.
    pub fn generate() -> String {
        use base64::Engine as _;

        let mut bytes = [0u8; Self::BYTES];
        rand::fill(&mut bytes[..]);
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
    }

    /// The digest a config keeps of `secret`.
    pub fn digest_of(secret: &str) -> [u8; 32] {
        digest(secret)
    }

    /// Whether `headers` carry the secret, once. Two values are refused rather than
    /// either taken: a proxy that appends its header to one the browser sent, rather
    /// than replacing it, is one to be told about.
    pub fn admits(&self, headers: &axum::http::HeaderMap) -> bool {
        let mut values = headers.get_all(SECRET_HEADER).iter();
        let (Some(value), None) = (values.next(), values.next()) else {
            return false;
        };
        let presented: [u8; 32] = sha2::Sha256::digest(value.as_bytes()).into();
        self.digest
            .is_some_and(|expected| bytes_match(&presented, &expected))
    }

    /// Where the page goes after its log out: the proxy's sign-out, when the
    /// config names one.
    pub fn sign_out(&self) -> Option<&str> {
        self.sign_out.as_deref()
    }
}

/// How this process decides that a request may proceed at all.
///
/// One of them, fixed at startup: a `serve` gateway is a [`Self::Login`] or a
/// [`Self::Header`], and a `serve-worker` one can only be a [`Self::Token`]. That
/// is the point of an enum here rather than optional fields — no mode carries a
/// way in that it does not use, and `require_auth` in [`crate::server`] matches on
/// this and on nothing else.
#[derive(Clone, Debug)]
pub enum GatewayAuth {
    /// A web login: the `[server]` username and password, the `zdesk_session`
    /// cookie, and the [`AuthSessions`] behind it.
    Login(SiteLogin),
    /// The proxy in front's login: every request carries its secret, and the
    /// gateway logs each browser in with the same `zdesk_session` cookie and
    /// [`AuthSessions`] as a [`Self::Login`], minted without asking for anything.
    /// `/api/auth/login` refuses on such a gateway: there is no password to check.
    Header(HeaderSecret),
    /// One token, minted at startup and given to the control plane that started
    /// this gateway, which presents it for its logged-in browsers as the same
    /// `zdesk_session` cookie a login would have set. `/api/auth/login` and `/api/auth/logout` refuse on such a
    /// gateway: there is nothing to log in to and nothing to end.
    #[cfg(feature = "tui")]
    Token(WorkerToken),
}

impl GatewayAuth {
    /// The login credential when this is a deployed gateway. A managed gateway
    /// has no interactive login endpoint.
    pub fn login(&self) -> Option<&SiteLogin> {
        match self {
            Self::Login(login) => Some(login),
            Self::Header(_) => None,
            #[cfg(feature = "tui")]
            Self::Token(_) => None,
        }
    }

    /// The proxy's secret when this gateway's login is the proxy's.
    pub fn header_secret(&self) -> Option<&HeaderSecret> {
        match self {
            Self::Header(secret) => Some(secret),
            _ => None,
        }
    }

    /// Whether this gateway's cookie names a login in [`AuthSessions`], which
    /// expires and is kept alive by an open page ([`HeldLogin`]). A worker's
    /// launch token is no such login.
    pub fn holds_logins(&self) -> bool {
        match self {
            Self::Login(_) | Self::Header(_) => true,
            #[cfg(feature = "tui")]
            Self::Token(_) => false,
        }
    }

    /// Validate the cookie using the only authentication scheme compiled into
    /// and selected for this process.
    pub fn authenticates(&self, sessions: &AuthSessions, presented: &str) -> bool {
        match self {
            Self::Login(_) | Self::Header(_) => sessions.validate(presented),
            #[cfg(feature = "tui")]
            Self::Token(expected) => expected.matches(presented),
        }
    }
}

/// The secret a worker and its one client share: 32 random bytes,
/// base64url, minted per launch.
///
/// Deliberately not hashed the way a [`SiteLogin`]'s password is. That protects a
/// credential at rest against whoever reads where it rests, and this one never
/// rests: it is generated in memory, written once to a pipe held by the process
/// that spawned this one, and gone when this one exits. Nor is there anyone to be
/// slow for: bcrypt's cost makes guessing a person's password expensive, and 32
/// random bytes are not guessable at any cost.
#[cfg(feature = "tui")]
#[derive(Clone)]
pub struct WorkerToken(String);

// Manual Debug so a config dump — which carries the whole `GatewayAuth` — cannot
// print the one secret that would let anything drive the remote.
#[cfg(feature = "tui")]
impl std::fmt::Debug for WorkerToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("WorkerToken(…)")
    }
}

#[cfg(feature = "tui")]
impl WorkerToken {
    /// How many random bytes the token carries.
    const BYTES: usize = 32;

    /// Mint a fresh token from the OS random source.
    pub fn generate() -> Self {
        let mut bytes = [0u8; Self::BYTES];
        rand::rng().fill(&mut bytes);
        Self(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes))
    }

    /// The value to hand the client, and the only place it is readable.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether a presented value is this token, without leaking *where* it stops
    /// matching.
    ///
    /// The length is not a secret — every token this mints is the same length — so
    /// a mismatched length answers immediately. The bytes are, so they are folded
    /// into one accumulator rather than compared with an early return.
    pub fn matches(&self, presented: &str) -> bool {
        secrets_match(&self.0, presented)
    }
}

/// Whether two secrets are the same, without leaking *where* they stop matching.
///
/// A free function because the same token is checked in two places: here, by the
/// worker holding the [`WorkerToken`], and by the control plane's
/// router, which reads it out of a cookie before proxying
/// ([`crate::worker::manager`]) and never holds the token type at all. One
/// comparison, so there is no second copy to be the one that compares with `==`.
#[cfg(feature = "tui")]
pub fn secrets_match(expected: &str, presented: &str) -> bool {
    bytes_match(expected.as_bytes(), presented.as_bytes())
}

/// Whether two byte strings are the same, folding every byte into one accumulator
/// rather than returning at the first difference. A length mismatch answers at
/// once: the callers compare values whose length is not the secret.
fn bytes_match(expected: &[u8], presented: &[u8]) -> bool {
    if expected.len() != presented.len() {
        return false;
    }
    let mut difference = 0u8;
    for (a, b) in expected.iter().zip(presented) {
        difference |= a ^ b;
    }
    difference == 0
}

/// Failed logins allowed in a row before each further one locks logins out.
const FREE_FAILURES: u32 = 5;

/// The longest lockout a run of failures earns.
const MAX_LOCKOUT: Duration = Duration::from_secs(60);

/// The one throttle on login attempts, for the whole process.
///
/// Not by client address: behind a reverse proxy every attempt comes from the
/// proxy, and a forwarded header is whatever the client wrote. So it counts failed
/// attempts in a row, whoever made them. The first [`FREE_FAILURES`] cost nothing;
/// each one after locks logins out for 1 s, then 2 s, 4 s and so on up to
/// [`MAX_LOCKOUT`], and an attempt during a lockout is refused without being
/// checked, the right password included. A successful login clears the count.
///
/// The price is that someone guessing can keep the one user locked out too, for at
/// most [`MAX_LOCKOUT`] past their last guess: for a single-user program, a short
/// wait for its user over unlimited guesses for anyone.
///
/// Attempts are checked one at a time, each taking its [`Self::turn`] first.
#[derive(Debug)]
pub struct LoginThrottle {
    state: Mutex<ThrottleState>,
    turn: Arc<tokio::sync::Semaphore>,
}

impl Default for LoginThrottle {
    fn default() -> Self {
        Self {
            state: Mutex::default(),
            turn: Arc::new(tokio::sync::Semaphore::new(1)),
        }
    }
}

#[derive(Debug, Default)]
struct ThrottleState {
    failures: u32,
    locked_until: Option<Instant>,
}

impl LoginThrottle {
    /// Wait, without holding a thread, for the one turn to make an attempt: a
    /// check is a bcrypt verify on a blocking thread, so only the attempt being
    /// checked takes one, and a burst waits here rather than filling the blocking
    /// pool. Hold the turn until [`Self::attempt`] returns.
    pub async fn turn(&self) -> tokio::sync::OwnedSemaphorePermit {
        Arc::clone(&self.turn)
            .acquire_owned()
            .await
            .expect("the login turn is never closed")
    }

    /// Run the check `verify` makes, unless a lockout is running at `now`: then
    /// `Err` with how long it has left. The lockout, the check and its count are
    /// one step under the lock, so a burst of attempts sent at once is counted
    /// one by one rather than all let through before the first failure lands.
    pub fn attempt(&self, now: Instant, verify: impl FnOnce() -> bool) -> Result<bool, Duration> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(until) = state.locked_until.filter(|until| *until > now) {
            return Err(until - now);
        }
        let ok = verify();
        if ok {
            *state = ThrottleState::default();
        } else {
            state.failures = state.failures.saturating_add(1);
            if let Some(over) = state.failures.checked_sub(FREE_FAILURES + 1) {
                let lockout = Duration::from_secs(1u64 << over.min(16)).min(MAX_LOCKOUT);
                state.locked_until = Some(now + lockout);
            }
        }
        Ok(ok)
    }
}

/// In-memory auth sessions: token → expiry, with a sliding TTL. The map only
/// ever holds this single user's handful of logins, so expired entries are
/// swept opportunistically on create/validate instead of by a timer. Expiry is
/// read off Tokio's clock, which is the system's outside a paused test runtime,
/// so a test can step a lifetime instead of sleeping through it.
pub struct AuthSessions {
    sessions: Mutex<HashMap<String, tokio::time::Instant>>,
    ttl: Duration,
}

impl Default for AuthSessions {
    fn default() -> Self {
        Self::with_ttl(SESSION_TTL)
    }
}

impl AuthSessions {
    pub(crate) fn with_ttl(ttl: Duration) -> Self {
        Self {
            sessions: Mutex::new(HashMap::new()),
            ttl,
        }
    }

    /// Mint a session token after a successful login.
    pub fn create(&self) -> String {
        let token = uuid::Uuid::new_v4().to_string();
        let mut sessions = self.sessions.lock().unwrap();
        let now = tokio::time::Instant::now();
        sessions.retain(|_, expiry| *expiry > now);
        sessions.insert(token.clone(), now + self.ttl);
        token
    }

    /// True when the token names a live session; refreshes the sliding expiry.
    pub fn validate(&self, token: &str) -> bool {
        let mut sessions = self.sessions.lock().unwrap();
        let now = tokio::time::Instant::now();
        match sessions.get_mut(token) {
            Some(expiry) if *expiry > now => {
                *expiry = now + self.ttl;
                true
            }
            Some(_) => {
                sessions.remove(token);
                false
            }
            None => false,
        }
    }

    /// Drop a session (logout).
    pub fn invalidate(&self, token: &str) {
        self.sessions.lock().unwrap().remove(token);
    }
}

/// The login a page's session socket was opened under, held for as long as that
/// socket is open and answering: a page that is still there is the login in use,
/// so the lifetime counts from when the last page went away.
///
/// Only a request validates a login, and an open WebSocket makes none. Without
/// this, a page left on the picker past [`SESSION_TTL`] keeps its session and
/// display sockets, which were checked once at their handshake, and can still
/// start a session over them, while every socket the session opens afresh (its
/// sound, microphone and camera) fails the guard with a 401.
pub struct HeldLogin {
    sessions: Arc<AuthSessions>,
    token: String,
}

impl HeldLogin {
    pub fn new(sessions: Arc<AuthSessions>, token: String) -> Self {
        Self { sessions, token }
    }

    /// Push the login's expiry out. One already expired or logged out stays so.
    pub fn refresh(&self) {
        self.sessions.validate(&self.token);
    }
}

/// Extract this app's session token from a request's `Cookie` header.
pub fn token_from_headers(headers: &axum::http::HeaderMap) -> Option<String> {
    let cookies = headers.get(axum::http::header::COOKIE)?.to_str().ok()?;
    cookies.split(';').find_map(|pair| {
        let (name, value) = pair.trim().split_once('=')?;
        (name == COOKIE_NAME).then(|| value.to_owned())
    })
}

#[cfg(test)]
mod tests {
    use axum::http::{HeaderMap, HeaderValue, header};

    use super::*;

    fn login(password: &str, unlocked: bool) -> SiteLogin {
        let hash = bcrypt::hash(password, 4).unwrap();
        SiteLogin::new("admin", unlocked.then_some(hash)).unwrap()
    }

    #[test]
    fn a_login_takes_its_username_and_password_and_nothing_else() {
        let login = login("hunter22", true);
        assert_eq!(login.username(), "admin");
        assert!(login.verify("admin", "hunter22"));
        assert!(!login.verify("admin", "wrong"));
        assert!(!login.verify("admin", "hunter2"), "a prefix");
        assert!(
            !login.verify("mallory", "hunter22"),
            "username must match too"
        );
        assert!(SiteLogin::with_password("", "hunter22").is_err());
        assert!(
            SiteLogin::new("admin", Some("hunter22".to_owned())).is_err(),
            "a hash must be bcrypt"
        );
    }

    /// bcrypt reads 72 bytes, the last a NUL: a password past 71 is refused when
    /// hashed, and an attempt past them never matches a hash cut to them.
    #[test]
    fn a_password_past_71_bytes_is_never_cut() {
        let long = "x".repeat(71);
        assert!(hash_password(&format!("{long}y")).is_err());
        let login = SiteLogin::new("admin", Some(bcrypt::hash(&long, 4).unwrap())).unwrap();
        assert!(login.verify("admin", &long));
        assert!(!login.verify("admin", &format!("{long}y")));
    }

    /// A config that is only checked resolves its login with no hash: that login
    /// must open to nothing.
    #[test]
    fn a_login_without_its_key_never_logs_in() {
        let login = login("hunter22", false);
        assert!(!login.verify("admin", "hunter22"));
    }

    /// Five failures are free; each after locks out for twice as long, up to the
    /// cap, refusing even the right password; and a success clears the count.
    #[test]
    fn failed_logins_lock_out_longer_each_time() {
        let throttle = LoginThrottle::default();
        let start = Instant::now();
        for _ in 0..FREE_FAILURES {
            assert_eq!(throttle.attempt(start, || false), Ok(false));
        }
        assert_eq!(
            throttle.attempt(start, || false),
            Ok(false),
            "the sixth is checked"
        );
        assert_eq!(
            throttle.attempt(start, || true),
            Err(Duration::from_secs(1)),
            "then locked"
        );

        let later = start + Duration::from_secs(1);
        assert_eq!(throttle.attempt(later, || false), Ok(false));
        assert_eq!(
            throttle.attempt(later, || unreachable!()),
            Err(Duration::from_secs(2))
        );

        let mut now = later;
        for _ in 0..20 {
            now += MAX_LOCKOUT;
            assert_eq!(throttle.attempt(now, || false), Ok(false));
        }
        assert_eq!(throttle.attempt(now, || true), Err(MAX_LOCKOUT), "capped");

        now += MAX_LOCKOUT;
        assert_eq!(throttle.attempt(now, || true), Ok(true));
        for _ in 0..FREE_FAILURES {
            assert_eq!(
                throttle.attempt(now, || false),
                Ok(false),
                "a success clears the count"
            );
        }
    }

    /// One attempt holds the turn at a time; the next gets it once that one ends.
    #[tokio::test]
    async fn one_attempt_takes_the_turn_at_a_time() {
        let throttle = LoginThrottle::default();
        let first = throttle.turn().await;
        assert!(
            throttle.turn.try_acquire().is_err(),
            "none while the first holds it"
        );
        drop(first);
        let _second = throttle.turn().await;
    }

    /// The empty password never logs in: no hash is made for it, a hash made for it
    /// elsewhere still lets nobody in, and a login for another password turns it
    /// away.
    #[test]
    fn an_empty_password_never_logs_in() {
        assert!(SiteLogin::with_password("admin", "").is_err());
        assert!(hash_password("").is_err());
        assert!(!login("", true).verify("admin", ""));
        assert!(!login("hunter22", true).verify("admin", ""));
    }

    /// A password must have [`MIN_PASSWORD_CHARS`] characters, counted as
    /// characters rather than bytes, and a shorter attempt is never right.
    #[test]
    fn a_short_password_is_refused() {
        assert!(check_password_length("hunter2").is_err());
        assert!(check_password_length("hunter22").is_ok());
        assert!(
            check_password_length("密码密码密码密码").is_ok(),
            "eight characters"
        );
        assert!(
            check_password_length("密码密码密码密").is_err(),
            "seven, in 21 bytes"
        );
        assert!(SiteLogin::with_password("admin", "hunter2").is_err());
        assert!(hash_password("hunter2").is_err());
        let short = login("short", true);
        assert!(
            !short.verify("admin", "short"),
            "a short hash made in code still lets nobody in"
        );
    }

    #[test]
    fn a_login_is_not_in_its_debug_output() {
        let rendered = format!("{:?}", GatewayAuth::Login(login("hunter22", true)));
        assert!(
            rendered.contains("admin") && !rendered.contains("hunter22"),
            "{rendered}"
        );
    }

    fn secret_headers(values: &[&str]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for value in values {
            headers.append(SECRET_HEADER, HeaderValue::from_str(value).unwrap());
        }
        headers
    }

    /// A secret admits its own value, sent once, and nothing else: not another
    /// value, not a prefix, not none, not its value twice or beside another, and not
    /// anything when the config was never unlocked.
    #[test]
    fn a_header_secret_admits_only_itself_once() {
        let value = HeaderSecret::generate();
        let secret = HeaderSecret::new(Some(HeaderSecret::digest_of(&value)), None);
        assert!(secret.admits(&secret_headers(&[&value])));
        assert!(!secret.admits(&secret_headers(&[])));
        assert!(!secret.admits(&secret_headers(&[""])));
        assert!(!secret.admits(&secret_headers(&[&value[..value.len() - 1]])));
        assert!(!secret.admits(&secret_headers(&[&HeaderSecret::generate()])));
        assert!(!secret.admits(&secret_headers(&[&value, &value])), "twice");
        assert!(
            !secret.admits(&secret_headers(&["mallory", &value])),
            "appended"
        );
        let locked = HeaderSecret::new(None, None);
        assert!(!locked.admits(&secret_headers(&[&value])));
    }

    /// A generated secret is 32 fresh bytes that sit in a header untouched, and the
    /// gateway's Debug output never holds its digest.
    #[test]
    fn a_header_secret_is_fresh_header_safe_and_not_printed() {
        let (a, b) = (HeaderSecret::generate(), HeaderSecret::generate());
        assert_ne!(a, b);
        assert_eq!(a.len(), 43, "{a}");
        assert!(HeaderValue::from_str(&a).is_ok());
        let auth = GatewayAuth::Header(HeaderSecret::new(
            Some(HeaderSecret::digest_of(&a)),
            Some("/oauth2/sign_out".to_owned()),
        ));
        let rendered = format!("{auth:?}");
        assert!(rendered.contains("/oauth2/sign_out"), "{rendered}");
        assert!(!rendered.contains("digest"), "{rendered}");
        assert!(
            auth.login().is_none(),
            "a header gateway has no password login"
        );
        assert!(auth.holds_logins());
    }

    #[test]
    fn sessions_validate_refresh_and_invalidate() {
        let sessions = AuthSessions::default();
        let token = sessions.create();
        assert!(sessions.validate(&token));
        assert!(!sessions.validate("no-such-token"));
        sessions.invalidate(&token);
        assert!(!sessions.validate(&token));
    }

    #[test]
    fn expired_sessions_are_rejected() {
        let sessions = AuthSessions::with_ttl(Duration::ZERO);
        let token = sessions.create();
        assert!(
            !sessions.validate(&token),
            "a zero-TTL session is born expired"
        );
    }

    /// A held login is kept past its lifetime by being refreshed, and an expired or
    /// logged-out one is not brought back by it.
    #[tokio::test(start_paused = true)]
    async fn a_held_login_lives_while_refreshed() {
        let sessions = Arc::new(AuthSessions::with_ttl(Duration::from_secs(10)));
        let token = sessions.create();
        let held = HeldLogin::new(Arc::clone(&sessions), token.clone());
        for _ in 0..4 {
            tokio::time::advance(Duration::from_secs(4)).await;
            held.refresh();
        }
        assert!(sessions.validate(&token), "refreshed past its lifetime");

        tokio::time::advance(Duration::from_secs(11)).await;
        held.refresh();
        assert!(!sessions.validate(&token), "an expired login came back");

        let token = sessions.create();
        let held = HeldLogin::new(Arc::clone(&sessions), token.clone());
        sessions.invalidate(&token);
        held.refresh();
        assert!(!sessions.validate(&token), "a logged-out login came back");
    }

    /// A minted token matches itself and nothing else, including the near misses a
    /// hand-rolled constant-time compare could get wrong: a prefix, an extension,
    /// and the empty string.
    #[cfg(feature = "tui")]
    #[test]
    fn a_worker_token_matches_only_itself() {
        let token = WorkerToken::generate();
        assert!(token.matches(token.as_str()));
        assert!(!token.matches(""));
        assert!(
            !token.matches(&token.as_str()[..token.as_str().len() - 1]),
            "a prefix"
        );
        assert!(
            !token.matches(&format!("{}x", token.as_str())),
            "an extension"
        );
        assert!(
            !token.matches(WorkerToken::generate().as_str()),
            "another token"
        );
    }

    /// Two launches never share a secret, and the encoding is URL-safe base64 so
    /// the value can sit in a header untouched.
    #[cfg(feature = "tui")]
    #[test]
    fn worker_tokens_are_fresh_and_header_safe() {
        let (a, b) = (WorkerToken::generate(), WorkerToken::generate());
        assert_ne!(a.as_str(), b.as_str());
        // 32 bytes, base64 without padding.
        assert_eq!(a.as_str().len(), 43, "{}", a.as_str());
        assert!(
            a.as_str()
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'),
            "{}",
            a.as_str()
        );
    }

    /// The one secret that would drive the remote must not be printable by
    /// accident: `AppConfig` derives Debug and carries this.
    #[cfg(feature = "tui")]
    #[test]
    fn a_worker_token_is_not_in_its_debug_output() {
        let token = WorkerToken::generate();
        let auth = GatewayAuth::Token(token.clone());
        for rendered in [format!("{token:?}"), format!("{auth:?}")] {
            assert!(!rendered.contains(token.as_str()), "{rendered}");
        }
        assert!(auth.login().is_none(), "a token gateway has no login");
    }

    #[test]
    fn token_is_found_among_other_cookies() {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::COOKIE,
            HeaderValue::from_str(&format!("other=1; {COOKIE_NAME}=tok-123; x=y")).unwrap(),
        );
        assert_eq!(token_from_headers(&headers).as_deref(), Some("tok-123"));

        let mut headers = HeaderMap::new();
        headers.insert(header::COOKIE, HeaderValue::from_static("other=1"));
        assert_eq!(token_from_headers(&headers), None);
        assert_eq!(token_from_headers(&HeaderMap::new()), None);
    }
}
