use crate::board::{pairing_config, start};
use crate::common::*;
use inspan::web::{V2_CSP, V2_EMBEDDED};

const BOARD_CSP: &str = "default-src 'none'; script-src 'self' 'unsafe-inline'; style-src 'unsafe-inline'; \
connect-src 'self'; img-src 'self' data:; manifest-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

fn asset_paths(html: &str) -> Vec<String> {
    html.split('"').filter(|s| s.starts_with("/v2/assets/")).map(str::to_string).collect()
}

#[tokio::test]
async fn v2_serves_the_embedded_app_under_a_self_only_csp_with_the_csrf_token_filled() {
    let s = start(H::new()).await;
    let csrf = s.csrf();
    assert!(!csrf.is_empty());

    for path in ["/v2", "/v2/"] {
        let r = s.http.get(format!("{}{path}", s.base)).send().await.unwrap();
        assert_eq!(r.headers()["content-security-policy"], V2_CSP, "{path}");
        assert_eq!(r.headers()["cache-control"], "no-store", "{path}");
        assert_eq!(r.headers()["x-content-type-options"], "nosniff", "{path}");
        assert!(r.headers()["content-type"].to_str().unwrap().starts_with("text/html"), "{path}");
        let status = r.status();
        let html = r.text().await.unwrap();
        if !V2_EMBEDDED {
            assert_eq!(status, 503, "{path}");
            assert!(html.contains("npm --prefix web ci"), "{html}");
            assert!(!html.contains(&csrf), "the placeholder never carries the token");
            continue;
        }
        assert_eq!(status, 200, "{path}");
        assert!(html.contains(&format!(r#"<meta name="inspan-csrf" content="{csrf}">"#)), "{html}");
        assert!(!html.contains("{{CSRF}}"), "{html}");
        assert!(html.contains(r#"<div id="root"></div>"#), "{html}");
        assert!(!html.contains("<style"), "{html}");
        assert!(!html.contains("http://") && !html.contains("https://"), "no external origin: {html}");
    }

    for directive in ["script-src 'self';", "style-src 'self';", "connect-src 'self';", "base-uri 'none';"] {
        assert!(V2_CSP.contains(directive), "{V2_CSP}");
    }
    assert!(!V2_CSP.contains("unsafe-inline"), "{V2_CSP}");

    let missing = s.http.get(format!("{}/v2/assets/nope.js", s.base)).send().await.unwrap();
    assert_eq!(missing.status(), 404);
    let index_by_name = s.http.get(format!("{}/v2/index.html", s.base)).send().await.unwrap();
    assert_eq!(index_by_name.status(), 404, "index.html only goes out with its token filled");

    if !V2_EMBEDDED {
        return;
    }
    let html = s.http.get(format!("{}/v2", s.base)).send().await.unwrap().text().await.unwrap();
    let assets = asset_paths(&html);
    assert!(assets.iter().any(|a| a.ends_with(".js")), "{html}");
    assert!(assets.iter().any(|a| a.ends_with(".css")), "{html}");
    for path in &assets {
        let r = s.http.get(format!("{}{path}", s.base)).send().await.unwrap();
        assert_eq!(r.status(), 200, "{path}");
        assert_eq!(r.headers()["content-security-policy"], V2_CSP, "{path}");
        assert_eq!(r.headers()["cache-control"], "private, max-age=31536000, immutable", "{path}");
        let ct = r.headers()["content-type"].to_str().unwrap().to_string();
        let want = if path.ends_with(".js") { "text/javascript" } else { "text/css" };
        assert!(ct.starts_with(want), "{path}: {ct}");
        assert!(!r.bytes().await.unwrap().is_empty(), "{path}");
    }
}

#[tokio::test]
async fn root_still_serves_the_classic_board() {
    let s = start(H::new()).await;
    let r = s.http.get(format!("{}/", s.base)).send().await.unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(r.headers()["content-security-policy"], BOARD_CSP);
    let html = r.text().await.unwrap();
    assert!(html.contains(&format!("const CSRF = \"{}\";", s.csrf())), "the classic board keeps its inline token");
    assert!(!html.contains("/v2/assets/"));
}

#[tokio::test]
async fn v2_sits_behind_the_board_auth() {
    let s = start(H::build(Vec::new(), pairing_config())).await;
    let csrf = s.csrf();
    let remote = |path: &str, accept: &str| {
        s.http
            .get(format!("{}{path}", s.base))
            .header("Host", "board.acme.example:47732")
            .header("X-Forwarded-Proto", "https")
            .header("Accept", accept.to_string())
            .send()
    };

    for path in ["/v2", "/v2/"] {
        let r = remote(path, "text/html,application/xhtml+xml,*/*;q=0.8").await.unwrap();
        assert_eq!(r.status(), 401, "{path}");
        assert!(r.headers()["content-type"].to_str().unwrap().starts_with("text/html"), "{path}");
        let body = r.text().await.unwrap();
        assert!(body.contains("inspan board pair"), "{body}");
        assert!(!body.contains(&csrf), "the sign-in screen never leaks the token");
    }

    let r = remote("/v2/assets/index.js", "*/*").await.unwrap();
    assert_eq!(r.status(), 401);
    let body: serde_json::Value = r.json().await.unwrap();
    assert_eq!(body["auth"]["kind"], "pairing", "{body}");
}
