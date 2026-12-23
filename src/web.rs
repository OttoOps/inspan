use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Extension, Path, RawQuery, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use futures_util::stream;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::sync::broadcast::error::{RecvError, TryRecvError};

use crate::app::App;
use crate::board::{
    CardRef, Issue, LaunchArgs, ModelSettingBody, T3Unreachable, Tracker, parse_issue, parse_launch_issue,
};
use crate::board_layouts::{LayoutDeleted, LayoutError, MAX_BODY_BYTES as LAYOUT_BODY_LIMIT};
use crate::board_overrides::{ProjectModelClearBody, RepoModelClearBody};
use crate::board_theme_sessions::{SessionError, ThemeTurnBody};
use crate::board_themes::{MAX_BODY_BYTES as THEME_BODY_LIMIT, ThemeDescribeBody, ThemeError, ThemeExpect};
use crate::board_workflow::{
    RepoOverrideBody, RepoOverrideClearBody, RepoRoleBody, RepoRoleClearBody, StaleRev, WorkflowSlotBody,
    WorkflowTierBody, WorkflowTierClearBody,
};
use crate::clock::iso;
use crate::config::{BoardRemoteConfig, RemoteMode, RemoteOrigin};
use crate::config_edit::{FieldError, Rejected, Stale};
use crate::contexts::{ContextBody, ContextDeleted, ContextError, ContextList, ContextSaved};
use crate::flow_bulk::BulkFlowArgs;
use crate::flow_run::{RunAction, RunArgs, RunChildAction};
use crate::flow_triage::{TriageApplyArgs, TriageDismissArgs, TriageRunning};
use crate::issues::{FlowEdgeArgs, FlowIssueUpdateArgs, FlowOptInArgs};
use crate::launch_line::{self, LaunchLine, ResolveLine};
use crate::pairing::{self, CookieExtract};
use crate::server::{RequestKind, SingleHeader, classify_request, is_own_loopback_host_str, single_header};
use crate::settings::SettingsBody;
use crate::store::{LaunchModel, ModelOverrides};
use crate::theme::openvsx::{INSTALL_BODY_MAX as OPENVSX_BODY_LIMIT, OpenVsxError, OpenVsxInstallBody};
use crate::typesafe_key::{KeyRefused, TypesafeKeyBody};

mod app;
mod voice;

pub use app::EMBEDDED as WEB_EMBEDDED;

#[cfg(test)]
pub(crate) use voice::VoiceStatus;

pub const CSRF_HEADER: &str = "x-inspan-csrf";
pub const LEGACY_CSRF_HEADER: &str = "x-t3cm-csrf";
const PAIR_PAGE: &str = include_str!("pair.html");
const ICON_SVG: &str = include_str!("../assets/icon.svg");
const PCM_WORKLET_JS: &str = include_str!("pcm-worklet.js");
const ICON_192_PNG: &[u8] = include_bytes!("icon-192.png");
const ICON_512_PNG: &[u8] = include_bytes!("icon-512.png");
const MANIFEST_JSON: &str = concat!(
    r##"{"name":"Inspan","short_name":"Inspan","description":"Inspan workflow board","##,
    r##""start_url":"/","scope":"/","display":"standalone","##,
    r##""background_color":"#0c1017","theme_color":"#131c2b","##,
    r##""icons":["##,
    r##"{"src":"/icon.svg","sizes":"any","type":"image/svg+xml","purpose":"any maskable"},"##,
    r##"{"src":"/icon-192.png","sizes":"192x192","type":"image/png","purpose":"any"},"##,
    r##"{"src":"/icon-512.png","sizes":"512x512","type":"image/png","purpose":"any"}"##,
    r##"]}"##,
);
const MAX_LAUNCH: usize = 20;
const KEEPALIVE: Duration = Duration::from_secs(25);
const SETTLE: Duration = Duration::from_millis(150);
const SESSION_CHECK: Duration = Duration::from_secs(1);
const PAIR_CSP: &str = "default-src 'none'; script-src 'self' 'unsafe-inline'; style-src 'unsafe-inline'; connect-src 'self'; \
img-src 'self' data:; manifest-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";
const STATIC_CSP: &str = "default-src 'none'; frame-ancestors 'none'";
const AUTH_PAGE_CSP: &str =
    "default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

#[derive(Clone, Debug)]
struct AuthSession {
    seq: Option<i64>,
    tailscale_login: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AuthErrorKind {
    RemoteDisabled,
    OriginMismatch,
    PairingRequired,
    SessionInvalid,
    TailscaleMissing,
    TailscaleDenied,
    TailscaleUnavailable,
    Internal,
}

#[derive(Clone, Debug)]
struct AuthError {
    status: StatusCode,
    message: &'static str,
    kind: AuthErrorKind,
    login: Option<String>,
}

impl AuthError {
    fn plain(status: StatusCode, message: &'static str, kind: AuthErrorKind) -> Self {
        Self { status, message, kind, login: None }
    }

    fn tailscale_denied(login: &str) -> Self {
        Self {
            status: StatusCode::FORBIDDEN,
            message: "Tailscale user is not allowed to access this board",
            kind: AuthErrorKind::TailscaleDenied,
            login: Some(login.to_string()),
        }
    }

    fn supports_html_screen(&self) -> bool {
        matches!(
            self.kind,
            AuthErrorKind::PairingRequired
                | AuthErrorKind::SessionInvalid
                | AuthErrorKind::TailscaleMissing
                | AuthErrorKind::TailscaleDenied
                | AuthErrorKind::TailscaleUnavailable
        )
    }

    fn into_json_response(self) -> Response {
        let auth = match self.kind {
            AuthErrorKind::PairingRequired => Some(json!({
                "kind": "pairing",
                "reason": "missing",
                "pairingUrl": "/pair",
            })),
            AuthErrorKind::SessionInvalid => Some(json!({
                "kind": "pairing",
                "reason": "expired",
                "pairingUrl": "/pair",
            })),
            AuthErrorKind::TailscaleMissing => Some(json!({"kind": "tailscale_missing"})),
            AuthErrorKind::TailscaleDenied => Some(json!({
                "kind": "tailscale_denied",
                "login": self.login,
            })),
            AuthErrorKind::TailscaleUnavailable => Some(json!({"kind": "tailscale_unavailable"})),
            AuthErrorKind::RemoteDisabled => Some(json!({"kind": "remote_disabled"})),
            AuthErrorKind::OriginMismatch | AuthErrorKind::Internal => None,
        };
        let body = match auth {
            Some(a) => json!({"error": self.message, "auth": a}),
            None => json!({"error": self.message}),
        };
        json_ok(self.status, body)
    }

    fn into_html_response(self) -> Response {
        let (title, lead, hint, cmd, show_pair) = match self.kind {
            AuthErrorKind::PairingRequired => (
                "Sign in to the Inspan board",
                "This browser needs a remote pairing session to open the board.".to_string(),
                "Run on the host, then scan the QR code or open the pairing link:",
                "inspan board pair",
                true,
            ),
            AuthErrorKind::SessionInvalid => (
                "Session expired or revoked",
                "This browser's remote session is no longer valid. Pair this device again to continue.".to_string(),
                "Run on the host, then scan the QR code or open the pairing link:",
                "inspan board pair",
                true,
            ),
            AuthErrorKind::TailscaleDenied => {
                let lead = match self.login.as_deref() {
                    Some(login) => format!(
                        "Signed in via Tailscale as <code>{}</code>, which is not allowed to access this board.",
                        escape_html(login)
                    ),
                    None => "Your Tailscale account is not allowed to access this board.".to_string(),
                };
                (
                    "Access denied",
                    lead,
                    "Switch Tailscale accounts on this device, or set board.remote.allowUsers in inspan's config.json on the host (include the host's own Tailscale login too, since a non-empty list replaces the default) and restart inspan.",
                    "",
                    false,
                )
            }
            AuthErrorKind::TailscaleUnavailable => (
                "Tailscale sign-in required",
                "The host could not verify its Tailscale login to authorize this request.".to_string(),
                "Check Tailscale status and remote board health on the host:",
                "inspan doctor",
                false,
            ),
            AuthErrorKind::TailscaleMissing
            | AuthErrorKind::RemoteDisabled
            | AuthErrorKind::OriginMismatch
            | AuthErrorKind::Internal => (
                "Tailscale sign-in required",
                "This request did not carry a Tailscale user identity header.".to_string(),
                "Open the board through its Tailscale Serve HTTPS URL, or check the host:",
                "inspan doctor",
                false,
            ),
        };
        let pair_btn = if show_pair {
            r#"<a class="btn go" href="/pair">Open pairing page</a>"#.to_string()
        } else {
            String::new()
        };
        let retry_cls = if show_pair { "btn" } else { "btn go" };
        let cmd_block =
            if cmd.is_empty() { String::new() } else { format!(r#"<code class="cmd">{}</code>"#, escape_html(cmd)) };
        let html = format!(
            r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="color-scheme" content="light dark">
<title>{title} - Inspan</title>
<style>
  :root {{
    --canvas: #f3f3ef;
    --panel: #ffffff;
    --panel-2: #f7f7f4;
    --line: #83878d;
    --field: #7d8187;
    --ink: #1b1d20;
    --ink-2: #565b62;
    --go: #2f5bd3;
    --go-ink: #ffffff;
    --go-hover: #2549b0;
    --mono: ui-monospace, "SF Mono", "Cascadia Mono", Menlo, Consolas, monospace;
  }}
  @media (prefers-color-scheme: dark) {{
    :root {{
      --canvas: #0f1113;
      --panel: #181b1f;
      --panel-2: #1d2125;
      --line: #6e747c;
      --field: #7d848c;
      --ink: #eceef0;
      --ink-2: #a9aeb5;
      --go: #4268dc;
      --go-ink: #ffffff;
      --go-hover: #3a5fd0;
    }}
  }}
  * {{ box-sizing: border-box; }}
  body {{
    margin: 0;
    min-height: 100vh;
    min-height: 100dvh;
    display: grid;
    place-items: center;
    padding: 24px 16px max(24px, env(safe-area-inset-bottom, 0px));
    background: var(--canvas);
    color: var(--ink);
    font: 400 15px/1.5 system-ui, -apple-system, "Segoe UI", Roboto, sans-serif;
  }}
  main {{
    width: 100%;
    max-width: 460px;
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 8px;
    padding: 24px;
    display: grid;
    gap: 12px;
  }}
  h1 {{ margin: 0; font-size: 19px; line-height: 24px; font-weight: 600; }}
  p {{ margin: 0; color: var(--ink-2); font-size: 14px; line-height: 20px; }}
  code {{
    font-family: var(--mono);
    font-size: 13px;
    color: var(--ink);
  }}
  .cmd {{
    display: block;
    padding: 8px 10px;
    border: 1px solid var(--line);
    border-radius: 6px;
    background: var(--panel-2);
    overflow-wrap: anywhere;
    user-select: all;
  }}
  .acts {{ display: flex; flex-wrap: wrap; gap: 8px; margin-top: 4px; }}
  .btn {{
    display: inline-flex;
    align-items: center;
    justify-content: center;
    min-height: 36px;
    padding: 0 14px;
    border-radius: 6px;
    border: 1px solid var(--field);
    background: transparent;
    color: var(--ink);
    text-decoration: none;
    font-size: 14px;
    font-weight: 500;
  }}
  .btn:hover {{ background: var(--panel-2); }}
  .btn.go {{ background: var(--go); border-color: var(--go); color: var(--go-ink); font-weight: 600; }}
  .btn.go:hover {{ background: var(--go-hover); border-color: var(--go-hover); }}
  @media (max-width: 600px) {{
    .acts {{ flex-direction: column; }}
    .btn {{ min-height: 44px; width: 100%; }}
  }}
</style>
</head>
<body>
<main>
  <h1>{title}</h1>
  <p>{lead}</p>
  <p>{hint}</p>
  {cmd_block}
  <div class="acts">{pair_btn}<a class="{retry_cls}" href="/">Try again</a></div>
</main>
</body>
</html>"#,
            title = escape_html(title),
            lead = lead,
            hint = escape_html(hint),
            cmd_block = cmd_block,
            pair_btn = pair_btn,
            retry_cls = retry_cls,
        );
        (
            self.status,
            [
                (header::CONTENT_TYPE, "text/html; charset=utf-8"),
                (header::CACHE_CONTROL, "no-store"),
                (header::CONTENT_SECURITY_POLICY, AUTH_PAGE_CSP),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
                (header::REFERRER_POLICY, "no-referrer"),
            ],
            html,
        )
            .into_response()
    }
}

fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

fn accepts_html(headers: &HeaderMap) -> bool {
    headers.get_all(header::ACCEPT).iter().filter_map(|v| v.to_str().ok()).any(|v| {
        v.split(',').any(|part| {
            let mut segs = part.split(';');
            let media = segs.next().map(str::trim).unwrap_or("");
            if !media.eq_ignore_ascii_case("text/html") {
                return false;
            }
            !segs.any(|p| {
                let p = p.trim();
                p.strip_prefix("q=")
                    .or_else(|| p.strip_prefix("Q="))
                    .is_some_and(|q| q.trim().parse::<f32>().ok().is_some_and(|val| val == 0.0))
            })
        })
    })
}

#[derive(Clone)]
struct Web {
    app: Arc<App>,
    port: u16,
    remote: Option<(BoardRemoteConfig, RemoteOrigin)>,
    voice: Arc<voice::VoiceProxy>,
}

fn error(status: StatusCode, msg: impl Into<String>) -> Response {
    json_ok(status, json!({"error": msg.into()}))
}

fn json_ok(status: StatusCode, body: Value) -> Response {
    (status, [(header::CONTENT_TYPE, "application/json"), (header::CACHE_CONTROL, "no-store")], body.to_string())
        .into_response()
}

fn same_bytes(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn is_mutating(method: &Method) -> bool {
    !matches!(*method, Method::GET | Method::HEAD)
}

impl Web {
    fn check_local_origin(&self, headers: &HeaderMap) -> Option<Response> {
        let origin = match single_header(headers, header::ORIGIN.as_str()) {
            SingleHeader::Present(o) => o,
            SingleHeader::Missing => return None,
            SingleHeader::Invalid => return Some(error(StatusCode::FORBIDDEN, "cross-origin requests are refused")),
        };
        let Some(rest) = origin.strip_prefix("http://") else {
            return Some(error(StatusCode::FORBIDDEN, "cross-origin requests are refused"));
        };
        if !is_own_loopback_host_str(rest, self.port) {
            return Some(error(StatusCode::FORBIDDEN, "cross-origin requests are refused"));
        }
        None
    }

    fn check_remote_host_and_origin(&self, headers: &HeaderMap, origin: &RemoteOrigin) -> Result<(), AuthError> {
        match single_header(headers, "x-forwarded-proto") {
            SingleHeader::Missing => {}
            SingleHeader::Present(proto) if proto.eq_ignore_ascii_case("https") => {}
            SingleHeader::Present(_) | SingleHeader::Invalid => {
                return Err(AuthError::plain(
                    StatusCode::FORBIDDEN,
                    "remote board requests must arrive over https",
                    AuthErrorKind::OriginMismatch,
                ));
            }
        }
        let SingleHeader::Present(host) = single_header(headers, header::HOST.as_str()) else {
            return Err(AuthError::plain(
                StatusCode::FORBIDDEN,
                "remote request Host does not match board.remote.origin",
                AuthErrorKind::OriginMismatch,
            ));
        };
        let xfh = match single_header(headers, "x-forwarded-host") {
            SingleHeader::Missing => None,
            SingleHeader::Present(v) => Some(v),
            SingleHeader::Invalid => {
                return Err(AuthError::plain(
                    StatusCode::FORBIDDEN,
                    "remote request Host does not match board.remote.origin",
                    AuthErrorKind::OriginMismatch,
                ));
            }
        };
        let host_ok = match xfh {
            Some(forwarded) => {
                origin.matches_host(forwarded)
                    && (origin.matches_host(host) || is_own_loopback_host_str(host, self.port))
            }
            None => origin.matches_host(host),
        };
        if !host_ok {
            return Err(AuthError::plain(
                StatusCode::FORBIDDEN,
                "remote request Host does not match board.remote.origin",
                AuthErrorKind::OriginMismatch,
            ));
        }
        match single_header(headers, header::ORIGIN.as_str()) {
            SingleHeader::Missing => {}
            SingleHeader::Present(req_origin) if origin.matches_origin(req_origin) => {}
            SingleHeader::Present(_) | SingleHeader::Invalid => {
                return Err(AuthError::plain(
                    StatusCode::FORBIDDEN,
                    "cross-origin requests are refused",
                    AuthErrorKind::OriginMismatch,
                ));
            }
        }
        Ok(())
    }

    fn pairing_enabled(&self) -> bool {
        self.remote.as_ref().is_some_and(|(cfg, _)| cfg.pairing_enabled())
    }

    fn approval_origin(&self, kind: RequestKind, headers: &HeaderMap) -> Result<String, String> {
        match kind {
            RequestKind::Local => {
                let host = format!("127.0.0.1:{}", self.port);
                let origin = format!("http://{host}");
                let same_host =
                    matches!(single_header(headers, header::HOST.as_str()), SingleHeader::Present(h) if h == host);
                let same_origin = match single_header(headers, header::ORIGIN.as_str()) {
                    SingleHeader::Missing => true,
                    SingleHeader::Present(o) => o == origin,
                    SingleHeader::Invalid => false,
                };
                if !same_host || !same_origin {
                    return Err(format!("Use {origin} to pair this browser or approve a local request."));
                }
                Ok(origin)
            }
            RequestKind::Remote => self
                .remote
                .as_ref()
                .map(|(_, origin)| origin.canonical())
                .ok_or_else(|| "approval pairing is unavailable".to_string()),
        }
    }

    fn authenticate_pairing_cookie(&self, headers: &HeaderMap) -> Result<AuthSession, AuthError> {
        let raw = match pairing::extract_session_cookie(headers) {
            CookieExtract::Present(v) => v,
            CookieExtract::Missing => {
                return Err(AuthError::plain(
                    StatusCode::UNAUTHORIZED,
                    "remote board authentication is required",
                    AuthErrorKind::PairingRequired,
                ));
            }
            CookieExtract::Invalid => {
                return Err(AuthError::plain(
                    StatusCode::UNAUTHORIZED,
                    "remote board session is invalid or expired",
                    AuthErrorKind::SessionInvalid,
                ));
            }
        };
        let hash = pairing::hash_token(raw);
        let now = iso(self.app.clock.now());
        match self.app.store.board_session_verify(&hash, &now) {
            Ok(Some(session)) => Ok(AuthSession { seq: Some(session.seq), tailscale_login: None }),
            Ok(None) => Err(AuthError::plain(
                StatusCode::UNAUTHORIZED,
                "remote board session is invalid or expired",
                AuthErrorKind::SessionInvalid,
            )),
            Err(e) => {
                tracing::warn!("board session lookup failed: {e:#}");
                Err(AuthError::plain(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "session lookup failed",
                    AuthErrorKind::Internal,
                ))
            }
        }
    }

    async fn authenticate_tailscale(&self, cfg: &BoardRemoteConfig, headers: &HeaderMap) -> Result<String, AuthError> {
        let login = match single_header(headers, "tailscale-user-login") {
            SingleHeader::Present(v)
                if !v.is_empty()
                    && v == v.trim()
                    && !v.bytes().any(|b| b.is_ascii_whitespace() || b.is_ascii_control()) =>
            {
                v
            }
            SingleHeader::Missing | SingleHeader::Present(_) | SingleHeader::Invalid => {
                return Err(AuthError::plain(
                    StatusCode::UNAUTHORIZED,
                    "remote board authentication is required",
                    AuthErrorKind::TailscaleMissing,
                ));
            }
        };
        if !cfg.allow_users.is_empty() {
            if cfg.allow_users.iter().any(|u| u.eq_ignore_ascii_case(login)) {
                return Ok(login.to_string());
            }
            return Err(AuthError::tailscale_denied(login));
        }
        match self.app.tailscale_host_login_async().await {
            Ok(Some(host_login)) => {
                if host_login.eq_ignore_ascii_case(login) {
                    Ok(login.to_string())
                } else {
                    Err(AuthError::tailscale_denied(login))
                }
            }
            Ok(None) => Err(AuthError::plain(
                StatusCode::UNAUTHORIZED,
                "Tailscale host login is unavailable",
                AuthErrorKind::TailscaleUnavailable,
            )),
            Err(e) => {
                tracing::warn!("tailscale status lookup failed: {e}");
                Err(AuthError::plain(
                    StatusCode::UNAUTHORIZED,
                    "Tailscale host login is unavailable",
                    AuthErrorKind::TailscaleUnavailable,
                ))
            }
        }
    }

    async fn tailscale_login_still_allowed(&self, login: &str) -> bool {
        let Some((cfg, _)) = &self.remote else {
            return false;
        };
        if cfg.mode != RemoteMode::Tailscale {
            return false;
        }
        if !cfg.allow_users.is_empty() {
            return cfg.allow_users.iter().any(|u| u.eq_ignore_ascii_case(login));
        }
        matches!(
            self.app.tailscale_host_login_async().await,
            Ok(Some(ref host_login)) if host_login.eq_ignore_ascii_case(login)
        )
    }

    /// Authenticate a remote board request. Pairing-cookie auth verifies a
    /// hashed session cookie from `store.db`; Tailscale Serve auth verifies
    /// `Tailscale-User-Login` against `allowUsers` (defaulting to the host's
    /// own login) and layers `authenticate_pairing_cookie` when
    /// `requirePairing` is enabled.
    async fn authenticate_remote(
        &self,
        cfg: &BoardRemoteConfig,
        headers: &HeaderMap,
    ) -> Result<Option<AuthSession>, AuthError> {
        match cfg.mode {
            RemoteMode::Pairing => self.authenticate_pairing_cookie(headers).map(Some),
            RemoteMode::Tailscale => {
                let login = self.authenticate_tailscale(cfg, headers).await?;
                let seq = if cfg.require_pairing { self.authenticate_pairing_cookie(headers)?.seq } else { None };
                Ok(Some(AuthSession { seq, tailscale_login: Some(login) }))
            }
            RemoteMode::Off => Err(AuthError::plain(
                StatusCode::FORBIDDEN,
                "remote board access is disabled",
                AuthErrorKind::RemoteDisabled,
            )),
        }
    }

    async fn check_remote(&self, headers: &HeaderMap) -> Result<Option<AuthSession>, AuthError> {
        let Some((cfg, origin)) = &self.remote else {
            return Err(AuthError::plain(
                StatusCode::FORBIDDEN,
                "remote board access is disabled",
                AuthErrorKind::RemoteDisabled,
            ));
        };
        self.check_remote_host_and_origin(headers, origin)?;
        self.authenticate_remote(cfg, headers).await
    }

    fn check_csrf(&self, headers: &HeaderMap) -> Option<Response> {
        let sent = match single_header(headers, CSRF_HEADER) {
            SingleHeader::Missing => single_header(headers, LEGACY_CSRF_HEADER),
            sent => sent,
        };
        let ok = matches!(sent, SingleHeader::Present(t) if same_bytes(t.as_bytes(), self.app.csrf.as_bytes()));
        if !ok {
            return Some(error(StatusCode::FORBIDDEN, "missing or wrong X-Inspan-CSRF token; reload the board"));
        }
        None
    }
}

async fn board_guard(
    State(web): State<Web>,
    mut req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let is_root_html =
        req.method() == Method::GET && matches!(req.uri().path(), "/" | "/v2" | "/v2/") && accepts_html(req.headers());
    let headers = req.headers();
    let mutating = is_mutating(req.method());
    let kind = classify_request(headers, web.port);
    let session = match kind {
        RequestKind::Local => {
            if let Some(r) = web.check_local_origin(headers) {
                return r;
            }
            None
        }
        RequestKind::Remote => match web.check_remote(headers).await {
            Ok(session) => session,
            Err(err) => {
                if is_root_html && err.supports_html_screen() {
                    return err.into_html_response();
                }
                return err.into_json_response();
            }
        },
    };
    if mutating && let Some(r) = web.check_csrf(headers) {
        return r;
    }
    req.extensions_mut().insert(kind);
    if let Some(session) = session {
        req.extensions_mut().insert(session);
    }
    next.run(req).await
}

#[derive(Clone, Debug)]
struct SettingsLogin(String);

async fn settings_guard(
    State(web): State<Web>,
    Extension(kind): Extension<RequestKind>,
    session: Option<Extension<AuthSession>>,
    mut req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let _local = if req.method() != axum::http::Method::GET && req.uri().path().starts_with("/api/settings/unridden") {
        let Some(call) = web.app.drain.admit() else {
            return error(StatusCode::SERVICE_UNAVAILABLE, "Inspan is updating. Retry shortly.");
        };
        Some(call)
    } else {
        None
    };
    if kind == RequestKind::Local {
        return next.run(req).await;
    }
    let login = session.and_then(|Extension(s)| s.tailscale_login);
    match web.settings_owner(req.headers(), login).await {
        Ok(login) => {
            req.extensions_mut().insert(SettingsLogin(login));
            next.run(req).await
        }
        Err((status, why)) => error(status, why),
    }
}

impl Web {
    async fn settings_owner(
        &self,
        headers: &HeaderMap,
        login: Option<String>,
    ) -> Result<String, (StatusCode, &'static str)> {
        let refused = |why| Err((StatusCode::FORBIDDEN, why));
        let Some((cfg, _)) = self.remote.as_ref().filter(|(cfg, _)| cfg.mode == RemoteMode::Tailscale) else {
            return refused("board settings are only allowed from loopback or, in Tailscale mode, the board's owner");
        };
        if !matches!(single_header(headers, "x-forwarded-proto"), SingleHeader::Present(p) if p.eq_ignore_ascii_case("https"))
        {
            return refused("remote board settings need X-Forwarded-Proto: https");
        }
        let Some(login) = login else {
            return refused("remote board settings need a Tailscale login");
        };
        let owner = if cfg.settings_users.is_empty() {
            match self.app.tailscale_host_login_async().await {
                Ok(Some(host)) => host.eq_ignore_ascii_case(&login),
                Ok(None) | Err(_) => {
                    return Err((
                        StatusCode::SERVICE_UNAVAILABLE,
                        "could not read this host's Tailscale login to check board settings access; try again",
                    ));
                }
            }
        } else {
            cfg.settings_users.iter().any(|u| u.eq_ignore_ascii_case(&login))
        };
        if owner {
            Ok(login)
        } else {
            refused("this Tailscale login may not open board settings; see board.remote.settingsUsers")
        }
    }
}

#[derive(Clone)]
struct ApprovalOrigin(String);

async fn approval_pair_guard(
    State(web): State<Web>,
    mut req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let headers = req.headers();
    let kind = classify_request(headers, web.port);
    match kind {
        RequestKind::Local => {
            if let Some(r) = web.check_local_origin(headers) {
                return r;
            }
        }
        RequestKind::Remote => {
            let session = match web.check_remote(headers).await {
                Ok(session) => session,
                Err(err) => return err.into_json_response(),
            };
            if let Err((status, why)) = web.settings_owner(headers, session.and_then(|s| s.tailscale_login)).await {
                return error(status, why);
            }
        }
    }
    let origin = match web.approval_origin(kind, headers) {
        Ok(origin) => origin,
        Err(why) => return error(StatusCode::FORBIDDEN, why),
    };
    req.extensions_mut().insert(ApprovalOrigin(origin));
    next.run(req).await
}

async fn pair_guard(State(web): State<Web>, req: axum::extract::Request, next: axum::middleware::Next) -> Response {
    let is_pair_html = req.method() == Method::GET && req.uri().path() == "/pair" && accepts_html(req.headers());
    let headers = req.headers();
    match classify_request(headers, web.port) {
        RequestKind::Local => {
            if let Some(r) = web.check_local_origin(headers) {
                return r;
            }
            if !web.pairing_enabled() {
                return error(StatusCode::FORBIDDEN, "remote pairing is not enabled");
            }
            return error(
                StatusCode::FORBIDDEN,
                "remote pairing must be completed over the configured https:// origin",
            );
        }
        RequestKind::Remote => {
            let Some((cfg, origin)) = &web.remote else {
                return AuthError::plain(
                    StatusCode::FORBIDDEN,
                    "remote board access is disabled",
                    AuthErrorKind::RemoteDisabled,
                )
                .into_json_response();
            };
            if let Err(err) = web.check_remote_host_and_origin(headers, origin) {
                return err.into_json_response();
            }
            if !web.pairing_enabled() {
                return error(StatusCode::FORBIDDEN, "remote pairing is not enabled");
            }
            if cfg.mode == RemoteMode::Tailscale
                && let Err(err) = web.authenticate_tailscale(cfg, headers).await
            {
                if is_pair_html && err.supports_html_screen() {
                    return err.into_html_response();
                }
                return err.into_json_response();
            }
        }
    }
    next.run(req).await
}

fn body<T: DeserializeOwned>(raw: &Bytes) -> Result<T, String> {
    serde_json::from_slice(raw).map_err(|e| format!("bad request body: {e}"))
}

fn failed(app: &App, e: anyhow::Error) -> Response {
    let raw = format!("{e:#}");
    let missing = [
        "no open board card",
        "no board ticket",
        "no ask",
        "no new issue",
        "no triage",
        "no flow run",
        "no launch",
        "no pending launch",
    ]
    .iter()
    .any(|p| raw.starts_with(p));
    let status = if missing { StatusCode::NOT_FOUND } else { StatusCode::BAD_REQUEST };
    error(status, app.redact(raw))
}

async fn state(State(web): State<Web>) -> Response {
    match web.app.wf.snapshot() {
        Ok(v) => json_ok(StatusCode::OK, v),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, web.app.redact(format!("{e:#}"))),
    }
}

async fn message(State(web): State<Web>, Path(handle): Path<String>) -> Response {
    match web.app.store.msg_get(&handle) {
        Ok(Some(m)) => {
            let mut v = json!(m);
            if let Some(text) = web.app.wf.split_plan_text_in(&m.handle, &m.body) {
                v["planText"] = json!(text);
            }
            json_ok(StatusCode::OK, web.app.redact_board_value(v))
        }
        Ok(None) => error(StatusCode::NOT_FOUND, format!("no message {handle:?}")),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, web.app.redact(format!("{e:#}"))),
    }
}

async fn split_plan(State(web): State<Web>, Path(id): Path<String>) -> Response {
    match web.app.wf.split_plan_view(&id) {
        Some(plan) => json_ok(StatusCode::OK, web.app.redact_board_value(json!(plan))),
        None => error(StatusCode::NOT_FOUND, format!("no split plan {:?}", web.app.redact(id))),
    }
}

async fn pair_page() -> Response {
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
            (header::CONTENT_SECURITY_POLICY, PAIR_CSP),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::REFERRER_POLICY, "no-referrer"),
        ],
        PAIR_PAGE,
    )
        .into_response()
}

#[derive(Deserialize)]
struct PairBody {
    token: String,
    #[serde(default)]
    label: Option<String>,
}

fn is_json_content_type(headers: &HeaderMap) -> bool {
    let SingleHeader::Present(ct) = single_header(headers, header::CONTENT_TYPE.as_str()) else {
        return false;
    };
    ct.split(';').next().is_some_and(|m| m.trim().eq_ignore_ascii_case("application/json"))
}

async fn post_pair(
    State(web): State<Web>,
    approval: Option<Extension<ApprovalOrigin>>,
    headers: HeaderMap,
    raw: Bytes,
) -> Response {
    if !is_json_content_type(&headers) {
        return error(StatusCode::UNSUPPORTED_MEDIA_TYPE, "Content-Type must be application/json");
    }
    let b: PairBody = match body(&raw) {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    let label = match pairing::clean_label(b.label.as_deref()) {
        Ok(l) => l,
        Err(e) => return error(StatusCode::BAD_REQUEST, format!("{e:#}")),
    };
    let origin = approval.as_ref().map(|s| s.0.0.as_str());
    match pairing::redeem(&web.app.store, &b.token, label.as_deref(), web.app.clock.now(), origin) {
        Ok(Some((raw_session, session))) => {
            let mut resp = json_ok(StatusCode::OK, json!({"ok": true, "session": session}));
            let cookie = match origin {
                Some(_) => pairing::cookie_header(pairing::APPROVAL_COOKIE, &raw_session),
                None => pairing::session_cookie_header(&raw_session),
            };
            if let Ok(v) = HeaderValue::from_str(&cookie) {
                resp.headers_mut().insert(header::SET_COOKIE, v);
            }
            resp
        }
        Ok(None) => error(StatusCode::UNAUTHORIZED, "pairing token is invalid, expired, or already used"),
        Err(e) => {
            tracing::warn!("pairing redemption failed: {e:#}");
            error(StatusCode::INTERNAL_SERVER_ERROR, "pairing redemption failed")
        }
    }
}

fn session_valid(app: &App, session_seq: Option<i64>) -> bool {
    let Some(seq) = session_seq else {
        return true;
    };
    let now = iso(app.clock.now());
    match app.store.board_session_is_active(seq, &now) {
        Ok(active) => active,
        Err(e) => {
            tracing::warn!("board session check failed: {e:#}");
            false
        }
    }
}

async fn auth_still_valid(web: &Web, auth: Option<&AuthSession>) -> bool {
    let Some(auth) = auth else {
        return true;
    };
    if let Some(seq) = auth.seq
        && !session_valid(&web.app, Some(seq))
    {
        return false;
    }
    if let Some(login) = auth.tailscale_login.as_deref()
        && !web.tailscale_login_still_allowed(login).await
    {
        return false;
    }
    true
}

async fn events(State(web): State<Web>, session: Option<Extension<AuthSession>>) -> Response {
    let rx = web.app.wf.subscribe();
    let stop = web.app.stopping.subscribe();
    let mut ended = web.app.stopping.subscribe();
    let auth = session.map(|Extension(s)| s);
    let s = stream::unfold((web, rx, stop, auth, None::<String>), |(web, mut rx, mut stop, auth, last)| async move {
        let mut wait = last.is_some();
        loop {
            if *stop.borrow() {
                return None;
            }
            if !auth_still_valid(&web, auth.as_ref()).await {
                return None;
            }
            if wait {
                let mut got_event = false;
                while !got_event {
                    if auth.is_some() {
                        let mut check_auth = false;
                        tokio::select! {
                            r = rx.recv() => match r {
                                Ok(()) | Err(RecvError::Lagged(_)) => got_event = true,
                                Err(RecvError::Closed) => return None,
                            },
                            _ = stop.wait_for(|s| *s) => return None,
                            _ = tokio::time::sleep(SESSION_CHECK) => {
                                check_auth = true;
                            }
                        }
                        if check_auth && !auth_still_valid(&web, auth.as_ref()).await {
                            return None;
                        }
                    } else {
                        tokio::select! {
                            r = rx.recv() => match r {
                                Ok(()) | Err(RecvError::Lagged(_)) => got_event = true,
                                Err(RecvError::Closed) => return None,
                            },
                            _ = stop.wait_for(|s| *s) => return None,
                        }
                    }
                }
                tokio::time::sleep(SETTLE).await;
                while matches!(rx.try_recv(), Ok(()) | Err(TryRecvError::Lagged(_))) {}
                if *stop.borrow() {
                    return None;
                }
                if !auth_still_valid(&web, auth.as_ref()).await {
                    return None;
                }
            }
            wait = true;
            let snap = match web.app.wf.snapshot() {
                Ok(v) => v.to_string(),
                Err(e) => {
                    tracing::warn!("board snapshot failed: {}", web.app.redact(format!("{e:#}")));
                    continue;
                }
            };
            if last.as_deref() != Some(snap.as_str()) {
                let ev = Event::default().event("state").data(snap.clone());
                return Some((Ok::<_, Infallible>(ev), (web, rx, stop, auth, Some(snap))));
            }
        }
    });
    let s = futures_util::StreamExt::take_until(s, async move {
        let _ = ended.wait_for(|s| *s).await;
    });
    Sse::new(s).keep_alive(keep_alive()).into_response()
}

fn keep_alive() -> KeepAlive {
    KeepAlive::new().interval(KEEPALIVE).event(Event::default().event("ping").data("ping"))
}

#[derive(Deserialize)]
struct TextBody {
    text: String,
    #[serde(default)]
    at: Option<String>,
    #[serde(default)]
    token: Option<String>,
    #[serde(default)]
    decision: bool,
    #[serde(default)]
    check: Option<String>,
}

#[derive(Deserialize, Default)]
struct AtBody {
    #[serde(default)]
    at: Option<String>,
    #[serde(default)]
    token: Option<String>,
}

async fn decide_exception(
    State(web): State<Web>,
    Extension(kind): Extension<RequestKind>,
    Path(id): Path<String>,
    headers: HeaderMap,
    raw: Bytes,
) -> Response {
    let decision: crate::exception::Decision = match body(&raw) {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    let session = if decision.approves() {
        let origin = match web.approval_origin(kind, &headers) {
            Ok(origin) => origin,
            Err(why) => return error(StatusCode::FORBIDDEN, why),
        };
        match pairing::approval_session(&web.app.store, &headers, &origin, web.app.clock.now()) {
            Ok(Some(seq)) => Some(seq),
            Ok(None) => {
                let flag = match kind {
                    RequestKind::Local => format!(" --local --port {}", web.port),
                    RequestKind::Remote => String::new(),
                };
                return error(
                    StatusCode::FORBIDDEN,
                    format!(
                        "Pair this browser for approvals first. Run inspan board pair --approvals{flag} in your own terminal on the host."
                    ),
                );
            }
            Err(_) => return error(StatusCode::SERVICE_UNAVAILABLE, "could not check approval pairing"),
        }
    } else {
        None
    };
    match web.app.wf.decide_exception(&id, decision, session).await {
        Ok(v) => json_ok(StatusCode::OK, v),
        Err(e) => failed(&web.app, e),
    }
}

async fn answer(State(web): State<Web>, Path(id): Path<String>, raw: Bytes) -> Response {
    let b: TextBody = match body(&raw) {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    let want = CardRef { at: b.at.as_deref(), token: b.token.as_deref() };
    match web.app.wf.answer_reply(&id, &b.text, &want, b.decision, b.check.as_deref()).await {
        Ok(v) => json_ok(StatusCode::OK, v),
        Err(e) => failed(&web.app, e),
    }
}

async fn discuss(State(web): State<Web>, Path(id): Path<String>, raw: Bytes) -> Response {
    let b: TextBody = match body(&raw) {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    let want = CardRef { at: b.at.as_deref(), token: b.token.as_deref() };
    match web.app.wf.discuss_confirmed(&id, &b.text, &want, b.check.as_deref()).await {
        Ok(v) => json_ok(StatusCode::OK, v),
        Err(e) => failed(&web.app, e),
    }
}

async fn card_context(
    State(web): State<Web>,
    Extension(kind): Extension<RequestKind>,
    Path(id): Path<String>,
) -> Response {
    if kind == RequestKind::Remote {
        return error(StatusCode::FORBIDDEN, "a card's thread context is only shown on loopback");
    }
    match web.app.wf.card_context(&id).await {
        Ok(v) => json_ok(StatusCode::OK, web.app.redact_board_value(v)),
        Err(e) => failed(&web.app, e),
    }
}

async fn dismiss(State(web): State<Web>, Path(id): Path<String>, raw: Bytes) -> Response {
    let b: AtBody = if raw.is_empty() {
        AtBody::default()
    } else {
        match body(&raw) {
            Ok(b) => b,
            Err(e) => return error(StatusCode::BAD_REQUEST, e),
        }
    };
    match web.app.wf.dismiss_at(&id, &CardRef { at: b.at.as_deref(), token: b.token.as_deref() }).await {
        Ok(v) => json_ok(StatusCode::OK, v),
        Err(e) => failed(&web.app, e),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SnoozeBody {
    until: String,
    #[serde(default)]
    ready_when: Option<String>,
    #[serde(default)]
    at: Option<String>,
    token: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WakeBody {
    #[serde(default)]
    at: Option<String>,
    token: String,
}

async fn snooze(State(web): State<Web>, Path(id): Path<String>, raw: Bytes) -> Response {
    let b: SnoozeBody = match body(&raw) {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    let want = CardRef { at: b.at.as_deref(), token: Some(&b.token) };
    match web.app.wf.snooze_at(&id, &b.until, b.ready_when.as_deref(), &want).await {
        Ok(v) => json_ok(StatusCode::OK, v),
        Err(e) => failed(&web.app, e),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CloseEmptyOffer {
    at: String,
    token: String,
    membership: String,
}

async fn close_empty_offer(State(web): State<Web>, Path(id): Path<String>, raw: Bytes) -> Response {
    let b: CloseEmptyOffer = match body(&raw) {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    let want = CardRef { at: Some(&b.at), token: Some(&b.token) };
    match web.app.wf.close_empty_map_offer(&id, &want, &b.membership).await {
        Ok(()) => json_ok(StatusCode::OK, json!({"closed": true})),
        Err(e) => failed(&web.app, e),
    }
}

async fn wake(State(web): State<Web>, Path(id): Path<String>, raw: Bytes) -> Response {
    let b: WakeBody = match body(&raw) {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    match web.app.wf.wake_at(&id, &CardRef { at: b.at.as_deref(), token: Some(&b.token) }).await {
        Ok(v) => json_ok(StatusCode::OK, v),
        Err(e) => failed(&web.app, e),
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum LaunchItem {
    Ref(String),
    WithProject(Box<LaunchItemObj>),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LaunchItemObj {
    issue: String,
    #[serde(rename = "modelOverrides")]
    models: Option<ModelOverrides>,
    #[serde(default)]
    project: Option<String>,
    #[serde(default)]
    answer: Option<String>,
    #[serde(default)]
    suggestion: Option<String>,
}

#[derive(Deserialize)]
struct LaunchBody {
    issues: Vec<LaunchItem>,
    #[serde(default, rename = "modelOverrides")]
    models: ModelOverrides,
}

struct LaunchEntry {
    models: ModelOverrides,
    issue: String,
    project: Option<String>,
    answer: Option<String>,
    suggestion: Option<String>,
}

fn nonblank(s: Option<String>) -> Option<String> {
    s.map(|p| p.trim().to_string()).filter(|p| !p.is_empty())
}

async fn launch(State(web): State<Web>, raw: Bytes) -> Response {
    let started = std::time::Instant::now();
    let b: LaunchBody = match body(&raw) {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    let count = b
        .issues
        .iter()
        .filter(|item| match item {
            LaunchItem::Ref(issue) => !issue.trim().is_empty(),
            LaunchItem::WithProject(item) => !item.issue.trim().is_empty(),
        })
        .count();
    if count > MAX_LAUNCH {
        return error(StatusCode::BAD_REQUEST, format!("at most {MAX_LAUNCH} issues at a time"));
    }
    let entries: Vec<LaunchEntry> = b
        .issues
        .into_iter()
        .filter_map(|item| {
            let (issue, project, answer, suggestion, models) = match item {
                LaunchItem::Ref(issue) => (issue, None, None, None, None),
                LaunchItem::WithProject(item) => {
                    let LaunchItemObj { issue, project, answer, suggestion, models } = *item;
                    (issue, project, answer, suggestion, models)
                }
            };
            let issue = issue.trim().to_string();
            (!issue.is_empty()).then(|| LaunchEntry {
                models: models.unwrap_or_else(|| b.models.clone()),
                issue,
                project: nonblank(project),
                answer: nonblank(answer),
                suggestion: nonblank(suggestion),
            })
        })
        .collect();
    if entries.is_empty() {
        return error(StatusCode::BAD_REQUEST, "no issues given");
    }
    for e in &entries {
        for choice in [&e.models.ticket, &e.models.worker] {
            let blank = |s: &String| s.trim().is_empty();
            if match choice {
                LaunchModel::Inherit => false,
                LaunchModel::Pool { pool } => blank(pool),
                LaunchModel::Model { provider, model, effort } => {
                    blank(provider) || blank(model) || effort.as_ref().is_some_and(blank)
                }
            } {
                return error(StatusCode::BAD_REQUEST, "model overrides cannot contain blank values");
            }
        }
    }
    let mut results = Vec::new();
    let mut to_model = Vec::new();
    for e in entries {
        let r = match launch_line(&web, &e).await {
            Some(mut r) => {
                r["issue"] = json!(e.issue);
                r
            }
            None => {
                to_model
                    .push((results.len(), ResolveLine { line: e.issue, answer: e.answer, model_overrides: e.models }));
                Value::Null
            }
        };
        results.push(r);
    }
    let mut _batch = None;
    if !to_model.is_empty() {
        let lines: Vec<ResolveLine> = to_model.iter().map(|(_, l)| l.clone()).collect();
        _batch = web.app.wf.launch_batch_guard(&lines).await;
        let suggested = web.app.wf.suggest_launch_projects(&lines, started).await;
        let mut rest = Vec::new();
        for ((i, line), suggestion) in to_model.into_iter().zip(suggested) {
            match suggestion {
                Some(mut r) => {
                    r["issue"] = json!(line.line);
                    results[i] = r;
                }
                None => rest.push((i, line)),
            }
        }
        to_model = rest;
    }
    if !to_model.is_empty() {
        let lines = to_model.iter().map(|(_, l)| l.clone()).collect();
        match web.app.resolve_launch_batch(lines).await {
            Ok(pending) => {
                for ((i, _), r) in to_model.iter().zip(pending) {
                    results[*i] = r;
                }
            }
            Err(e) => {
                let why = web.app.t3.redact(format!("the board model could not take this line: {e:#}"));
                for (i, line) in &to_model {
                    results[*i] = json!({"ok": false, "issue": line.line, "resolution": "unresolved", "error": why});
                }
            }
        }
    }
    json_ok(StatusCode::OK, json!({"results": results}))
}

async fn launch_line(web: &Web, e: &LaunchEntry) -> Option<Value> {
    let wf = &web.app.wf;
    if let Some(token) = e.suggestion.as_deref() {
        let checked = match (e.project.as_deref(), e.answer.as_deref()) {
            (Some(project), None) => wf.confirm_launch_suggestion(token, &e.issue, project).await,
            _ => Err("the suggestion names no single project, so nothing launched. Send the line again.".into()),
        };
        let (issue, target) = match checked {
            Ok(checked) => checked,
            Err(error) => return Some(json!({"ok": false, "resolution": "suggested", "error": error})),
        };
        let args = LaunchArgs {
            node: None,
            issue,
            parent_issue: None,
            part: None,
            project: e.project.clone(),
            title: None,
            model: None,
            effort: None,
            profile: None,
            note: None,
        };
        let mut r = match wf
            .launch_ticket_for_board(
                args,
                e.models.clone(),
                false,
                Some(crate::launch_suggest::Pin { target, token: token.to_string() }),
            )
            .await
        {
            Ok(v) => v,
            Err(e) => json!({"ok": false, "error": web.app.t3.redact(format!("{e:#}"))}),
        };
        r["resolution"] = json!("ref");
        return Some(r);
    }
    let parsed_launch = parse_launch_issue(&e.issue);
    let canonical = parse_issue(&e.issue).is_none().then(|| parsed_launch.as_ref().map(Issue::slug)).flatten();
    let line = canonical.as_deref().unwrap_or(&e.issue);
    let jira_auto = parsed_launch
        .as_ref()
        .filter(|i| i.tracker == Tracker::Jira && e.project.is_none() && e.answer.is_none())
        .cloned();
    let (issue, project, resolution) = if let Some(jira) = parsed_launch.filter(|i| i.tracker == Tracker::Jira) {
        match wf.resolve_jira_launch(&jira, e.project.as_deref(), e.answer.as_deref()).await {
            Ok(LaunchLine::Resolved { issue, project }) => {
                let explicit = e.project.is_some() || e.answer.is_some();
                (issue, explicit.then_some(project), "ref")
            }
            Ok(LaunchLine::Clarify { question, options }) => return Some(launch_line::clarify(&question, &options)),
            Ok(LaunchLine::Unresolved(reason)) => {
                return Some(json!({"ok": false, "resolution": "unresolved", "error": reason}));
            }
            Ok(LaunchLine::Model) => return None,
            Err(err) => {
                let error = web.app.t3.redact(format!("{err:#}"));
                return Some(json!({"ok": false, "resolution": "ref", "error": error}));
            }
        }
    } else if e.project.is_some() || (e.answer.is_none() && parse_issue(line).is_some()) {
        (line.to_string(), e.project.clone(), "ref")
    } else {
        match wf.resolve_launch_line(line, e.answer.as_deref()).await {
            Ok(LaunchLine::Resolved { issue, project }) => (issue, Some(project), "shorthand"),
            Ok(LaunchLine::Clarify { question, options }) => return Some(launch_line::clarify(&question, &options)),
            Ok(LaunchLine::Model) => return None,
            Ok(LaunchLine::Unresolved(reason)) => {
                return Some(json!({"ok": false, "resolution": "unresolved", "error": reason}));
            }
            Err(e) => {
                let error = web.app.t3.redact(format!("could not list T3 projects: {e:#}"));
                return Some(json!({"ok": false, "resolution": "unresolved", "error": error}));
            }
        }
    };
    let args = LaunchArgs {
        node: None,
        issue: issue.clone(),
        parent_issue: None,
        part: None,
        project,
        title: None,
        model: None,
        effort: None,
        profile: None,
        note: None,
    };
    let mut r = match wf.launch_ticket_for_board(args, e.models.clone(), jira_auto.is_some(), None).await {
        Ok(v) => v,
        Err(e) => json!({"ok": false, "error": web.app.t3.redact(format!("{e:#}"))}),
    };
    if r["needsClarify"] == true
        && let Some(jira) = jira_auto
    {
        match wf.resolve_jira_launch(&jira, None, None).await {
            Ok(LaunchLine::Clarify { question, options }) => return Some(launch_line::clarify(&question, &options)),
            Ok(LaunchLine::Unresolved(reason)) => {
                return Some(json!({"ok": false, "resolution": "unresolved", "error": reason}));
            }
            _ => {
                if let Some(m) = r.as_object_mut() {
                    m.remove("needsClarify");
                    m.remove("label");
                }
            }
        }
    }
    r["resolution"] = json!(resolution);
    if resolution == "shorthand" {
        r["resolved"] = json!(issue);
    }
    Some(r)
}

async fn launch_status(State(web): State<Web>, Path(id): Path<String>) -> Response {
    match web.app.wf.launch_resolve_view(&id) {
        Ok(v) => json_ok(StatusCode::OK, web.app.redact_board_value(v)),
        Err(e) => failed(&web.app, e),
    }
}

#[derive(Deserialize)]
struct AskBody {
    question: String,
}

async fn ask(State(web): State<Web>, raw: Bytes) -> Response {
    let b: AskBody = match body(&raw) {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    match web.app.ask(&b.question).await {
        Ok(v) => json_ok(StatusCode::OK, v),
        Err(e) => failed(&web.app, e),
    }
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct CloseTicketBody {
    #[serde(default)]
    notify: bool,
}

async fn close_ticket(State(web): State<Web>, Path(thread): Path<String>, raw: Bytes) -> Response {
    let b: CloseTicketBody = if raw.is_empty() {
        CloseTicketBody::default()
    } else {
        match body(&raw) {
            Ok(b) => b,
            Err(e) => return error(StatusCode::BAD_REQUEST, e),
        }
    };
    match web.app.wf.close_ticket(&thread, b.notify).await {
        Ok(v) => json_ok(StatusCode::OK, v),
        Err(e) if e.is::<T3Unreachable>() => {
            error(StatusCode::SERVICE_UNAVAILABLE, web.app.t3.redact(format!("{e:#}")))
        }
        Err(e) => failed(&web.app, e),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PendingBody {
    #[serde(rename = "launchId")]
    launch_id: String,
}

async fn drop_pending(State(web): State<Web>, Path(label): Path<String>, raw: Bytes) -> Response {
    let b: PendingBody = match body(&raw) {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    match web.app.wf.drop_launch(&label, &b.launch_id).await {
        Ok(v) => json_ok(StatusCode::OK, v),
        Err(e) => failed(&web.app, e),
    }
}

async fn retry_pending(State(web): State<Web>, Path(label): Path<String>, raw: Bytes) -> Response {
    let b: PendingBody = match body(&raw) {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    match web.app.wf.retry_launch(&label, &b.launch_id).await {
        Ok(v) => json_ok(StatusCode::OK, v),
        Err(e) if e.is::<T3Unreachable>() => {
            error(StatusCode::SERVICE_UNAVAILABLE, web.app.t3.redact(format!("{e:#}")))
        }
        Err(e) => failed(&web.app, e),
    }
}

async fn settle_ticket(State(web): State<Web>, Path(thread): Path<String>) -> Response {
    match web.app.wf.settle_ticket(&thread).await {
        Ok(v) if v["t3"]["ok"] == false => error(
            StatusCode::BAD_GATEWAY,
            format!(
                "T3 did not settle the thread, so the ticket stays on the board: {}",
                v["t3"]["error"].as_str().unwrap_or("unknown error")
            ),
        ),
        Ok(v) => json_ok(StatusCode::OK, v),
        Err(e) => failed(&web.app, e),
    }
}

async fn restore_ticket(State(web): State<Web>, Path(thread): Path<String>) -> Response {
    match web.app.wf.restore_ticket(&thread).await {
        Ok(v) => json_ok(StatusCode::OK, v),
        Err(e) => failed(&web.app, e),
    }
}

async fn pause_link(State(web): State<Web>, Path(thread): Path<String>) -> Response {
    match web.app.wf.pause_link(&thread, true).await {
        Ok(v) => json_ok(StatusCode::OK, v),
        Err(e) => failed(&web.app, e),
    }
}

async fn resume_link(State(web): State<Web>, Path(thread): Path<String>) -> Response {
    match web.app.wf.pause_link(&thread, false).await {
        Ok(v) => json_ok(StatusCode::OK, v),
        Err(e) => failed(&web.app, e),
    }
}

async fn settle_ask(State(web): State<Web>, Path(id): Path<String>) -> Response {
    match web.app.wf.settle_ask(&id) {
        Ok(v) => json_ok(StatusCode::OK, v),
        Err(e) => failed(&web.app, e),
    }
}

async fn restore_ask(State(web): State<Web>, Path(id): Path<String>) -> Response {
    match web.app.wf.restore_ask(&id) {
        Ok(v) => json_ok(StatusCode::OK, v),
        Err(e) => failed(&web.app, e),
    }
}

#[derive(Deserialize)]
struct OpenBody {
    link: String,
}

async fn manifest() -> Response {
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "application/manifest+json; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
            (header::CONTENT_SECURITY_POLICY, STATIC_CSP),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::REFERRER_POLICY, "no-referrer"),
        ],
        MANIFEST_JSON,
    )
        .into_response()
}

async fn icon_svg() -> Response {
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "image/svg+xml; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
            (header::CONTENT_SECURITY_POLICY, STATIC_CSP),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::REFERRER_POLICY, "no-referrer"),
        ],
        ICON_SVG,
    )
        .into_response()
}

async fn pcm_worklet() -> Response {
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "text/javascript; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
            (header::CONTENT_SECURITY_POLICY, STATIC_CSP),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::REFERRER_POLICY, "no-referrer"),
        ],
        PCM_WORKLET_JS,
    )
        .into_response()
}

async fn icon_192() -> Response {
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "image/png"),
            (header::CACHE_CONTROL, "no-store"),
            (header::CONTENT_SECURITY_POLICY, STATIC_CSP),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::REFERRER_POLICY, "no-referrer"),
        ],
        ICON_192_PNG,
    )
        .into_response()
}

async fn icon_512() -> Response {
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "image/png"),
            (header::CACHE_CONTROL, "no-store"),
            (header::CONTENT_SECURITY_POLICY, STATIC_CSP),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::REFERRER_POLICY, "no-referrer"),
        ],
        ICON_512_PNG,
    )
        .into_response()
}

async fn open_link(State(web): State<Web>, Extension(kind): Extension<RequestKind>, raw: Bytes) -> Response {
    if kind == RequestKind::Remote {
        return error(StatusCode::FORBIDDEN, "opening desktop links is only allowed from loopback");
    }
    let b: OpenBody = match body(&raw) {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    match web.app.open_link(&b.link).await {
        Ok(v) => json_ok(StatusCode::OK, v),
        Err(e) => failed(&web.app, e),
    }
}

async fn settle_done(State(web): State<Web>) -> Response {
    match web.app.wf.settle_closed(None).await {
        Ok(v) => json_ok(StatusCode::OK, v),
        Err(e) => failed(&web.app, e),
    }
}

async fn list_new_issues(State(web): State<Web>) -> Response {
    match web.app.wf.new_issues_redacted() {
        Ok((issues, dismissed)) => json_ok(StatusCode::OK, json!({"issues": issues, "dismissed": dismissed})),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")),
    }
}

fn refresh_query(query: Option<&str>) -> Result<bool, String> {
    match query.unwrap_or_default() {
        "" => Ok(false),
        "refresh=1" => Ok(true),
        _ => Err("the only query parameter is refresh, once, as ?refresh=1".into()),
    }
}

async fn get_flow(State(web): State<Web>, uri: axum::http::Uri) -> Response {
    let refresh = match refresh_query(uri.query()) {
        Ok(r) => r,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    match web.app.wf.flow_board(refresh).await {
        Ok(v) => json_ok(StatusCode::OK, web.app.redact_board_value(v)),
        Err(e) => error(StatusCode::BAD_GATEWAY, web.app.t3.redact(format!("{e:#}"))),
    }
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct SyncFlowLinksBody {}

async fn post_flow_sync_links(State(web): State<Web>, raw: Bytes) -> Response {
    if !raw.is_empty()
        && let Err(e) = body::<SyncFlowLinksBody>(&raw)
    {
        return error(StatusCode::BAD_REQUEST, e);
    }
    match web.app.wf.sync_flow_links().await {
        Ok(res) => match serde_json::to_value(res) {
            Ok(v) => json_ok(StatusCode::OK, web.app.redact_value(v)),
            Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, web.app.t3.redact(format!("{e:#}"))),
        },
        Err(e) => error(StatusCode::BAD_GATEWAY, web.app.t3.redact(format!("{e:#}"))),
    }
}

async fn post_flow_edge(State(web): State<Web>, raw: Bytes) -> Response {
    let b: FlowEdgeArgs = match body(&raw) {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    match web.app.wf.edit_flow_edge(b).await {
        Ok(res) => match serde_json::to_value(res) {
            Ok(v) => json_ok(StatusCode::OK, web.app.redact_value(v)),
            Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, web.app.t3.redact(format!("{e:#}"))),
        },
        Err(e) => failed(&web.app, e),
    }
}

async fn post_flow_issue(State(web): State<Web>, raw: Bytes) -> Response {
    let b: FlowIssueUpdateArgs = match body(&raw) {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    match web.app.wf.update_flow_issue(b).await {
        Ok(res) => match serde_json::to_value(res) {
            Ok(v) => json_ok(StatusCode::OK, web.app.redact_value(v)),
            Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, web.app.t3.redact(format!("{e:#}"))),
        },
        Err(e) => failed(&web.app, e),
    }
}

async fn post_flow_opt_in(State(web): State<Web>, raw: Bytes) -> Response {
    let b: FlowOptInArgs = match body(&raw) {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    match web.app.wf.set_flow_opt_in(b).await {
        Ok(res) => match serde_json::to_value(res) {
            Ok(v) => json_ok(StatusCode::OK, web.app.redact_value(v)),
            Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, web.app.t3.redact(format!("{e:#}"))),
        },
        Err(e) => failed(&web.app, e),
    }
}

async fn post_flow_bulk(State(web): State<Web>, raw: Bytes) -> Response {
    let b: BulkFlowArgs = match body(&raw) {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    match web.app.wf.bulk_flow(b).await {
        Ok(res) => match serde_json::to_value(res) {
            Ok(v) => json_ok(StatusCode::OK, web.app.redact_value(v)),
            Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, web.app.t3.redact(format!("{e:#}"))),
        },
        Err(e) => failed(&web.app, e),
    }
}

async fn get_flow_runs(State(web): State<Web>) -> Response {
    match web.app.wf.run_list().await {
        Ok(runs) => json_ok(StatusCode::OK, web.app.redact_board_value(json!({"runs": runs}))),
        Err(e) => error(StatusCode::BAD_GATEWAY, web.app.t3.redact(format!("{e:#}"))),
    }
}

async fn post_flow_run_preview(State(web): State<Web>, raw: Bytes) -> Response {
    let b: BoardRunStart = match body(&raw) {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    let card_id = b.card.as_deref().map(str::trim).filter(|s| !s.is_empty());
    if card_id.is_none() && (b.at.is_some() || b.token.is_some()) {
        return error(StatusCode::BAD_REQUEST, "at and token require card");
    }
    let mut args = RunArgs {
        lane: b.lane,
        epic: b.epic,
        slots: b.slots,
        membership: b.membership,
        project: b.project,
        allow_open_prs: Vec::new(),
    };
    let exact_project = if let Some(id) = card_id {
        let want = CardRef { at: b.at.as_deref(), token: b.token.as_deref() };
        match web.app.wf.resolve_run_card(id, &want, &args).await {
            Ok(claim) => {
                if claim.project_id.is_some() {
                    args.project = None;
                }
                if let Some(url) = claim.map_url {
                    args.epic = Some(url);
                }
                claim.project_id
            }
            Err(e) => return failed(&web.app, e),
        }
    } else {
        None
    };
    match web.app.wf.run_preview_with_project(args, exact_project.as_deref()).await {
        Ok(res) => match serde_json::to_value(res) {
            Ok(v) => json_ok(StatusCode::OK, web.app.redact_value(v)),
            Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, web.app.t3.redact(format!("{e:#}"))),
        },
        Err(e) => failed(&web.app, e),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct BoardRunStart {
    #[serde(default)]
    lane: Option<String>,
    #[serde(default)]
    epic: Option<String>,
    #[serde(default)]
    slots: Option<usize>,
    #[serde(default)]
    membership: Option<String>,
    #[serde(default)]
    project: Option<String>,
    #[serde(default)]
    card: Option<String>,
    #[serde(default)]
    at: Option<String>,
    #[serde(default)]
    token: Option<String>,
}

async fn post_flow_run_start(State(web): State<Web>, raw: Bytes) -> Response {
    let b: BoardRunStart = match body(&raw) {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    let card_id = b.card.as_deref().map(str::trim).filter(|s| !s.is_empty());
    if card_id.is_none() && (b.at.is_some() || b.token.is_some()) {
        return error(StatusCode::BAD_REQUEST, "at and token require card");
    }
    let mut args = RunArgs {
        lane: b.lane,
        epic: b.epic,
        slots: b.slots,
        membership: b.membership,
        project: b.project,
        allow_open_prs: Vec::new(),
    };
    let card_claim = if let Some(id) = card_id {
        let want = CardRef { at: b.at.as_deref(), token: b.token.as_deref() };
        match web.app.wf.resolve_run_card(id, &want, &args).await {
            Ok(claim) => {
                if claim.project_id.is_some() {
                    args.project = None;
                }
                if let Some(url) = &claim.map_url {
                    args.epic = Some(url.clone());
                }
                Some(claim)
            }
            Err(e) => return failed(&web.app, e),
        }
    } else {
        None
    };
    match web.app.wf.run_start_claiming(args, card_claim).await {
        Ok(v) => json_ok(StatusCode::OK, web.app.redact_value(v)),
        Err(e) => failed(&web.app, e),
    }
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RunActionBody {}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RunChildActionBody {
    child: String,
}

async fn post_flow_run_action(
    State(web): State<Web>,
    Path((id, action)): Path<(String, String)>,
    raw: Bytes,
) -> Response {
    if let Some(child_action) = RunChildAction::parse(&action) {
        let b: RunChildActionBody = match body(&raw) {
            Ok(b) => b,
            Err(e) => return error(StatusCode::BAD_REQUEST, e),
        };
        return match web.app.wf.run_child_action(&id, &b.child, child_action).await {
            Ok(v) => json_ok(StatusCode::OK, web.app.redact_value(v)),
            Err(e) => failed(&web.app, e),
        };
    }
    if !raw.is_empty()
        && let Err(e) = body::<RunActionBody>(&raw)
    {
        return error(StatusCode::BAD_REQUEST, e);
    }
    let Some(action) = RunAction::parse(&action) else {
        return error(
            StatusCode::NOT_FOUND,
            format!("no flow run action {action:?}; use pause, resume, cancel, retry or drop"),
        );
    };
    match web.app.wf.run_set(&id, action).await {
        Ok(v) => json_ok(StatusCode::OK, web.app.redact_value(v)),
        Err(e) => failed(&web.app, e),
    }
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct TriageStartBody {}

async fn post_flow_triage(State(web): State<Web>, raw: Bytes) -> Response {
    if !raw.is_empty()
        && let Err(e) = body::<TriageStartBody>(&raw)
    {
        return error(StatusCode::BAD_REQUEST, e);
    }
    match web.app.start_flow_triage().await {
        Ok(v) => json_ok(StatusCode::OK, web.app.redact_board_value(v)),
        Err(e) if e.is::<TriageRunning>() => error(StatusCode::CONFLICT, web.app.t3.redact(format!("{e:#}"))),
        Err(e) => failed(&web.app, e),
    }
}

async fn post_flow_triage_apply(State(web): State<Web>, Path(id): Path<String>, raw: Bytes) -> Response {
    let b: TriageApplyArgs = match body(&raw) {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    match web.app.wf.apply_flow_triage(&id, b).await {
        Ok(res) => match serde_json::to_value(res) {
            Ok(v) => json_ok(StatusCode::OK, web.app.redact_board_value(v)),
            Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, web.app.t3.redact(format!("{e:#}"))),
        },
        Err(e) => failed(&web.app, e),
    }
}

async fn post_flow_triage_dismiss(State(web): State<Web>, Path(id): Path<String>, raw: Bytes) -> Response {
    let b: TriageDismissArgs = if raw.is_empty() {
        TriageDismissArgs { change_ids: Vec::new(), all: true }
    } else {
        match body(&raw) {
            Ok(b) => b,
            Err(e) => return error(StatusCode::BAD_REQUEST, e),
        }
    };
    match web.app.wf.dismiss_flow_triage(&id, b).await {
        Ok(v) => json_ok(StatusCode::OK, web.app.redact_board_value(v)),
        Err(e) => failed(&web.app, e),
    }
}

async fn launch_new_issue(State(web): State<Web>, Path(id): Path<String>, raw: Bytes) -> Response {
    let confirm: crate::issues::LaunchNewIssueConfirm = if raw.is_empty() {
        Default::default()
    } else {
        match body(&raw) {
            Ok(b) => b,
            Err(e) => return error(StatusCode::BAD_REQUEST, e),
        }
    };
    match web.app.wf.launch_new_issue_with(&id, confirm).await {
        Ok(v) => json_ok(StatusCode::OK, v),
        Err(e) => failed(&web.app, e),
    }
}

async fn dismiss_new_issue(State(web): State<Web>, Path(id): Path<String>) -> Response {
    match web.app.wf.dismiss_new_issue(&id).await {
        Ok(v) => json_ok(StatusCode::OK, v),
        Err(e) => failed(&web.app, e),
    }
}

async fn restore_new_issue(State(web): State<Web>, Path(id): Path<String>) -> Response {
    match web.app.wf.restore_new_issue(&id).await {
        Ok(v) => json_ok(StatusCode::OK, v),
        Err(e) => failed(&web.app, e),
    }
}

fn context_failed(app: &App, e: ContextError) -> Response {
    let status = match e {
        ContextError::Invalid(_) => StatusCode::BAD_REQUEST,
        ContextError::Missing(_) => StatusCode::NOT_FOUND,
        ContextError::Taken(_) => StatusCode::CONFLICT,
        ContextError::Store(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    error(status, app.t3.redact(e.to_string()))
}

async fn list_contexts(State(web): State<Web>) -> Response {
    match web.app.wf.contexts() {
        Ok(contexts) => json_ok(StatusCode::OK, json!(ContextList { contexts })),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")),
    }
}

async fn put_context(State(web): State<Web>, Path(id): Path<String>, raw: Bytes) -> Response {
    let b: ContextBody = match body(&raw) {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    match web.app.wf.put_context(&id, b) {
        Ok((created, context, rev)) => {
            json_ok(if created { StatusCode::CREATED } else { StatusCode::OK }, json!(ContextSaved { context, rev }))
        }
        Err(e) => context_failed(&web.app, e),
    }
}

async fn delete_context(State(web): State<Web>, Path(id): Path<String>) -> Response {
    match web.app.wf.delete_context(&id) {
        Ok(rev) => json_ok(StatusCode::OK, json!(ContextDeleted { deleted: id, rev })),
        Err(e) => context_failed(&web.app, e),
    }
}

fn layout_failed(app: &App, e: LayoutError) -> Response {
    let status = match e {
        LayoutError::Invalid(_) => StatusCode::BAD_REQUEST,
        LayoutError::Missing(_) => StatusCode::NOT_FOUND,
        LayoutError::Taken(_) => StatusCode::CONFLICT,
        LayoutError::Protected(_) => StatusCode::FORBIDDEN,
        LayoutError::Store(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    error(status, app.t3.redact(e.to_string()))
}

async fn get_board_layouts(State(web): State<Web>) -> Response {
    match web.app.wf.board_layouts() {
        Ok(v) => json_ok(StatusCode::OK, json!(v)),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, web.app.t3.redact(format!("{e:#}"))),
    }
}

async fn put_board_layout(State(web): State<Web>, Path(id): Path<String>, raw: Bytes) -> Response {
    match web.app.wf.put_board_layout(&id, &raw) {
        Ok((created, saved)) => json_ok(if created { StatusCode::CREATED } else { StatusCode::OK }, json!(saved)),
        Err(e) => layout_failed(&web.app, e),
    }
}

async fn delete_board_layout(State(web): State<Web>, Path(id): Path<String>) -> Response {
    match web.app.wf.delete_board_layout(&id) {
        Ok(()) => json_ok(StatusCode::OK, json!(LayoutDeleted { deleted: id })),
        Err(e) => layout_failed(&web.app, e),
    }
}

fn theme_failed(app: &App, e: ThemeError) -> Response {
    let status = match e {
        ThemeError::Invalid(_) | ThemeError::Refused(_) => StatusCode::BAD_REQUEST,
        ThemeError::Missing(_) => StatusCode::NOT_FOUND,
        ThemeError::Protected(_) => StatusCode::FORBIDDEN,
        ThemeError::Conflict(_) => StatusCode::PRECONDITION_FAILED,
        ThemeError::Stale(_) => StatusCode::CONFLICT,
        ThemeError::Store(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    match e {
        ThemeError::Refused(r) => json_ok(status, json!(r)),
        ThemeError::Stale(s) => json_ok(status, json!(s)),
        e => error(status, app.redact(e.to_string())),
    }
}

async fn get_board_themes(State(web): State<Web>) -> Response {
    match web.app.wf.board_themes() {
        Ok(v) => json_ok(StatusCode::OK, json!(v)),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, web.app.redact(format!("{e:#}"))),
    }
}

fn theme_expect(headers: &HeaderMap) -> ThemeExpect {
    let value = |name: header::HeaderName| {
        let parts: Vec<&str> = headers.get_all(name).iter().filter_map(|v| v.to_str().ok()).collect();
        (!parts.is_empty()).then(|| parts.join(","))
    };
    ThemeExpect::from_headers(value(header::IF_MATCH).as_deref(), value(header::IF_NONE_MATCH).as_deref())
}

async fn put_board_theme(State(web): State<Web>, Path(id): Path<String>, headers: HeaderMap, raw: Bytes) -> Response {
    match web.app.wf.put_board_theme(&id, &raw, &theme_expect(&headers)) {
        Ok((created, saved)) => json_ok(if created { StatusCode::CREATED } else { StatusCode::OK }, json!(saved)),
        Err(e) => theme_failed(&web.app, e),
    }
}

async fn delete_board_theme(
    State(web): State<Web>,
    Path(id): Path<String>,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
) -> Response {
    let expect = match draft_query(query.as_deref()) {
        Ok(true) => theme_expect(&headers).draft_only(),
        Ok(false) => theme_expect(&headers),
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    match web.app.wf.delete_board_theme(&id, &expect) {
        Ok(gone) => json_ok(StatusCode::OK, json!(gone)),
        Err(e) => theme_failed(&web.app, e),
    }
}

async fn describe_board_theme(State(web): State<Web>, raw: Bytes) -> Response {
    let b: ThemeDescribeBody = match body(&raw) {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    let file = match web.app.wf.describe_base(&b) {
        Ok(file) => file,
        Err(e) => return theme_failed(&web.app, e),
    };
    match web.app.theme_ask(&b.request, b.based_on.as_deref(), &file).await {
        Ok(v) => json_ok(StatusCode::OK, v),
        Err(e) => failed(&web.app, e),
    }
}

fn session_failed(app: &App, e: anyhow::Error) -> Response {
    let status = match e.downcast_ref::<SessionError>() {
        Some(SessionError::Invalid(_)) => StatusCode::BAD_REQUEST,
        Some(SessionError::Missing(_)) => StatusCode::NOT_FOUND,
        Some(SessionError::Busy(_)) => StatusCode::CONFLICT,
        None => return failed(app, e),
    };
    error(status, app.redact(format!("{e:#}")))
}

async fn start_theme_session(State(web): State<Web>, raw: Bytes) -> Response {
    let b: ThemeDescribeBody = match body(&raw) {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    let file = match web.app.wf.describe_base(&b) {
        Ok(file) => file,
        Err(e) => return theme_failed(&web.app, e),
    };
    match web.app.theme_session(&b.request, b.based_on.as_deref(), &file).await {
        Ok(v) => json_ok(StatusCode::CREATED, v),
        Err(e) => session_failed(&web.app, e),
    }
}

async fn get_theme_session(State(web): State<Web>, Path(id): Path<String>) -> Response {
    match web.app.wf.theme_session(&id) {
        Ok(s) => json_ok(StatusCode::OK, json!(s)),
        Err(e) => session_failed(&web.app, e),
    }
}

async fn end_theme_session(State(web): State<Web>, Path(id): Path<String>) -> Response {
    match web.app.wf.end_theme_session(&id).await {
        Ok(gone) => json_ok(StatusCode::OK, json!(gone)),
        Err(e) => session_failed(&web.app, e),
    }
}

async fn theme_session_turn(State(web): State<Web>, Path(id): Path<String>, raw: Bytes) -> Response {
    let b: ThemeTurnBody = match body(&raw) {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    match web.app.theme_session_turn(&id, b).await {
        Ok(v) => json_ok(StatusCode::OK, v),
        Err(e) => session_failed(&web.app, e),
    }
}

async fn pick_board_theme(State(web): State<Web>, raw: Bytes) -> Response {
    match web.app.wf.pick_board_theme(&raw) {
        Ok(picked) => json_ok(StatusCode::OK, json!(picked)),
        Err(e) => theme_failed(&web.app, e),
    }
}

fn openvsx_failed(e: OpenVsxError) -> Response {
    let status = match e {
        OpenVsxError::Invalid(_) => StatusCode::BAD_REQUEST,
        OpenVsxError::Missing(_) => StatusCode::NOT_FOUND,
        OpenVsxError::Refused(_) => StatusCode::UNPROCESSABLE_ENTITY,
        OpenVsxError::Upstream(_) => StatusCode::BAD_GATEWAY,
        OpenVsxError::Timeout(_) => StatusCode::GATEWAY_TIMEOUT,
    };
    error(status, e.to_string())
}

async fn openvsx_search(State(web): State<Web>, headers: HeaderMap, RawQuery(raw): RawQuery) -> Response {
    if let Some(refused) = web.check_csrf(&headers) {
        return refused;
    }
    let mut query = String::new();
    let mut offset = 0;
    let parsed = reqwest::Url::parse(&format!("http://q/?{}", raw.unwrap_or_default()));
    for (k, v) in parsed.iter().flat_map(|u| u.query_pairs().into_owned().collect::<Vec<_>>()) {
        match k.as_str() {
            "q" => query = v,
            "offset" => match v.parse() {
                Ok(n) => offset = n,
                Err(_) => return error(StatusCode::BAD_REQUEST, format!("offset {v:?} is not a number")),
            },
            _ => {}
        }
    }
    match web.app.openvsx.search(&query, offset).await {
        Ok(found) => json_ok(StatusCode::OK, json!(found)),
        Err(e) => openvsx_failed(e),
    }
}

async fn openvsx_install(State(web): State<Web>, raw: Bytes) -> Response {
    let wanted: OpenVsxInstallBody = match body(&raw) {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    match web.app.openvsx.install(wanted).await {
        Ok(installed) => json_ok(StatusCode::OK, json!(installed)),
        Err(e) => openvsx_failed(e),
    }
}

async fn get_models(State(web): State<Web>) -> Response {
    match web.app.wf.models_view().await {
        Ok(v) => json_ok(StatusCode::OK, v),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, web.app.t3.redact(format!("{e:#}"))),
    }
}

fn percent_decoded(v: &str) -> Option<String> {
    let mut out = String::new();
    let mut bytes = v.bytes();
    while let Some(b) = bytes.next() {
        let b = match b {
            b'%' => {
                let hex = [bytes.next()?, bytes.next()?];
                u8::from_str_radix(std::str::from_utf8(&hex).ok()?, 16).ok()?
            }
            b => b,
        };
        let c = char::from(b);
        if !c.is_ascii_alphanumeric() {
            return None;
        }
        out.push(c);
    }
    Some(out)
}

fn draft_query(query: Option<&str>) -> Result<bool, String> {
    match query {
        None | Some("") => Ok(false),
        Some("draft" | "draft=" | "draft=1" | "draft=true") => Ok(true),
        Some(_) => Err("the only query parameter is draft, once, such as ?draft".into()),
    }
}

fn window_query(query: Option<&str>) -> Result<Option<String>, String> {
    let mut window = None;
    for pair in query.unwrap_or_default().split('&').filter(|p| !p.is_empty()) {
        match pair.split_once('=').map(|(k, v)| (k, percent_decoded(v))) {
            Some(("window", Some(v))) if window.is_none() => window = Some(v),
            _ => return Err("the only query parameter is window, once, such as ?window=24h".into()),
        }
    }
    Ok(window)
}

async fn get_usage_stats(State(web): State<Web>, uri: axum::http::Uri) -> Response {
    let window = match window_query(uri.query()) {
        Ok(w) => w,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    match web.app.wf.usage_stats(window.as_deref()).await {
        Ok(v) => json_ok(StatusCode::OK, web.app.redact_value(v)),
        Err(e) if e.to_string().starts_with("wf.usageStats:") => error(StatusCode::BAD_REQUEST, format!("{e:#}")),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, web.app.t3.redact(format!("{e:#}"))),
    }
}

async fn put_ticket_model(State(web): State<Web>, raw: Bytes) -> Response {
    let b: ModelSettingBody = match body(&raw) {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    match web.app.wf.set_model_slot("ticket", b).await {
        Ok(v) => json_ok(StatusCode::OK, v),
        Err(e) => failed(&web.app, e),
    }
}

async fn put_worker_model(State(web): State<Web>, raw: Bytes) -> Response {
    let b: ModelSettingBody = match body(&raw) {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    match web.app.wf.set_model_slot("worker", b).await {
        Ok(v) => json_ok(StatusCode::OK, v),
        Err(e) => failed(&web.app, e),
    }
}

async fn delete_worker_model(State(web): State<Web>) -> Response {
    match web.app.wf.clear_model_slot("worker").await {
        Ok(v) => json_ok(StatusCode::OK, v),
        Err(e) => failed(&web.app, e),
    }
}

async fn put_ask_model(State(web): State<Web>, raw: Bytes) -> Response {
    let b: ModelSettingBody = match body(&raw) {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    match web.app.wf.set_ask_model(b).await {
        Ok(v) => json_ok(StatusCode::OK, v),
        Err(e) => failed(&web.app, e),
    }
}

fn settings_failed(app: &App, e: anyhow::Error) -> Response {
    if let Some(rejected) = e.downcast_ref::<Rejected>() {
        let body = json!({"error": rejected.to_string(), "errors": rejected.errors});
        return json_ok(StatusCode::UNPROCESSABLE_ENTITY, app.redact_value(body));
    }
    let status = if e.is::<Stale>() { StatusCode::CONFLICT } else { StatusCode::INTERNAL_SERVER_ERROR };
    error(status, app.redact(format!("{e:#}")))
}

async fn get_settings(State(web): State<Web>) -> Response {
    match web.app.wf.settings().await {
        Ok(v) => json_ok(StatusCode::OK, json!(v)),
        Err(e) => settings_failed(&web.app, e),
    }
}

async fn put_settings(State(web): State<Web>, remote: Option<Extension<SettingsLogin>>, raw: Bytes) -> Response {
    if let Some(field) = std::str::from_utf8(&raw).ok().and_then(crate::typesafe::repeated_in_settings) {
        let message = format!("{field} appears more than once");
        return settings_failed(&web.app, Rejected { errors: vec![FieldError { field, message }] }.into());
    }
    let b: SettingsBody = match body(&raw) {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    match web.app.wf.save_settings(b).await {
        Ok(saved) => {
            if let Some(Extension(SettingsLogin(login))) = remote {
                tracing::info!(login = %login, keys = ?saved.changed, "remote board settings saved");
            }
            json_ok(StatusCode::OK, json!(saved))
        }
        Err(e) => settings_failed(&web.app, e),
    }
}

fn key_failed(app: &App, e: anyhow::Error) -> Response {
    match e.downcast_ref::<KeyRefused>() {
        Some(refused) if refused.is_conflict() => error(StatusCode::CONFLICT, refused.to_string()),
        Some(refused) => error(StatusCode::UNPROCESSABLE_ENTITY, refused.to_string()),
        None => settings_failed(app, e),
    }
}

fn log_remote_key(remote: Option<Extension<SettingsLogin>>, what: &str) {
    if let Some(Extension(SettingsLogin(login))) = remote {
        tracing::info!(login = %login, "remote board TypeSafe key {what}");
    }
}

async fn get_typesafe_key(State(web): State<Web>) -> Response {
    match web.app.wf.typesafe_key_status().await {
        Ok(status) => json_ok(StatusCode::OK, json!(status)),
        Err(e) => key_failed(&web.app, e),
    }
}

async fn put_typesafe_key(State(web): State<Web>, remote: Option<Extension<SettingsLogin>>, raw: Bytes) -> Response {
    let parsed = serde_json::from_slice::<Value>(&raw).ok().filter(Value::is_object);
    let Some(b) = parsed.and_then(|v| serde_json::from_value::<TypesafeKeyBody>(v).ok()) else {
        return error(StatusCode::BAD_REQUEST, r#"bad request body: send {"key": "<the API key>"}"#);
    };
    match web.app.wf.set_typesafe_key(b).await {
        Ok(status) => {
            log_remote_key(remote, "saved");
            json_ok(StatusCode::OK, json!(status))
        }
        Err(e) => key_failed(&web.app, e),
    }
}

async fn delete_typesafe_key(State(web): State<Web>, remote: Option<Extension<SettingsLogin>>) -> Response {
    match web.app.wf.remove_typesafe_key().await {
        Ok(status) => {
            log_remote_key(remote, "removed");
            json_ok(StatusCode::OK, json!(status))
        }
        Err(e) => {
            log_remote_key(remote, "removal failed");
            key_failed(&web.app, e)
        }
    }
}

async fn test_typesafe_key(State(web): State<Web>) -> Response {
    let tested = web.app.wf.test_typesafe_key().await;
    json_ok(StatusCode::OK, web.app.redact_value(json!(tested)))
}

async fn get_workflow(State(web): State<Web>) -> Response {
    match web.app.wf.workflow_view().await {
        Ok(v) => json_ok(StatusCode::OK, v),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, web.app.redact(format!("{e:#}"))),
    }
}

async fn put_workflow_slot(State(web): State<Web>, Path(slot): Path<String>, raw: Bytes) -> Response {
    let b: WorkflowSlotBody = match body(&raw) {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    match web.app.wf.set_workflow_slot(&slot, b.value).await {
        Ok(v) => json_ok(StatusCode::OK, v),
        Err(e) => override_failed(&web.app, e),
    }
}

async fn delete_workflow_slot(State(web): State<Web>, Path(slot): Path<String>) -> Response {
    match web.app.wf.clear_workflow_slot(&slot).await {
        Ok(v) => json_ok(StatusCode::OK, v),
        Err(e) => override_failed(&web.app, e),
    }
}

fn override_failed(app: &App, e: anyhow::Error) -> Response {
    if e.is::<StaleRev>() {
        return error(StatusCode::CONFLICT, app.redact(format!("{e:#}")));
    }
    failed(app, e)
}

fn log_remote_override(remote: Option<Extension<SettingsLogin>>, slot: &str, repo: &str, what: &str) {
    if let Some(Extension(SettingsLogin(login))) = remote {
        tracing::info!(login = %login, repo = %repo, slot = %slot, "remote board repo override {what}");
    }
}

fn log_remote_tier(remote: Option<Extension<SettingsLogin>>, tier: &str, what: &str) {
    if let Some(Extension(SettingsLogin(login))) = remote {
        tracing::info!(login = %login, tier = %tier, "remote board workflow tier {what}");
    }
}

fn log_remote_role(remote: Option<Extension<SettingsLogin>>, repo: &str, role: &str, what: &str) {
    if let Some(Extension(SettingsLogin(login))) = remote {
        tracing::info!(login = %login, repo = %repo, role = %role, "remote board repo role binding {what}");
    }
}

async fn put_workflow_tier(State(web): State<Web>, remote: Option<Extension<SettingsLogin>>, raw: Bytes) -> Response {
    let b: WorkflowTierBody = match body(&raw) {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    let tier = b.tier.clone();
    match web.app.wf.set_workflow_tier(b).await {
        Ok(v) => {
            log_remote_tier(remote, &tier, "saved");
            json_ok(StatusCode::OK, v)
        }
        Err(e) => override_failed(&web.app, e),
    }
}

async fn delete_workflow_tier(
    State(web): State<Web>,
    remote: Option<Extension<SettingsLogin>>,
    raw: Bytes,
) -> Response {
    let b: WorkflowTierClearBody = match body(&raw) {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    let tier = b.tier.clone();
    match web.app.wf.clear_workflow_tier(b).await {
        Ok(v) => {
            log_remote_tier(remote, &tier, "removed");
            json_ok(StatusCode::OK, v)
        }
        Err(e) => override_failed(&web.app, e),
    }
}

async fn put_repo_role(State(web): State<Web>, remote: Option<Extension<SettingsLogin>>, raw: Bytes) -> Response {
    let b: RepoRoleBody = match body(&raw) {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    let (repo, role) = (b.repo.clone(), b.role.clone());
    match web.app.wf.set_repo_role(b).await {
        Ok(v) => {
            log_remote_role(remote, &repo, &role, "saved");
            json_ok(StatusCode::OK, v)
        }
        Err(e) => override_failed(&web.app, e),
    }
}

async fn delete_repo_role(State(web): State<Web>, remote: Option<Extension<SettingsLogin>>, raw: Bytes) -> Response {
    let b: RepoRoleClearBody = match body(&raw) {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    let (repo, role) = (b.repo.clone(), b.role.clone());
    match web.app.wf.clear_repo_role(b).await {
        Ok(v) => {
            log_remote_role(remote, &repo, &role, "removed");
            json_ok(StatusCode::OK, v)
        }
        Err(e) => override_failed(&web.app, e),
    }
}

async fn put_repo_override(
    State(web): State<Web>,
    remote: Option<Extension<SettingsLogin>>,
    Path(slot): Path<String>,
    raw: Bytes,
) -> Response {
    let b: RepoOverrideBody = match body(&raw) {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    let repo = b.repo.clone();
    match web.app.wf.set_repo_override(&slot, b).await {
        Ok(v) => {
            log_remote_override(remote, &slot, &repo, "saved");
            json_ok(StatusCode::OK, v)
        }
        Err(e) => override_failed(&web.app, e),
    }
}

async fn delete_repo_override(
    State(web): State<Web>,
    remote: Option<Extension<SettingsLogin>>,
    Path(slot): Path<String>,
    raw: Bytes,
) -> Response {
    let b: RepoOverrideClearBody = match body(&raw) {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    let repo = b.repo.clone();
    match web.app.wf.clear_repo_override(&slot, b).await {
        Ok(v) => {
            log_remote_override(remote, &slot, &repo, "removed");
            json_ok(StatusCode::OK, v)
        }
        Err(e) => override_failed(&web.app, e),
    }
}

fn log_remote_launch_override(remote: Option<Extension<SettingsLogin>>, target: &str, role: &str, what: &str) {
    if let Some(Extension(SettingsLogin(login))) = remote {
        tracing::info!(login = %login, target = %target, role = %role, "remote board launch override {what}");
    }
}

async fn put_repo_model(
    State(web): State<Web>,
    remote: Option<Extension<SettingsLogin>>,
    Path(role): Path<String>,
    raw: Bytes,
) -> Response {
    match web.app.wf.set_repo_model(&role, &raw).await {
        Ok((repo, v)) => {
            log_remote_launch_override(remote, &repo, &role, "saved");
            json_ok(StatusCode::OK, v)
        }
        Err(e) => override_failed(&web.app, e),
    }
}

async fn delete_repo_model(
    State(web): State<Web>,
    remote: Option<Extension<SettingsLogin>>,
    Path(role): Path<String>,
    raw: Bytes,
) -> Response {
    let b: RepoModelClearBody = match body(&raw) {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    let repo = b.repo.clone();
    match web.app.wf.clear_repo_model(&role, b).await {
        Ok(v) => {
            log_remote_launch_override(remote, &repo, &role, "removed");
            json_ok(StatusCode::OK, v)
        }
        Err(e) => override_failed(&web.app, e),
    }
}

async fn put_project_model(
    State(web): State<Web>,
    remote: Option<Extension<SettingsLogin>>,
    Path(role): Path<String>,
    raw: Bytes,
) -> Response {
    match web.app.wf.set_project_model(&role, &raw).await {
        Ok((project, v)) => {
            log_remote_launch_override(remote, &project, &role, "saved");
            json_ok(StatusCode::OK, v)
        }
        Err(e) => override_failed(&web.app, e),
    }
}

async fn delete_project_model(
    State(web): State<Web>,
    remote: Option<Extension<SettingsLogin>>,
    Path(role): Path<String>,
    raw: Bytes,
) -> Response {
    let b: ProjectModelClearBody = match body(&raw) {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    let project = b.project.clone();
    match web.app.wf.clear_project_model(&role, b).await {
        Ok(v) => {
            log_remote_launch_override(remote, &project, &role, "removed");
            json_ok(StatusCode::OK, v)
        }
        Err(e) => override_failed(&web.app, e),
    }
}

async fn get_settings_pools(State(web): State<Web>) -> Response {
    match web.app.wf.pools().await {
        Ok(v) => json_ok(StatusCode::OK, web.app.redact_value(json!({"pools": v}))),
        Err(e) => settings_failed(&web.app, e),
    }
}

fn unridden_refused(app: &App, e: crate::unridden::Refused) -> Response {
    use crate::unridden::Refused;
    let status = match &e {
        Refused::Busy | Refused::NotRunning(_) => StatusCode::CONFLICT,
        Refused::Unsupported(_) => StatusCode::UNPROCESSABLE_ENTITY,
        Refused::NoSpace(_) => StatusCode::INSUFFICIENT_STORAGE,
        Refused::UnknownModel(_) | Refused::UnknownQuant(..) | Refused::NotInstalled(_) => StatusCode::NOT_FOUND,
        Refused::Failed(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    error(status, app.redact(e.to_string()))
}

fn no_unridden() -> Response {
    error(StatusCode::SERVICE_UNAVAILABLE, "this inspan keeps no state directory, so it cannot install Sidepull")
}

fn unridden_model(raw: &[u8]) -> Option<String> {
    serde_json::from_slice::<crate::unridden::UnriddenModelBody>(raw).ok().map(|b| b.model)
}

fn bad_unridden_body() -> Response {
    error(StatusCode::BAD_REQUEST, r#"bad request body: send {"model": "<model id>"}"#)
}

fn unridden_done(
    web: &Web,
    remote: Option<Extension<SettingsLogin>>,
    what: &str,
    done: Result<crate::unridden::UnriddenStatus, crate::unridden::Refused>,
    ok: StatusCode,
) -> Response {
    if let Some(Extension(SettingsLogin(login))) = remote {
        tracing::info!(login = %login, action = what, ok = done.is_ok(), "remote Sidepull settings change");
    }
    match done {
        Ok(status) => json_ok(ok, web.app.redact_value(json!(status))),
        Err(e) => unridden_refused(&web.app, e),
    }
}

async fn get_unridden(State(web): State<Web>) -> Response {
    let Some(m) = web.app.wf.unridden() else { return no_unridden() };
    json_ok(StatusCode::OK, web.app.redact_value(json!(m.status().await)))
}

async fn post_unridden_install(
    State(web): State<Web>,
    remote: Option<Extension<SettingsLogin>>,
    raw: Bytes,
) -> Response {
    let Some(m) = web.app.wf.unridden() else { return no_unridden() };
    let Ok(body) = serde_json::from_slice::<crate::unridden::UnriddenInstallBody>(&raw) else {
        return error(
            StatusCode::BAD_REQUEST,
            r#"bad request body: send {"model": "<model id>"} or {"model": "<model id>", "quant": "<quant id>"}"#,
        );
    };
    let before = m.installed().map(|i| i.weights);
    let done = m.install(&body.model, body.quant.as_deref()).await;
    if done.is_ok() {
        let wf = web.app.wf.clone();
        tokio::spawn(async move {
            m.wait().await;
            if m.installed().is_some_and(|i| Some(i.weights) != before) {
                wf.backfill_local_activity();
            }
        });
    }
    unridden_done(&web, remote, "install", done, StatusCode::ACCEPTED)
}

async fn post_unridden_cancel(
    State(web): State<Web>,
    remote: Option<Extension<SettingsLogin>>,
    raw: Bytes,
) -> Response {
    let Some(m) = web.app.wf.unridden() else { return no_unridden() };
    let job = if raw.iter().all(u8::is_ascii_whitespace) {
        None
    } else {
        match serde_json::from_slice::<crate::unridden::UnriddenCancelBody>(&raw) {
            Ok(b) => b.job,
            Err(_) => return error(StatusCode::BAD_REQUEST, r#"bad request body: send {} or {"job": "<job id>"}"#),
        }
    };
    let done = m.cancel(job.as_deref()).await;
    unridden_done(&web, remote, "cancel", done, StatusCode::OK)
}

async fn put_unridden_active(State(web): State<Web>, remote: Option<Extension<SettingsLogin>>, raw: Bytes) -> Response {
    let Some(m) = web.app.wf.unridden() else { return no_unridden() };
    let Some(model) = unridden_model(&raw) else { return bad_unridden_body() };
    let done = m.switch_worker(&model, &web.app.wf.unridden_run_config()).await;
    if done.is_ok() {
        web.app.wf.backfill_local_activity();
    }
    unridden_done(&web, remote, "activate", done, StatusCode::OK)
}

fn worker_done(
    web: &Web,
    remote: Option<Extension<SettingsLogin>>,
    what: &str,
    view: crate::unridden_run::UnriddenWorker,
    ok: StatusCode,
) -> Response {
    if let Some(Extension(SettingsLogin(login))) = remote {
        tracing::info!(login = %login, action = what, "remote Sidepull worker change");
    }
    json_ok(ok, web.app.redact_value(json!(view)))
}

async fn get_unridden_worker(State(web): State<Web>) -> Response {
    let Some(m) = web.app.wf.unridden() else { return no_unridden() };
    json_ok(StatusCode::OK, web.app.redact_value(json!(m.worker())))
}

async fn post_unridden_worker_start(State(web): State<Web>, remote: Option<Extension<SettingsLogin>>) -> Response {
    let Some(m) = web.app.wf.unridden() else { return no_unridden() };
    let view = m.start_worker(&web.app.wf.unridden_run_config()).await;
    if matches!(view.state, crate::unridden_run::WorkerState::Starting | crate::unridden_run::WorkerState::Ready) {
        web.app.wf.backfill_local_activity();
    }
    worker_done(&web, remote, "start", view, StatusCode::ACCEPTED)
}

async fn post_unridden_worker_stop(State(web): State<Web>, remote: Option<Extension<SettingsLogin>>) -> Response {
    let Some(m) = web.app.wf.unridden() else { return no_unridden() };
    let view = m.stop_worker().await;
    worker_done(&web, remote, "stop", view, StatusCode::OK)
}

async fn post_unridden_worker_unload(State(web): State<Web>, remote: Option<Extension<SettingsLogin>>) -> Response {
    let Some(m) = web.app.wf.unridden() else { return no_unridden() };
    let view = m.unload_worker().await;
    worker_done(&web, remote, "unload", view, StatusCode::OK)
}

async fn put_unridden_worker_model(
    State(web): State<Web>,
    remote: Option<Extension<SettingsLogin>>,
    raw: Bytes,
) -> Response {
    let Some(m) = web.app.wf.unridden() else { return no_unridden() };
    let Some(model) = unridden_model(&raw) else { return bad_unridden_body() };
    match m.switch_worker(&model, &web.app.wf.unridden_run_config()).await {
        Ok(_) => {
            web.app.wf.backfill_local_activity();
            worker_done(&web, remote, "switch", m.worker(), StatusCode::OK)
        }
        Err(e) => unridden_refused(&web.app, e),
    }
}

async fn post_unridden_test(State(web): State<Web>) -> Response {
    let Some(m) = web.app.wf.unridden() else { return no_unridden() };
    let tested = m.test_worker(&web.app.wf.unridden_run_config()).await;
    json_ok(StatusCode::OK, web.app.redact_value(json!(tested)))
}

async fn delete_unridden_model(
    State(web): State<Web>,
    remote: Option<Extension<SettingsLogin>>,
    Path(model): Path<String>,
) -> Response {
    let Some(m) = web.app.wf.unridden() else { return no_unridden() };
    let done = m.remove_model(&model).await;
    unridden_done(&web, remote, "remove model", done, StatusCode::OK)
}

async fn delete_unridden(State(web): State<Web>, remote: Option<Extension<SettingsLogin>>) -> Response {
    let Some(m) = web.app.wf.unridden() else { return no_unridden() };
    let done = m.remove_all().await;
    unridden_done(&web, remote, "remove", done, StatusCode::OK)
}

async fn get_components(State(web): State<Web>) -> Response {
    json_ok(StatusCode::OK, json!(web.app.wf.components().await))
}

async fn check_components(State(web): State<Web>) -> Response {
    web.app.wf.check_components(true).await;
    get_components(State(web)).await
}

async fn post_update_check(State(web): State<Web>) -> Response {
    if !crate::release::check_disabled(web.app.config().update_check) {
        web.app.wf.release_refresh.notify_one();
    }
    json_ok(StatusCode::ACCEPTED, json!({}))
}

async fn dismiss_update_offer(State(web): State<Web>, remote: Option<Extension<SettingsLogin>>) -> Response {
    match web.app.wf.dismiss_auto_update_offer() {
        Ok(()) => {
            if let Some(Extension(SettingsLogin(login))) = remote {
                tracing::info!(login = %login, "dismissed the automatic updates offer over a remote sign-in");
            }
            json_ok(StatusCode::OK, json!({}))
        }
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, web.app.redact(format!("{e:#}"))),
    }
}

async fn get_update_restart(State(web): State<Web>) -> Response {
    json_ok(StatusCode::OK, json!(web.app.wf.restart_view()))
}

async fn manage_drawbar(State(web): State<Web>, raw: Bytes) -> Response {
    let Ok(request) = serde_json::from_slice::<crate::components::drawbar::Request>(&raw) else {
        return error(StatusCode::BAD_REQUEST, "Choose a Drawbar action.");
    };
    let wf = web.app.wf.clone();
    match tokio::spawn(async move { wf.drawbar_action(request).await }).await {
        Ok(Ok(review)) => json_ok(StatusCode::OK, json!(review)),
        Ok(Err(reason)) => error(StatusCode::CONFLICT, reason),
        Err(_) => error(StatusCode::INTERNAL_SERVER_ERROR, "Could not finish the Drawbar action."),
    }
}

async fn update_inspan_component(State(web): State<Web>, raw: Bytes) -> Response {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields, rename_all = "camelCase")]
    struct Requested {
        version: String,
        window_start: Option<String>,
    }
    let Ok(request) = serde_json::from_slice::<Requested>(&raw) else {
        return error(StatusCode::BAD_REQUEST, "Choose an Inspan release.");
    };
    let Some(version) = crate::release::Version::parse(&request.version) else {
        return error(StatusCode::BAD_REQUEST, "Choose an Inspan release.");
    };
    let now = jiff::Timestamp::now();
    let window = match request.window_start.as_deref().map(str::parse::<jiff::Timestamp>) {
        None => now,
        Some(Ok(t)) if t >= now && t.duration_since(now).as_secs() <= 86400 => t,
        _ => return error(StatusCode::BAD_REQUEST, "Choose a restart window in the next 24 hours."),
    };
    if !web.app.wf.component_offered(&version) {
        return error(StatusCode::CONFLICT, "Check again and review the current release.");
    }
    update_response(&web, web.app.wf.start_selected(&version, window).await)
}

async fn cancel_inspan_component(State(web): State<Web>, raw: Bytes) -> Response {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Cancellation {
        id: String,
    }
    let Ok(request) = serde_json::from_slice::<Cancellation>(&raw) else {
        return error(StatusCode::BAD_REQUEST, "Choose the update to cancel.");
    };
    match web.app.wf.cancel_selected(&request.id) {
        Ok(true) => json_ok(StatusCode::OK, json!({})),
        Ok(false) => error(StatusCode::CONFLICT, "That update can no longer be cancelled. Check its progress."),
        Err(_) => error(StatusCode::INTERNAL_SERVER_ERROR, "Could not save the cancellation. Check its progress."),
    }
}

async fn post_update(State(web): State<Web>) -> Response {
    update_response(&web, web.app.wf.start_update().await)
}

fn update_response(
    web: &Web,
    result: Result<crate::board_update::UpdateProgress, Box<crate::board_update::StartRefused>>,
) -> Response {
    use crate::board_update::{ALREADY_UPDATING, StartRefused, UpdateRefused, UpdateStarted};
    let refused = |status, error: String, progress| json_ok(status, json!(UpdateRefused { error, progress }));
    match result.map_err(|e| *e) {
        Ok(progress) => json_ok(StatusCode::ACCEPTED, json!(UpdateStarted { progress })),
        Err(StartRefused::Busy(progress)) => refused(StatusCode::CONFLICT, ALREADY_UPDATING.into(), progress),
        Err(StartRefused::Unavailable) => refused(
            StatusCode::SERVICE_UNAVAILABLE,
            "this inspan cannot update itself from the board; run `inspan update`".into(),
            None,
        ),
        Err(StartRefused::Failed(why, progress)) => {
            refused(StatusCode::INTERNAL_SERVER_ERROR, web.app.redact(why), progress)
        }
    }
}

pub fn routes(app: Arc<App>, port: u16) -> Router {
    let remote = app.config().board.active_remote_config().map(|(cfg, origin)| (cfg.clone(), origin));
    let web = Web { app, port, remote, voice: Arc::new(voice::VoiceProxy::new()) };
    let settings = Router::new()
        .route("/api/cards/{id}/exception", post(decide_exception))
        .route("/api/settings", get(get_settings).put(put_settings))
        .route("/api/settings/pools", get(get_settings_pools))
        .route("/api/settings/typesafe-key", get(get_typesafe_key).put(put_typesafe_key).delete(delete_typesafe_key))
        .route("/api/settings/typesafe-key/test", post(test_typesafe_key))
        .route("/api/settings/unridden", get(get_unridden).delete(delete_unridden))
        .route("/api/settings/unridden/install", post(post_unridden_install))
        .route("/api/settings/unridden/cancel", post(post_unridden_cancel))
        .route("/api/settings/unridden/active", put(put_unridden_active))
        .route("/api/settings/unridden/models/{model}", delete(delete_unridden_model))
        .route("/api/settings/unridden/worker", get(get_unridden_worker))
        .route("/api/settings/unridden/worker/start", post(post_unridden_worker_start))
        .route("/api/settings/unridden/worker/stop", post(post_unridden_worker_stop))
        .route("/api/settings/unridden/worker/unload", post(post_unridden_worker_unload))
        .route("/api/settings/unridden/worker/model", put(put_unridden_worker_model))
        .route("/api/settings/unridden/test", post(post_unridden_test))
        .route("/api/settings/workflow", get(get_workflow))
        .route("/api/settings/workflow/tiers", put(put_workflow_tier).delete(delete_workflow_tier))
        .route("/api/settings/workflow/{slot}", put(put_workflow_slot).delete(delete_workflow_slot))
        .route("/api/settings/workflow/repos/roles", put(put_repo_role).delete(delete_repo_role))
        .route("/api/settings/workflow/repos/{slot}", put(put_repo_override).delete(delete_repo_override))
        .route("/api/models/repos/{role}", put(put_repo_model).delete(delete_repo_model))
        .route("/api/models/projects/{role}", put(put_project_model).delete(delete_project_model))
        .route("/api/settings/components", get(get_components))
        .route("/api/settings/components/check", post(check_components))
        .route("/api/settings/components/inspan", post(update_inspan_component))
        .route("/api/settings/components/inspan/cancel", post(cancel_inspan_component))
        .route("/api/settings/components/drawbar", post(manage_drawbar))
        .route("/api/update", post(post_update))
        .route("/api/update/check", post(post_update_check))
        .route("/api/update/offer/dismiss", post(dismiss_update_offer))
        .route_layer(axum::middleware::from_fn_with_state(web.clone(), settings_guard));
    let board = Router::new()
        .route("/", get(app::index))
        .route("/v2", get(app::old_home))
        .route("/v2/", get(app::old_home))
        .route("/assets/{*path}", get(app::asset))
        .route("/manifest.webmanifest", get(manifest))
        .route("/icon.svg", get(icon_svg))
        .route("/icon-192.png", get(icon_192))
        .route("/icon-512.png", get(icon_512))
        .route("/pcm-worklet.js", get(pcm_worklet))
        .route("/api/state", get(state))
        .route("/api/update/restart", get(get_update_restart))
        .route("/api/events", get(events))
        .route("/api/msg/{handle}", get(message))
        .route("/api/plans/{id}", get(split_plan))
        .route("/api/cards/{id}/context", get(card_context))
        .route("/api/cards/{id}/answer", post(answer))
        .route("/api/cards/{id}/discuss", post(discuss))
        .route("/api/cards/{id}/dismiss", post(dismiss))
        .route("/api/cards/{id}/snooze", post(snooze))
        .route("/api/cards/{id}/wake", post(wake))
        .route("/api/cards/{id}/close-empty-offer", post(close_empty_offer))
        .route("/api/launch", post(launch))
        .route("/api/launch/{id}", get(launch_status))
        .route("/api/ask", post(ask))
        .route("/api/models", get(get_models))
        .route("/api/usage-stats", get(get_usage_stats))
        .route("/api/models/ticket", put(put_ticket_model))
        .route("/api/models/worker", put(put_worker_model).delete(delete_worker_model))
        .route("/api/models/ask", put(put_ask_model))
        .route("/api/pending/{label}/drop", post(drop_pending))
        .route("/api/pending/{label}/retry", post(retry_pending))
        .route("/api/tickets/{thread}/close", post(close_ticket))
        .route("/api/tickets/{thread}/settle", post(settle_ticket))
        .route("/api/tickets/{thread}/restore", post(restore_ticket))
        .route("/api/links/{thread}/pause", post(pause_link))
        .route("/api/links/{thread}/resume", post(resume_link))
        .route("/api/asks/{id}/settle", post(settle_ask))
        .route("/api/asks/{id}/restore", post(restore_ask))
        .route("/api/settle-done", post(settle_done))
        .route("/api/new-issues", get(list_new_issues))
        .route("/api/new-issues/{id}/launch", post(launch_new_issue))
        .route("/api/new-issues/{id}/dismiss", post(dismiss_new_issue))
        .route("/api/new-issues/{id}/restore", post(restore_new_issue))
        .route("/api/flow", get(get_flow))
        .route("/api/flow/sync-links", post(post_flow_sync_links))
        .route("/api/flow/edge", post(post_flow_edge))
        .route("/api/flow/issue", post(post_flow_issue))
        .route("/api/flow/opt-in", post(post_flow_opt_in))
        .route("/api/flow/bulk", post(post_flow_bulk))
        .route("/api/flow/runs", get(get_flow_runs).post(post_flow_run_start))
        .route("/api/flow/runs/preview", post(post_flow_run_preview))
        .route("/api/flow/runs/{id}/{action}", post(post_flow_run_action))
        .route("/api/flow/triage", post(post_flow_triage))
        .route("/api/flow/triage/{id}/apply", post(post_flow_triage_apply))
        .route("/api/flow/triage/{id}/dismiss", post(post_flow_triage_dismiss))
        .route("/api/open", post(open_link))
        .route("/api/contexts", get(list_contexts))
        .route("/api/contexts/{id}", put(put_context).delete(delete_context))
        .route("/api/board/layouts", get(get_board_layouts))
        .route(
            "/api/board/layouts/{id}",
            put(put_board_layout).delete(delete_board_layout).layer(DefaultBodyLimit::max(LAYOUT_BODY_LIMIT)),
        )
        .route("/api/board/themes", get(get_board_themes))
        .route(
            "/api/board/themes/{id}",
            put(put_board_theme).delete(delete_board_theme).layer(DefaultBodyLimit::max(THEME_BODY_LIMIT)),
        )
        .route("/api/board/theme/describe", post(describe_board_theme).layer(DefaultBodyLimit::max(THEME_BODY_LIMIT)))
        .route("/api/board/theme/sessions", post(start_theme_session).layer(DefaultBodyLimit::max(THEME_BODY_LIMIT)))
        .route("/api/board/theme/sessions/{id}", get(get_theme_session).delete(end_theme_session))
        .route("/api/board/theme/sessions/{id}/turns", post(theme_session_turn))
        .route("/api/board/theme", put(pick_board_theme).layer(DefaultBodyLimit::max(THEME_BODY_LIMIT)))
        .route("/api/board/theme.css", get(app::theme_css))
        .route("/api/board/themes/openvsx/search", get(openvsx_search))
        .route(
            "/api/board/themes/openvsx/install",
            post(openvsx_install).layer(DefaultBodyLimit::max(OPENVSX_BODY_LIMIT)),
        )
        .route("/api/voice/status", get(voice::status))
        .route("/api/voice/stream-ticket", post(voice::stream_ticket))
        .route("/api/voice/stream", get(voice::stream))
        .route(
            "/api/voice/transcribe",
            post(voice::transcribe).layer(DefaultBodyLimit::max(voice::TRANSCRIBE_BODY_LIMIT)),
        )
        .route("/api/voice/post-process", post(voice::post_process))
        .merge(settings)
        .route_layer(axum::middleware::from_fn_with_state(web.clone(), board_guard))
        .with_state(web.clone());
    let approvals = Router::new()
        .route("/pair-approvals", get(pair_page))
        .route("/api/pair-approvals", post(post_pair))
        .route_layer(axum::middleware::from_fn_with_state(web.clone(), approval_pair_guard))
        .with_state(web.clone());
    let pair = Router::new()
        .route("/pair", get(pair_page))
        .route("/api/pair", post(post_pair))
        .route_layer(axum::middleware::from_fn_with_state(web.clone(), pair_guard))
        .with_state(web);
    board.merge(pair).merge(approvals)
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::StreamExt;

    #[tokio::test(start_paused = true)]
    async fn the_keepalive_is_a_ping_event_the_page_can_hear() {
        let quiet = futures_util::stream::pending::<Result<Event, Infallible>>();
        let mut body = Sse::new(quiet).keep_alive(keep_alive()).into_response().into_body().into_data_stream();
        let started = tokio::time::Instant::now();
        let first = body.next().await.unwrap().unwrap();
        assert_eq!(&first[..], b"event: ping\ndata: ping\n\n");
        assert_eq!(started.elapsed(), KEEPALIVE);
    }
}
