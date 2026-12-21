use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::color::{is_color, js_len, parse_color};
use super::gate::OPAQUE_ROLES;
use super::generate::is_dark_canvas;
use super::roles::{Appearance, is_role};

pub const THEME_VERSION: u32 = 1;
pub const ID_MAX: usize = 48;
pub const NAME_MAX: usize = 48;
pub const LABEL_MAX: usize = 120;
pub const ILL_FORMED: &str = "has a broken character (an unpaired surrogate)";
pub const TEXT_FIELDS: [&str; 3] = ["/name", "/source/label", "/source/pack/palette"];
pub const MODE_IDS: [&str; 4] = ["system", "light", "dark", "t3-code"];
pub const PACK_KIND: &str = "openvsx";
pub const SOURCE_KINDS: [&str; 8] = ["custom", "board", "vscode", "openvsx", "base16", "base24", "t3-code", "ai"];

pub type RoleColors = std::collections::BTreeMap<String, String>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct ThemeVariant {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub canvas: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub accent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub colors: Option<RoleColors>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct ThemeVariants {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub light: Option<ThemeVariant>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub dark: Option<ThemeVariant>,
}

impl ThemeVariants {
    pub fn get(&self, mode: Appearance) -> Option<&ThemeVariant> {
        match mode {
            Appearance::Light => self.light.as_ref(),
            Appearance::Dark => self.dark.as_ref(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct ThemeSource {
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub pack: Option<ThemePack>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct ThemePack {
    pub extension: String,
    pub version: String,
    pub palette: String,
}

fn openvsx_part(s: &str, dot: bool) -> bool {
    (1..=128).contains(&s.len())
        && s.as_bytes()[0].is_ascii_alphanumeric()
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || (dot && b == b'.'))
        && !s.contains("..")
}

pub fn is_namespace(s: &str) -> bool {
    openvsx_part(s, false)
}

pub fn is_extension_name(s: &str) -> bool {
    openvsx_part(s, true)
}

pub fn is_extension_id(s: &str) -> bool {
    s.split_once('.').is_some_and(|(namespace, name)| is_namespace(namespace) && is_extension_name(name))
}

pub fn is_extension_version(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.as_bytes()[0].is_ascii_digit()
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+'))
        && !s.contains("..")
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct ThemeFile {
    pub version: u32,
    pub name: String,
    pub appearance: Appearance,
    pub canvas: String,
    pub accent: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub colors: Option<RoleColors>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub variants: Option<ThemeVariants>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub source: Option<ThemeSource>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Problem {
    pub path: String,
    pub message: String,
}

fn problem(path: impl Into<String>, message: impl Into<String>) -> Problem {
    Problem { path: path.into(), message: message.into() }
}

fn id_shape(id: &str) -> bool {
    let b = id.as_bytes();
    let head = |c: &u8| c.is_ascii_lowercase() || c.is_ascii_digit();
    !b.is_empty() && b.len() <= ID_MAX && head(&b[0]) && b[1..].iter().all(|c| head(c) || *c == b'-')
}

pub fn validate_theme_id(id: &str, builtin_ids: &[&str]) -> Option<Problem> {
    if !id_shape(id) {
        return Some(problem("id", "id must match [a-z0-9][a-z0-9-]{0,47}"));
    }
    if MODE_IDS.contains(&id) || builtin_ids.contains(&id) {
        return Some(problem("id", format!("id \"{id}\" is reserved")));
    }
    None
}

fn unknown_keys(value: &Map<String, Value>, allowed: &[&str], path: &str, problems: &mut Vec<Problem>) {
    for key in value.keys() {
        if !allowed.contains(&key.as_str()) {
            let at = if path.is_empty() { key.clone() } else { format!("{path}.{key}") };
            problems.push(problem(at, "is not a theme field; a theme sets colors only"));
        }
    }
}

fn color_field(value: Option<&Value>, path: &str, problems: &mut Vec<Problem>, opaque: bool) -> Option<String> {
    let Some(text) = value.and_then(Value::as_str).filter(|s| is_color(s)) else {
        problems.push(problem(path, "must be a hex or rgb() color"));
        return None;
    };
    if opaque && parse_color(text).is_some_and(|c| c.a < 1.0) {
        problems.push(problem(path, "must be opaque"));
        return None;
    }
    Some(text.to_string())
}

fn colors_field(value: Option<&Value>, path: &str, problems: &mut Vec<Problem>) -> Option<RoleColors> {
    let value = value?;
    let Some(map) = value.as_object() else {
        problems.push(problem(path, "must be an object of role colors"));
        return None;
    };
    let mut out = RoleColors::new();
    for (role, color) in map {
        let at = format!("{path}.{role}");
        if !is_role(role) {
            problems.push(problem(at, "is not a theme role"));
            continue;
        }
        if let Some(c) = color_field(Some(color), &at, problems, OPAQUE_ROLES.contains(&role.as_str())) {
            out.insert(role.clone(), c);
        }
    }
    Some(out)
}

fn variant_field(value: &Value, path: &str, problems: &mut Vec<Problem>) -> Option<ThemeVariant> {
    let Some(map) = value.as_object() else {
        problems.push(problem(path, "must be an object"));
        return None;
    };
    unknown_keys(map, &["canvas", "accent", "colors"], path, problems);
    let canvas = map.get("canvas").and_then(|v| color_field(Some(v), &format!("{path}.canvas"), problems, true));
    let accent = map.get("accent").and_then(|v| color_field(Some(v), &format!("{path}.accent"), problems, false));
    let colors = colors_field(map.get("colors"), &format!("{path}.colors"), problems);
    Some(ThemeVariant { canvas, accent, colors })
}

fn pack_field(
    value: &Value,
    kind: Option<&str>,
    ill_formed: &impl Fn(&str) -> bool,
    problems: &mut Vec<Problem>,
) -> Option<ThemePack> {
    let Some(map) = value.as_object() else {
        problems.push(problem("source.pack", "must be an object"));
        return None;
    };
    if kind.is_some_and(|k| k != PACK_KIND) {
        problems.push(problem("source.pack", format!("belongs only to a source of kind {PACK_KIND}")));
    }
    unknown_keys(map, &["extension", "version", "palette"], "source.pack", problems);
    let extension = map.get("extension").and_then(Value::as_str).filter(|s| is_extension_id(s));
    if extension.is_none() {
        problems.push(problem("source.pack.extension", "must be an Open VSX extension id, namespace.name"));
    }
    let version = map.get("version").and_then(Value::as_str).filter(|s| is_extension_version(s));
    if version.is_none() {
        problems.push(problem("source.pack.version", "must be an Open VSX extension version"));
    }
    let palette = map.get("palette").and_then(Value::as_str).filter(|s| (1..=LABEL_MAX).contains(&js_len(s)));
    if palette.is_none() {
        problems.push(problem("source.pack.palette", format!("must be 1 to {LABEL_MAX} characters")));
    } else if ill_formed("/source/pack/palette") {
        problems.push(problem("source.pack.palette", ILL_FORMED));
    }
    Some(ThemePack { extension: extension?.to_string(), version: version?.to_string(), palette: palette?.to_string() })
}

fn js_trim(s: &str) -> &str {
    let space = |c: char| {
        matches!(
            c,
            '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
                ..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}'
        )
    };
    s.trim_matches(space)
}

fn reads(canvas: &str) -> Appearance {
    if parse_color(canvas).is_some_and(is_dark_canvas) { Appearance::Dark } else { Appearance::Light }
}

pub fn validate_theme_file(raw: &Value, lone_surrogates: &[String]) -> Result<ThemeFile, Vec<Problem>> {
    let ill_formed = |pointer: &str| lone_surrogates.iter().any(|p| p == pointer);
    let mut problems = Vec::new();
    let Some(obj) = raw.as_object() else {
        return Err(vec![problem("", "a theme must be a JSON object")]);
    };
    unknown_keys(
        obj,
        &["version", "name", "appearance", "canvas", "accent", "colors", "variants", "source"],
        "",
        &mut problems,
    );
    if obj.get("version").and_then(Value::as_f64) != Some(f64::from(THEME_VERSION)) {
        problems.push(problem("version", format!("must be {THEME_VERSION}")));
    }
    let name = obj.get("name").and_then(Value::as_str).map(js_trim).unwrap_or("");
    if !(1..=NAME_MAX).contains(&js_len(name)) {
        problems.push(problem("name", format!("must be 1 to {NAME_MAX} characters")));
    } else if ill_formed("/name") {
        problems.push(problem("name", ILL_FORMED));
    }
    let appearance = obj.get("appearance").and_then(Value::as_str).and_then(Appearance::parse);
    if appearance.is_none() {
        problems.push(problem("appearance", "must be \"light\" or \"dark\""));
    }
    let canvas = color_field(obj.get("canvas"), "canvas", &mut problems, true);
    let accent = color_field(obj.get("accent"), "accent", &mut problems, false);
    let colors = colors_field(obj.get("colors"), "colors", &mut problems);

    let mut variants = None;
    if let Some(v) = obj.get("variants") {
        match v.as_object() {
            None => problems.push(problem("variants", "must be an object")),
            Some(map) => {
                unknown_keys(map, &["light", "dark"], "variants", &mut problems);
                let mut out = ThemeVariants::default();
                for mode in [Appearance::Light, Appearance::Dark] {
                    let Some(v) = map.get(mode.name()) else { continue };
                    let path = format!("variants.{}", mode.name());
                    if Some(mode) == appearance {
                        let m = mode.name();
                        problems.push(problem(
                            path,
                            format!("repeats the theme's own appearance; put {m} colors at the top level"),
                        ));
                        continue;
                    }
                    let checked = variant_field(v, &path, &mut problems);
                    match mode {
                        Appearance::Light => out.light = checked,
                        Appearance::Dark => out.dark = checked,
                    }
                }
                variants = Some(out);
            }
        }
    }

    let mut source = None;
    if let Some(v) = obj.get("source") {
        match v.as_object() {
            None => problems.push(problem("source", "must be an object")),
            Some(map) => {
                unknown_keys(map, &["kind", "label", "pack"], "source", &mut problems);
                let kind = map.get("kind").and_then(Value::as_str).filter(|k| SOURCE_KINDS.contains(k));
                if kind.is_none() {
                    problems.push(problem("source.kind", format!("must be one of {}", SOURCE_KINDS.join(", "))));
                }
                let label = map.get("label");
                if label.is_some_and(|l| l.as_str().is_none_or(|s| !(1..=LABEL_MAX).contains(&js_len(s)))) {
                    problems.push(problem("source.label", format!("must be 1 to {LABEL_MAX} characters")));
                } else if ill_formed("/source/label") {
                    problems.push(problem("source.label", ILL_FORMED));
                }
                let pack = map.get("pack").and_then(|p| pack_field(p, kind, &ill_formed, &mut problems));
                source = Some(ThemeSource {
                    kind: kind.unwrap_or_default().to_string(),
                    label: label.and_then(Value::as_str).map(str::to_string),
                    pack,
                });
            }
        }
    }

    if let (Some(c), Some(a)) = (&canvas, appearance)
        && reads(c) != a
    {
        problems.push(problem("canvas", format!("reads as {}, but appearance is {}", reads(c).name(), a.name())));
    }
    for mode in [Appearance::Light, Appearance::Dark] {
        if let Some(c) = variants.as_ref().and_then(|v: &ThemeVariants| v.get(mode)).and_then(|v| v.canvas.as_ref())
            && reads(c) != mode
        {
            problems.push(problem(
                format!("variants.{}.canvas", mode.name()),
                format!("reads as {}, but this is the {} variant", reads(c).name(), mode.name()),
            ));
        }
    }

    match (canvas, accent, appearance) {
        (Some(canvas), Some(accent), Some(appearance)) if problems.is_empty() => Ok(ThemeFile {
            version: THEME_VERSION,
            name: name.to_string(),
            appearance,
            canvas,
            accent,
            colors,
            variants,
            source,
        }),
        _ => Err(problems),
    }
}
