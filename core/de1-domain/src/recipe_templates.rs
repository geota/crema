//! The drink templates (`recipes-unified.md` §5.3): `recipes/templates.json`,
//! embedded at compile time, never a shell asset. Release 1 ships Espresso,
//! Americano, Long black, Iced latte and Tea; release 2's seven milk drinks
//! show once the shells have their Steam step ([`TEMPLATES_RELEASE`]). Their
//! grams are starting points a barista has still to check.
//!
//! A template isn't runnable, unlike a built-in: it needs a profile from
//! this household. [`recipe_from_template`] makes a recipe of one, pinning
//! "the bean's profile" when the active bag has a link, else Brew's current
//! profile (Core A.14), so a Shot never floats on whatever Brew has.

use std::sync::OnceLock;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use typeshare::typeshare;

use crate::recipe::{RECIPE_DOC_V, RecipeDoc, migrated_step_id};
use crate::recipe_edit::ShotProfile;

const TEMPLATES_JSON: &str = include_str!("../recipes/templates.json");

/// The release the editor and picker offer templates from.
pub const TEMPLATES_RELEASE: u32 = 1;

/// One template as stored.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Template {
    slug: String,
    release: u32,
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

/// The templates offered in this release, in the sheet's order.
#[must_use]
pub fn recipe_templates() -> Vec<RecipeTemplateInfo> {
    templates_to(TEMPLATES_RELEASE)
}

/// The templates up to `release`, in the sheet's order.
fn templates_to(release: u32) -> Vec<RecipeTemplateInfo> {
    templates()
        .iter()
        .filter(|t| t.release <= release)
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
    /// Brew's current profile.
    pub current_profile: ShotProfile,
}

/// A new recipe from the template `slug`, with id `id`, made at `now_ms`.
/// `None` for a slug this build doesn't have.
#[must_use]
pub fn recipe_from_template(
    slug: &str,
    ctx: &TemplateCtx,
    id: &str,
    now_ms: i64,
) -> Option<RecipeDoc> {
    let t = templates().iter().find(|t| t.slug == slug)?;
    let profile = if ctx.bag_profile_link {
        json!({"type": "beanProfile", "fallbackId": ctx.current_profile.id, "fallbackName": ctx.current_profile.name})
    } else {
        json!({"type": "profile", "id": ctx.current_profile.id, "name": ctx.current_profile.name})
    };
    let steps: Vec<Value> = t
        .steps
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let mut s = s.as_object().cloned().unwrap_or_else(Map::new);
            s.insert("id".into(), json!(migrated_step_id(id, i)));
            if s.get("kind").and_then(Value::as_str) == Some("shot") {
                s.insert("profile".into(), profile.clone());
            }
            Value::Object(s)
        })
        .collect();
    let doc = json!({
        "v": RECIPE_DOC_V, "requires": [], "id": id, "name": t.name, "steps": steps,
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
/// On malformed input or an unknown slug.
pub fn recipe_from_template_json(input_json: &str) -> Result<String, String> {
    let input: FromTemplateInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    let doc = recipe_from_template(&input.slug, &input.ctx, &input.id, input.now_ms)
        .ok_or_else(|| format!("no template {:?}", input.slug))?;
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
            current_profile: ShotProfile {
                id: "p-1".into(),
                name: "Adaptive".into(),
                bean_profile: false,
            },
        }
    }

    #[test]
    fn release_one_has_five_templates_none_checked_yet() {
        let t = recipe_templates();
        let slugs: Vec<&str> = t.iter().map(|t| t.slug.as_str()).collect();
        assert_eq!(
            slugs,
            ["espresso", "americano", "long-black", "iced-latte", "tea"]
        );
        assert!(
            t.iter().all(|t| !t.checked),
            "checked with a barista before shipping"
        );
    }

    /// The seven milk drinks with Steam (#856), as the owner approved them:
    /// by milk, dairy, no jug, and no seconds of their own.
    #[test]
    fn release_two_adds_the_seven_milk_drinks() {
        let names: Vec<String> = templates_to(2).into_iter().map(|t| t.name).collect();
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
        assert!(templates_to(2).iter().all(|t| !t.checked));
        for (slug, kinds, grams, finish_c) in [
            ("white-americano", "shot water steam", 80.0, None),
            ("cortado", "shot steam", 60.0, None),
            ("flat-white", "shot steam", 130.0, None),
            ("cappuccino", "shot steam", 150.0, None),
            ("latte", "shot steam", 200.0, None),
            ("hot-chocolate", "steam instruction", 200.0, None),
            ("babyccino", "steam", 80.0, Some(50.0)),
        ] {
            let info = templates_to(2).into_iter().find(|t| t.slug == slug);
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
        for t in templates_to(u32::MAX) {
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
