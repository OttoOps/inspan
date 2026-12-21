use std::collections::BTreeMap;
use std::sync::LazyLock;

use serde::Deserialize;

use super::resolve::{ResolvedTheme, derive, resolve_theme};
use super::roles::{Modes, Palette};
use super::schema::ThemeFile;

const DATA: &str = include_str!("../../../../web/src/theme/builtins.json");
const SHARED: [&str; 6] = ["series-1", "series-2", "series-3", "series-4", "shadow-pop", "flash"];
pub const DEFAULT_THEME_ID: &str = "dispatch";
pub const EXACT_BUILTINS: [&str; 2] = ["dispatch", "workspace"];

#[derive(Deserialize)]
struct PaletteData {
    dark: Palette,
    light: Palette,
}

#[derive(Deserialize)]
struct Data {
    dispatch: PaletteData,
    workspace: PaletteData,
    presets: serde_json::Map<String, serde_json::Value>,
}

pub struct BuiltinTheme {
    pub id: String,
    pub name: String,
    pub theme: ResolvedTheme,
    pub file: Option<ThemeFile>,
}

fn on_dispatch(dispatch: &Palette, own: &Palette) -> Palette {
    let mut out: BTreeMap<String, String> = own.clone();
    for k in SHARED {
        if let Some(v) = dispatch.get(k) {
            out.insert(k.to_string(), v.clone());
        }
    }
    out
}

pub static BUILTIN_THEMES: LazyLock<Vec<BuiltinTheme>> = LazyLock::new(|| {
    let data: Data = serde_json::from_str(DATA).expect("builtins.json is a theme catalog");
    let dispatch = Modes { light: data.dispatch.light, dark: data.dispatch.dark };
    let workspace = Modes {
        light: on_dispatch(&dispatch.light, &data.workspace.light),
        dark: on_dispatch(&dispatch.dark, &data.workspace.dark),
    };
    let mut out = vec![
        BuiltinTheme { id: "dispatch".into(), name: "Dispatch".into(), theme: derive(&dispatch), file: None },
        BuiltinTheme { id: "workspace".into(), name: "Workspace".into(), theme: derive(&workspace), file: None },
    ];
    for (id, raw) in data.presets {
        let file: ThemeFile = serde_json::from_value(raw).expect("a built-in preset is a theme file");
        out.push(BuiltinTheme { id, name: file.name.clone(), theme: resolve_theme(&file), file: Some(file) });
    }
    out
});

pub static BUILTIN_IDS: LazyLock<Vec<&'static str>> =
    LazyLock::new(|| BUILTIN_THEMES.iter().map(|t| t.id.as_str()).collect());

pub fn builtin_theme(id: &str) -> Option<&'static BuiltinTheme> {
    BUILTIN_THEMES.iter().find(|t| t.id == id)
}
