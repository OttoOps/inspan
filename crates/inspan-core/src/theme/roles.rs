use std::collections::BTreeMap;
use std::sync::LazyLock;

pub const GROUP_ROLES: &[&str] = &[
    "canvas",
    "strip",
    "surface",
    "surface-raised",
    "surface-hover",
    "surface-receded",
    "code",
    "code-text",
    "header",
    "header-border",
    "header-text",
    "header-muted",
    "header-hover",
    "border",
    "border-strong",
    "rule",
    "track",
    "text",
    "text-2",
    "text-3",
    "go",
    "go-hover",
    "go-ink",
    "series-1",
    "series-2",
    "series-3",
    "series-4",
    "shadow-pop",
    "flash",
    "brand",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    Interrupt,
    Done,
    Active,
    Blocker,
    Paused,
}

pub const FAMILIES: [Family; 5] = [Family::Interrupt, Family::Done, Family::Active, Family::Blocker, Family::Paused];
pub const FAMILY_PARTS: [&str; 5] = ["fill", "ink", "text", "surface", "border"];
pub const SATURATED_PARTS: [&str; 2] = ["fill", "text"];
pub const BLOCKER_MARK: &str = "blocker-mark";
pub const DERIVED: [&str; 3] = ["header-veil", "header-focus", "header-interrupt"];
pub const CHROMA_FLOOR: f64 = 0.06;

#[derive(Clone, Copy, Debug)]
pub struct HueBand {
    pub from: f64,
    pub to: f64,
}

impl Family {
    pub fn name(self) -> &'static str {
        match self {
            Family::Interrupt => "interrupt",
            Family::Done => "done",
            Family::Active => "active",
            Family::Blocker => "blocker",
            Family::Paused => "paused",
        }
    }

    pub fn band(self) -> HueBand {
        let (from, to) = match self {
            Family::Interrupt => (58.0, 95.0),
            Family::Done => (130.0, 175.0),
            Family::Active => (225.0, 270.0),
            Family::Blocker => (350.0, 38.0),
            Family::Paused => (280.0, 330.0),
        };
        HueBand { from, to }
    }

    pub fn band_name(self) -> &'static str {
        match self {
            Family::Interrupt => "warm amber",
            Family::Done => "green",
            Family::Active => "blue",
            Family::Blocker => "red",
            Family::Paused => "purple",
        }
    }

    pub fn role(self, part: &str) -> String {
        format!("{}-{part}", self.name())
    }
}

pub static ROLES: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
    let mut out = GROUP_ROLES.to_vec();
    for f in FAMILIES {
        for p in FAMILY_PARTS {
            out.push(Box::leak(f.role(p).into_boxed_str()));
        }
    }
    out.push(BLOCKER_MARK);
    out
});

pub static SLOTS: LazyLock<Vec<&'static str>> = LazyLock::new(|| ROLES.iter().copied().chain(DERIVED).collect());

pub fn is_role(name: &str) -> bool {
    ROLES.contains(&name)
}

pub fn in_band(hue: f64, band: HueBand) -> bool {
    if band.from <= band.to { hue >= band.from && hue <= band.to } else { hue >= band.from || hue <= band.to }
}

pub fn holds_interrupt_band(slot: &str) -> bool {
    slot.starts_with("interrupt-") && FAMILY_PARTS.contains(&&slot["interrupt-".len()..])
        || matches!(slot, "go" | "go-hover" | "go-ink" | "header-interrupt")
}

pub fn family_of(slot: &str) -> Option<Family> {
    match slot {
        BLOCKER_MARK => Some(Family::Blocker),
        "header-interrupt" => Some(Family::Interrupt),
        _ => FAMILIES.into_iter().find(|f| slot.starts_with(&format!("{}-", f.name()))),
    }
}

pub fn css_var(slot: &str) -> String {
    format!("--theme-{slot}")
}

pub type Palette = BTreeMap<String, String>;

#[derive(Clone, Debug, PartialEq)]
pub struct Modes<T> {
    pub light: T,
    pub dark: T,
}

impl<T> Modes<T> {
    pub fn get(&self, mode: Appearance) -> &T {
        match mode {
            Appearance::Light => &self.light,
            Appearance::Dark => &self.dark,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum Appearance {
    Light,
    Dark,
}

impl Appearance {
    pub fn other(self) -> Appearance {
        match self {
            Appearance::Light => Appearance::Dark,
            Appearance::Dark => Appearance::Light,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Appearance::Light => "light",
            Appearance::Dark => "dark",
        }
    }

    pub fn parse(s: &str) -> Option<Appearance> {
        match s {
            "light" => Some(Appearance::Light),
            "dark" => Some(Appearance::Dark),
            _ => None,
        }
    }
}
