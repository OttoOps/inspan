pub mod builtins;
pub mod color;
pub mod gate;
pub mod generate;
pub mod lossy;
pub mod openvsx;
pub mod resolve;
pub mod roles;
pub mod schema;
pub mod vsix;

use roles::{Appearance, Palette, SLOTS, css_var};

pub fn theme_css(light: Option<&Palette>, dark: Option<&Palette>) -> String {
    let mut out = String::new();
    for (mode, palette) in [(Appearance::Dark, dark), (Appearance::Light, light)] {
        let Some(palette) = palette else { continue };
        out.push_str(&format!("html:root[data-layout][data-theme=\"{}\"] {{\n", mode.name()));
        for slot in SLOTS.iter() {
            if let Some(value) = palette.get(*slot) {
                out.push_str(&format!("  {}: {value};\n", css_var(slot)));
            }
        }
        out.push_str("}\n");
    }
    out
}

#[cfg(test)]
mod parity;
