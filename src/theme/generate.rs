use super::color::{
    BLACK, Oklch, Rgba, WHITE, composite, contrast, from_oklch, hue_distance, luminance, parse_color, to_hex, to_oklch,
};
use super::roles::{CHROMA_FLOOR, Family, Palette, in_band};

pub const VEIL_MAX: f64 = 0.16;
pub const DARK_LUMINANCE: f64 = 0.179;
pub const TEXT_TARGET: f64 = 7.0;
pub const TEXT_MIN: f64 = 4.5;
pub const LINE_MIN: f64 = 3.0;

const ACTIVE_FALLBACK_HUE: f64 = 250.0;
const BAND_MARGIN: f64 = 6.0;

pub fn family_hue(f: Family) -> f64 {
    match f {
        Family::Interrupt => 72.0,
        Family::Done => 158.0,
        Family::Blocker => 27.0,
        Family::Paused => 295.0,
        Family::Active => ACTIVE_FALLBACK_HUE,
    }
}

fn rgba(text: &str) -> Rgba {
    parse_color(text).unwrap_or(BLACK)
}

fn min_ratio(fg: Rgba, bgs: &[Rgba]) -> f64 {
    bgs.iter().map(|bg| contrast(fg, *bg)).fold(f64::INFINITY, f64::min)
}

fn lightest(bgs: &[Rgba]) -> f64 {
    bgs.iter().map(|b| to_oklch(*b).l).fold(f64::NEG_INFINITY, f64::max)
}

fn darkest(bgs: &[Rgba]) -> f64 {
    bgs.iter().map(|b| to_oklch(*b).l).fold(f64::INFINITY, f64::min)
}

pub fn black_or_white(bgs: &[Rgba]) -> Rgba {
    if min_ratio(BLACK, bgs) >= min_ratio(WHITE, bgs) { BLACK } else { WHITE }
}

pub fn solve(bgs: &[Rgba], target: f64, hue: f64, chroma: f64, lighter: bool) -> Rgba {
    let at = |l: f64| from_oklch(Oklch { l, c: chroma, h: hue });
    let ratio = |l: f64| min_ratio(at(l), bgs);
    if lighter {
        let mut lo = lightest(bgs);
        let mut hi = 1.0;
        if ratio(hi) < target {
            return at(hi);
        }
        for _ in 0..28 {
            let mid = (lo + hi) / 2.0;
            if ratio(mid) >= target {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        return at(hi);
    }
    let mut lo = 0.0;
    let mut hi = darkest(bgs);
    if ratio(lo) < target {
        return at(lo);
    }
    for _ in 0..28 {
        let mid = (lo + hi) / 2.0;
        if ratio(mid) >= target {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    at(lo)
}

pub fn readable(bgs: &[Rgba], target: f64, hue: f64, chroma: f64, lighter: bool, floor: f64) -> Rgba {
    let passes = |c: &Rgba| min_ratio(*c, bgs) >= floor;
    let vivid = |c: &Rgba| chroma < CHROMA_FLOOR || to_oklch(*c).c >= CHROMA_FLOOR;
    let tries: Vec<Rgba> = [lighter, !lighter]
        .into_iter()
        .flat_map(|side| [solve(bgs, target, hue, chroma, side), solve(bgs, floor, hue, chroma, side)])
        .collect();
    tries
        .iter()
        .find(|c| passes(c) && vivid(c))
        .or_else(|| tries.iter().find(|c| passes(c)))
        .copied()
        .unwrap_or_else(|| black_or_white(bgs))
}

fn ink_on(fill: Rgba, hue: f64) -> Rgba {
    let lighter = min_ratio(WHITE, &[fill]) > min_ratio(BLACK, &[fill]);
    readable(&[fill], TEXT_TARGET, hue, 0.03, lighter, TEXT_MIN)
}

fn shift(base: Oklch, dl: f64, chroma: Option<f64>, hue: Option<f64>) -> Rgba {
    from_oklch(Oklch { l: base.l + dl, c: chroma.unwrap_or(base.c), h: hue.unwrap_or(base.h) })
}

fn with_alpha(c: Rgba, a: f64) -> String {
    to_hex(Rgba { a, ..c })
}

pub fn active_hue(accent: Oklch) -> f64 {
    if accent.c < CHROMA_FLOOR / 2.0 {
        return ACTIVE_FALLBACK_HUE;
    }
    let band = Family::Active.band();
    let from = band.from + BAND_MARGIN;
    let to = band.to - BAND_MARGIN;
    if accent.h >= from && accent.h <= to {
        return accent.h;
    }
    if hue_distance(accent.h, from) < hue_distance(accent.h, to) { from } else { to }
}

pub fn is_dark_canvas(canvas: Rgba) -> bool {
    luminance(canvas) < DARK_LUMINANCE
}

pub fn mirror_canvas(canvas: &str, to_light: bool) -> String {
    let c = to_oklch(rgba(canvas));
    to_hex(from_oklch(Oklch {
        l: if to_light { 0.975 } else { 0.17 },
        c: c.c.min(if to_light { 0.012 } else { 0.02 }),
        h: c.h,
    }))
}

struct Tones {
    fill: Rgba,
    ink: Rgba,
    text: Rgba,
    surface: Rgba,
    border: Rgba,
}

pub fn generate(canvas_text: &str, accent_text: &str) -> Palette {
    let canvas = rgba(canvas_text);
    let accent = to_oklch(rgba(accent_text));
    let dark = is_dark_canvas(canvas);
    let base = to_oklch(canvas);
    let tint_hue = if base.c > 0.01 { base.h } else { accent.h };
    let tint = base.c.min(0.035);
    let ground = Oklch { l: base.l, c: tint, h: tint_hue };
    let step = |dl: f64| shift(ground, if dark { dl } else { -dl }, None, None);
    let up = |dl: f64| shift(ground, dl, None, None);

    let strip = if dark { step(0.02) } else { up(0.02) };
    let surface = if dark { step(0.03) } else { up(0.025) };
    let raised = if dark { step(0.055) } else { up(0.01) };
    let hover = step(if dark { 0.085 } else { 0.03 });
    let receded = step(0.012);
    let code = step(if dark { 0.11 } else { 0.045 });
    let header = if dark { step(if base.l > 0.3 { -0.06 } else { 0.06 }) } else { surface };
    let header_border = if dark { step(0.15) } else { step(0.12) };
    let border = step(0.12);
    let track = step(0.15);
    let rule = step(if dark { 0.24 } else { 0.45 });
    let surfaces = [canvas, strip, surface, raised, hover, receded];
    let lighter = dark;

    let text = readable(&surfaces, TEXT_TARGET, tint_hue, tint / 2.0, lighter, TEXT_MIN);
    let text2 = readable(&surfaces, 5.5, tint_hue, tint / 2.0, lighter, TEXT_MIN);
    let text3 = readable(&surfaces, 4.6, tint_hue, tint / 2.0, lighter, TEXT_MIN);
    let border_strong = readable(&[canvas, surface, raised], 3.2, tint_hue, tint, lighter, LINE_MIN);
    let dark_header = is_dark_canvas(header);
    let veiled = composite(Rgba { a: VEIL_MAX, ..(if dark_header { WHITE } else { BLACK }) }, header);
    let header_text = readable(&[header, veiled], TEXT_TARGET, tint_hue, tint / 2.0, dark_header, TEXT_MIN);
    let header_muted = readable(&[header, veiled], 4.8, tint_hue, tint, dark_header, TEXT_MIN);
    let code_text = readable(&[code], TEXT_TARGET, tint_hue, tint / 2.0, lighter, TEXT_MIN);

    let text_bgs = [canvas, surface, raised];
    let family = |hue: f64, fill_l: f64, fill_c: f64| {
        let mut fill = from_oklch(Oklch { l: fill_l, c: fill_c, h: hue });
        let ink = ink_on(fill, hue);
        let surface = if dark {
            shift(ground, 0.04, Some(0.03), Some(hue))
        } else {
            from_oklch(Oklch { l: (base.l + 0.01).min(0.985), c: 0.025, h: hue })
        };
        let border =
            if dark { shift(ground, 0.2, Some(0.07), Some(hue)) } else { shift(ground, -0.17, Some(0.08), Some(hue)) };
        let text = readable(&[text_bgs[0], text_bgs[1], text_bgs[2], surface], 4.8, hue, 0.13, lighter, TEXT_MIN);
        if min_ratio(ink, &[fill]) < TEXT_MIN {
            fill = solve(&[ink], TEXT_MIN, hue, fill_c, is_dark_canvas(ink));
        }
        Tones { fill, ink, text, surface, border }
    };

    let a_hue = active_hue(accent);
    let interrupt = family(family_hue(Family::Interrupt), if dark { 0.73 } else { 0.68 }, 0.15);
    let done = family(family_hue(Family::Done), if dark { 0.66 } else { 0.54 }, 0.13);
    let mut active = family(a_hue, if dark { 0.68 } else { 0.53 }, accent.c.clamp(0.12, 0.19));
    if min_ratio(canvas, &[active.fill]) < TEXT_MIN {
        active.fill = solve(&[canvas], TEXT_MIN + 0.1, a_hue, 0.14, lighter);
    }
    let blocker = family(family_hue(Family::Blocker), if dark { 0.56 } else { 0.54 }, 0.19);
    let paused = family(family_hue(Family::Paused), if dark { 0.76 } else { 0.5 }, 0.14);
    let blocker_mark = readable(&[surface, canvas], 3.4, family_hue(Family::Blocker), 0.19, lighter, LINE_MIN);

    let go_hover = shift(to_oklch(interrupt.fill), if dark { 0.04 } else { -0.05 }, None, None);
    let brand_seed = if accent.c >= CHROMA_FLOOR && !in_band(accent.h, Family::Interrupt.band()) {
        accent
    } else {
        to_oklch(active.fill)
    };
    let brand = readable(&[header], 3.2, brand_seed.h, brand_seed.c, is_dark_canvas(header), LINE_MIN);
    let series = |hue: f64| from_oklch(Oklch { l: if dark { 0.79 } else { 0.53 }, c: 0.12, h: hue });

    let mut p = Palette::new();
    let mut put = |role: &str, value: String| {
        p.insert(role.to_string(), value);
    };
    for (role, c) in [
        ("canvas", canvas),
        ("strip", strip),
        ("surface", surface),
        ("surface-raised", raised),
        ("surface-hover", hover),
        ("surface-receded", receded),
        ("code", code),
        ("code-text", code_text),
        ("header", header),
        ("header-border", header_border),
        ("header-text", header_text),
        ("header-muted", header_muted),
        ("header-hover", veiled),
        ("border", border),
        ("border-strong", border_strong),
        ("rule", rule),
        ("track", track),
        ("text", text),
        ("text-2", text2),
        ("text-3", text3),
        ("go", interrupt.fill),
        ("go-hover", go_hover),
        ("go-ink", interrupt.ink),
        ("series-1", series(a_hue)),
        ("series-2", series(50.0)),
        ("series-3", series(186.0)),
        ("series-4", series(312.0)),
        ("brand", brand),
        ("blocker-mark", blocker_mark),
    ] {
        put(role, to_hex(c));
    }
    put("shadow-pop", if dark { "#00000073".to_string() } else { with_alpha(rgba("#0f172a"), 0.14) });
    put("flash", with_alpha(done.fill, 0.18));
    for (f, t) in [
        (Family::Interrupt, &interrupt),
        (Family::Done, &done),
        (Family::Active, &active),
        (Family::Blocker, &blocker),
        (Family::Paused, &paused),
    ] {
        for (part, c) in
            [("fill", t.fill), ("ink", t.ink), ("text", t.text), ("surface", t.surface), ("border", t.border)]
        {
            put(&f.role(part), to_hex(c));
        }
    }
    p
}
