use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use metis_gateway_contract::account::{AVATAR_PIXELS, AccountName, Avatar};
use sha2::{Digest, Sha256};

const SATURATION: u16 = 55;
const MIN_CONTRAST: f64 = 4.5;
const LIGHTNESS_STEP: u16 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Colour {
    pub hue: u16,
    pub saturation: u16,
    pub lightness: u16,
}

impl Colour {
    fn css(self) -> String {
        format!("hsl({} {}% {}%)", self.hue, self.saturation, self.lightness)
    }

    fn luminance(self) -> f64 {
        let saturation = f64::from(self.saturation) / 100.0;
        let lightness = f64::from(self.lightness) / 100.0;
        let chroma = (1.0 - 2.0_f64.mul_add(lightness, -1.0).abs()) * saturation;
        let sector = f64::from(self.hue) / 60.0;
        let second = chroma * (1.0 - (sector % 2.0 - 1.0).abs());
        let (red, green, blue) = match self.hue / 60 {
            0 => (chroma, second, 0.0),
            1 => (second, chroma, 0.0),
            2 => (0.0, chroma, second),
            3 => (0.0, second, chroma),
            4 => (second, 0.0, chroma),
            _ => (chroma, 0.0, second),
        };
        let offset = lightness - chroma / 2.0;
        let linear = |channel: f64| {
            let value = channel + offset;
            if value <= 0.040_45 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.0722_f64.mul_add(
            linear(blue),
            0.2126_f64.mul_add(linear(red), 0.7152 * linear(green)),
        )
    }
}

#[must_use]
pub fn contrast(left: Colour, right: Colour) -> f64 {
    let (a, b) = (left.luminance(), right.luminance());
    let (light, dark) = if a > b { (a, b) } else { (b, a) };
    (light + 0.05) / (dark + 0.05)
}

#[must_use]
pub fn colours(name: &AccountName) -> (Colour, Colour) {
    let digest = Sha256::digest(name.as_str().as_bytes());
    let byte = |index: usize| u16::from(digest.get(index).copied().unwrap_or(0));
    let hue = |high: usize, low: usize| (byte(high) * 256 + byte(low)) % 360;
    let dark_background = byte(4) % 2 == 0;
    let (mut background, mut text) = if dark_background { (30, 92) } else { (88, 25) };
    loop {
        let pair = (
            Colour {
                hue: hue(0, 1),
                saturation: SATURATION,
                lightness: background,
            },
            Colour {
                hue: hue(2, 3),
                saturation: SATURATION,
                lightness: text,
            },
        );
        if contrast(pair.0, pair.1) >= MIN_CONTRAST || background.abs_diff(text) >= 100 {
            return pair;
        }
        if dark_background {
            background = background.saturating_sub(LIGHTNESS_STEP);
            text = (text + LIGHTNESS_STEP).min(100);
        } else {
            background = (background + LIGHTNESS_STEP).min(100);
            text = text.saturating_sub(LIGHTNESS_STEP);
        }
    }
}

#[must_use]
pub fn initials(name: &AccountName) -> String {
    name.as_str()
        .split(['.', '-', '_'])
        .filter_map(|part| part.chars().next())
        .take(2)
        .flat_map(char::to_uppercase)
        .collect()
}

#[must_use]
pub fn generated(name: &AccountName) -> String {
    let (background, text) = colours(name);
    let size = AVATAR_PIXELS;
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{size}" height="{size}" viewBox="0 0 {size} {size}"><rect width="{size}" height="{size}" fill="{}"/><text x="50%" y="50%" fill="{}" font-family="system-ui, sans-serif" font-size="56" font-weight="600" text-anchor="middle" dominant-baseline="central">{}</text></svg>"#,
        background.css(),
        text.css(),
        initials(name)
    );
    format!("data:image/svg+xml;base64,{}", STANDARD.encode(svg))
}

#[must_use]
pub fn uploaded(avatar: &Avatar) -> String {
    format!("data:image/webp;base64,{}", STANDARD.encode(avatar.bytes()))
}

#[cfg(test)]
mod tests;
