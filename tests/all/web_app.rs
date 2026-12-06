use crate::board::{pairing_config, start};
use crate::common::*;
use inspan::web::WEB_EMBEDDED;
use serde_json::{Value, json};

const APP_CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; \
img-src 'self' data:; manifest-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

fn asset_paths(html: &str) -> Vec<String> {
    html.split('"').filter(|s| s.starts_with("/assets/")).map(str::to_string).collect()
}

fn no_redirects() -> reqwest::Client {
    reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).build().unwrap()
}

#[tokio::test]
async fn root_serves_the_embedded_app_under_a_self_only_csp_with_the_csrf_token_filled() {
    let s = start(H::new()).await;
    let csrf = s.csrf();
    assert!(!csrf.is_empty());

    let r = s.http.get(format!("{}/", s.base)).send().await.unwrap();
    assert_eq!(r.headers()["content-security-policy"], APP_CSP);
    assert_eq!(r.headers()["cache-control"], "no-store");
    assert_eq!(r.headers()["x-content-type-options"], "nosniff");
    assert_eq!(r.headers()["referrer-policy"], "no-referrer");
    assert!(r.headers()["content-type"].to_str().unwrap().starts_with("text/html"));
    let status = r.status();
    let html = r.text().await.unwrap();
    if WEB_EMBEDDED {
        assert_eq!(status, 200);
        assert!(html.contains(&format!(r#"<meta name="inspan-csrf" content="{csrf}">"#)), "{html}");
        assert!(!html.contains("{{CSRF}}"), "{html}");
        assert!(html.contains(r#"<div id="root"></div>"#), "{html}");
        assert!(html.contains(r#"<link rel="manifest" href="/manifest.webmanifest" crossorigin="use-credentials">"#));
        assert!(html.contains(r#"<link rel="icon" href="/icon.svg" type="image/svg+xml">"#), "{html}");
        assert!(!html.contains("<style"), "{html}");
        assert!(!html.contains("http://") && !html.contains("https://"), "no external origin: {html}");
        assert!(!html.contains("/v2/"), "{html}");
    } else {
        assert_eq!(status, 503);
        assert!(html.contains("npm --prefix web ci"), "{html}");
        assert!(!html.contains(&csrf), "the placeholder never carries the token");
    }

    let missing = s.http.get(format!("{}/assets/nope.js", s.base)).send().await.unwrap();
    assert_eq!(missing.status(), 404);
    let index_by_name = s.http.get(format!("{}/index.html", s.base)).send().await.unwrap();
    assert_eq!(index_by_name.status(), 404, "index.html only goes out with its token filled");
    let old_asset = s.http.get(format!("{}/v2/assets/index.js", s.base)).send().await.unwrap();
    assert_eq!(old_asset.status(), 404);

    if !WEB_EMBEDDED {
        return;
    }
    let assets = asset_paths(&html);
    assert!(assets.iter().any(|a| a.ends_with(".js")), "{html}");
    assert!(assets.iter().any(|a| a.ends_with(".css")), "{html}");
    for path in &assets {
        let r = s.http.get(format!("{}{path}", s.base)).send().await.unwrap();
        assert_eq!(r.status(), 200, "{path}");
        assert_eq!(r.headers()["content-security-policy"], APP_CSP, "{path}");
        assert_eq!(r.headers()["cache-control"], "private, max-age=31536000, immutable", "{path}");
        let ct = r.headers()["content-type"].to_str().unwrap().to_string();
        let want = if path.ends_with(".js") { "text/javascript" } else { "text/css" };
        assert!(ct.starts_with(want), "{path}: {ct}");
        assert!(!r.bytes().await.unwrap().is_empty(), "{path}");
    }
}

#[tokio::test]
async fn the_old_v2_address_redirects_to_root_keeping_its_query() {
    let s = start(H::new()).await;
    let http = no_redirects();
    for (path, to) in [("/v2", "/"), ("/v2/", "/"), ("/v2/?x=1&y=two", "/?x=1&y=two")] {
        let r = http.get(format!("{}{path}", s.base)).send().await.unwrap();
        assert_eq!(r.status(), 308, "{path}");
        assert_eq!(r.headers()["location"], to, "{path}");
        assert_eq!(r.headers()["cache-control"], "no-store", "{path}");
    }
    let followed = s.http.get(format!("{}/v2/", s.base)).send().await.unwrap();
    assert_eq!(followed.url().path(), "/");
}

#[tokio::test]
async fn the_web_manifest_starts_at_root() {
    let s = start(H::new()).await;
    let mf: Value = s.http.get(format!("{}/manifest.webmanifest", s.base)).send().await.unwrap().json().await.unwrap();
    assert_eq!((mf["start_url"].clone(), mf["scope"].clone()), (json!("/"), json!("/")), "{mf}");
}

#[tokio::test]
async fn root_and_v2_sit_behind_the_board_auth() {
    let s = start(H::build(Vec::new(), pairing_config())).await;
    let csrf = s.csrf();
    let http = no_redirects();
    let remote = |path: &str, accept: &str| {
        http.get(format!("{}{path}", s.base))
            .header("Host", "board.acme.example:47732")
            .header("X-Forwarded-Proto", "https")
            .header("Accept", accept.to_string())
            .send()
    };

    for path in ["/", "/v2", "/v2/"] {
        let r = remote(path, "text/html,application/xhtml+xml,*/*;q=0.8").await.unwrap();
        assert_eq!(r.status(), 401, "{path}");
        assert!(r.headers()["content-type"].to_str().unwrap().starts_with("text/html"), "{path}");
        let body = r.text().await.unwrap();
        assert!(body.contains("inspan board pair"), "{body}");
        assert!(body.contains("scan the QR code or open the pairing link"), "{body}");
        assert!(body.contains(r#"href="/pair">Open pairing page"#), "{body}");
        assert!(body.contains(r#"href="/">Try again"#), "{body}");
        assert!(!body.contains("next="), "{body}");
        assert!(!body.contains(&csrf), "the sign-in screen never leaks the token");
    }

    let r = remote("/assets/index.js", "*/*").await.unwrap();
    assert_eq!(r.status(), 401);
    let body: Value = r.json().await.unwrap();
    assert_eq!(body["auth"]["kind"], "pairing", "{body}");
}
