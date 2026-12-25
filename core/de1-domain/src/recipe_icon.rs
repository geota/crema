//! A recipe's icon (`recipes-unified.md` A29): which drawing it gets, and the
//! drawing itself, so both shells draw the same one.
//!
//! The drawings are `recipes/icons.json`, taken from the approved
//! `designs/recipes/icons.html`: the drinks' cups, the nine brewers and the
//! glyphs. A shell only paints [`RecipeIconDrawing::layers`] in order.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

const ICONS_JSON: &str = include_str!("../recipes/icons.json");

/// The cup a recipe gets when it has no other icon.
const PLAIN_CUP: &str = "plain";

/// One path of a drawing.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipeIconLayer {
    /// SVG path data, in the drawing's box.
    pub d: String,
    /// `#RRGGBB`, or a theme colour: `ink` (main text), `line` (quiet text),
    /// `tint` (the overlay tint), `water` or `steam` (the mode hues).
    pub color: String,
    /// `None` = 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f32>,
    /// The stroke's width, with round caps and joins; `None` = filled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f32>,
    /// Drawn only inside [`RecipeIconDrawing::clip`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub clip: bool,
}

/// A recipe's icon, ready to paint.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipeIconDrawing {
    /// Which drawing it is: "flatwhite", "v60", "plain".
    pub name: String,
    /// The side of the square box the paths are drawn in.
    pub size: f32,
    /// A brewer or glyph: drawn at 62% on a soft tile, where a cup fills the
    /// whole icon.
    pub tile: bool,
    /// The path the layers marked `clip` are cut to: a cup's body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip: Option<String>,
    /// Painted in order.
    pub layers: Vec<RecipeIconLayer>,
}

#[derive(Deserialize)]
struct Cup {
    clip: String,
    layers: Vec<RecipeIconLayer>,
}

#[derive(Default, Deserialize)]
struct Icons {
    cups: BTreeMap<String, Cup>,
    glyphs: BTreeMap<String, Vec<RecipeIconLayer>>,
}

fn icons() -> &'static Icons {
    static I: OnceLock<Icons> = OnceLock::new();
    I.get_or_init(|| serde_json::from_str(ICONS_JSON).unwrap_or_default())
}

/// A method's brewer. A drip machine has none and keeps the water drop.
fn brewer(method: &str) -> Option<&'static str> {
    Some(match method {
        "pourover" => "v60",
        "aeropress" => "aeropress",
        "french_press" => "frenchpress",
        "chemex" => "chemex",
        "kalita_wave" => "kalita",
        "clever" => "clever",
        "moka" => "moka",
        "siphon" => "siphon",
        "cold_brew" => "coldbrew",
        "drip" => "drop",
        _ => return None,
    })
}

/// The nearest drawing to a custom method's icon key. "fire" has none.
fn custom_key(key: &str) -> Option<&'static str> {
    Some(match key {
        "funnel" => "v60",
        "cylinder" => "aeropress",
        "snowflake" => "coldbrew",
        "flask" => "siphon",
        "coffee" => "cup",
        "drop" => "drop",
        "leaf" => "leaf",
        _ => return None,
    })
}

/// The drawing called `name`. A cup wins over a glyph of the same name
/// ("iced"): the templates store the cups' names.
fn drawing(name: &str) -> Option<RecipeIconDrawing> {
    let all = icons();
    if let Some(cup) = all.cups.get(name) {
        return Some(RecipeIconDrawing {
            name: name.to_owned(),
            size: 64.0,
            tile: false,
            clip: Some(cup.clip.clone()),
            layers: cup.layers.clone(),
        });
    }
    all.glyphs.get(name).map(|layers| RecipeIconDrawing {
        name: name.to_owned(),
        size: 24.0,
        tile: true,
        clip: None,
        layers: layers.clone(),
    })
}

/// A recipe's icon: the `picked` one, else its `method`'s brewer, else a cup.
/// A custom method has the brewer nearest its `method_icon` key. A name this
/// build doesn't know draws the cup, so one picked on a newer Crema never
/// passes for the method's.
#[must_use]
pub fn recipe_icon(
    picked: Option<&str>,
    method: Option<&str>,
    method_icon: Option<&str>,
) -> RecipeIconDrawing {
    fn said(s: Option<&str>) -> Option<String> {
        s.map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty())
    }
    let name = said(picked).or_else(|| {
        let own = said(method).and_then(|m| brewer(&m));
        own.or_else(|| said(method_icon).and_then(|k| custom_key(&k)))
            .map(str::to_owned)
    });
    name.and_then(|n| drawing(&n))
        .or_else(|| drawing(PLAIN_CUP))
        .unwrap_or(RecipeIconDrawing {
            name: PLAIN_CUP.to_owned(),
            size: 64.0,
            tile: false,
            clip: None,
            layers: Vec::new(),
        })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Input {
    /// The picked icon's name, as [`crate::RecipeSummary::icon`].
    #[serde(default)]
    icon: Option<String>,
    #[serde(default)]
    method: Option<String>,
    /// A custom method's icon key; the shells hold those methods.
    #[serde(default)]
    method_icon: Option<String>,
}

/// JSON-bridged [`recipe_icon`]: `{icon?, method?, methodIcon?}` in, a
/// [`RecipeIconDrawing`] out.
///
/// # Errors
/// Malformed input.
pub fn recipe_icon_json(input_json: &str) -> Result<String, String> {
    let i: Input = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    let icon = recipe_icon(
        i.icon.as_deref(),
        i.method.as_deref(),
        i.method_icon.as_deref(),
    );
    serde_json::to_string(&icon).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(picked: Option<&str>, method: Option<&str>, key: Option<&str>) -> String {
        recipe_icon(picked, method, key).name
    }

    #[test]
    fn the_picked_icon_then_the_brewer_then_a_cup() {
        assert_eq!(
            name(Some("sun"), Some("chemex"), None),
            "sun",
            "a pick never follows the method"
        );
        assert_eq!(name(None, Some("pourover"), None), "v60");
        assert_eq!(name(None, Some(" Chemex "), None), "chemex");
        assert_eq!(name(Some(" "), Some("drip"), None), "drop");
        assert_eq!(name(None, None, None), "plain");
        assert_eq!(name(None, Some("espresso"), None), "plain");
        assert_eq!(name(None, Some("karlsbad_kanne"), None), "plain");
        assert_eq!(
            name(Some("teapot-9000"), Some("pourover"), None),
            "plain",
            "a name from a newer Crema"
        );
    }

    #[test]
    fn a_custom_method_has_the_brewer_nearest_its_own_icon() {
        let orb = Some("custom:00000000-0000-4000-8000-000000000001");
        assert_eq!(name(None, orb, Some("flask")), "siphon");
        assert_eq!(name(None, orb, Some("coffee")), "cup");
        assert_eq!(name(None, orb, Some("fire")), "plain");
        assert_eq!(name(None, orb, None), "plain", "a deleted one");
    }

    #[test]
    fn every_name_the_core_gives_is_drawn() {
        for t in crate::recipe_templates() {
            let icon = t.icon.expect("every template has a cup");
            let drawn = recipe_icon(Some(&icon), None, None);
            assert_eq!(drawn.name, icon);
            assert!(!drawn.tile, "{icon} is a cup");
        }
        for m in [
            "pourover",
            "aeropress",
            "french_press",
            "chemex",
            "kalita_wave",
            "clever",
            "moka",
            "siphon",
            "cold_brew",
            "drip",
        ] {
            assert!(recipe_icon(None, Some(m), None).tile, "{m}");
        }
        for k in [
            "funnel",
            "coffee",
            "cylinder",
            "snowflake",
            "drop",
            "flask",
            "leaf",
        ] {
            assert!(recipe_icon(None, Some("custom:x"), Some(k)).tile, "{k}");
        }
    }

    #[test]
    fn the_drawings_use_only_what_a_shell_paints() {
        let all = icons();
        assert_eq!((all.cups.len(), all.glyphs.len()), (13, 29));
        let layers = all.cups.values().flat_map(|c| &c.layers);
        for l in layers.chain(all.glyphs.values().flatten()) {
            let theme = ["ink", "line", "tint", "water", "steam"].contains(&l.color.as_str());
            let hex = l.color.len() == 7
                && l.color.starts_with('#')
                && l.color[1..].bytes().all(|b| b.is_ascii_hexdigit());
            assert!(theme || hex, "{}", l.color);
            assert!(l.d.starts_with('M'), "{}", l.d);
        }
        assert!(all.glyphs.values().flatten().all(|l| !l.clip));
    }
}
