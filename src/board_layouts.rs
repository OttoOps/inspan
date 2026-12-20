use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::contexts::{name_order, same_name};
use crate::store::LayoutRow;
use crate::wf::Wf;

pub const LAYOUT_VERSION: u32 = 1;
pub const MAX_LAYOUT_BYTES: usize = 256 * 1024;
pub const MAX_BODY_BYTES: usize = MAX_LAYOUT_BYTES + 4 * 1024;
pub const MAX_PRESETS: usize = 50;
pub const BUCKETS: &[&str] = &["phone", "tablet", "desktop", "ultrawide"];
pub const STACKED_DISPATCH: &str = "stacked-dispatch";
pub const GLANCE: &str = "glance";
pub const FALLBACK_PRESET: &str = STACKED_DISPATCH;
pub const BUILTIN_PRESETS: &[(&str, &str)] = &[
    (STACKED_DISPATCH, "Stacked Dispatch"),
    ("classic-3-column", "Classic 3-Column"),
    ("split-triage", "Split Triage"),
    (GLANCE, "Glance"),
];
const MAX_ID: usize = 64;
const MAX_NAME: usize = 60;
const PRESET: &str = "preset";
const BUCKET: &str = "bucket";

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct PresetBody {
    pub version: u32,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bucket: Option<String>,
    pub layout: Value,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct BucketBody {
    pub version: u32,
    pub preset: String,
    #[serde(default)]
    #[cfg_attr(test, ts(optional = nullable))]
    pub layout: Option<Value>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct LayoutPreset {
    pub id: String,
    pub name: String,
    pub builtin: bool,
    pub bucket: Option<String>,
    pub layout: Option<Value>,
    pub updated_at: Option<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BucketLayout {
    pub bucket: String,
    pub active: String,
    pub default_preset: String,
    pub layout: Option<Value>,
    pub updated_at: Option<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BoardLayouts {
    pub version: u32,
    pub fallback_preset: String,
    pub max_bytes: usize,
    pub buckets: Vec<BucketLayout>,
    pub presets: Vec<LayoutPreset>,
    pub discarded: Vec<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum LayoutSaved {
    Preset(LayoutPreset),
    Bucket(BucketLayout),
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct LayoutDeleted {
    pub deleted: String,
}

#[derive(Debug)]
pub enum LayoutError {
    Invalid(String),
    Missing(String),
    Taken(String),
    Protected(String),
    Store(anyhow::Error),
}

impl fmt::Display for LayoutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LayoutError::Invalid(m) | LayoutError::Missing(m) | LayoutError::Taken(m) | LayoutError::Protected(m) => {
                f.write_str(m)
            }
            LayoutError::Store(e) => write!(f, "{e:#}"),
        }
    }
}

impl From<anyhow::Error> for LayoutError {
    fn from(e: anyhow::Error) -> Self {
        LayoutError::Store(e)
    }
}

fn invalid(msg: impl Into<String>) -> LayoutError {
    LayoutError::Invalid(msg.into())
}

fn is_bucket(id: &str) -> bool {
    BUCKETS.contains(&id)
}

pub fn default_preset(bucket: &str) -> &'static str {
    if bucket == "phone" { STACKED_DISPATCH } else { GLANCE }
}

fn builtin(id: &str) -> Option<&'static str> {
    BUILTIN_PRESETS.iter().find(|(b, _)| *b == id).map(|(_, name)| *name)
}

fn check_id(id: &str) -> Result<(), LayoutError> {
    let ok = !id.is_empty()
        && id.len() <= MAX_ID
        && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_');
    if ok { Ok(()) } else { Err(invalid(format!("layout ids are 1 to {MAX_ID} lowercase letters, digits, - or _"))) }
}

fn check_version(version: u32) -> Result<(), LayoutError> {
    if version == LAYOUT_VERSION {
        Ok(())
    } else {
        Err(invalid(format!("unsupported layout version {version}; this inspan saves version {LAYOUT_VERSION}")))
    }
}

fn grid_node(node: &Value) -> bool {
    match node.get("type").and_then(Value::as_str) {
        Some("branch") => node.get("data").and_then(Value::as_array).is_some_and(|kids| kids.iter().all(grid_node)),
        Some("leaf") => node.get("data").is_some_and(Value::is_object),
        _ => false,
    }
}

fn check_layout(layout: &Value) -> Result<(), LayoutError> {
    let dockview = layout.pointer("/grid/root").is_some_and(|root| root["type"] == "branch" && grid_node(root))
        && layout.get("panels").is_some_and(Value::is_object);
    if !dockview {
        return Err(invalid(
            "a layout is a dockview document: a panels object and a grid whose root is a branch, \
             where each branch holds an array of branches and leaves and each leaf holds an object",
        ));
    }
    if layout.to_string().len() > MAX_LAYOUT_BYTES {
        return Err(invalid(format!("a layout is at most {MAX_LAYOUT_BYTES} bytes")));
    }
    Ok(())
}

fn check_name(name: &str) -> Result<String, LayoutError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(invalid("a layout preset needs a name"));
    }
    if name.chars().count() > MAX_NAME {
        return Err(invalid(format!("layout preset names are at most {MAX_NAME} characters")));
    }
    if name.chars().any(char::is_control) {
        return Err(invalid("layout preset names are one line of text"));
    }
    Ok(name.to_string())
}

fn check_bucket(bucket: &str) -> Result<(), LayoutError> {
    if is_bucket(bucket) {
        Ok(())
    } else {
        Err(invalid(format!("unknown viewport bucket {bucket:?}; use {}", BUCKETS.join(", "))))
    }
}

fn parse<T: serde::de::DeserializeOwned>(raw: &[u8]) -> Result<T, LayoutError> {
    serde_json::from_slice(raw).map_err(|e| invalid(format!("bad request body: {e}")))
}

fn read_preset(row: &LayoutRow) -> Option<LayoutPreset> {
    if check_id(&row.id).is_err() || builtin(&row.id).is_some() || is_bucket(&row.id) {
        return None;
    }
    let doc: PresetBody = serde_json::from_str(&row.data).ok()?;
    check_version(doc.version).ok()?;
    check_layout(&doc.layout).ok()?;
    let name = check_name(&doc.name).ok()?;
    if doc.bucket.as_deref().is_some_and(|b| !is_bucket(b)) {
        return None;
    }
    Some(LayoutPreset {
        id: row.id.clone(),
        name,
        builtin: false,
        bucket: doc.bucket,
        layout: Some(doc.layout),
        updated_at: Some(row.updated_at.clone()),
    })
}

fn read_bucket(row: &LayoutRow) -> Option<BucketBody> {
    if !is_bucket(&row.id) {
        return None;
    }
    let doc: BucketBody = serde_json::from_str(&row.data).ok()?;
    check_version(doc.version).ok()?;
    if let Some(layout) = &doc.layout {
        check_layout(layout).ok()?;
    }
    Some(doc)
}

fn builtin_presets() -> impl Iterator<Item = LayoutPreset> {
    BUILTIN_PRESETS.iter().map(|(id, name)| LayoutPreset {
        id: id.to_string(),
        name: name.to_string(),
        builtin: true,
        bucket: None,
        layout: None,
        updated_at: None,
    })
}

fn fits(preset: &LayoutPreset, bucket: &str) -> bool {
    preset.bucket.as_deref().is_none_or(|b| b == bucket)
}

fn bucket_view(bucket: &str, doc: Option<(&BucketBody, &str)>, unread: bool, presets: &[LayoutPreset]) -> BucketLayout {
    let default = default_preset(bucket);
    let Some((doc, at)) = doc else {
        return BucketLayout {
            bucket: bucket.to_string(),
            active: if unread { FALLBACK_PRESET } else { default }.into(),
            default_preset: default.into(),
            layout: None,
            updated_at: None,
        };
    };
    let known = presets.iter().any(|p| p.id == doc.preset && fits(p, bucket));
    BucketLayout {
        bucket: bucket.to_string(),
        active: if known { doc.preset.clone() } else { FALLBACK_PRESET.into() },
        default_preset: default.into(),
        layout: doc.layout.clone(),
        updated_at: Some(at.to_string()),
    }
}

impl Wf {
    pub fn board_layouts(&self) -> anyhow::Result<BoardLayouts> {
        let rows = self.store.board_layouts_all()?;
        let mut discarded = Vec::new();
        let mut custom = Vec::new();
        let mut saved = Vec::new();
        let mut unread = Vec::new();
        for row in &rows {
            match row.kind.as_str() {
                PRESET => match read_preset(row) {
                    Some(p) => custom.push(p),
                    None => discarded.push(row.id.clone()),
                },
                BUCKET => match read_bucket(row) {
                    Some(doc) => saved.push((row.id.as_str(), doc, row.updated_at.as_str())),
                    None => {
                        unread.push(row.id.as_str());
                        discarded.push(row.id.clone());
                    }
                },
                _ => discarded.push(row.id.clone()),
            }
        }
        custom.sort_by(|a, b| name_order(&a.name, &b.name).then_with(|| a.id.cmp(&b.id)));
        let presets: Vec<LayoutPreset> = builtin_presets().chain(custom).collect();
        let buckets = BUCKETS
            .iter()
            .map(|b| {
                let doc = saved.iter().find(|(id, _, _)| id == b).map(|(_, doc, at)| (doc, *at));
                bucket_view(b, doc, unread.contains(b), &presets)
            })
            .collect();
        Ok(BoardLayouts {
            version: LAYOUT_VERSION,
            fallback_preset: FALLBACK_PRESET.into(),
            max_bytes: MAX_LAYOUT_BYTES,
            buckets,
            presets,
            discarded,
        })
    }

    pub fn put_board_layout(&self, id: &str, raw: &[u8]) -> Result<(bool, LayoutSaved), LayoutError> {
        check_id(id)?;
        if let Some(name) = builtin(id) {
            return Err(LayoutError::Protected(format!("{name:?} is a built-in layout preset and cannot be changed")));
        }
        if raw.len() > MAX_BODY_BYTES {
            return Err(invalid(format!("a layout request body is at most {MAX_BODY_BYTES} bytes")));
        }
        if is_bucket(id) { self.put_bucket(id, parse(raw)?) } else { self.put_preset(id, parse(raw)?) }
    }

    fn put_preset(&self, id: &str, body: PresetBody) -> Result<(bool, LayoutSaved), LayoutError> {
        check_version(body.version)?;
        check_layout(&body.layout)?;
        let name = check_name(&body.name)?;
        if let Some(b) = &body.bucket {
            check_bucket(b)?;
        }
        let doc = PresetBody { version: LAYOUT_VERSION, name: name.clone(), bucket: body.bucket, layout: body.layout };
        let data = serde_json::to_string(&doc).map_err(anyhow::Error::from)?;
        let at = self.now();
        let created = self.store.board_layout_put(PRESET, id, &data, &at, |rows| {
            let presets: Vec<&LayoutRow> = rows.iter().filter(|r| r.kind == PRESET).collect();
            let had = presets.iter().find(|r| r.id == id).and_then(|r| read_preset(r)).map(|p| p.name);
            let taken = BUILTIN_PRESETS
                .iter()
                .map(|(_, n)| n.to_string())
                .filter(|n| !had.as_deref().is_some_and(|h| same_name(h, n)))
                .chain(presets.iter().filter(|r| r.id != id).filter_map(|r| read_preset(r)).map(|p| p.name));
            if let Some(other) = taken.into_iter().find(|n| same_name(n, &name)) {
                return Err(LayoutError::Taken(format!("a layout preset named {other:?} exists")));
            }
            if !presets.iter().any(|r| r.id == id) && presets.len() >= MAX_PRESETS {
                return Err(invalid(format!("the board keeps at most {MAX_PRESETS} layout presets")));
            }
            Ok(())
        })??;
        let saved = LayoutPreset {
            id: id.to_string(),
            name,
            builtin: false,
            bucket: doc.bucket,
            layout: Some(doc.layout),
            updated_at: Some(at),
        };
        Ok((created, LayoutSaved::Preset(saved)))
    }

    fn put_bucket(&self, bucket: &str, body: BucketBody) -> Result<(bool, LayoutSaved), LayoutError> {
        check_version(body.version)?;
        if let Some(layout) = &body.layout {
            check_layout(layout)?;
        }
        let doc = BucketBody { version: LAYOUT_VERSION, preset: body.preset, layout: body.layout };
        let data = serde_json::to_string(&doc).map_err(anyhow::Error::from)?;
        let at = self.now();
        let created = self.store.board_layout_put(BUCKET, bucket, &data, &at, |rows| {
            if builtin(&doc.preset).is_some() {
                return Ok(());
            }
            match rows.iter().filter(|r| r.kind == PRESET && r.id == doc.preset).find_map(read_preset) {
                Some(p) if fits(&p, bucket) => Ok(()),
                Some(p) => {
                    Err(invalid(format!("layout preset {:?} is for the {} bucket", p.id, p.bucket.unwrap_or_default())))
                }
                None => Err(invalid(format!("no layout preset {:?}", doc.preset))),
            }
        })??;
        let saved = BucketLayout {
            bucket: bucket.to_string(),
            active: doc.preset,
            default_preset: default_preset(bucket).into(),
            layout: doc.layout,
            updated_at: Some(at),
        };
        Ok((created, LayoutSaved::Bucket(saved)))
    }

    pub fn delete_board_layout(&self, id: &str) -> Result<(), LayoutError> {
        check_id(id)?;
        if let Some(name) = builtin(id) {
            return Err(LayoutError::Protected(format!("{name:?} is a built-in layout preset and cannot be deleted")));
        }
        let (kind, what) = if is_bucket(id) { (BUCKET, "saved layout for") } else { (PRESET, "layout preset") };
        if !self.store.board_layout_delete(kind, id)? {
            return Err(LayoutError::Missing(format!("no {what} {id:?}")));
        }
        Ok(())
    }
}
