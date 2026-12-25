//! The drink templates (`recipes-unified.md` §5.3): `recipes/templates.json`,
//! embedded at compile time, never a shell asset. Their grams are starting
//! points a barista has still to check.
//!
//! A template isn't runnable, unlike a built-in: it needs a profile from
//! this household. [`recipe_from_template`] makes a recipe of one, pinning
//! "the bean's profile" when the active bag has a link, else Brew's current
//! profile (Core A.14), so a Shot never floats on whatever Brew has.

use std::sync::OnceLock;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use typeshare::typeshare;

use crate::recipe::{MilkKind, RECIPE_DOC_V, RecipeDoc, migrated_step_id};
use crate::recipe_edit::ShotProfile;
use crate::recipe_rules::STEAM_STEP_MIN_S;

const TEMPLATES_JSON: &str = include_str!("../recipes/templates.json");

/// One template as stored.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Template {
    slug: String,
    checked: bool,
    name: String,
    icon: Option<String>,
    steps: Vec<Value>,
}

#[derive(Deserialize)]
struct TemplateFile {
    templates: Vec<Template>,
}

fn templates() -> &'static [Template] {
    static T: OnceLock<Vec<Template>> = OnceLock::new();
    T.get_or_init(|| {
        serde_json::from_str::<TemplateFile>(TEMPLATES_JSON)
            .map(|f| f.templates)
            .unwrap_or_default()
    })
}

/// A template in the New recipe sheet: its slug, name, cup and chain.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipeTemplateInfo {
    /// `template:<slug>` is its provenance; it is never a recipe id.
    pub slug: String,
    pub name: String,
    pub icon: Option<String>,
    /// Its step kinds' wire names, in order.
    pub kinds: Vec<String>,
    /// Checked with a barista.
    pub checked: bool,
}

/// A milk a Steam step can name.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MilkOption {
    /// Its wire name, the step's `milk`.
    pub id: String,
    pub name: String,
}

/// What the editor of a Steam step offers (#856).
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SteamStepOptions {
    /// The milks; the first is the default.
    pub milks: Vec<MilkOption>,
    /// The milk a step gets when it is first set by milk, grams: the flat
    /// white's.
    pub new_milk_g: f32,
    /// The shortest steam time, seconds: a shorter steam is a purge and never
    /// counts for the step.
    pub min_steam_s: u32,
}

#[must_use]
pub fn steam_step_options() -> SteamStepOptions {
    let flat_white = templates().iter().find(|t| t.slug == "flat-white");
    let milk_g = flat_white.and_then(|t| t.steps.iter().find_map(|s| s.get("milkG")?.as_f64()));
    SteamStepOptions {
        milks: MilkKind::OFFERED
            .iter()
            .map(|m| MilkOption {
                id: m.wire().to_owned(),
                name: m.name().to_owned(),
            })
            .collect(),
        #[allow(clippy::cast_possible_truncation)]
        new_milk_g: milk_g.unwrap_or_default() as f32,
        min_steam_s: STEAM_STEP_MIN_S,
    }
}

/// [`steam_step_options`] as JSON.
#[must_use]
pub(crate) fn steam_step_options_json() -> String {
    serde_json::to_string(&steam_step_options()).unwrap_or_default()
}

/// The templates, in the sheet's order.
#[must_use]
pub fn recipe_templates() -> Vec<RecipeTemplateInfo> {
    templates()
        .iter()
        .map(|t| RecipeTemplateInfo {
            slug: t.slug.clone(),
            name: t.name.clone(),
            icon: t.icon.clone(),
            kinds: t
                .steps
                .iter()
                .filter_map(|s| s.get("kind").and_then(Value::as_str).map(str::to_owned))
                .collect(),
            checked: t.checked,
        })
        .collect()
}

/// [`recipe_templates`] as JSON.
#[must_use]
pub fn recipe_templates_json() -> String {
    serde_json::to_string(&recipe_templates()).unwrap_or_default()
}

/// What a template's Shot is pinned to.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TemplateCtx {
    /// The active bag links a profile: the Shot takes "the bean's profile",
    /// with Brew's current profile as its fallback.
    pub bag_profile_link: bool,
    /// Brew's current profile; `None` with no profile at all, which only a
    /// drink with no Shot (a hot chocolate) does without.
    #[serde(default)]
    pub current_profile: Option<ShotProfile>,
}

/// A new recipe from the template `slug`, with id `id`, made at `now_ms`.
/// `None` for a slug this build doesn't have, or a Shot with no profile.
#[must_use]
pub fn recipe_from_template(
    slug: &str,
    ctx: &TemplateCtx,
    id: &str,
    now_ms: i64,
) -> Option<RecipeDoc> {
    let t = templates().iter().find(|t| t.slug == slug)?;
    let profile = ctx.current_profile.as_ref().map(|p| {
        if ctx.bag_profile_link {
            json!({"type": "beanProfile", "fallbackId": p.id, "fallbackName": p.name})
        } else {
            json!({"type": "profile", "id": p.id, "name": p.name})
        }
    });
    let steps: Option<Vec<Value>> = t
        .steps
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let mut s = s.as_object().cloned().unwrap_or_else(Map::new);
            s.insert("id".into(), json!(migrated_step_id(id, i)));
            if s.get("kind").and_then(Value::as_str) == Some("shot") {
                s.insert("profile".into(), profile.clone()?);
            }
            Some(Value::Object(s))
        })
        .collect();
    let doc = json!({
        "v": RECIPE_DOC_V, "requires": [], "id": id, "name": t.name, "steps": steps?,
        "brew": null, "usually": {"coffee": null, "grinderId": null}, "grinderSettings": [],
        "icon": t.icon.as_ref().map(|g| json!({"type": "glyph", "name": g})),
        "pinRank": null, "drinker": null, "notes": null, "credit": null, "sourceUrl": null,
        "provenance": {"type": "template", "slug": t.slug},
        "createdAt": now_ms, "updatedAt": now_ms, "lastUsedAt": null, "deletedAt": null,
    });
    RecipeDoc::from_value(doc).ok()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FromTemplateInput {
    slug: String,
    ctx: TemplateCtx,
    id: String,
    now_ms: i64,
}

/// [`recipe_from_template`] over JSON: `{ slug, ctx, id, nowMs }` in, the
/// recipe document out.
///
/// # Errors
/// On malformed input, an unknown slug, or a Shot with no profile.
pub fn recipe_from_template_json(input_json: &str) -> Result<String, String> {
    let input: FromTemplateInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    let doc = recipe_from_template(&input.slug, &input.ctx, &input.id, input.now_ms)
        .ok_or_else(|| format!("no recipe from template {:?}", input.slug))?;
    serde_json::to_string(&doc).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recipe::{ProfileChoice, StepKind};
    use crate::recipe_validate::{IssueTier, RecipeFacts, validate_recipe};

    fn ctx(link: bool) -> TemplateCtx {
        TemplateCtx {
            bag_profile_link: link,
            current_profile: Some(ShotProfile {
                id: "p-1".into(),
                name: "Adaptive".into(),
                bean_profile: false,
            }),
        }
    }

    /// Only a drink with a Shot needs a profile.
    #[test]
    fn a_steam_step_offers_its_milks_and_starts_at_the_flat_whites() {
        let o = steam_step_options();
        let names: Vec<_> = o
            .milks
            .iter()
            .map(|m| (m.id.as_str(), m.name.as_str()))
            .collect();
        assert_eq!(
            names,
            [
                ("dairy", "Dairy"),
                ("dairyLowFat", "Low-fat"),
                ("oat", "Oat"),
                ("soy", "Soy"),
                ("almond", "Almond"),
                ("coconut", "Coconut"),
            ]
        );
        assert_eq!((o.new_milk_g, o.min_steam_s), (130.0, 5));
        // Each is a milk the step knows, not one kept as a stranger's word.
        for m in o.milks {
            assert!(!matches!(MilkKind::from_wire(m.id), MilkKind::Other(_)));
        }
    }

    #[test]
    fn a_drink_with_no_shot_needs_no_profile() {
        let none = TemplateCtx {
            bag_profile_link: true,
            current_profile: None,
        };
        for t in recipe_templates() {
            assert_eq!(
                recipe_from_template(&t.slug, &none, "recipe:x", 1).is_some(),
                !t.kinds.iter().any(|k| k == "shot"),
                "{}",
                t.slug
            );
        }
    }

    /// The sheet's drinks, and the seven with Steam (#856) as the owner
    /// approved them: by milk, dairy, no jug, and no seconds of their own.
    #[test]
    fn the_twelve_drinks_and_what_the_milk_ones_steam() {
        let names: Vec<String> = recipe_templates().into_iter().map(|t| t.name).collect();
        assert_eq!(
            names,
            [
                "Espresso",
                "Americano",
                "Long black",
                "White Americano",
                "Cortado",
                "Flat white",
                "Cappuccino",
                "Latte",
                "Iced latte",
                "Tea",
                "Hot chocolate",
                "Babyccino"
            ]
        );
        assert!(
            recipe_templates().iter().all(|t| !t.checked),
            "checked with a barista before shipping"
        );
        for (slug, kinds, grams, finish_c) in [
            ("white-americano", "shot water steam", 80.0, None),
            ("cortado", "shot steam", 60.0, None),
            ("flat-white", "shot steam", 130.0, None),
            ("cappuccino", "shot steam", 150.0, None),
            ("latte", "shot steam", 200.0, None),
            ("hot-chocolate", "steam instruction", 200.0, None),
            ("babyccino", "steam", 80.0, Some(50.0)),
        ] {
            let info = recipe_templates().into_iter().find(|t| t.slug == slug);
            assert_eq!(info.unwrap().kinds.join(" "), kinds, "{slug}");
            let doc = recipe_from_template(slug, &ctx(false), "recipe:t", 5).unwrap();
            let steam = doc.steps.iter().find_map(|s| match &s.kind {
                StepKind::Steam(s) => Some(s.clone()),
                _ => None,
            });
            let want = crate::recipe::SteamStep {
                milk_g: Some(grams),
                finish_c,
                ..Default::default()
            };
            assert_eq!(steam, Some(want), "{slug}");
        }
    }

    #[test]
    fn every_template_makes_a_runnable_recipe_with_every_step_known() {
        for t in recipe_templates() {
            let doc = recipe_from_template(&t.slug, &ctx(false), "recipe:t", 5).unwrap();
            assert!(
                doc.steps
                    .iter()
                    .all(|s| !matches!(s.kind, StepKind::Unknown(_))),
                "{}",
                t.slug
            );
            assert!(doc.brew.is_none(), "{}: a drink has no hand brew", t.slug);
            let facts = RecipeFacts {
                library: Some(crate::recipe_validate::RecipeLibraryFacts {
                    profile_ids: vec!["p-1".into()],
                    ..Default::default()
                }),
                device: None,
            };
            let blocking: Vec<_> = validate_recipe(&doc, &facts)
                .into_iter()
                .filter(|i| i.tier != IssueTier::Info)
                .collect();
            assert!(blocking.is_empty(), "{}: {blocking:?}", t.slug);
        }
    }

    #[test]
    fn the_shot_pins_the_beans_profile_only_with_a_bag_link() {
        let shot = |link| {
            let doc = recipe_from_template("espresso", &ctx(link), "recipe:t", 5).unwrap();
            match &doc.steps[0].kind {
                StepKind::Shot(s) => s.profile.clone(),
                other => panic!("{other:?}"),
            }
        };
        assert!(matches!(shot(false), ProfileChoice::Profile { id, .. } if id == "p-1"));
        assert!(
            matches!(shot(true), ProfileChoice::BeanProfile { fallback_id, .. } if fallback_id == "p-1")
        );
    }
}
