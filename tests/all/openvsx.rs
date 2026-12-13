use std::collections::HashMap;
use std::io::{Cursor, Write};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::response::Response;
use inspan::theme::openvsx::{Deadlines, HOSTS};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use zip::CompressionMethod;
use zip::write::SimpleFileOptions;

use crate::board::{Srv, start};
use crate::common::*;

const ORIGIN: &str = "open-vsx.org";
const FILES: &str = "openvsx.eclipsecontent.org";
const EVIL: &str = "evil.example";
const DARK: &str = r##"{
  // Night Owl, abridged
  "name": "Acme Night",
  "type": "dark",
  "include": "./base.json",
  "colors": {
    "editor.background": "#0e141b",
    "focusBorder": "#4ea1e8",
    "panel.border": null,
    "editorError.foreground": "#e05555",
    "scrollbar.shadow": "#000000",
    "textLink.foreground": "url(https://evil.example/x)",
  },
  "tokenColors": [{"scope": "comment", "settings": {"foreground": "#637777"}}],
}"##;
const BASE: &str =
    r##"{"colors": {"editor.foreground": "#d6deeb", "editor.background": "#000000", "panel.border": "#1b2a3a"}}"##;
const LIGHT: &str =
    r##"{"name": "Acme Day", "type": "light", "colors": {"editor.background": "#fbfbfb", "focusBorder": "#2e6bd1"}}"##;
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";

#[derive(Clone)]
struct Reply {
    status: u16,
    location: Option<String>,
    body: Vec<u8>,
    chunked: bool,
    delay: Option<Duration>,
}

impl Reply {
    fn ok(body: impl Into<Vec<u8>>) -> Reply {
        Reply { status: 200, location: None, body: body.into(), chunked: false, delay: None }
    }

    fn json(v: &Value) -> Reply {
        Reply::ok(v.to_string())
    }

    fn redirect(to: &str) -> Reply {
        Reply { status: 302, location: Some(to.into()), body: Vec::new(), chunked: false, delay: None }
    }
}

#[derive(Default)]
struct Fake {
    routes: Mutex<HashMap<String, Reply>>,
    seen: Mutex<Vec<String>>,
}

impl Fake {
    fn set(&self, host: &str, path: &str, reply: Reply) {
        self.routes.lock().unwrap().insert(format!("{host}{path}"), reply);
    }

    fn seen(&self) -> Vec<String> {
        self.seen.lock().unwrap().clone()
    }

    fn search_for(&self, query: &str, page: &Value) {
        self.set(ORIGIN, &format!("/api/-/search?query={query}"), Reply::json(page));
    }

    fn searched(&self) -> Vec<String> {
        self.seen().iter().filter_map(|s| asked(&format!("http://{s}"))).collect()
    }

    fn hosts(&self) -> Vec<String> {
        let mut hosts: Vec<String> = self.seen().iter().map(|s| s.split('/').next().unwrap().to_string()).collect();
        hosts.sort();
        hosts.dedup();
        hosts
    }

    fn assert_only_allowed(&self) {
        for host in self.hosts() {
            assert!(HOSTS.contains(&host.as_str()), "a request reached {host}: {:?}", self.seen());
        }
    }
}

async fn serve(State(fake): State<Arc<Fake>>, req: Request) -> Response {
    let host = req.headers().get("host").and_then(|h| h.to_str().ok()).unwrap_or("").to_string();
    let path = req.uri().path().to_string();
    let query = req.uri().query().map(|q| format!("?{q}")).unwrap_or_default();
    fake.seen.lock().unwrap().push(format!("{host}{path}{query}"));
    let reply = {
        let routes = fake.routes.lock().unwrap();
        asked(&format!("http://fake{path}{query}"))
            .and_then(|q| routes.get(&format!("{host}{path}?query={q}")).cloned())
            .or_else(|| routes.get(&format!("{host}{path}")).cloned())
    };
    let Some(reply) = reply else {
        return Response::builder().status(404).body(Body::from("{\"error\":\"not found\"}")).unwrap();
    };
    if let Some(d) = reply.delay {
        tokio::time::sleep(d).await;
    }
    let mut b = Response::builder().status(StatusCode::from_u16(reply.status).unwrap());
    if let Some(l) = &reply.location {
        b = b.header("location", l);
    }
    let body = if reply.chunked {
        let chunks: Vec<Result<Vec<u8>, std::io::Error>> =
            reply.body.chunks(64 * 1024).map(|c| Ok(c.to_vec())).collect();
        Body::from_stream(futures_util::stream::iter(chunks))
    } else {
        Body::from(reply.body)
    };
    b.body(body).unwrap()
}

fn asked(url: &str) -> Option<String> {
    let url = reqwest::Url::parse(url).ok()?;
    url.query_pairs().find(|(k, _)| k == "query").map(|(_, v)| v.into_owned())
}

async fn fake_openvsx() -> (Arc<Fake>, SocketAddr) {
    let fake = Arc::new(Fake::default());
    let app = Router::new().fallback(serve).with_state(fake.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (fake, addr)
}

fn deadlines(request_ms: u64) -> Deadlines {
    Deadlines {
        request: Duration::from_millis(request_ms),
        download: Duration::from_secs(20),
        search: Duration::from_secs(20),
        install: Duration::from_secs(60),
    }
}

struct Board {
    srv: Srv,
    fake: Arc<Fake>,
}

async fn board_with(request_ms: u64) -> Board {
    let (fake, addr) = fake_openvsx().await;
    let srv = start(H::new()).await;
    srv.h.app.openvsx.route_to(addr, deadlines(request_ms));
    Board { srv, fake }
}

async fn board() -> Board {
    board_with(5_000).await
}

impl Board {
    async fn search(&self, query: &str) -> (u16, Value) {
        let r = self
            .srv
            .http
            .get(format!("{}/api/board/themes/openvsx/search?{query}", self.srv.base))
            .header("X-Inspan-CSRF", self.srv.csrf())
            .send()
            .await
            .unwrap();
        (r.status().as_u16(), r.json().await.unwrap_or(Value::Null))
    }

    async fn install(&self, ns: &str, name: &str, version: &str) -> (u16, Value) {
        let body = json!({"namespace": ns, "name": name, "version": version});
        let r = self
            .srv
            .post("/api/board/themes/openvsx/install", body, Some(&self.srv.csrf()), Some(&self.srv.base))
            .await;
        (r.status().as_u16(), r.json().await.unwrap_or(Value::Null))
    }

    async fn refused(&self, ext: &Ext, needle: &str) {
        let (code, v) = self.install(&ext.ns, &ext.name, &ext.version).await;
        assert_eq!(code, 422, "{v}");
        let msg = v["error"].as_str().unwrap_or_default();
        assert!(msg.contains(needle), "{msg:?} does not mention {needle:?}");
        self.fake.assert_only_allowed();
    }
}

#[derive(Clone)]
struct Ext {
    ns: String,
    name: String,
    version: String,
    license: Option<String>,
    manifest_license: Option<String>,
    packaged_license: Option<String>,
    themes: Vec<Value>,
    files: Vec<(String, Vec<u8>, CompressionMethod)>,
    downloads: u64,
}

impl Ext {
    fn new(ns: &str, name: &str) -> Ext {
        Ext {
            ns: ns.into(),
            name: name.into(),
            version: "1.2.0".into(),
            license: Some("MIT".into()),
            manifest_license: Some("MIT".into()),
            packaged_license: Some("MIT".into()),
            themes: vec![json!({"label": "%theme.dark%", "uiTheme": "vs-dark", "path": "./themes/night.json"})],
            files: vec![
                ("extension/themes/night.json".into(), DARK.into(), CompressionMethod::Deflated),
                ("extension/themes/base.json".into(), BASE.into(), CompressionMethod::Deflated),
                (
                    "extension/package.nls.json".into(),
                    br#"{"theme.dark": "Acme Night"}"#.to_vec(),
                    CompressionMethod::Deflated,
                ),
            ],
            downloads: 10,
        }
    }

    fn two_palettes(ns: &str, name: &str) -> Ext {
        let mut ext = Ext::new(ns, name);
        ext.themes.push(json!({"label": "Acme Day", "uiTheme": "vs", "path": "themes/day.json"}));
        ext.files.push(("extension/themes/day.json".into(), LIGHT.into(), CompressionMethod::Deflated));
        ext
    }

    fn manifest(&self, license: &Option<String>) -> Value {
        let mut m = json!({
            "publisher": self.ns, "name": self.name, "version": self.version,
            "contributes": {"themes": self.themes}
        });
        if let Some(l) = license {
            m["license"] = json!(l);
        }
        m
    }

    fn vsix(&self) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let packaged = self.manifest(&self.packaged_license).to_string();
        let mut files =
            vec![("extension/package.json".to_string(), packaged.into_bytes(), CompressionMethod::Deflated)];
        files.extend(self.files.clone());
        for (name, bytes, method) in files {
            zip.start_file(name, SimpleFileOptions::default().compression_method(method)).unwrap();
            zip.write_all(&bytes).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    fn api(&self) -> String {
        format!("/api/{}/{}/{}", self.ns, self.name, self.version)
    }

    fn artifact(&self) -> String {
        format!("{}.{}-{}", self.ns, self.name, self.version)
    }

    fn detail(&self) -> Value {
        let mut d = json!({
            "namespace": self.ns, "name": self.name, "version": self.version,
            "displayName": format!("{} Themes", self.name), "description": "Colors\nfor night owls",
            "downloadCount": self.downloads,
            "files": {"icon": format!("https://{ORIGIN}{}/file/images/icon.png", self.api())}
        });
        if let Some(l) = &self.license {
            d["license"] = json!(l);
        }
        d
    }

    fn hit(&self) -> Value {
        json!({"namespace": self.ns, "name": self.name, "version": self.version, "displayName": "ignored"})
    }

    fn publish(&self, fake: &Fake) {
        self.publish_vsix(fake, self.vsix());
    }

    fn publish_vsix(&self, fake: &Fake, vsix: Vec<u8>) {
        let sum: String = Sha256::digest(&vsix).iter().map(|b| format!("{b:02x}")).collect();
        self.publish_with(fake, vsix, format!("{sum}  {}.vsix\n", self.artifact()));
    }

    fn publish_with(&self, fake: &Fake, vsix: Vec<u8>, sum: String) {
        let api = self.api();
        let files = format!("/{}/{}/{}", self.ns, self.name, self.version);
        fake.set(ORIGIN, &api, Reply::json(&self.detail()));
        for (file, body) in [
            ("package.json".to_string(), self.manifest(&self.manifest_license).to_string().into_bytes()),
            (format!("{}.vsix", self.artifact()), vsix),
            ("images/icon.png".to_string(), PNG.to_vec()),
        ] {
            fake.set(ORIGIN, &format!("{api}/file/{file}"), Reply::redirect(&format!("https://{FILES}{files}/{file}")));
            fake.set(FILES, &format!("{files}/{file}"), Reply::ok(body));
        }
        fake.set(ORIGIN, &format!("{api}/file/{}.sha256", self.artifact()), Reply::ok(sum));
    }

    fn vsix_path(&self) -> String {
        format!("/{}/{}/{}/{}.vsix", self.ns, self.name, self.version, self.artifact())
    }
}

fn search_page(hits: &[Value]) -> Value {
    json!({"offset": 0, "totalSize": hits.len(), "extensions": hits})
}

#[tokio::test]
async fn a_search_lists_only_licensed_theme_extensions_with_inline_icons() {
    let b = board().await;
    let night = Ext::new("acme", "night-owl");
    let mut gpl = Ext::new("acme", "gpl-theme");
    gpl.license = Some("GPL-3.0".into());
    let mut mismatch = Ext::new("acme", "mixed-license");
    mismatch.manifest_license = Some("Apache-2.0".into());
    let mut icons_only = Ext::new("acme", "icons-only");
    icons_only.themes = Vec::new();
    for ext in [&night, &gpl, &mismatch, &icons_only] {
        ext.publish(&b.fake);
    }
    let hits = [
        night.hit(),
        gpl.hit(),
        mismatch.hit(),
        icons_only.hit(),
        json!({"namespace": "..", "name": "x", "version": "1.0.0"}),
    ];
    b.fake.set(ORIGIN, "/api/-/search", Reply::json(&search_page(&hits)));

    let (code, v) = b.search("q=night%20owl").await;
    assert_eq!(code, 200, "{v}");
    assert_eq!((&v["query"], &v["offset"], &v["nextOffset"]), (&json!("night owl"), &json!(0), &Value::Null));
    let results = v["results"].as_array().unwrap();
    assert_eq!(results.len(), 1, "{v}");
    let r = &results[0];
    assert_eq!(
        (&r["namespace"], &r["name"], &r["version"], &r["license"], &r["themes"]),
        (&json!("acme"), &json!("night-owl"), &json!("1.2.0"), &json!("MIT"), &json!(1))
    );
    assert_eq!(
        (&r["displayName"], &r["description"], &r["downloads"]),
        (&json!("night-owl Themes"), &json!("Colors for night owls"), &json!(10))
    );
    assert!(r["icon"].as_str().unwrap().starts_with("data:image/png;base64,"), "{r}");
    let keys: Vec<&String> = r.as_object().unwrap().keys().collect();
    assert_eq!(keys.len(), 9, "{keys:?}");

    let first = &b.fake.seen()[0];
    assert!(first.starts_with("open-vsx.org/api/-/search?"), "{first}");
    assert!(first.contains("category=Themes") && first.contains("query=night+owl"), "{first}");
    assert!(b.fake.hosts().contains(&FILES.to_string()));
    b.fake.assert_only_allowed();
}

#[tokio::test]
async fn an_empty_search_lists_the_most_downloaded_themes() {
    let b = board().await;
    let night = Ext::new("acme", "night-owl");
    night.publish(&b.fake);
    let page = json!({"offset": 16, "totalSize": 40, "extensions": [night.hit()]});
    b.fake.set(ORIGIN, "/api/-/search", Reply::json(&page));
    let (code, v) = b.search("offset=16").await;
    assert_eq!(code, 200, "{v}");
    assert_eq!((&v["offset"], &v["nextOffset"]), (&json!(16), &json!(17)));
    let first = &b.fake.seen()[0];
    assert!(
        first.contains("sortBy=downloadCount") && first.contains("offset=16") && !first.contains("query="),
        "{first}"
    );
}

#[tokio::test]
async fn installing_a_one_palette_extension_returns_its_sanitized_theme() {
    let b = board().await;
    let night = Ext::new("acme", "night-owl");
    night.publish(&b.fake);
    let (code, v) = b.install("acme", "night-owl", "1.2.0").await;
    assert_eq!(code, 200, "{v}");
    assert_eq!(
        (&v["namespace"], &v["name"], &v["version"], &v["license"]),
        (&json!("acme"), &json!("night-owl"), &json!("1.2.0"), &json!("MIT"))
    );
    assert!(v["icon"].as_str().unwrap().starts_with("data:image/png;base64,"));
    assert_eq!(
        v["themes"],
        json!([{
            "label": "Acme Night",
            "uiTheme": "vs-dark",
            "theme": {
                "name": "Acme Night",
                "type": "dark",
                "colors": {
                    "editor.background": "#0e141b",
                    "editor.foreground": "#d6deeb",
                    "editorError.foreground": "#e05555",
                    "focusBorder": "#4ea1e8",
                    "panel.border": "#1b2a3a"
                }
            }
        }])
    );
    let seen = b.fake.seen();
    assert!(seen.contains(&format!("{FILES}{}", night.vsix_path())), "{seen:?}");
    b.fake.assert_only_allowed();
}

#[tokio::test]
async fn installing_a_multi_palette_extension_returns_every_palette() {
    let b = board().await;
    let ext = Ext::two_palettes("acme", "day-and-night");
    ext.publish(&b.fake);
    let (code, v) = b.install("acme", "day-and-night", "1.2.0").await;
    assert_eq!(code, 200, "{v}");
    let themes = v["themes"].as_array().unwrap();
    let labels: Vec<_> =
        themes.iter().map(|t| (t["label"].as_str().unwrap(), t["uiTheme"].as_str().unwrap())).collect();
    assert_eq!(labels, [("Acme Night", "vs-dark"), ("Acme Day", "vs")]);
    assert_eq!(
        themes[1]["theme"],
        json!({"name": "Acme Day", "type": "light", "colors": {"editor.background": "#fbfbfb", "focusBorder": "#2e6bd1"}})
    );
    b.fake.assert_only_allowed();
}

#[tokio::test]
async fn an_install_needs_the_csrf_token_and_valid_names() {
    let b = board().await;
    Ext::new("acme", "night-owl").publish(&b.fake);
    let body = json!({"namespace": "acme", "name": "night-owl", "version": "1.2.0"});
    let r = b.srv.post("/api/board/themes/openvsx/install", body, None, Some(&b.srv.base)).await;
    assert_eq!(r.status().as_u16(), 403);
    for (ns, name, version) in
        [("..", "night-owl", "1.2.0"), ("acme", "x/../../y", "1.2.0"), ("acme", "night-owl", "latest")]
    {
        let (code, v) = b.install(ns, name, version).await;
        assert_eq!(code, 400, "{ns} {name} {version}: {v}");
    }
    let extra =
        json!({"namespace": "acme", "name": "night-owl", "version": "1.2.0", "url": "https://evil.example/x.vsix"});
    let r = b.srv.post("/api/board/themes/openvsx/install", extra, Some(&b.srv.csrf()), Some(&b.srv.base)).await;
    assert_eq!(r.status().as_u16(), 400);
    assert_eq!(b.fake.seen(), Vec::<String>::new());
}

#[tokio::test]
async fn an_unknown_extension_answers_not_found() {
    let b = board().await;
    let (code, v) = b.install("acme", "missing", "1.0.0").await;
    assert_eq!(code, 404, "{v}");
}

#[tokio::test]
async fn a_redirect_off_the_two_hosts_is_never_followed() {
    let b = board().await;
    let night = Ext::new("acme", "night-owl");
    night.publish(&b.fake);
    let vsix = format!("{}/file/{}.vsix", night.api(), night.artifact());
    b.fake.set(ORIGIN, &vsix, Reply::redirect(&format!("https://{EVIL}/night.vsix")));
    b.fake.set(EVIL, "/night.vsix", Reply::ok(night.vsix()));
    b.refused(&night, "evil.example").await;

    b.fake.set(ORIGIN, &vsix, Reply::redirect(&format!("http://{FILES}{}", night.vsix_path())));
    b.refused(&night, "not open-vsx.org").await;

    b.fake.set(ORIGIN, &vsix, Reply::redirect(&format!("https://{FILES}:8443{}", night.vsix_path())));
    b.refused(&night, "not open-vsx.org").await;

    b.fake.set(
        ORIGIN,
        &format!("{}/file/package.json", night.api()),
        Reply::redirect(&format!("https://{EVIL}/package.json")),
    );
    b.refused(&night, "evil.example").await;
    assert!(!b.fake.hosts().contains(&EVIL.to_string()));
}

#[tokio::test]
async fn a_redirect_back_to_the_registry_is_refused() {
    let b = board().await;
    let night = Ext::new("acme", "night-owl");
    night.publish(&b.fake);
    let vsix = format!("{}/file/{}.vsix", night.api(), night.artifact());
    b.fake.set(ORIGIN, &vsix, Reply::redirect(&format!("https://{ORIGIN}/elsewhere.vsix")));
    b.fake.set(ORIGIN, "/elsewhere.vsix", Reply::ok(night.vsix()));
    b.refused(&night, "not openvsx.eclipsecontent.org").await;
    assert!(!b.fake.seen().iter().any(|s| s.ends_with("/elsewhere.vsix")), "{:?}", b.fake.seen());
}

#[tokio::test]
async fn a_search_without_the_csrf_token_is_refused_before_any_request() {
    let b = board().await;
    b.fake.set(ORIGIN, "/api/-/search", Reply::json(&search_page(&[])));
    let url = format!("{}/api/board/themes/openvsx/search?q=x", b.srv.base);
    for token in [None, Some("wrong".to_string())] {
        let mut req = b.srv.http.get(&url);
        if let Some(t) = &token {
            req = req.header("X-Inspan-CSRF", t);
        }
        assert_eq!(req.send().await.unwrap().status().as_u16(), 403, "{token:?}");
        assert_eq!(b.fake.seen(), Vec::<String>::new());
    }
    let (code, v) = b.search("q=x").await;
    assert_eq!(code, 200, "{v}");
    assert_eq!(b.fake.seen().len(), 1);
    b.fake.assert_only_allowed();
}

#[tokio::test]
async fn a_search_redirected_off_the_two_hosts_fails_without_reaching_it() {
    let b = board().await;
    b.fake.set(ORIGIN, "/api/-/search", Reply::redirect(&format!("https://{EVIL}/search")));
    b.fake.set(EVIL, "/search", Reply::json(&search_page(&[])));
    let (code, v) = b.search("q=x").await;
    assert_eq!(code, 422, "{v}");
    b.fake.assert_only_allowed();
}

#[tokio::test]
async fn a_disallowed_license_is_refused() {
    let b = board().await;
    let mut gpl = Ext::new("acme", "gpl-theme");
    gpl.license = Some("GPL-3.0".into());
    gpl.manifest_license = gpl.license.clone();
    gpl.packaged_license = gpl.license.clone();
    gpl.publish(&b.fake);
    b.refused(&gpl, "GPL-3.0").await;
    assert!(!b.fake.seen().iter().any(|s| s.ends_with(".vsix")), "{:?}", b.fake.seen());

    let mut expr = Ext::new("acme", "dual");
    expr.license = Some("MIT OR GPL-3.0".into());
    expr.publish(&b.fake);
    b.refused(&expr, "not on the allowlist").await;

    let mut none = Ext::new("acme", "unlicensed");
    none.license = None;
    none.publish(&b.fake);
    b.refused(&none, "is missing").await;
}

#[tokio::test]
async fn a_license_that_differs_between_sources_is_refused() {
    let b = board().await;
    let mut manifest = Ext::new("acme", "manifest-differs");
    manifest.manifest_license = Some("Apache-2.0".into());
    manifest.publish(&b.fake);
    b.refused(&manifest, "manifest's license").await;

    let mut packaged = Ext::new("acme", "package-differs");
    packaged.packaged_license = Some("GPL-3.0".into());
    packaged.publish(&b.fake);
    b.refused(&packaged, "packaged license").await;

    let mut missing = Ext::new("acme", "package-unlicensed");
    missing.packaged_license = None;
    missing.publish(&b.fake);
    b.refused(&missing, "packaged license").await;
}

#[tokio::test]
async fn a_vsix_that_misses_its_checksum_or_names_another_extension_is_refused() {
    let b = board().await;
    let night = Ext::new("acme", "night-owl");
    night.publish_with(&b.fake, night.vsix(), "0".repeat(64));
    b.refused(&night, "checksum").await;

    let other = Ext::new("acme", "other");
    let swapped = Ext::new("acme", "swapped");
    swapped.publish_vsix(&b.fake, other.vsix());
    b.refused(&swapped, "packages acme.other").await;
}

#[tokio::test]
async fn bodies_over_their_caps_are_refused_while_streaming() {
    let b = board().await;
    let big = vec![b' '; 512 * 1024 + 1];
    b.fake.set(ORIGIN, "/api/-/search", Reply { chunked: true, ..Reply::ok(big) });
    let (code, v) = b.search("q=x").await;
    assert_eq!(code, 422, "{v}");
    assert!(v["error"].as_str().unwrap().contains("512 KiB"), "{v}");

    let detail = Ext::new("acme", "big-detail");
    detail.publish(&b.fake);
    let mut padded = detail.detail();
    padded["description"] = json!("x".repeat(256 * 1024));
    b.fake.set(ORIGIN, &detail.api(), Reply { chunked: true, ..Reply::json(&padded) });
    b.refused(&detail, "256 KiB").await;

    let manifest = Ext::new("acme", "big-manifest");
    manifest.publish(&b.fake);
    let mut padded = manifest.manifest(&manifest.manifest_license);
    padded["description"] = json!("x".repeat(256 * 1024));
    let path = format!("/{}/{}/{}/package.json", manifest.ns, manifest.name, manifest.version);
    b.fake.set(FILES, &path, Reply { chunked: true, ..Reply::json(&padded) });
    b.refused(&manifest, "256 KiB").await;

    let sum = Ext::new("acme", "big-checksum");
    sum.publish_with(&b.fake, sum.vsix(), format!("{}\n{}", "a".repeat(64), " ".repeat(256)));
    let sha = format!("{}/file/{}.sha256", sum.api(), sum.artifact());
    b.fake.set(ORIGIN, &sha, Reply { chunked: true, ..Reply::ok(format!("{}\n{}", "a".repeat(64), " ".repeat(256))) });
    b.refused(&sum, "256-byte").await;

    let vsix = Ext::new("acme", "big-vsix");
    vsix.publish(&b.fake);
    b.fake.set(FILES, &vsix.vsix_path(), Reply { chunked: true, ..Reply::ok(vec![0u8; 20 * 1024 * 1024 + 1]) });
    b.refused(&vsix, "20 MiB").await;
}

fn with_file(ext: &Ext, name: &str, bytes: Vec<u8>, method: CompressionMethod) -> Ext {
    let mut ext = ext.clone();
    ext.files.push((name.into(), bytes, method));
    ext
}

#[tokio::test]
async fn archives_over_the_zip_limits_are_refused() {
    let b = board().await;

    let mut many = Ext::new("acme", "many-entries");
    for i in 0..5_000 {
        many.files.push((format!("extension/pad/{i}.txt"), Vec::new(), CompressionMethod::Stored));
    }
    many.publish(&b.fake);
    b.refused(&many, "over the limit of 5000").await;

    let huge = with_file(
        &Ext::new("acme", "huge"),
        "extension/zeros.bin",
        vec![0u8; 101 * 1024 * 1024],
        CompressionMethod::Deflated,
    );
    huge.publish(&b.fake);
    b.refused(&huge, "over 100 MiB").await;

    let bomb = with_file(
        &Ext::new("acme", "bomb"),
        "extension/zeros.bin",
        vec![0u8; 1024 * 1024],
        CompressionMethod::Deflated,
    );
    bomb.publish(&b.fake);
    b.refused(&bomb, "ratio limit of 200").await;

    let mut fat = Ext::new("acme", "fat-theme");
    fat.files[0] = (
        "extension/themes/night.json".into(),
        format!("{DARK}{}", " ".repeat(256 * 1024)).into_bytes(),
        CompressionMethod::Stored,
    );
    fat.publish(&b.fake);
    b.refused(&fat, "256 KiB file limit").await;
}

#[tokio::test]
async fn extensions_over_the_theme_limits_are_refused() {
    let b = board().await;

    let mut crowded = Ext::new("acme", "crowded");
    crowded.themes =
        (0..41).map(|_| json!({"label": "Night", "uiTheme": "vs-dark", "path": "./themes/night.json"})).collect();
    crowded.publish(&b.fake);
    b.refused(&crowded, "over the limit of 40").await;

    let mut deep = Ext::new("acme", "deep");
    deep.files.retain(|(n, _, _)| n != "extension/themes/night.json");
    for i in 0..10 {
        let next = if i < 9 { format!(r#""include": "./t{}.json","#, i + 1) } else { String::new() };
        deep.files.push((
            format!("extension/themes/t{i}.json"),
            format!(r##"{{{next} "colors": {{"editor.background": "#000000"}}}}"##).into_bytes(),
            CompressionMethod::Deflated,
        ));
    }
    deep.themes = vec![json!({"label": "Deep", "uiTheme": "vs-dark", "path": "./themes/t0.json"})];
    deep.publish(&b.fake);
    b.refused(&deep, "deeper than 8").await;

    let mut cycle = Ext::new("acme", "cycle");
    cycle.files.push((
        "extension/themes/a.json".into(),
        br#"{"include": "./b.json"}"#.to_vec(),
        CompressionMethod::Deflated,
    ));
    cycle.files.push((
        "extension/themes/b.json".into(),
        br#"{"include": "./a.json"}"#.to_vec(),
        CompressionMethod::Deflated,
    ));
    cycle.themes = vec![json!({"label": "Cycle", "uiTheme": "vs-dark", "path": "./themes/a.json"})];
    cycle.publish(&b.fake);
    b.refused(&cycle, "includes itself").await;

    let mut escape = Ext::new("acme", "escape");
    escape.themes = vec![json!({"label": "Escape", "uiTheme": "vs-dark", "path": "../../etc/theme.json"})];
    escape.publish(&b.fake);
    b.refused(&escape, "outside the extension").await;

    let mut plist = Ext::new("acme", "textmate");
    plist.themes = vec![json!({"label": "Old", "uiTheme": "vs-dark", "path": "./themes/old.tmTheme"})];
    plist.files.push(("extension/themes/old.tmTheme".into(), b"<plist/>".to_vec(), CompressionMethod::Deflated));
    plist.publish(&b.fake);
    b.refused(&plist, "TextMate").await;
}

#[tokio::test]
async fn a_slow_answer_runs_into_the_deadline() {
    let b = board_with(300).await;
    let night = Ext::new("acme", "night-owl");
    night.publish(&b.fake);
    b.fake.set(ORIGIN, &night.api(), Reply { delay: Some(Duration::from_secs(5)), ..Reply::json(&night.detail()) });
    let (code, v) = b.install("acme", "night-owl", "1.2.0").await;
    assert_eq!(code, 504, "{v}");
}

#[tokio::test]
async fn an_icon_over_its_cap_is_left_out() {
    let b = board().await;
    let night = Ext::new("acme", "night-owl");
    night.publish(&b.fake);
    let mut big = PNG.to_vec();
    big.resize(128 * 1024 + 1, 0);
    let icon = format!("/{}/{}/{}/images/icon.png", night.ns, night.name, night.version);
    b.fake.set(FILES, &icon, Reply { chunked: true, ..Reply::ok(big) });
    let (code, v) = b.install("acme", "night-owl", "1.2.0").await;
    assert_eq!(code, 200, "{v}");
    assert_eq!(v["icon"], Value::Null);
    assert_eq!(v["themes"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn a_search_whose_every_lookup_failed_reports_the_failure() {
    let b = board().await;
    let night = Ext::new("acme", "night-owl");
    night.publish(&b.fake);
    b.fake.set(ORIGIN, &night.api(), Reply { status: 500, ..Reply::ok("down") });
    b.fake.set(ORIGIN, "/api/-/search", Reply::json(&search_page(&[night.hit()])));
    let (code, v) = b.search("q=night").await;
    assert_eq!(code, 502, "{v}");
    assert!(v["error"].as_str().unwrap().contains("500"), "{v}");
}

#[tokio::test]
async fn a_theme_without_an_opaque_canvas_is_refused() {
    let b = board().await;
    for (name, colors) in [
        ("no-canvas", r##"{"colors": {"focusBorder": "#4ea1e8"}}"##),
        ("glass", r##"{"colors": {"editor.background": "#0e141b80"}}"##),
    ] {
        let mut ext = Ext::new("acme", name);
        ext.files.push(("extension/themes/plain.json".into(), colors.into(), CompressionMethod::Deflated));
        ext.themes = vec![json!({"label": "Plain", "uiTheme": "vs-dark", "path": "./themes/plain.json"})];
        ext.publish(&b.fake);
        b.refused(&ext, "no opaque editor.background").await;
    }
}

#[tokio::test]
async fn a_vsix_with_a_repeated_entry_name_is_refused() {
    let b = board().await;
    let mut twice = Ext::new("acme", "twice");
    twice.files.push(("extension/pad/a.txt".into(), b"a".to_vec(), CompressionMethod::Stored));
    twice.files.push(("extension/pad/b.txt".into(), b"b".to_vec(), CompressionMethod::Stored));
    let mut vsix = twice.vsix();
    let (from, to) = (b"extension/pad/b.txt", b"extension/pad/a.txt");
    let mut i = 0;
    while let Some(at) = vsix[i..].windows(from.len()).position(|w| w == from) {
        vsix[i + at..i + at + to.len()].copy_from_slice(to);
        i += at + to.len();
    }
    twice.publish_vsix(&b.fake, vsix);
    b.refused(&twice, "same entry name twice").await;
}

#[tokio::test]
async fn an_extension_that_needs_over_320_files_read_is_refused() {
    let b = board().await;
    let mut wide = Ext::new("acme", "wide");
    for i in 0..8 {
        let next = if i < 7 { format!(r#""include": "./c{}.json","#, i + 1) } else { String::new() };
        let body = format!(r##"{{{next} "colors": {{"editor.background": "#000000"}}}}"##);
        wide.files.push((format!("extension/themes/c{i}.json"), body.into_bytes(), CompressionMethod::Deflated));
    }
    wide.themes = (0..40).map(|_| json!({"label": "Wide", "uiTheme": "vs-dark", "path": "./themes/c0.json"})).collect();
    wide.publish(&b.fake);
    b.refused(&wide, "more than 320 files").await;
}

#[tokio::test]
async fn a_page_with_one_failed_lookup_keeps_its_place() {
    let b = board().await;
    let gone = Ext::new("acme", "gone");
    let mut gpl = Ext::new("acme", "gpl-theme");
    gpl.license = Some("GPL-3.0".into());
    gpl.publish(&b.fake);
    let page = json!({"offset": 0, "totalSize": 40, "extensions": [gone.hit(), gpl.hit()]});
    b.fake.set(ORIGIN, "/api/-/search", Reply::json(&page));
    let (code, v) = b.search("q=x").await;
    assert_eq!(code, 200, "{v}");
    assert_eq!((&v["results"], &v["nextOffset"]), (&json!([]), &json!(2)));
    b.fake.assert_only_allowed();
}

fn catppuccin(b: &Board) -> Ext {
    let ext = Ext::new("catppuccin", "catppuccin-vsc");
    ext.publish(&b.fake);
    let night = Ext::new("acme", "night-owl");
    night.publish(&b.fake);
    let mut hit = ext.hit();
    hit["displayName"] = json!("Catppuccin for VSCode");
    hit["description"] = json!("Soothing pastel theme for VSCode");
    b.fake.set(ORIGIN, "/api/-/search", Reply::json(&search_page(&[])));
    b.fake.search_for("catp", &json!({"offset": 0, "totalSize": 40, "extensions": [night.hit(), hit]}));
    ext
}

#[tokio::test]
async fn a_misspelled_prefix_falls_back_to_the_closest_matches() {
    for (query, tried) in [("catpu", vec!["catpu", "catp"]), ("catpucc", vec!["catpucc", "catpuc", "catpu", "catp"])] {
        let b = board().await;
        catppuccin(&b);
        let (code, v) = b.search(&format!("q={query}")).await;
        assert_eq!(code, 200, "{v}");
        assert_eq!((&v["query"], &v["fallback"], &v["nextOffset"]), (&json!(query), &json!(true), &Value::Null));
        let names: Vec<&str> = v["results"].as_array().unwrap().iter().map(|r| r["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["catppuccin-vsc"], "{v}");
        assert_eq!(b.fake.searched(), tried);
        assert!(!b.fake.seen().iter().any(|s| s.contains("night-owl")), "{:?}", b.fake.seen());
        b.fake.assert_only_allowed();
    }
}

#[tokio::test]
async fn a_query_that_matches_nothing_stays_empty() {
    let b = board().await;
    let night = Ext::new("acme", "night-owl");
    night.publish(&b.fake);
    b.fake.set(ORIGIN, "/api/-/search", Reply::json(&search_page(&[])));
    b.fake.search_for("zzz", &search_page(&[night.hit()]));
    let (code, v) = b.search("q=zzzzqqqq").await;
    assert_eq!(code, 200, "{v}");
    assert_eq!((&v["results"], &v["fallback"]), (&json!([]), &json!(false)));
    assert_eq!(b.fake.searched(), ["zzzzqqqq", "zzzzqq", "zzzzq", "zzzz", "zzz"]);
    assert!(!b.fake.seen().iter().any(|s| s.contains("night-owl")), "{:?}", b.fake.seen());
}

#[tokio::test]
async fn an_exact_match_and_a_later_page_never_fall_back() {
    let b = board().await;
    let night = Ext::new("acme", "night-owl");
    night.publish(&b.fake);
    b.fake.set(ORIGIN, "/api/-/search", Reply::json(&search_page(&[])));
    b.fake.search_for("night", &search_page(&[night.hit()]));
    let (code, v) = b.search("q=night").await;
    assert_eq!((code, &v["fallback"], v["results"].as_array().unwrap().len()), (200, &json!(false), 1), "{v}");
    let (code, v) = b.search("q=catpucc&offset=16").await;
    assert_eq!((code, &v["fallback"], &v["results"]), (200, &json!(false), &json!([])), "{v}");
    assert_eq!(b.fake.searched(), ["night", "catpucc"]);
}

#[tokio::test]
async fn a_failed_fallback_answers_with_the_empty_search() {
    let b = board().await;
    b.fake.set(ORIGIN, "/api/-/search", Reply::json(&search_page(&[])));
    for q in ["catp", "cat"] {
        b.fake.set(ORIGIN, &format!("/api/-/search?query={q}"), Reply { status: 500, ..Reply::ok("down") });
    }
    let (code, v) = b.search("q=catpu").await;
    assert_eq!(code, 200, "{v}");
    assert_eq!((&v["results"], &v["fallback"]), (&json!([]), &json!(false)));
    assert_eq!(b.fake.searched(), ["catpu", "catp", "cat"]);
}

#[tokio::test]
async fn the_fallback_shortens_past_a_failed_or_unrelated_prefix() {
    let b = board().await;
    let ext = catppuccin(&b);
    let night = Ext::new("acme", "night-owl");
    let mut hit = ext.hit();
    hit["displayName"] = json!("Catppuccin for VSCode");
    b.fake.set(ORIGIN, "/api/-/search?query=catpuc", Reply { status: 500, ..Reply::ok("down") });
    b.fake.search_for("catp", &search_page(&[night.hit()]));
    b.fake.search_for("cat", &search_page(&[night.hit(), hit]));
    let (code, v) = b.search("q=catpucc").await;
    assert_eq!((code, &v["fallback"]), (200, &json!(true)), "{v}");
    assert_eq!(v["results"][0]["name"], json!("catppuccin-vsc"), "{v}");
    assert_eq!(b.fake.searched(), ["catpucc", "catpuc", "catpu", "catp", "cat"]);
}

#[tokio::test]
async fn a_malformed_search_answer_is_not_kept() {
    let b = board().await;
    let night = Ext::new("acme", "night-owl");
    night.publish(&b.fake);
    b.fake.search_for("night", &json!({"extensions": null}));
    let (code, v) = b.search("q=night").await;
    assert_eq!((code, &v["results"]), (200, &json!([])), "{v}");
    b.fake.search_for("night", &search_page(&[night.hit()]));
    let (code, v) = b.search("q=night").await;
    assert_eq!((code, v["results"].as_array().unwrap().len()), (200, 1), "{v}");
}

#[tokio::test]
async fn an_icon_that_failed_to_load_is_fetched_again() {
    let b = board().await;
    let night = Ext::new("acme", "night-owl");
    night.publish(&b.fake);
    b.fake.search_for("night", &search_page(&[night.hit()]));
    let icon = format!("/{}/{}/{}/images/icon.png", night.ns, night.name, night.version);
    for failure in [503, 404] {
        b.fake.set(FILES, &icon, Reply { status: failure, ..Reply::ok("busy") });
        let (code, v) = b.search("q=night").await;
        assert_eq!((code, &v["results"][0]["icon"]), (200, &Value::Null), "{failure}: {v}");
    }
    b.fake.set(FILES, &icon, Reply::ok(PNG));
    let listed = format!("{}/file/images/icon.png", night.api());
    b.fake.set(ORIGIN, &listed, Reply::redirect(&format!("https://{EVIL}/icon.png")));
    let (code, v) = b.search("q=night").await;
    assert_eq!((code, &v["results"][0]["icon"]), (200, &Value::Null), "refused: {v}");
    b.fake.set(ORIGIN, &listed, Reply::redirect(&format!("https://{FILES}{icon}")));
    let (code, v) = b.search("q=night").await;
    assert_eq!(code, 200, "{v}");
    assert!(v["results"][0]["icon"].as_str().unwrap().starts_with("data:image/png;base64,"), "{v}");
    let calls = b.fake.seen().len();
    b.search("q=night").await;
    assert_eq!(b.fake.seen().len(), calls, "{:?}", &b.fake.seen()[calls..]);
}

#[tokio::test]
async fn a_repeated_or_shortened_query_is_answered_from_the_cache() {
    let b = board().await;
    catppuccin(&b);
    let (_, first) = b.search("q=catpucc").await;
    let calls = b.fake.seen().len();
    for query in ["catpucc", "catpuc", "catpu"] {
        let (code, v) = b.search(&format!("q={query}")).await;
        assert_eq!(code, 200, "{v}");
        assert_eq!(v["results"], first["results"], "{query}");
        assert_eq!(b.fake.seen().len(), calls, "{query}: {:?}", &b.fake.seen()[calls..]);
    }
}

#[tokio::test]
async fn the_fallback_looks_up_each_extension_once() {
    let b = board().await;
    let ext = catppuccin(&b);
    let broken = Ext::new("catppuccin", "catppuccin-broken");
    b.fake.set(ORIGIN, &broken.api(), Reply { status: 500, ..Reply::ok("down") });
    for q in ["catpuc", "catpu", "catp"] {
        b.fake.search_for(q, &search_page(&[broken.hit()]));
    }
    let mut shouted = ext.hit();
    shouted["namespace"] = json!("Catppuccin");
    b.fake.search_for("cat", &search_page(&[broken.hit(), ext.hit(), shouted, ext.hit()]));
    let (code, v) = b.search("q=catpucc").await;
    assert_eq!((code, &v["fallback"]), (200, &json!(true)), "{v}");
    let names: Vec<&str> = v["results"].as_array().unwrap().iter().map(|r| r["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["catppuccin-vsc"], "{v}");
    for e in [&broken, &ext] {
        let lookups = b.fake.seen().iter().filter(|s| s.ends_with(&e.api())).count();
        assert_eq!(lookups, 1, "{}: {:?}", e.name, b.fake.seen());
    }
    assert!(!b.fake.seen().iter().any(|s| s.contains("/Catppuccin/")), "{:?}", b.fake.seen());
}

#[tokio::test]
async fn a_hit_in_another_letter_case_is_listed_under_its_canonical_name() {
    let b = board().await;
    let ext = Ext::new("Acme", "night-owl");
    ext.publish(&b.fake);
    b.fake.set(ORIGIN, "/api/acme/night-owl/1.2.0", Reply::json(&ext.detail()));
    let mut hit = ext.hit();
    hit["namespace"] = json!("acme");
    b.fake.search_for("night", &search_page(&[hit]));
    let (code, v) = b.search("q=night").await;
    assert_eq!(code, 200, "{v}");
    let r = &v["results"][0];
    assert_eq!(r["namespace"], json!("Acme"), "{v}");
    assert!(r["icon"].as_str().unwrap().starts_with("data:image/png;base64,"), "{v}");
}
