use std::collections::{BTreeMap, HashSet};

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::config::Config;
use crate::family::model_family;
use crate::field::{self, invalid};
use crate::pools::{PoolConfig, PoolMember};

pub const MAX_TAGS: usize = 16;
pub const TAG_CAP: usize = 64;

const AGENT_FAMILIES: &[&str] = &["claude", "gpt", "gemini"];
const AGENT_TAGS: &[&str] = &["vision", "local-files"];
const IMAGE_TAGS: &[&str] = &["imagegen", "vision"];
const IMAGE_PREFIXES: &[&str] = &["gpt-image", "chatgpt-image"];
const TEXT_TO_IMAGE_TAGS: &[&str] = &["imagegen"];
const TEXT_TO_IMAGE_PREFIXES: &[&str] = &["dall-e", "imagen-"];
const GEMINI_IMAGE_SUFFIXES: &[&str] = &["preview", "generation", "exp"];
const TEXT_ONLY_PREFIXES: &[&str] = &["o1-mini", "o1-preview", "o3-mini"];
const TEXT_ONLY_TAGS: &[&str] = &["local-files"];

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CapabilityConfig {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub models: BTreeMap<String, Vec<String>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub families: BTreeMap<String, Vec<String>>,
}

impl CapabilityConfig {
    pub fn is_empty(&self) -> bool {
        self.models.is_empty() && self.families.is_empty()
    }

    pub fn validate(&self) -> Result<()> {
        for (kind, map) in [("models", &self.models), ("families", &self.families)] {
            let mut seen = HashSet::new();
            for (key, tags) in map {
                let at = field::display(&["capabilities", kind, key]);
                if key.trim().is_empty() {
                    return Err(invalid(at, format!("capabilities.{kind}: a key must name a model or family")));
                }
                if !seen.insert(key.trim().to_ascii_lowercase()) {
                    return Err(invalid(
                        at,
                        format!("capabilities.{kind}: {key:?} is listed twice (keys ignore case)"),
                    ));
                }
                if let Some(why) = tags_problem(tags) {
                    return Err(invalid(at, format!("capabilities.{kind}.{key}: {why}")));
                }
            }
        }
        Ok(())
    }
}

pub fn tag_ok(tag: &str) -> bool {
    let mut chars = tag.chars();
    let Some(first) = chars.next() else { return false };
    tag.len() <= TAG_CAP
        && first.is_ascii_alphanumeric()
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

pub fn tags_problem(tags: &[String]) -> Option<String> {
    if tags.len() > MAX_TAGS {
        return Some(format!("lists {} capability tags; at most {MAX_TAGS}", tags.len()));
    }
    let mut seen = HashSet::new();
    for t in tags {
        if !tag_ok(t) {
            return Some(format!(
                "{t:?} is not a capability tag (letters, digits, `-`, `_`, `.`, at most {TAG_CAP} characters)"
            ));
        }
        if !seen.insert(t.to_ascii_lowercase()) {
            return Some(format!("lists the tag {t:?} twice"));
        }
    }
    None
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tags {
    pub tags: Vec<String>,
    pub from: String,
}

impl Tags {
    fn new(tags: &[impl AsRef<str>], from: String) -> Tags {
        Tags { tags: tags.iter().map(|t| t.as_ref().to_ascii_lowercase()).collect(), from }
    }

    pub fn missing(&self, needs: &[String]) -> Vec<String> {
        needs.iter().filter(|n| !self.tags.iter().any(|t| t.eq_ignore_ascii_case(n))).cloned().collect()
    }

    fn has_text(&self) -> String {
        if self.tags.is_empty() { "no capability tags".into() } else { format!("tags {}", self.tags.join(", ")) }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Tagger {
    config: CapabilityConfig,
    pools: Option<BTreeMap<String, PoolConfig>>,
}

fn model_name(model: &str) -> String {
    let lower = model.trim().to_ascii_lowercase();
    lower.rsplit('/').next().unwrap_or(&lower).to_string()
}

fn is_gemini_image(name: &str) -> bool {
    let Some(rest) = name.strip_prefix("gemini-") else { return false };
    let mut tokens = rest.split('-').skip_while(|t| *t != "image");
    tokens.next().is_some()
        && tokens.all(|t| GEMINI_IMAGE_SUFFIXES.contains(&t) || t.chars().all(|c| c.is_ascii_digit() || c == '.'))
}

fn is_image_model(model: &str) -> bool {
    let name = model_name(model);
    is_gemini_image(&name) || IMAGE_PREFIXES.iter().any(|p| name.starts_with(p))
}

fn is_text_to_image(model: &str) -> bool {
    let name = model_name(model);
    TEXT_TO_IMAGE_PREFIXES.iter().any(|p| name.starts_with(p)) || name == "imagen"
}

fn is_text_only(model: &str) -> bool {
    let name = model_name(model);
    TEXT_ONLY_PREFIXES.iter().any(|p| name.starts_with(p))
}

impl Tagger {
    pub fn new(config: &Config) -> Tagger {
        Tagger { config: config.capabilities.clone(), pools: Some(config.pools.clone()) }
    }

    pub(crate) fn missing_pool(&self, name: &str) -> bool {
        self.pools.as_ref().is_some_and(|pools| !pools.contains_key(name))
    }

    fn user_model(&self, model: &str) -> Option<(&String, &Vec<String>)> {
        let key = |k: &String| k.trim().to_ascii_lowercase();
        let full = model.trim().to_ascii_lowercase();
        let name = model_name(model);
        let models = &self.config.models;
        models.iter().find(|(k, _)| key(k) == full).or_else(|| models.iter().find(|(k, _)| key(k) == name))
    }

    pub fn of_model(&self, model: &str) -> Tags {
        if let Some((key, tags)) = self.user_model(model) {
            return Tags::new(tags, format!("config capabilities.models.{key}"));
        }
        if is_image_model(model) {
            return Tags::new(IMAGE_TAGS, "built in for image models".into());
        }
        if is_text_to_image(model) {
            return Tags::new(TEXT_TO_IMAGE_TAGS, "built in for text-to-image models".into());
        }
        if is_text_only(model) {
            return Tags::new(TEXT_ONLY_TAGS, "built in for text-only models".into());
        }
        let family = model_family(model);
        if let Some(f) = family
            && let Some((key, tags)) = self.config.families.iter().find(|(k, _)| k.trim().eq_ignore_ascii_case(f))
        {
            return Tags::new(tags, format!("config capabilities.families.{key}"));
        }
        match family.filter(|f| AGENT_FAMILIES.contains(f)) {
            Some(f) => Tags::new(AGENT_TAGS, format!("built in for the {f} family")),
            None => Tags::new(&[] as &[&str], "no tags configured or built in".into()),
        }
    }

    pub fn of_member(&self, pool: &PoolConfig, m: &PoolMember) -> Tags {
        match &m.capabilities {
            Some(tags) => Tags::new(tags, format!("member {}'s capabilities", m.instance_id)),
            None => self.of_model(pool.model_of(m)),
        }
    }

    pub fn lacks(&self, spec: &Value, needs: &[String]) -> Option<(Vec<String>, String)> {
        if needs.is_empty() {
            return None;
        }
        if let Some(name) = spec["pool"].as_str() {
            let pool = self.pools.as_ref()?.get(name)?;
            if pool.members.iter().any(|m| self.of_member(pool, m).missing(needs).is_empty()) {
                return None;
            }
            let all: Vec<String> = needs.to_vec();
            return Some((all, format!("no member of pool {name} has {}", needs.join(", "))));
        }
        let model = spec["model"].as_str()?;
        let tags = self.of_model(model);
        let miss = tags.missing(needs);
        if miss.is_empty() {
            return None;
        }
        let why = format!("{model} lacks {} (it has {}, {})", miss.join(", "), tags.has_text(), tags.from);
        Some((miss, why))
    }
}

pub fn needs_of(role: &Value) -> Vec<String> {
    role["needs"].as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from).collect()
}

pub fn mark_needs(entry: &mut Value, side: &str, needs: &[String], tagger: &Tagger) {
    if needs.is_empty() || !entry.is_object() {
        return;
    }
    if let Some(chain) = entry["chain"].as_array_mut() {
        for c in chain.iter_mut() {
            if let Some((miss, why)) = tagger.lacks(&c["spec"], needs) {
                c["lacks"] = json!(miss);
                if c["problem"].is_null() {
                    c["problem"] = json!(why);
                }
            }
        }
        return;
    }
    let found = match &entry["spec"] {
        Value::Null if side == crate::slots::REVIEWER_ROLE => {
            let why = format!(
                "models.reviewer is unset, so the review skill's own default runs, and inspan cannot tell whether it has {}",
                needs.join(", ")
            );
            Some((needs.to_vec(), why))
        }
        Value::Null => tagger.lacks(&json!({"model": crate::slots::DEFAULT_MODEL}), needs),
        spec => tagger.lacks(spec, needs),
    };
    if let Some((miss, why)) = found {
        entry["lacks"] = json!(miss);
        entry["needsProblem"] = json!(format!("needs {}: {why}", needs.join(", ")));
        entry["problem"] = entry["needsProblem"].clone();
    }
}

pub fn open_pools(entry: &Value) -> Vec<String> {
    let targets: Vec<&Value> = match entry["chain"].as_array() {
        Some(chain) => chain.iter().collect(),
        None => vec![entry],
    };
    targets
        .into_iter()
        .filter(|t| t["problem"].is_null())
        .filter_map(|t| t["spec"]["pool"].as_str())
        .map(String::from)
        .collect()
}

pub fn mark_unready(entry: &mut Value, needs: &[String], unready: &dyn Fn(&str) -> Option<String>) {
    let single = !entry["chain"].is_array();
    let targets: Vec<&mut Value> = match entry["chain"].as_array_mut() {
        Some(chain) => chain.iter_mut().collect(),
        None => vec![entry],
    };
    for t in targets {
        let Some(why) = t["spec"]["pool"].as_str().filter(|_| t["problem"].is_null()).and_then(unready) else {
            continue;
        };
        t["lacks"] = json!(needs);
        t["problem"] = json!(why);
        if single {
            t["needsProblem"] = json!(format!("needs {}: {why}", needs.join(", ")));
        }
    }
}

pub fn unmet(entry: &Value, side: &str, needs: &[String], tagger: &Tagger) -> Option<String> {
    let mut e = entry.clone();
    mark_needs(&mut e, side, needs, tagger);
    if let Some(p) = e["needsProblem"].as_str() {
        return Some(p.to_string());
    }
    let chain = e["chain"].as_array()?;
    if chain.is_empty() || !chain.iter().all(|c| c["lacks"].is_array()) {
        return None;
    }
    let each: Vec<String> =
        chain.iter().enumerate().map(|(i, c)| format!("[{i}] {}", c["problem"].as_str().unwrap_or_default())).collect();
    Some(format!("needs {}: every entry lacks one: {}", needs.join(", "), each.join("; ")))
}

pub fn settle_needs(entry: &mut Value, needs: &[String]) {
    if needs.is_empty() || !entry.is_object() {
        return;
    }
    if !entry["needsProblem"].is_null() {
        entry["problem"] = entry["needsProblem"].clone();
        return;
    }
    let Some(chain) = entry["chain"].as_array() else { return };
    let unmet = chain.iter().any(|c| c["lacks"].is_array());
    if !entry["chosen"].is_null() || !unmet {
        return;
    }
    let problem = entry["problem"].as_str().unwrap_or("no list entry can run");
    entry["needsProblem"] = json!(format!("needs {}: {problem}", needs.join(", ")));
}

pub fn needs_selection(out: &mut Value, needs: &[String]) {
    if !out["needsProblem"].is_null() {
        out["modelSelection"] = Value::Null;
        return;
    }
    let sel = &mut out["modelSelection"];
    let Some(pool) = sel["pool"].as_str().map(String::from) else { return };
    if needs.is_empty() {
        return;
    }
    sel["needs"] = json!(needs);
    let mut args = format!("pool: {pool:?}");
    for k in ["avoidFamily", "avoidFamilies", "avoidDriver", "avoidDrivers", "needs"] {
        if !sel[k].is_null() {
            args.push_str(&format!(", {k}: {}", sel[k]));
        }
    }
    sel["pick"] = json!(format!("wf.pick({{ {args} }}) gives the modelSelection"));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tagger(cfg: Value) -> Tagger {
        Tagger::new(&Config::from_value(cfg).expect("valid config"))
    }

    #[test]
    fn built_in_tags_come_from_the_family_and_image_ids() {
        let t = Tagger::default();
        assert_eq!(t.of_model("claude-sonnet-5-5").tags, ["vision", "local-files"]);
        assert_eq!(t.of_model("gpt-image-2").tags, ["imagegen", "vision"]);
        assert_eq!(t.of_model("openai/dall-e-3").tags, ["imagegen"]);
        assert_eq!(t.of_model("imagen-4.0-generate-001").tags, ["imagegen"]);
        assert!(t.of_model("qwen3-coder").tags.is_empty());
        for gemini in
            ["gemini-2.5-flash-image", "gemini-3-pro-image-preview", "gemini-2.0-flash-preview-image-generation"]
        {
            assert_eq!(t.of_model(gemini).tags, ["imagegen", "vision"], "{gemini}");
        }
        assert_eq!(t.of_model("o3-mini").tags, ["local-files"]);
        for not_a_generator in [
            "imagenet-classifier",
            "clip-image-encoder",
            "Salesforce/blip-image-captioning-base",
            "gemma-3-image-encoder",
            "gemini-image-captioner",
            "gemini-2.5-flash-image-captioner",
        ] {
            assert!(!t.of_model(not_a_generator).tags.contains(&"imagegen".to_string()), "{not_a_generator}");
        }
    }

    #[test]
    fn a_full_model_id_wins_over_its_bare_name() {
        let t = tagger(json!({"capabilities": {"models": {"shared-model": ["imagegen"], "vendor/shared-model": []}}}));
        assert!(t.of_model("vendor/shared-model").tags.is_empty());
        assert_eq!(t.of_model("other/shared-model").tags, ["imagegen"]);
    }

    #[test]
    fn config_overrides_a_model_before_a_family() {
        let t = tagger(json!({"capabilities": {
            "models": {"claude-haiku-5-5": ["local-files"]},
            "families": {"claude": ["vision"], "qwen": ["vision", "local-files"]}
        }}));
        assert_eq!(t.of_model("claude-haiku-5-5").tags, ["local-files"]);
        assert_eq!(t.of_model("claude-opus-5-5").tags, ["vision"]);
        assert_eq!(t.of_model("qwen3-vl").tags, ["vision", "local-files"]);
        assert_eq!(t.of_model("gpt-image-2").tags, ["imagegen", "vision"]);
    }

    #[test]
    fn a_pool_meets_needs_when_one_member_does() {
        let t = tagger(json!({"pools": {"art": {"mixed": true, "members": [
            {"instanceId": "codex", "model": "gpt-6"},
            {"instanceId": "codex2", "model": "gpt-6", "capabilities": ["imagegen"]}
        ]}}}));
        let needs = vec!["imagegen".to_string()];
        assert_eq!(t.lacks(&json!({"pool": "art"}), &needs), None);
        let none = tagger(
            json!({"pools": {"art": {"driver": "codex", "model": "gpt-6", "members": [{"instanceId": "codex"}]}}}),
        );
        assert_eq!(
            none.lacks(&json!({"pool": "art"}), &needs).map(|(_, w)| w),
            Some("no member of pool art has imagegen".into())
        );
    }

    #[test]
    fn bad_tags_are_refused() {
        for bad in [
            json!({"capabilities": {"models": {"x": ["no spaces"]}}}),
            json!({"capabilities": {"families": {"claude": ["vision", "Vision"]}}}),
            json!({"capabilities": {"models": {" ": ["vision"]}}}),
            json!({"capabilities": {"other": {}}}),
            json!({"capabilities": {"models": {"GPT-6": ["vision"], "gpt-6": []}}}),
            json!({"pools": {"p": {"driver": "codex", "model": "gpt-6", "members": [{"instanceId": "a", "capabilities": ["-x"]}]}}}),
        ] {
            assert!(Config::from_value(bad.clone()).is_err(), "{bad}");
        }
    }
}
