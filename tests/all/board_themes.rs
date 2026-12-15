use inspan::board_themes::{MAX_THEMES, PICK_ORDER_KEEP_MINUTES, ThemeExpect};
use inspan::config::Config;
use inspan::fake::{Failure, Gate, Rule};
use reqwest::Method;
use serde_json::{Value, json};

use crate::board::{Srv, start, tailscale_config};
use crate::common::*;

const TS_HOST: &str = "box.acme.ts.net:47732";
const TS_ORIGIN: &str = "https://box.acme.ts.net:47732";

fn harbor_night() -> Value {
    json!({
        "version": 1,
        "name": "  Harbor Night ",
        "appearance": "dark",
        "canvas": "#0e141b",
        "accent": "#4ea1e8",
        "colors": {"surface": "#131b24"},
        "variants": {"light": {"canvas": "#f5f7f8"}},
        "source": {"kind": "vscode", "label": "Harbor"}
    })
}

async fn call(s: &Srv, method: Method, path: &str, body: Option<Value>, csrf: Option<&str>) -> (u16, Value) {
    let mut req = s.http.request(method, format!("{}{path}", s.base)).header("Origin", &s.base);
    if let Some(b) = body {
        req = req.json(&b);
    }
    if let Some(c) = csrf {
        req = req.header("X-Inspan-CSRF", c);
    }
    let r = req.send().await.unwrap();
    (r.status().as_u16(), r.json().await.unwrap_or(Value::Null))
}

async fn theme(s: &Srv, method: Method, id: &str, body: Option<Value>, csrf: Option<&str>) -> (u16, Value) {
    call(s, method, &format!("/api/board/themes/{id}"), body, csrf).await
}

async fn pick(s: &Srv, body: Value) -> (u16, Value) {
    call(s, Method::PUT, "/api/board/theme", Some(body), Some(&s.csrf())).await
}

async fn sheet(s: &Srv, rev: Option<&str>) -> (u16, String, String) {
    let q = rev.map(|r| format!("?rev={r}")).unwrap_or_default();
    let r = s.http.get(format!("{}/api/board/theme.css{q}", s.base)).send().await.unwrap();
    let cache = r.headers()["cache-control"].to_str().unwrap().to_string();
    assert_eq!(r.headers()["content-type"], "text/css; charset=utf-8");
    assert!(r.headers().contains_key("content-security-policy"));
    (r.status().as_u16(), cache, r.text().await.unwrap())
}

fn ids(list: &Value) -> Vec<&str> {
    list.as_array().unwrap().iter().map(|t| t["id"].as_str().unwrap()).collect()
}

#[tokio::test]
async fn board_themes_start_with_the_built_ins_and_no_pick() {
    let s = start(H::new()).await;
    let v = s.get("/api/board/themes").await;
    assert_eq!((&v["version"], &v["defaultTheme"], &v["maxThemes"]), (&json!(1), &json!("dispatch"), &json!(50)));
    assert_eq!(ids(&v["builtins"]), ["dispatch", "workspace", "harbor", "graphite", "fjord", "linen"]);
    assert_eq!(v["builtins"][0]["exact"], true);
    assert_eq!(v["builtins"][2]["file"]["canvas"], "#0e141b");
    assert_eq!((&v["themes"], &v["pick"], &v["rev"]), (&json!([]), &Value::Null, &Value::Null));
    assert_eq!(v["active"], json!({"light": null, "dark": null}));
    let (code, cache, css) = sheet(&s, None).await;
    assert_eq!((code, cache.as_str(), css.as_str()), (200, "no-store", ""));
}

#[tokio::test]
async fn a_picked_theme_persists_and_serves_its_stylesheet_across_a_restart() {
    let s = start(H::new()).await;
    let csrf = s.csrf();
    let (code, saved) = theme(&s, Method::PUT, "harbor-night", Some(harbor_night()), Some(&csrf)).await;
    assert_eq!(code, 201, "{saved}");
    assert_eq!((&saved["theme"]["name"], &saved["theme"]["updatedAt"]), (&json!("Harbor Night"), &json!(T0)));
    assert_eq!(saved["theme"]["file"]["colors"], json!({"surface": "#131b24"}));
    assert_eq!(saved["rev"], Value::Null);

    let (code, picked) = pick(&s, json!({"version": 1, "theme": "harbor-night"})).await;
    assert_eq!(code, 200, "{picked}");
    assert_eq!(picked["pick"], json!({"light": "harbor-night", "dark": "harbor-night"}));
    assert_eq!(picked["previous"], Value::Null);
    assert_eq!(picked["active"], json!({"light": "harbor-night", "dark": "harbor-night"}));
    let rev = picked["rev"].as_str().unwrap().to_string();

    let (code, cache, css) = sheet(&s, Some(&rev)).await;
    assert_eq!((code, cache.as_str()), (200, "private, max-age=31536000, immutable"));
    assert!(css.starts_with("html:root[data-layout][data-theme=\"dark\"] {\n  --theme-canvas: #0e141b;\n"), "{css}");
    assert!(css.contains("  --theme-surface: #131b24;\n"), "{css}");
    assert!(css.contains("html:root[data-layout][data-theme=\"light\"] {\n  --theme-canvas: #f5f7f8;\n"), "{css}");
    assert!(css.contains("--theme-header-interrupt:"), "{css}");
    assert_eq!(sheet(&s, Some("stale")).await.1, "no-store");

    let edited =
        json!({"version": 1, "name": "Harbor Night", "appearance": "dark", "canvas": "#101820", "accent": "#4ea1e8"});
    let (code, again) = theme(&s, Method::PUT, "harbor-night", Some(edited.clone()), Some(&csrf)).await;
    assert_eq!(code, 200, "{again}");
    let rev2 = again["rev"].as_str().unwrap().to_string();
    assert_ne!(rev2, rev);
    assert!(sheet(&s, Some(&rev2)).await.2.contains("--theme-canvas: #101820;"));

    let before = s.get("/api/board/themes").await;
    let s = s.restart().await;
    let v = s.get("/api/board/themes").await;
    assert_eq!(v, before);
    assert_eq!(ids(&v["themes"]), ["harbor-night"]);
    assert_eq!(v["rev"], json!(rev2));

    let (code, split) = pick(&s, json!({"version": 1, "light": "linen", "dark": "harbor-night"})).await;
    assert_eq!(code, 200, "{split}");
    assert_eq!(split["previous"], json!({"light": "harbor-night", "dark": "harbor-night"}));
    let css = sheet(&s, None).await.2;
    let linen = &s.get("/api/board/themes").await["builtins"][5]["file"]["variants"]["dark"]["canvas"];
    assert_eq!(linen, "#1a1814");
    assert!(css.contains("--theme-canvas: #101820;") && css.contains("--theme-canvas: #f7f4ee;"), "{css}");

    let (code, held) = theme(&s, Method::DELETE, "harbor-night", None, Some(&s.csrf())).await;
    assert_eq!(code, 400, "{held}");
    assert!(held["error"].as_str().unwrap().contains("pick another theme before deleting it"), "{held}");
    assert_eq!(ids(&s.get("/api/board/themes").await["themes"]), ["harbor-night"]);

    let (code, _) = pick(&s, json!({"version": 1, "light": "linen", "dark": "workspace"})).await;
    assert_eq!(code, 200);
    let (code, gone) = theme(&s, Method::DELETE, "harbor-night", None, Some(&s.csrf())).await;
    assert_eq!(code, 200, "{gone}");
    assert_eq!(gone["active"], json!({"light": "linen", "dark": "workspace"}));
    assert_eq!(theme(&s, Method::PUT, "harbor-night", Some(edited), Some(&s.csrf())).await.0, 201);
    let css = sheet(&s, None).await.2;
    assert!(!css.contains("#101820") && css.contains("--theme-canvas: #f7f4ee;"), "{css}");

    let (code, cleared) = pick(&s, json!({"version": 1, "theme": null})).await;
    assert_eq!((code, &cleared["pick"], &cleared["rev"]), (200, &Value::Null, &Value::Null));
    assert_eq!(cleared["previous"], json!({"light": "linen", "dark": "workspace"}));
    assert_eq!(sheet(&s, None).await.2, "");
}

#[tokio::test]
async fn an_open_vsx_pack_identity_survives_a_save_and_a_restart_beside_older_themes() {
    let s = start(H::new()).await;
    let csrf = s.csrf();
    let older = json!({"version": 1, "name": "Mocha", "appearance": "dark", "canvas": "#1e1e2e", "accent": "#cba6f7",
        "source": {"kind": "vscode", "label": "Catppuccin Mocha"}});
    s.h.app.wf.put_board_theme("mocha", older.to_string().as_bytes(), &ThemeExpect::any()).unwrap();
    let pack = json!({"extension": "Catppuccin.catppuccin-vsc", "version": "3.16.0", "palette": "Catppuccin Latte"});
    let latte = json!({"version": 1, "name": "Catppuccin Latte", "appearance": "light", "canvas": "#eff1f5",
        "accent": "#8839ef", "source": {"kind": "openvsx", "label": "Catppuccin for VSCode", "pack": pack}});
    let (code, saved) = theme(&s, Method::PUT, "catppuccin-latte", Some(latte), Some(&csrf)).await;
    assert_eq!(code, 201, "{saved}");
    assert_eq!(saved["theme"]["file"]["source"]["pack"], pack);

    let s = s.restart().await;
    let v = s.get("/api/board/themes").await;
    assert_eq!(ids(&v["themes"]), ["catppuccin-latte", "mocha"]);
    assert_eq!(v["themes"][0]["file"]["source"]["pack"], pack);
    assert_eq!(v["themes"][1]["file"]["source"], json!({"kind": "vscode", "label": "Catppuccin Mocha"}));
    assert_eq!(v["discarded"], json!([]));
    let (code, picked) = pick(&s, json!({"version": 1, "light": "catppuccin-latte", "dark": "mocha"})).await;
    assert_eq!((code, &picked["active"]), (200, &json!({"light": "catppuccin-latte", "dark": "mocha"})), "{picked}");

    let mixed = json!({"version": 1, "name": "x", "appearance": "dark", "canvas": "#1e1e2e", "accent": "#cba6f7",
        "source": {"kind": "vscode", "pack": pack}});
    let (code, r) = theme(&s, Method::PUT, "mixed", Some(mixed), Some(&s.csrf())).await;
    assert_eq!(code, 400, "{r}");
    assert_eq!(r["problems"], json!([{"path": "source.pack", "message": "belongs only to a source of kind openvsx"}]));
    let body = r##"{"version": 1, "name": "x", "appearance": "dark", "canvas": "#1e1e2e", "accent": "#cba6f7",
        "source": {"kind": "openvsx", "pack": {"extension": "a.b", "version": "1", "palette": "Mocha \udbff"}}}"##;
    let r = s
        .http
        .put(format!("{}/api/board/themes/broken", s.base))
        .header("Origin", &s.base)
        .header("X-Inspan-CSRF", s.csrf())
        .header("Content-Type", "application/json")
        .body(body)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 400);
    let r: Value = r.json().await.unwrap();
    let message = "has a broken character (an unpaired surrogate)";
    assert_eq!(r["problems"], json!([{"path": "source.pack.palette", "message": message}]), "{r}");
}

#[tokio::test]
async fn a_one_mode_pick_keeps_the_other_mode_and_null_follows_the_layout() {
    let s = start(H::new()).await;
    let (code, r) = pick(&s, json!({"version": 1, "light": "linen"})).await;
    assert_eq!(code, 200, "{r}");
    assert_eq!((&r["pick"], &r["previous"]), (&json!({"light": "linen", "dark": null}), &Value::Null));
    assert_eq!(r["active"], json!({"light": "linen", "dark": null}));
    let css = sheet(&s, None).await.2;
    assert!(css.contains("[data-theme=\"light\"]") && !css.contains("[data-theme=\"dark\"]"), "{css}");

    let (code, r) = pick(&s, json!({"version": 1, "dark": "harbor"})).await;
    assert_eq!(code, 200, "{r}");
    assert_eq!(r["pick"], json!({"light": "linen", "dark": "harbor"}));
    assert_eq!(r["previous"], json!({"light": "linen", "dark": null}));

    let s = s.restart().await;
    assert_eq!(s.get("/api/board/themes").await["pick"], json!({"light": "linen", "dark": "harbor"}));
    let (_, r) = pick(&s, json!({"version": 1, "light": null})).await;
    assert_eq!(r["pick"], json!({"light": null, "dark": "harbor"}));
    let (_, r) = pick(&s, json!({"version": 1, "light": "linen", "dark": null})).await;
    assert_eq!(
        (&r["pick"], &r["previous"]),
        (&json!({"light": "linen", "dark": null}), &json!({"light": null, "dark": "harbor"}))
    );
    let (code, r) = pick(&s, json!({"version": 1, "light": null})).await;
    assert_eq!((code, &r["pick"], &r["rev"]), (200, &Value::Null, &Value::Null));
    assert_eq!(r["previous"], json!({"light": "linen", "dark": null}));
    assert_eq!(sheet(&s, None).await.2, "");
}

#[tokio::test]
async fn the_page_links_the_picked_theme_before_first_paint() {
    let s = start(H::new()).await;
    if !inspan::web::WEB_EMBEDDED {
        return;
    }
    let html = s.http.get(format!("{}/", s.base)).send().await.unwrap().text().await.unwrap();
    assert!(!html.contains("inspan-theme") && !html.contains("{{THEME}}"), "{html}");
    let (_, picked) = pick(&s, json!({"version": 1, "light": "linen", "dark": "workspace"})).await;
    let rev = picked["rev"].as_str().unwrap();
    let r = s.http.get(format!("{}/", s.base)).send().await.unwrap();
    let csp = r.headers()["content-security-policy"].to_str().unwrap().to_string();
    assert!(csp.contains("style-src 'self';") && !csp.contains("unsafe-inline"), "{csp}");
    let html = r.text().await.unwrap();
    let link = format!(
        r#"<link rel="stylesheet" id="inspan-theme" href="/api/board/theme.css?rev={rev}" data-light="linen" data-dark="workspace">"#
    );
    assert!(html.contains(&link), "{html}");
    assert!(html.find(&link).unwrap() < html.find("</head>").unwrap());
}

#[tokio::test]
async fn theme_routes_refuse_built_ins_and_failing_overrides() {
    let s = start(H::new()).await;
    let csrf = s.csrf();
    for id in ["dispatch", "harbor"] {
        let (code, r) = theme(&s, Method::PUT, id, Some(harbor_night()), Some(&csrf)).await;
        assert_eq!(code, 403, "{r}");
        assert!(r["error"].as_str().unwrap().ends_with("is a built-in theme and cannot be changed"), "{r}");
        let (code, r) = theme(&s, Method::DELETE, id, None, Some(&csrf)).await;
        assert_eq!(code, 403, "{r}");
        assert!(r["error"].as_str().unwrap().ends_with("cannot be deleted"), "{r}");
    }
    let (code, r) = theme(&s, Method::PUT, "system", Some(harbor_night()), Some(&csrf)).await;
    assert_eq!((code, &r["error"]), (403, &json!("\"system\" is a reserved theme id and cannot be changed")));

    let mut dim = harbor_night();
    dim["colors"] = json!({"text": "#333333"});
    let (code, r) = theme(&s, Method::PUT, "dim", Some(dim), Some(&csrf)).await;
    assert_eq!(code, 400, "{r}");
    let first = &r["refusals"][0];
    assert_eq!(
        (&first["mode"], &first["role"], &first["pair"], &first["min"]),
        (&json!("dark"), &json!("text"), &json!("text on canvas"), &json!(4.5))
    );
    assert!(first["ratio"].as_f64().unwrap() < 4.5, "{r}");
    assert!(r["error"].as_str().unwrap().starts_with("dark: text reaches "), "{r}");
    assert_eq!(r["problems"], json!([]));

    let mut red = harbor_night();
    red["colors"] = json!({"done-fill": "#ff0000"});
    let (code, r) = theme(&s, Method::PUT, "red", Some(red), Some(&csrf)).await;
    assert_eq!(code, 400, "{r}");
    assert!(
        r["refusals"][0]["message"].as_str().unwrap().contains("done-fill hue 29 leaves the green done band"),
        "{r}"
    );

    let bad = [
        ("Bad", harbor_night(), "id", "id must match [a-z0-9][a-z0-9-]{0,47}"),
        (
            "ok",
            json!({"version": 1, "name": "x", "appearance": "dark", "canvas": "#0e141b80", "accent": "#fff"}),
            "canvas",
            "must be opaque",
        ),
        (
            "ok",
            json!({"version": 1, "name": "x", "appearance": "light", "canvas": "#0e141b", "accent": "#fff"}),
            "canvas",
            "reads as dark, but appearance is light",
        ),
        (
            "ok",
            json!({"version": 1, "name": "x", "appearance": "dark", "canvas": "rgb(10, 20%, 30)", "accent": "#fff"}),
            "canvas",
            "must be a hex or rgb() color",
        ),
        (
            "ok",
            json!({"version": 1, "name": "x".repeat(49), "appearance": "dark", "canvas": "#000", "accent": "#fff"}),
            "name",
            "must be 1 to 48 characters",
        ),
        (
            "ok",
            json!({"version": 1, "name": "x", "appearance": "dark", "canvas": "#000", "accent": "#fff", "css": "body{}"}),
            "css",
            "is not a theme field; a theme sets colors only",
        ),
    ];
    for (id, body, path, message) in bad {
        let (code, r) = theme(&s, Method::PUT, id, Some(body.clone()), Some(&csrf)).await;
        assert_eq!(code, 400, "{body}: {r}");
        assert_eq!(r["problems"][0], json!({"path": path, "message": message}), "{body}: {r}");
    }
    let garbled = s
        .http
        .put(format!("{}/api/board/themes/ok", s.base))
        .header("Origin", &s.base)
        .header("X-Inspan-CSRF", &csrf)
        .body("{\"version\": 1,")
        .send()
        .await
        .unwrap();
    assert_eq!(garbled.status(), 400);
    let ill_formed = [
        (r#""name": "Harbor \ud800""#, "name"),
        (r#""name": "x", "source": {"kind": "vscode", "label": "\udc00Harbor"}"#, "source.label"),
    ];
    for (fields, path) in ill_formed {
        let body =
            format!(r##"{{"version": 1, "appearance": "dark", "canvas": "#0e141b", "accent": "#4ea1e8", {fields}}}"##);
        let r = s
            .http
            .put(format!("{}/api/board/themes/ok", s.base))
            .header("Origin", &s.base)
            .header("X-Inspan-CSRF", &csrf)
            .header("Content-Type", "application/json")
            .body(body.clone())
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 400, "{body}");
        let r: Value = r.json().await.unwrap();
        let message = "has a broken character (an unpaired surrogate)";
        assert_eq!(r["problems"], json!([{"path": path, "message": message}]), "{body}: {r}");
        assert_eq!(r["error"], json!(format!("{path}: {message}")), "{body}: {r}");
    }
    let huge = json!({"version": 1, "name": "x", "pad": "x".repeat(40 * 1024)});
    assert_eq!(theme(&s, Method::PUT, "huge", Some(huge), Some(&csrf)).await.0, 413);

    assert_eq!(s.get("/api/board/themes").await["themes"], json!([]));
    assert_eq!(theme(&s, Method::DELETE, "nope", None, Some(&csrf)).await.0, 404);

    let picks = [
        (json!({"version": 1, "theme": "nope"}), "no theme \"nope\""),
        (json!({"version": 1, "dark": "nope"}), "no theme \"nope\""),
        (json!({"version": 1}), "pick one theme"),
        (json!({"version": 1, "theme": null, "light": null}), "pick one theme"),
        (json!({"version": 1, "theme": null, "light": "linen", "dark": "harbor"}), "pick one theme"),
        (json!({"version": 1, "theme": "linen", "dark": "harbor"}), "pick one theme"),
        (json!({"version": 2, "theme": "linen"}), "unsupported theme pick version 2"),
        (json!({"version": 1, "theme": "linen", "mode": "dark"}), "unknown field `mode`"),
    ];
    for (body, want) in picks {
        let (code, r) = pick(&s, body.clone()).await;
        assert_eq!(code, 400, "{body}: {r}");
        assert!(r["error"].as_str().unwrap().contains(want), "{body}: {r}");
    }

    for n in 0..MAX_THEMES {
        let body = json!({"version": 1, "name": format!("n{n}"), "appearance": "dark", "canvas": "#0e141b", "accent": "#4ea1e8"});
        s.h.app.wf.put_board_theme(&format!("t{n}"), body.to_string().as_bytes(), &ThemeExpect::any()).unwrap();
    }
    let (code, r) = theme(&s, Method::PUT, "one-more", Some(harbor_night()), Some(&csrf)).await;
    assert_eq!((code, &r["error"]), (400, &json!("the board keeps at most 50 themes")));
    assert_eq!(theme(&s, Method::PUT, "t0", Some(harbor_night()), Some(&csrf)).await.0, 200);
}

#[tokio::test]
async fn stored_themes_that_are_corrupt_are_discarded_and_never_painted() {
    let s = start(H::new()).await;
    let raw = [
        ("theme", "garbled", "{not json".to_string()),
        ("theme", "dispatch", harbor_night().to_string()),
        ("theme", "Upper", harbor_night().to_string()),
        (
            "theme",
            "translucent",
            json!({"version": 1, "name": "T", "appearance": "dark", "canvas": "#00000080", "accent": "#fff"})
                .to_string(),
        ),
        ("pick", "active", json!({"version": 1, "light": "translucent", "dark": "garbled"}).to_string()),
        ("mystery", "x", "{}".to_string()),
    ];
    for (kind, id, data) in raw {
        s.h.app.store.board_theme_put(kind, id, &data, T0, |_| Ok::<(), ()>(())).unwrap().unwrap();
    }
    let v = s.get("/api/board/themes").await;
    assert_eq!(v["themes"], json!([]));
    assert_eq!(v["discarded"], json!(["x", "Upper", "dispatch", "garbled", "translucent"]));
    assert_eq!(v["pick"], json!({"light": "translucent", "dark": "garbled"}));
    assert_eq!((&v["active"], &v["rev"]), (&json!({"light": null, "dark": null}), &Value::Null));
    assert_eq!(sheet(&s, None).await.2, "");
}

#[tokio::test]
async fn a_pick_left_naming_a_deleted_theme_holds_its_id_until_a_new_pick() {
    let s = start(H::new()).await;
    let ghost = json!({"version": 1, "light": "linen", "dark": "ghost"}).to_string();
    s.h.app.store.board_theme_put("pick", "active", &ghost, T0, |_| Ok::<(), ()>(())).unwrap().unwrap();
    let (code, gone) = theme(&s, Method::DELETE, "ghost", None, Some(&s.csrf())).await;
    assert_eq!(code, 404, "{gone}");

    let (code, held) = theme(&s, Method::PUT, "ghost", Some(harbor_night()), Some(&s.csrf())).await;
    assert_eq!(code, 400, "{held}");
    assert!(held["error"].as_str().unwrap().contains("pick a theme again before saving it"), "{held}");
    assert_eq!(s.get("/api/board/themes").await["themes"], json!([]));

    let (code, kept) = pick(&s, json!({"version": 1, "light": "harbor"})).await;
    assert_eq!(code, 200, "{kept}");
    assert_eq!(kept["pick"], json!({"light": "harbor", "dark": "ghost"}));
    let (code, _) = pick(&s, json!({"version": 1, "light": "linen", "dark": "workspace"})).await;
    assert_eq!(code, 200);
    let (code, saved) = theme(&s, Method::PUT, "ghost", Some(harbor_night()), Some(&s.csrf())).await;
    assert_eq!(code, 201, "{saved}");
    assert_eq!(saved["active"], json!({"light": "linen", "dark": "workspace"}));
}

#[tokio::test]
async fn board_themes_follow_tailscale_auth_and_csrf() {
    let h = H::build(Vec::new(), tailscale_config(None, false));
    h.tailscale.set_host_login("alice@acme.example");
    let s = start(h).await;
    let csrf = s.csrf();
    let send = |method: Method, path: &str, login: &str, csrf: Option<&str>, body: Option<Value>| {
        let mut req = s
            .http
            .request(method, format!("{}{path}", s.base))
            .header("Host", TS_HOST)
            .header("Origin", TS_ORIGIN)
            .header("X-Forwarded-Proto", "https")
            .header("Tailscale-User-Login", login);
        if let Some(b) = body {
            req = req.json(&b);
        }
        if let Some(c) = csrf {
            req = req.header("X-Inspan-CSRF", c);
        }
        req.send()
    };
    let status = |r: reqwest::Response| r.status().as_u16();
    assert_eq!(status(send(Method::GET, "/api/board/themes", "ALICE@ACME.EXAMPLE", None, None).await.unwrap()), 200);
    assert_eq!(status(send(Method::GET, "/api/board/themes", "mallory@acme.example", None, None).await.unwrap()), 403);
    assert_eq!(
        status(send(Method::GET, "/api/board/theme.css", "mallory@acme.example", None, None).await.unwrap()),
        403
    );
    assert_eq!(status(send(Method::GET, "/api/board/theme.css", "alice@acme.example", None, None).await.unwrap()), 200);
    let path = "/api/board/themes/harbor-night";
    let body = Some(harbor_night());
    assert_eq!(status(send(Method::PUT, path, "alice@acme.example", None, body.clone()).await.unwrap()), 403);
    assert_eq!(status(send(Method::PUT, path, "mallory@acme.example", Some(&csrf), body.clone()).await.unwrap()), 403);
    assert_eq!(status(send(Method::PUT, path, "alice@acme.example", Some(&csrf), body).await.unwrap()), 201);
    let choose = Some(json!({"version": 1, "theme": "harbor-night"}));
    assert_eq!(
        status(send(Method::PUT, "/api/board/theme", "alice@acme.example", None, choose.clone()).await.unwrap()),
        403
    );
    assert_eq!(
        status(send(Method::PUT, "/api/board/theme", "alice@acme.example", Some(&csrf), choose).await.unwrap()),
        200
    );
    assert_eq!(status(send(Method::DELETE, path, "alice@acme.example", None, None).await.unwrap()), 403);
    let clear = Some(json!({"version": 1, "theme": null}));
    assert_eq!(
        status(send(Method::PUT, "/api/board/theme", "alice@acme.example", Some(&csrf), clear).await.unwrap()),
        200
    );
    assert_eq!(status(send(Method::DELETE, path, "alice@acme.example", Some(&csrf), None).await.unwrap()), 200);
    let foreign = s
        .http
        .put(format!("{}/api/board/theme", s.base))
        .json(&json!({"version": 1, "theme": "linen"}))
        .header("X-Inspan-CSRF", &csrf)
        .header("Origin", "https://evil.example")
        .send()
        .await
        .unwrap();
    assert_eq!(foreign.status(), 403);
}

#[tokio::test]
async fn theme_writes_honor_create_only_and_version_preconditions() {
    let s = start(H::new()).await;
    let csrf = s.csrf();
    let send = |method: Method, id: &str, body: Option<Value>, guard: Option<(&'static str, String)>| {
        let mut req = s
            .http
            .request(method, format!("{}/api/board/themes/{id}", s.base))
            .header("Origin", &s.base)
            .header("X-Inspan-CSRF", &csrf);
        if let Some(b) = body {
            req = req.json(&b);
        }
        if let Some((name, value)) = guard {
            req = req.header(name, value);
        }
        async move {
            let r = req.send().await.unwrap();
            (r.status().as_u16(), r.json::<Value>().await.unwrap_or(Value::Null))
        }
    };
    let new = || Some(("If-None-Match", "*".to_string()));
    let at = |v: &Value| Some(("If-Match", format!("\"{}\"", v["theme"]["version"].as_str().unwrap())));

    let (code, first) = send(Method::PUT, "harbor-night", Some(harbor_night()), new()).await;
    assert_eq!(code, 201, "{first}");
    let mut other = harbor_night();
    other["name"] = json!("Other");
    let (code, r) = send(Method::PUT, "harbor-night", Some(other.clone()), new()).await;
    assert_eq!(code, 412, "{r}");
    assert!(r["error"].as_str().unwrap().contains("already exists"), "{r}");

    let (code, second) = send(Method::PUT, "harbor-night", Some(other.clone()), at(&first)).await;
    assert_eq!(code, 200, "{second}");
    let (code, r) = send(Method::PUT, "harbor-night", Some(harbor_night()), at(&first)).await;
    assert_eq!(code, 412, "{r}");
    assert!(r["error"].as_str().unwrap().contains("changed since it was read"), "{r}");
    let (code, r) = send(Method::DELETE, "harbor-night", None, at(&first)).await;
    assert_eq!(code, 412, "{r}");

    let (_, list) = call(&s, Method::GET, "/api/board/themes", None, None).await;
    assert_eq!(list["themes"][0]["name"], json!("Other"));
    let (code, r) = send(Method::DELETE, "harbor-night", None, at(&second)).await;
    assert_eq!(code, 200, "{r}");
    let (code, r) = send(Method::PUT, "harbor-night", Some(harbor_night()), at(&second)).await;
    assert_eq!(code, 412, "{r}");
    assert!(r["error"].as_str().unwrap().contains("was deleted"), "{r}");
    let (_, list) = call(&s, Method::GET, "/api/board/themes", None, None).await;
    assert_eq!(ids(&list["themes"]), Vec::<&str>::new());
}

#[tokio::test]
async fn theme_preconditions_follow_wildcards_and_tag_lists() {
    let s = start(H::new()).await;
    let csrf = s.csrf();
    let send = |method: Method, body: Option<Value>, guards: Vec<(&'static str, String)>| {
        let mut req = s
            .http
            .request(method, format!("{}/api/board/themes/harbor-night", s.base))
            .header("Origin", &s.base)
            .header("X-Inspan-CSRF", &csrf);
        if let Some(b) = body {
            req = req.json(&b);
        }
        for (name, value) in guards {
            req = req.header(name, value);
        }
        async move {
            let r = req.send().await.unwrap();
            (r.status().as_u16(), r.json::<Value>().await.unwrap_or(Value::Null))
        }
    };
    let version = |v: &Value| v["theme"]["version"].as_str().unwrap().to_string();
    let named = |name: &str| {
        let mut file = harbor_night();
        file["name"] = json!(name);
        Some(file)
    };

    let (code, r) = send(Method::PUT, named("A"), vec![("If-Match", "*".into())]).await;
    assert_eq!(code, 412, "{r}");
    let (code, first) = send(Method::PUT, named("B"), vec![]).await;
    assert_eq!(code, 201, "{first}");
    let v1 = version(&first);

    let (code, second) = send(Method::PUT, named("C"), vec![("If-Match", "*".into())]).await;
    assert_eq!(code, 200, "{second}");
    let v2 = version(&second);
    let (code, r) = send(Method::PUT, named("D"), vec![("If-Match", format!("\"{v1}\", \"{v2}\""))]).await;
    assert_eq!(code, 200, "{r}");
    let v3 = version(&r);
    let (code, r) = send(Method::PUT, named("E"), vec![("If-Match", format!("W/\"{v3}\""))]).await;
    assert_eq!(code, 412, "{r}");

    let (code, r) = send(Method::PUT, named("F"), vec![("If-None-Match", format!("\"{v1}\", W/\"{v3}\""))]).await;
    assert_eq!(code, 412, "{r}");
    assert!(r["error"].as_str().unwrap().contains("excluded"), "{r}");
    let (code, r) = send(Method::DELETE, None, vec![("If-None-Match", format!("\"{v3}\""))]).await;
    assert_eq!(code, 412, "{r}");
    let (code, r) = send(Method::DELETE, None, vec![("If-None-Match", format!("\"{v1}\""))]).await;
    assert_eq!(code, 200, "{r}");
}

async fn propose(s: &Srv, caller: &str, input: Value) -> Value {
    result(&s.h.exec_as(caller, &format!("async () => wf.theme.propose({input})")).await)
}

#[tokio::test]
async fn wf_theme_read_returns_the_active_theme_library_roles_bands_and_rules() {
    let s = start(H::new()).await;
    let v = result(&s.h.exec("async () => wf.theme.read()").await);
    assert_eq!((&v["version"], &v["defaultTheme"], &v["maxThemes"]), (&json!(1), &json!("dispatch"), &json!(50)));
    for mode in ["light", "dark"] {
        let m = &v["active"][mode];
        assert_eq!(
            (&m["id"], &m["name"], &m["picked"], &m["file"]),
            (&json!("dispatch"), &json!("Dispatch"), &json!(false), &Value::Null)
        );
        assert!(m["palette"]["canvas"].as_str().unwrap().starts_with('#'), "{m}");
        assert!(m["palette"]["header-interrupt"].is_string(), "{m}");
    }
    assert_eq!(ids(&v["builtins"]), ["dispatch", "workspace", "harbor", "graphite", "fjord", "linen"]);
    assert_eq!((&v["themes"], &v["pick"]), (&json!([]), &Value::Null));
    let roles: Vec<&str> = v["roles"].as_array().unwrap().iter().map(|r| r.as_str().unwrap()).collect();
    assert!(
        ["canvas", "text-3", "brand", "interrupt-fill", "paused-border", "blocker-mark"]
            .iter()
            .all(|r| roles.contains(r))
    );
    assert!(!roles.contains(&"header-interrupt"));
    assert_eq!(v["derived"], json!(["header-veil", "header-focus", "header-interrupt"]));
    assert_eq!(v["opaque"], json!(["canvas", "surface", "header", "code"]));
    assert_eq!(v["chromaFloor"], json!(0.06));
    let bands = v["bands"].as_array().unwrap();
    let family: Vec<&str> = bands.iter().map(|b| b["family"].as_str().unwrap()).collect();
    assert_eq!(family, ["interrupt", "done", "active", "blocker", "paused"]);
    assert_eq!(
        (&bands[0]["band"], &bands[0]["from"], &bands[0]["to"], &bands[0]["saturated"]),
        (
            &json!("warm amber"),
            &json!(58),
            &json!(95),
            &json!(["interrupt-fill", "interrupt-text", "header-interrupt"])
        )
    );
    assert!(bands[3]["roles"].as_array().unwrap().contains(&json!("blocker-mark")));
    assert_eq!(bands[3]["saturated"], json!(["blocker-fill", "blocker-text", "blocker-mark"]));
    assert!(v["interruptHolders"].as_array().unwrap().contains(&json!("go")));
    let contrast = v["contrast"].as_array().unwrap();
    assert!(contrast.contains(
        &json!({"pair": "text on canvas", "fg": "text", "bg": "canvas", "min": 4.5, "under": ["surface", "surface-raised"]})
    ));
    let raised = contrast.iter().find(|c| c["pair"] == "text on surface-raised").unwrap();
    assert_eq!(raised["under"], json!(["canvas", "surface"]), "a ground is never composited over itself");
    assert!(
        contrast
            .contains(&json!({"pair": "border-strong on surface", "fg": "border-strong", "bg": "surface", "min": 3, "under": ["canvas", "surface-raised"]}))
    );
    assert!(v["rules"].as_array().unwrap().len() >= 5);

    let doc = result(
        &s.h.exec(
            r##"async () => {
  const { active } = await wf.theme.read();
  const dark = active.dark;
  const theme = { version: 1, name: `${dark.name}, warmer`, appearance: "dark",
    canvas: dark.palette.canvas, accent: dark.palette["active-fill"], colors: { surface: "#1b1714" } };
  const r = await wf.theme.propose({ theme, basedOn: dark.id });
  return r.status === "proposed" ? r.theme.id : r.refusals.map(f => f.message);
}"##,
        )
        .await,
    );
    assert_eq!(doc, "dispatch-warmer", "the documented example passes");
    let (code, _) = theme(&s, Method::DELETE, "dispatch-warmer", None, Some(&s.csrf())).await;
    assert_eq!(code, 200);

    let (code, _) = theme(&s, Method::PUT, "harbor-night", Some(harbor_night()), Some(&s.csrf())).await;
    assert_eq!(code, 201);
    let (code, _) = pick(&s, json!({"version": 1, "light": "linen", "dark": "harbor-night"})).await;
    assert_eq!(code, 200);
    let v = result(&s.h.exec("async () => wf.theme.read()").await);
    assert_eq!(v["pick"], json!({"light": "linen", "dark": "harbor-night"}));
    let dark = &v["active"]["dark"];
    assert_eq!(
        (&dark["id"], &dark["name"], &dark["picked"]),
        (&json!("harbor-night"), &json!("Harbor Night"), &json!(true))
    );
    assert_eq!(
        (&dark["file"]["canvas"], &dark["palette"]["canvas"], &dark["palette"]["surface"]),
        (&json!("#0e141b"), &json!("#0e141b"), &json!("#131b24"))
    );
    assert_eq!(
        (&v["active"]["light"]["id"], &v["active"]["light"]["file"]["name"]),
        (&json!("linen"), &json!("Linen"))
    );
    assert_eq!(ids(&v["themes"]), ["harbor-night"]);

    let workspace = Config::from_value(json!({"board": {"layout": "workspace"}})).unwrap();
    let s = start(H::build(Vec::new(), workspace)).await;
    let v = result(&s.h.exec("async () => wf.theme.read()").await);
    let light = &v["active"]["light"];
    assert_eq!((&light["id"], &light["picked"]), (&json!("workspace"), &json!(false)));
}

#[tokio::test]
async fn a_passing_proposal_is_a_draft_in_the_library_and_never_the_active_theme() {
    let s = start(H::new()).await;
    let (code, _) = pick(&s, json!({"version": 1, "theme": "linen"})).await;
    assert_eq!(code, 200);
    let before = s.get("/api/board/themes").await;
    let css = sheet(&s, None).await.2;

    let mut warmer = harbor_night();
    warmer["name"] = json!("Harbor Night, warmer!");
    warmer.as_object_mut().unwrap().remove("source");
    let r = propose(&s, "mcp:agent", json!({"theme": warmer, "basedOn": "harbor"})).await;
    assert_eq!(r["status"], "proposed", "{r}");
    assert_eq!(
        (&r["theme"]["id"], &r["theme"]["name"]),
        (&json!("harbor-night-warmer"), &json!("Harbor Night, warmer!"))
    );
    assert_eq!(r["theme"]["proposal"], json!({"thread": "mcp:agent", "basedOn": "harbor", "at": T0}));
    assert_eq!(r["theme"]["file"]["source"], json!({"kind": "ai"}));
    assert_eq!(r["active"], json!({"light": "linen", "dark": "linen"}));

    let v = s.get("/api/board/themes").await;
    assert_eq!(ids(&v["themes"]), ["harbor-night-warmer"]);
    assert_eq!(v["themes"][0], r["theme"]);
    assert_eq!((&v["pick"], &v["active"], &v["rev"]), (&before["pick"], &before["active"], &before["rev"]));
    assert_eq!(sheet(&s, None).await.2, css);

    let again = propose(&s, "mcp:other", json!({"theme": harbor_night()})).await;
    assert_eq!((&again["status"], &again["theme"]["id"]), (&json!("proposed"), &json!("harbor-night")));
    assert_eq!(again["theme"]["proposal"], json!({"thread": "mcp:other", "basedOn": null, "at": T0}));
    assert_eq!(again["theme"]["file"]["source"], json!({"kind": "vscode", "label": "Harbor"}));
    let twin = propose(&s, "mcp:other", json!({"theme": harbor_night()})).await;
    assert_eq!(twin["theme"]["id"], "harbor-night-2");
    let mut reserved = harbor_night();
    reserved["name"] = json!("Dark");
    assert_eq!(propose(&s, "mcp:other", json!({"theme": reserved})).await["theme"]["id"], "dark-2");
    let mut odd = harbor_night();
    odd["name"] = json!("ノクターン");
    assert_eq!(propose(&s, "mcp:other", json!({"theme": odd})).await["theme"]["id"], "draft");

    let csrf = s.csrf();
    let mut edited = harbor_night();
    edited["colors"] = json!({"surface": "#141c25"});
    let (code, saved) = theme(&s, Method::PUT, "harbor-night", Some(edited), Some(&csrf)).await;
    assert_eq!(code, 200, "{saved}");
    assert!(saved["theme"].get("proposal").is_none(), "an edit makes a draft an ordinary theme: {saved}");

    let (code, applied) = pick(&s, json!({"version": 1, "dark": "harbor-night-2"})).await;
    assert_eq!(code, 200, "{applied}");
    let v = s.get("/api/board/themes").await;
    let by_id = |id: &str| v["themes"].as_array().unwrap().iter().find(|t| t["id"] == id).unwrap().clone();
    assert!(by_id("harbor-night-2").get("proposal").is_none(), "picking a draft applies it");
    assert_eq!(by_id("harbor-night-2")["version"], twin["theme"]["version"], "picking a draft keeps its version");
    assert_eq!(by_id("dark-2")["proposal"]["thread"], "mcp:other");

    let (code, gone) = theme(&s, Method::DELETE, "dark-2", None, Some(&csrf)).await;
    assert_eq!(code, 200, "{gone}");
    let mut dark = harbor_night();
    dark["name"] = json!("Dark");
    let long = "t".repeat(201);
    let replaced = propose(&s, &long, json!({"theme": dark})).await;
    assert_eq!(replaced["theme"]["id"], "dark-2");
    assert_eq!(replaced["theme"]["proposal"]["thread"], Value::Null, "an oversized caller id is not stored");

    let old_delete = vec![("theme".to_string(), "dark-2".to_string(), None)];
    s.h.app.store.board_theme_batch(T0, |_| Ok::<_, ()>(old_delete)).unwrap().unwrap();
    let mut handmade = harbor_night();
    handmade["colors"] = json!({"surface": "#151d26"});
    let (code, saved) = theme(&s, Method::PUT, "dark-2", Some(handmade), Some(&csrf)).await;
    assert_eq!(code, 201, "{saved}");
    assert!(saved["theme"].get("proposal").is_none(), "a marker left by an older delete stays off a new theme");
    let draft = propose(&s, "mcp:agent", json!({"theme": harbor_night()})).await["theme"]["id"].clone();
    let old_pick = vec![(
        "pick".to_string(),
        "active".to_string(),
        Some(json!({"version": 1, "light": draft, "dark": "harbor-night-2"}).to_string()),
    )];
    s.h.app.store.board_theme_batch(T0, |_| Ok::<_, ()>(old_pick)).unwrap().unwrap();
    let v = s.get("/api/board/themes").await;
    let picked = v["themes"].as_array().unwrap().iter().find(|t| t["id"] == draft).unwrap();
    assert!(picked.get("proposal").is_none(), "a draft an older pick applied is no longer a draft");
    let (code, cleared) = pick(&s, json!({"version": 1, "theme": null})).await;
    assert_eq!(code, 200, "{cleared}");
    let v = s.get("/api/board/themes").await;
    let picked = v["themes"].as_array().unwrap().iter().find(|t| t["id"] == draft).unwrap();
    assert!(picked.get("proposal").is_none(), "clearing that pick does not bring the draft back");

    let same_draft = propose(&s, "mcp:agent", json!({"theme": harbor_night()})).await;
    let same = same_draft["theme"]["id"].clone();
    let listed = s.get("/api/board/themes").await;
    let listed = listed["themes"].as_array().unwrap().iter().find(|t| t["id"] == same).unwrap().clone();
    assert_eq!(
        listed["version"], same_draft["theme"]["version"],
        "the draft's listed version is the one propose returned"
    );
    let id = same.as_str().unwrap();
    let saved = s
        .http
        .put(format!("{}/api/board/themes/{id}", s.base))
        .header("Origin", &s.base)
        .header("X-Inspan-CSRF", &csrf)
        .header("If-Match", format!("\"{}\"", listed["version"].as_str().unwrap()))
        .json(&harbor_night())
        .send()
        .await
        .unwrap();
    assert_eq!(saved.status().as_u16(), 200, "the editor saves a draft with the version it listed");
    let v = s.get("/api/board/themes").await;
    let resaved = v["themes"].as_array().unwrap().iter().find(|t| t["id"] == same).unwrap();
    assert!(resaved.get("proposal").is_none(), "a save of the same file in the same second still ends the draft");
    let draft_version = same_draft["theme"]["version"].as_str().unwrap();
    assert_ne!(resaved["version"].as_str().unwrap(), draft_version);
    let stale = s
        .http
        .delete(format!("{}/api/board/themes/{id}", s.base))
        .header("Origin", &s.base)
        .header("X-Inspan-CSRF", &csrf)
        .header("If-Match", format!("\"{draft_version}\""))
        .send()
        .await
        .unwrap();
    assert_eq!(stale.status().as_u16(), 412, "a stale draft version never deletes the theme the user saved");
    assert!(s.get("/api/board/themes").await["discarded"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn a_failing_proposal_is_refused_with_each_role_pair_and_ratio() {
    let s = start(H::new()).await;
    let mut dim = harbor_night();
    dim["colors"] = json!({"text": "#333333", "done-fill": "#ff0000"});
    let r = propose(&s, "mcp:agent", json!({"theme": dim})).await;
    assert_eq!(r["status"], "refused", "{r}");
    assert_eq!(r["problems"], json!([]));
    let refusals = r["refusals"].as_array().unwrap();
    let text = refusals.iter().find(|f| f["role"] == "text" && f["pair"] == "text on canvas").expect("text on canvas");
    assert_eq!((&text["mode"], &text["min"]), (&json!("dark"), &json!(4.5)));
    assert!(text["ratio"].as_f64().unwrap() < 4.5, "{text}");
    assert!(text["message"].as_str().unwrap().starts_with("dark: text reaches "), "{text}");
    assert!(
        refusals.iter().any(|f| f["message"].as_str().unwrap().contains("done-fill hue 29 leaves the green done band")),
        "{r}"
    );
    assert!(r["error"].as_str().unwrap().contains("more)"), "{r}");

    let broken =
        json!({"version": 1, "name": "", "appearance": "dusk", "canvas": "#0e141b", "accent": "#4ea1e8", "css": "x"});
    let r = propose(&s, "mcp:agent", json!({"theme": broken})).await;
    assert_eq!(r["status"], "refused", "{r}");
    let paths: Vec<&str> = r["problems"].as_array().unwrap().iter().map(|p| p["path"].as_str().unwrap()).collect();
    assert_eq!(paths, ["css", "name", "appearance"]);

    let out =
        s.h.exec(&format!("async () => wf.theme.propose({{ theme: {}, basedOn: \"nope\" }})", harbor_night())).await;
    assert!(err_text(&out).contains("wf.theme.propose: basedOn names no theme \"nope\""), "{}", out.text);

    let v = s.get("/api/board/themes").await;
    assert_eq!((&v["themes"], &v["pick"], &v["rev"]), (&json!([]), &Value::Null, &Value::Null));

    let mut legacy = harbor_night();
    legacy["name"] = json!("Legacy");
    legacy["colors"] = json!({"text": "#333333"});
    s.h.app.store.board_theme_put("theme", "legacy", &legacy.to_string(), T0, |_| Ok::<(), ()>(())).unwrap().unwrap();
    assert_eq!(ids(&s.get("/api/board/themes").await["themes"]), ["legacy"]);
    let repair = propose(&s, "mcp:agent", json!({"theme": harbor_night(), "basedOn": "legacy"})).await;
    assert_eq!(repair["status"], "proposed", "a listed theme that fails a newer check can still be a base: {repair}");
    assert_eq!(repair["theme"]["proposal"]["basedOn"], "legacy");
}

fn ordered(theme: &str, page: &str, seq: u32) -> Value {
    json!({"version": 1, "theme": theme, "order": {"page": page, "seq": seq}})
}

fn both(id: &str) -> Value {
    json!({"light": id, "dark": id})
}

#[tokio::test]
async fn an_ordered_pick_that_lands_before_a_newer_one_is_kept_until_the_newer_one() {
    let s = start(H::new()).await;
    let (code, r) = pick(&s, ordered("fjord", "tab-a", 1)).await;
    assert_eq!(code, 200, "{r}");
    assert_eq!(s.get("/api/board/themes").await["pick"], both("fjord"));
    let (code, r) = pick(&s, ordered("linen", "tab-a", 2)).await;
    assert_eq!(code, 200, "{r}");
    assert_eq!(r["previous"], both("fjord"));
    let v = s.get("/api/board/themes").await;
    assert_eq!(v["pick"], both("linen"));
    assert_eq!(v["discarded"], json!([]), "the order record is not a discarded row");
}

#[tokio::test]
async fn an_ordered_pick_that_lands_after_a_newer_one_is_refused_with_the_boards_pick() {
    let s = start(H::new()).await;
    let (code, r) = pick(&s, ordered("linen", "tab-a", 2)).await;
    assert_eq!(code, 200, "{r}");
    let (code, r) = pick(&s, ordered("fjord", "tab-a", 1)).await;
    assert_eq!(code, 409, "{r}");
    assert!(r["error"].as_str().unwrap().contains("newer theme pick"), "{r}");
    let v = s.get("/api/board/themes").await;
    assert_eq!((&r["pick"], &r["active"], &r["rev"]), (&both("linen"), &both("linen"), &v["rev"]));
    assert_eq!(v["pick"], both("linen"));
    let (code, _) = pick(&s, ordered("fjord", "tab-a", 2)).await;
    assert_eq!(code, 409, "a pick repeating the last sequence number is not newer");

    let s = s.restart().await;
    let (code, _) = pick(&s, ordered("fjord", "tab-a", 1)).await;
    assert_eq!(code, 409, "the order survives a restart");
    assert_eq!(s.get("/api/board/themes").await["pick"], both("linen"));
}

#[tokio::test]
async fn pick_order_is_kept_per_page_and_an_unordered_pick_always_lands() {
    let s = start(H::new()).await;
    assert_eq!(pick(&s, ordered("linen", "tab-a", 5)).await.0, 200);
    let (code, r) = pick(&s, ordered("harbor", "tab-b", 1)).await;
    assert_eq!(code, 200, "another page's lower number is not stale: {r}");
    let (code, r) = pick(&s, ordered("fjord", "tab-a", 4)).await;
    assert_eq!(code, 409, "a page's late pick stays stale after another page picks: {r}");
    assert_eq!(r["pick"], both("harbor"));
    let (code, r) = pick(&s, json!({"version": 1, "theme": "graphite"})).await;
    assert_eq!(code, 200, "{r}");
    let (code, r) = pick(&s, ordered("fjord", "tab-a", 6)).await;
    assert_eq!(code, 200, "{r}");
    assert_eq!(s.get("/api/board/themes").await["pick"], both("fjord"));

    for bad in
        [json!({"page": "", "seq": 1}), json!({"page": "a b", "seq": 1}), json!({"page": "x".repeat(65), "seq": 1})]
    {
        let (code, r) = pick(&s, json!({"version": 1, "theme": "linen", "order": bad})).await;
        assert_eq!(code, 400, "{r}");
    }
    let (code, _) = pick(&s, json!({"version": 1, "theme": "linen", "order": {"page": "tab-a"}})).await;
    assert_eq!(code, 400);
}

#[tokio::test]
async fn pick_order_holds_for_a_day_after_a_pages_last_pick_however_many_pages_pick() {
    let s = start(H::new()).await;
    assert_eq!(pick(&s, ordered("linen", "tab-a", 2)).await.0, 200);
    for n in 0..100 {
        assert_eq!(pick(&s, ordered("linen", &format!("tab-{n}"), 1)).await.0, 200);
    }
    let day = PICK_ORDER_KEEP_MINUTES as i64;
    s.h.clock.advance_minutes(day - 1);
    assert_eq!(pick(&s, ordered("fjord", "tab-a", 1)).await.0, 409, "a page's order outlasts other pages' picks");
    s.h.clock.advance_minutes(1);
    let (code, r) = pick(&s, ordered("fjord", "tab-a", 1)).await;
    assert_eq!(code, 200, "a day after its last pick a page's order is let go: {r}");
}

#[tokio::test]
async fn a_pick_with_versions_applies_only_the_previewed_theme() {
    let s = start(H::new()).await;
    let csrf = s.csrf();
    let (_, saved) = theme(&s, Method::PUT, "harbor-night", Some(harbor_night()), Some(&csrf)).await;
    let seen = saved["theme"]["version"].as_str().unwrap().to_string();

    let (code, r) = pick(&s, json!({"version": 1, "theme": "harbor-night", "versions": {"linen": "x"}})).await;
    assert_eq!(code, 400, "{r}");

    let mut edited = harbor_night();
    edited["colors"] = json!({"surface": "#141c25"});
    let (code, _) = theme(&s, Method::PUT, "harbor-night", Some(edited), Some(&csrf)).await;
    assert_eq!(code, 200);
    let (code, r) = pick(&s, json!({"version": 1, "theme": "harbor-night", "versions": {"harbor-night": seen}})).await;
    assert_eq!(code, 412, "{r}");
    assert!(r["error"].as_str().unwrap().contains("changed since it was previewed"), "{r}");
    assert_eq!(s.get("/api/board/themes").await["pick"], Value::Null);

    let (code, _) = theme(&s, Method::DELETE, "harbor-night", None, Some(&csrf)).await;
    assert_eq!(code, 200);
    let freed = propose(&s, "mcp:agent", json!({"theme": harbor_night()})).await;
    assert_eq!(freed["theme"]["id"], "harbor-night", "a draft takes the freed id");
    let (code, r) = pick(&s, json!({"version": 1, "dark": "harbor-night", "versions": {"harbor-night": seen}})).await;
    assert_eq!(code, 412, "a stale preview never picks the draft that took its id: {r}");

    let fresh = freed["theme"]["version"].as_str().unwrap();
    let (code, r) = pick(&s, json!({"version": 1, "dark": "harbor-night", "versions": {"harbor-night": fresh}})).await;
    assert_eq!(code, 200, "{r}");
    assert_eq!(r["active"]["dark"], "harbor-night");
    let v = s.get("/api/board/themes").await;
    assert_eq!(v["pick"], json!({"light": null, "dark": "harbor-night"}));
    assert_eq!(v["themes"][0]["version"], fresh, "the stored pick keeps no versions and the draft keeps its own");
    let (code, r) = pick(&s, json!({"version": 1, "light": "harbor-night", "versions": {"harbor-night": fresh}})).await;
    assert_eq!(code, 200, "an applied draft still matches the version it was previewed at: {r}");
    assert_eq!(r["previousVersions"], json!({"harbor-night": fresh}), "Undo can name what it puts back");
    let (_, r) = pick(&s, json!({"version": 1, "theme": "linen"})).await;
    assert_eq!(r["previousVersions"], json!({"harbor-night": fresh}));
    let (_, r) = pick(&s, json!({"version": 1, "theme": "fjord"})).await;
    assert!(r.get("previousVersions").is_none(), "built-ins carry no versions: {r}");
}

#[tokio::test]
async fn discarding_a_draft_deletes_it_only_while_it_is_still_a_draft() {
    let s = start(H::new()).await;
    let csrf = s.csrf();
    let draft = propose(&s, "mcp:agent", json!({"theme": harbor_night()})).await;
    let version = draft["theme"]["version"].as_str().unwrap().to_string();
    let discard = |s: &Srv, query: &str, csrf: String, version: String| {
        let req = s
            .http
            .delete(format!("{}/api/board/themes/harbor-night?{query}", s.base))
            .header("Origin", &s.base)
            .header("X-Inspan-CSRF", csrf)
            .header("If-Match", format!("\"{version}\""));
        async move {
            let r = req.send().await.unwrap();
            (r.status().as_u16(), r.json::<Value>().await.unwrap_or(Value::Null))
        }
    };
    let (code, _) = pick(&s, json!({"version": 1, "theme": "harbor-night"})).await;
    assert_eq!(code, 200);
    let (code, _) = pick(&s, json!({"version": 1, "theme": "linen"})).await;
    assert_eq!(code, 200);
    for query in ["draft", "draft=", "draft=true"] {
        let (code, r) = discard(&s, query, csrf.clone(), version.clone()).await;
        assert_eq!(code, 412, "?{query}: another browser applied the draft, so it is the user's theme now: {r}");
        assert!(r["error"].as_str().unwrap().contains("no longer a draft"), "{r}");
    }
    for query in ["draft=no", "drafts", "draft&draft", "draft&x=1", "&", "draft&"] {
        let (code, r) = discard(&s, query, csrf.clone(), version.clone()).await;
        assert_eq!(code, 400, "?{query} is refused, not read as a plain delete: {r}");
    }
    assert_eq!(ids(&s.get("/api/board/themes").await["themes"]), ["harbor-night"]);

    let again = propose(&s, "mcp:agent", json!({"theme": harbor_night()})).await;
    let id = again["theme"]["id"].as_str().unwrap();
    let v = again["theme"]["version"].as_str().unwrap();
    let r = s
        .http
        .delete(format!("{}/api/board/themes/{id}?draft", s.base))
        .header("Origin", &s.base)
        .header("X-Inspan-CSRF", &csrf)
        .header("If-Match", format!("\"{v}\""))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status().as_u16(), 200);
    assert_eq!(ids(&s.get("/api/board/themes").await["themes"]), ["harbor-night"]);
}

#[tokio::test]
async fn describing_a_change_launches_an_ask_with_the_theme_brief() {
    let s = start(H::new()).await;
    let csrf = s.csrf();
    let path = "/api/board/theme/describe";
    let body = json!({"request": "Harbor, but warmer", "basedOn": "harbor", "theme": harbor_night()});
    let (code, r) = call(&s, Method::POST, path, Some(body.clone()), None).await;
    assert_eq!(code, 403, "{r}");

    let (code, r) = call(&s, Method::POST, path, Some(body), Some(&csrf)).await;
    assert_eq!(code, 200, "{r}");
    assert_eq!((&r["question"], &r["status"]), (&json!("Theme: Harbor, but warmer"), &json!("running")));
    assert_eq!(r["since"], T0, "the draft cutoff is taken before the launch: {r}");
    assert!(r["id"].as_str().unwrap().starts_with('q'), "{r}");
    let launched = s.h.fake.launched();
    assert_eq!(launched.len(), 1);
    assert!(r["thread"].as_str().is_some_and(|t| !t.is_empty()), "{r}");
    let msg = launched[0]["message"].as_str().unwrap();
    assert!(msg.contains("\n\nHarbor, but warmer\n\n"), "{msg}");
    assert!(msg.contains("It starts from the theme \"harbor\""), "{msg}");
    assert!(msg.contains("\"canvas\": \"#0e141b\""), "{msg}");
    assert!(msg.contains("wf.theme.read()"), "{msg}");
    assert!(msg.contains("wf.theme.propose({ theme: <the file>, basedOn: \"harbor\" })"), "{msg}");
    assert!(msg.contains("Do not pick, save or delete a theme"), "{msg}");
    assert!(!msg.contains("wf.dispatch"), "{msg}");

    let plain = json!({"request": "More contrast", "basedOn": null, "theme": harbor_night()});
    let (code, _) = call(&s, Method::POST, path, Some(plain), Some(&csrf)).await;
    assert_eq!(code, 200);
    let msg = s.h.fake.launched()[1]["message"].as_str().unwrap().to_string();
    assert!(msg.contains("It starts from the board's default colors"), "{msg}");
    assert!(msg.contains("wf.theme.propose({ theme: <the file> })"), "{msg}");

    for (bad, want) in [
        (json!({"request": "x", "basedOn": "nope", "theme": harbor_night()}), 404),
        (json!({"request": "x", "basedOn": null, "theme": {"version": 1}}), 400),
        (json!({"request": "  ", "basedOn": null, "theme": harbor_night()}), 400),
        (json!({"request": "x", "theme": harbor_night(), "extra": 1}), 400),
    ] {
        let (code, r) = call(&s, Method::POST, path, Some(bad.clone()), Some(&csrf)).await;
        assert_eq!(code, want, "{bad}: {r}");
    }
    assert_eq!(s.h.fake.launched().len(), 2);
}

#[tokio::test]
async fn a_theme_request_whose_launch_reply_was_lost_stays_open_and_is_resent() {
    let s = start(H::new()).await;
    s.h.fake.fault(Rule::on("t3_thread_launch").call(1).fail_after_effect(Failure::down("the reply was lost")));
    let body = json!({"request": "warmer", "basedOn": null, "theme": harbor_night()});
    let (code, r) = call(&s, Method::POST, "/api/board/theme/describe", Some(body), Some(&s.csrf())).await;
    assert_eq!(code, 200, "{r}");
    let stored = s.h.app.store.ask_launches().unwrap();
    assert_eq!(stored.len(), 1, "{stored:?}");
    assert_eq!(
        (&r["pending"], &r["request"], &r["since"]),
        (&json!(true), &json!(stored[0].client_request_id), &json!(T0))
    );
    assert_eq!(r["question"], "Theme: warmer");
    assert!(!r["note"].as_str().unwrap().contains("the reply was lost"), "the note carries no T3 diagnostic: {r}");
    let request = stored[0].client_request_id.clone();

    s.h.app.wf.resume_launches().await.unwrap();
    let launched = s.h.fake.launched();
    assert_eq!(launched.len(), 1, "the resend reuses the stored id: {launched:?}");
    assert!(s.h.app.store.ask_launches().unwrap().is_empty());
    let asks = s.h.app.wf.asks().unwrap();
    let ask = asks.iter().find(|a| a["request"] == json!(request));
    assert!(ask.is_some_and(|a| a["question"] == "Theme: warmer"), "the resent ask names its launch request: {asks:?}");
}

async fn state_until(r: &mut reqwest::Response, buf: &mut Vec<u8>, done: impl Fn(&Value) -> bool) -> Value {
    loop {
        let st = crate::board::next_state(r, buf).await;
        if done(&st) {
            return st;
        }
    }
}

fn agent_said(s: &Srv, thread: &str, turns: &[(&str, &str)]) {
    let mut items = Vec::new();
    for (n, (asked, said)) in turns.iter().enumerate() {
        let at = 3 * n as u64;
        items.push(json!({"type": "user_message", "position": at, "text": asked}));
        items.push(json!({"type": "assistant_message", "position": at + 1, "text": "Reading the theme rules."}));
        items.push(json!({"type": "assistant_message", "position": at + 2, "text": said}));
    }
    s.h.fake.set_items(thread, items);
    s.h.fake.update(thread, json!({"status": "completed"}));
}

#[tokio::test]
async fn a_theme_session_takes_a_follow_up_in_the_same_thread_and_pushes_each_revision() {
    let s = start(H::new()).await;
    let csrf = s.csrf();
    let mut events = s.http.get(format!("{}/api/events", s.base)).send().await.unwrap();
    let mut buf = Vec::new();
    assert_eq!(crate::board::next_state(&mut events, &mut buf).await["themeSessions"], json!([]));

    let body = json!({"request": "Harbor, but warmer", "basedOn": "harbor", "theme": harbor_night()});
    let (code, started) = call(&s, Method::POST, "/api/board/theme/sessions", Some(body), Some(&csrf)).await;
    assert_eq!(code, 201, "{started}");
    let id = started["id"].as_str().unwrap().to_string();
    let thread = started["thread"].as_str().unwrap().to_string();
    assert_eq!((&started["status"], &started["basedOn"]), (&json!("running"), &json!("harbor")), "{started}");
    assert_eq!(started["turns"][0]["text"], "Harbor, but warmer");
    let launched = s.h.fake.launched();
    assert_eq!(launched.len(), 1);
    let brief = launched[0]["message"].as_str().unwrap();
    assert!(brief.contains("The user may send more changes to this thread"), "{brief}");
    assert!(brief.contains("wf.theme.propose({ theme: <the file>, basedOn: \"harbor\" })"), "{brief}");

    let mut warmer = harbor_night();
    warmer["name"] = json!("Harbor Warm");
    let first = propose(&s, &thread, json!({"theme": warmer, "basedOn": "harbor"})).await;
    assert_eq!(first["status"], "proposed", "{first}");
    let draft = first["theme"]["id"].as_str().unwrap().to_string();
    agent_said(&s, &thread, &[(brief, "Proposed Harbor Warm.")]);
    assert!(!s.h.app.wf.check_theme_sessions(None).await.unwrap());
    let st = state_until(&mut events, &mut buf, |st| st["themeSessions"][0]["turns"][0]["status"] == "answered").await;
    let pushed = &st["themeSessions"][0];
    assert_eq!(pushed["turns"][0]["reply"], "Proposed Harbor Warm.", "{pushed}");
    assert_eq!(pushed["revisions"], json!([{"n": 1, "turn": 1, "theme": draft, "name": "Harbor Warm", "at": T0}]));

    s.h.app.wf.check_asks(None).await.unwrap();
    assert!(
        s.h.fake.organized().iter().all(|o| o["threadId"] != json!(thread)),
        "a session's thread stays open for the next turn: {:?}",
        s.h.fake.organized()
    );

    let turns = format!("/api/board/theme/sessions/{id}/turns");
    let (code, r) = call(&s, Method::POST, &turns, Some(json!({"request": "more contrast on muted text"})), None).await;
    assert_eq!(code, 403, "{r}");
    let (code, sent) =
        call(&s, Method::POST, &turns, Some(json!({"request": "more contrast on muted text"})), Some(&csrf)).await;
    assert_eq!(code, 200, "{sent}");
    assert_eq!(sent["status"], "running", "{sent}");
    assert_eq!(sent["turns"][1]["text"], "more contrast on muted text");
    assert_eq!(s.h.fake.launched().len(), 1, "a follow-up launches no new thread");
    let to_thread: Vec<Value> = s.h.fake.sent().into_iter().filter(|m| m["threadId"] == json!(thread)).collect();
    assert_eq!(to_thread.len(), 1, "{to_thread:?}");
    let follow = to_thread[0]["message"].as_str().unwrap().to_string();
    assert!(follow.contains("\n\nmore contrast on muted text\n\n"), "{follow}");
    assert!(follow.contains("Start from the latest theme file you proposed"), "{follow}");
    assert!(follow.contains("basedOn: \"harbor\""), "{follow}");

    assert!(s.h.app.wf.check_theme_sessions(None).await.unwrap(), "the old reply does not answer the new turn");
    let (code, r) = call(&s, Method::POST, &turns, Some(json!({"request": "again"})), Some(&csrf)).await;
    assert_eq!(code, 409, "one turn at a time: {r}");

    let mut contrast = harbor_night();
    contrast["name"] = json!("Harbor Warm Contrast");
    let second = propose(&s, &thread, json!({"theme": contrast, "basedOn": "harbor"})).await;
    assert_eq!(second["theme"]["id"], json!(draft), "the session's draft is revised in place: {second}");
    let library = s.get("/api/board/themes").await;
    assert_eq!(ids(&library["themes"]), [draft.as_str()]);
    assert_eq!(library["themes"][0]["name"], "Harbor Warm Contrast");
    agent_said(&s, &thread, &[(brief, "Proposed Harbor Warm."), (&follow, "Proposed Harbor Warm Contrast.")]);
    assert!(!s.h.app.wf.check_theme_sessions(None).await.unwrap());
    let st = state_until(&mut events, &mut buf, |st| st["themeSessions"][0]["turns"][1]["status"] == "answered").await;
    let pushed = &st["themeSessions"][0];
    assert_eq!(pushed["turns"][1]["reply"], "Proposed Harbor Warm Contrast.", "{pushed}");
    let revs = pushed["revisions"].as_array().unwrap();
    assert_eq!(
        revs.iter().map(|r| (&r["n"], &r["turn"])).collect::<Vec<_>>(),
        [(&json!(1), &json!(1)), (&json!(2), &json!(2))]
    );
    assert!(revs.iter().all(|r| r.get("file").is_none()), "the stream carries no theme files: {pushed}");

    let path = format!("/api/board/theme/sessions/{id}");
    let (code, full) = call(&s, Method::GET, &path, None, None).await;
    assert_eq!(code, 200, "{full}");
    assert_eq!(full["revisions"][0]["file"]["name"], "Harbor Warm");
    assert_eq!(full["revisions"][1]["file"]["name"], "Harbor Warm Contrast");

    let (code, back) =
        call(&s, Method::POST, &turns, Some(json!({"request": "go back", "revision": 1})), Some(&csrf)).await;
    assert_eq!(code, 200, "{back}");
    let last = s.h.fake.sent().last().unwrap()["message"].as_str().unwrap().to_string();
    assert!(last.contains("Start from draft revision 1, \"Harbor Warm\""), "{last}");
    assert!(last.contains("\"name\": \"Harbor Warm\""), "{last}");

    let (code, gone) = call(&s, Method::DELETE, &path, None, Some(&csrf)).await;
    assert_eq!((code, &gone), (200, &json!({"deleted": id})));
    assert!(s.h.fake.organized().contains(&json!({"threadId": thread, "action": "archive"})));
    assert_eq!(call(&s, Method::GET, &path, None, None).await.0, 404);
    assert_eq!(ids(&s.get("/api/board/themes").await["themes"]), [draft.as_str()], "ending a session keeps its draft");
}

#[tokio::test]
async fn theme_session_turns_refuse_unknown_sessions_revisions_and_bad_bodies() {
    let s = start(H::new()).await;
    let csrf = s.csrf();
    let (code, r) = call(
        &s,
        Method::POST,
        "/api/board/theme/sessions/ts000000000000/turns",
        Some(json!({"request": "x"})),
        Some(&csrf),
    )
    .await;
    assert_eq!(code, 404, "{r}");
    assert_eq!(call(&s, Method::GET, "/api/board/theme/sessions/nope", None, None).await.0, 404);

    let body = json!({"request": "warmer", "basedOn": null, "theme": harbor_night()});
    let (_, started) = call(&s, Method::POST, "/api/board/theme/sessions", Some(body), Some(&csrf)).await;
    let id = started["id"].as_str().unwrap();
    let thread = started["thread"].as_str().unwrap();
    agent_said(&s, thread, &[("brief", "No draft: the request was unclear.")]);
    assert!(!s.h.app.wf.check_theme_sessions(None).await.unwrap());
    let turns = format!("/api/board/theme/sessions/{id}/turns");
    for (bad, want) in [
        (json!({"request": "  "}), 400),
        (json!({"request": "x", "revision": 3}), 400),
        (json!({"request": "x", "extra": 1}), 400),
    ] {
        let (code, r) = call(&s, Method::POST, &turns, Some(bad.clone()), Some(&csrf)).await;
        assert_eq!(code, want, "{bad}: {r}");
    }
    assert!(s.h.fake.sent().is_empty(), "{:?}", s.h.fake.sent());
    let (code, r) = call(&s, Method::GET, &format!("/api/board/theme/sessions/{id}"), None, None).await;
    assert_eq!((code, &r["turns"][0]["reply"]), (200, &json!("No draft: the request was unclear.")));
    assert_eq!(r["status"], "answered");
}

#[tokio::test]
async fn a_one_shot_description_still_launches_its_own_thread_with_no_session() {
    let s = start(H::new()).await;
    let body = json!({"request": "warmer", "basedOn": null, "theme": harbor_night()});
    let (code, r) = call(&s, Method::POST, "/api/board/theme/describe", Some(body), Some(&s.csrf())).await;
    assert_eq!(code, 200, "{r}");
    let brief = s.h.fake.launched()[0]["message"].as_str().unwrap().to_string();
    assert!(!brief.contains("more changes to this thread"), "{brief}");
    assert_eq!(s.get("/api/state").await["themeSessions"], json!([]));
    let thread = r["thread"].as_str().unwrap();
    let drafted = propose(&s, thread, json!({"theme": harbor_night()})).await;
    assert_eq!(drafted["theme"]["proposal"]["thread"], json!(thread));
    assert_eq!(s.get("/api/state").await["themeSessions"], json!([]));
}

#[tokio::test]
async fn a_theme_session_whose_launch_reply_was_lost_binds_its_thread_on_the_resend() {
    let s = start(H::new()).await;
    s.h.fake.fault(Rule::on("t3_thread_launch").call(1).fail_after_effect(Failure::down("the reply was lost")));
    let body = json!({"request": "warmer", "basedOn": null, "theme": harbor_night()});
    let (code, r) = call(&s, Method::POST, "/api/board/theme/sessions", Some(body), Some(&s.csrf())).await;
    assert_eq!(code, 201, "{r}");
    assert_eq!((&r["status"], &r["thread"]), (&json!("pending"), &Value::Null), "{r}");
    let id = r["id"].as_str().unwrap().to_string();
    let turns = format!("/api/board/theme/sessions/{id}/turns");
    let (code, busy) = call(&s, Method::POST, &turns, Some(json!({"request": "x"})), Some(&s.csrf())).await;
    assert_eq!(code, 409, "{busy}");

    s.h.app.wf.resume_launches().await.unwrap();
    let session = &s.get("/api/state").await["themeSessions"][0];
    assert_eq!((&session["id"], &session["status"]), (&json!(id), &json!("running")), "{session}");
    assert_eq!(session["thread"], "launch:1", "{session}");
}

async fn start_session(s: &Srv, request: &str, based_on: Value) -> (u16, Value) {
    let body = json!({"request": request, "basedOn": based_on, "theme": harbor_night()});
    call(s, Method::POST, "/api/board/theme/sessions", Some(body), Some(&s.csrf())).await
}

#[tokio::test]
async fn a_failed_start_keeps_every_session_and_a_confirmed_one_drops_the_oldest_idle_one() {
    let s = start(H::new()).await;
    let mut ids = Vec::new();
    for n in 0..8 {
        let (code, r) = start_session(&s, &format!("change {n}"), Value::Null).await;
        assert_eq!(code, 201, "{r}");
        agent_said(&s, r["thread"].as_str().unwrap(), &[("brief", "Done.")]);
        ids.push(r["id"].as_str().unwrap().to_string());
        s.h.clock.advance_minutes(1);
    }
    assert!(!s.h.app.wf.check_theme_sessions(None).await.unwrap());
    s.h.fake.fault(Rule::on("t3_thread_launch").call(1).fail(Failure::refused("t3_thread_launch: launch refused")));
    let (code, r) = start_session(&s, "a ninth", Value::Null).await;
    assert_ne!(code, 201, "{r}");
    let kept: Vec<Value> = s.get("/api/state").await["themeSessions"].as_array().unwrap().clone();
    assert_eq!(kept.len(), 8, "a failed start drops no session: {kept:?}");
    assert!(s.h.fake.organized().is_empty(), "{:?}", s.h.fake.organized());

    s.h.fake.fault(Rule::on("t3_thread_launch").call(1).fail_after_effect(Failure::down("the reply was lost")));
    let (code, r) = start_session(&s, "a ninth", Value::Null).await;
    assert_eq!((code, &r["status"]), (201, &json!("pending")), "{r}");
    assert_eq!(
        s.get("/api/state").await["themeSessions"].as_array().unwrap().len(),
        9,
        "a pending launch evicts nobody"
    );
    assert!(s.h.fake.organized().is_empty(), "{:?}", s.h.fake.organized());
    s.h.app.wf.resume_launches().await.unwrap();
    s.h.app.wf.check_theme_sessions(None).await.unwrap();
    let now: Vec<String> = s.get("/api/state").await["themeSessions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(now.len(), 8);
    assert!(!now.contains(&ids[0]) && now.contains(&ids[1]), "the oldest idle session goes: {now:?}");
    assert_eq!(s.h.fake.organized(), vec![json!({"threadId": "launch:1", "action": "archive"})]);
}

#[tokio::test]
async fn a_draft_proposed_before_the_launch_is_confirmed_becomes_revision_one() {
    let s = start(H::new()).await;
    s.h.fake.fault(Rule::on("t3_thread_launch").call(1).fail_after_effect(Failure::down("the reply was lost")));
    let (code, r) = start_session(&s, "warmer", Value::Null).await;
    assert_eq!((code, &r["status"]), (201, &json!("pending")), "{r}");
    let early = propose(&s, "launch:1", json!({"theme": harbor_night()})).await;
    assert_eq!(early["status"], "proposed", "{early}");
    let (code, picked) = pick(&s, json!({"version": 1, "theme": early["theme"]["id"]})).await;
    assert_eq!(code, 200, "{picked}");
    s.h.app.wf.resume_launches().await.unwrap();
    let session = &s.get("/api/state").await["themeSessions"][0];
    assert_eq!(
        session["revisions"],
        json!([{"n": 1, "turn": 1, "theme": early["theme"]["id"], "name": "Harbor Night", "at": T0}])
    );
}

#[tokio::test]
async fn a_session_whose_launch_t3_never_confirms_fails_after_the_ask_timeout() {
    let s = start(H::new()).await;
    s.h.fake.fault(Rule::on("t3_thread_launch").fail(Failure::down("T3 is down")));
    let (code, r) = start_session(&s, "warmer", Value::Null).await;
    assert_eq!((code, &r["status"]), (201, &json!("pending")), "{r}");
    assert!(s.h.app.wf.check_theme_sessions(None).await.unwrap(), "a young pending session waits");
    s.h.clock.advance_minutes(60);
    assert!(!s.h.app.wf.check_theme_sessions(None).await.unwrap());
    assert_eq!(s.get("/api/state").await["themeSessions"][0]["status"], "failed");
    s.h.fake.clear_faults();
    s.h.app.wf.resume_launches().await.unwrap();
    let late = &s.get("/api/state").await["themeSessions"][0];
    assert_eq!(
        (&late["status"], &late["thread"]),
        (&json!("running"), &json!("launch:1")),
        "a late launch revives it: {late}"
    );
    s.h.app.wf.check_theme_sessions(None).await.unwrap();
    let after = &s.get("/api/state").await["themeSessions"][0];
    assert_eq!(after["status"], "running", "its clock starts again at the late launch: {after}");
}

#[tokio::test]
async fn a_launch_t3_confirms_after_the_deadline_gets_its_own_timeout() {
    let s = start(H::new()).await;
    s.h.fake.fault(Rule::on("t3_thread_launch").call(1).fail_after_effect(Failure::down("the reply was lost")));
    let (_, r) = start_session(&s, "warmer", Value::Null).await;
    assert_eq!(r["status"], "pending", "{r}");
    s.h.clock.advance_minutes(60);
    s.h.app.wf.resume_launches().await.unwrap();
    assert!(s.h.app.wf.check_theme_sessions(None).await.unwrap());
    let st = &s.get("/api/state").await["themeSessions"][0];
    assert_eq!((&st["status"], &st["thread"]), (&json!("running"), &json!("launch:1")), "{st}");
}

#[tokio::test]
async fn a_launch_t3_never_confirms_is_dropped_before_any_idle_session_and_never_resent() {
    let s = start(H::new()).await;
    let mut ids = Vec::new();
    for n in 0..8 {
        let (_, r) = start_session(&s, &format!("change {n}"), Value::Null).await;
        agent_said(&s, r["thread"].as_str().unwrap(), &[("brief", "Done.")]);
        ids.push(r["id"].as_str().unwrap().to_string());
    }
    assert!(!s.h.app.wf.check_theme_sessions(None).await.unwrap());
    s.h.fake.fault(Rule::on("t3_thread_launch").fail(Failure::down("T3 is down")));
    let (code, r) = start_session(&s, "a ninth", Value::Null).await;
    assert_eq!((code, &r["status"]), (201, &json!("pending")), "{r}");
    s.h.clock.advance_minutes(60);
    s.h.app.wf.check_theme_sessions(None).await.unwrap();
    let mut kept: Vec<String> = s.get("/api/state").await["themeSessions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["id"].as_str().unwrap().to_string())
        .collect();
    kept.sort();
    ids.sort();
    assert_eq!(kept, ids, "the failed launch goes, every idle session stays");
    assert!(s.h.fake.organized().is_empty(), "{:?}", s.h.fake.organized());
    s.h.fake.clear_faults();
    s.h.app.wf.resume_launches().await.unwrap();
    assert_eq!(s.h.fake.launched().len(), 8, "{:?}", s.h.fake.launched());
}

#[tokio::test]
async fn ending_a_session_t3_has_not_confirmed_cancels_its_launch() {
    let s = start(H::new()).await;
    s.h.fake.fault(Rule::on("t3_thread_launch").fail(Failure::down("T3 is down")));
    let (_, r) = start_session(&s, "warmer", Value::Null).await;
    let path = format!("/api/board/theme/sessions/{}", r["id"].as_str().unwrap());
    let (code, gone) = call(&s, Method::DELETE, &path, None, Some(&s.csrf())).await;
    assert_eq!(code, 200, "{gone}");
    s.h.fake.clear_faults();
    s.h.app.wf.resume_launches().await.unwrap();
    s.h.app.wf.resume_launches().await.unwrap();
    assert_eq!(s.h.fake.calls().iter().filter(|c| *c == "t3_thread_launch_status").count(), 1);
    assert!(s.h.fake.launched().is_empty(), "{:?}", s.h.fake.launched());
    assert!(s.h.fake.organized().is_empty());
}

async fn delete_after_lost_theme_reply(s: &Srv) -> String {
    s.h.fake.fault(Rule::on("t3_thread_launch").call(1).fail_after_effect(Failure::down("lost reply")));
    let (code, session) = start_session(s, "warmer", Value::Null).await;
    assert_eq!((code, &session["status"]), (201, &json!("pending")));
    let path = format!("/api/board/theme/sessions/{}", session["id"].as_str().unwrap());
    let (code, gone) = call(s, Method::DELETE, &path, None, Some(&s.csrf())).await;
    assert_eq!(code, 200, "{gone}");
    assert!(s.h.app.store.ask_launches().unwrap().is_empty());
    s.h.fake.launched()[0]["clientRequestId"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn a_deleted_theme_launch_survives_restart_until_its_thread_is_archived() {
    let s = start(H::new()).await;
    let request = delete_after_lost_theme_reply(&s).await;
    let s = s.restart().await;
    s.h.fake.set_launch_in_flight(&request);
    s.h.app.wf.resume_launches().await.unwrap();
    assert!(s.h.fake.organized().is_empty());
    s.h.fake.clear_launch_status(&request);
    s.h.fake.fault(Rule::on("t3_thread_organize").call(1).fail(Failure::refused("busy")));
    s.h.app.wf.resume_launches().await.unwrap();
    assert!(s.h.app.store.board_themes_all().unwrap().iter().any(|r| r.kind == "archive" && r.id == "launch:1"));
    let s = s.restart().await;
    s.h.app.wf.resume_launches().await.unwrap();
    s.h.app.wf.resume_launches().await.unwrap();
    assert_eq!(s.h.fake.organized(), vec![json!({"threadId": "launch:1", "action": "archive"})]);
    assert_eq!(s.h.fake.calls().iter().filter(|c| *c == "t3_thread_launch").count(), 1);
    assert_eq!(s.h.fake.calls().iter().filter(|c| *c == "t3_thread_launch_status").count(), 2);
    let state = s.get("/api/state").await;
    assert_eq!(state["themeSessions"], json!([]));
    assert_eq!(state["asks"], json!([]));
}

fn set_expected_theme_thread(s: &Srv, request: &str) {
    let db = rusqlite::Connection::open(s.h.app.store.path()).unwrap();
    assert_eq!(
        db.execute("UPDATE theme_launches SET expected_thread = 'launch:1' WHERE request = ?1", [request]).unwrap(),
        1
    );
}

#[tokio::test]
async fn a_malformed_theme_acknowledgement_keeps_the_request_for_cleanup() {
    let s = start(H::new()).await;
    s.h.fake.set_launch_without_thread(true);
    let (code, session) = start_session(&s, "warmer", Value::Null).await;
    assert_eq!((code, &session["status"]), (201, &json!("pending")));
    let request = &s.h.app.store.ask_launches().unwrap()[0].client_request_id;
    s.h.fake.put(inspan::fake::thread("created", "running", T0));
    s.h.fake.set_launch_status(request, json!({"status":"found", "threadId":"created"}));
    let path = format!("/api/board/theme/sessions/{}", session["id"].as_str().unwrap());
    assert_eq!(call(&s, Method::DELETE, &path, None, Some(&s.csrf())).await.0, 200);
    let s = s.restart().await;
    s.h.app.wf.resume_launches().await.unwrap();
    assert_eq!(s.h.fake.organized(), vec![json!({"threadId":"created", "action":"archive"})]);
    assert_eq!(s.h.fake.calls().iter().filter(|c| *c == "t3_thread_launch").count(), 1);
}

#[tokio::test]
async fn a_refused_resend_keeps_the_first_theme_dispatch_for_delete() {
    let s = start(H::new()).await;
    s.h.fake.fault(Rule::on("t3_thread_launch").call(1).fail_after_effect(Failure::down("lost reply")));
    let (_, session) = start_session(&s, "warmer", Value::Null).await;
    s.h.fake.fault(Rule::on("t3_thread_launch").fail(Failure::refused("provider disabled")));
    s.h.app.wf.resume_launches().await.unwrap();
    assert!(s.h.app.store.ask_launches().unwrap().is_empty());
    assert!(s.h.fake.organized().is_empty());
    let s = s.restart().await;
    let path = format!("/api/board/theme/sessions/{}", session["id"].as_str().unwrap());
    assert_eq!(call(&s, Method::DELETE, &path, None, Some(&s.csrf())).await.0, 200);
    s.h.app.wf.resume_launches().await.unwrap();
    assert_eq!(s.h.fake.organized(), vec![json!({"threadId": "launch:1", "action": "archive"})]);
    assert_eq!(s.h.fake.calls().iter().filter(|c| *c == "t3_thread_launch").count(), 2);
}

#[tokio::test]
async fn an_inconclusive_status_still_checks_the_saved_theme_thread() {
    for status in [json!({"status":"not_found"}), json!({"unexpected":true})] {
        let s = start(H::new()).await;
        let request = delete_after_lost_theme_reply(&s).await;
        set_expected_theme_thread(&s, &request);
        s.h.fake.set_launch_status(&request, status);
        s.h.app.wf.resume_launches().await.unwrap();
        assert_eq!(s.h.fake.organized(), vec![json!({"threadId": "launch:1", "action": "archive"})]);
        assert_eq!(s.h.fake.calls().iter().filter(|c| *c == "t3_thread_launch").count(), 1);
    }
}

#[tokio::test]
async fn a_missing_read_tool_cannot_clear_an_unconfirmed_archive() {
    let s = start(H::new()).await;
    delete_after_lost_theme_reply(&s).await;
    s.h.fake.fault(Rule::on("t3_thread_organize").call(1).fail(Failure::down("not sent")));
    s.h.app.wf.resume_launches().await.unwrap();
    s.h.clock.advance_minutes(2);
    s.h.fake.fault(Rule::on("t3_thread_read").call(1).fail(Failure::refused("t3_thread_read: tool not found")));
    s.h.app.wf.resume_launches().await.unwrap();
    assert!(s.h.fake.organized().is_empty());
    let s = s.restart().await;
    s.h.clock.advance_minutes(2);
    s.h.app.wf.resume_launches().await.unwrap();
    assert_eq!(s.h.fake.organized(), vec![json!({"threadId":"launch:1", "action":"archive"})]);
}

#[tokio::test]
async fn an_archive_retry_stops_when_the_target_thread_is_gone() {
    let s = start(H::new()).await;
    delete_after_lost_theme_reply(&s).await;
    s.h.fake.fault(Rule::on("t3_thread_organize").call(1).fail(Failure::down("not sent")));
    s.h.app.wf.resume_launches().await.unwrap();
    s.h.fake.remove("launch:1");
    s.h.clock.advance_minutes(2);
    s.h.app.wf.resume_launches().await.unwrap();
    assert!(s.h.app.store.board_themes_all().unwrap().iter().all(|r| r.kind != "archive"));
    assert_eq!(s.h.fake.calls().iter().filter(|c| *c == "t3_thread_organize").count(), 1);
}

#[tokio::test]
async fn an_expired_archive_claim_cannot_send_after_a_peer_finishes() {
    let s = start(H::new()).await;
    delete_after_lost_theme_reply(&s).await;
    s.h.fake.fault(Rule::on("t3_thread_organize").call(1).fail(Failure::down("unconfirmed")));
    s.h.app.wf.resume_launches().await.unwrap();
    s.h.clock.advance_minutes(2);
    let gate = Gate::new();
    s.h.fake.fault(Rule::on("t3_thread_read").target("launch:1").call(1).gate_after_effect(&gate));
    let (checked, ()) = tokio::join!(s.h.app.wf.resume_launches(), async {
        gate.arrived().await;
        s.h.clock.advance_minutes(2);
        s.h.peer().wf.resume_launches().await.unwrap();
        assert_eq!(s.h.fake.organized().len(), 1);
        s.h.fake.update("launch:1", json!({"archived": false}));
        gate.release();
    });
    checked.unwrap();
    assert_eq!(s.h.fake.organized().len(), 1);
    assert_eq!(s.h.fake.thread("launch:1").unwrap()["archived"], false);
}

#[tokio::test]
async fn a_legacy_theme_launch_can_bind_without_status_in_its_original_session() {
    let s = start(H::new()).await;
    s.h.fake.fault(Rule::on("t3_thread_launch").call(1).fail_after_effect(Failure::down("lost reply")));
    let (_, session) = start_session(&s, "warmer", Value::Null).await;
    assert_eq!(session["status"], "pending");
    let db = rusqlite::Connection::open(s.h.app.store.path()).unwrap();
    assert_eq!(db.execute("DELETE FROM theme_launches", []).unwrap(), 1);
    s.h.fake.set_launch_status_unsupported(true);
    let s = s.restart().await;
    s.h.app.wf.resume_launches().await.unwrap();
    assert_eq!(s.get("/api/state").await["themeSessions"][0]["thread"], "launch:1");
    assert_eq!(s.h.fake.calls().iter().filter(|c| *c == "t3_thread_launch").count(), 1);
}

#[tokio::test]
async fn a_stalled_legacy_opening_read_cannot_block_archive_retries() {
    let s = start(H::new()).await;
    s.h.fake.fault(Rule::on("t3_thread_launch").call(1).fail_after_effect(Failure::down("lost reply")));
    let (_, session) = start_session(&s, "warmer", Value::Null).await;
    assert_eq!(session["status"], "pending");
    let db = rusqlite::Connection::open(s.h.app.store.path()).unwrap();
    assert_eq!(db.execute("DELETE FROM theme_launches", []).unwrap(), 1);
    s.h.fake.set_launch_status_unsupported(true);
    s.h.app
        .store
        .board_theme_batch(T0, |_| {
            Ok::<_, anyhow::Error>(vec![("archive".into(), "other".into(), Some(json!({"token":"retry"}).to_string()))])
        })
        .unwrap()
        .unwrap();
    let gate = Gate::new();
    s.h.fake.fault(Rule::on("t3_thread_read").target("launch:1").gate(&gate));
    tokio::time::pause();
    let (checked, ()) = tokio::time::timeout(std::time::Duration::from_secs(25), async {
        tokio::join!(s.h.app.wf.resume_launches(), async {
            gate.arrived().await;
            tokio::time::advance(std::time::Duration::from_secs(11)).await;
        })
    })
    .await
    .expect("watcher did not reach and time out the opening read");
    checked.unwrap();
    assert_eq!(s.h.fake.organized(), vec![json!({"threadId":"other","action":"archive"})]);
    assert_eq!(s.h.app.store.ask_launches().unwrap().len(), 1);
}

#[tokio::test]
async fn a_deleted_theme_launch_without_status_uses_the_exact_id_even_before_the_first_message() {
    let s = start(H::new()).await;
    let request = delete_after_lost_theme_reply(&s).await;
    set_expected_theme_thread(&s, &request);
    s.h.fake.set_launch_status_unsupported(true);
    s.h.fake.put(inspan::fake::thread("copy", "running", T0));
    s.h.fake.set_items(
        "copy",
        vec![json!({
            "position": 0, "type": "user_message", "visibility": "local",
            "sourceThreadId": "copy", "text": s.h.fake.launched()[0]["message"], "textTruncated": false
        })],
    );
    s.h.fake.set_items("launch:1", vec![]);
    s.h.fake.fault(Rule::on("t3_thread_read").target("launch:1").call(1).fail(Failure::down("unavailable")));
    s.h.app.wf.resume_launches().await.unwrap();
    assert!(s.h.fake.organized().is_empty());
    let s = s.restart().await;
    s.h.clock.advance_minutes(6);
    s.h.app.wf.resume_launches().await.unwrap();
    assert_eq!(s.h.fake.organized(), vec![json!({"threadId": "launch:1", "action": "archive"})]);
    assert_eq!(s.h.fake.calls().iter().filter(|c| *c == "t3_thread_launch").count(), 1);
}

#[tokio::test]
async fn a_replacement_namespace_cannot_confirm_a_miss_or_archive_an_unrelated_thread() {
    let s = start(H::new()).await;
    let request = delete_after_lost_theme_reply(&s).await;
    s.h.fake.renew_session();
    s.h.app.wf.resume_launches().await.unwrap();
    assert!(s.h.fake.organized().is_empty());
    s.h.fake.set_launch_status(&request, json!({"status": "found", "threadId": "unrelated"}));
    s.h.clock.advance_minutes(6);
    s.h.app.wf.resume_launches().await.unwrap();
    assert!(s.h.fake.organized().is_empty());
    set_expected_theme_thread(&s, &request);
    s.h.clock.advance_minutes(6);
    s.h.app.wf.resume_launches().await.unwrap();
    assert_eq!(s.h.fake.organized(), vec![json!({"threadId": "launch:1", "action": "archive"})]);
    assert_eq!(s.h.fake.calls().iter().filter(|c| *c == "t3_thread_launch").count(), 1);
}

#[tokio::test]
async fn a_pending_theme_launch_is_recovered_without_resending_in_a_new_namespace() {
    let s = start(H::new()).await;
    s.h.fake.fault(Rule::on("t3_thread_launch").fail_after_effect(Failure::down("lost reply")));
    let (_, r) = start_session(&s, "warmer", Value::Null).await;
    assert_eq!(r["status"], "pending");
    set_expected_theme_thread(&s, s.h.fake.launched()[0]["clientRequestId"].as_str().unwrap());
    s.h.fake.renew_session();
    s.h.app.wf.resume_launches().await.unwrap();
    assert_eq!(s.get("/api/state").await["themeSessions"][0]["thread"], "launch:1");
    assert_eq!(s.h.fake.calls().iter().filter(|c| *c == "t3_thread_launch").count(), 1);
}

#[tokio::test]
async fn a_live_theme_launch_waits_for_its_opening_after_a_session_change() {
    let s = start(H::new()).await;
    s.h.fake.fault(Rule::on("t3_thread_launch").fail_after_effect(Failure::down("lost reply")));
    let (_, session) = start_session(&s, "warmer", Value::Null).await;
    set_expected_theme_thread(&s, s.h.fake.launched()[0]["clientRequestId"].as_str().unwrap());
    s.h.fake.renew_session();
    s.h.fake.set_items("launch:1", vec![]);
    s.h.app.wf.resume_launches().await.unwrap();
    assert_eq!(s.get("/api/state").await["themeSessions"][0]["status"], "pending");
    assert_eq!(s.h.app.store.ask_launches().unwrap().len(), 1);
    let path = format!("/api/board/theme/sessions/{}", session["id"].as_str().unwrap());
    assert_eq!(call(&s, Method::DELETE, &path, None, Some(&s.csrf())).await.0, 200);
    s.h.app.wf.resume_launches().await.unwrap();
    assert_eq!(s.h.fake.organized(), vec![json!({"threadId":"launch:1", "action":"archive"})]);
    assert_eq!(s.h.fake.calls().iter().filter(|c| *c == "t3_thread_launch").count(), 1);
}

#[tokio::test(start_paused = true)]
async fn stalled_cancelled_launches_share_the_lookup_budget_and_rotate() {
    let h = H::new();
    let db = rusqlite::Connection::open(h.app.store.path()).unwrap();
    for n in 1..=5 {
        let id = format!("thread-{n}");
        db.execute(
            "INSERT INTO theme_launches (request, expected_thread, sends, cancelled) VALUES (?1, ?1, 1, 1)",
            [&id],
        )
        .unwrap();
    }
    h.fake.fault(Rule::on("t3_thread_launch_status").gate(&Gate::new()));
    h.fake.fault(Rule::on("t3_thread_read").gate(&Gate::new()));
    tokio::time::timeout(std::time::Duration::from_secs(22), h.app.wf.resume_launches())
        .await
        .expect("stalled lookups ran serially")
        .unwrap();
    for tool in ["t3_thread_launch_status", "t3_thread_read"] {
        assert_eq!(h.fake.calls().iter().filter(|c| *c == tool).count(), 4);
    }
    h.fake.clear_faults();
    h.fake.put(inspan::fake::thread("thread-5", "running", T0));
    h.app.wf.resume_launches().await.unwrap();
    assert_eq!(h.fake.organized(), vec![json!({"threadId":"thread-5", "action":"archive"})]);
}

#[tokio::test]
async fn a_miss_after_a_transport_failure_does_not_discard_a_delayed_launch() {
    let s = start(H::new()).await;
    let request = delete_after_lost_theme_reply(&s).await;
    s.h.fake.set_launch_not_found(&request);
    s.h.app.wf.resume_launches().await.unwrap();
    assert!(s.h.fake.organized().is_empty());
    let s = s.restart().await;
    s.h.fake.clear_launch_status(&request);
    s.h.clock.advance_minutes(6);
    s.h.app.wf.resume_launches().await.unwrap();
    assert_eq!(s.h.fake.organized(), vec![json!({"threadId": "launch:1", "action": "archive"})]);
    assert_eq!(s.h.fake.calls().iter().filter(|c| *c == "t3_thread_launch").count(), 1);
}

#[tokio::test]
async fn peer_watchers_share_an_archive_claim_and_check_for_a_lost_archive_reply() {
    let s = start(H::new()).await;
    delete_after_lost_theme_reply(&s).await;
    let gate = Gate::new();
    s.h.fake.fault(Rule::on("t3_thread_organize").call(1).gate(&gate));
    s.h.fake.fault(Rule::on("t3_thread_organize").call(1).fail_after_effect(Failure::down("lost reply")));
    let (checked, ()) = tokio::join!(s.h.app.wf.resume_launches(), async {
        gate.arrived().await;
        s.h.clock.advance_minutes(2);
        s.h.peer().wf.resume_launches().await.unwrap();
        assert!(s.h.fake.organized().is_empty());
        gate.release();
    });
    checked.unwrap();
    let s = s.restart().await;
    s.h.clock.advance_minutes(2);
    s.h.app.wf.resume_launches().await.unwrap();
    assert_eq!(s.h.fake.calls().iter().filter(|c| *c == "t3_thread_organize").count(), 1);
    assert!(s.h.app.store.board_themes_all().unwrap().iter().all(|r| r.kind != "archive"));
}

#[tokio::test]
async fn a_legacy_reservation_loaded_before_delete_cannot_launch_again() {
    let s = start(H::new()).await;
    s.h.fake.fault(Rule::on("t3_thread_launch").call(1).fail(Failure::down("not received")));
    let (_, r) = start_session(&s, "warmer", Value::Null).await;
    let db = rusqlite::Connection::open(s.h.app.store.path()).unwrap();
    assert_eq!(db.execute("DELETE FROM theme_launches", []).unwrap(), 1);
    let gate = Gate::new();
    s.h.fake.fault(Rule::on("t3_thread_launch_status").call(1).gate(&gate));
    let path = format!("/api/board/theme/sessions/{}", r["id"].as_str().unwrap());
    let (checked, ()) = tokio::join!(s.h.app.wf.resume_launches(), async {
        gate.arrived().await;
        assert_eq!(call(&s, Method::DELETE, &path, None, Some(&s.csrf())).await.0, 200);
        gate.release();
    });
    checked.unwrap();
    assert!(s.h.fake.launched().is_empty());
    assert_eq!(s.h.fake.calls().iter().filter(|c| *c == "t3_thread_launch").count(), 1);
}

#[tokio::test]
async fn a_legacy_theme_launch_checks_the_opening_before_archiving_a_status_match() {
    let s = start(H::new()).await;
    s.h.fake.fault(Rule::on("t3_thread_launch").fail_after_effect(Failure::down("lost reply")));
    let (_, r) = start_session(&s, "warmer", Value::Null).await;
    let mut launch = s.h.app.store.ask_launches().unwrap().remove(0);
    let request = &launch.client_request_id;
    let db = rusqlite::Connection::open(s.h.app.store.path()).unwrap();
    db.execute("DELETE FROM theme_launches WHERE request = ?1", [request]).unwrap();
    launch.request["message"] = json!("legacy theme brief");
    s.h.app.store.ask_launch_put(&launch).unwrap();
    let path = format!("/api/board/theme/sessions/{}", r["id"].as_str().unwrap());
    assert_eq!(call(&s, Method::DELETE, &path, None, Some(&s.csrf())).await.0, 200);
    s.h.app.wf.resume_launches().await.unwrap();
    s.h.app.wf.resume_launches().await.unwrap();
    assert!(s.h.fake.organized().is_empty());
    assert_eq!(s.h.fake.calls().iter().filter(|c| *c == "t3_thread_launch_status").count(), 1);
    s.h.fake.set_items(
        "launch:1",
        vec![json!({
            "position": 0, "type": "user_message", "visibility": "local",
            "sourceThreadId": "launch:1", "text": "legacy theme brief", "textTruncated": false
        })],
    );
    s.h.clock.advance_minutes(6);
    s.h.app.wf.resume_launches().await.unwrap();
    assert_eq!(s.h.fake.organized(), vec![json!({"threadId": "launch:1", "action": "archive"})]);
}

#[tokio::test]
async fn a_stale_status_cannot_archive_a_thread_reopened_after_a_peer_finished() {
    let s = start(H::new()).await;
    delete_after_lost_theme_reply(&s).await;
    let gate = Gate::new();
    s.h.fake.fault(Rule::on("t3_thread_launch_status").call(1).gate_after_effect(&gate));
    let (checked, ()) = tokio::join!(s.h.app.wf.resume_launches(), async {
        gate.arrived().await;
        s.h.peer().wf.resume_launches().await.unwrap();
        s.h.fake.update("launch:1", json!({"archived": false}));
        gate.release();
    });
    checked.unwrap();
    assert_eq!(s.h.fake.organized().len(), 1);
    assert_eq!(s.h.fake.thread("launch:1").unwrap()["archived"], false);
}

#[tokio::test]
async fn a_lost_reply_after_delete_rechecks_a_peer_watchers_early_miss() {
    let s = start(H::new()).await;
    let gate = Gate::new();
    s.h.fake.fault(Rule::on("t3_thread_launch").call(1).gate(&gate));
    s.h.fake.fault(Rule::on("t3_thread_launch").call(1).fail_after_effect(Failure::down("lost reply")));
    let after = Gate::new();
    s.h.fake.fault(Rule::on("t3_thread_launch").call(1).gate_after_effect(&after));
    let ((code, _), ()) = tokio::join!(start_session(&s, "warmer", Value::Null), async {
        gate.arrived().await;
        let session = &s.get("/api/state").await["themeSessions"][0];
        let path = format!("/api/board/theme/sessions/{}", session["id"].as_str().unwrap());
        let (code, gone) = call(&s, Method::DELETE, &path, None, Some(&s.csrf())).await;
        assert_eq!(code, 200, "{gone}");
        s.h.app.wf.resume_launches().await.unwrap();
        assert!(!s.h.fake.calls().iter().any(|c| c == "t3_thread_launch_status"));
        s.h.peer().wf.resume_launches().await.unwrap();
        gate.release();
        after.arrived().await;
        s.h.clock.advance_minutes(6);
        s.h.peer().wf.resume_launches().await.unwrap();
        assert_eq!(s.h.fake.organized().len(), 1, "the dispatcher has not returned to repair the early miss");
        after.release();
    });
    assert_eq!(code, 404);
    s.h.app.wf.resume_launches().await.unwrap();
    assert_eq!(s.h.fake.organized(), vec![json!({"threadId": "launch:1", "action": "archive"})]);
    assert_eq!(s.h.fake.calls().iter().filter(|c| *c == "t3_thread_launch").count(), 1);
}

#[tokio::test]
async fn a_pruned_theme_launch_archives_the_thread_whose_reply_was_lost() {
    let s = start(H::new()).await;
    s.h.fake.fault(Rule::on("t3_thread_launch").call(1).fail_after_effect(Failure::down("lost reply")));
    let (_, r) = start_session(&s, "warmer", Value::Null).await;
    assert_eq!(r["status"], "pending");
    s.h.clock.advance_minutes(60);
    s.h.app.wf.check_theme_sessions(None).await.unwrap();
    for n in 0..8 {
        let (code, session) = start_session(&s, &format!("change {n}"), Value::Null).await;
        assert_eq!(code, 201, "{session}");
    }
    s.h.app.wf.resume_launches().await.unwrap();
    assert_eq!(s.h.fake.organized(), vec![json!({"threadId": "launch:1", "action": "archive"})]);
    assert_eq!(s.h.fake.calls().iter().filter(|c| *c == "t3_thread_launch").count(), 9);
}

#[tokio::test]
async fn deleting_a_session_during_model_resolution_cancels_its_launch() {
    let s = start(H::new()).await;
    let seen = s.h.fake.calls().iter().filter(|op| *op == "orchestrator_capabilities").count();
    let gate = Gate::new();
    s.h.fake.fault(Rule::on("orchestrator_capabilities").call(seen + 1).gate(&gate));

    let http = s.http.clone();
    let base = s.base.clone();
    let csrf = s.csrf();
    let body = json!({"request": "warmer", "basedOn": null, "theme": harbor_night()});
    let start_req = tokio::spawn(async move {
        let r = http
            .post(format!("{base}/api/board/theme/sessions"))
            .header("Origin", &base)
            .header("X-Inspan-CSRF", &csrf)
            .json(&body)
            .send()
            .await
            .unwrap();
        (r.status().as_u16(), r.json::<Value>().await.unwrap_or(Value::Null))
    });

    gate.arrived().await;
    let st = s.get("/api/state").await;
    let sessions = st["themeSessions"].as_array().unwrap();
    assert_eq!(sessions.len(), 1, "{st}");
    let id = sessions[0]["id"].as_str().unwrap().to_string();
    assert_eq!((&sessions[0]["status"], &sessions[0]["thread"]), (&json!("pending"), &Value::Null), "{sessions:?}");

    let (code, gone) =
        call(&s, Method::DELETE, &format!("/api/board/theme/sessions/{id}"), None, Some(&s.csrf())).await;
    assert_eq!(code, 200, "{gone}");
    assert_eq!(gone["deleted"], json!(id));

    gate.release();
    let (start_code, start_body) = start_req.await.unwrap();
    assert_eq!(start_code, 404, "{start_body}");
    assert!(s.h.fake.launched().is_empty(), "{:?}", s.h.fake.launched());
    assert!(s.h.app.store.ask_launches().unwrap().is_empty(), "{:?}", s.h.app.store.ask_launches().unwrap());

    s.h.app.wf.resume_launches().await.unwrap();
    assert!(s.h.fake.launched().is_empty(), "{:?}", s.h.fake.launched());
    let after = s.get("/api/state").await;
    assert_eq!(after["themeSessions"], json!([]));
    assert_eq!(after["asks"], json!([]));
    assert_eq!(after["cards"], json!([]));
}

#[tokio::test]
async fn deleting_a_pooled_session_during_model_resolution_refunds_its_pick() {
    let c = json!({
        "pools": {"opus": {
            "driver": "claudeAgent",
            "model": "claude-opus-5-5",
            "effort": "high",
            "members": [
                {"instanceId": "claude-a", "weight": 1},
                {"instanceId": "claude-b", "weight": 1}
            ]
        }},
        "board": {"askPool": "opus"},
    });
    let s = start(H::build(Vec::new(), Config::from_value(c).unwrap())).await;
    s.h.fake.set_providers(vec![
        inspan::fake::provider("claude-a", "claudeAgent", &["claude-opus-5-5"]),
        inspan::fake::provider("claude-b", "claudeAgent", &["claude-opus-5-5"]),
    ]);
    let seen = s.h.fake.calls().iter().filter(|op| *op == "orchestrator_capabilities").count();
    let gate = Gate::new();
    s.h.fake.fault(Rule::on("orchestrator_capabilities").call(seen + 1).gate(&gate));

    let http = s.http.clone();
    let base = s.base.clone();
    let csrf = s.csrf();
    let body = json!({"request": "warmer", "basedOn": null, "theme": harbor_night()});
    let start_req = tokio::spawn(async move {
        let r = http
            .post(format!("{base}/api/board/theme/sessions"))
            .header("Origin", &base)
            .header("X-Inspan-CSRF", &csrf)
            .json(&body)
            .send()
            .await
            .unwrap();
        (r.status().as_u16(), r.json::<Value>().await.unwrap_or(Value::Null))
    });

    gate.arrived().await;
    let id = s.get("/api/state").await["themeSessions"][0]["id"].as_str().unwrap().to_string();
    let (code, gone) =
        call(&s, Method::DELETE, &format!("/api/board/theme/sessions/{id}"), None, Some(&s.csrf())).await;
    assert_eq!(code, 200, "{gone}");

    gate.release();
    let (start_code, start_body) = start_req.await.unwrap();
    assert_eq!(start_code, 404, "{start_body}");
    assert!(s.h.fake.launched().is_empty(), "{:?}", s.h.fake.launched());
    assert!(s.h.app.store.ask_launches().unwrap().is_empty(), "{:?}", s.h.app.store.ask_launches().unwrap());
    assert!(s.h.app.store.picks("opus", 100).unwrap().is_empty(), "{:?}", s.h.app.store.picks("opus", 100).unwrap());
    let nonzero: Vec<_> = s.h.app.store.pool_credits("opus").unwrap().into_iter().filter(|(_, c)| *c != 0).collect();
    assert!(nonzero.is_empty(), "pool pick debit must be refunded: {nonzero:?}");

    s.h.app.wf.resume_launches().await.unwrap();
    assert!(s.h.fake.launched().is_empty(), "{:?}", s.h.fake.launched());
}

#[tokio::test]
async fn deleting_a_session_while_t3_is_launching_archives_the_thread_and_skips_ask() {
    let s = start(H::new()).await;
    let gate = Gate::new();
    s.h.fake.fault(Rule::on("t3_thread_launch").call(1).gate(&gate));

    let http = s.http.clone();
    let base = s.base.clone();
    let csrf = s.csrf();
    let body = json!({"request": "warmer", "basedOn": null, "theme": harbor_night()});
    let start_req = tokio::spawn(async move {
        let r = http
            .post(format!("{base}/api/board/theme/sessions"))
            .header("Origin", &base)
            .header("X-Inspan-CSRF", &csrf)
            .json(&body)
            .send()
            .await
            .unwrap();
        (r.status().as_u16(), r.json::<Value>().await.unwrap_or(Value::Null))
    });

    gate.arrived().await;
    let id = s.get("/api/state").await["themeSessions"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(s.h.app.store.ask_launches().unwrap().len(), 1);
    let (code, gone) =
        call(&s, Method::DELETE, &format!("/api/board/theme/sessions/{id}"), None, Some(&s.csrf())).await;
    assert_eq!(code, 200, "{gone}");
    assert!(s.h.app.store.ask_launches().unwrap().is_empty());

    gate.release();
    let (start_code, start_body) = start_req.await.unwrap();
    assert_eq!(start_code, 404, "{start_body}");
    assert_eq!(s.h.fake.organized(), vec![json!({"threadId": "launch:1", "action": "archive"})]);
    let after = s.get("/api/state").await;
    assert_eq!(after["themeSessions"], json!([]));
    assert_eq!(after["asks"], json!([]));
    assert_eq!(after["cards"], json!([]));

    s.h.app.wf.resume_launches().await.unwrap();
    assert_eq!(s.h.fake.launched().len(), 1, "{:?}", s.h.fake.launched());
}

#[tokio::test]
async fn a_refused_archive_after_cancelling_an_in_flight_launch_is_retried() {
    let s = start(H::new()).await;
    let gate = Gate::new();
    let archive_gate = Gate::new();
    s.h.fake.fault(Rule::on("t3_thread_launch").call(1).gate(&gate));
    s.h.fake.fault(Rule::on("t3_thread_organize").call(1).gate(&archive_gate));
    s.h.fake.fault(Rule::on("t3_thread_organize").call(1).fail(Failure::refused("t3_thread_organize: busy")));

    let http = s.http.clone();
    let base = s.base.clone();
    let csrf = s.csrf();
    let body = json!({"request": "warmer", "basedOn": null, "theme": harbor_night()});
    let start_req = tokio::spawn(async move {
        let r = http
            .post(format!("{base}/api/board/theme/sessions"))
            .header("Origin", &base)
            .header("X-Inspan-CSRF", &csrf)
            .json(&body)
            .send()
            .await
            .unwrap();
        (r.status().as_u16(), r.json::<Value>().await.unwrap_or(Value::Null))
    });

    gate.arrived().await;
    let id = s.get("/api/state").await["themeSessions"][0]["id"].as_str().unwrap().to_string();
    let (code, gone) =
        call(&s, Method::DELETE, &format!("/api/board/theme/sessions/{id}"), None, Some(&s.csrf())).await;
    assert_eq!(code, 200, "{gone}");

    gate.release();
    archive_gate.arrived().await;
    assert!(
        s.h.app.store.board_themes_all().unwrap().iter().any(|r| r.kind == "archive" && r.id == "launch:1"),
        "pending archive row must be persisted before calling T3 organize"
    );

    s.h.peer().wf.resume_launches().await.unwrap();
    assert_eq!(s.h.fake.calls().iter().filter(|c| *c == "t3_thread_organize").count(), 1);
    archive_gate.release();
    let (start_code, start_body) = start_req.await.unwrap();
    assert_eq!(start_code, 404, "{start_body}");
    assert!(s.h.fake.organized().is_empty(), "first archive failed: {:?}", s.h.fake.organized());
    assert_eq!(s.get("/api/board/themes").await["discarded"], json!([]));

    s.h.app.wf.resume_launches().await.unwrap();
    assert_eq!(s.h.fake.organized(), vec![json!({"threadId": "launch:1", "action": "archive"})]);
    assert!(
        s.h.app.store.board_themes_all().unwrap().iter().all(|r| r.kind != "archive"),
        "pending archive row must be cleared once archive succeeds"
    );
    s.h.app.wf.resume_launches().await.unwrap();
    assert_eq!(s.h.fake.organized().len(), 1, "cleared after retry succeeds");
}

#[tokio::test]
async fn failing_archive_retries_rotate_so_later_threads_are_not_starved() {
    let s = start(H::new()).await;
    // Seed launch:5 with a future updated_at so a backward wall-clock step puts failed retries
    // at an earlier updated_at; sequence-based ordering must still rotate past them.
    s.h.app
        .store
        .board_theme_batch("2026-12-16T00:00:00Z", |_| {
            Ok::<_, anyhow::Error>(vec![(
                "archive".into(),
                "launch:5".into(),
                Some(r#"{"seq":5,"token":"t5"}"#.into()),
            )])
        })
        .unwrap()
        .unwrap();
    s.h.app
        .store
        .board_theme_batch(T0, |_| {
            Ok::<_, anyhow::Error>(
                (1..=4)
                    .map(|n| {
                        ("archive".into(), format!("launch:{n}"), Some(format!(r#"{{"seq":{n},"token":"t{n}"}}"#)))
                    })
                    .collect(),
            )
        })
        .unwrap()
        .unwrap();
    for n in 1..=4 {
        let target = format!("launch:{n}");
        s.h.fake.fault(Rule::on("t3_thread_organize").target(&target).fail(Failure::refused("busy")));
    }

    s.h.app.wf.resume_launches().await.unwrap();
    assert!(s.h.fake.organized().is_empty(), "first pass hits the 4 failing rows: {:?}", s.h.fake.organized());

    s.h.app.wf.resume_launches().await.unwrap();
    assert_eq!(
        s.h.fake.organized(),
        vec![json!({"threadId": "launch:5", "action": "archive"})],
        "second pass must rotate past failing rows even when updated_at is earlier"
    );
    assert!(s.h.app.store.board_themes_all().unwrap().iter().all(|r| r.id != "launch:5"));
}

#[tokio::test]
async fn a_failed_archive_retry_does_not_recreate_a_cleared_archive_row() {
    let s = start(H::new()).await;
    s.h.app
        .store
        .board_theme_batch(T0, |_| {
            Ok::<_, anyhow::Error>(vec![(
                "archive".into(),
                "launch:1".into(),
                Some(r#"{"seq":1,"token":"tok1"}"#.into()),
            )])
        })
        .unwrap()
        .unwrap();

    let retry_gate = Gate::new();
    s.h.fake.fault(Rule::on("t3_thread_organize").call(1).gate(&retry_gate));
    s.h.fake.fault(Rule::on("t3_thread_organize").call(1).fail(Failure::refused("busy")));

    let wf = s.h.app.wf.clone();
    let retry_task = tokio::spawn(async move {
        wf.resume_launches().await.unwrap();
    });

    retry_gate.arrived().await;
    // Simulate another caller succeeding and clearing the archive row while the retry RPC is in flight.
    s.h.app
        .store
        .board_theme_batch(T0, |_| Ok::<_, anyhow::Error>(vec![("archive".into(), "launch:1".into(), None)]))
        .unwrap()
        .unwrap();

    retry_gate.release();
    retry_task.await.unwrap();

    assert!(
        s.h.app.store.board_themes_all().unwrap().iter().all(|r| r.kind != "archive"),
        "failed retry must not recreate a cleared archive row"
    );
}

#[tokio::test]
async fn a_peer_watcher_recording_a_theme_launch_does_not_archive_the_live_thread() {
    let s = start(H::new()).await;
    let gate = Gate::new();
    s.h.fake.fault(Rule::on("t3_thread_launch").call(1).gate(&gate));

    let http = s.http.clone();
    let base = s.base.clone();
    let csrf = s.csrf();
    let body = json!({"request": "warmer", "basedOn": null, "theme": harbor_night()});
    let start_req = tokio::spawn(async move {
        let r = http
            .post(format!("{base}/api/board/theme/sessions"))
            .header("Origin", &base)
            .header("X-Inspan-CSRF", &csrf)
            .json(&body)
            .send()
            .await
            .unwrap();
        (r.status().as_u16(), r.json::<Value>().await.unwrap_or(Value::Null))
    });

    gate.arrived().await;
    let launches = s.h.app.store.ask_launches().unwrap();
    assert_eq!(launches.len(), 1, "{launches:?}");
    let request_id = launches[0].client_request_id.clone();
    let recorded = json!({
        "question": "Theme: warmer",
        "thread": "launch:1",
        "link": null,
        "status": "running",
        "answer": null,
        "at": T0,
        "answeredAt": null,
        "archived": false,
        "request": request_id,
    });
    assert!(s.h.app.store.ask_launch_finish(&request_id, "launch:1", &recorded, None).unwrap().is_some());

    gate.release();
    let (start_code, start_body) = start_req.await.unwrap();
    assert_eq!(start_code, 201, "{start_body}");
    assert_eq!((&start_body["status"], &start_body["thread"]), (&json!("running"), &json!("launch:1")), "{start_body}");
    assert!(s.h.fake.organized().is_empty(), "{:?}", s.h.fake.organized());
    let after = s.get("/api/state").await;
    assert_eq!(after["themeSessions"][0]["thread"], json!("launch:1"), "{after}");
}

#[tokio::test]
async fn deleting_an_unbound_session_whose_ask_was_already_recorded_archives_its_thread() {
    let s = start(H::new()).await;
    s.h.fake.fault(Rule::on("t3_thread_launch").call(1).fail_after_effect(Failure::down("the reply was lost")));
    let (code, r) = start_session(&s, "warmer", Value::Null).await;
    assert_eq!((code, &r["status"], &r["thread"]), (201, &json!("pending"), &Value::Null), "{r}");
    let id = r["id"].as_str().unwrap().to_string();
    let request_id = s.h.app.store.ask_launches().unwrap()[0].client_request_id.clone();
    let recorded = json!({
        "question": "Theme: warmer",
        "thread": "launch:1",
        "link": null,
        "status": "running",
        "answer": null,
        "at": T0,
        "answeredAt": null,
        "archived": false,
        "request": request_id,
    });
    assert!(s.h.app.store.ask_launch_finish(&request_id, "launch:1", &recorded, None).unwrap().is_some());

    let path = format!("/api/board/theme/sessions/{id}");
    s.h.fake.fault(Rule::on("t3_thread_organize").call(1).fail(Failure::refused("t3_thread_organize: refused")));
    let (code, e) = call(&s, Method::DELETE, &path, None, Some(&s.csrf())).await;
    assert_ne!(code, 200, "{e}");
    assert_eq!(call(&s, Method::GET, &path, None, None).await.0, 200, "the session stays until archive succeeds");

    let (code, gone) = call(&s, Method::DELETE, &path, None, Some(&s.csrf())).await;
    assert_eq!(code, 200, "{gone}");
    assert_eq!(s.h.fake.organized(), vec![json!({"threadId": "launch:1", "action": "archive"})]);
}

#[tokio::test]
async fn a_follow_up_t3_never_confirms_times_out_and_frees_the_session() {
    let s = start(H::new()).await;
    let (_, r) = start_session(&s, "warmer", Value::Null).await;
    let (id, thread) = (r["id"].as_str().unwrap().to_string(), r["thread"].as_str().unwrap().to_string());
    agent_said(&s, &thread, &[("brief", "Done.")]);
    assert!(!s.h.app.wf.check_theme_sessions(None).await.unwrap());
    s.h.fake.fault(Rule::on("t3_thread_send").fail(Failure::down("T3 is down")));
    let turns = format!("/api/board/theme/sessions/{id}/turns");
    let (code, r) = call(&s, Method::POST, &turns, Some(json!({"request": "cooler"})), Some(&s.csrf())).await;
    assert_eq!((code, &r["status"]), (200, &json!("running")), "{r}");
    assert!(s.h.app.wf.check_theme_sessions(None).await.unwrap(), "an unconfirmed send is retried");
    s.h.clock.advance_minutes(60);
    assert!(!s.h.app.wf.check_theme_sessions(None).await.unwrap());
    let session = &s.get("/api/state").await["themeSessions"][0];
    assert_eq!(session["turns"][1]["status"], "timedOut", "{session}");
}

#[tokio::test]
async fn session_replies_are_redacted_and_a_missing_base_drops_out_of_the_next_brief() {
    let s = start(H::new()).await;
    let csrf = s.csrf();
    let (code, saved) = theme(&s, Method::PUT, "harbor-night", Some(harbor_night()), Some(&csrf)).await;
    assert!(code == 200 || code == 201, "{saved}");
    s.h.fake.set_voice(&s.base, &["vtok-secret-1"]);
    let (_, r) = start_session(&s, "warmer", json!("harbor-night")).await;
    let (id, thread) = (r["id"].as_str().unwrap().to_string(), r["thread"].as_str().unwrap().to_string());
    agent_said(&s, &thread, &[("brief", "Proposed it; the key vtok-secret-1 was not needed.")]);
    assert!(!s.h.app.wf.check_theme_sessions(None).await.unwrap());
    let path = format!("/api/board/theme/sessions/{id}");
    let (_, full) = call(&s, Method::GET, &path, None, None).await;
    assert_eq!(full["turns"][0]["reply"], "Proposed it; the key [redacted] was not needed.");
    let st = s.get("/api/state").await;
    assert!(!st.to_string().contains("vtok-secret-1"), "{st}");

    let (code, gone) = theme(&s, Method::DELETE, "harbor-night", None, Some(&csrf)).await;
    assert_eq!(code, 200, "{gone}");
    let (code, r) =
        call(&s, Method::POST, &format!("{path}/turns"), Some(json!({"request": "cooler"})), Some(&csrf)).await;
    assert_eq!(code, 200, "{r}");
    let msg = s.h.fake.sent().last().unwrap()["message"].as_str().unwrap().to_string();
    assert!(msg.contains("wf.theme.propose({ theme: <the file> })"), "{msg}");
    assert!(!msg.contains("basedOn"), "{msg}");
    assert_eq!(s.h.fake.sent().last().unwrap()["mode"], "queue");
}

#[tokio::test]
async fn ending_a_session_whose_thread_cannot_be_archived_keeps_it() {
    let s = start(H::new()).await;
    let (_, r) = start_session(&s, "warmer", Value::Null).await;
    let path = format!("/api/board/theme/sessions/{}", r["id"].as_str().unwrap());
    s.h.fake.fault(Rule::on("t3_thread_organize").call(1).fail(Failure::refused("t3_thread_organize: refused")));
    let (code, e) = call(&s, Method::DELETE, &path, None, Some(&s.csrf())).await;
    assert_ne!(code, 200, "{e}");
    assert_eq!(call(&s, Method::GET, &path, None, None).await.0, 200, "the session stays");
    let (code, gone) = call(&s, Method::DELETE, &path, None, Some(&s.csrf())).await;
    assert_eq!(code, 200, "{gone}");
}

#[tokio::test]
async fn a_follow_up_whose_send_receipt_was_lost_still_takes_its_reply_at_the_deadline() {
    let s = start(H::new()).await;
    let (_, r) = start_session(&s, "warmer", Value::Null).await;
    let (id, thread) = (r["id"].as_str().unwrap().to_string(), r["thread"].as_str().unwrap().to_string());
    agent_said(&s, &thread, &[("brief", "Done.")]);
    assert!(!s.h.app.wf.check_theme_sessions(None).await.unwrap());
    s.h.fake.fault(Rule::on("t3_thread_send").fail_after_effect(Failure::down("the reply was lost")));
    let turns = format!("/api/board/theme/sessions/{id}/turns");
    let (code, r) = call(&s, Method::POST, &turns, Some(json!({"request": "cooler"})), Some(&s.csrf())).await;
    assert_eq!(code, 200, "{r}");
    agent_said(&s, &thread, &[("brief", "Done."), ("cooler", "Proposed a cooler one.")]);
    s.h.clock.advance_minutes(60);
    assert!(!s.h.app.wf.check_theme_sessions(None).await.unwrap());
    let turn = &s.get("/api/state").await["themeSessions"][0]["turns"][1];
    assert_eq!((&turn["status"], &turn["reply"]), (&json!("answered"), &json!("Proposed a cooler one.")), "{turn}");
}

async fn server_with_upstream_secret_file(initial: Option<&str>) -> (Srv, tempfile::TempDir, std::path::PathBuf) {
    use inspan::upstream::UpstreamManager;
    use inspan::upstream::fake::{FakeConnector, FakeUpstream, tool};

    let dir = tempfile::tempdir().unwrap();
    let secret_path = dir.path().join("docs.token");
    if let Some(secret) = initial {
        std::fs::write(&secret_path, format!("{secret}\n")).unwrap();
    }
    let config = Config::from_value(json!({
        "upstreams": [{
            "name": "docs",
            "transport": "http",
            "http": {
                "url": "http://127.0.0.1:9/mcp",
                "headers": {"Authorization": format!("Bearer ${{file:{}}}", secret_path.display())}
            }
        }]
    }))
    .unwrap();
    let conn = FakeConnector::new();
    conn.add(FakeUpstream::new("docs", vec![tool("ping", "", json!({}))]));
    let manager = std::sync::Arc::new(UpstreamManager::with_connector(config.upstreams.clone(), conn));
    (start(H::with_upstreams(config, manager)).await, dir, secret_path)
}

fn ask_by_id<'a>(asks: &'a Value, id: &str) -> &'a Value {
    asks.as_array().unwrap().iter().find(|a| a["id"] == id).unwrap_or_else(|| panic!("no ask {id} in {asks}"))
}

#[tokio::test]
async fn board_snapshot_and_events_redact_upstream_and_t3_credentials_before_warmup() {
    const UP_CRED: &str = "up-cred-snapshot-98765";
    const T3_CRED: &str = "vtok-snapshot-43210";

    // Warm-up is intentionally held (upstreams.tools() is never called) so we verify
    // configured upstream credentials are redacted even on the first snapshot / SSE frame.
    let (s, _secret_dir, _) = server_with_upstream_secret_file(Some(UP_CRED)).await;
    let csrf = s.csrf();
    s.h.fake.set_voice(&s.base, &[T3_CRED]);

    let mut events = s.http.get(format!("{}/api/events", s.base)).send().await.unwrap();
    let mut buf = Vec::new();
    let initial = crate::board::next_state(&mut events, &mut buf).await;
    assert_eq!(initial["asks"], json!([]));

    // 1. Board Ask answer quoting both an upstream credential and a T3 token.
    let (code, ask) = call(&s, Method::POST, "/api/ask", Some(json!({"question": "Status?"})), Some(&csrf)).await;
    assert_eq!(code, 200, "{ask}");
    let ask_id = ask["id"].as_str().unwrap().to_string();
    let ask_thread = ask["thread"].as_str().unwrap().to_string();
    agent_said(&s, &ask_thread, &[("Status?", &format!("Used {UP_CRED} and {T3_CRED}."))]);
    assert!(!s.h.app.wf.check_asks(None).await.unwrap());
    let ev_ask = state_until(&mut events, &mut buf, |st| ask_by_id(&st["asks"], &ask_id)["status"] == "answered").await;
    assert!(!ev_ask.to_string().contains(UP_CRED), "{ev_ask}");
    assert!(!ev_ask.to_string().contains(T3_CRED), "{ev_ask}");
    assert_eq!(ask_by_id(&ev_ask["asks"], &ask_id)["answer"], "Used [redacted] and [redacted].");

    // 2. Theme session turn reply quoting both an upstream credential and a T3 token.
    let (_, session) = start_session(&s, "warmer", Value::Null).await;
    let sid = session["id"].as_str().unwrap().to_string();
    let session_thread = session["thread"].as_str().unwrap().to_string();
    agent_said(&s, &session_thread, &[("brief", &format!("Proposed it with {UP_CRED} and {T3_CRED}."))]);
    assert!(!s.h.app.wf.check_theme_sessions(None).await.unwrap());
    let ev_session =
        state_until(&mut events, &mut buf, |st| st["themeSessions"][0]["turns"][0]["status"] == "answered").await;
    assert!(!ev_session.to_string().contains(UP_CRED), "{ev_session}");
    assert!(!ev_session.to_string().contains(T3_CRED), "{ev_session}");
    assert_eq!(ev_session["themeSessions"][0]["turns"][0]["reply"], "Proposed it with [redacted] and [redacted].");

    // 3. Agent-written card/feed message via wf.send quoting the upstream credential.
    crate::board::join_board(&s.h, TICKET, "widgets#41").await;
    let sent =
        s.h.wf(
            TICKET,
            "send",
            json!({
                "kind": "gate",
                "gate": "review",
                "body": format!("**ACTION NEEDED:** reply \"ok\" after checking {UP_CRED}")
            }),
        )
        .await;
    let handle = sent["handle"].as_str().unwrap().to_string();
    let ev_card = state_until(&mut events, &mut buf, |st| !st["cards"].as_array().unwrap().is_empty()).await;
    assert!(!ev_card.to_string().contains(UP_CRED), "{ev_card}");
    assert!(ev_card["cards"][0]["text"].as_str().unwrap().contains("[redacted]"), "{ev_card}");

    // Verify /api/state, /api/board/theme/sessions/{id}, and /api/msg/{handle} match.
    let st = s.get("/api/state").await;
    assert!(!st.to_string().contains(UP_CRED), "{st}");
    assert!(!st.to_string().contains(T3_CRED), "{st}");
    assert_eq!(ask_by_id(&st["asks"], &ask_id)["answer"], "Used [redacted] and [redacted].");
    assert_eq!(st["themeSessions"][0]["turns"][0]["reply"], "Proposed it with [redacted] and [redacted].");
    assert!(st["cards"][0]["text"].as_str().unwrap().contains("[redacted]"), "{st}");

    let (_, full_session) = call(&s, Method::GET, &format!("/api/board/theme/sessions/{sid}"), None, None).await;
    assert!(!full_session.to_string().contains(UP_CRED), "{full_session}");
    assert!(!full_session.to_string().contains(T3_CRED), "{full_session}");

    let msg = s.get(&format!("/api/msg/{handle}")).await;
    assert!(!msg.to_string().contains(UP_CRED), "{msg}");
    assert!(msg["body"].as_str().unwrap().contains("[redacted]"), "{msg}");
}

#[tokio::test]
async fn board_snapshot_and_events_redact_delayed_credentials_across_truncation_cutoffs() {
    const LATE_CRED: &str = "late-boundary-cred-24680";

    // Start without the secret file on disk so every reply and excerpt lands raw in SQLite.
    let (s, _secret_dir, secret_path) = server_with_upstream_secret_file(None).await;
    let csrf = s.csrf();

    let long_1500 = format!("{}{LATE_CRED}-tail", "a".repeat(1490));
    let (code, ask) = call(&s, Method::POST, "/api/ask", Some(json!({"question": "Late?"})), Some(&csrf)).await;
    assert_eq!(code, 200, "{ask}");
    let ask_id = ask["id"].as_str().unwrap().to_string();
    let ask_thread = ask["thread"].as_str().unwrap().to_string();
    agent_said(&s, &ask_thread, &[("Late?", &long_1500)]);
    assert!(!s.h.app.wf.check_asks(None).await.unwrap());

    let (_, session) = start_session(&s, "cooler", Value::Null).await;
    let session_thread = session["thread"].as_str().unwrap().to_string();
    agent_said(&s, &session_thread, &[("brief", &long_1500)]);
    assert!(!s.h.app.wf.check_theme_sessions(None).await.unwrap());

    // Gate card straddling the 400-char card_text cut and a note straddling the 140/200-char head cuts.
    crate::board::join_board(&s.h, TICKET, "widgets#41").await;
    let long_400 = format!("**ACTION NEEDED:** {}{LATE_CRED}-tail", "b".repeat(390));
    s.h.wf(TICKET, "send", json!({"kind": "gate", "gate": "review", "body": long_400})).await;
    let long_200 = format!("{}{LATE_CRED}-mid{}{LATE_CRED}-end", "c".repeat(130), "d".repeat(45));
    s.h.wf(TICKET, "send", json!({"kind": "note", "body": long_200})).await;

    // Now the secret file appears and upstream warm-up learns the credential after persistence.
    std::fs::write(&secret_path, format!("{LATE_CRED}\n")).unwrap();
    s.h.app.upstreams.tools().await;

    let st = s.get("/api/state").await;
    assert!(!st.to_string().contains("late-boundary"), "{st}");
    assert!(ask_by_id(&st["asks"], &ask_id)["answer"].as_str().unwrap().contains("[redacted]"), "{st}");
    assert!(st["themeSessions"][0]["turns"][0]["reply"].as_str().unwrap().contains("[redacted]"), "{st}");
    assert!(st["cards"][0]["text"].as_str().unwrap().contains("[redacted]"), "{st}");
    assert!(st["feed"].as_array().unwrap().iter().any(|f| f["head"].as_str().unwrap().contains("[redacted]")), "{st}");
    assert!(st["tree"][0]["last"]["head"].as_str().unwrap().contains("[redacted]"), "{st}");

    let mut events = s.http.get(format!("{}/api/events", s.base)).send().await.unwrap();
    let mut buf = Vec::new();
    let frame = crate::board::next_state(&mut events, &mut buf).await;
    assert!(!frame.to_string().contains("late-boundary"), "{frame}");
    assert!(ask_by_id(&frame["asks"], &ask_id)["answer"].as_str().unwrap().contains("[redacted]"), "{frame}");
    assert!(frame["themeSessions"][0]["turns"][0]["reply"].as_str().unwrap().contains("[redacted]"), "{frame}");
    assert!(frame["cards"][0]["text"].as_str().unwrap().contains("[redacted]"), "{frame}");

    // Settled asks must also redact without leaking a prefix.
    let (code, settled) = call(&s, Method::POST, &format!("/api/asks/{ask_id}/settle"), None, Some(&csrf)).await;
    assert_eq!(code, 200, "{settled}");
    let st_after = s.get("/api/state").await;
    assert!(!st_after.to_string().contains("late-boundary"), "{st_after}");
    assert!(ask_by_id(&st_after["settled"]["asks"], &ask_id)["answer"].as_str().unwrap().contains("[redacted]"));
}

#[tokio::test]
async fn board_redaction_preserves_wire_schema_and_parses_structured_replies_first() {
    use inspan::upstream::UpstreamManager;
    use inspan::upstream::fake::{FakeConnector, FakeUpstream, tool};

    let dir = tempfile::tempdir().unwrap();
    let key_path = dir.path().join("key.token");
    let status_path = dir.path().join("status.token");
    let digits_path = dir.path().join("digits.token");
    std::fs::write(&key_path, "cards\n").unwrap();
    std::fs::write(&status_path, "answered\n").unwrap();
    std::fs::write(&digits_path, "1797\n").unwrap();
    let config = Config::from_value(json!({
        "upstreams": [{
            "name": "docs",
            "transport": "http",
            "http": {
                "url": "http://127.0.0.1:9/mcp",
                "headers": {
                    "X-Key": format!("${{file:{}}}", key_path.display()),
                    "X-Status": format!("${{file:{}}}", status_path.display()),
                    "X-Digits": format!("${{file:{}}}", digits_path.display()),
                }
            }
        }]
    }))
    .unwrap();
    let conn = FakeConnector::new();
    conn.add(FakeUpstream::new("docs", vec![tool("ping", "", json!({}))]));
    let manager = std::sync::Arc::new(UpstreamManager::with_connector(config.upstreams.clone(), conn));
    let s = start(H::with_upstreams(config, manager)).await;
    let csrf = s.csrf();

    let (code, ask) = call(&s, Method::POST, "/api/ask", Some(json!({"question": "Check?"})), Some(&csrf)).await;
    assert_eq!(code, 200, "{ask}");
    let ask_id = ask["id"].as_str().unwrap().to_string();
    let ask_thread = ask["thread"].as_str().unwrap().to_string();
    agent_said(&s, &ask_thread, &[("Check?", "Mentions cards, answered, and 1797.")]);
    assert!(!s.h.app.wf.check_asks(None).await.unwrap());

    let st = s.get("/api/state").await;
    // Wire schema keys, numeric fields, and status enums must survive intact.
    assert!(st["cards"].is_array(), "cards key must remain an array: {st}");
    assert!(st["rev"].is_u64(), "rev must remain a number: {st}");
    let row = ask_by_id(&st["asks"], &ask_id);
    assert_eq!(row["status"], "answered", "status enum must stay intact: {row}");
    assert_eq!(row["answer"], "Mentions [redacted], [redacted], and [redacted].");

    // Structured launch resolver still parses JSON whose keys/values overlap a tracked secret,
    // while redacting display text like clarification questions.
    s.h.fake.set_projects(vec![inspan::fake::project("p1", "/tmp/cards")]);
    let (code, launch) =
        call(&s, Method::POST, "/api/launch", Some(json!({"issues": ["open the cards bug"]})), Some(&csrf)).await;
    assert_eq!(code, 200, "{launch}");
    let launch_id = launch["results"][0]["resolve"].as_str().unwrap().to_string();
    let launch_thread = s.h.app.store.asks_open().unwrap().last().unwrap().1["thread"].as_str().unwrap().to_string();
    let structured = json!({
        "lines": [{
            "line": 1,
            "question": "Did you mean cards issue 1797?",
            "options": [{"issue": "acme/widgets#12", "project": "p1"}]
        }]
    })
    .to_string();
    agent_said(&s, &launch_thread, &[("resolve", &structured)]);
    assert!(!s.h.app.wf.check_asks(None).await.unwrap());
    let status = s.get(&format!("/api/launch/{launch_id}")).await;
    let res = &status["results"][0];
    assert_eq!(res["resolution"], "clarify", "structured launch reply must parse: {status}");
    assert_eq!(res["question"], "Did you mean [redacted] issue [redacted]?");
    assert_eq!(res["options"][0]["project"], "p1");
    assert_eq!(res["options"][0]["issue"], "acme/widgets#12");
}

#[tokio::test]
async fn board_redaction_covers_round2_edge_cases() {
    use inspan::upstream::UpstreamManager;
    use inspan::upstream::fake::{FakeConnector, FakeUpstream, tool};

    let dir = tempfile::tempdir().unwrap();
    let multi_ws_path = dir.path().join("ws.token");
    let present_path = dir.path().join("present.token");
    let missing_path = dir.path().join("missing.token");
    let hex_path = dir.path().join("hex.token");
    let prefix_path = dir.path().join("prefix.token");
    std::fs::write(&multi_ws_path, "secret  with\nbreaks-123\n").unwrap();
    std::fs::write(&present_path, "paired-cred-55555\n").unwrap();
    std::fs::write(&hex_path, "0e14\n").unwrap();
    std::fs::write(&prefix_path, "pending\n").unwrap();

    // S2: one header mixes a readable file and a missing file; the readable one must still preload.
    let config = Config::from_value(json!({
        "upstreams": [{
            "name": "docs",
            "transport": "http",
            "http": {
                "url": "http://127.0.0.1:9/mcp",
                "headers": {
                    "X-Pair": format!("${{file:{}}}:${{file:{}}}", present_path.display(), missing_path.display()),
                    "X-Ws": format!("${{file:{}}}", multi_ws_path.display()),
                    "X-Hex": format!("${{file:{}}}", hex_path.display()),
                    "X-Err": format!("${{file:{}}}", prefix_path.display()),
                }
            }
        }]
    }))
    .unwrap();
    let conn = FakeConnector::new();
    conn.add(FakeUpstream::new("docs", vec![tool("ping", "", json!({}))]));
    let manager = std::sync::Arc::new(UpstreamManager::with_connector(config.upstreams.clone(), conn));
    let s = start(H::with_upstreams(config, manager)).await;
    let csrf = s.csrf();

    // S4: theme hex colors stay valid CSS while theme name metadata is redacted.
    let mut themed = harbor_night();
    themed["name"] = json!("Harbor paired-cred-55555");
    let (code, saved) = theme(&s, Method::PUT, "harbor-sec", Some(themed), Some(&csrf)).await;
    assert_eq!(code, 201, "{saved}");
    let listed = s.get("/api/board/themes").await;
    let row = listed["themes"].as_array().unwrap().iter().find(|t| t["id"] == "harbor-sec").unwrap();
    assert_eq!(row["name"], "Harbor [redacted]");
    assert_eq!(row["file"]["canvas"], "#0e141b", "theme hex color must stay valid CSS: {row}");

    // S1 + S2: multi-line / double-space credential in feed & tree.last is redacted before flattening.
    crate::board::join_board(&s.h, TICKET, "ticket paired-cred-55555").await;
    s.h.wf(TICKET, "send", json!({"kind": "note", "body": "Saw secret  with\nbreaks-123 and paired-cred-55555"})).await;

    // S6 + S7: relayed worker card with credential in gate name, answer.by, and option text.
    let opened = s.h.wf(TICKET, "openChild", json!({"role": "worker", "label": "worker#1"})).await;
    assert!(opened.get("brief").is_some(), "{opened}");
    s.h.wf(WORKER, "join", json!({"parent": TICKET, "label": "worker#1", "role": "worker"})).await;
    s.h.wf(
        WORKER,
        "send",
        json!({
            "kind": "gate",
            "gate": "gate-paired-cred-55555",
            "options": ["use paired-cred-55555"],
            "body": "**ACTION NEEDED:** reply \"use paired-cred-55555\""
        }),
    )
    .await;
    let st = s.get("/api/state").await;
    let card_id = st["cards"][0]["id"].as_str().unwrap().to_string();
    let card_token = st["cards"][0]["token"].as_str().unwrap().to_string();
    assert_eq!(st["cards"][0]["worker"]["gate"], "gate-[redacted]");
    assert_eq!(st["cards"][0]["options"], json!(["use [redacted]"]));
    assert!(!st.to_string().contains("paired-cred-55555"), "{st}");
    assert!(!st.to_string().contains("breaks-123"), "{st}");

    // Question + cardReply from ticket populates asked[].answer.by from ticket's label (S6).
    let (code, disc) = call(
        &s,
        Method::POST,
        &format!("/api/cards/{card_id}/discuss"),
        Some(json!({"text": "Why?", "token": card_token})),
        Some(&csrf),
    )
    .await;
    assert_eq!(code, 200, "{disc}");
    let ask_q = s.get("/api/state").await["cards"][0]["asked"][0]["id"].as_str().unwrap().to_string();
    s.h.wf(TICKET, "cardReply", json!({"card": card_id, "ask": ask_q, "body": "Because."})).await;
    let st_asked = s.get("/api/state").await;
    assert_eq!(st_asked["cards"][0]["asked"][0]["answer"]["by"], "ticket [redacted]");
    assert!(!st_asked.to_string().contains("paired-cred-55555"), "{st_asked}");

    // Clicking the redacted option button routes straight to the worker, not the parent ticket (S7).
    let fresh_token = st_asked["cards"][0]["token"].as_str().unwrap().to_string();
    let (code, ans) = call(
        &s,
        Method::POST,
        &format!("/api/cards/{card_id}/answer"),
        Some(json!({"text": "use [redacted]", "token": fresh_token})),
        Some(&csrf),
    )
    .await;
    assert_eq!(code, 200, "{ans}");
    assert_eq!(s.h.fake.sent().last().unwrap()["threadId"], WORKER, "redacted option must route to worker");

    // S3: legacy pre-clipped 1503-char ask answer ending with a secret prefix before "...".
    let legacy = format!("{}paired-cred...", "z".repeat(1489));
    let seq = s
        .h
        .app
        .store
        .ask_insert("mcp:legacy-ask", &json!({"question": "Old?", "status": "answered", "answer": legacy, "at": T0}))
        .unwrap();
    let st_legacy = s.get("/api/state").await;
    let old_row = ask_by_id(&st_legacy["asks"], &format!("q{seq}"));
    assert!(!old_row["answer"].as_str().unwrap().contains("paired-cred"), "{old_row}");
    assert!(old_row["answer"].as_str().unwrap().ends_with("[redacted]..."), "{old_row}");

    // S9: 404 classification uses raw error text before redacting "pending".
    let (code, err) =
        call(&s, Method::POST, "/api/pending/ghost/drop", Some(json!({"launchId": "nope"})), Some(&csrf)).await;
    assert_eq!(code, 404, "stale pending drop must stay 404 even when 'pending' is redacted: {err}");
    assert!(err["error"].as_str().unwrap().contains("[redacted]"), "{err}");
}

#[tokio::test]
async fn board_redaction_covers_round3_edge_cases() {
    use inspan::upstream::UpstreamManager;
    use inspan::upstream::fake::{FakeConnector, FakeUpstream, tool};

    let dir = tempfile::tempdir().unwrap();
    let escaped_path = dir.path().join("escaped.token");
    let merge_path = dir.path().join("merge.token");
    let hold_path = dir.path().join("hold.token");
    let stuck_path = dir.path().join("stuck.token");
    let slug_path = dir.path().join("slug.token");
    let missing_path = dir.path().join("absent.token");
    std::fs::write(&escaped_path, "quote\"secret-99\n").unwrap();
    std::fs::write(&merge_path, "merge\n").unwrap();
    std::fs::write(&hold_path, "hold\n").unwrap();
    std::fs::write(&stuck_path, "stuck\n").unwrap();
    std::fs::write(&slug_path, "slugcred77\n").unwrap();

    // S2: URL has a literal password/api_key alongside an unresolved file ref in another query param.
    // S12: On Unix, a named pipe with no writer must not block startup preloading.
    let mut headers = serde_json::Map::new();
    headers.insert("X-Esc".into(), json!(format!("${{file:{}}}", escaped_path.display())));
    headers.insert("X-Merge".into(), json!(format!("${{file:{}}}", merge_path.display())));
    headers.insert("X-Hold".into(), json!(format!("${{file:{}}}", hold_path.display())));
    headers.insert("X-Stuck".into(), json!(format!("${{file:{}}}", stuck_path.display())));
    headers.insert("X-Slug".into(), json!(format!("${{file:{}}}", slug_path.display())));
    #[cfg(unix)]
    {
        let fifo = dir.path().join("hang.fifo");
        let status = std::process::Command::new("mkfifo").arg(&fifo).status().unwrap();
        assert!(status.success());
        headers.insert("X-Fifo".into(), json!(format!("${{file:{}}}", fifo.display())));
    }

    let config = Config::from_value(json!({
        "upstreams": [{
            "name": "docs",
            "transport": "http",
            "http": {
                "url": format!("http://user:urlpass88@127.0.0.1:9/mcp?api_key=urlkey99&other=${{file:{}}}", missing_path.display()),
                "headers": headers,
            }
        }]
    }))
    .unwrap();
    let conn = FakeConnector::new();
    conn.add(FakeUpstream::new("docs", vec![tool("ping", "", json!({}))]));
    let manager = std::sync::Arc::new(UpstreamManager::with_connector(config.upstreams.clone(), conn));
    let s = start(H::with_upstreams(config, manager)).await;
    let csrf = s.csrf();
    s.h.fake.set_voice(&s.base, &["vtok-tail-secret-88"]);

    // S2: URL password and api_key preloaded despite the missing sibling query file ref.
    let seq_url =
        s.h.app
            .store
            .ask_insert(
                "mcp:url-ask",
                &json!({"question": "URL?", "status": "answered", "answer": "Saw urlpass88 and urlkey99.", "at": T0}),
            )
            .unwrap();
    assert_eq!(
        ask_by_id(&s.get("/api/state").await["asks"], &format!("q{seq_url}"))["answer"],
        "Saw [redacted] and [redacted]."
    );

    // S3: legacy 1503-char ask rows with JSON-escaped upstream prefix AND T3 token prefix.
    let esc_prefix = r#"quote\"sec"#;
    let legacy_esc = format!("{}{esc_prefix}...", "x".repeat(1500 - esc_prefix.chars().count()));
    let seq_esc =
        s.h.app
            .store
            .ask_insert("mcp:esc", &json!({"question": "Esc?", "status": "answered", "answer": legacy_esc, "at": T0}))
            .unwrap();
    let t3_prefix = "vtok-tail-sec";
    let legacy_t3 = format!("{}{t3_prefix}...", "y".repeat(1500 - t3_prefix.chars().count()));
    let seq_t3 =
        s.h.app
            .store
            .ask_insert("mcp:t3", &json!({"question": "T3?", "status": "answered", "answer": legacy_t3, "at": T0}))
            .unwrap();
    let st_tails = s.get("/api/state").await;
    assert!(
        ask_by_id(&st_tails["asks"], &format!("q{seq_esc}"))["answer"].as_str().unwrap().ends_with("[redacted]...")
    );
    assert!(ask_by_id(&st_tails["asks"], &format!("q{seq_t3}"))["answer"].as_str().unwrap().ends_with("[redacted]..."));

    // S7: colliding redacted card options ["merge", "hold"] disambiguate and route Hold to worker.
    crate::board::join_board(&s.h, TICKET, "widgets#77").await;
    s.h.wf(TICKET, "openChild", json!({"role": "worker", "label": "worker#77"})).await;
    s.h.wf(WORKER, "join", json!({"parent": TICKET, "label": "worker#77", "role": "worker"})).await;
    s.h.wf(
        WORKER,
        "send",
        json!({
            "kind": "gate",
            "gate": "review",
            "options": ["merge", "hold"],
            "body": "**ACTION NEEDED:** reply \"merge\" or \"hold\""
        }),
    )
    .await;
    let st_opts = s.get("/api/state").await;
    let card_id = st_opts["cards"][0]["id"].as_str().unwrap().to_string();
    let card_token = st_opts["cards"][0]["token"].as_str().unwrap().to_string();
    assert_eq!(st_opts["cards"][0]["options"], json!(["[redacted] (1)", "[redacted] (2)"]));
    let (code, ans) = call(
        &s,
        Method::POST,
        &format!("/api/cards/{card_id}/answer"),
        Some(json!({"text": "[redacted] (2)", "token": card_token})),
        Some(&csrf),
    )
    .await;
    assert_eq!(code, 200, "{ans}");
    assert_eq!(
        s.h.fake.sent().last().unwrap()["threadId"],
        WORKER,
        "second colliding option (hold) must route to worker"
    );

    // S10: theme proposal draft id does not leak a lowercase slug-compatible credential.
    let (_, session) = start_session(&s, "slugged", Value::Null).await;
    let session_thread = session["thread"].as_str().unwrap().to_string();
    let mut leaked_name = harbor_night();
    leaked_name["name"] = json!("Harbor slugcred77");
    let proposed = propose(&s, &session_thread, json!({"theme": leaked_name})).await;
    assert!(!proposed["theme"]["id"].as_str().unwrap().contains("slugcred77"), "{proposed}");
    let st_theme = s.get("/api/state").await;
    assert!(!st_theme.to_string().contains("slugcred77"), "{st_theme}");

    // S11: launch clarification option strips query credentials via canonical issue slug.
    s.h.fake.set_projects(vec![inspan::fake::project("p1", "/tmp/w")]);
    let (code, launch) =
        call(&s, Method::POST, "/api/launch", Some(json!({"issues": ["open the url issue"]})), Some(&csrf)).await;
    assert_eq!(code, 200, "{launch}");
    let launch_id = launch["results"][0]["resolve"].as_str().unwrap().to_string();
    let launch_thread = s.h.app.store.asks_open().unwrap().last().unwrap().1["thread"].as_str().unwrap().to_string();
    let structured = json!({
        "lines": [{
            "line": 1,
            "question": "Which one?",
            "options": [{"issue": "https://github.com/acme/widgets/issues/99?token=slugcred77", "project": "p1"}]
        }]
    })
    .to_string();
    agent_said(&s, &launch_thread, &[("resolve", &structured)]);
    s.h.app.wf.check_asks(None).await.unwrap();
    let launch_status = s.get(&format!("/api/launch/{launch_id}")).await;
    assert!(!launch_status.to_string().contains("slugcred77"), "{launch_status}");
    assert_eq!(launch_status["results"][0]["options"][0]["issue"], "acme/widgets#99");
}

#[tokio::test]
async fn board_redaction_covers_round4_edge_cases() {
    use inspan::upstream::UpstreamManager;
    use inspan::upstream::fake::{FakeConnector, FakeUpstream, tool};

    let dir = tempfile::tempdir().unwrap();
    let write_tok = |name: &str, body: &str| {
        let p = dir.path().join(name);
        std::fs::write(&p, body).unwrap();
        p
    };
    let port_missing = dir.path().join("missing-port.txt");
    let up_long = write_tok("up-long.token", "PREFIX-vtok-overlap-999\n");
    let padded = write_tok("padded.token", " padded-cred-4 \n");
    let merge_tok = write_tok("merge.token", "merge\n");
    let hold_tok = write_tok("hold.token", "hold\n");
    let slug_tok = write_tok("slug.token", "slugcred4\n");
    let launch_tok = write_tok("launch.token", "launch\n");
    let changes_tok = write_tok("changes.token", "changes\n");
    let ready_tok = write_tok("ready.token", "ready\n");

    let config = Config::from_value(json!({
        "upstreams": [{
            "name": "docs",
            "transport": "http",
            "http": {
                "url": format!("http://user:portpass4@127.0.0.1:${{file:{}}}/mcp?api_key=portkey4", port_missing.display()),
                "headers": {
                    "X-UpLong": format!("${{file:{}}}", up_long.display()),
                    "X-Padded": format!("${{file:{}}}", padded.display()),
                    "X-Merge": format!("${{file:{}}}", merge_tok.display()),
                    "X-Hold": format!("${{file:{}}}", hold_tok.display()),
                    "X-Slug": format!("${{file:{}}}", slug_tok.display()),
                    "X-Launch": format!("${{file:{}}}", launch_tok.display()),
                    "X-Changes": format!("${{file:{}}}", changes_tok.display()),
                    "X-Ready": format!("${{file:{}}}", ready_tok.display()),
                }
            }
        }]
    }))
    .unwrap();
    let conn = FakeConnector::new();
    conn.add(FakeUpstream::new("docs", vec![tool("ping", "", json!({}))]));
    let manager = std::sync::Arc::new(UpstreamManager::with_connector(config.upstreams.clone(), conn));
    let s = start(H::with_upstreams(config, manager)).await;
    let csrf = s.csrf();
    // S3: shorter T3 token matches a suffix of the longer upstream secret at the legacy cutoff.
    s.h.fake.set_voice(&s.base, &["vtok-overlap-999"]);

    // S2: URL with missing port ref still preloads userinfo password and query api_key.
    let seq_port =
        s.h.app
            .store
            .ask_insert(
                "mcp:port-url",
                &json!({"question": "Port?", "status": "answered", "answer": "Saw portpass4 and portkey4.", "at": T0}),
            )
            .unwrap();
    assert_eq!(
        ask_by_id(&s.get("/api/state").await["asks"], &format!("q{seq_port}"))["answer"],
        "Saw [redacted] and [redacted]."
    );

    // S3: longest-match clipped tail across T3 + upstream replaces the full upstream prefix.
    let overlap_prefix = "PREFIX-vtok-over";
    let legacy_overlap = format!("{}{overlap_prefix}...", "a".repeat(1500 - overlap_prefix.chars().count()));
    let seq_ov =
        s.h.app
            .store
            .ask_insert("mcp:ov", &json!({"question": "Ov?", "status": "answered", "answer": legacy_overlap, "at": T0}))
            .unwrap();
    let ov_ans =
        ask_by_id(&s.get("/api/state").await["asks"], &format!("q{seq_ov}"))["answer"].as_str().unwrap().to_string();
    assert!(!ov_ans.contains("PREFIX-"), "T3 suffix must not prevent longer upstream match: {ov_ans}");
    assert!(ov_ans.ends_with("[redacted]..."), "{ov_ans}");

    // S7: generated disambiguation avoids later unchanged label, and worker receives matched raw answer ("hold").
    crate::board::join_board(&s.h, TICKET, "widgets#88").await;
    s.h.wf(TICKET, "openChild", json!({"role": "worker", "label": "worker#88"})).await;
    s.h.wf(WORKER, "join", json!({"parent": TICKET, "label": "worker#88", "role": "worker"})).await;
    s.h.wf(
        WORKER,
        "send",
        json!({
            "kind": "gate",
            "gate": "review",
            "options": ["merge", "hold", "[redacted] (2)"],
            "body": "**ACTION NEEDED:** pick one"
        }),
    )
    .await;
    let st_opts = s.get("/api/state").await;
    let card_id = st_opts["cards"][0]["id"].as_str().unwrap().to_string();
    let card_token = st_opts["cards"][0]["token"].as_str().unwrap().to_string();
    assert_eq!(st_opts["cards"][0]["options"], json!(["[redacted] (1)", "[redacted] (3)", "[redacted] (2)"]));
    let (code, ans) = call(
        &s,
        Method::POST,
        &format!("/api/cards/{card_id}/answer"),
        Some(json!({"text": "[redacted] (3)", "token": card_token})),
        Some(&csrf),
    )
    .await;
    assert_eq!(code, 200, "{ans}");
    let last_sent = s.h.fake.sent().last().unwrap().clone();
    assert_eq!(last_sent["threadId"], WORKER);
    assert!(
        last_sent["message"].as_str().unwrap().contains("The user says \"hold\""),
        "worker must receive matched raw option, not display label: {last_sent}"
    );

    // S10 + S14: collision-free theme alias across library, pick, put, describe, session basedOn, delete;
    // plus source.pack.palette redaction and tainted source.pack omission.
    let raw_id = "my-slugcred4-theme";
    let mut h_val: u32 = 0x811c_9dc5;
    for b in raw_id.as_bytes() {
        h_val ^= u32::from(*b);
        h_val = h_val.wrapping_mul(0x0100_0193);
    }
    let colliding_id = format!("draft-redacted-{h_val:08x}");
    let mut pack_theme = harbor_night();
    pack_theme["name"] = json!("Pack Theme");
    pack_theme["source"] = json!({
        "kind": "openvsx",
        "label": "Label slugcred4",
        "pack": {"extension": "acme.theme", "version": "1.0.0", "palette": "Dark slugcred4"}
    });
    let mut tainted_pack = harbor_night();
    tainted_pack["name"] = json!("Tainted Pack");
    tainted_pack["source"] = json!({
        "kind": "openvsx",
        "pack": {"extension": "acme.slugcred4", "version": "1.0.0", "palette": "Dark"}
    });
    let pack_json = serde_json::to_string(&pack_theme).unwrap();
    let tainted_json = serde_json::to_string(&tainted_pack).unwrap();
    s.h.app
        .store
        .board_theme_batch(T0, |_| {
            Ok::<_, anyhow::Error>(vec![
                ("theme".into(), raw_id.into(), Some(pack_json.clone())),
                ("theme".into(), colliding_id.clone(), Some(tainted_json.clone())),
            ])
        })
        .unwrap()
        .unwrap();
    let lib = s.get("/api/board/themes").await;
    assert!(!lib.to_string().contains("slugcred4"), "library must not leak slugcred4: {lib}");
    let themes = lib["themes"].as_array().unwrap();
    let aliased = themes.iter().find(|t| t["name"] == "Pack Theme").unwrap();
    let alias = aliased["id"].as_str().unwrap().to_string();
    assert_ne!(alias, colliding_id, "alias must avoid colliding stored id");
    assert_eq!(aliased["file"]["source"]["pack"]["palette"], "Dark [redacted]");
    let tainted = themes.iter().find(|t| t["id"] == colliding_id).unwrap();
    assert!(tainted["file"]["source"].get("pack").is_none(), "tainted pack extension must be omitted: {tainted}");

    // Pick using alias.
    let (code, picked) =
        call(&s, Method::PUT, "/api/board/theme", Some(json!({"version": 1, "theme": alias})), Some(&csrf)).await;
    assert_eq!(code, 200, "{picked}");
    assert_eq!(picked["active"]["light"], alias);
    assert!(!picked.to_string().contains("slugcred4"), "{picked}");

    // Edit (PUT) using alias.
    let mut edited = harbor_night();
    edited["name"] = json!("Pack Theme v2");
    let (code, saved) =
        call(&s, Method::PUT, &format!("/api/board/themes/{alias}"), Some(edited.clone()), Some(&csrf)).await;
    assert_eq!(code, 200, "{saved}");
    assert_eq!(saved["theme"]["id"], alias);
    assert!(!saved.to_string().contains("slugcred4"), "{saved}");

    // Start theme session with basedOn = alias; session view emits alias, not raw_id.
    let (code, sess) = call(
        &s,
        Method::POST,
        "/api/board/theme/sessions",
        Some(json!({"request": "tweak", "basedOn": alias, "theme": edited})),
        Some(&csrf),
    )
    .await;
    assert_eq!(code, 201, "{sess}");
    assert_eq!(sess["basedOn"], alias);
    assert!(!sess.to_string().contains("slugcred4"), "{sess}");

    // Unpick, then DELETE alias: must remove raw_id and leave colliding_id intact.
    let (code, _) =
        call(&s, Method::PUT, "/api/board/theme", Some(json!({"version": 1, "theme": null})), Some(&csrf)).await;
    assert_eq!(code, 200);
    let (code, del) = call(&s, Method::DELETE, &format!("/api/board/themes/{alias}"), None, Some(&csrf)).await;
    assert_eq!(code, 200, "{del}");
    assert_eq!(del["deleted"], alias);
    let lib_after = s.get("/api/board/themes").await;
    assert!(lib_after["themes"].as_array().unwrap().iter().any(|t| t["id"] == colliding_id));
    assert!(!lib_after["themes"].as_array().unwrap().iter().any(|t| t["id"] == alias));

    // S11: pre-upgrade stored launch clarification option with query credential is canonicalized on GET.
    let legacy_launch = json!({
        "kind": "launchResolve",
        "status": "answered",
        "at": T0,
        "lines": [{
            "line": "open the old url",
            "state": "done",
            "result": {
                "ok": false,
                "resolution": "clarify",
                "question": "Pick one?",
                "options": [{"issue": "https://github.com/acme/widgets/issues/71?token=slugcred4", "project": "p1", "title": "P1"}]
            }
        }]
    });
    let legacy_seq = s.h.app.store.ask_insert("mcp:legacy-launch", &legacy_launch).unwrap();
    let legacy_view = s.get(&format!("/api/launch/l{legacy_seq}")).await;
    assert!(!legacy_view.to_string().contains("slugcred4"), "{legacy_view}");
    assert_eq!(legacy_view["results"][0]["options"][0]["issue"], "acme/widgets#71");

    // S13: Ask answer and theme session reply with leading/trailing whitespace matching a padded credential.
    let (code, ask_r) = call(&s, Method::POST, "/api/ask", Some(json!({"question": "Padded?"})), Some(&csrf)).await;
    assert_eq!(code, 200, "{ask_r}");
    let ask_id = ask_r["id"].as_str().unwrap().to_string();
    let ask_thread = s.h.app.store.asks_open().unwrap().last().unwrap().1["thread"].as_str().unwrap().to_string();
    agent_said(&s, &ask_thread, &[("pad", " padded-cred-4 ")]);
    s.h.app.wf.check_asks(None).await.unwrap();
    let st_pad = s.get("/api/state").await;
    assert_eq!(ask_by_id(&st_pad["asks"], &ask_id)["answer"], "[redacted]");
    assert!(!st_pad.to_string().contains("padded-cred-4"), "{st_pad}");

    let sess_thread = sess["thread"].as_str().unwrap().to_string();
    agent_said(&s, &sess_thread, &[("tweak", " padded-cred-4 ")]);
    s.h.app.wf.check_theme_sessions(None).await.unwrap();
    let st_tpad = s.get("/api/state").await;
    assert!(!st_tpad.to_string().contains("padded-cred-4"), "{st_tpad}");

    // S15: triage HTTP action response preserves "changes" key and "ready" status even when those strings are secrets.
    let triage_data = json!({
        "kind": "triageDag",
        "status": "ready",
        "at": T0,
        "summary": "Summary with slugcred4",
        "changes": [
            {
                "id": "c1",
                "kind": "priority",
                "issue": "acme/widgets#1",
                "issueLabel": "widgets#1",
                "value": "p1",
                "reason": "Reason with slugcred4",
                "status": "pending"
            },
            {
                "id": "c2",
                "kind": "priority",
                "issue": "acme/widgets#2",
                "issueLabel": "widgets#2",
                "value": "p2",
                "reason": "Keep pending",
                "status": "pending"
            }
        ]
    });
    let t_seq = s.h.app.store.ask_insert("mcp:triage-s15", &triage_data).unwrap();
    s.h.app.store.ask_update_if_open_unsettled(t_seq, false, &triage_data, false).unwrap();
    let (code, dis) = call(
        &s,
        Method::POST,
        &format!("/api/flow/triage/t{t_seq}/dismiss"),
        Some(json!({"changeIds": ["c1"]})),
        Some(&csrf),
    )
    .await;
    assert_eq!(code, 200, "{dis}");
    assert_eq!(dis["triage"]["status"], "ready", "status enum must survive redaction: {dis}");
    assert!(dis["triage"]["changes"].is_array(), "changes key must survive redaction: {dis}");
    assert!(!dis.to_string().contains("slugcred4"), "{dis}");

    // S16: built-in flow card command options ["launch", "skip"] are not redacted when "launch" is a secret.
    s.h.app
        .store
        .waiting_insert(
            "board",
            &inspan::store::WaitingItem {
                id: "f1".into(),
                text: "Launch acme/widgets#10?".into(),
                from: None,
                link: None,
                at: T0.into(),
            },
            Some(&json!({
                "kind": "flow",
                "options": ["launch", "skip"],
                "flow": {
                    "repo": "acme/widgets",
                    "number": 10,
                    "label": "widgets#10",
                    "title": "Fix slugcred4",
                    "url": "https://github.com/acme/widgets/issues/10",
                    "key": "acme/widgets#10"
                }
            })),
        )
        .unwrap();
    let st_flow = s.get("/api/state").await;
    let flow_card = st_flow["cards"].as_array().unwrap().iter().find(|c| c["id"] == "f1").unwrap();
    assert_eq!(flow_card["options"], json!(["launch", "skip"]));
    assert_eq!(flow_card["flow"]["title"], "Fix [redacted]");
}

#[tokio::test]
async fn board_redaction_covers_round5_edge_cases() {
    use inspan::upstream::UpstreamManager;
    use inspan::upstream::fake::{FakeConnector, FakeUpstream, tool};
    use sha2::{Digest, Sha256};

    let dir = tempfile::tempdir().unwrap();
    let write_tok = |name: &str, body: &str| {
        let p = dir.path().join(name);
        std::fs::write(&p, body).unwrap();
        p
    };
    let hash_missing = dir.path().join("missing#frag.token");
    let delayed_alpha = dir.path().join("alpha5.token");
    let long_tok = write_tok("long5.token", "PREFIX-inner5-tail99\n");
    let short_tok = write_tok("short5.token", "inner5\n");
    let merge_tok = write_tok("merge5.token", "merge\n");
    let hold_tok = write_tok("hold5.token", "hold\n");
    let slug_tok = write_tok("slug5.token", "slugcred5\n");
    let short4_tok = write_tok("s555.token", "s555\n");
    let done_tok = write_tok("done5.token", "done\n");

    // S2: '#' inside an unresolved ${file:...} path must not hide a later query credential.
    let config = Config::from_value(json!({
        "upstreams": [
            {
                "name": "docs",
                "transport": "http",
                "http": {
                    "url": format!("http://127.0.0.1:9/mcp/${{file:{}}}/x?api_key=afterhash5", hash_missing.display()),
                    "headers": {
                        "X-Long": format!("${{file:{}}}", long_tok.display()),
                        "X-Short": format!("${{file:{}}}", short_tok.display()),
                        "X-Merge": format!("${{file:{}}}", merge_tok.display()),
                        "X-Hold": format!("${{file:{}}}", hold_tok.display()),
                        "X-Slug": format!("${{file:{}}}", slug_tok.display()),
                        "X-Short4": format!("${{file:{}}}", short4_tok.display()),
                        "X-Done": format!("${{file:{}}}", done_tok.display()),
                    }
                }
            },
            {
                "name": "late",
                "transport": "http",
                "http": {
                    "url": "http://127.0.0.1:9/late",
                    "headers": {
                        "X-Late": format!("${{file:{}}}", delayed_alpha.display()),
                    }
                }
            }
        ]
    }))
    .unwrap();
    let conn = FakeConnector::new();
    conn.add(FakeUpstream::new("docs", vec![tool("ping", "", json!({}))]));
    conn.add(FakeUpstream::new("late", vec![tool("ping", "", json!({}))]));
    let manager = std::sync::Arc::new(UpstreamManager::with_connector(config.upstreams.clone(), conn));
    let s = start(H::with_upstreams(config, manager)).await;
    let csrf = s.csrf();

    // S2: query api_key after a '#' inside an unresolved ${file:...} path is preloaded.
    let seq_hash =
        s.h.app
            .store
            .ask_insert(
                "mcp:hash-url",
                &json!({"question": "Hash?", "status": "answered", "answer": "Saw afterhash5.", "at": T0}),
            )
            .unwrap();
    assert_eq!(ask_by_id(&s.get("/api/state").await["asks"], &format!("q{seq_hash}"))["answer"], "Saw [redacted].");

    // S3: complete shorter secret ("inner5") inside a clipped longer secret ("PREFIX-inner5-tail99")
    // must not leave "PREFIX-" exposed at the legacy 1500-char cutoff.
    let clipped = "PREFIX-inner5-ta";
    let legacy_row = format!("{}{clipped}...", "z".repeat(1500 - clipped.chars().count()));
    let seq_s3 = s
        .h
        .app
        .store
        .ask_insert("mcp:s3-nested", &json!({"question": "S3?", "status": "answered", "answer": legacy_row, "at": T0}))
        .unwrap();
    let s3_ans =
        ask_by_id(&s.get("/api/state").await["asks"], &format!("q{seq_s3}"))["answer"].as_str().unwrap().to_string();
    assert!(!s3_ans.contains("PREFIX-"), "full replacement must not break longer clipped-tail match: {s3_ans}");
    assert!(s3_ans.ends_with("[redacted]..."), "{s3_ans}");

    // S7: card token binds displayed options so a newly loaded credential shifting suffixes rejects stale click.
    crate::board::join_board(&s.h, TICKET, "widgets#55").await;
    s.h.wf(TICKET, "openChild", json!({"role": "worker", "label": "worker#55"})).await;
    s.h.wf(WORKER, "join", json!({"parent": TICKET, "label": "worker#55", "role": "worker"})).await;
    s.h.wf(
        WORKER,
        "send",
        json!({
            "kind": "gate",
            "gate": "review",
            "options": ["alpha5", "merge", "hold"],
            "body": "**ACTION NEEDED:** pick one"
        }),
    )
    .await;
    let st_before = s.get("/api/state").await;
    let card_before = &st_before["cards"][0];
    let card_id = card_before["id"].as_str().unwrap().to_string();
    let stale_token = card_before["token"].as_str().unwrap().to_string();
    assert_eq!(card_before["options"], json!(["alpha5", "[redacted] (1)", "[redacted] (2)"]));
    // Now learn "alpha5" via the delayed upstream: displayed options shift to 3 colliding labels.
    std::fs::write(&delayed_alpha, "alpha5\n").unwrap();
    let _ = s.h.app.upstreams.call("late", "ping", json!({})).await;
    let st_after = s.get("/api/state").await;
    let card_after = st_after["cards"].as_array().unwrap().iter().find(|c| c["id"] == card_id).unwrap();
    assert_eq!(card_after["options"], json!(["[redacted] (1)", "[redacted] (2)", "[redacted] (3)"]));
    assert_ne!(card_after["token"].as_str().unwrap(), stale_token, "card token must change when options shift");
    let (code, rejected) = call(
        &s,
        Method::POST,
        &format!("/api/cards/{card_id}/answer"),
        Some(json!({"text": "[redacted] (2)", "token": stale_token})),
        Some(&csrf),
    )
    .await;
    assert_ne!(code, 200, "stale token after option shift must be rejected: {rejected}");

    // S10: disjoint redacted- namespace never shifts surviving aliases when a literal redacted-* row is deleted,
    // and stale unversioned PUT/DELETE against a deleted alias cannot mutate another theme.
    let raw_tainted = "my-slugcred5-theme";
    let digest = Sha256::digest(raw_tainted.as_bytes());
    let hex: String = digest[..12].iter().map(|b| format!("{b:02x}")).collect();
    let expected_alias = format!("redacted-{hex}");
    let mut t1 = harbor_night();
    t1["name"] = json!("Surviving Theme");
    // S14: valid 120-char palette containing short 4-char secret "s555" must stay <= 120 UTF-16 code units.
    let palette_120 = format!("{}s555", "p".repeat(116));
    assert_eq!(palette_120.encode_utf16().count(), 120);
    t1["source"] = json!({
        "kind": "openvsx",
        "pack": {"extension": "acme.theme", "version": "1.0.0", "palette": palette_120}
    });
    let mut t2 = harbor_night();
    t2["name"] = json!("Literal Colliding Row");
    let t1_json = serde_json::to_string(&t1).unwrap();
    let t2_json = serde_json::to_string(&t2).unwrap();
    s.h.app
        .store
        .board_theme_batch(T0, |_| {
            Ok::<_, anyhow::Error>(vec![
                ("theme".into(), raw_tainted.into(), Some(t1_json.clone())),
                ("theme".into(), expected_alias.clone(), Some(t2_json.clone())),
            ])
        })
        .unwrap()
        .unwrap();
    let lib = s.get("/api/board/themes").await;
    let themes = lib["themes"].as_array().unwrap();
    let surviving = themes.iter().find(|t| t["name"] == "Surviving Theme").unwrap();
    let literal = themes.iter().find(|t| t["name"] == "Literal Colliding Row").unwrap();
    assert_eq!(surviving["id"], expected_alias);
    let literal_alias = literal["id"].as_str().unwrap().to_string();
    assert_ne!(literal_alias, expected_alias, "literal redacted-* row must get its own disjoint alias");
    // S14: redacted palette stays within 120 UTF-16 code units and leaks no secret.
    let shown_palette = surviving["file"]["source"]["pack"]["palette"].as_str().unwrap();
    assert!(!shown_palette.contains("s555"), "{shown_palette}");
    assert!(shown_palette.encode_utf16().count() <= 120, "palette exceeded 120 code units: {}", shown_palette.len());

    // Delete the literal colliding row: surviving alias MUST NOT shift.
    let (code, del_lit) =
        call(&s, Method::DELETE, &format!("/api/board/themes/{literal_alias}"), None, Some(&csrf)).await;
    assert_eq!(code, 200, "{del_lit}");
    let lib2 = s.get("/api/board/themes").await;
    assert_eq!(
        lib2["themes"].as_array().unwrap().iter().find(|t| t["name"] == "Surviving Theme").unwrap()["id"],
        expected_alias
    );
    // Stale unversioned DELETE and PUT on the deleted alias must fail and leave surviving theme untouched.
    let (code, _) = call(&s, Method::DELETE, &format!("/api/board/themes/{literal_alias}"), None, Some(&csrf)).await;
    assert_eq!(code, 404);
    let (code, _) =
        call(&s, Method::PUT, &format!("/api/board/themes/{literal_alias}"), Some(t2.clone()), Some(&csrf)).await;
    assert_eq!(code, 403);

    // S11: launch option whose canonical repo slug contains a tracked credential is dropped.
    let launch_tainted = json!({
        "kind": "launchResolve",
        "status": "answered",
        "at": T0,
        "lines": [{
            "line": "pick repo",
            "state": "done",
            "result": {
                "ok": false,
                "resolution": "clarify",
                "question": "Which issue?",
                "options": [
                    {"issue": "https://github.com/acme/slugcred5/issues/12", "project": "p1", "title": "Bad"},
                    {"issue": "https://github.com/acme/widgets/issues/13", "project": "p1", "title": "Good"}
                ]
            }
        }]
    });
    let lseq = s.h.app.store.ask_insert("mcp:launch-s11", &launch_tainted).unwrap();
    let lview = s.get(&format!("/api/launch/l{lseq}")).await;
    assert!(!lview.to_string().contains("slugcred5"), "{lview}");
    let lopts = lview["results"][0]["options"].as_array().unwrap();
    assert_eq!(lopts.len(), 1, "{lview}");
    assert_eq!(lopts[0]["issue"], "acme/widgets#13");

    // S15: feed[].ticketStatus stays "done" when "done" is a tracked credential.
    s.h.wf(TICKET, "send", json!({"kind": "note", "body": "progress update"})).await;
    s.h.wf(TICKET, "send", json!({"kind": "handoff", "body": "finished"})).await;
    let st_feed = s.get("/api/state").await;
    let feed_rows = st_feed["feed"].as_array().unwrap();
    assert!(
        feed_rows.iter().any(|r| r["ticket"] == TICKET && r["ticketStatus"] == "done"),
        "feed[].ticketStatus must stay 'done' even when 'done' is a secret: {feed_rows:?}"
    );

    // S16: service-generated wf.ready merge gate card (pr.ready = true, approval = None) keeps command options.
    s.h.app
        .store
        .waiting_insert(
            "board",
            &inspan::store::WaitingItem {
                id: "m1".into(),
                text: "Merge acme/widgets#9?".into(),
                from: Some("widgets#9".into()),
                link: None,
                at: T0.into(),
            },
            Some(&json!({
                "kind": "gate",
                "ticket": TICKET,
                "options": ["merge", "hold"],
                "pr": {
                    "repo": "acme/widgets",
                    "number": 9,
                    "ready": true
                }
            })),
        )
        .unwrap();
    let st_merge = s.get("/api/state").await;
    let merge_card = st_merge["cards"].as_array().unwrap().iter().find(|c| c["id"] == "m1").unwrap();
    assert_eq!(merge_card["options"], json!(["merge", "hold"]));
}
