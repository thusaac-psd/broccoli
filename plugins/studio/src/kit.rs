//! A contest's brand kit: the pictures and colours its slates bind to
//! (`kit:logo`, a `kit` background, the sponsors block, the accent and
//! secondary colour roles). Kept off wasm so its checks unit-test on the
//! host.
//!
//! The kit is read live: a change shows on every slate that binds to it,
//! the one on air included.

use serde::{Deserialize, Serialize};

use crate::slate::is_hash;

/// The most sponsor logos a kit holds.
pub const SPONSORS_MAX: usize = 24;

/// A brand kit as stored and drawn. Every slot may be empty: a slate
/// binding to an empty slot draws nothing there.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Kit {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo: Option<String>,
    /// Whether the logo fills its picture edge to edge, as a logo on a
    /// white background does, measured by the browser that set it: such a
    /// logo is drawn on a rounded card rather than as a hard rectangle.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub logo_opaque: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wordmark: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
    /// In the order the sponsors block draws them.
    #[serde(default)]
    pub sponsors: Vec<Sponsor>,
    /// `#rrggbb`, for the accent colour role.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent: Option<String>,
    /// `#rrggbb`, for the secondary colour role.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secondary: Option<String>,
    #[serde(default)]
    pub tone: Tone,
}

/// One sponsor's logo.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sponsor {
    pub asset: String,
    /// The logo's average luminance, 0 (black) to 1 (white), measured by
    /// the browser that added it: a dark logo on a dark frame is drawn on a
    /// light plate.
    pub luma: f64,
    /// Whether the logo fills its picture edge to edge, measured the same
    /// way: such a logo is drawn on a rounded card.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub opaque: bool,
}

/// Whether the slates draw light text on a dark frame or the reverse.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tone {
    #[default]
    Dark,
    Light,
}

/// `#` and six lowercase hex digits.
fn is_colour(text: &str) -> bool {
    text.len() == 7
        && text.starts_with('#')
        && text[1..]
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl Kit {
    /// Why this kit can't be saved, if it can't.
    pub fn check(&self) -> Result<(), String> {
        for (slot, asset) in [
            ("logo", &self.logo),
            ("wordmark", &self.wordmark),
            ("background", &self.background),
        ] {
            if asset.as_deref().is_some_and(|a| !is_hash(a)) {
                return Err(format!("the {slot} names a broadcast picture's hash"));
            }
        }
        if self.sponsors.len() > SPONSORS_MAX {
            return Err(format!("a kit holds at most {SPONSORS_MAX} sponsor logos"));
        }
        for (i, sponsor) in self.sponsors.iter().enumerate() {
            if !is_hash(&sponsor.asset) {
                return Err(format!(
                    "sponsor {}: names a broadcast picture's hash",
                    i + 1
                ));
            }
            if !(0.0..=1.0).contains(&sponsor.luma) {
                return Err(format!("sponsor {}: luma is 0 to 1", i + 1));
            }
            if self.sponsors[..i].iter().any(|s| s.asset == sponsor.asset) {
                return Err(format!("sponsor {}: the logo is listed twice", i + 1));
            }
        }
        for (role, colour) in [("accent", &self.accent), ("secondary", &self.secondary)] {
            if colour.as_deref().is_some_and(|c| !is_colour(c)) {
                return Err(format!("the {role} colour is #rrggbb in lowercase hex"));
            }
        }
        Ok(())
    }

    /// The broadcast pictures the kit names, by hash, each once.
    pub fn pictures(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let slots = [&self.logo, &self.wordmark, &self.background];
        let named = slots
            .into_iter()
            .flatten()
            .chain(self.sponsors.iter().map(|s| &s.asset));
        for hash in named {
            if !out.contains(hash) {
                out.push(hash.clone());
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn hash(c: char) -> String {
        c.to_string().repeat(64)
    }

    fn kit(value: serde_json::Value) -> Result<Kit, String> {
        let kit: Kit = serde_json::from_value(value).map_err(|e| e.to_string())?;
        kit.check()?;
        Ok(kit)
    }

    #[test]
    fn an_empty_kit_is_dark_and_names_nothing() {
        let empty = kit(json!({})).unwrap();
        assert_eq!(empty.tone, Tone::Dark);
        assert!(empty.pictures().is_empty());
    }

    #[test]
    fn a_full_kit_names_each_picture_once() {
        let full = kit(json!({
            "logo": hash('a'),
            "wordmark": hash('b'),
            "background": hash('a'),
            "sponsors": [{ "asset": hash('c'), "luma": 0.1 }, { "asset": hash('b'), "luma": 0.9 }],
            "accent": "#d4a72c",
            "secondary": "#8fb3e0",
            "tone": "light",
        }))
        .unwrap();
        assert_eq!(full.pictures(), vec![hash('a'), hash('b'), hash('c')]);
    }

    #[test]
    fn a_logo_filling_its_picture_is_kept_and_a_kit_without_one_saves_as_before() {
        let opaque = kit(json!({
            "logo": hash('a'),
            "logo_opaque": true,
            "sponsors": [{ "asset": hash('c'), "luma": 0.9, "opaque": true }],
        }))
        .unwrap();
        assert!(opaque.logo_opaque && opaque.sponsors[0].opaque);
        let plain = kit(json!({ "sponsors": [{ "asset": hash('c'), "luma": 0.9 }] })).unwrap();
        assert_eq!(
            serde_json::to_value(&plain).unwrap(),
            json!({ "sponsors": [{ "asset": hash('c'), "luma": 0.9 }], "tone": "dark" })
        );
    }

    #[test]
    fn refuses_what_it_can_not_draw() {
        assert!(kit(json!({ "logo": "logo.png" })).is_err());
        assert!(kit(json!({ "accent": "#D4A72C" })).is_err());
        assert!(kit(json!({ "accent": "gold" })).is_err());
        assert!(kit(json!({ "sponsors": [{ "asset": hash('a'), "luma": 1.5 }] })).is_err());
        assert!(
            kit(json!({ "sponsors": [
                { "asset": hash('a'), "luma": 0.5 },
                { "asset": hash('a'), "luma": 0.5 },
            ] }))
            .is_err()
        );
        let many: Vec<_> = (0..=SPONSORS_MAX)
            .map(|i| json!({ "asset": format!("{i:064x}"), "luma": 0.5 }))
            .collect();
        assert!(kit(json!({ "sponsors": many })).is_err());
        assert!(kit(json!({ "font": "Comic Sans" })).is_err());
    }
}
