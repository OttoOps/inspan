use serde::Serialize;
use serde_json::Value;

use super::color::{BLACK, Rgba, WHITE, composite, contrast, parse_color, to_hex, to_oklch};
use super::gate::{band_misses, contrast_misses};
use super::generate::{TEXT_MIN, VEIL_MAX, family_hue, generate, is_dark_canvas, mirror_canvas, readable};
use super::roles::{Appearance, CHROMA_FLOOR, Family, Modes, Palette, in_band};
use super::schema::{Problem, RoleColors, ThemeFile, validate_theme_file, validate_theme_id};

pub type ResolvedTheme = Modes<Palette>;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Refusal {
    pub mode: Appearance,
    pub role: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub pair: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub ratio: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub min: Option<f64>,
    pub message: String,
}

fn overlay(mut base: Palette, colors: Option<&RoleColors>) -> Palette {
    if let Some(colors) = colors {
        base.extend(colors.iter().map(|(k, v)| (k.clone(), v.clone())));
    }
    base
}

pub fn theme_palettes(file: &ThemeFile) -> Modes<Palette> {
    let mode = file.appearance;
    let second = mode.other();
    let variant = file.variants.as_ref().and_then(|v| v.get(second));
    let second_canvas = variant
        .and_then(|v| v.canvas.clone())
        .unwrap_or_else(|| mirror_canvas(&file.canvas, second == Appearance::Light));
    let second_accent = variant.and_then(|v| v.accent.as_deref()).unwrap_or(&file.accent);
    let own = overlay(generate(&file.canvas, &file.accent), file.colors.as_ref());
    let other = overlay(generate(&second_canvas, second_accent), variant.and_then(|v| v.colors.as_ref()));
    match mode {
        Appearance::Light => Modes { light: own, dark: other },
        Appearance::Dark => Modes { light: other, dark: own },
    }
}

fn header_interrupt(text: &str, header: Option<Rgba>, dark_header: bool) -> String {
    let (Some(ink), Some(header)) = (parse_color(text), header) else { return text.to_string() };
    let grounds = [header, composite(Rgba { a: VEIL_MAX, ..(if dark_header { WHITE } else { BLACK }) }, header)];
    if grounds.iter().all(|g| contrast(ink, *g) >= TEXT_MIN) {
        return text.to_string();
    }
    let band = Family::Interrupt.band();
    let mut hues = vec![family_hue(Family::Interrupt)];
    let mut h = band.from;
    while h <= band.to {
        hues.push(h);
        h += 1.0;
    }
    let tries: Vec<Rgba> = hues.iter().map(|h| readable(&grounds, 4.8, *h, 0.13, dark_header, TEXT_MIN)).collect();
    let vivid = tries.iter().find(|c| {
        let o = to_oklch(**c);
        o.c >= CHROMA_FLOOR && in_band(o.h, band) && grounds.iter().all(|g| contrast(**c, *g) >= TEXT_MIN)
    });
    to_hex(*vivid.unwrap_or(&tries[0]))
}

pub fn derive(palettes: &Modes<Palette>) -> ResolvedTheme {
    let one = |mode: Appearance| {
        let p = palettes.get(mode);
        let header = p.get("header").and_then(|h| parse_color(h));
        let dark_header = header.map_or(mode == Appearance::Dark, is_dark_canvas);
        let source = palettes.get(if dark_header { Appearance::Dark } else { Appearance::Light });
        let pick = |role: &str| source.get(role).cloned().unwrap_or_default();
        let mut out = p.clone();
        out.insert("header-veil".into(), if dark_header { "#ffffff" } else { "#000000" }.into());
        out.insert("header-focus".into(), pick("active-text"));
        out.insert("header-interrupt".into(), header_interrupt(&pick("interrupt-text"), header, dark_header));
        out
    };
    Modes { light: one(Appearance::Light), dark: one(Appearance::Dark) }
}

pub fn resolve_theme(file: &ThemeFile) -> ResolvedTheme {
    derive(&theme_palettes(file))
}

pub fn refusals(theme: &ResolvedTheme) -> Vec<Refusal> {
    let mut out = Vec::new();
    for mode in [Appearance::Dark, Appearance::Light] {
        let palette = theme.get(mode);
        let m = mode.name();
        let canvas = palette.get("canvas").map(String::as_str).unwrap_or_default();
        if let Some(c) = parse_color(canvas)
            && is_dark_canvas(c) != (mode == Appearance::Dark)
        {
            let reads = if mode == Appearance::Dark { "light" } else { "dark" };
            out.push(Refusal {
                mode,
                role: "canvas".into(),
                pair: None,
                ratio: None,
                min: None,
                message: format!("{m}: canvas {canvas} reads as {reads}"),
            });
        }
        for b in band_misses(palette) {
            out.push(Refusal {
                mode,
                role: b.role,
                pair: None,
                ratio: None,
                min: None,
                message: format!("{m}: {}", b.message),
            });
        }
        for c in contrast_misses(palette) {
            out.push(Refusal {
                mode,
                message: format!("{m}: {} reaches {}:1 as {}, needs {}:1", c.fg, c.ratio, c.pair, c.min),
                role: c.fg,
                pair: Some(c.pair),
                ratio: Some(c.ratio),
                min: Some(c.min),
            });
        }
    }
    out
}

#[derive(Clone, Debug, PartialEq)]
pub struct CheckedTheme {
    pub file: ThemeFile,
    pub theme: ResolvedTheme,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Rejected {
    pub problems: Vec<Problem>,
    pub refusals: Vec<Refusal>,
}

pub fn check_theme(
    id: &str,
    raw: &Value,
    lone_surrogates: &[String],
    builtin_ids: &[&str],
) -> Result<CheckedTheme, Rejected> {
    let id_problem = validate_theme_id(id, builtin_ids);
    match (id_problem, validate_theme_file(raw, lone_surrogates)) {
        (None, Ok(file)) => {
            let theme = resolve_theme(&file);
            let refusals = refusals(&theme);
            if refusals.is_empty() {
                Ok(CheckedTheme { file, theme })
            } else {
                Err(Rejected { problems: Vec::new(), refusals })
            }
        }
        (id_problem, parsed) => Err(Rejected {
            problems: id_problem.into_iter().chain(parsed.err().unwrap_or_default()).collect(),
            refusals: Vec::new(),
        }),
    }
}
