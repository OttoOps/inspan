use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::contexts::name_order;
use crate::store::LayoutRow;
use crate::theme::builtins::{BUILTIN_IDS, BUILTIN_THEMES, DEFAULT_THEME_ID, EXACT_BUILTINS, builtin_theme};
use crate::theme::lossy;
use crate::theme::resolve::{Refusal, Rejected, ResolvedTheme, check_theme};
use crate::theme::roles::{Appearance, Palette};
use crate::theme::schema::{
    MODE_IDS, Problem, TEXT_FIELDS, THEME_VERSION, ThemeFile, validate_theme_file, validate_theme_id,
};
use crate::theme::theme_css;
use crate::wf::Wf;

pub const MAX_THEMES: usize = 50;
pub const MAX_BODY_BYTES: usize = 32 * 1024;
const THEME: &str = "theme";
const PICK: &str = "pick";
const PICK_ID: &str = "active";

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
pub struct ThemePicked {
    pub pick: Option<ThemePick>,
    pub previous: Option<ThemePick>,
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

#[derive(Debug)]
pub enum ThemeError {
    Invalid(String),
    Refused(ThemeRefused),
    Missing(String),
    Protected(String),
    Conflict(String),
    Store(anyhow::Error),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ThemeExpect {
    if_match: Option<EntityTags>,
    if_none_match: Option<EntityTags>,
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
        }
    }

    fn check(&self, id: &str, rows: &[LayoutRow]) -> Result<(), ThemeError> {
        let current =
            rows.iter().find(|r| r.kind == THEME && r.id == id).map(|row| row_version(&row.updated_at, &row.data));
        if let Some(tags) = &self.if_match
            && !tags.matches(current.as_deref())
        {
            return Err(ThemeError::Conflict(match current {
                None => format!("the theme {id:?} was deleted since it was read"),
                Some(_) => format!("the theme {id:?} changed since it was read; reload the themes and try again"),
            }));
        }
        if let Some(tags) = &self.if_none_match
            && tags.matches(current.as_deref())
        {
            return Err(ThemeError::Conflict(match tags {
                EntityTags::Any => format!("a theme {id:?} already exists; reload the themes and try again"),
                EntityTags::List(_) => {
                    format!(
                        "the theme {id:?} still has a version the request excluded; reload the themes and try again"
                    )
                }
            }));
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

fn read_theme(row: &LayoutRow) -> Option<StoredTheme> {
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
        version: row_version(&row.updated_at, &row.data),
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

impl Wf {
    pub fn board_theme_sheet(&self) -> anyhow::Result<ThemeSheet> {
        Ok(sheet(&self.store.board_themes_all()?))
    }

    pub fn board_themes(&self) -> anyhow::Result<BoardThemes> {
        let rows = self.store.board_themes_all()?;
        let mut themes = Vec::new();
        let mut discarded = Vec::new();
        for row in &rows {
            match row.kind.as_str() {
                THEME => match read_theme(row) {
                    Some(t) => themes.push(t),
                    None => discarded.push(row.id.clone()),
                },
                PICK if row.id == PICK_ID && read_pick(&rows).is_some() => {}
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
        let sheet = sheet(&rows);
        Ok(BoardThemes {
            version: THEME_VERSION,
            default_theme: DEFAULT_THEME_ID.into(),
            max_themes: MAX_THEMES,
            builtins,
            themes,
            pick: read_pick(&rows),
            active: sheet.active,
            rev: sheet.rev,
            discarded,
        })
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
        let (created, rows) = self.store.board_theme_put(THEME, id, &data, &at, |rows| {
            expect.check(id, rows)?;
            if rows.iter().any(|r| r.kind == THEME && r.id == id) {
                return Ok(());
            }
            if rows.iter().filter(|r| r.kind == THEME).count() >= MAX_THEMES {
                return Err(invalid(format!("the board keeps at most {MAX_THEMES} themes")));
            }
            match read_pick(rows) {
                Some(pick) if pick.names(id) => Err(invalid(format!(
                    "the board's pick still names the deleted theme {id:?}; pick a theme again before saving it"
                ))),
                _ => Ok(()),
            }
        })??;
        let sheet = sheet(&rows);
        let version = row_version(&at, &data);
        let theme = StoredTheme { id: id.to_string(), name: file.name.clone(), file, updated_at: at, version };
        Ok((created, ThemeSaved { theme, active: sheet.active, rev: sheet.rev }))
    }

    pub fn delete_board_theme(&self, id: &str, expect: &ThemeExpect) -> Result<ThemeDeleted, ThemeError> {
        if let Some(name) = reserved(id) {
            let what = if builtin_theme(id).is_some() { "a built-in theme" } else { "a reserved theme id" };
            return Err(ThemeError::Protected(format!("{name:?} is {what} and cannot be deleted")));
        }
        let (deleted, rows) = self.store.board_theme_delete(THEME, id, |deleted, before, rows| {
            if deleted {
                expect.check(id, before)?;
            }
            match read_pick(rows) {
                Some(pick) if deleted && pick.names(id) => {
                    Err(invalid(format!("{id:?} is the board's picked theme; pick another theme before deleting it")))
                }
                _ => Ok(()),
            }
        })??;
        if !deleted {
            return Err(ThemeError::Missing(format!("no theme {id:?}")));
        }
        let sheet = sheet(&rows);
        Ok(ThemeDeleted { deleted: id.to_string(), active: sheet.active, rev: sheet.rev })
    }

    pub fn pick_board_theme(&self, raw: &[u8]) -> Result<ThemePicked, ThemeError> {
        let body: ThemePickBody = serde_json::from_slice(raw).map_err(|e| invalid(format!("bad request body: {e}")))?;
        if body.version != THEME_VERSION {
            return Err(invalid(format!(
                "unsupported theme pick version {}; this inspan saves version {THEME_VERSION}",
                body.version
            )));
        }
        let write = pick_write(raw, body)?;
        let asked: Vec<String> = match &write {
            PickWrite::Both(one) | PickWrite::Light(one) | PickWrite::Dark(one) => one.iter().cloned().collect(),
            PickWrite::Pair(light, dark) => light.iter().chain(dark).cloned().collect(),
        };
        let mut previous = None;
        let mut pick = None;
        let at = self.now();
        let rows = self.store.board_theme_write(PICK, PICK_ID, &at, |rows| {
            previous = read_pick(rows);
            let (light, dark) = match write {
                PickWrite::Both(one) => (one.clone(), one),
                PickWrite::Pair(light, dark) => (light, dark),
                PickWrite::Light(light) => (light, previous.as_ref().and_then(|p| p.dark.clone())),
                PickWrite::Dark(dark) => (previous.as_ref().and_then(|p| p.light.clone()), dark),
            };
            for id in &asked {
                if !exists(rows, id) {
                    return Err(invalid(format!("no theme {id:?}")));
                }
            }
            if light.is_none() && dark.is_none() {
                return Ok(None);
            }
            let doc = ThemePickBody { version: THEME_VERSION, theme: None, light: light.clone(), dark: dark.clone() };
            pick = Some(ThemePick { light, dark });
            Ok(Some(serde_json::to_string(&doc).map_err(anyhow::Error::from)?))
        })??;
        let sheet = sheet(&rows);
        Ok(ThemePicked { pick, previous, active: sheet.active, rev: sheet.rev })
    }
}
