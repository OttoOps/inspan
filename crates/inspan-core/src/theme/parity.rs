use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::builtins::{BUILTIN_IDS, BUILTIN_THEMES};
use super::lossy::from_slice;
use super::resolve::{CheckedTheme, Rejected, check_theme};
use super::theme_css;

const FIXTURE: &str = include_str!("../../../../web/src/theme/parity.json");

fn norm(v: &Value) -> Value {
    match v {
        Value::Number(n) => json!(n.as_f64().unwrap()),
        Value::Array(a) => Value::Array(a.iter().map(norm).collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, v)| (k.clone(), norm(v))).collect()),
        other => other.clone(),
    }
}

fn sha256(text: &str) -> String {
    Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

fn check_json(check: &Result<CheckedTheme, Rejected>) -> Value {
    match check {
        Ok(CheckedTheme { file, theme }) => {
            json!({"ok": true, "file": file, "cssSha256": sha256(&theme_css(Some(&theme.light), Some(&theme.dark)))})
        }
        Err(Rejected { problems, refusals }) => json!({"ok": false, "problems": problems, "refusals": refusals}),
    }
}

fn fixture() -> (Value, Vec<String>) {
    let decoded = from_slice(FIXTURE.as_bytes(), |p| p.starts_with("/cases/")).unwrap();
    (decoded.value, decoded.lone_surrogates)
}

fn lone_under(lone: &[String], prefix: &str) -> Vec<String> {
    lone.iter()
        .filter_map(|p| p.strip_prefix(prefix).filter(|rest| rest.starts_with('/')))
        .map(str::to_string)
        .collect()
}

#[test]
fn built_in_themes_match_the_board() {
    let (want, _) = fixture();
    let want = want["builtins"].as_array().unwrap();
    assert_eq!(want.len(), BUILTIN_THEMES.len());
    for (w, have) in want.iter().zip(BUILTIN_THEMES.iter()) {
        assert_eq!((w["id"].as_str().unwrap(), w["name"].as_str().unwrap()), (have.id.as_str(), have.name.as_str()));
        let css = theme_css(Some(&have.theme.light), Some(&have.theme.dark));
        assert_eq!(css, w["css"].as_str().unwrap(), "{}", have.id);
    }
}

#[test]
fn theme_ids_follow_the_board_validator() {
    let (f, _) = fixture();
    let raw = json!({"version": 1, "name": "Parity", "appearance": "dark", "canvas": "#0e141b", "accent": "#4ea1e8"});
    for case in f["ids"].as_array().unwrap() {
        let id = case["id"].as_str().unwrap();
        let have = match check_theme(id, &raw, &[], &BUILTIN_IDS) {
            Ok(_) => json!({"id": id, "ok": true, "problems": []}),
            Err(Rejected { problems, .. }) => json!({"id": id, "ok": false, "problems": problems}),
        };
        assert_eq!(have, *case, "{id}");
    }
}

#[test]
fn theme_checks_match_the_board_case_for_case() {
    let (f, lone) = fixture();
    let mut wrong = Vec::new();
    for (i, case) in f["cases"].as_array().unwrap().iter().enumerate() {
        let check = check_theme("parity", &case["raw"], &lone_under(&lone, &format!("/cases/{i}/raw")), &BUILTIN_IDS);
        let have = norm(&check_json(&check));
        if have != norm(&case["check"]) {
            let css = match &check {
                Ok(CheckedTheme { theme, .. }) => theme_css(Some(&theme.light), Some(&theme.dark)),
                Err(_) => String::new(),
            };
            wrong.push(format!("{}\n  want {}\n  have {have}\n{css}", case["raw"], case["check"]));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {} cases differ:\n{}",
        wrong.len(),
        f["cases"].as_array().unwrap().len(),
        wrong.join("\n")
    );
}
