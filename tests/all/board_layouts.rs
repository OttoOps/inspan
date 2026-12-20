use inspan::board_layouts::{MAX_BODY_BYTES, MAX_PRESETS};
use reqwest::Method;
use serde_json::{Value, json};

use crate::board::{Srv, start, tailscale_config};
use crate::common::*;

const TS_HOST: &str = "box.acme.ts.net:47732";
const TS_ORIGIN: &str = "https://box.acme.ts.net:47732";

fn dock(panel: &str) -> Value {
    json!({
        "grid": {"root": {"type": "branch", "data": [{"type": "leaf", "data": {"views": [panel], "id": "1"}}]},
                 "width": 1600, "height": 900, "orientation": "HORIZONTAL"},
        "panels": {panel: {"id": panel, "contentComponent": panel}}
    })
}

async fn layout(s: &Srv, method: Method, id: &str, body: Option<Value>, csrf: Option<&str>) -> (u16, Value) {
    let mut req = s.http.request(method, format!("{}/api/board/layouts/{id}", s.base)).header("Origin", &s.base);
    if let Some(b) = body {
        req = req.json(&b);
    }
    if let Some(c) = csrf {
        req = req.header("X-Inspan-CSRF", c);
    }
    let r = req.send().await.unwrap();
    (r.status().as_u16(), r.json().await.unwrap_or(Value::Null))
}

fn preset_ids(v: &Value) -> Vec<Value> {
    v["presets"].as_array().unwrap().iter().map(|p| p["id"].clone()).collect()
}

fn bucket<'a>(v: &'a Value, name: &str) -> &'a Value {
    v["buckets"].as_array().unwrap().iter().find(|b| b["bucket"] == name).unwrap()
}

#[tokio::test]
async fn board_layouts_start_from_the_built_in_presets() {
    let s = start(H::new()).await;
    let v = s.get("/api/board/layouts").await;
    assert_eq!(v["version"], 1);
    assert_eq!(v["fallbackPreset"], "stacked-dispatch");
    assert_eq!(v["maxBytes"], 256 * 1024);
    assert_eq!(
        preset_ids(&v),
        [json!("stacked-dispatch"), json!("classic-3-column"), json!("split-triage"), json!("glance")]
    );
    assert!(v["presets"].as_array().unwrap().iter().all(|p| p["builtin"] == true && p["layout"].is_null()), "{v}");
    let buckets: Vec<Value> = v["buckets"].as_array().unwrap().iter().map(|b| b["bucket"].clone()).collect();
    assert_eq!(buckets, [json!("phone"), json!("tablet"), json!("desktop"), json!("ultrawide")]);
    for (name, want) in
        [("phone", "stacked-dispatch"), ("tablet", "glance"), ("desktop", "glance"), ("ultrawide", "glance")]
    {
        let b = bucket(&v, name);
        assert_eq!(
            (&b["active"], &b["defaultPreset"], &b["layout"], &b["updatedAt"]),
            (&json!(want), &json!(want), &Value::Null, &Value::Null),
            "{name}"
        );
    }
    assert_eq!(v["discarded"], json!([]));
}

#[tokio::test]
async fn board_layouts_round_trip_presets_and_bucket_layouts_across_a_restart() {
    let s = start(H::new()).await;
    let csrf = s.csrf();
    let focus = json!({"version": 1, "name": "  Focus  ", "bucket": "ultrawide", "layout": dock("needs-you")});
    let (code, made) = layout(&s, Method::PUT, "focus", Some(focus), Some(&csrf)).await;
    assert_eq!(code, 201, "{made}");
    let p = &made["preset"];
    assert_eq!(
        (&p["id"], &p["name"], &p["builtin"], &p["bucket"]),
        (&json!("focus"), &json!("Focus"), &json!(false), &json!("ultrawide"))
    );
    assert_eq!(p["layout"], dock("needs-you"));
    assert_eq!(p["updatedAt"], T0);

    s.h.clock.advance_minutes(5);
    let renamed = json!({"version": 1, "name": "Deep focus", "layout": dock("prs")});
    let (code, updated) = layout(&s, Method::PUT, "focus", Some(renamed), Some(&csrf)).await;
    assert_eq!(code, 200, "{updated}");
    assert_eq!((&updated["preset"]["name"], &updated["preset"]["bucket"]), (&json!("Deep focus"), &Value::Null));
    assert_eq!(updated["preset"]["updatedAt"], at(5));

    let desk = json!({"version": 1, "preset": "focus", "layout": dock("issues")});
    let (code, saved) = layout(&s, Method::PUT, "desktop", Some(desk), Some(&csrf)).await;
    assert_eq!(code, 201, "{saved}");
    assert_eq!(
        saved["bucket"],
        json!({"bucket": "desktop", "active": "focus", "defaultPreset": "glance", "layout": dock("issues"), "updatedAt": at(5)})
    );
    let phone = json!({"version": 1, "preset": "split-triage"});
    let (code, saved) = layout(&s, Method::PUT, "phone", Some(phone.clone()), Some(&csrf)).await;
    assert_eq!(
        (code, &saved["bucket"]["active"], &saved["bucket"]["layout"]),
        (201, &json!("split-triage"), &Value::Null)
    );
    assert_eq!(layout(&s, Method::PUT, "phone", Some(phone), Some(&csrf)).await.0, 200);
    let before = s.get("/api/board/layouts").await;

    let s = s.restart().await;
    let csrf = s.csrf();
    let v = s.get("/api/board/layouts").await;
    assert_eq!(v, before);
    let builtins = inspan::board_layouts::BUILTIN_PRESETS.len();
    assert_eq!(preset_ids(&v)[builtins], "focus");
    assert_eq!(v["presets"][builtins], updated["preset"]);
    assert_eq!(bucket(&v, "desktop")["layout"], dock("issues"));
    assert_eq!(bucket(&v, "phone")["active"], "split-triage");
    assert_eq!(bucket(&v, "tablet")["active"], "glance");

    let (code, gone) = layout(&s, Method::DELETE, "focus", None, Some(&csrf)).await;
    assert_eq!((code, &gone), (200, &json!({"deleted": "focus"})));
    let v = s.get("/api/board/layouts").await;
    assert_eq!(preset_ids(&v).len(), inspan::board_layouts::BUILTIN_PRESETS.len());
    let desk = bucket(&v, "desktop");
    assert_eq!((&desk["active"], &desk["layout"]), (&json!("stacked-dispatch"), &dock("issues")));

    let (code, reset) = layout(&s, Method::DELETE, "desktop", None, Some(&csrf)).await;
    assert_eq!((code, &reset), (200, &json!({"deleted": "desktop"})));
    let (code, again) = layout(&s, Method::DELETE, "desktop", None, Some(&csrf)).await;
    assert_eq!((code, &again["error"]), (404, &json!("no saved layout for \"desktop\"")));
    let (code, again) = layout(&s, Method::DELETE, "focus", None, Some(&csrf)).await;
    assert_eq!((code, &again["error"]), (404, &json!("no layout preset \"focus\"")));

    let s = s.restart().await;
    let v = s.get("/api/board/layouts").await;
    let desk = bucket(&v, "desktop");
    assert_eq!((&desk["active"], &desk["layout"], &desk["updatedAt"]), (&json!("glance"), &Value::Null, &Value::Null));
    assert_eq!(bucket(&v, "phone")["active"], "split-triage");
}

#[tokio::test]
async fn board_layout_routes_check_the_token_the_origin_and_the_input() {
    let s = start(H::new()).await;
    let csrf = s.csrf();
    let ok = json!({"version": 1, "name": "Focus", "layout": dock("prs")});
    assert_eq!(layout(&s, Method::PUT, "focus", Some(ok.clone()), None).await.0, 403);
    assert_eq!(layout(&s, Method::PUT, "focus", Some(ok.clone()), Some("nope")).await.0, 403);
    let foreign = s
        .http
        .put(format!("{}/api/board/layouts/focus", s.base))
        .json(&ok)
        .header("X-Inspan-CSRF", &csrf)
        .header("Origin", "https://evil.example")
        .send()
        .await
        .unwrap();
    assert_eq!(foreign.status(), 403);
    let r = s
        .http
        .get(format!("{}/api/board/layouts", s.base))
        .header("Origin", "https://evil.example")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);

    let bad = [
        ("Focus", ok.clone(), "layout ids are 1 to 64 lowercase"),
        ("focus", json!({"version": 2, "name": "F", "layout": dock("prs")}), "unsupported layout version 2"),
        ("focus", json!({"name": "F", "layout": dock("prs")}), "missing field `version`"),
        ("focus", json!({"version": 1, "name": " ", "layout": dock("prs")}), "a layout preset needs a name"),
        ("focus", json!({"version": 1, "name": "x".repeat(61), "layout": dock("prs")}), "at most 60 characters"),
        ("focus", json!({"version": 1, "name": "F", "layout": []}), "a layout is a dockview document"),
        ("focus", json!({"version": 1, "name": "F", "layout": {"grid": {}}}), "a layout is a dockview document"),
        (
            "focus",
            json!({"version": 1, "name": "F", "layout": {"grid": {"root": {}}, "panels": {}}}),
            "a layout is a dockview document",
        ),
        (
            "focus",
            json!({"version": 1, "name": "F", "layout": {"grid": {"root": {"type": "branch", "data": [{"type": "branch", "data": {}}]}}, "panels": {}}}),
            "a layout is a dockview document",
        ),
        (
            "focus",
            json!({"version": 1, "name": "F", "layout": {"grid": {"root": {"type": "branch", "data": [{"type": "leaf", "data": []}]}}, "panels": {}}}),
            "a layout is a dockview document",
        ),
        (
            "focus",
            json!({"version": 1, "name": "F", "layout": dock("prs"), "bucket": "watch"}),
            "unknown viewport bucket \"watch\"",
        ),
        ("focus", json!({"version": 1, "name": "F", "layout": dock("prs"), "extra": 1}), "unknown field `extra`"),
        ("desktop", json!({"version": 1, "preset": "nope"}), "no layout preset \"nope\""),
        (
            "desktop",
            json!({"version": 1, "preset": "split-triage", "layout": "grid"}),
            "a layout is a dockview document",
        ),
        ("desktop", json!({"version": 0, "preset": "split-triage"}), "unsupported layout version 0"),
    ];
    for (id, body, want) in bad {
        let (code, r) = layout(&s, Method::PUT, id, Some(body.clone()), Some(&csrf)).await;
        assert_eq!(code, 400, "{id} {body}: {r}");
        assert!(r["error"].as_str().unwrap().contains(want), "{id} {body}: {r}");
    }
    let garbled = s
        .http
        .put(format!("{}/api/board/layouts/focus", s.base))
        .header("Origin", &s.base)
        .header("X-Inspan-CSRF", &csrf)
        .header("Content-Type", "application/json")
        .body("{\"version\": 1,")
        .send()
        .await
        .unwrap();
    assert_eq!(garbled.status(), 400);

    let huge = json!({"version": 1, "name": "Huge", "layout": {"grid": {"root": {"type": "branch", "data": []}, "pad": "x".repeat(MAX_BODY_BYTES)}, "panels": {}}});
    let (code, _) = layout(&s, Method::PUT, "huge", Some(huge), Some(&csrf)).await;
    assert_eq!(code, 413);
    let over = json!({"version": 1, "name": "Big", "layout": {"grid": {"root": {"type": "branch", "data": []}, "pad": "x".repeat(256 * 1024)}, "panels": {}}});
    let (code, r) = layout(&s, Method::PUT, "big", Some(over), Some(&csrf)).await;
    assert_eq!((code, &r["error"]), (400, &json!("a layout is at most 262144 bytes")));

    for id in ["stacked-dispatch", "split-triage", "glance"] {
        let (code, r) = layout(&s, Method::PUT, id, Some(ok.clone()), Some(&csrf)).await;
        assert_eq!(code, 403, "{r}");
        assert!(r["error"].as_str().unwrap().contains("built-in layout preset and cannot be changed"), "{r}");
        let (code, r) = layout(&s, Method::DELETE, id, None, Some(&csrf)).await;
        assert_eq!(code, 403, "{r}");
        assert!(r["error"].as_str().unwrap().contains("cannot be deleted"), "{r}");
    }

    assert_eq!(layout(&s, Method::PUT, "focus", Some(ok.clone()), Some(&csrf)).await.0, 201);
    let clash = json!({"version": 1, "name": "FOCUS", "layout": dock("prs")});
    let (code, r) = layout(&s, Method::PUT, "other", Some(clash), Some(&csrf)).await;
    assert_eq!((code, &r["error"]), (409, &json!("a layout preset named \"Focus\" exists")));
    let builtin_name = json!({"version": 1, "name": "split triage", "layout": dock("prs")});
    let (code, r) = layout(&s, Method::PUT, "other", Some(builtin_name), Some(&csrf)).await;
    assert_eq!((code, &r["error"]), (409, &json!("a layout preset named \"Split Triage\" exists")));
    assert_eq!(layout(&s, Method::DELETE, "focus", None, None).await.0, 403);
    assert_eq!(layout(&s, Method::DELETE, "nine", None, Some(&csrf)).await.0, 404);

    for n in 2..=MAX_PRESETS {
        let body = json!({"version": 1, "name": format!("n{n}"), "layout": dock("prs")});
        s.h.app.wf.put_board_layout(&format!("p{n}"), body.to_string().as_bytes()).unwrap();
    }
    let one_more = json!({"version": 1, "name": "One more", "layout": dock("prs")});
    let (code, r) = layout(&s, Method::PUT, "p999", Some(one_more), Some(&csrf)).await;
    assert_eq!((code, &r["error"]), (400, &json!("the board keeps at most 50 layout presets")));
    assert_eq!(
        layout(
            &s,
            Method::PUT,
            "focus",
            Some(json!({"version": 1, "name": "Renamed", "layout": dock("prs")})),
            Some(&csrf)
        )
        .await
        .0,
        200
    );
}

#[tokio::test]
async fn stored_layouts_that_are_corrupt_or_outdated_fall_back_to_the_defaults() {
    let s = start(H::new()).await;
    let csrf = s.csrf();
    let good = json!({"version": 1, "name": "Good", "layout": dock("prs")});
    assert_eq!(layout(&s, Method::PUT, "good", Some(good), Some(&csrf)).await.0, 201);
    let raw = [
        ("preset", "garbled", "{not json".to_string()),
        ("preset", "future", json!({"version": 2, "name": "Future", "layout": dock("prs")}).to_string()),
        ("preset", "shapeless", json!({"version": 1, "name": "Shapeless", "layout": 7}).to_string()),
        (
            "preset",
            "rootless",
            json!({"version": 1, "name": "Rootless", "layout": {"grid": {"root": {}}, "panels": {}}}).to_string(),
        ),
        (
            "preset",
            "nested",
            json!({"version": 1, "name": "Nested", "layout": {"grid": {"root": {"type": "branch", "data": [{"type": "branch", "data": {}}]}}, "panels": {}}})
                .to_string(),
        ),
        ("bucket", "desktop", json!({"version": 9, "preset": "good"}).to_string()),
        ("bucket", "tablet", "[]".to_string()),
        ("bucket", "watch", json!({"version": 1, "preset": "good"}).to_string()),
        ("bucket", "phone", json!({"version": 1, "preset": "good"}).to_string()),
    ];
    for (kind, id, data) in raw {
        s.h.app.store.board_layout_put(kind, id, &data, T0, |_| Ok::<(), ()>(())).unwrap().unwrap();
    }

    let v = s.get("/api/board/layouts").await;
    assert_eq!(
        preset_ids(&v),
        [json!("stacked-dispatch"), json!("classic-3-column"), json!("split-triage"), json!("glance"), json!("good")]
    );
    assert_eq!(
        v["discarded"],
        json!(["desktop", "tablet", "watch", "future", "garbled", "nested", "rootless", "shapeless"])
    );
    for (b, want) in [("desktop", "stacked-dispatch"), ("tablet", "stacked-dispatch"), ("ultrawide", "glance")] {
        assert_eq!((&bucket(&v, b)["active"], &bucket(&v, b)["layout"]), (&json!(want), &Value::Null), "{b}");
    }
    assert_eq!(bucket(&v, "phone")["active"], "good");

    let (code, r) =
        layout(&s, Method::PUT, "desktop", Some(json!({"version": 1, "preset": "future"})), Some(&csrf)).await;
    assert_eq!((code, &r["error"]), (400, &json!("no layout preset \"future\"")));
    let fixed = json!({"version": 1, "name": "Future", "layout": dock("issues")});
    assert_eq!(layout(&s, Method::PUT, "future", Some(fixed), Some(&csrf)).await.0, 200);
    let fixed = json!({"version": 1, "preset": "future", "layout": dock("issues")});
    assert_eq!(layout(&s, Method::PUT, "desktop", Some(fixed), Some(&csrf)).await.0, 200);
    let v = s.get("/api/board/layouts").await;
    assert_eq!(v["discarded"], json!(["tablet", "watch", "garbled", "nested", "rootless", "shapeless"]));
    assert_eq!(bucket(&v, "desktop")["active"], "future");
}

#[tokio::test]
async fn board_layouts_follow_tailscale_auth_and_csrf() {
    let h = H::build(Vec::new(), tailscale_config(None, false));
    h.tailscale.set_host_login("alice@acme.example");
    let s = start(h).await;
    let csrf = s.csrf();
    let send = |method: Method, login: &str, csrf: Option<&str>| {
        let mut req = s
            .http
            .request(
                method.clone(),
                format!("{}/api/board/layouts{}", s.base, if method == Method::GET { "" } else { "/focus" }),
            )
            .header("Host", TS_HOST)
            .header("Origin", TS_ORIGIN)
            .header("X-Forwarded-Proto", "https")
            .header("Tailscale-User-Login", login);
        if method == Method::PUT {
            req = req.json(&json!({"version": 1, "name": "Focus", "layout": dock("prs")}));
        }
        if let Some(c) = csrf {
            req = req.header("X-Inspan-CSRF", c);
        }
        req.send()
    };
    assert_eq!(send(Method::GET, "ALICE@ACME.EXAMPLE", None).await.unwrap().status(), 200);
    assert_eq!(send(Method::GET, "mallory@acme.example", None).await.unwrap().status(), 403);
    assert_eq!(send(Method::PUT, "alice@acme.example", None).await.unwrap().status(), 403);
    assert_eq!(send(Method::PUT, "mallory@acme.example", Some(&csrf)).await.unwrap().status(), 403);
    assert_eq!(send(Method::PUT, "alice@acme.example", Some(&csrf)).await.unwrap().status(), 201);
    assert_eq!(send(Method::DELETE, "alice@acme.example", None).await.unwrap().status(), 403);
    assert_eq!(send(Method::DELETE, "mallory@acme.example", Some(&csrf)).await.unwrap().status(), 403);
    assert_eq!(send(Method::DELETE, "alice@acme.example", Some(&csrf)).await.unwrap().status(), 200);
}

#[tokio::test]
async fn a_bucket_can_only_follow_a_preset_scoped_to_it_or_to_none() {
    let s = start(H::new()).await;
    let csrf = s.csrf();
    let wide = json!({"version": 1, "name": "Wide", "bucket": "ultrawide", "layout": dock("prs")});
    assert_eq!(layout(&s, Method::PUT, "wide", Some(wide), Some(&csrf)).await.0, 201);
    let follow = json!({"version": 1, "preset": "wide"});
    let (code, r) = layout(&s, Method::PUT, "desktop", Some(follow.clone()), Some(&csrf)).await;
    assert_eq!((code, &r["error"]), (400, &json!("layout preset \"wide\" is for the ultrawide bucket")));
    assert_eq!(layout(&s, Method::PUT, "ultrawide", Some(follow), Some(&csrf)).await.0, 201);
    assert_eq!(bucket(&s.get("/api/board/layouts").await, "ultrawide")["active"], "wide");

    let moved = json!({"version": 1, "name": "Wide", "bucket": "desktop", "layout": dock("prs")});
    assert_eq!(layout(&s, Method::PUT, "wide", Some(moved), Some(&csrf)).await.0, 200);
    assert_eq!(bucket(&s.get("/api/board/layouts").await, "ultrawide")["active"], "stacked-dispatch");
}

#[tokio::test]
async fn an_upgraded_store_keeps_every_saved_bucket_and_opens_the_unset_ones_in_glance() {
    let s = start(H::new()).await;
    let raw = [
        ("bucket", "desktop", json!({"version": 1, "preset": "stacked-dispatch"}).to_string()),
        ("bucket", "ultrawide", json!({"version": 1, "preset": "stacked-dispatch", "layout": dock("prs")}).to_string()),
    ];
    for (kind, id, data) in raw {
        s.h.app.store.board_layout_put(kind, id, &data, T0, |_| Ok::<(), ()>(())).unwrap().unwrap();
    }
    let s = s.restart().await;
    let csrf = s.csrf();
    let v = s.get("/api/board/layouts").await;
    let view = |v: &Value, b: &str| {
        let b = bucket(v, b);
        (b["active"].clone(), b["layout"].clone(), b["updatedAt"].clone())
    };
    assert_eq!(view(&v, "desktop"), (json!("stacked-dispatch"), Value::Null, json!(T0)));
    assert_eq!(view(&v, "ultrawide"), (json!("stacked-dispatch"), dock("prs"), json!(T0)));
    assert_eq!(view(&v, "tablet"), (json!("glance"), Value::Null, Value::Null));
    assert_eq!(view(&v, "phone"), (json!("stacked-dispatch"), Value::Null, Value::Null));

    let reset = json!({"version": 1, "preset": "stacked-dispatch"});
    assert_eq!(layout(&s, Method::PUT, "ultrawide", Some(reset), Some(&csrf)).await.0, 200);
    let pick = json!({"version": 1, "preset": "glance"});
    assert_eq!(layout(&s, Method::PUT, "tablet", Some(pick), Some(&csrf)).await.0, 201);
    let s = s.restart().await;
    let v = s.get("/api/board/layouts").await;
    assert_eq!(view(&v, "desktop"), (json!("stacked-dispatch"), Value::Null, json!(T0)));
    assert_eq!(view(&v, "ultrawide").0, "stacked-dispatch");
    assert_eq!(view(&v, "ultrawide").1, Value::Null);
    assert_eq!(view(&v, "tablet").0, "glance");

    let csrf = s.csrf();
    assert_eq!(layout(&s, Method::DELETE, "desktop", None, Some(&csrf)).await.0, 200);
    assert_eq!(view(&s.get("/api/board/layouts").await, "desktop"), (json!("glance"), Value::Null, Value::Null));
}

const LAYOUTS_FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/web/src/api/fixtures/board-layouts.json");

#[tokio::test]
async fn the_board_and_its_fixture_list_the_same_built_in_presets() {
    let s = start(H::new()).await;
    let v = s.get("/api/board/layouts").await;
    let mut text = serde_json::to_string_pretty(&v).unwrap();
    text.push('\n');
    if std::env::var_os("INSPAN_WRITE_BINDINGS").is_some() {
        std::fs::write(LAYOUTS_FIXTURE, &text).unwrap();
    } else {
        let want = std::fs::read_to_string(LAYOUTS_FIXTURE).unwrap_or_default();
        assert!(
            want == text,
            "web/src/api/fixtures/board-layouts.json no longer matches GET /api/board/layouts; regenerate it with \
             `INSPAN_WRITE_BINDINGS=1 cargo test --test all the_board_and_its_fixture`"
        );
    }
}

#[tokio::test]
async fn a_bucket_follows_the_glance_preset_and_a_preset_saved_as_glance_earlier_keeps_its_name() {
    let s = start(H::new()).await;
    let csrf = s.csrf();
    let (code, r) =
        layout(&s, Method::PUT, "desktop", Some(json!({"version": 1, "preset": "glance"})), Some(&csrf)).await;
    assert_eq!(code, 201, "{r}");
    assert_eq!(bucket(&s.get("/api/board/layouts").await, "desktop")["active"], "glance");

    let mine = json!({"version": 1, "name": "Glance", "layout": dock("prs")}).to_string();
    s.h.app.store.board_layout_put("preset", "glance-mine1", &mine, T0, |_| Ok::<(), ()>(())).unwrap().unwrap();
    let v = s.get("/api/board/layouts").await;
    assert_eq!(v["discarded"], json!([]));
    assert_eq!(v["presets"].as_array().unwrap().last().unwrap()["id"], "glance-mine1");

    let again = json!({"version": 1, "name": "glance", "layout": dock("needs")});
    let (code, r) = layout(&s, Method::PUT, "glance-mine1", Some(again), Some(&csrf)).await;
    assert_eq!(code, 200, "{r}");
    let fresh = json!({"version": 1, "name": "Glance", "layout": dock("prs")});
    let (code, r) = layout(&s, Method::PUT, "other", Some(fresh), Some(&csrf)).await;
    assert_eq!((code, &r["error"]), (409, &json!("a layout preset named \"Glance\" exists")));
}
