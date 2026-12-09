#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgba {
    pub r: f64,
    pub g: f64,
    pub b: f64,
    pub a: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Oklch {
    pub l: f64,
    pub c: f64,
    pub h: f64,
}

pub const WHITE: Rgba = Rgba { r: 255.0, g: 255.0, b: 255.0, a: 1.0 };
pub const BLACK: Rgba = Rgba { r: 0.0, g: 0.0, b: 0.0, a: 1.0 };
pub const MAX_COLOR_UNITS: usize = 64;

fn css_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0c')
}

fn hex_body(text: &str) -> Option<&str> {
    let hex = text.strip_prefix('#')?;
    (matches!(hex.len(), 3 | 4 | 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit())).then_some(hex)
}

struct Cursor<'a> {
    rest: &'a str,
}

impl<'a> Cursor<'a> {
    fn spaces(&mut self) -> usize {
        let trimmed = self.rest.trim_start_matches(css_space);
        let n = self.rest.len() - trimmed.len();
        self.rest = trimmed;
        n
    }

    fn eat(&mut self, c: char) -> bool {
        match self.rest.strip_prefix(c) {
            Some(r) => {
                self.rest = r;
                true
            }
            None => false,
        }
    }

    fn digits(&mut self) -> usize {
        let n = self.rest.bytes().take_while(u8::is_ascii_digit).count();
        self.rest = &self.rest[n..];
        n
    }

    fn number(&mut self) -> Option<&'a str> {
        let start = self.rest;
        self.eat('-');
        if self.digits() == 0 {
            return None;
        }
        let before_dot = self.rest;
        if self.eat('.') && self.digits() == 0 {
            self.rest = before_dot;
        }
        self.eat('%');
        Some(&start[..start.len() - self.rest.len()])
    }
}

fn rgb_args(text: &str) -> Option<(Vec<&str>, bool)> {
    let lower = text.get(..5).map(str::to_ascii_lowercase);
    let rest = match lower.as_deref() {
        Some("rgba(") => &text[5..],
        _ if text.get(..4).is_some_and(|p| p.eq_ignore_ascii_case("rgb(")) => &text[4..],
        _ => return None,
    };
    let body = rest.strip_suffix(')')?;
    space_form(body).map(|v| (v, false)).or_else(|| comma_form(body).map(|v| (v, true)))
}

fn space_form(body: &str) -> Option<Vec<&str>> {
    let mut c = Cursor { rest: body };
    let mut out = Vec::new();
    c.spaces();
    out.push(c.number()?);
    for _ in 0..2 {
        if c.spaces() == 0 {
            return None;
        }
        out.push(c.number()?);
    }
    c.spaces();
    if c.eat('/') {
        c.spaces();
        out.push(c.number()?);
        c.spaces();
    }
    c.rest.is_empty().then_some(out)
}

fn comma_form(body: &str) -> Option<Vec<&str>> {
    let mut c = Cursor { rest: body };
    let mut out = Vec::new();
    c.spaces();
    out.push(c.number()?);
    c.spaces();
    for _ in 0..2 {
        if !c.eat(',') {
            return None;
        }
        c.spaces();
        out.push(c.number()?);
        c.spaces();
    }
    if c.eat(',') {
        c.spaces();
        out.push(c.number()?);
        c.spaces();
    }
    c.rest.is_empty().then_some(out)
}

fn float(raw: &str) -> f64 {
    raw.trim_end_matches('%').parse().unwrap_or(f64::NAN)
}

fn channel(raw: &str) -> f64 {
    let n = if raw.ends_with('%') { float(raw) / 100.0 * 255.0 } else { float(raw) };
    n.clamp(0.0, 255.0)
}

fn alpha(raw: Option<&str>) -> f64 {
    let Some(raw) = raw else { return 1.0 };
    let n = if raw.ends_with('%') { float(raw) / 100.0 } else { float(raw) };
    n.clamp(0.0, 1.0)
}

pub fn parse_color(input: &str) -> Option<Rgba> {
    let text = input.trim_matches(css_space);
    if let Some(hex) = hex_body(text) {
        let hex: String = if hex.len() <= 4 { hex.chars().flat_map(|d| [d, d]).collect() } else { hex.to_string() };
        let n = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).map(f64::from).unwrap_or(0.0);
        return Some(Rgba { r: n(0), g: n(2), b: n(4), a: if hex.len() == 8 { n(6) / 255.0 } else { 1.0 } });
    }
    let (args, comma) = rgb_args(text)?;
    let (r, g, b) = (args[0], args[1], args[2]);
    if comma && [r, g, b].iter().any(|v| v.ends_with('%')) && ![r, g, b].iter().all(|v| v.ends_with('%')) {
        return None;
    }
    Some(Rgba { r: channel(r), g: channel(g), b: channel(b), a: alpha(args.get(3).copied()) })
}

pub fn js_len(s: &str) -> usize {
    s.encode_utf16().count()
}

pub fn is_color(input: &str) -> bool {
    js_len(input) <= MAX_COLOR_UNITS && parse_color(input).is_some()
}

fn hex2(n: f64) -> String {
    format!("{:02x}", js_round(n.clamp(0.0, 255.0)) as u8)
}

pub fn js_round(n: f64) -> f64 {
    let floor = n.floor();
    if n - floor >= 0.5 { floor + 1.0 } else { floor }
}

pub fn to_hex(c: Rgba) -> String {
    let base = format!("#{}{}{}", hex2(c.r), hex2(c.g), hex2(c.b));
    if c.a >= 1.0 { base } else { format!("{base}{}", hex2(c.a * 255.0)) }
}

fn to_linear(v: f64) -> f64 {
    let s = v / 255.0;
    if s <= 0.04045 { s / 12.92 } else { libm::pow((s + 0.055) / 1.055, 2.4) }
}

fn from_linear(v: f64) -> f64 {
    let s = if v <= 0.0031308 { v * 12.92 } else { 1.055 * libm::pow(v, 1.0 / 2.4) - 0.055 };
    s * 255.0
}

pub fn luminance(c: Rgba) -> f64 {
    0.2126 * to_linear(c.r) + 0.7152 * to_linear(c.g) + 0.0722 * to_linear(c.b)
}

pub fn composite(top: Rgba, under: Rgba) -> Rgba {
    if top.a >= 1.0 {
        return top;
    }
    let a = top.a;
    Rgba {
        r: top.r * a + under.r * (1.0 - a),
        g: top.g * a + under.g * (1.0 - a),
        b: top.b * a + under.b * (1.0 - a),
        a: 1.0,
    }
}

pub fn contrast(fg: Rgba, bg: Rgba) -> f64 {
    let solid_bg = if bg.a >= 1.0 { bg } else { composite(bg, WHITE) };
    let solid_fg = composite(fg, solid_bg);
    let a = luminance(solid_fg);
    let b = luminance(solid_bg);
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn js_hypot(a: f64, b: f64) -> f64 {
    let max = a.abs().max(b.abs());
    if max == 0.0 {
        return 0.0;
    }
    let mut sum = 0.0;
    let mut compensation = 0.0;
    for v in [a, b] {
        let n = v.abs() / max;
        let summand = n * n - compensation;
        let preliminary = sum + summand;
        compensation = (preliminary - sum) - summand;
        sum = preliminary;
    }
    sum.sqrt() * max
}

pub fn to_oklch(c: Rgba) -> Oklch {
    let r = to_linear(c.r);
    let g = to_linear(c.g);
    let b = to_linear(c.b);
    let l = libm::cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
    let m = libm::cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
    let s = libm::cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
    let big_l = 0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s;
    let big_a = 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s;
    let big_b = 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s;
    let h = libm::atan2(big_b, big_a) * 180.0 / std::f64::consts::PI;
    Oklch { l: big_l, c: js_hypot(big_a, big_b), h: if h < 0.0 { h + 360.0 } else { h } }
}

fn cube(v: f64) -> f64 {
    libm::pow(v, 3.0)
}

fn oklch_to_linear(o: Oklch) -> [f64; 3] {
    let rad = o.h * std::f64::consts::PI / 180.0;
    let a = o.c * libm::cos(rad);
    let b = o.c * libm::sin(rad);
    let l = cube(o.l + 0.3963377774 * a + 0.2158037573 * b);
    let m = cube(o.l - 0.1055613458 * a - 0.0638541728 * b);
    let s = cube(o.l - 0.0894841775 * a - 1.291485548 * b);
    [
        4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
        -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
        -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s,
    ]
}

fn in_gamut(rgb: [f64; 3]) -> bool {
    rgb.iter().all(|v| *v >= -1e-4 && *v <= 1.0 + 1e-4)
}

pub fn from_oklch(color: Oklch) -> Rgba {
    let target = Oklch { l: color.l.clamp(0.0, 1.0), c: color.c.max(0.0), h: color.h };
    let mut rgb = oklch_to_linear(target);
    if !in_gamut(rgb) {
        let mut lo = 0.0;
        let mut hi = target.c;
        for _ in 0..24 {
            let mid = (lo + hi) / 2.0;
            if in_gamut(oklch_to_linear(Oklch { c: mid, ..target })) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        rgb = oklch_to_linear(Oklch { c: lo, ..target });
    }
    let ch = |v: f64| js_round(from_linear(v.clamp(0.0, 1.0)));
    Rgba { r: ch(rgb[0]), g: ch(rgb[1]), b: ch(rgb[2]), a: 1.0 }
}

pub fn hue_distance(a: f64, b: f64) -> f64 {
    let d = (a - b).abs() % 360.0;
    if d > 180.0 { 360.0 - d } else { d }
}
