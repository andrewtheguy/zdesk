use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Query, Request, State},
    http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{any, get, post},
};
use log::warn;
use serde::{Deserialize, Serialize};

use crate::auth::{GatewayAuth, HeaderSecret};
use crate::language::Language;
use crate::{
    auth::{self, AuthSessions, LoginThrottle},
    config::AppConfig,
    error::{ApiResult, AppError},
    hevc_wasm::HevcDecoder,
    session::SessionManager,
    throughput::{self, Throughput},
    ws,
};

/// Shared application state handed to route handlers.
#[derive(Clone)]
pub struct AppState {
    pub config: AppConfig,
    /// The single session slot: claim here, attach over `/ws`.
    pub sessions: Arc<SessionManager>,
    /// Live auth sessions behind the login cookie. Only a
    /// [`GatewayAuth::Login`] gateway mints or validates one — a
    /// worker's requests carry the launch token the control plane adds in that
    /// same cookie and there is no session to look up, so this stays empty there.
    pub auth: Arc<AuthSessions>,
    /// The process-wide throttle on failed logins.
    pub login_throttle: Arc<LoginThrottle>,
    /// Every browser socket's byte counters, and the database `[meter]` records them in.
    pub throughput: Throughput,
    /// The software HEVC decoder, read at start-up.
    pub hevc_decoder: Option<HevcDecoder>,
    /// The page, its `<base href>` naming `[server].base_path`.
    pub document: crate::assets::Document,
}

/// A [`tokio::net::TcpListener`] whose accepted sockets have `TCP_NODELAY` set.
///
/// Every socket accepted here feeds an ack-gated window — batches wait on `paintAck`, and a
/// segment Nagle holds back is that window stalled for a round trip on a link that was never
/// the problem. guacd sets the same flag on every accepted connection (`guacd/daemon.c`),
/// naming Nagle as the reason; the VNC-to-host socket here already does, and FreeRDP sets it
/// on its own transport. This closes the one hop that was left at the OS default.
///
/// A newtype rather than a `set_nodelay` at each accept site because there is no accept site
/// in this codebase: `axum::serve` owns the loop, and this is the seam it offers. The inner
/// listener's own [`axum::serve::Listener`] impl is what is delegated to, so its handling of
/// transient accept errors is kept rather than reimplemented.
pub struct NodelayListener(pub tokio::net::TcpListener);

impl axum::serve::Listener for NodelayListener {
    type Io = tokio::net::TcpStream;
    type Addr = std::net::SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        let (stream, addr) = axum::serve::Listener::accept(&mut self.0).await;
        // Refused only by a socket that is already dying, whose next read will say
        // something better than a setsockopt errno — so noted, not fatal.
        if let Err(e) = stream.set_nodelay(true) {
            warn!("cannot set TCP_NODELAY for {addr}: {e}");
        }
        (stream, addr)
    }

    fn local_addr(&self) -> std::io::Result<Self::Addr> {
        self.0.local_addr()
    }
}

/// Take a listening socket on every address, or none at all.
///
/// **A port already in use is fatal, on any one of them.** It means something else
/// is serving that port — most often a gateway from an earlier run — and starting
/// beside it is worse than not starting: a browser resolving `localhost` picks
/// either family, so it would reach the old process or the new one depending on
/// which address it happened to try, and the two would fight over the target's
/// session. This is the "stale gateway answered while the fresh one thought
/// it was serving" failure, and refusing to start is the only honest answer.
///
/// The one tolerated failure is an address family this machine does not have:
/// `localhost` resolves to `::1` on a host with IPv6 switched off, and refusing to
/// start over a loopback that cannot exist would be useless. It is warned about,
/// and it is still fatal if it leaves nothing bound.
///
/// All-or-nothing rather than a preflight probe, because a probe is a lie by the
/// time it returns: whatever it found free can be taken in the microseconds before
/// the real bind. Holding the sockets *is* the check, and dropping the ones already
/// taken on the way out leaves every port exactly as it was found.
///
/// This lives here rather than beside `serve` because the TUI control plane binds
/// the same pair of loopbacks for the same reason (`crate::worker::manager`), and
/// two implementations of "is this port already somebody else's" is one of them
/// being wrong.
pub fn bind_all(
    addrs: &[std::net::SocketAddr],
    addr: &str,
) -> anyhow::Result<Vec<std::net::TcpListener>> {
    use anyhow::Context as _;

    let mut listeners = Vec::new();
    for socket in addrs.iter().copied().flat_map(wildcard_sockets) {
        match bind_one(socket) {
            Ok(listener) => listeners.push(listener),
            Err(e) if e.kind() == std::io::ErrorKind::AddrNotAvailable => {
                warn!(
                    "not listening on {socket}: {e} — this machine has no such \
                     address, which is what an IPv6 name resolves to on a host \
                     with IPv6 disabled"
                );
            }
            Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
                // `listeners` drops here, releasing anything already taken.
                anyhow::bail!(
                    "{socket} is already in use — something else is serving that \
                     port (an earlier `zdesk serve`?). Stop it first; starting \
                     beside it would leave two gateways answering {addr} \
                     unpredictably"
                );
            }
            Err(e) => {
                return Err(e).with_context(|| format!("cannot listen on {socket}"));
            }
        }
    }
    anyhow::ensure!(
        !listeners.is_empty(),
        "none of the addresses {addr} resolves to can be listened on"
    );
    Ok(listeners)
}

/// The sockets one resolved address stands for: itself — or, for the IPv6
/// wildcard, two: `[::]` for IPv6 alone and `0.0.0.0` beside it.
///
/// `listen = "[::]:52380"` means every interface in both families, and whether one
/// `[::]` socket covers IPv4 is `IPV6_V6ONLY`, which Linux and macOS default off
/// and Windows and the BSDs default on: a gateway told `[::]:52380` on Windows
/// listened on IPv6 alone, refusing every IPv4 client while announcing the
/// wildcard. Turning the option off would have covered that and missed the other
/// half of what `bind_all` is for — measured 2026-09-04 on the CI box, Windows
/// lets a dual-stack `[::]` bind beside another process's `0.0.0.0` on the same
/// port and gives that process the IPv4 traffic, which is exactly the half-answering
/// gateway `bind_all` refuses to start as. Two sockets get the in-use check per
/// family on every platform, and an accepted IPv4 peer stays an IPv4 address
/// rather than a `::ffff:`-mapped one.
///
/// `::1` and every other specific IPv6 address are one socket, as before: which
/// family a socket covers is a question only the wildcard raises.
fn wildcard_sockets(socket: std::net::SocketAddr) -> Vec<std::net::SocketAddr> {
    match socket {
        std::net::SocketAddr::V6(v6) if v6.ip().is_unspecified() => vec![
            socket,
            std::net::SocketAddr::new(std::net::Ipv4Addr::UNSPECIFIED.into(), socket.port()),
        ],
        _ => vec![socket],
    }
}

/// `std::net::TcpListener::bind`, with the one option std leaves to the OS made
/// explicit: the IPv6 wildcard is IPv6 only, so that the `0.0.0.0` socket
/// [`wildcard_sockets`] puts beside it is what answers IPv4 — on Linux, whose
/// default would otherwise have the two sockets collide, as much as on Windows.
fn bind_one(socket: std::net::SocketAddr) -> std::io::Result<std::net::TcpListener> {
    use socket2::{Domain, Protocol, Socket, Type};

    let domain = if socket.is_ipv6() {
        Domain::IPV6
    } else {
        Domain::IPV4
    };
    let sock = Socket::new(domain, Type::STREAM, Some(Protocol::TCP))?;
    if let std::net::SocketAddr::V6(v6) = socket
        && v6.ip().is_unspecified()
    {
        sock.set_only_v6(true)?;
    }
    // What std sets before its own bind, for the same reason: a gateway restarted
    // seconds after its last connection closed must not wait out `TIME_WAIT`. Not
    // on Windows, where std leaves it off too — there `SO_REUSEADDR` lets a second
    // socket bind a port that is already *listening*, which is the exact thing
    // `bind_all` exists to refuse.
    #[cfg(not(windows))]
    sock.set_reuse_address(true)?;
    sock.bind(&socket.into())?;
    sock.listen(128)?;
    Ok(sock.into())
}

/// Build the axum router.
///
/// - `/api/auth/*` + `/api/health` — public: the login flow itself and the
///   liveness probe. On a worker `login` and `logout` answer 403
///   instead (see `no_login_handler`), while `status` stays real — the same SPA
///   runs there and asks it first.
/// - the rest of `/api/*` and all four WebSockets — refuse requests that do not
///   carry whatever this gateway's [`GatewayAuth`] asks for; unknown `/api/*`
///   paths return 404 rather than the SPA, so API clients get an honest error.
/// - `/ws` — the remote-desktop control and picture WebSocket.
/// - `/ws/audio` — the dedicated remote-audio WebSocket.
/// - `/ws/camera` — the browser camera's H.264 uplink.
/// - `/ws/mic` — the browser microphone's Opus uplink.
/// - all of it under `[server].base_path` when one is set, and nothing outside it.
/// - fallback — the built SPA, compiled into the binary ([`crate::assets`]). A
///   real file is served as itself; any unknown path returns `index.html` with a
///   200 so client-side routes resolve (matching an SPA's expectations). The
///   static shell stays public — it renders the login screen and holds no
///   secrets; everything it talks to is behind the cookie. A worker
///   is the same binary and serves the same SPA.
///
/// `throughput` is where the browser sockets count their bytes and, when `[meter].enabled`
/// is set, the database [`crate::throughput::start`] records them in and
/// `/api/throughput` reads. `hevc_decoder` is what [`HevcDecoder::load`] read from
/// the archive, which the fallback serves.
pub fn router(
    config: AppConfig,
    throughput: Throughput,
    hevc_decoder: Option<HevcDecoder>,
) -> Router {
    let sessions = Arc::new(SessionManager::new(config.targets.clone()));
    router_with_sessions(config, sessions, throughput, hevc_decoder)
}

/// [`router`] over a caller-supplied session slot.
///
/// The seam exists for one thing: the manual audio harness
/// (`examples/test_tone.rs`) needs the real router — SPA, login, and `/ws` — in
/// front of a scripted engine rather than a real RDP connect.
pub fn router_with_sessions(
    config: AppConfig,
    sessions: Arc<SessionManager>,
    throughput: Throughput,
    hevc_decoder: Option<HevcDecoder>,
) -> Router {
    // Two shapes of the same three routes, and which one is registered is decided
    // here rather than inside the handlers. A worker *has* no login —
    // its browser logged in to the control plane, which presents the token for
    // it — so the honest answer to one is a refusal, and a refusal is easier to
    // read at the router than a handler that begins by asking what kind of
    // gateway it is on.
    //
    // `status` is the exception, and registering it either way is the point: the
    // page asks the same question on both, and there it answers yes because the
    // control plane adds the launch token to every request it forwards.
    //
    // A gateway whose login is the proxy's has no password to check, so its login
    // refuses too, while its logout is real: it ends the session as a password
    // login's does.
    let auth_routes = match config.auth {
        GatewayAuth::Login(_) => Router::new()
            .route("/auth/login", post(login_handler))
            .route("/auth/logout", post(logout_handler)),
        GatewayAuth::Header(_) => Router::new()
            .route("/auth/login", post(no_login_handler))
            .route("/auth/logout", post(logout_handler)),
        #[cfg(feature = "tui")]
        GatewayAuth::Token(_) => Router::new()
            .route("/auth/login", post(no_login_handler))
            .route("/auth/logout", post(no_login_handler)),
    }
    .route("/auth/status", get(status_handler));
    let secret = config.auth.header_secret().cloned();

    let base_path = config.base_path.clone();
    let state = AppState {
        document: crate::assets::Document::new(&base_path),
        config,
        sessions,
        auth: Arc::new(AuthSessions::default()),
        login_throttle: Arc::new(LoginThrottle::default()),
        throughput,
        hevc_decoder,
    };
    let require_auth = middleware::from_fn_with_state(state.clone(), require_auth);

    // Nested so unmatched `/api/*` paths hit this router's 404 fallback instead
    // of falling through to the SPA index.
    let api = Router::new()
        .route("/health", get(|| async { "ok" }))
        // Public: the login screen reads its branding before authenticating.
        .route("/config", get(config_handler))
        // Public for the same reason: the tab's icon is set the moment the page
        // loads, which is before anybody has typed a password.
        .route("/logo", get(logo_handler))
        .merge(auth_routes)
        .merge(
            Router::new()
                .route("/targets", get(targets_handler))
                .route("/session", post(claim_handler))
                .route_layer(require_auth.clone())
                // Both state the gateway's version, which the page holds its
                // own against before it lists a target or opens a session.
                // Outside the guard, so its 401 states it too: a page left open
                // across an upgrade lost its login to the same restart, and is
                // told to reload rather than to log in.
                .route_layer(middleware::map_response(state_version)),
        )
        .merge(
            Router::new()
                .route("/throughput", get(throughput_handler))
                .route("/throughput/live", get(throughput_live_handler))
                .route_layer(require_auth.clone()),
        )
        .fallback(|| async { AppError::NotFound });

    let routed = Router::new()
        .nest("/api", api)
        // The auth check runs before the upgrade, so an unauthenticated
        // WebSocket attempt fails its handshake with a plain 401. (A sub-router
        // because route_layer must come after a route to apply to it.)
        .merge(
            Router::new()
                .route("/ws", any(ws::handler))
                // A display's picture and the input made over it, one socket per
                // display, attached by the login cookie alone.
                .route("/ws/display", any(ws::display_handler))
                // Sound, on a socket of its own so it never queues behind a picture.
                // Same guard, same credential kinds; only the payload differs.
                .route("/ws/audio", any(ws::audio_handler))
                // The camera, going the other way, on its own socket for the same
                // reason — and opening it is the per-session enable (see crate::ws).
                .route("/ws/camera", any(ws::camera_handler))
                .route("/ws/mic", any(ws::mic_handler))
                .route_layer(require_auth),
        );

    let routed = routed
        // `.fallback` returns the SPA's response as-is, where `.not_found_service`
        // would force a 404 onto the index a client-side route is answered with.
        .fallback(
            |State(state): State<AppState>, request: Request| async move {
                crate::assets::serve(&state.document, state.hevc_decoder.as_ref(), &request)
            },
        )
        .with_state(state);
    let app = if base_path.is_empty() {
        routed
    } else {
        // Everything under the base path, which the routes above see taken off
        // (`/zdesk/api/targets` is `/api/targets`), and `/zdesk` itself is the page
        // as `/zdesk/` is. Any other path is a 404: the proxy sends this gateway
        // only its own, and the page is never anywhere else.
        Router::new().nest_service(&base_path, routed)
    };
    match secret {
        // Outermost, so it sees every request as the proxy sent it, base path and
        // all, before anything else answers: the page itself is the proxy's to
        // serve, not just what the page talks to.
        Some(secret) => app.layer(middleware::from_fn_with_state(
            Arc::new(SecretGate {
                secret,
                health: format!("{base_path}/api/health"),
            }),
            require_secret,
        )),
        None => app,
    }
}

/// What [`require_secret`] checks a request against.
struct SecretGate {
    secret: HeaderSecret,
    /// The liveness probe's path, base path and all: the one route left open,
    /// since an orchestrator's probe reaches the gateway without the proxy.
    health: String,
}

/// How long a browser is told to reach this gateway over HTTPS alone, as Rails'
/// `force_ssl` tells it: two years.
const HSTS: HeaderValue = HeaderValue::from_static("max-age=63072000");

/// Middleware in front of everything on a gateway whose login is the proxy's:
/// the request carries the proxy's secret once, and came to the proxy over HTTPS,
/// or it gets no further.
///
/// The scheme is the proxy's word in `X-Forwarded-Proto`, which is believed only
/// here, on a request that also carries the secret: anyone can write the header,
/// and the secret is what says the proxy did. Over HTTPS the answer tells the
/// browser to stay on it (`Strict-Transport-Security`, without
/// `includeSubDomains`: the gateway knows nothing of the operator's other hosts).
/// Over anything else a page load is sent to the same address over HTTPS, as
/// Rails' `force_ssl` sends it, and the rest, a WebSocket handshake among them, is
/// refused: nobody is let in over plain HTTP.
///
/// A missing or wrong secret is a plain 403, never a 401 with
/// `WWW-Authenticate`, which would have the browser ask for a password of its own.
async fn require_secret(State(gate): State<Arc<SecretGate>>, req: Request, next: Next) -> Response {
    if req.uri().path() == gate.health {
        return next.run(req).await;
    }
    if !gate.secret.admits(req.headers()) {
        return (StatusCode::FORBIDDEN, "forbidden").into_response();
    }
    if !forwarded_https(req.headers()) {
        return to_https(&req);
    }
    let mut response = next.run(req).await;
    response
        .headers_mut()
        .insert(header::STRICT_TRANSPORT_SECURITY, HSTS);
    response
}

/// The answer to a request the proxy forwarded from plain HTTP: a page load is
/// moved permanently to HTTPS, at the host the browser asked for, and anything
/// else is refused.
fn to_https(req: &Request) -> Response {
    let page_load = matches!(*req.method(), Method::GET | Method::HEAD)
        && !req.headers().contains_key(header::UPGRADE);
    let host = req
        .headers()
        .get(header::HOST)
        .and_then(|host| host.to_str().ok())
        .or_else(|| req.uri().authority().map(|authority| authority.as_str()));
    let path = req.uri().path_and_query().map_or("/", |path| path.as_str());
    let location = host
        .filter(|_| page_load)
        .and_then(|host| HeaderValue::try_from(format!("https://{host}{path}")).ok());
    match location {
        Some(location) => (
            StatusCode::MOVED_PERMANENTLY,
            [(header::LOCATION, location)],
        )
            .into_response(),
        None => (
            StatusCode::FORBIDDEN,
            "this gateway's login is the proxy's, which must serve it over HTTPS \
             and say so in X-Forwarded-Proto",
        )
            .into_response(),
    }
}

/// Whether the proxy in front says the browser reached it over HTTPS: one
/// `X-Forwarded-Proto`, saying exactly `https`. A chain of proxies passes the
/// browser's scheme on as that one value.
fn forwarded_https(headers: &HeaderMap) -> bool {
    let mut values = headers.get_all("x-forwarded-proto").iter();
    matches!(
        (values.next(), values.next()),
        (Some(proto), None) if proto.as_bytes() == b"https"
    )
}

/// Middleware guarding everything session-related: whatever this gateway's
/// [`GatewayAuth`] asks for, or no service.
///
/// Both modes read the same `zdesk_session` cookie and differ only in what
/// makes it valid — a login gateway looks the value up in [`AuthSessions`], a
/// worker compares it against the token it minted at startup. One carrier
/// for both, because a cookie is the only credential a *document* can carry: the
/// SPA's `fetch` calls and its `ws://` upgrades are issued by the page, not by
/// the client that opened it, and neither can be given a header.
async fn require_auth(State(state): State<AppState>, req: Request, next: Next) -> Response {
    let authenticated = authenticate(&state, req.headers());
    if !authenticated {
        return AppError::Unauthorized.into_response();
    }
    next.run(req).await
}

/// The header an answer states this gateway's version in.
const VERSION_HEADER: HeaderName = HeaderName::from_static("x-zdesk-version");

/// State this gateway's version on a response.
///
/// The bundle is compiled into the binary, so the two only differ in a page that
/// outlived the gateway it was loaded from: a tab left open across an upgrade.
/// Such a page speaks the previous release's wire, and there is no older wire to
/// answer it in, so it is told which gateway it is talking to and reloads.
async fn state_version(mut response: Response) -> Response {
    response.headers_mut().insert(
        VERSION_HEADER,
        HeaderValue::from_static(env!("CARGO_PKG_VERSION")),
    );
    response
}

/// Whether these headers carry this gateway's credential. Shared by
/// [`require_auth`] and [`status_handler`] so the guard and the answer about the
/// guard cannot drift apart.
fn authenticate(state: &AppState, headers: &HeaderMap) -> bool {
    let Some(presented) = auth::token_from_headers(headers) else {
        return false;
    };
    // Login validation also refreshes the session's sliding expiry. A managed
    // gateway instead compares the launch token inside `GatewayAuth`.
    state.config.auth.authenticates(&state.auth, &presented)
}

/// `Set-Cookie` attributes for the session cookie. `Secure` cookies set over
/// plain HTTP are silently dropped by Safari (even on localhost, unlike
/// Chrome), so the flag is only added when the request actually arrived over
/// HTTPS — which, since this server only speaks HTTP, means via a
/// TLS-terminating proxy setting `x-forwarded-proto`.
///
/// Its `Path` is the gateway's base path, so a gateway a proxy serves under
/// `/zdesk` is not sent the login of another gateway on the origin. That is
/// tidiness, not isolation: a script anywhere on the origin can still make
/// requests the browser sends it with, which is why a base path is for an origin
/// whose other paths are trusted as much as the gateway (docs/architecture.md).
fn cookie_flags(headers: &HeaderMap, base_path: &str) -> String {
    // The first value, not [`forwarded_https`]'s one: what a proxy says of the
    // scheme only decides the flag here, and only `require_secret` lets nobody
    // in on it.
    let https = headers
        .get("x-forwarded-proto")
        .is_some_and(|proto| proto.as_bytes() == b"https");
    let path = if base_path.is_empty() { "/" } else { base_path };
    let secure = if https { "; Secure" } else { "" };
    format!("HttpOnly; SameSite=Strict; Path={path}{secure}")
}

#[derive(Deserialize)]
struct LoginRequest {
    username: String,
    password: String,
}

#[derive(Serialize)]
struct OkResponse {
    ok: bool,
}

/// Verify the credentials against the `[server]` login and set the session
/// cookie. 401 on a mismatch, with no hint which of the two fields was wrong, and
/// 429 without checking while failed logins have locked it out (see
/// [`LoginThrottle`]).
async fn login_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<LoginRequest>,
) -> ApiResult<impl IntoResponse> {
    let Some(login) = state.config.auth.login() else {
        // Unreachable: `router` registers `no_login_handler` at this path on a
        // token gateway. Answered rather than asserted, because the shape that
        // would reach here — a login route on a gateway with no credential — must
        // not be a panic in a running program.
        return Err(AppError::Forbidden);
    };
    let login = login.clone();
    let throttle = Arc::clone(&state.login_throttle);
    // A check is a bcrypt verify, slow by design, so it runs off the async
    // workers, one at a time: the turn is waited for here, holding no thread, and
    // goes with the check, so it is held until the check ends even if the client
    // has gone. Attempts queued behind a lockout's start are refused unchecked.
    let turn = throttle.turn().await;
    let ok = tokio::task::spawn_blocking(move || {
        let _turn = turn;
        throttle.attempt(std::time::Instant::now(), || {
            login.verify(&req.username, &req.password)
        })
    })
    .await
    .map_err(|error| anyhow::Error::new(error).context("the login check stopped"))?
    .map_err(AppError::LoginLocked)?;
    if !ok {
        return Err(AppError::Unauthorized);
    }
    let token = state.auth.create();
    let cookie = format!(
        "{}={token}; {}",
        auth::COOKIE_NAME,
        cookie_flags(&headers, &state.config.base_path)
    );
    Ok((
        [(header::SET_COOKIE, cookie)],
        Json(OkResponse { ok: true }),
    ))
}

/// Invalidate the caller's login (if any), end the remote session with it, and
/// clear the cookie. Public: it only ever drops the caller's own token.
///
/// Both halves, because a login and the desktop it opened end together. Ending only
/// the login left the engine to the ordinary detach path — indistinguishable from a
/// browser that crashed, so the gateway held the target for its reattach grace and a
/// login inside that minute resumed the desktop instead of showing the picker (see
/// [`crate::session::SessionManager::log_out`]).
///
/// Server-side rather than a `disconnect` the browser sends first: one request does
/// both, so there is no ordering to get right and no dependence on the WebSocket
/// still being up — which is precisely the state a browser is in when the grace
/// period is already counting down.
async fn logout_handler(State(state): State<AppState>, headers: HeaderMap) -> impl IntoResponse {
    if let Some(token) = auth::token_from_headers(&headers) {
        state.auth.invalidate(&token);
    }
    state.sessions.log_out();
    let cookie = format!(
        "{}=; {}; Max-Age=0",
        auth::COOKIE_NAME,
        cookie_flags(&headers, &state.config.base_path)
    );
    (
        [(header::SET_COOKIE, cookie)],
        Json(OkResponse { ok: true }),
    )
}

#[derive(Serialize)]
struct ConfigResponse {
    branding: String,
    /// Whether `GET /api/logo` has an icon to serve. A flag rather than a URL:
    /// the client already knows its gateway's origin, and a URL here would be a
    /// second spelling of it.
    logo: bool,
    /// Whether `GET /api/throughput` has a database to read, so the page offers the view only
    /// where there is something in it.
    throughput: bool,
    /// The page's language, `[server].language`: asked before the page draws
    /// anything, so its first screen is already in it.
    language: Language,
}

/// Public, non-secret client config. Read on load so the login screen and the
/// browser tab title carry the deployment's branding before authentication.
async fn config_handler(State(state): State<AppState>) -> Json<ConfigResponse> {
    Json(ConfigResponse {
        branding: state.config.branding.text.clone(),
        logo: state.config.branding.logo.is_some(),
        throughput: state.throughput.store.is_some(),
        language: state.config.language,
    })
}

/// The `[branding].logo` image, as the page's icon.
///
/// A configured file is read from disk per request rather than held in memory:
/// the file is a favicon, requested once per tab, and reading it here is what
/// lets an operator swap the image without a restart. A path that cannot be read
/// answers 404 — the extension was checked at config resolution, but existence is
/// a fact about disk that can change under a running gateway.
///
/// A `data:` logo has no such fact to check: it was decoded once when the config
/// resolved, so there is nothing here that can fail.
async fn logo_handler(State(state): State<AppState>) -> ApiResult<impl IntoResponse> {
    let logo = state
        .config
        .branding
        .logo
        .as_ref()
        .ok_or(AppError::NotFound)?;
    let bytes = match &logo.source {
        crate::config::LogoSource::Inline(bytes) => bytes.clone(),
        crate::config::LogoSource::File(path) => tokio::fs::read(path)
            .await
            .map_err(|e| {
                warn!("cannot read [branding].logo {}: {e}", path.display());
                AppError::NotFound
            })?
            .into(),
    };
    Ok(([(header::CONTENT_TYPE, logo.mime)], bytes))
}

/// The login routes on a worker, and the password login on a gateway whose login
/// is the proxy's: 403, always.
///
/// A refusal rather than a missing route, because the two say different things. A
/// 404 reads as "this build is older than you thought" and sends somebody looking
/// for a routing mistake; a 403 says the request was understood and is not allowed
/// here — which is the truth, and it is the same answer whatever credentials are
/// offered, since neither holds a password to check them against.
async fn no_login_handler() -> AppError {
    AppError::Forbidden
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StatusResponse {
    authenticated: bool,
    /// `"header"` on a gateway whose login is the proxy's; absent on the rest.
    #[serde(skip_serializing_if = "Option::is_none")]
    login: Option<&'static str>,
    /// Where the page goes after its log out, on such a gateway when its config
    /// names one.
    #[serde(skip_serializing_if = "Option::is_none")]
    sign_out: Option<String>,
}

/// Whether the caller holds a live session — the SPA asks on load to decide
/// between the login screen and the desktop.
///
/// This route exists on a worker too, unlike the two beside it: the
/// same SPA runs there and asks the same question first. Its control plane adds
/// the launch token to every request it forwards, once the browser has logged in
/// with the TUI's PIN.
///
/// On a gateway whose login is the proxy's, the request has already shown the
/// proxy's secret ([`require_secret`]), so a browser without a live login is
/// given one here, in the same cookie a password login sets: the cookie is what
/// tells this browser's session apart from another's. The answer still says
/// whether this request had one, so the page asks again, once, and a browser that
/// did not keep the cookie is told no a second time rather than sent round
/// between this and a 401 for ever.
async fn status_handler(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let authenticated = authenticate(&state, &headers);
    let Some(secret) = state.config.auth.header_secret() else {
        return Json(StatusResponse {
            authenticated,
            login: None,
            sign_out: None,
        })
        .into_response();
    };
    let status = Json(StatusResponse {
        authenticated,
        login: Some("header"),
        sign_out: secret.sign_out().map(str::to_owned),
    });
    if authenticated {
        return status.into_response();
    }
    let cookie = format!(
        "{}={}; {}",
        auth::COOKIE_NAME,
        state.auth.create(),
        cookie_flags(&headers, &state.config.base_path)
    );
    ([(header::SET_COOKIE, cookie)], status).into_response()
}

#[derive(Serialize)]
struct TargetInfo {
    name: String,
    protocol: &'static str,
    /// The target's `subtype` where it has one, `null` otherwise — the same
    /// field [`crate::protocol::ServerMsg::Connected`] carries, and here for the
    /// same reason one step earlier: three entries in this list say `vnc`, and
    /// which of them is a Mac in Standard mode and which is High Performance is
    /// what somebody is choosing between.
    subtype: Option<&'static str>,
    host: String,
    port: u16,
    /// Whether the picker offers the window driving the desktop's size.
    resize: bool,
    /// The size the operator configured, in points, `null` where there is none.
    size: Option<Points>,
    /// The size a session keeps where none is configured, in points. `null` on a
    /// target no session states a size for: a Mac sharing its physical displays.
    #[serde(rename = "defaultSize")]
    default_size: Option<Points>,
    /// Whether the picker offers the remote's sound as a choice.
    audio: bool,
    /// Whether a page whose own decoder refuses this target's passed HEVC
    /// can decode it in the software decoder this gateway serves.
    software: bool,
    /// The streams the target can pass untouched, in the picker's order: none,
    /// an RDP host's pipeline, or a High Performance Mac's HEVC and its H.264.
    passthroughs: &'static [crate::config::Passthrough],
    /// Whether where the second virtual display sits is a choice.
    placement: bool,
    /// Whether how the host draws the graphics pipeline, high quality or adaptive
    /// H.264, is a choice.
    pipeline: bool,
    /// Whether a Standard Mac's screens are shown one at a time or as Combined
    /// Display is a choice: Screen Sharing Standard's alone.
    #[serde(rename = "standardView")]
    standard_view: bool,
    /// Whether offering the remote this browser's camera is a choice: on `rdp`
    /// and `wlshare`, experimental on both.
    camera: bool,
    /// Whether offering the remote this browser's microphone is a choice, as the
    /// camera.
    microphone: bool,
}

/// A desktop size in points, as the picker shows it before Start.
#[derive(Serialize)]
struct Points {
    w: u16,
    h: u16,
}

impl From<(u16, u16)> for Points {
    fn from((w, h): (u16, u16)) -> Self {
        Self { w, h }
    }
}

impl TargetInfo {
    /// `page_hevc` is whether this gateway serves the page's HEVC decoder.
    fn of(target: &crate::config::TargetConfig, page_hevc: bool) -> Self {
        let offers = target.offers();
        Self {
            name: target.name.clone(),
            protocol: target.protocol.name(),
            subtype: target.subtype.map(crate::config::Subtype::name),
            host: target.host.clone(),
            port: target.port,
            resize: offers.resize,
            size: target.size.map(Points::from),
            default_size: target.sized().then(|| crate::config::DEFAULT_SIZE.into()),
            audio: offers.audio,
            software: target.software(page_hevc),
            passthroughs: offers.passthrough,
            placement: offers.placement,
            pipeline: offers.pipeline,
            standard_view: offers.standard_view,
            camera: offers.camera,
            microphone: offers.microphone,
        }
    }
}

/// The list of target profiles the browser may pick from the post-login picker,
/// each with the choices its type offers there. Non-secret info only — credentials
/// never leave the server.
async fn targets_handler(State(state): State<AppState>) -> Json<Vec<TargetInfo>> {
    let page_hevc = state.hevc_decoder.is_some();
    Json(
        state
            .config
            .targets
            .iter()
            .map(|target| TargetInfo::of(target, page_hevc))
            .collect(),
    )
}

#[derive(Deserialize)]
struct ThroughputQuery {
    /// Seconds back from the gateway's own clock: only timeframes that ended within them.
    /// Relative, so a browser's clock never moves the range.
    within: Option<u64>,
    /// The range's own start and end, in Unix seconds, for a range the page names
    /// outright: only timeframes that ended after `from` and began before `to`. Read
    /// against the gateway's clock, the one the records are stamped with.
    from: Option<u64>,
    to: Option<u64>,
}

impl ThroughputQuery {
    /// The records this query asks for, `now` being the gateway's clock at the read, or
    /// what makes the query nonsense. No bound at all reads everything kept.
    fn window(&self, now: u64) -> Result<throughput::Window, &'static str> {
        if self.within.is_some() && (self.from.is_some() || self.to.is_some()) {
            return Err("within and from/to name two ranges: ask with one");
        }
        if let (Some(from), Some(to)) = (self.from, self.to)
            && to <= from
        {
            return Err("to must come after from");
        }
        let back = || self.within.map(|within| now.saturating_sub(within));
        Ok(throughput::Window {
            since: self.from.or_else(back).unwrap_or(0),
            until: self.to,
        })
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ThroughputResponse {
    /// The gateway's clock at the read, in Unix seconds, which `open` ends at.
    now: u64,
    /// The seconds one row's timeframe groups, which a range too long for the sampled
    /// seconds is drawn a point per.
    interval_secs: u64,
    max_records: usize,
    /// Whether the rows carry the seconds that moved. The range decides it, so the page
    /// knows which kind of answer it holds without keeping the threshold of its own.
    has_seconds: bool,
    /// The written timeframes, oldest first.
    records: Vec<throughput::Record>,
    /// The timeframe still being counted, as it stands at `now`.
    open: Vec<throughput::Record>,
}

/// The recorded throughput of the browser sockets, read when the page asks for it.
/// 404 on a gateway with no enabled `[meter]`: there is no database to read.
async fn throughput_handler(
    State(state): State<AppState>,
    Query(query): Query<ThroughputQuery>,
) -> ApiResult<Json<ThroughputResponse>> {
    let store = state.throughput.store.clone().ok_or(AppError::NotFound)?;
    let max_records = store.max_records;
    let now = throughput::unix_now();
    let window = query.window(now).map_err(AppError::BadRequest)?;
    // Short enough to draw a point a second: the range is answered with the seconds that
    // moved, and a longer one with the timeframes alone.
    let span = window.until.unwrap_or(now).saturating_sub(window.since);
    let seconds = span <= throughput::TRACE_SPAN_SECS;
    // The meters before the database: a timeframe closed between the two is in the
    // snapshot, and one written between the two is counted once, from the database.
    let snapshot = state.throughput.meters.snapshot(now);
    let written = tokio::task::spawn_blocking(move || store.records(window, seconds))
        .await
        .map_err(anyhow::Error::from)??;
    let throughput::Reading {
        mut records,
        mut open,
    } = snapshot.with_written(written, window);
    if !seconds {
        // The rows from memory carry theirs whatever the range: drop them with the rest.
        for record in records.iter_mut().chain(&mut open) {
            record.seconds.clear();
        }
    }
    Ok(Json(ThroughputResponse {
        now,
        interval_secs: throughput::TIMEFRAME.as_secs(),
        max_records,
        has_seconds: seconds,
        records,
        open,
    }))
}

/// The rate right now: what the last one-second sample found moving on each target's
/// socket. Polled by the "Throughput" view while it is open. 404 on a gateway with no
/// enabled `[meter]`: nothing samples the counters there.
async fn throughput_live_handler(
    State(state): State<AppState>,
) -> ApiResult<Json<throughput::Live>> {
    if state.throughput.store.is_none() {
        return Err(AppError::NotFound);
    }
    Ok(Json(state.throughput.meters.live()))
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct ClaimRequest {
    /// Take the slot even if another browser's WebSocket holds it (takeover).
    force: bool,
    /// The caller's previous token; matching the current claim lets the same
    /// browser reclaim (reconnect) without the takeover prompt.
    session_id: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ClaimResponse {
    session_id: String,
}

/// Claim the single session slot. Returns the token the WebSocket
/// must present as
/// `/ws?session=<token>&apple_media=true|false&page_hevc=true|false&hevc_444=true|false&rdp_graphics=true|false&rdp_h264=true|false&rdp_video=true|false&tight_memory=true|false`;
/// 409 while another browser is attached (retry with `force` to take over). The media sockets
/// present the token alone — what this browser can take is the session socket's
/// to say, and is required there ([`crate::ws`]).
///
/// The claim remembers the login cookie it was made with: the display sockets
/// carry no token and attach by that login instead ([`crate::ws`]).
async fn claim_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<ClaimRequest>,
) -> ApiResult<Json<ClaimResponse>> {
    // The route's guard has already checked the cookie, so it is there.
    let login = auth::token_from_headers(&headers).unwrap_or_default();
    let session_id = state
        .sessions
        .claim(req.force, req.session_id.as_deref(), &login)?;
    Ok(Json(ClaimResponse { session_id }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::StatusCode;
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

    /// Both loopbacks at one port, which is what `host = "localhost"` resolves to
    /// and the reason `bind_all` exists.
    fn both_loopbacks(port: u16) -> Vec<SocketAddr> {
        vec![
            SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), port),
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port),
        ]
    }

    /// A port nothing is listening on, found by taking one and letting it go.
    ///
    /// Racy in principle and fine in practice: the window is microseconds and the
    /// alternative is a hardcoded port, which is racy against every other test run
    /// on the machine rather than against nothing in particular.
    fn free_port() -> u16 {
        std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    }

    #[test]
    fn both_loopbacks_are_bound_for_one_name() {
        // `::1` does not exist on a host with IPv6 off, and `bind_all` warns past it
        // by design — so the v6 half is required only where it can be had. The v4
        // loopback is required either way.
        let has_v6 = std::net::TcpListener::bind((Ipv6Addr::LOCALHOST, 0)).is_ok();
        let port = free_port();
        let listeners = bind_all(&both_loopbacks(port), "localhost:0").unwrap();
        let bound: Vec<_> = listeners.iter().map(|l| l.local_addr().unwrap()).collect();
        if has_v6 {
            assert_eq!(bound, both_loopbacks(port), "both, in the order resolved");
        } else {
            assert_eq!(
                bound,
                vec![SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port)]
            );
        }
    }

    /// The check the whole function is for: a port held on *any* resolved address
    /// stops the start, even when the other address is free.
    #[test]
    fn a_port_already_in_use_on_one_address_refuses_the_start() {
        let port = free_port();
        // Hold IPv4 only, leaving the IPv6 loopback free — the half-bound shape
        // that used to start happily and answer on one family.
        let squatter = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, port)).unwrap();

        let err = bind_all(&both_loopbacks(port), "localhost:0")
            .expect_err("a port in use must refuse the start");
        let text = format!("{err:#}");
        assert!(text.contains("already in use"), "{text}");
        assert!(
            text.contains(&port.to_string()),
            "it must name the port: {text}"
        );

        // And nothing was left holding the address that *was* free: the IPv6
        // listener taken on the way through has to be released, or a retry after
        // stopping the other process would fail against ourselves.
        drop(squatter);
        bind_all(&both_loopbacks(port), "localhost:0")
            .expect("the refused attempt must not have kept a socket");
    }

    /// An address this machine does not have is warned about, not fatal — that is
    /// what `::1` is on a host with IPv6 disabled. Simulated with an address no
    /// machine has assigned.
    #[test]
    fn an_unavailable_address_is_skipped_while_the_rest_still_bind() {
        let port = free_port();
        let mut addrs = vec![SocketAddr::new(
            IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1)),
            port,
        )];
        addrs.push(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port));

        let listeners = bind_all(&addrs, "example:0").expect("the loopback still binds");
        assert_eq!(listeners.len(), 1);
        assert_eq!(
            listeners[0].local_addr().unwrap(),
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port)
        );
    }

    /// `[::]` is every interface in both families, on every platform. Windows
    /// defaults an IPv6 wildcard to IPv6 only, and a gateway told to listen there
    /// refused every IPv4 client while announcing the wildcard; this is the test
    /// that would have caught it.
    #[test]
    fn the_ipv6_wildcard_answers_ipv4_too() {
        if std::net::TcpListener::bind((Ipv6Addr::LOCALHOST, 0)).is_err() {
            // No IPv6 on this host: there is no wildcard to pair.
            return;
        }
        let port = free_port();
        let wildcard = SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), port);
        let listeners = bind_all(&[wildcard], "[::]:0").unwrap();
        let bound: Vec<_> = listeners.iter().map(|l| l.local_addr().unwrap()).collect();
        assert_eq!(
            bound,
            vec![
                wildcard,
                SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), port)
            ],
            "one socket per family, the IPv6 one first"
        );

        std::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port))
            .expect("the IPv6 wildcard must take an IPv4 connection");
        std::net::TcpStream::connect((Ipv6Addr::LOCALHOST, port))
            .expect("...and still an IPv6 one");
    }

    /// The other half: a port held on the IPv4 wildcard is in use for `[::]` too,
    /// and the start is refused rather than half-taken. A single dual-stack socket
    /// would have passed the first test and failed this one on Windows, which
    /// binds it happily beside the squatter and hands the squatter the IPv4 side.
    #[test]
    fn the_ipv6_wildcard_refuses_a_port_held_on_ipv4() {
        if std::net::TcpListener::bind((Ipv6Addr::LOCALHOST, 0)).is_err() {
            return;
        }
        let port = free_port();
        let squatter = std::net::TcpListener::bind((Ipv4Addr::UNSPECIFIED, port)).unwrap();

        let wildcard = SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), port);
        let err = bind_all(&[wildcard], "[::]:0").expect_err("the IPv4 half is taken");
        assert!(format!("{err:#}").contains("already in use"), "{err:#}");

        drop(squatter);
        bind_all(&[wildcard], "[::]:0").expect("free again once the squatter is gone");
    }

    /// ...unless it leaves nothing at all, which is a gateway nobody can reach.
    #[test]
    fn an_address_nothing_could_bind_is_still_fatal() {
        let addrs = vec![SocketAddr::new(
            IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1)),
            free_port(),
        )];
        let err = bind_all(&addrs, "example:0").expect_err("nothing bound is fatal");
        assert!(format!("{err:#}").contains("can be listened on"), "{err:#}");
    }

    /// An inline icon reaches the wire under the type the config declared.
    /// `/api/logo` is public and answers before anybody has logged in, so this is
    /// the whole path a tab takes to its favicon.
    #[tokio::test]
    async fn a_data_url_logo_is_served_from_memory() {
        use tower::ServiceExt as _;

        const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";
        let mut config = router_config();
        config.branding.logo = Some(crate::config::Logo {
            mime: "image/png",
            source: crate::config::LogoSource::Inline(bytes::Bytes::from_static(PNG)),
        });

        let response = router(config, Throughput::default(), None)
            .oneshot(
                axum::http::Request::builder()
                    .uri("/api/logo")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers().get(header::CONTENT_TYPE).unwrap(),
            "image/png"
        );
        let body = axum::body::to_bytes(response.into_body(), 1024)
            .await
            .unwrap();
        assert_eq!(&body[..], PNG);
    }

    /// The config the test routers are built from.
    fn router_config() -> AppConfig {
        AppConfig {
            listen: crate::config::ListenAddr::Tcp("127.0.0.1:52675".to_owned()),
            // Never dialed: no test here starts a session.
            targets: vec![crate::config::TargetConfig {
                name: "unreachable".to_owned(),
                protocol: crate::config::Protocol::Vnc,
                subtype: None,
                host: "127.0.0.1".to_owned(),
                port: 9,
                username: String::new(),
                password: Default::default(),
                vnc_password: Default::default(),
                password_ref: None,
                vnc_password_ref: None,
                relay: None,
                domain: None,
                size: Some((1280, 800)),
                egfx: None,
                virtual_displays: 1,
                virtual_display: false,
            }],
            auth: crate::auth::GatewayAuth::Login(
                crate::auth::SiteLogin::with_password("admin", "hunter22").unwrap(),
            ),
            branding: crate::config::Branding {
                text: "zDesk".to_owned(),
                logo: None,
            },
            meter: None,
            hevc_wasm: None,
            base_path: String::new(),
            language: Default::default(),
        }
    }

    /// The exact `/api/targets` entry. Pinned because the picker reads every key
    /// of it, and because `subtype` and `passthrough` are `null` far more often
    /// than they are set — a field that were *absent* on those targets is one the
    /// client has to test for two ways.
    #[cfg(feature = "wlshare")]
    #[test]
    fn a_target_entry_names_its_subtype_and_what_its_type_offers() {
        let target = |name: &str, kind: &str, host: &str| {
            format!(
                "[[targets]]\nname = \"{name}\"\n{kind}\nhost = \"{host}\"\n\
                 username = \"u\"\npassword_ref = \"p\"\n\n"
            )
        };
        let text = format!(
            "{}{}{}",
            target("mac", "protocol = \"vnc\"\nsubtype = \"ard\"", "192.0.2.10"),
            target(
                "win",
                "protocol = \"rdp\"\nsize = \"1920x1080\"",
                "192.0.2.11"
            ),
            target(
                "fast",
                "protocol = \"vnc\"\nsubtype = \"ard-high-performance\"",
                "192.0.2.10"
            ),
        ) + &target(
            "two",
            "protocol = \"rdp\"\nvirtual_displays = 2",
            "192.0.2.11",
        ) + &target(
            "sway",
            "protocol = \"vnc\"\nsubtype = \"wlshare\"",
            "192.0.2.12",
        );
        let targets = crate::config::ConfigFile::parse_fixture(&text)
            .expect("the targets parse")
            .targets;
        let entry = |name: &str| {
            let target = targets.iter().find(|t| t.name == name).unwrap();
            serde_json::to_string(&TargetInfo::of(target, false)).unwrap()
        };

        // Standard mode offers the Mac's Adaptive picture passed, against the tiles
        // of its Full quality, which name no passthrough: physical displays, which
        // no session sizes, and no sound.
        assert_eq!(
            entry("mac"),
            r#"{"name":"mac","protocol":"vnc","subtype":"ard","host":"192.0.2.10","port":5900,"resize":false,"size":null,"defaultSize":null,"audio":false,"software":false,"passthroughs":["apple-adaptive"],"placement":false,"pipeline":false,"standardView":true,"camera":false,"microphone":false}"#
        );
        // The size the operator configured, beside the default every sized
        // target has.
        assert_eq!(
            entry("win"),
            r#"{"name":"win","protocol":"rdp","subtype":null,"host":"192.0.2.11","port":3389,"resize":true,"size":{"w":1920,"h":1080},"defaultSize":{"w":1440,"h":900},"audio":true,"software":false,"passthroughs":["rdp-graphics"],"placement":false,"pipeline":true,"standardView":false,"camera":true,"microphone":true}"#
        );
        // High Performance's sound is always carried, so it is not offered. Its
        // picture is, in either codec, and is always passed.
        let fast = entry("fast");
        assert!(
            fast.ends_with(
                r#""resize":true,"size":null,"defaultSize":{"w":1440,"h":900},"audio":false,"software":false,"passthroughs":["apple-media","apple-h264"],"placement":false,"pipeline":false,"standardView":false,"camera":false,"microphone":false}"#
            ),
            "{fast}"
        );
        // Where the second display sits is offered by a host asked for two.
        assert!(entry("two").ends_with(r#""placement":true,"pipeline":true,"standardView":false,"camera":true,"microphone":true}"#));
        // wlshare's picture is its video, at 4:2:0 or 4:4:4, or its tiles with
        // motion or its lossless tiles, all passed, in that order.
        assert!(entry("sway").ends_with(r#""passthroughs":["wlshare-video","wlshare-444","wlshare-tiles-motion","wlshare-tiles-lossless"],"placement":false,"pipeline":false,"standardView":false,"camera":true,"microphone":true}"#), "{}", entry("sway"));
        // The page's HEVC decoder is a choice where the gateway has it and the
        // target has a Mac's picture to pass.
        assert!(entry("fast").contains(r#""software":false,"#));
        let with = |name: &str| {
            let target = targets.iter().find(|target| target.name == name).unwrap();
            serde_json::to_string(&TargetInfo::of(target, true)).unwrap()
        };
        assert!(with("win").contains(r#""software":false,"#));
        assert!(with("fast").contains(r#""software":true,"#));
        // wlshare's sound is offered, and a target with no sound to choose
        // offers none.
        assert!(entry("sway").contains(r#""audio":true,"#));
        assert!(entry("mac").contains(r#""audio":false,"#));
    }

    /// The exact `/api/config` body. Pinned because the login screen reads the
    /// branding and the language before authentication.
    #[test]
    fn config_response_contains_only_public_branding() {
        let json = serde_json::to_string(&ConfigResponse {
            branding: "zDesk".to_owned(),
            logo: false,
            throughput: false,
            language: Language::ZhTw,
        })
        .unwrap();
        assert_eq!(
            json,
            r#"{"branding":"zDesk","logo":false,"throughput":false,"language":"zh-TW"}"#
        );
    }

    /// The target list and the claim both name the gateway's version, which is
    /// what the page holds its own against.
    #[tokio::test]
    async fn the_target_list_and_the_claim_state_the_version() {
        use tower::ServiceExt as _;

        let app = router(router_config(), Throughput::default(), None);
        let request = |method: &str, uri: &str, cookie: Option<&str>, body: &'static str| {
            let mut request = axum::http::Request::builder()
                .method(method)
                .uri(uri)
                .header(header::CONTENT_TYPE, "application/json");
            if let Some(cookie) = cookie {
                request = request.header(header::COOKIE, cookie);
            }
            request.body(axum::body::Body::from(body)).unwrap()
        };
        let login = r#"{"username":"admin","password":"hunter22"}"#;
        let response = app
            .clone()
            .oneshot(request("POST", "/api/auth/login", None, login))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let set_cookie = response
            .headers()
            .get(header::SET_COOKIE)
            .unwrap()
            .to_str()
            .unwrap();
        let cookie = set_cookie.split(';').next().unwrap().to_owned();

        for (method, uri, body) in [("GET", "/api/targets", ""), ("POST", "/api/session", "{}")] {
            // Refused or answered: a page that lost its login is told the same.
            let refused = app
                .clone()
                .oneshot(request(method, uri, None, body))
                .await
                .unwrap();
            assert_eq!(refused.status(), StatusCode::UNAUTHORIZED, "{uri}");
            assert_eq!(
                refused.headers().get(VERSION_HEADER).unwrap(),
                env!("CARGO_PKG_VERSION"),
                "{uri}"
            );
            let response = app
                .clone()
                .oneshot(request(method, uri, Some(&cookie), body))
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK, "{uri}");
            assert_eq!(
                response.headers().get(VERSION_HEADER).unwrap(),
                env!("CARGO_PKG_VERSION"),
                "{uri}"
            );
        }
    }

    /// Under a base path, everything is answered there and nothing anywhere else:
    /// the API, the page whose `<base>` names it, and the login whose cookie is
    /// scoped to it, which the routes under it take.
    #[tokio::test]
    async fn a_base_path_serves_everything_under_it() {
        use tower::ServiceExt as _;

        let mut config = router_config();
        config.base_path = "/zdesk".to_owned();
        let app = router(config, Throughput::default(), None);
        let send = |method: &str, uri: &str, cookie: Option<&str>, body: &'static str| {
            let mut request = axum::http::Request::builder()
                .method(method)
                .uri(uri)
                .header(header::CONTENT_TYPE, "application/json");
            if let Some(cookie) = cookie {
                request = request.header(header::COOKIE, cookie);
            }
            app.clone()
                .oneshot(request.body(axum::body::Body::from(body)).unwrap())
        };
        let text = |response: Response| async move {
            let body = axum::body::to_bytes(response.into_body(), 1 << 24)
                .await
                .unwrap();
            String::from_utf8(body.to_vec()).unwrap()
        };

        let health = send("GET", "/zdesk/api/health", None, "").await.unwrap();
        assert_eq!(health.status(), StatusCode::OK);
        for uri in ["/zdesk", "/zdesk/", "/zdesk/display/2"] {
            let page = send("GET", uri, None, "").await.unwrap();
            assert_eq!(page.status(), StatusCode::OK, "{uri}");
            let page = text(page).await;
            assert!(page.contains(r#"<base href="/zdesk/" />"#), "{uri}: {page}");
        }
        for uri in ["/", "/api/health", "/display/2", "/zdeskx/api/health"] {
            let outside = send("GET", uri, None, "").await.unwrap();
            assert_eq!(outside.status(), StatusCode::NOT_FOUND, "{uri}");
        }
        assert_eq!(
            send("GET", "/zdesk/api/nothing", None, "")
                .await
                .unwrap()
                .status(),
            StatusCode::NOT_FOUND
        );

        let login = r#"{"username":"admin","password":"hunter22"}"#;
        let response = send("POST", "/zdesk/api/auth/login", None, login)
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let set_cookie = response.headers()[header::SET_COOKIE].to_str().unwrap();
        assert!(set_cookie.contains("; Path=/zdesk"), "{set_cookie}");
        let cookie = set_cookie.split(';').next().unwrap().to_owned();
        let targets = send("GET", "/zdesk/api/targets", Some(&cookie), "")
            .await
            .unwrap();
        assert_eq!(targets.status(), StatusCode::OK);
        let logout = send("POST", "/zdesk/api/auth/logout", Some(&cookie), "")
            .await
            .unwrap();
        let cleared = logout.headers()[header::SET_COOKIE].to_str().unwrap();
        assert!(cleared.contains("; Path=/zdesk"), "{cleared}");
    }

    /// A gateway whose login is the proxy's answers nothing but its liveness probe
    /// without the proxy's secret, sends a page load forwarded from plain HTTP to
    /// HTTPS and refuses the rest of it, and over HTTPS logs a browser in without
    /// asking for anything, in a cookie its other routes still require.
    #[tokio::test]
    async fn a_header_gateway_lets_in_only_its_proxy_over_https() {
        use tower::ServiceExt as _;

        let secret = HeaderSecret::generate();
        let mut config = router_config();
        config.base_path = "/zdesk".to_owned();
        config.auth = GatewayAuth::Header(HeaderSecret::new(
            Some(HeaderSecret::digest_of(&secret)),
            Some("/oauth2/sign_out".to_owned()),
        ));
        let app = router(config, Throughput::default(), None);
        let send = |method: &str, uri: &str, headers: Vec<(&str, String)>| {
            let mut request = axum::http::Request::builder()
                .method(method)
                .uri(uri)
                .header(header::HOST, "desk.example.com");
            for (name, value) in headers {
                request = request.header(name, value);
            }
            app.clone()
                .oneshot(request.body(axum::body::Body::empty()).unwrap())
        };
        let https = || {
            vec![
                ("zdesk-auth-secret", secret.clone()),
                ("x-forwarded-proto", "https".to_owned()),
            ]
        };
        let text = |response: Response| async move {
            let body = axum::body::to_bytes(response.into_body(), 1 << 24)
                .await
                .unwrap();
            String::from_utf8(body.to_vec()).unwrap()
        };

        let health = send("GET", "/zdesk/api/health", vec![]).await.unwrap();
        assert_eq!(health.status(), StatusCode::OK);
        for headers in [
            vec![("x-forwarded-proto", "https".to_owned())],
            vec![
                ("zdesk-auth-secret", HeaderSecret::generate()),
                ("x-forwarded-proto", "https".to_owned()),
            ],
        ] {
            for uri in ["/zdesk/", "/zdesk/api/config", "/zdesk/api/auth/status"] {
                let refused = send("GET", uri, headers.clone()).await.unwrap();
                assert_eq!(refused.status(), StatusCode::FORBIDDEN, "{uri}");
                assert!(
                    !refused.headers().contains_key(header::WWW_AUTHENTICATE),
                    "{uri}"
                );
            }
        }

        // The proxy's secret, forwarded from plain HTTP or with no word of it.
        for proto in [Some("http"), None] {
            let mut headers = vec![("zdesk-auth-secret", secret.clone())];
            headers.extend(proto.map(|proto| ("x-forwarded-proto", proto.to_owned())));
            let page = send("GET", "/zdesk/display/2?x=1", headers.clone())
                .await
                .unwrap();
            assert_eq!(page.status(), StatusCode::MOVED_PERMANENTLY, "{proto:?}");
            assert_eq!(
                page.headers()[header::LOCATION],
                "https://desk.example.com/zdesk/display/2?x=1"
            );
            let mut upgrade = headers.clone();
            upgrade.push(("upgrade", "websocket".to_owned()));
            for (method, uri, headers) in [
                ("POST", "/zdesk/api/session", headers.clone()),
                ("GET", "/zdesk/ws", upgrade),
            ] {
                let refused = send(method, uri, headers).await.unwrap();
                assert_eq!(refused.status(), StatusCode::FORBIDDEN, "{uri} {proto:?}");
            }
        }

        let refused = send("POST", "/zdesk/api/auth/login", https())
            .await
            .unwrap();
        assert_eq!(refused.status(), StatusCode::FORBIDDEN, "no password login");

        let status = send("GET", "/zdesk/api/auth/status", https())
            .await
            .unwrap();
        assert_eq!(status.status(), StatusCode::OK);
        assert_eq!(
            status.headers()[header::STRICT_TRANSPORT_SECURITY],
            "max-age=63072000"
        );
        let set_cookie = status.headers()[header::SET_COOKIE]
            .to_str()
            .unwrap()
            .to_owned();
        assert!(
            set_cookie.contains("; Path=/zdesk") && set_cookie.ends_with("; Secure"),
            "{set_cookie}"
        );
        assert_eq!(
            text(status).await,
            r#"{"authenticated":false,"login":"header","signOut":"/oauth2/sign_out"}"#,
            "no login came with the request"
        );
        let cookie = set_cookie.split(';').next().unwrap().to_owned();
        let mut logged_in = https();
        logged_in.push(("cookie", cookie.clone()));

        let again = send("GET", "/zdesk/api/auth/status", logged_in.clone())
            .await
            .unwrap();
        assert!(
            !again.headers().contains_key(header::SET_COOKIE),
            "a live login is kept"
        );
        assert_eq!(
            text(again).await,
            r#"{"authenticated":true,"login":"header","signOut":"/oauth2/sign_out"}"#
        );
        let targets = send("GET", "/zdesk/api/targets", logged_in.clone())
            .await
            .unwrap();
        assert_eq!(targets.status(), StatusCode::OK);
        let without_cookie = send("GET", "/zdesk/api/targets", https()).await.unwrap();
        assert_eq!(without_cookie.status(), StatusCode::UNAUTHORIZED);
        let without_secret = send(
            "GET",
            "/zdesk/api/targets",
            vec![
                ("x-forwarded-proto", "https".to_owned()),
                ("cookie", cookie.clone()),
            ],
        )
        .await
        .unwrap();
        assert_eq!(without_secret.status(), StatusCode::FORBIDDEN);

        let logout = send("POST", "/zdesk/api/auth/logout", logged_in.clone())
            .await
            .unwrap();
        assert_eq!(logout.status(), StatusCode::OK);
        let targets = send("GET", "/zdesk/api/targets", logged_in).await.unwrap();
        assert_eq!(targets.status(), StatusCode::UNAUTHORIZED, "logged out");
    }

    /// A password login's cookie is `Secure` when the first `X-Forwarded-Proto` says
    /// `https`, however many the proxies in front sent.
    #[tokio::test]
    async fn a_login_cookie_is_secure_by_the_first_forwarded_proto() {
        use tower::ServiceExt as _;

        let app = router(router_config(), Throughput::default(), None);
        for (protos, secure) in [
            (vec!["https"], true),
            (vec!["https", "http"], true),
            (vec!["http", "https"], false),
            (vec![], false),
        ] {
            let mut request = axum::http::Request::builder()
                .method("POST")
                .uri("/api/auth/login")
                .header(header::CONTENT_TYPE, "application/json");
            for proto in &protos {
                request = request.header("x-forwarded-proto", *proto);
            }
            let body = r#"{"username":"admin","password":"hunter22"}"#;
            let response = app
                .clone()
                .oneshot(request.body(axum::body::Body::from(body)).unwrap())
                .await
                .unwrap();
            let cookie = response.headers()[header::SET_COOKIE].to_str().unwrap();
            assert_eq!(cookie.ends_with("; Secure"), secure, "{protos:?}: {cookie}");
        }
    }

    /// `/api/throughput` is behind the login, reads back from the gateway's clock, and is a 404
    /// on a gateway that records nothing.
    #[tokio::test]
    async fn throughput_is_read_behind_the_login() {
        use tower::ServiceExt as _;

        let get = |uri: &str, cookie: Option<&str>| {
            let mut request = axum::http::Request::builder().uri(uri);
            if let Some(cookie) = cookie {
                request = request.header(header::COOKIE, cookie);
            }
            request.body(axum::body::Body::empty()).unwrap()
        };
        let log_in = |app: Router| async move {
            let response = app
                .oneshot(
                    axum::http::Request::builder()
                        .method("POST")
                        .uri("/api/auth/login")
                        .header(header::CONTENT_TYPE, "application/json")
                        .body(axum::body::Body::from(
                            r#"{"username":"admin","password":"hunter22"}"#,
                        ))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            let set_cookie = response
                .headers()
                .get(header::SET_COOKIE)
                .unwrap()
                .to_str()
                .unwrap();
            set_cookie.split(';').next().unwrap().to_owned()
        };

        let dir = tempfile::tempdir().unwrap();
        let store = throughput::ThroughputStore::open(&throughput::MeterConfig {
            database: dir.path().join("meter.sqlite3"),
            max_records: 10,
        })
        .unwrap();
        let record = |start, sent_bytes| throughput::Record {
            target: Some("mac".to_owned()),
            socket: throughput::Socket::Session,
            start,
            end: start + 60,
            sent_bytes,
            received_bytes: 7,
            peak_sent_per_sec: sent_bytes / 2,
            peak_received_per_sec: 7,
            // Two seconds of it moved: the rest of the minute was quiet.
            seconds: vec![
                throughput::Second(0, sent_bytes / 2, 3),
                throughput::Second(30, sent_bytes / 2, 4),
            ],
        };
        let now = throughput::unix_now();
        store
            .write(&[record(now - 600, 100), record(now - 100, 200)])
            .unwrap();
        // A timeframe closed but not written yet, then the one still being counted:
        // one sample of the picker's, and bytes since.
        let meters = Arc::new(throughput::ThroughputMeters::open_at(
            vec!["mac".to_owned()],
            now - 20,
        ));
        meters.counter(None, throughput::Socket::Session).sent(30);
        meters.sample(now - 19);
        meters.close_timeframe(now - 10);
        meters
            .counter(None, throughput::Socket::Session)
            .received(4);
        meters.sample(now - 9);
        meters
            .counter(None, throughput::Socket::Session)
            .received(2);
        let app = router(
            router_config(),
            Throughput {
                meters,
                store: Some(Arc::new(store)),
            },
            None,
        );

        let response = app
            .clone()
            .oneshot(get("/api/throughput", None))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

        let cookie = log_in(app.clone()).await;
        let response = app
            .clone()
            .oneshot(get("/api/throughput?within=300", Some(&cookie)))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), 4096)
            .await
            .unwrap();
        let mut json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        // The read's own clock is the open timeframe's end; the second it lands in is
        // not this test's to know.
        let read_at = json["now"].as_u64().unwrap();
        assert!((now..now + 60).contains(&read_at), "now = {read_at}");
        assert_eq!(json["open"][0]["end"].take(), read_at);
        assert_eq!(
            json,
            serde_json::json!({
                "now": read_at,
                "intervalSecs": 60,
                "maxRecords": 10,
                "hasSeconds": true,
                "records": [
                    {"target": "mac", "socket": "session", "start": now - 100, "end": now - 40, "sentBytes": 200, "receivedBytes": 7, "peakSentPerSec": 100, "peakReceivedPerSec": 7, "seconds": [[0, 100, 3], [30, 100, 4]]},
                    {"target": null, "socket": "session", "start": now - 20, "end": now - 10, "sentBytes": 30, "receivedBytes": 0, "peakSentPerSec": 30, "peakReceivedPerSec": 0, "seconds": [[0, 30, 0]]}
                ],
                "open": [
                    {"target": null, "socket": "session", "start": now - 10, "end": null, "sentBytes": 0, "receivedBytes": 6, "peakSentPerSec": 0, "peakReceivedPerSec": 4, "seconds": [[0, 0, 4]]}
                ],
            })
        );

        // A range too long to draw a point a second is answered without the seconds, from
        // the database and from the meters alike.
        let response = app
            .clone()
            .oneshot(get("/api/throughput", Some(&cookie)))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), 4096)
            .await
            .unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(
            json["hasSeconds"],
            serde_json::json!(false),
            "the range says so itself"
        );
        for record in json["records"]
            .as_array()
            .unwrap()
            .iter()
            .chain(json["open"].as_array().unwrap())
        {
            assert_eq!(record["seconds"], serde_json::json!([]), "{record}");
        }

        // A range named outright: the timeframes inside it alone, and not the one still
        // being counted, which began after that range ended.
        let named = format!("/api/throughput?from={}&to={}", now - 700, now - 500);
        let response = app
            .clone()
            .oneshot(get(&named, Some(&cookie)))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), 4096)
            .await
            .unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(
            json["records"],
            serde_json::json!([{"target": "mac", "socket": "session", "start": now - 600, "end": now - 540, "sentBytes": 100, "receivedBytes": 7, "peakSentPerSec": 50, "peakReceivedPerSec": 7, "seconds": [[0, 50, 3], [30, 50, 4]]}])
        );
        assert_eq!(json["open"], serde_json::json!([]));

        // Two ranges in one query, or one that ends where it begins, is no query at all.
        for query in [
            format!("?within=300&to={now}"),
            format!("?from={now}&to={now}"),
        ] {
            let response = app
                .clone()
                .oneshot(get(&format!("/api/throughput{query}"), Some(&cookie)))
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{query}");
        }

        let response = app
            .clone()
            .oneshot(get("/api/throughput/live", None))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        let response = app
            .clone()
            .oneshot(get("/api/throughput/live", Some(&cookie)))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), 4096)
            .await
            .unwrap();
        assert_eq!(
            std::str::from_utf8(&body).unwrap(),
            format!(
                r#"{{"at":{},"rates":[{{"target":null,"socket":"session","sentPerSec":0,"receivedPerSec":4}}]}}"#,
                now - 9
            )
        );

        let app = router(router_config(), Throughput::default(), None);
        let cookie = log_in(app.clone()).await;
        let response = app
            .clone()
            .oneshot(get("/api/throughput", Some(&cookie)))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        let response = app
            .oneshot(get("/api/throughput/live", Some(&cookie)))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }
}
