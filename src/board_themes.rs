use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::board_theme_sessions::{SESSION, read_session, session_of_thread};
use crate::contexts::name_order;
use crate::store::LayoutRow;
use crate::theme::builtins::{BUILTIN_IDS, BUILTIN_THEMES, DEFAULT_THEME_ID, EXACT_BUILTINS, builtin_theme};
use crate::theme::gate::{HEADER_VEILED, OPAQUE_ROLES, contrast_pairs};
use crate::theme::generate::VEIL_MAX;
use crate::theme::lossy;
use crate::theme::resolve::{Refusal, Rejected, ResolvedTheme, check_theme};
use crate::theme::roles::{
    Appearance, BLOCKER_MARK, CHROMA_FLOOR, DERIVED, FAMILIES, FAMILY_PARTS, Family, Palette, ROLES, SATURATED_PARTS,
    SLOTS, holds_interrupt_band,
};
use crate::theme::schema::{
    LABEL_MAX, MODE_IDS, NAME_MAX, PACK_KIND, Problem, SOURCE_KINDS, TEXT_FIELDS, THEME_VERSION, ThemeFile,
    validate_theme_file, validate_theme_id,
};
use crate::theme::theme_css;
use crate::wf::Wf;

pub const MAX_THEMES: usize = 50;
pub const MAX_BODY_BYTES: usize = 32 * 1024;
const THEME: &str = "theme";
const PICK: &str = "pick";
const PICK_ID: &str = "active";
const ORDER_ID: &str = "order";
pub const PICK_ORDER_KEEP_MINUTES: f64 = 24.0 * 60.0;
const PAGE_MAX: usize = 64;
const PROPOSAL: &str = "proposal";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct ThemePickBody {
    pub version: u32,
    #[serde(default)]
    #[cfg_attr(test, ts(optional = nullable))]
    pub theme: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional = nullable))]
    pub light: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional = nullable))]
    pub dark: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[cfg_attr(test, ts(as = "Option<BTreeMap<String, String>>", optional))]
    pub versions: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub order: Option<PickOrder>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct PickOrder {
    pub page: String,
    pub seq: u32,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PageOrder {
    page: String,
    seq: u32,
    at: String,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PickOrders {
    pages: Vec<PageOrder>,
}

impl PickOrders {
    fn read(rows: &[LayoutRow], fresh: impl Fn(&str) -> bool) -> Self {
        let mut orders: Self = rows
            .iter()
            .find(|r| r.kind == PICK && r.id == ORDER_ID)
            .and_then(|r| serde_json::from_str(&r.data).ok())
            .unwrap_or_default();
        orders.pages.retain(|p| fresh(&p.at));
        orders
    }

    fn last(&self, page: &str) -> Option<u32> {
        self.pages.iter().find(|p| p.page == page).map(|p| p.seq)
    }

    fn record(mut self, order: PickOrder, at: &str) -> Self {
        self.pages.retain(|p| p.page != order.page);
        self.pages.push(PageOrder { page: order.page, seq: order.seq, at: at.to_string() });
        self
    }
}

fn check_page(page: &str) -> Result<(), ThemeError> {
    let ok = !page.is_empty()
        && page.len() <= PAGE_MAX
        && page.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    ok.then_some(()).ok_or_else(|| invalid(format!("order.page is 1 to {PAGE_MAX} letters, digits, '-' or '_'")))
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ThemePick {
    pub light: Option<String>,
    pub dark: Option<String>,
}

impl ThemePick {
    fn names(&self, id: &str) -> bool {
        self.light.as_deref() == Some(id) || self.dark.as_deref() == Some(id)
    }
}

#[derive(Clone, Debug, Serialize, PartialEq, Default)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ActiveTheme {
    pub light: Option<String>,
    pub dark: Option<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BuiltinThemeView {
    pub id: String,
    pub name: String,
    pub exact: bool,
    pub file: Option<ThemeFile>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct StoredTheme {
    pub id: String,
    pub name: String,
    pub file: ThemeFile,
    pub updated_at: String,
    pub version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub proposal: Option<ThemeProposal>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ThemeProposal {
    pub thread: Option<String>,
    pub based_on: Option<String>,
    pub at: String,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ProposalRow {
    thread: Option<String>,
    based_on: Option<String>,
    at: String,
    version: String,
    token: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    applied: bool,
}

fn marker_of(rows: &[LayoutRow], id: &str) -> Option<ProposalRow> {
    let theme = rows.iter().find(|r| r.kind == THEME && r.id == id)?;
    let row = rows.iter().find(|r| r.kind == PROPOSAL && r.id == id)?;
    let marker: ProposalRow = serde_json::from_str(&row.data).ok()?;
    (marker.version == row_version(&theme.updated_at, &theme.data)).then_some(marker)
}

fn proposal_of(rows: &[LayoutRow], id: &str) -> Option<ThemeProposal> {
    marker_of(rows, id).filter(|m| !m.applied && !read_pick(rows).is_some_and(|p| p.names(id))).map(|m| ThemeProposal {
        thread: m.thread,
        based_on: m.based_on,
        at: m.at,
    })
}

pub(crate) fn thread_drafts(rows: &[LayoutRow], thread: &str) -> Vec<(String, ThemeFile, String)> {
    let mut drafts: Vec<(String, ThemeFile, String)> = rows
        .iter()
        .filter(|r| r.kind == THEME)
        .filter_map(|r| {
            let m = marker_of(rows, &r.id).filter(|m| m.thread.as_deref() == Some(thread))?;
            Some((r.id.clone(), read_theme(r, rows)?.file, m.at))
        })
        .collect();
    drafts.sort_by(|a, b| a.2.cmp(&b.2).then_with(|| a.0.cmp(&b.0)));
    drafts
}

pub(crate) fn theme_exists(rows: &[LayoutRow], id: &str) -> bool {
    builtin_theme(id).is_some() || exists(rows, id)
}

fn theme_version(rows: &[LayoutRow], row: &LayoutRow) -> String {
    let base = row_version(&row.updated_at, &row.data);
    match marker_of(rows, &row.id) {
        Some(marker) => row_version(&base, &marker.token),
        None => base,
    }
}

fn proposal_token() -> String {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).expect("system randomness");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn row_version(updated_at: &str, data: &str) -> String {
    let mut hash = Sha256::new();
    hash.update(updated_at.as_bytes());
    hash.update([0]);
    hash.update(data.as_bytes());
    hash.finalize()[..8].iter().map(|b| format!("{b:02x}")).collect()
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BoardThemes {
    pub version: u32,
    pub default_theme: String,
    pub max_themes: usize,
    pub builtins: Vec<BuiltinThemeView>,
    pub themes: Vec<StoredTheme>,
    pub pick: Option<ThemePick>,
    pub active: ActiveTheme,
    pub rev: Option<String>,
    pub discarded: Vec<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ThemeSaved {
    pub theme: StoredTheme,
    pub active: ActiveTheme,
    pub rev: Option<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ThemeDeleted {
    pub deleted: String,
    pub active: ActiveTheme,
    pub rev: Option<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ThemePicked {
    pub pick: Option<ThemePick>,
    pub previous: Option<ThemePick>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    #[cfg_attr(test, ts(as = "Option<BTreeMap<String, String>>", optional))]
    pub previous_versions: BTreeMap<String, String>,
    pub active: ActiveTheme,
    pub rev: Option<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ThemeRefused {
    pub error: String,
    pub problems: Vec<Problem>,
    pub refusals: Vec<Refusal>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ThemeStale {
    pub error: String,
    pub pick: Option<ThemePick>,
    pub active: ActiveTheme,
    pub rev: Option<String>,
}

#[derive(Debug)]
pub enum ThemeError {
    Invalid(String),
    Refused(ThemeRefused),
    Stale(Box<ThemeStale>),
    Missing(String),
    Protected(String),
    Conflict(String),
    Store(anyhow::Error),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ThemeExpect {
    if_match: Option<EntityTags>,
    if_none_match: Option<EntityTags>,
    draft: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum EntityTags {
    Any,
    List(Vec<String>),
}

impl EntityTags {
    fn parse(value: &str, weak: bool) -> Self {
        if value.trim() == "*" {
            return EntityTags::Any;
        }
        let tags = value
            .split(',')
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(|t| if weak { t.trim_start_matches("W/") } else { t })
            .map(|t| t.trim_matches('"').to_string())
            .collect();
        EntityTags::List(tags)
    }

    fn matches(&self, current: Option<&str>) -> bool {
        match (self, current) {
            (_, None) => false,
            (EntityTags::Any, Some(_)) => true,
            (EntityTags::List(tags), Some(v)) => tags.iter().any(|t| t == v),
        }
    }
}

impl ThemeExpect {
    pub fn any() -> Self {
        Self::default()
    }

    pub fn from_headers(if_match: Option<&str>, if_none_match: Option<&str>) -> Self {
        Self {
            if_match: if_match.map(|v| EntityTags::parse(v, false)),
            if_none_match: if_none_match.map(|v| EntityTags::parse(v, true)),
            draft: false,
        }
    }

    pub fn draft_only(self) -> Self {
        Self { draft: true, ..self }
    }

    fn check(&self, raw_id: &str, shown_id: &str, rows: &[LayoutRow]) -> Result<(), ThemeError> {
        let current = rows.iter().find(|r| r.kind == THEME && r.id == raw_id).map(|row| theme_version(rows, row));
        if let Some(tags) = &self.if_match
            && !tags.matches(current.as_deref())
        {
            return Err(ThemeError::Conflict(match current {
                None => format!("the theme {shown_id:?} was deleted since it was read"),
                Some(_) => format!("the theme {shown_id:?} changed since it was read; reload the themes and try again"),
            }));
        }
        if let Some(tags) = &self.if_none_match
            && tags.matches(current.as_deref())
        {
            return Err(ThemeError::Conflict(match tags {
                EntityTags::Any => format!("a theme {shown_id:?} already exists; reload the themes and try again"),
                EntityTags::List(_) => {
                    format!(
                        "the theme {shown_id:?} still has a version the request excluded; reload the themes and try again"
                    )
                }
            }));
        }
        if self.draft && current.is_some() && proposal_of(rows, raw_id).is_none() {
            return Err(ThemeError::Conflict(format!(
                "the theme {shown_id:?} is no longer a draft; it was applied or saved since it was read"
            )));
        }
        Ok(())
    }
}

impl fmt::Display for ThemeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ThemeError::Invalid(m) | ThemeError::Missing(m) | ThemeError::Protected(m) | ThemeError::Conflict(m) => {
                f.write_str(m)
            }
            ThemeError::Refused(r) => f.write_str(&r.error),
            ThemeError::Stale(s) => f.write_str(&s.error),
            ThemeError::Store(e) => write!(f, "{e:#}"),
        }
    }
}

impl From<anyhow::Error> for ThemeError {
    fn from(e: anyhow::Error) -> Self {
        ThemeError::Store(e)
    }
}

fn invalid(msg: impl Into<String>) -> ThemeError {
    ThemeError::Invalid(msg.into())
}

fn refused(problems: Vec<Problem>, refusals: Vec<Refusal>) -> ThemeError {
    let mut lines: Vec<String> = problems
        .iter()
        .map(|p| if p.path.is_empty() { p.message.clone() } else { format!("{}: {}", p.path, p.message) })
        .chain(refusals.iter().map(|r| r.message.clone()))
        .collect();
    let more = lines.len().saturating_sub(1);
    let first = if lines.is_empty() { "the theme was refused".to_string() } else { lines.swap_remove(0) };
    let error = if more > 0 { format!("{first} (and {more} more)") } else { first };
    ThemeError::Refused(ThemeRefused { error, problems, refusals })
}

fn reserved(id: &str) -> Option<String> {
    if let Some(t) = builtin_theme(id) {
        return Some(t.name.clone());
    }
    MODE_IDS.contains(&id).then(|| id.to_string())
}

fn read_theme(row: &LayoutRow, rows: &[LayoutRow]) -> Option<StoredTheme> {
    if row.kind != THEME {
        return None;
    }
    let raw: Value = serde_json::from_str(&row.data).ok()?;
    let file = match validate_theme_file(&raw, &[]) {
        Ok(file) if validate_theme_id(&row.id, &BUILTIN_IDS).is_none() => file,
        _ => return None,
    };
    Some(StoredTheme {
        id: row.id.clone(),
        name: file.name.clone(),
        file,
        updated_at: row.updated_at.clone(),
        version: theme_version(rows, row),
        proposal: proposal_of(rows, &row.id),
    })
}

fn read_pick(rows: &[LayoutRow]) -> Option<ThemePick> {
    let row = rows.iter().find(|r| r.kind == PICK && r.id == PICK_ID)?;
    let doc: ThemePickBody = serde_json::from_str(&row.data).ok()?;
    (doc.version == THEME_VERSION).then_some(())?;
    (doc.light.is_some() || doc.dark.is_some()).then_some(ThemePick { light: doc.light, dark: doc.dark })
}

fn resolved(rows: &[LayoutRow], id: &str) -> Option<ResolvedTheme> {
    if let Some(t) = builtin_theme(id) {
        return Some(t.theme.clone());
    }
    let row = rows.iter().find(|r| r.kind == THEME && r.id == id)?;
    let raw: Value = serde_json::from_str(&row.data).ok()?;
    check_theme(id, &raw, &[], &BUILTIN_IDS).ok().map(|c| c.theme)
}

fn exists(rows: &[LayoutRow], id: &str) -> bool {
    resolved(rows, id).is_some()
}

pub struct ThemeSheet {
    pub active: ActiveTheme,
    pub css: String,
    pub rev: Option<String>,
}

fn sheet(rows: &[LayoutRow]) -> ThemeSheet {
    let Some(pick) = read_pick(rows) else {
        return ThemeSheet { active: ActiveTheme::default(), css: String::new(), rev: None };
    };
    let mode = |m: Appearance, id: &Option<String>| -> Option<(String, Palette)> {
        let id = id.as_deref()?;
        let theme = resolved(rows, id)?;
        Some((id.to_string(), theme.get(m).clone()))
    };
    let light = mode(Appearance::Light, &pick.light);
    let dark = mode(Appearance::Dark, &pick.dark);
    let css = theme_css(light.as_ref().map(|(_, p)| p), dark.as_ref().map(|(_, p)| p));
    let rev = (!css.is_empty())
        .then(|| Sha256::digest(css.as_bytes())[..8].iter().map(|b| format!("{b:02x}")).collect::<String>());
    ThemeSheet { active: ActiveTheme { light: light.map(|(id, _)| id), dark: dark.map(|(id, _)| id) }, css, rev }
}

enum PickWrite {
    Both(Option<String>),
    Pair(Option<String>, Option<String>),
    Light(Option<String>),
    Dark(Option<String>),
}

fn pick_write(raw: &[u8], body: ThemePickBody) -> Result<PickWrite, ThemeError> {
    let keys = serde_json::from_slice::<Value>(raw).ok().and_then(|v| v.as_object().cloned()).unwrap_or_default();
    let has = |k: &str| keys.contains_key(k);
    match (has("theme"), has("light"), has("dark")) {
        (true, false, false) => Ok(PickWrite::Both(body.theme)),
        (false, true, true) => Ok(PickWrite::Pair(body.light, body.dark)),
        (false, true, false) => Ok(PickWrite::Light(body.light)),
        (false, false, true) => Ok(PickWrite::Dark(body.dark)),
        _ => Err(invalid(
            "pick one theme, a light and a dark theme, or one mode's theme; null means the layout's own colors",
        )),
    }
}

fn library(rows: &[LayoutRow]) -> BoardThemes {
    let mut themes = Vec::new();
    let mut discarded = Vec::new();
    for row in rows {
        match row.kind.as_str() {
            THEME => match read_theme(row, rows) {
                Some(t) => themes.push(t),
                None => discarded.push(row.id.clone()),
            },
            PICK if row.id == PICK_ID && read_pick(rows).is_some() => {}
            PICK if row.id == ORDER_ID => {}
            PROPOSAL if rows.iter().any(|r| r.kind == THEME && r.id == row.id) => {}
            SESSION if read_session(row).is_some() => {}
            _ => discarded.push(row.id.clone()),
        }
    }
    themes.sort_by(|a, b| name_order(&a.name, &b.name).then_with(|| a.id.cmp(&b.id)));
    let builtins = BUILTIN_THEMES
        .iter()
        .map(|t| BuiltinThemeView {
            id: t.id.clone(),
            name: t.name.clone(),
            exact: EXACT_BUILTINS.contains(&t.id.as_str()),
            file: t.file.clone(),
        })
        .collect();
    let sheet = sheet(rows);
    BoardThemes {
        version: THEME_VERSION,
        default_theme: DEFAULT_THEME_ID.into(),
        max_themes: MAX_THEMES,
        builtins,
        themes,
        pick: read_pick(rows),
        active: sheet.active,
        rev: sheet.rev,
        discarded,
    }
}

fn fnv1a_alias(id: &str) -> String {
    let mut h: u32 = 0x811c_9dc5;
    for b in id.as_bytes() {
        h ^= u32::from(*b);
        h = h.wrapping_mul(0x0100_0193);
    }
    format!("draft-redacted-{h:08x}")
}

pub(crate) struct ThemeIdMap {
    raw_to_pub: HashMap<String, String>,
    pub_to_raw: HashMap<String, String>,
}

impl ThemeIdMap {
    pub(crate) fn from_rows(rows: &[LayoutRow], redact: &dyn Fn(String) -> String) -> Self {
        let mut theme_ids: BTreeSet<String> = BTreeSet::new();
        let mut extra_ids: BTreeSet<String> = BTreeSet::new();
        for row in rows {
            match row.kind.as_str() {
                THEME => {
                    theme_ids.insert(row.id.clone());
                    if let Some(p) = proposal_of(rows, &row.id)
                        && let Some(base) = p.based_on
                    {
                        extra_ids.insert(base);
                    }
                }
                PROPOSAL => {
                    extra_ids.insert(row.id.clone());
                }
                SESSION => {
                    if let Some(s) = read_session(row) {
                        for id in s.referenced_themes() {
                            extra_ids.insert(id.to_string());
                        }
                    }
                }
                _ => {}
            }
        }
        if let Some(pick) = read_pick(rows) {
            if let Some(l) = pick.light {
                extra_ids.insert(l);
            }
            if let Some(d) = pick.dark {
                extra_ids.insert(d);
            }
        }
        let mut raw_to_pub = HashMap::new();
        let mut pub_to_raw = HashMap::new();
        for raw in &theme_ids {
            if reserved(raw).is_some() || redact(raw.clone()) == *raw {
                raw_to_pub.insert(raw.clone(), raw.clone());
                pub_to_raw.insert(raw.clone(), raw.clone());
            }
        }
        for raw in &theme_ids {
            if raw_to_pub.contains_key(raw) {
                continue;
            }
            let base = fnv1a_alias(raw);
            let taken =
                |cand: &str| reserved(cand).is_some() || theme_ids.contains(cand) || pub_to_raw.contains_key(cand);
            let alias = if !taken(&base) {
                base
            } else {
                (2..)
                    .map(|n| format!("{base}-{n}"))
                    .find(|cand| !taken(cand))
                    .expect("an unbounded range finds a free alias")
            };
            raw_to_pub.insert(raw.clone(), alias.clone());
            pub_to_raw.insert(alias, raw.clone());
        }
        for raw in &extra_ids {
            if raw_to_pub.contains_key(raw) || pub_to_raw.contains_key(raw) {
                continue;
            }
            if reserved(raw).is_some() || redact(raw.clone()) == *raw {
                raw_to_pub.insert(raw.clone(), raw.clone());
                pub_to_raw.insert(raw.clone(), raw.clone());
            }
        }
        for raw in &extra_ids {
            if raw_to_pub.contains_key(raw) || pub_to_raw.contains_key(raw) {
                continue;
            }
            let base = fnv1a_alias(raw);
            let taken = |cand: &str| {
                reserved(cand).is_some()
                    || theme_ids.contains(cand)
                    || extra_ids.contains(cand)
                    || pub_to_raw.contains_key(cand)
            };
            let alias = if !taken(&base) {
                base
            } else {
                (2..)
                    .map(|n| format!("{base}-{n}"))
                    .find(|cand| !taken(cand))
                    .expect("an unbounded range finds a free alias")
            };
            raw_to_pub.insert(raw.clone(), alias.clone());
            pub_to_raw.insert(alias, raw.clone());
        }
        Self { raw_to_pub, pub_to_raw }
    }

    pub(crate) fn to_public(&self, raw: &str, redact: &dyn Fn(String) -> String) -> String {
        if let Some(p) = self.raw_to_pub.get(raw) {
            return p.clone();
        }
        if reserved(raw).is_some() || redact(raw.to_string()) == raw {
            return raw.to_string();
        }
        let base = fnv1a_alias(raw);
        let taken = |cand: &str| reserved(cand).is_some() || self.pub_to_raw.contains_key(cand);
        if !taken(&base) {
            base
        } else {
            (2..)
                .map(|n| format!("{base}-{n}"))
                .find(|cand| !taken(cand))
                .expect("an unbounded range finds a free alias")
        }
    }

    pub(crate) fn to_raw<'a>(&'a self, id: &'a str) -> &'a str {
        self.pub_to_raw.get(id).map(String::as_str).unwrap_or(id)
    }

    fn map_pick(&self, pick: Option<ThemePick>, redact: &dyn Fn(String) -> String) -> Option<ThemePick> {
        pick.map(|p| ThemePick {
            light: p.light.map(|id| self.to_public(&id, redact)),
            dark: p.dark.map(|id| self.to_public(&id, redact)),
        })
    }

    fn map_active(&self, active: ActiveTheme, redact: &dyn Fn(String) -> String) -> ActiveTheme {
        ActiveTheme {
            light: active.light.map(|id| self.to_public(&id, redact)),
            dark: active.dark.map(|id| self.to_public(&id, redact)),
        }
    }

    fn map_stored(&self, mut t: StoredTheme, redact: &dyn Fn(String) -> String) -> StoredTheme {
        t.id = self.to_public(&t.id, redact);
        t.name = redact(std::mem::take(&mut t.name));
        t.file = crate::board_theme_sessions::redact_theme_file(t.file, redact);
        if let Some(p) = t.proposal.as_mut()
            && let Some(b) = p.based_on.take()
        {
            p.based_on = Some(self.to_public(&b, redact));
        }
        t
    }
}

impl Wf {
    pub fn board_theme_sheet(&self) -> anyhow::Result<ThemeSheet> {
        let rows = self.store.board_themes_all()?;
        let redact = self.redactor();
        let ids = ThemeIdMap::from_rows(&rows, &redact);
        let mut s = sheet(&rows);
        s.active = ids.map_active(s.active, &redact);
        Ok(s)
    }

    pub fn board_themes(&self) -> anyhow::Result<BoardThemes> {
        let rows = self.store.board_themes_all()?;
        let redact = self.redactor();
        let ids = ThemeIdMap::from_rows(&rows, &redact);
        let mut out = library(&rows);
        out.themes = out.themes.into_iter().map(|t| ids.map_stored(t, &redact)).collect();
        out.pick = ids.map_pick(out.pick, &redact);
        out.active = ids.map_active(out.active, &redact);
        out.discarded = out.discarded.into_iter().map(|id| ids.to_public(&id, &redact)).collect();
        Ok(out)
    }

    pub fn put_board_theme(
        &self,
        id: &str,
        raw: &[u8],
        expect: &ThemeExpect,
    ) -> Result<(bool, ThemeSaved), ThemeError> {
        if let Some(name) = reserved(id) {
            let what = if builtin_theme(id).is_some() { "a built-in theme" } else { "a reserved theme id" };
            return Err(ThemeError::Protected(format!("{name:?} is {what} and cannot be changed")));
        }
        if raw.len() > MAX_BODY_BYTES {
            return Err(invalid(format!("a theme request body is at most {MAX_BODY_BYTES} bytes")));
        }
        let body = lossy::from_slice(raw, |p| TEXT_FIELDS.contains(&p))
            .map_err(|e| invalid(format!("bad request body: {e}")))?;
        let file = match check_theme(id, &body.value, &body.lone_surrogates, &BUILTIN_IDS) {
            Ok(checked) => checked.file,
            Err(Rejected { problems, refusals }) => return Err(refused(problems, refusals)),
        };
        let data = serde_json::to_string(&file).map_err(anyhow::Error::from)?;
        let at = self.now();
        let redact = self.redactor();
        let mut created = false;
        let mut target = id.to_string();
        let rows = self.store.board_theme_batch(&at, |rows| {
            let ids = ThemeIdMap::from_rows(rows, &redact);
            target = ids.to_raw(id).to_string();
            let shown = ids.to_public(&target, &redact);
            expect.check(&target, &shown, rows)?;
            if !rows.iter().any(|r| r.kind == THEME && r.id == target) {
                if rows.iter().filter(|r| r.kind == THEME).count() >= MAX_THEMES {
                    return Err(invalid(format!("the board keeps at most {MAX_THEMES} themes")));
                }
                if read_pick(rows).is_some_and(|pick| pick.names(&target)) {
                    return Err(invalid(format!(
                        "the board's pick still names the deleted theme {shown:?}; pick a theme again before saving it"
                    )));
                }
                created = true;
            }
            Ok(vec![
                (THEME.to_string(), target.clone(), Some(data.clone())),
                (PROPOSAL.to_string(), target.clone(), None),
            ])
        })??;
        let ids = ThemeIdMap::from_rows(&rows, &redact);
        let sheet = sheet(&rows);
        let version = row_version(&at, &data);
        let theme = ids.map_stored(
            StoredTheme { id: target, name: file.name.clone(), file, updated_at: at, version, proposal: None },
            &redact,
        );
        Ok((created, ThemeSaved { theme, active: ids.map_active(sheet.active, &redact), rev: sheet.rev }))
    }

    pub fn delete_board_theme(&self, id: &str, expect: &ThemeExpect) -> Result<ThemeDeleted, ThemeError> {
        if let Some(name) = reserved(id) {
            let what = if builtin_theme(id).is_some() { "a built-in theme" } else { "a reserved theme id" };
            return Err(ThemeError::Protected(format!("{name:?} is {what} and cannot be deleted")));
        }
        let redact = self.redactor();
        let mut deleted = false;
        let mut removed_id = id.to_string();
        let rows = self.store.board_theme_batch(&self.now(), |rows| {
            let ids = ThemeIdMap::from_rows(rows, &redact);
            let target = ids.to_raw(id).to_string();
            if !rows.iter().any(|r| r.kind == THEME && r.id == target) {
                return Ok(Vec::new());
            }
            let shown = ids.to_public(&target, &redact);
            expect.check(&target, &shown, rows)?;
            if read_pick(rows).is_some_and(|pick| pick.names(&target)) {
                return Err(invalid(format!(
                    "{shown:?} is the board's picked theme; pick another theme before deleting it"
                )));
            }
            deleted = true;
            removed_id = shown;
            Ok(vec![(THEME.to_string(), target.clone(), None), (PROPOSAL.to_string(), target, None)])
        })??;
        if !deleted {
            return Err(ThemeError::Missing(format!("no theme {id:?}")));
        }
        let ids = ThemeIdMap::from_rows(&rows, &redact);
        let sheet = sheet(&rows);
        Ok(ThemeDeleted { deleted: removed_id, active: ids.map_active(sheet.active, &redact), rev: sheet.rev })
    }

    pub fn pick_board_theme(&self, raw: &[u8]) -> Result<ThemePicked, ThemeError> {
        let body: ThemePickBody = serde_json::from_slice(raw).map_err(|e| invalid(format!("bad request body: {e}")))?;
        if body.version != THEME_VERSION {
            return Err(invalid(format!(
                "unsupported theme pick version {}; this inspan saves version {THEME_VERSION}",
                body.version
            )));
        }
        let versions = body.versions.clone();
        let order = body.order.clone();
        if let Some(order) = &order {
            check_page(&order.page)?;
        }
        let write = pick_write(raw, body)?;
        let asked: Vec<String> = match &write {
            PickWrite::Both(one) | PickWrite::Light(one) | PickWrite::Dark(one) => one.iter().cloned().collect(),
            PickWrite::Pair(light, dark) => light.iter().chain(dark).cloned().collect(),
        };
        if let Some(stray) = versions.keys().find(|id| !asked.contains(id)) {
            return Err(invalid(format!("versions names {stray:?}, which the pick does not")));
        }
        let redact = self.redactor();
        let mut previous = None;
        let mut previous_versions = BTreeMap::new();
        let mut pick = None;
        let at = self.now();
        let rows = self.store.board_theme_batch(&at, |rows| {
            let ids = ThemeIdMap::from_rows(rows, &redact);
            let orders = PickOrders::read(rows, |at| self.mins(Some(at)).is_some_and(|m| m < PICK_ORDER_KEEP_MINUTES));
            if let Some(order) = &order
                && orders.last(&order.page).is_some_and(|last| order.seq <= last)
            {
                let sheet = sheet(rows);
                return Err(ThemeError::Stale(Box::new(ThemeStale {
                    error: "a newer theme pick from this page reached the board first; the board keeps that pick"
                        .into(),
                    pick: ids.map_pick(read_pick(rows), &redact),
                    active: ids.map_active(sheet.active, &redact),
                    rev: sheet.rev,
                })));
            }
            let raw_previous = read_pick(rows);
            for id in raw_previous.iter().flat_map(|p| p.light.iter().chain(&p.dark)) {
                if let Some(row) = rows.iter().find(|r| r.kind == THEME && r.id == *id) {
                    previous_versions.insert(ids.to_public(id, &redact), theme_version(rows, row));
                }
            }
            previous = ids.map_pick(raw_previous.clone(), &redact);
            let resolve = |opt: &Option<String>| opt.as_deref().map(|id| ids.to_raw(id).to_string());
            let (light, dark) = match &write {
                PickWrite::Both(one) => {
                    let r = resolve(one);
                    (r.clone(), r)
                }
                PickWrite::Pair(light, dark) => (resolve(light), resolve(dark)),
                PickWrite::Light(light) => (resolve(light), raw_previous.as_ref().and_then(|p| p.dark.clone())),
                PickWrite::Dark(dark) => (raw_previous.as_ref().and_then(|p| p.light.clone()), resolve(dark)),
            };
            for (shown_id, version) in &versions {
                let raw_id = ids.to_raw(shown_id);
                let current =
                    rows.iter().find(|r| r.kind == THEME && r.id == raw_id).map(|row| theme_version(rows, row));
                if current.as_deref() != Some(version.as_str()) {
                    return Err(ThemeError::Conflict(match current {
                        None => format!("the theme {shown_id:?} was deleted since it was previewed"),
                        Some(_) => {
                            format!(
                                "the theme {shown_id:?} changed since it was previewed; reload the themes and try again"
                            )
                        }
                    }));
                }
            }
            let mut raw_asked = Vec::with_capacity(asked.len());
            for shown_id in &asked {
                let raw_id = ids.to_raw(shown_id);
                if !exists(rows, raw_id) {
                    return Err(invalid(format!("no theme {shown_id:?}")));
                }
                raw_asked.push(raw_id.to_string());
            }
            let earlier = raw_previous.iter().flat_map(|p| p.light.iter().chain(&p.dark));
            let mut applied = Vec::new();
            for id in raw_asked.iter().chain(earlier) {
                let data = match marker_of(rows, id) {
                    Some(marker) => Some(
                        serde_json::to_string(&ProposalRow { applied: true, ..marker }).map_err(anyhow::Error::from)?,
                    ),
                    None => None,
                };
                applied.push((PROPOSAL.to_string(), id.clone(), data));
            }
            let data = if light.is_none() && dark.is_none() {
                None
            } else {
                let doc = ThemePickBody {
                    version: THEME_VERSION,
                    theme: None,
                    light: light.clone(),
                    dark: dark.clone(),
                    versions: BTreeMap::new(),
                    order: None,
                };
                pick = ids.map_pick(Some(ThemePick { light, dark }), &redact);
                Some(serde_json::to_string(&doc).map_err(anyhow::Error::from)?)
            };
            let ordered = match order {
                Some(order) => Some((
                    PICK.to_string(),
                    ORDER_ID.to_string(),
                    Some(serde_json::to_string(&orders.record(order, &at)).map_err(anyhow::Error::from)?),
                )),
                None => None,
            };
            Ok(std::iter::once((PICK.to_string(), PICK_ID.to_string(), data)).chain(applied).chain(ordered).collect())
        })??;
        let ids = ThemeIdMap::from_rows(&rows, &redact);
        let sheet = sheet(&rows);
        Ok(ThemePicked {
            pick,
            previous,
            previous_versions,
            active: ids.map_active(sheet.active, &redact),
            rev: sheet.rev,
        })
    }
}

const PROPOSE_SLUG_MAX: usize = 40;
const PROPOSER_MAX: usize = 200;

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ThemeModeView {
    pub id: String,
    pub name: String,
    pub picked: bool,
    pub file: Option<ThemeFile>,
    pub palette: Palette,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct ActiveModes {
    pub light: ThemeModeView,
    pub dark: ThemeModeView,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SignalBand {
    pub family: &'static str,
    pub band: &'static str,
    pub from: f64,
    pub to: f64,
    pub roles: Vec<String>,
    pub saturated: Vec<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ContrastRule {
    pub pair: String,
    pub fg: String,
    pub bg: String,
    pub min: f64,
    pub under: Vec<&'static str>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ThemeRead {
    pub version: u32,
    pub default_theme: String,
    pub max_themes: usize,
    pub pick: Option<ThemePick>,
    pub active: ActiveModes,
    pub builtins: Vec<BuiltinThemeView>,
    pub themes: Vec<StoredTheme>,
    pub roles: Vec<&'static str>,
    pub derived: Vec<&'static str>,
    pub opaque: Vec<&'static str>,
    pub source_kinds: Vec<&'static str>,
    pub chroma_floor: f64,
    pub bands: Vec<SignalBand>,
    pub interrupt_holders: Vec<&'static str>,
    pub contrast: Vec<ContrastRule>,
    pub rules: Vec<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum ThemeProposed {
    Proposed { theme: Box<StoredTheme>, active: ActiveTheme, rev: Option<String> },
    Refused(ThemeRefused),
}

fn rules() -> Vec<String> {
    let interrupt = Family::Interrupt.band();
    vec![
        "a theme file is {version: 1, name, appearance, canvas, accent, colors?, variants?, source?} and sets colors only"
            .into(),
        format!("name is 1 to {NAME_MAX} characters; colors are hex or rgb() values"),
        format!(
            "source is {{kind, label?, pack?}}: kind is one of sourceKinds and label 1 to {LABEL_MAX} characters; pack \
             is {{extension, version, palette}}, the Open VSX extension id (namespace.name), its version and the \
             palette's label in it, and only a source of kind {PACK_KIND} has one"
        ),
        format!("{} must be opaque", OPAQUE_ROLES.join(", ")),
        "canvas must read as the theme's appearance, and variants.light or variants.dark holds the other mode's \
         canvas, accent and colors"
            .into(),
        "canvas and accent seed every role; colors overrides single roles for the theme's own appearance".into(),
        "each contrast pair's fg must reach its min ratio against bg in both modes: 4.5:1 for text, 3:1 for lines"
            .into(),
        format!(
            "each family's fill and text need chroma of at least {CHROMA_FLOOR}, and any family role at or above \
             that chroma must keep its hue inside the family's band"
        ),
        format!(
            "only interruptHolders may take a color of chroma {CHROMA_FLOOR} or more with a hue in the interrupt \
             band ({} to {})",
            interrupt.from, interrupt.to
        ),
        "a translucent bg is measured composited over each role in its pair's under list, with a translucent strip \
         over canvas and any other translucent ground over surface first, and the lowest ratio counts"
            .into(),
        format!(
            "{HEADER_VEILED} is header with header-veil composited over it at {VEIL_MAX} alpha; header-hover is the \
             header button hover ground"
        ),
        "the band and chroma checks read a translucent color composited over header for header- roles and over \
         surface for the rest"
            .into(),
        "derived roles are computed from the others and cannot be set; header-interrupt is derived from \
         interrupt-text and still has to stay in the interrupt band".into(),
    ]
}

fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.truncate(PROPOSE_SLUG_MAX);
    let out = out.trim_end_matches('-').to_string();
    if out.is_empty() { "draft".into() } else { out }
}

fn free_id(rows: &[LayoutRow], name: &str) -> String {
    let base = slug(name);
    let pick = read_pick(rows);
    let taken = |id: &str| {
        reserved(id).is_some()
            || pick.as_ref().is_some_and(|p| p.names(id))
            || rows.iter().any(|r| (r.kind == THEME || r.kind == PROPOSAL) && r.id == id)
    };
    if !taken(&base) {
        return base;
    }
    (2..).map(|n| format!("{base}-{n}")).find(|id| !taken(id)).expect("an unbounded range finds a free id")
}

#[derive(Clone, Debug, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ThemeDescribeBody {
    pub request: String,
    #[serde(default)]
    #[cfg_attr(test, ts(optional = nullable))]
    pub based_on: Option<String>,
    #[cfg_attr(test, ts(type = "unknown"))]
    pub theme: Value,
}

impl Wf {
    pub fn describe_base(&self, body: &ThemeDescribeBody) -> Result<ThemeFile, ThemeError> {
        let size = serde_json::to_vec(&body.theme).map_err(anyhow::Error::from)?.len();
        if size > MAX_BODY_BYTES {
            return Err(invalid(format!("a theme file is at most {MAX_BODY_BYTES} bytes")));
        }
        if let Some(base) = body.based_on.as_deref() {
            let rows = self.store.board_themes_all()?;
            let redact = self.redactor();
            let ids = ThemeIdMap::from_rows(&rows, &redact);
            let target = ids.to_raw(base);
            if builtin_theme(target).is_none() && !rows.iter().any(|r| r.kind == THEME && r.id == target) {
                return Err(ThemeError::Missing(format!("no theme {base:?}")));
            }
        }
        validate_theme_file(&body.theme, &[]).map_err(|problems| refused(problems, Vec::new()))
    }

    pub fn read_board_theme(&self) -> anyhow::Result<ThemeRead> {
        let rows = self.store.board_themes_all()?;
        let redact = self.redactor();
        let ids = ThemeIdMap::from_rows(&rows, &redact);
        let library = library(&rows);
        let skin = self.config().board.layout.as_str();
        let view = |mode: Appearance, id: &Option<String>| -> ThemeModeView {
            let (raw_id, picked) = match id {
                Some(id) => (id.as_str(), true),
                None => (skin, false),
            };
            let stored = library.themes.iter().find(|t| t.id == raw_id).cloned().map(|t| ids.map_stored(t, &redact));
            let builtin = builtin_theme(raw_id);
            ThemeModeView {
                id: ids.to_public(raw_id, &redact),
                name: stored
                    .as_ref()
                    .map(|t| t.name.clone())
                    .or_else(|| builtin.map(|t| t.name.clone()))
                    .unwrap_or_default(),
                picked,
                file: stored.map(|t| t.file).or_else(|| builtin.and_then(|t| t.file.clone())),
                palette: resolved(&rows, raw_id).map(|t| t.get(mode).clone()).unwrap_or_default(),
            }
        };
        let active = ActiveModes {
            light: view(Appearance::Light, &library.active.light),
            dark: view(Appearance::Dark, &library.active.dark),
        };
        let bands = FAMILIES
            .iter()
            .map(|f| {
                let band = f.band();
                let mut roles: Vec<String> = FAMILY_PARTS.iter().map(|p| f.role(p)).collect();
                let mut saturated: Vec<String> = SATURATED_PARTS.iter().map(|p| f.role(p)).collect();
                let extra = match f {
                    Family::Blocker => Some(BLOCKER_MARK),
                    Family::Interrupt => Some("header-interrupt"),
                    _ => None,
                };
                if let Some(role) = extra {
                    roles.push(role.into());
                    saturated.push(role.into());
                }
                SignalBand { family: f.name(), band: f.band_name(), from: band.from, to: band.to, roles, saturated }
            })
            .collect();
        let contrast = contrast_pairs()
            .into_iter()
            .map(|p| {
                let under = p.under.into_iter().filter(|u| *u != p.bg).collect();
                ContrastRule { pair: format!("{} on {}", p.fg, p.bg), fg: p.fg, bg: p.bg, min: p.min, under }
            })
            .collect();
        let themes = library.themes.into_iter().map(|t| ids.map_stored(t, &redact)).collect();
        Ok(ThemeRead {
            version: THEME_VERSION,
            default_theme: DEFAULT_THEME_ID.into(),
            max_themes: MAX_THEMES,
            pick: ids.map_pick(library.pick, &redact),
            active,
            builtins: library.builtins,
            themes,
            roles: ROLES.clone(),
            derived: DERIVED.to_vec(),
            opaque: OPAQUE_ROLES.to_vec(),
            source_kinds: SOURCE_KINDS.to_vec(),
            chroma_floor: CHROMA_FLOOR,
            bands,
            interrupt_holders: SLOTS.iter().copied().filter(|s| holds_interrupt_band(s)).collect(),
            contrast,
            rules: rules(),
        })
    }

    pub fn propose_board_theme(
        &self,
        thread: Option<&str>,
        theme: Value,
        based_on: Option<&str>,
    ) -> Result<ThemeProposed, ThemeError> {
        let mut raw = theme;
        let size = serde_json::to_vec(&raw).map_err(anyhow::Error::from)?.len();
        if size > MAX_BODY_BYTES {
            return Err(invalid(format!("a theme file is at most {MAX_BODY_BYTES} bytes")));
        }
        if let Some(obj) = raw.as_object_mut()
            && !obj.contains_key("source")
        {
            obj.insert("source".into(), serde_json::json!({"kind": "ai"}));
        }
        let file = match check_theme("draft", &raw, &[], &BUILTIN_IDS) {
            Ok(checked) => checked.file,
            Err(Rejected { problems, refusals }) => {
                return match refused(problems, refusals) {
                    ThemeError::Refused(r) => Ok(ThemeProposed::Refused(r)),
                    other => Err(other),
                };
            }
        };
        let data = serde_json::to_string(&file).map_err(anyhow::Error::from)?;
        let at = self.now();
        let redact = self.redactor();
        let thread = thread.filter(|t| t.len() <= PROPOSER_MAX).map(str::to_string);
        let token = proposal_token();
        let version = row_version(&row_version(&at, &data), &token);
        let mut id = String::new();
        let mut stored_based_on: Option<String> = based_on.map(str::to_string);
        let rows = self.store.board_theme_batch(&at, |rows| {
            let ids = ThemeIdMap::from_rows(rows, &redact);
            if let Some(base) = based_on {
                let raw_base = ids.to_raw(base);
                if builtin_theme(raw_base).is_none() && !rows.iter().any(|r| r.kind == THEME && r.id == raw_base) {
                    return Err(invalid(format!("basedOn names no theme {base:?}; wf.theme.read() lists them")));
                }
                stored_based_on = Some(raw_base.to_string());
            }
            let marker = serde_json::to_string(&ProposalRow {
                thread: thread.clone(),
                based_on: stored_based_on.clone(),
                at: at.clone(),
                version: row_version(&at, &data),
                token: token.clone(),
                applied: false,
            })
            .map_err(anyhow::Error::from)?;
            let session = thread.as_deref().and_then(|t| session_of_thread(rows, t));
            let reuse = session
                .as_ref()
                .and_then(|(_, s)| s.latest_draft())
                .filter(|draft| proposal_of(rows, draft).is_some_and(|p| p.thread.is_some() && p.thread == thread));
            match reuse {
                Some(draft) => id = draft.to_string(),
                None => {
                    if rows.iter().filter(|r| r.kind == THEME).count() >= MAX_THEMES {
                        return Err(invalid(format!(
                            "the board keeps at most {MAX_THEMES} themes; ask the user to delete one before proposing"
                        )));
                    }
                    id = free_id(rows, &redact(file.name.clone()));
                }
            }
            let mut writes = vec![
                (THEME.to_string(), id.clone(), Some(data.clone())),
                (PROPOSAL.to_string(), id.clone(), Some(marker)),
            ];
            if let Some((sid, mut s)) = session {
                s.add_revision(&id, &file, &at);
                writes.push((SESSION.to_string(), sid, Some(s.data()?)));
            }
            Ok(writes)
        })??;
        let ids = ThemeIdMap::from_rows(&rows, &redact);
        let sheet = sheet(&rows);
        let proposal = ThemeProposal { thread, based_on: stored_based_on, at: at.clone() };
        let theme = ids.map_stored(
            StoredTheme { id, name: file.name.clone(), file, updated_at: at, version, proposal: Some(proposal) },
            &redact,
        );
        Ok(ThemeProposed::Proposed {
            theme: Box::new(theme),
            active: ids.map_active(sheet.active, &redact),
            rev: sheet.rev,
        })
    }
}
