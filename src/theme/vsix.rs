use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Cursor, Read};

use serde::Serialize;
use serde_json::{Map, Value};
use zip::ZipArchive;

mod limits;
use limits::Limit;
pub use limits::{MAX_RATIO, MAX_UNCOMPRESSED};

pub const MAX_ENTRIES: usize = 5_000;
pub const MAX_FILE: u64 = 256 * 1024;
pub const MAX_THEMES: usize = 40;
pub const MAX_INCLUDE_DEPTH: usize = 8;
const MAX_FILES_READ: usize = 320;
const MAX_LABEL: usize = 128;
const ROOT: &str = "extension/";

pub const COLOR_KEYS: &[&str] = &[
    "editor.background",
    "editorPane.background",
    "focusBorder",
    "button.background",
    "textLink.foreground",
    "activityBarBadge.background",
    "progressBar.background",
    "badge.background",
    "editor.foreground",
    "foreground",
    "descriptionForeground",
    "disabledForeground",
    "editorWidget.background",
    "dropdown.background",
    "menu.background",
    "quickInput.background",
    "panel.border",
    "editorGroup.border",
    "contrastBorder",
    "textCodeBlock.background",
    "list.activeSelectionBackground",
    "list.hoverBackground",
    "editorError.foreground",
    "errorForeground",
    "terminal.ansiRed",
    "editorWarning.foreground",
    "list.warningForeground",
    "terminal.ansiYellow",
    "terminal.ansiGreen",
    "gitDecoration.addedResourceForeground",
];

const UI_THEMES: &[&str] = &["vs", "vs-dark", "hc-black", "hc-light"];
const THEME_TYPES: &[&str] = &["dark", "light", "hc", "hcDark", "hcLight"];

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct VscodeThemeJson {
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub name: Option<String>,
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub kind: Option<String>,
    pub colors: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct VsixTheme {
    pub label: String,
    pub ui_theme: String,
    pub theme: VscodeThemeJson,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Packaged {
    pub publisher: String,
    pub name: String,
    pub version: String,
    pub license: Option<String>,
    pub themes: Vec<VsixTheme>,
}

pub struct Vsix<'a> {
    zip: ZipArchive<Cursor<&'a [u8]>>,
    names: HashMap<String, usize>,
    reads: usize,
}

impl<'a> Vsix<'a> {
    pub fn open(bytes: &'a [u8]) -> Result<Vsix<'a>, String> {
        let mut zip =
            ZipArchive::new(Cursor::new(bytes)).map_err(|e| format!("the VSIX is not a readable ZIP: {e}"))?;
        if zip.has_duplicate_names() {
            return Err("the VSIX holds the same entry name twice".into());
        }
        if zip.len() > MAX_ENTRIES {
            return Err(format!("the VSIX has {} entries, over the limit of {MAX_ENTRIES}", zip.len()));
        }
        let mut names = HashMap::new();
        let mut total: u64 = 0;
        for i in 0..zip.len() {
            let entry = zip.by_index_raw(i).map_err(|e| format!("the VSIX entry {i} cannot be read: {e}"))?;
            let name = entry.name().map_err(|e| format!("the VSIX entry {i} has an unreadable name: {e}"))?.to_string();
            total = match limits::add_entry(total, entry.size(), entry.compressed_size()) {
                Ok(next) => next,
                Err(Limit::Uncompressed) => {
                    return Err(format!("the VSIX unpacks to over {} MiB", MAX_UNCOMPRESSED / (1024 * 1024)));
                }
                Err(Limit::Ratio) => {
                    return Err(format!("the VSIX entry {name} compresses over the ratio limit of {MAX_RATIO}"));
                }
            };
            if names.insert(name.clone(), i).is_some() {
                return Err(format!("the VSIX holds {name} twice"));
            }
        }
        Ok(Vsix { zip, names, reads: 0 })
    }

    pub fn has(&self, path: &str) -> bool {
        self.names.contains_key(path)
    }

    pub fn read(&mut self, path: &str) -> Result<Vec<u8>, String> {
        self.reads += 1;
        if self.reads > MAX_FILES_READ {
            return Err(format!("the extension needs more than {MAX_FILES_READ} files read"));
        }
        let Some(&i) = self.names.get(path) else { return Err(format!("the VSIX has no {path}")) };
        let entry = self.zip.by_index(i).map_err(|e| format!("{path} cannot be read from the VSIX: {e}"))?;
        if entry.size() > MAX_FILE {
            return Err(format!("{path} is over the {} KiB file limit", MAX_FILE / 1024));
        }
        let mut out = Vec::new();
        entry.take(MAX_FILE + 1).read_to_end(&mut out).map_err(|e| format!("{path} cannot be unpacked: {e}"))?;
        if out.len() as u64 > MAX_FILE {
            return Err(format!("{path} is over the {} KiB file limit", MAX_FILE / 1024));
        }
        Ok(out)
    }

    fn json(&mut self, path: &str) -> Result<Value, String> {
        let bytes = self.read(path)?;
        let text = std::str::from_utf8(&bytes).map_err(|_| format!("{path} is not UTF-8"))?;
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        serde_json::from_str(&jsonc_to_json(text)).map_err(|e| format!("{path} is not valid JSON: {e}"))
    }
}

pub fn read_extension(bytes: &[u8]) -> Result<Packaged, String> {
    let mut vsix = Vsix::open(bytes)?;
    let manifest = vsix.json("extension/package.json")?;
    let field = |key: &str| manifest.get(key).and_then(Value::as_str).map(str::to_string);
    let (Some(publisher), Some(name), Some(version)) = (field("publisher"), field("name"), field("version")) else {
        return Err("the packaged package.json lacks publisher, name or version".into());
    };
    let license = field("license");
    let entries = manifest
        .pointer("/contributes/themes")
        .and_then(Value::as_array)
        .ok_or("the extension contributes no color themes")?;
    if entries.is_empty() {
        return Err("the extension contributes no color themes".into());
    }
    if entries.len() > MAX_THEMES {
        return Err(format!("the extension contributes {} themes, over the limit of {MAX_THEMES}", entries.len()));
    }
    let nls =
        if vsix.has("extension/package.nls.json") { vsix.json("extension/package.nls.json")? } else { Value::Null };
    let mut themes = Vec::with_capacity(entries.len());
    for (i, entry) in entries.iter().enumerate() {
        let rel = entry.get("path").and_then(Value::as_str).ok_or(format!("theme {i} has no path"))?;
        let path = resolve(ROOT, rel).ok_or(format!("theme {i} has a path outside the extension: {rel}"))?;
        let file = load(&mut vsix, &path, 0, &mut HashSet::new())?;
        let theme = sanitize(&file);
        if !CANVAS_KEYS.iter().find_map(|k| theme.colors.get(*k)).is_some_and(|c| is_opaque(c)) {
            return Err(format!("theme {rel} has no opaque editor.background, which the board needs as its canvas"));
        }
        let label = entry
            .get("label")
            .and_then(Value::as_str)
            .and_then(|l| localize(l, &nls))
            .or_else(|| theme.name.clone())
            .unwrap_or_else(|| stem(&path));
        let ui_theme = match entry.get("uiTheme").and_then(Value::as_str) {
            Some(u) if UI_THEMES.contains(&u) => u.to_string(),
            other => return Err(format!("theme {i} has an unknown uiTheme {other:?}")),
        };
        themes.push(VsixTheme { label, ui_theme, theme });
    }
    Ok(Packaged { publisher, name, version, license, themes })
}

fn load(vsix: &mut Vsix, path: &str, depth: usize, seen: &mut HashSet<String>) -> Result<Map<String, Value>, String> {
    if !seen.insert(path.to_string()) {
        return Err(format!("{path} includes itself"));
    }
    if !path.to_ascii_lowercase().ends_with(".json") {
        return Err(format!("{path} is not a JSON color theme; TextMate themes are not supported"));
    }
    let Value::Object(mut file) = vsix.json(path)? else { return Err(format!("{path} is not a JSON object")) };
    if let Some(include) = file.remove("include") {
        let Value::String(rel) = include else { return Err(format!("{path} has an include that is not a path")) };
        if depth + 1 > MAX_INCLUDE_DEPTH {
            return Err(format!("{path} nests includes deeper than {MAX_INCLUDE_DEPTH}"));
        }
        let dir = &path[..path.rfind('/').map_or(0, |i| i + 1)];
        let parent_path = resolve(dir, &rel).ok_or(format!("{path} includes a file outside the extension: {rel}"))?;
        let mut parent = load(vsix, &parent_path, depth + 1, seen)?;
        let mut colors = match parent.remove("colors") {
            Some(Value::Object(c)) => c,
            _ => Map::new(),
        };
        if let Some(Value::Object(own)) = file.remove("colors") {
            colors.extend(own.into_iter().filter(|(_, v)| v.is_string()));
        }
        parent.extend(file);
        parent.insert("colors".into(), Value::Object(colors));
        file = parent;
    }
    seen.remove(path);
    Ok(file)
}

fn sanitize(file: &Map<String, Value>) -> VscodeThemeJson {
    let colors = file
        .get("colors")
        .and_then(Value::as_object)
        .map(|c| {
            COLOR_KEYS
                .iter()
                .filter_map(|k| {
                    c.get(*k).and_then(Value::as_str).filter(|v| is_hex(v)).map(|v| (k.to_string(), v.to_string()))
                })
                .collect()
        })
        .unwrap_or_default();
    VscodeThemeJson {
        name: file.get("name").and_then(Value::as_str).map(flatten).filter(|n| !n.is_empty()),
        kind: file.get("type").and_then(Value::as_str).filter(|t| THEME_TYPES.contains(t)).map(str::to_string),
        colors,
    }
}

const CANVAS_KEYS: [&str; 2] = ["editor.background", "editorPane.background"];

fn is_opaque(hex: &str) -> bool {
    let h = hex.trim_start_matches('#').to_ascii_lowercase();
    match h.len() {
        3 | 6 => true,
        4 => h.ends_with('f'),
        8 => h.ends_with("ff"),
        _ => false,
    }
}

fn is_hex(v: &str) -> bool {
    v.strip_prefix('#').is_some_and(|h| matches!(h.len(), 3 | 4 | 6 | 8) && h.bytes().all(|b| b.is_ascii_hexdigit()))
}

pub fn flatten(raw: &str) -> String {
    clean(raw, MAX_LABEL)
}

pub fn clean(raw: &str, max: usize) -> String {
    let words: Vec<&str> = raw.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty()).collect();
    words.join(" ").chars().filter(|c| !is_format(*c)).take(max).collect::<String>().trim_end().to_string()
}

fn is_format(c: char) -> bool {
    matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
}

fn localize(label: &str, nls: &Value) -> Option<String> {
    let text = match label.strip_prefix('%').and_then(|l| l.strip_suffix('%')) {
        Some(key) => nls.get(key).and_then(Value::as_str)?,
        None => label,
    };
    Some(flatten(text)).filter(|l| !l.is_empty())
}

fn stem(path: &str) -> String {
    let file = path.rsplit('/').next().unwrap_or(path);
    flatten(file.rsplit_once('.').map_or(file, |(s, _)| s))
}

pub fn resolve(dir: &str, rel: &str) -> Option<String> {
    if rel.is_empty() || rel.starts_with('/') || rel.contains('\\') || rel.contains('\0') || rel.contains(':') {
        return None;
    }
    let mut parts: Vec<&str> = dir.split('/').filter(|p| !p.is_empty()).collect();
    for seg in rel.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            s => parts.push(s),
        }
    }
    let out = parts.join("/");
    out.starts_with(ROOT).then_some(out)
}

pub fn jsonc_to_json(src: &str) -> String {
    let b = src.as_bytes();
    let mut out = String::with_capacity(src.len());
    let mut i = 0;
    let mut start = 0;
    let mut pending_comma: Option<usize> = None;
    while i < b.len() {
        match b[i] {
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    i += if b[i] == b'\\' { 2 } else { 1 };
                }
                i += 1;
                pending_comma = None;
            }
            b'/' if b.get(i + 1) == Some(&b'/') => {
                out.push_str(&src[start..i]);
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
                start = i;
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                out.push_str(&src[start..i]);
                i += 2;
                while i < b.len() && !(b[i] == b'*' && b.get(i + 1) == Some(&b'/')) {
                    i += 1;
                }
                i = (i + 2).min(b.len());
                out.push(' ');
                start = i;
            }
            b',' => {
                out.push_str(&src[start..i]);
                pending_comma = Some(out.len());
                out.push(',');
                i += 1;
                start = i;
            }
            b'}' | b']' => {
                if let Some(at) = pending_comma.take() {
                    out.push_str(&src[start..i]);
                    out.replace_range(at..at + 1, " ");
                    start = i;
                }
                i += 1;
            }
            c if c.is_ascii_whitespace() => i += 1,
            _ => {
                pending_comma = None;
                i += 1;
            }
        }
    }
    out.push_str(&src[start.min(src.len())..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jsonc_drops_comments_and_trailing_commas_but_not_string_content() {
        let src = "{\n // note\n \"a\": \"x // y, }\", /* block */ \"b\": [1, 2,],\n}";
        let v: Value = serde_json::from_str(&jsonc_to_json(src)).unwrap();
        assert_eq!(v, serde_json::json!({"a": "x // y, }", "b": [1, 2]}));
    }

    #[test]
    fn jsonc_keeps_escaped_quotes() {
        let v: Value = serde_json::from_str(&jsonc_to_json(r#"{"a": "say \"hi\", // ok",}"#)).unwrap();
        assert_eq!(v["a"], "say \"hi\", // ok");
    }

    fn zip_of(name: &str, body: &[u8]) -> Vec<u8> {
        use std::io::Write;
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        zip.start_file(name, opts).unwrap();
        zip.write_all(body).unwrap();
        zip.finish().unwrap().into_inner()
    }

    fn declare_first_size(zip: &mut [u8], size: u32) {
        for (sig, at) in [(b"PK\x03\x04", 22), (b"PK\x01\x02", 24)] {
            let start = zip.windows(4).position(|w| w == sig).unwrap();
            zip[start + at..start + at + 4].copy_from_slice(&size.to_le_bytes());
        }
    }

    #[test]
    fn the_archive_limit_counts_the_last_byte_across_entries() {
        use std::io::Write;
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let stored = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        zip.start_file("first", stored).unwrap();
        zip.write_all(&vec![0; 512 * 1024]).unwrap();
        zip.start_file("last", stored).unwrap();
        zip.write_all(b"x").unwrap();
        let mut bytes = zip.finish().unwrap().into_inner();

        declare_first_size(&mut bytes, 100 * 1024 * 1024 - 1);
        Vsix::open(&bytes).unwrap();
        declare_first_size(&mut bytes, 100 * 1024 * 1024);
        assert_eq!(Vsix::open(&bytes).err().unwrap(), "the VSIX unpacks to over 100 MiB");
    }

    #[test]
    fn an_entry_that_inflates_past_its_declared_size_is_refused() {
        let mut zip = zip_of("extension/package.json", &vec![b' '; 4 * 1024 * 1024]);
        declare_first_size(&mut zip, 100);
        let mut vsix = Vsix::open(&zip).unwrap();
        let err = vsix.read("extension/package.json").unwrap_err();
        assert!(err.contains("larger than its declared uncompressed size"), "{err}");
    }

    #[test]
    fn paths_stay_inside_the_extension() {
        assert_eq!(resolve(ROOT, "./themes/a.json").as_deref(), Some("extension/themes/a.json"));
        assert_eq!(resolve("extension/themes/", "../base/b.json").as_deref(), Some("extension/base/b.json"));
        assert_eq!(resolve(ROOT, "../package.json"), None);
        assert_eq!(resolve(ROOT, "/etc/passwd"), None);
        assert_eq!(resolve(ROOT, "themes\\a.json"), None);
        assert_eq!(resolve("extension/themes/", "../../x.json"), None);
    }

    #[test]
    fn the_color_keys_cover_every_key_the_page_importer_reads() {
        let page = include_str!("../../web/src/theme/import/vscode.ts");
        let start = page.find("const CANVAS_KEYS").expect("the key tables");
        let end = page.find("export function looksLikeVscode").expect("the end of the key tables");
        let roles = ["text", "text-2", "surface", "surface-raised", "border", "code", "active-surface"];
        let keys: HashSet<&str> =
            page[start..end].split('"').skip(1).step_by(2).filter(|k| !roles.contains(k)).collect();
        let missing: Vec<_> = keys.iter().filter(|k| !COLOR_KEYS.contains(k)).collect();
        assert_eq!(keys.len(), COLOR_KEYS.len(), "the page reads {keys:?}");
        assert!(missing.is_empty(), "the page reads {missing:?}, which the server drops");
    }
}
