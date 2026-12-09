use axum::extract::{Path, State};
use axum::http::{HeaderValue, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};

use super::Web;
use crate::board_themes::{ActiveTheme, ThemeSheet};

mod embedded {
    include!(concat!(env!("OUT_DIR"), "/web.rs"));
}

pub const EMBEDDED: bool = embedded::BUILT;
const CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; \
img-src 'self' data:; manifest-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";
const INDEX: &str = "index.html";
const CSRF_PLACEHOLDER: &str = r#"<meta name="inspan-csrf" content="{{CSRF}}">"#;
const VERSION_PLACEHOLDER: &str = r#"<meta name="inspan-version" content="{{VERSION}}">"#;
const LAYOUT_PLACEHOLDER: &str = r#"<meta name="inspan-layout" content="{{LAYOUT}}">"#;
const THEME_PLACEHOLDER: &str = r#"<meta name="inspan-theme" content="{{THEME}}">"#;
const IMMUTABLE: &str = "private, max-age=31536000, immutable";
const NOT_BUILT: &str = r#"<!doctype html>
<html lang="en">
<head><meta charset="utf-8"><title>Inspan web app not built</title></head>
<body>
<h1>The web app is not in this build</h1>
<p>This inspan binary was built without <code>web/dist</code>, so it has no board to serve.
In the source tree, run <code>npm --prefix web ci &amp;&amp; npm --prefix web run build</code>, rebuild inspan, and reload.
Release binaries and <code>deploy/install.sh --from-source</code> always include it.</p>
</body>
</html>
"#;

fn file(path: &str) -> Option<&'static [u8]> {
    embedded::FILES.iter().find(|(p, _)| *p == path).map(|(_, bytes)| *bytes)
}

fn content_type(path: &str) -> &'static str {
    let ext = path.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    match ext {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json",
        "webmanifest" => "application/manifest+json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn respond(status: StatusCode, content_type: &'static str, cache: &'static str, body: impl IntoResponse) -> Response {
    (
        status,
        [
            (header::CONTENT_TYPE, HeaderValue::from_static(content_type)),
            (header::CACHE_CONTROL, HeaderValue::from_static(cache)),
            (header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(CSP)),
            (header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff")),
            (header::REFERRER_POLICY, HeaderValue::from_static("no-referrer")),
        ],
        body,
    )
        .into_response()
}

pub(super) async fn index(State(web): State<Web>) -> Response {
    let wf = web.app.wf.clone();
    tokio::spawn(async move {
        if let Err(e) = wf.reconcile_soon().await {
            tracing::warn!("github reconcile on page load failed: {e:#}");
        }
    });
    let Some(html) = file(INDEX).and_then(|b| std::str::from_utf8(b).ok()) else {
        return respond(StatusCode::SERVICE_UNAVAILABLE, "text/html; charset=utf-8", "no-store", NOT_BUILT);
    };
    let layout = web.app.config().board.layout.as_str();
    let sheet = web.app.wf.board_theme_sheet().unwrap_or_else(|e| {
        tracing::warn!("reading the board theme failed: {e:#}");
        ThemeSheet { active: ActiveTheme::default(), css: String::new(), rev: None }
    });
    let html = fill(html, &web.app.csrf, layout).replacen(THEME_PLACEHOLDER, &theme_link(&sheet), 1);
    respond(StatusCode::OK, "text/html; charset=utf-8", "no-store", html)
}

fn theme_link(sheet: &ThemeSheet) -> String {
    let Some(rev) = &sheet.rev else { return String::new() };
    let attr = |name: &str, id: &Option<String>| {
        id.as_deref().map(|id| format!(r#" data-{name}="{}""#, super::escape_html(id))).unwrap_or_default()
    };
    format!(
        r#"<link rel="stylesheet" id="inspan-theme" href="/api/board/theme.css?rev={}"{}{}>"#,
        super::escape_html(rev),
        attr("light", &sheet.active.light),
        attr("dark", &sheet.active.dark),
    )
}

pub(super) async fn theme_css(State(web): State<Web>, uri: Uri) -> Response {
    let sheet = match web.app.wf.board_theme_sheet() {
        Ok(sheet) => sheet,
        Err(e) => return super::error(StatusCode::INTERNAL_SERVER_ERROR, web.app.t3.redact(format!("{e:#}"))),
    };
    let asked = uri.query().into_iter().flat_map(|q| q.split('&')).find_map(|kv| kv.strip_prefix("rev="));
    let cache = if sheet.rev.is_some() && asked == sheet.rev.as_deref() { IMMUTABLE } else { "no-store" };
    respond(StatusCode::OK, "text/css; charset=utf-8", cache, sheet.css)
}

fn fill(html: &str, csrf: &str, layout: &str) -> String {
    html.replacen(CSRF_PLACEHOLDER, &format!(r#"<meta name="inspan-csrf" content="{}">"#, super::escape_html(csrf)), 1)
        .replacen(
            VERSION_PLACEHOLDER,
            &format!(r#"<meta name="inspan-version" content="{}">"#, super::escape_html(env!("CARGO_PKG_VERSION"))),
            1,
        )
        .replacen(
            LAYOUT_PLACEHOLDER,
            &format!(r#"<meta name="inspan-layout" content="{}">"#, super::escape_html(layout)),
            1,
        )
}

pub(super) async fn old_home(uri: Uri) -> Response {
    let to = uri.query().map_or_else(|| "/".to_string(), |q| format!("/?{q}"));
    match HeaderValue::from_str(&to) {
        Ok(location) => (
            StatusCode::PERMANENT_REDIRECT,
            [
                (header::LOCATION, location),
                (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
                (header::REFERRER_POLICY, HeaderValue::from_static("no-referrer")),
            ],
        )
            .into_response(),
        Err(_) => super::error(StatusCode::BAD_REQUEST, "bad query"),
    }
}

pub(super) async fn asset(Path(path): Path<String>) -> Response {
    match file(&format!("assets/{path}")) {
        Some(bytes) => respond(StatusCode::OK, content_type(&path), IMMUTABLE, bytes),
        None => super::error(StatusCode::NOT_FOUND, "no such asset"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_types_cover_what_vite_emits() {
        assert_eq!(content_type("assets/index-abc.js"), "text/javascript; charset=utf-8");
        assert_eq!(content_type("assets/index-abc.css"), "text/css; charset=utf-8");
        assert_eq!(content_type("assets/logo.svg"), "image/svg+xml");
        assert_eq!(content_type("assets/blob"), "application/octet-stream");
    }

    #[test]
    fn the_index_carries_the_token_and_the_served_version() {
        let html = format!("<head>{CSRF_PLACEHOLDER}{VERSION_PLACEHOLDER}{LAYOUT_PLACEHOLDER}</head>");
        let out = fill(&html, "t<k", "workspace");
        assert!(out.contains(r#"<meta name="inspan-layout" content="workspace">"#), "{out}");
        assert!(out.contains(r#"<meta name="inspan-csrf" content="t&lt;k">"#), "{out}");
        assert!(
            out.contains(&format!(r#"<meta name="inspan-version" content="{}">"#, env!("CARGO_PKG_VERSION"))),
            "{out}"
        );
    }

    #[test]
    fn the_theme_link_names_the_revision_and_the_picked_ids() {
        let none = ThemeSheet { active: ActiveTheme::default(), css: String::new(), rev: None };
        assert_eq!(theme_link(&none), "");
        let picked = ThemeSheet {
            active: ActiveTheme { light: Some("linen".into()), dark: None },
            css: "x".into(),
            rev: Some("0a1b".into()),
        };
        assert_eq!(
            theme_link(&picked),
            r#"<link rel="stylesheet" id="inspan-theme" href="/api/board/theme.css?rev=0a1b" data-light="linen">"#
        );
    }

    #[test]
    fn an_embedded_build_carries_the_csrf_placeholder() {
        if EMBEDDED {
            let html = std::str::from_utf8(file(INDEX).expect("index.html is embedded")).unwrap();
            assert!(html.contains(CSRF_PLACEHOLDER), "{html}");
            assert!(html.contains(VERSION_PLACEHOLDER), "{html}");
            assert!(html.contains(LAYOUT_PLACEHOLDER), "{html}");
            assert!(html.contains(THEME_PLACEHOLDER), "{html}");
        } else {
            assert!(embedded::FILES.is_empty());
        }
    }
}
