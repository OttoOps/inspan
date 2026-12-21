use super::color::{Rgba, composite, contrast, js_round, parse_color, to_oklch};
use super::generate::VEIL_MAX;
use super::roles::{
    CHROMA_FLOOR, FAMILIES, Family, Palette, SATURATED_PARTS, SLOTS, family_of, holds_interrupt_band, in_band,
};

pub const HEADER_VEILED: &str = "header-veiled";
pub const OPAQUE_ROLES: [&str; 4] = ["canvas", "surface", "header", "code"];

const SURFACES: [&str; 6] = ["canvas", "strip", "surface", "surface-raised", "surface-hover", "surface-receded"];
const LINE_BACKS: [&str; 3] = ["canvas", "surface", "surface-raised"];
const BODY: [&str; 3] = ["canvas", "surface", "surface-raised"];
const BODY_AND_HEADER: [&str; 4] = ["canvas", "surface", "surface-raised", "header"];

#[derive(Clone, Debug)]
pub struct ContrastPair {
    pub fg: String,
    pub bg: String,
    pub min: f64,
    pub under: Vec<&'static str>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ContrastMiss {
    pub pair: String,
    pub fg: String,
    pub ratio: f64,
    pub min: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BandMiss {
    pub role: String,
    pub message: String,
}

fn grounds(bg: &str) -> Vec<&'static str> {
    if bg == "strip" { vec!["canvas"] } else { BODY.to_vec() }
}

fn text(fg: &str, bg: &str, under: Option<&[&'static str]>) -> ContrastPair {
    ContrastPair {
        fg: fg.to_string(),
        bg: bg.to_string(),
        min: 4.5,
        under: under.map(<[_]>::to_vec).unwrap_or_else(|| grounds(bg)),
    }
}

fn line(fg: &str, bg: &str) -> ContrastPair {
    ContrastPair { fg: fg.to_string(), bg: bg.to_string(), min: 3.0, under: grounds(bg) }
}

pub fn contrast_pairs() -> Vec<ContrastPair> {
    let mut out = Vec::new();
    for fg in ["text", "text-2", "text-3"] {
        for bg in SURFACES {
            out.push(text(fg, bg, None));
        }
    }
    out.push(text("header-text", "header", None));
    out.push(text("header-muted", "header", None));
    out.push(text("header-text", HEADER_VEILED, None));
    out.push(text("header-muted", HEADER_VEILED, None));
    out.push(text("header-interrupt", "header", None));
    out.push(text("header-interrupt", HEADER_VEILED, None));
    out.push(text("header-text", "header-hover", Some(&["header"])));
    out.push(text("header-interrupt", "header-hover", Some(&["header"])));
    out.push(text("code-text", "code", None));
    out.push(text("text", "code", None));
    out.push(text("text-2", "code", None));
    out.push(text("interrupt-text", "strip", None));
    for f in FAMILIES {
        let strip_too: &[&'static str] = &["canvas", "surface", "surface-raised", "strip"];
        let under: &[&'static str] = if f == Family::Interrupt { strip_too } else { &BODY };
        out.push(text(&f.role("text"), &f.role("surface"), Some(under)));
        out.push(text("text", &f.role("surface"), None));
        out.push(text(&f.role("text"), "canvas", None));
        out.push(text(&f.role("ink"), &f.role("fill"), None));
    }
    out.push(text("go-ink", "go", Some(&BODY_AND_HEADER)));
    out.push(text("go-ink", "go-hover", Some(&BODY_AND_HEADER)));
    out.push(text("canvas", "active-fill", None));
    for bg in LINE_BACKS {
        out.push(line("border-strong", bg));
    }
    out.push(line("blocker-mark", "surface"));
    out.push(line("header-focus", "header"));
    out.push(line("brand", "header"));
    out
}

fn color_of(palette: &Palette, slot: &str) -> Option<Rgba> {
    palette.get(slot).and_then(|v| parse_color(v))
}

fn on_ground(palette: &Palette, slot: &str) -> Option<Rgba> {
    let under: &[&str] = if slot.starts_with("header-") { &["header"] } else { &["surface"] };
    on_grounds(palette, slot, under).into_iter().next()
}

fn on_grounds(palette: &Palette, slot: &str, under: &[&str]) -> Vec<Rgba> {
    if slot == HEADER_VEILED {
        return match (color_of(palette, "header"), color_of(palette, "header-veil")) {
            (Some(header), Some(veil)) => vec![composite(Rgba { a: VEIL_MAX, ..veil }, header)],
            _ => Vec::new(),
        };
    }
    let Some(color) = color_of(palette, slot) else { return Vec::new() };
    if color.a >= 1.0 {
        return vec![color];
    }
    let grounds: Vec<Rgba> = under
        .iter()
        .filter(|u| **u != slot)
        .filter_map(|u| {
            let ground = color_of(palette, u)?;
            if ground.a >= 1.0 {
                return Some(ground);
            }
            let base = color_of(palette, if *u == "strip" { "canvas" } else { "surface" })?;
            (base.a >= 1.0).then(|| composite(ground, base))
        })
        .collect();
    if grounds.is_empty() { vec![color] } else { grounds.into_iter().map(|g| composite(color, g)).collect() }
}

pub fn round2(n: f64) -> f64 {
    (n * 100.0).floor() / 100.0
}

pub fn contrast_misses(palette: &Palette) -> Vec<ContrastMiss> {
    let mut misses = Vec::new();
    for p in contrast_pairs() {
        let bgs = on_grounds(palette, &p.bg, &p.under);
        let Some(fg) = color_of(palette, &p.fg) else { continue };
        if bgs.is_empty() {
            continue;
        }
        let ratio = bgs.iter().map(|bg| contrast(fg, *bg)).fold(f64::INFINITY, f64::min);
        if ratio < p.min {
            misses.push(ContrastMiss {
                pair: format!("{} on {}", p.fg, p.bg),
                fg: p.fg,
                ratio: round2(ratio),
                min: p.min,
            });
        }
    }
    misses
}

fn part_of(role: &str, family: Family) -> &str {
    match role {
        "header-interrupt" => "text",
        "blocker-mark" => "fill",
        _ => &role[family.name().len() + 1..],
    }
}

pub fn js_number(n: f64) -> String {
    if n == n.trunc() && n.abs() < 1e21 { format!("{}", n as i64) } else { format!("{n}") }
}

pub fn band_misses(palette: &Palette) -> Vec<BandMiss> {
    let mut misses = Vec::new();
    let interrupt = Family::Interrupt.band();
    for role in SLOTS.iter().copied() {
        let Some(color) = on_ground(palette, role) else { continue };
        let o = to_oklch(color);
        let hue = js_number(js_round(o.h));
        let chroma = js_number(js_round(o.c * 1000.0) / 1000.0);
        let saturated = o.c >= CHROMA_FLOOR;
        if let Some(family) = family_of(role) {
            let band = family.band();
            let part = part_of(role, family);
            let name = family.name();
            if SATURATED_PARTS.contains(&part) && !saturated {
                misses.push(BandMiss {
                    role: role.to_string(),
                    message: format!(
                        "{role} needs chroma of at least {CHROMA_FLOOR} to carry the {name} signal, has {chroma}"
                    ),
                });
                continue;
            }
            if saturated && !in_band(o.h, band) {
                misses.push(BandMiss {
                    role: role.to_string(),
                    message: format!(
                        "{role} hue {hue} leaves the {} {name} band ({} to {})",
                        family.band_name(),
                        band.from,
                        band.to
                    ),
                });
                continue;
            }
        }
        if saturated && in_band(o.h, interrupt) && !holds_interrupt_band(role) {
            misses.push(BandMiss {
                role: role.to_string(),
                message: format!(
                    "{role} hue {hue} falls in the reserved interrupt band ({} to {})",
                    interrupt.from, interrupt.to
                ),
            });
        }
    }
    misses
}
