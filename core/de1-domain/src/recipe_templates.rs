//! The drinks (`recipes-unified.md` §5.3): `recipes/templates.json`,
//! embedded at compile time, never a shell asset. Their grams are starting
//! points a barista has still to check.
//!
//! The same data is offered twice, and neither can run without a profile from
//! this household:
//!
//! - **New recipe's templates.** [`recipe_from_template`] makes a recipe of
//!   one, pinning "the bean's profile" when the active bag has a link, else
//!   Brew's current profile (Core A.14), so a Shot never floats on whatever
//!   Brew has.
//! - **The library's built-in drinks** (#1488). [`builtin_drinks`] gives each
//!   with its Shot pinned to the profile it has now ([`DrinkProfiles`]). They
//!   are never stored: the shells ask again when the bag or Brew's profile
//!   changes, and a run or a copy keeps the profile it got.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use typeshare::typeshare;

use crate::brew_builtin::{BUILTIN_RECIPE_ID_PREFIX, copy_credit};
use crate::recipe::{MilkKind, ProfileChoice, RECIPE_DOC_V, RecipeDoc, StepKind, migrated_step_id};
use crate::recipe_edit::ShotProfile;
use crate::recipe_import::UNRESOLVED_PROFILE_ID;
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
    description: String,
    /// Whose amounts they are; without one they are Crema's own estimate.
    #[serde(default)]
    credit: Option<String>,
    #[serde(default)]
    source_url: Option<String>,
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

/// After [`BUILTIN_RECIPE_ID_PREFIX`], a built-in drink's id: its slug
/// follows. Apart from the profiles' ids, which share the prefix.
const DRINK: &str = "drink-";

/// The shot's profile name while there is none to use.
pub(crate) const NO_PROFILE: &str = "No profile";

/// Why a Shot that takes Brew's profile can't run while there is none.
pub const NO_PROFILE_ISSUE: &str = "Pick a profile first: the shot needs one";

/// The id and name a Shot step has while there is no profile to use.
#[must_use]
pub fn no_profile() -> (String, String) {
    (UNRESOLVED_PROFILE_ID.to_owned(), NO_PROFILE.to_owned())
}

/// Why a Shot pinned to `id` and `name` can't run, if it is a built-in
/// drink's that found no profile.
pub(crate) fn no_profile_issue(id: &str, name: &str) -> Option<&'static str> {
    (id == UNRESOLVED_PROFILE_ID && name == NO_PROFILE).then_some(NO_PROFILE_ISSUE)
}

/// Whether `id` is a built-in drink's.
#[must_use]
pub fn is_builtin_drink(id: &str) -> bool {
    id.strip_prefix(BUILTIN_RECIPE_ID_PREFIX)
        .and_then(|id| id.strip_prefix(DRINK))
        .is_some_and(|slug| templates().iter().any(|t| t.slug == slug))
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
    /// The drink in one plain line.
    pub description: String,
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
            description: t.description.clone(),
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
    // Its amounts are the person's to change from here.
    let credit = copy_credit(t.credit.as_deref());
    drink_doc(t, id, profile.as_ref(), None, credit.as_deref(), now_ms)
}

/// `t` as a recipe. `None` for a Shot with no `profile`.
fn drink_doc(
    t: &Template,
    id: &str,
    profile: Option<&Value>,
    notes: Option<&str>,
    credit: Option<&str>,
    at_ms: i64,
) -> Option<RecipeDoc> {
    let steps: Option<Vec<Value>> = t
        .steps
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let mut s = s.as_object().cloned().unwrap_or_else(Map::new);
            s.insert("id".into(), json!(migrated_step_id(id, i)));
            if s.get("kind").and_then(Value::as_str) == Some("shot") {
                s.insert("profile".into(), profile?.clone());
            }
            Some(Value::Object(s))
        })
        .collect();
    let doc = json!({
        "v": RECIPE_DOC_V, "requires": [], "id": id, "name": t.name, "steps": steps?,
        "brew": null, "usually": {"coffee": null, "grinderId": null}, "grinderSettings": [],
        "icon": t.icon.as_ref().map(|g| json!({"type": "glyph", "name": g})),
        "pinRank": null, "drinker": null, "notes": notes,
        "credit": credit, "sourceUrl": t.source_url,
        "provenance": {"type": "template", "slug": t.slug},
        "createdAt": at_ms, "updatedAt": at_ms, "lastUsedAt": null, "deletedAt": null,
    });
    RecipeDoc::from_value(doc).ok()
}

/// A profile in the library, for a built-in drink's shot.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DrinkProfile {
    pub id: String,
    pub name: String,
}

/// The profiles a built-in drink's shot can use now, each only while the
/// library has it.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DrinkProfiles {
    /// The one the active bag links: it goes first.
    pub bean: Option<DrinkProfile>,
    /// The one selected on Brew.
    pub brew: Option<DrinkProfile>,
}

/// The library's built-in drinks, in the templates' order: read-only recipes
/// with their Shot pinned to the bean's linked profile, else the one selected
/// on Brew. With neither, a drink with a Shot is still listed, and can't be
/// started ([`no_profile_issue`]).
///
/// Their ids are stable (the shells keep hidden and last-used ones by id), and
/// so are their step ids while a drink's steps are.
#[must_use]
pub fn builtin_drinks(profiles: &DrinkProfiles) -> Vec<RecipeDoc> {
    let (id, name) = match profiles.bean.as_ref().or(profiles.brew.as_ref()) {
        Some(p) => (p.id.as_str(), p.name.as_str()),
        None => (UNRESOLVED_PROFILE_ID, NO_PROFILE),
    };
    let profile = json!({"type": "profile", "id": id, "name": name});
    let drink = |t: &Template| {
        let id = format!("{BUILTIN_RECIPE_ID_PREFIX}{DRINK}{}", t.slug);
        let notes = Some(t.description.as_str());
        drink_doc(t, &id, Some(&profile), notes, t.credit.as_deref(), 0)
    };
    templates().iter().filter_map(drink).collect()
}

/// [`builtin_drinks`] over JSON: [`DrinkProfiles`] in, the recipe documents
/// out.
///
/// # Errors
/// On malformed input.
pub fn builtin_drinks_json(input_json: &str) -> Result<String, String> {
    let profiles: DrinkProfiles = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&builtin_drinks(&profiles)).map_err(|e| e.to_string())
}

/// The profiles each Shot step of `doc` can run now, by step id, the first to
/// use first: the one it names, or for "the bean's profile" the bean's linked
/// one, else the step's own fallback, else the one selected on Brew. A shell
/// arms the step with the first its library has; with none, the step's Start
/// is refused.
#[must_use]
pub fn shot_profile_ids(doc: &RecipeDoc, now: &DrinkProfiles) -> BTreeMap<String, Vec<String>> {
    let shots = doc.steps.iter().filter_map(|step| match &step.kind {
        StepKind::Shot(shot) => Some((step.id.clone(), &shot.profile)),
        _ => None,
    });
    shots
        .map(|(step, profile)| {
            let ids = match profile {
                ProfileChoice::Profile { id, .. } => vec![id.clone()],
                ProfileChoice::BeanProfile { fallback_id, .. } => {
                    let id = |p: &Option<DrinkProfile>| p.as_ref().map(|p| p.id.clone());
                    [id(&now.bean), Some(fallback_id.clone()), id(&now.brew)]
                        .into_iter()
                        .flatten()
                        .collect()
                }
            };
            (step, ids)
        })
        .collect()
}

#[derive(Deserialize)]
struct ShotProfileIdsInput {
    doc: Value,
    profiles: DrinkProfiles,
}

/// [`shot_profile_ids`] over JSON: `{ doc, profiles }` in, `{ stepId: [id] }`
/// out.
///
/// # Errors
/// On malformed input, or a recipe that needs a newer Crema.
pub fn shot_profile_ids_json(input_json: &str) -> Result<String, String> {
    let input: ShotProfileIdsInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    let doc = RecipeDoc::from_value(input.doc).map_err(|e| e.to_string())?;
    serde_json::to_string(&shot_profile_ids(&doc, &input.profiles)).map_err(|e| e.to_string())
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

    /// The sheet's drinks, and those with Steam (#856) as the owner
    /// approved them: by milk, dairy, no jug, and no seconds of their own.
    #[test]
    fn the_drinks_and_what_the_milk_ones_steam() {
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
                "Babyccino",
                "Affogato",
                "Mocha",
                "Macchiato",
                "Iced Americano",
                "Espresso tonic"
            ]
        );
        assert!(
            recipe_templates().iter().all(|t| !t.checked),
            "checked with a barista before shipping"
        );
        use crate::recipe::Texture::{Foamy, Silky, Smooth};
        for (slug, kinds, grams, finish_c, texture) in [
            ("white-americano", "shot water steam", 80.0, None, Silky),
            ("cortado", "shot steam", 60.0, None, Silky),
            ("flat-white", "shot steam", 130.0, None, Silky),
            ("cappuccino", "shot steam", 150.0, None, Foamy),
            ("latte", "shot steam", 200.0, None, Smooth),
            ("hot-chocolate", "steam instruction", 200.0, None, Smooth),
            ("babyccino", "steam", 80.0, Some(50.0), Foamy),
            ("mocha", "add shot stir steam", 150.0, None, Smooth),
            ("macchiato", "shot steam instruction", 60.0, None, Foamy),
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
                texture: Some(texture),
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

    fn profile(id: &str, name: &str) -> Option<DrinkProfile> {
        Some(DrinkProfile {
            id: id.into(),
            name: name.into(),
        })
    }

    /// The bean's linked profile, else the step's fallback, else Brew's; a
    /// step that names its profile runs that one alone.
    #[test]
    fn the_beans_profile_is_the_bags_then_the_fallback_then_brews() {
        let ids = |link, bean, brew| {
            let doc = recipe_from_template("espresso", &ctx(link), "recipe:x", 0).unwrap();
            let ids = shot_profile_ids(&doc, &DrinkProfiles { bean, brew });
            assert_eq!(ids.keys().collect::<Vec<_>>(), [&doc.steps[0].id]);
            ids.into_values().next().unwrap()
        };
        let fallback = &ctx(true).current_profile.unwrap().id;
        let (bag, brew) = (|| profile("p-bag", "Bag"), || profile("p-brew", "Brew"));
        assert_eq!(ids(true, bag(), brew()), ["p-bag", fallback, "p-brew"]);
        assert_eq!(ids(true, None, brew()), [fallback, "p-brew"]);
        assert_eq!(ids(true, None, None), [fallback.as_str()]);
        assert_eq!(ids(false, bag(), brew()), [fallback.as_str()]);
        let milk = recipe_from_template("hot-chocolate", &ctx(true), "recipe:x", 0).unwrap();
        assert!(shot_profile_ids(&milk, &DrinkProfiles::default()).is_empty());
    }

    /// Every Shot's profile, id and name.
    fn shots(docs: &[RecipeDoc]) -> Vec<(String, String)> {
        let steps = docs.iter().flat_map(|d| &d.steps);
        steps
            .filter_map(|s| match &s.kind {
                StepKind::Shot(s) => match &s.profile {
                    ProfileChoice::Profile { id, name, .. } => Some((id.clone(), name.clone())),
                    other => panic!("{other:?}"),
                },
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_built_in_drink_is_its_template_with_the_bags_profile_else_brews() {
        let (bean, brew) = (profile("p-bag", "Bag's"), profile("p-1", "Adaptive"));
        for (profiles, want) in [
            (
                DrinkProfiles {
                    bean: bean.clone(),
                    brew: brew.clone(),
                },
                "p-bag",
            ),
            (DrinkProfiles { bean, brew: None }, "p-bag"),
            (DrinkProfiles { bean: None, brew }, "p-1"),
        ] {
            let docs = builtin_drinks(&profiles);
            assert_eq!(docs.len(), recipe_templates().len());
            let shots = shots(&docs);
            assert_eq!(shots.len(), 14, "all but the tea and the milk drinks");
            assert!(shots.iter().all(|(id, _)| id == want), "{shots:?}");
        }
        // The same steps and values as New recipe's: only what makes it a
        // built-in differs.
        let same = DrinkProfiles {
            bean: None,
            brew: profile("p-1", "Adaptive"),
        };
        for (t, doc) in recipe_templates().iter().zip(builtin_drinks(&same)) {
            assert_eq!(doc.id, format!("builtin:drink-{}", t.slug));
            assert!(crate::is_builtin_recipe(&doc.id));
            assert!(!t.description.is_empty() && !t.description.contains('\n'));
            assert_eq!(doc.notes.as_deref(), Some(t.description.as_str()));
            let made = recipe_from_template(&t.slug, &ctx(false), &doc.id, 0).unwrap();
            assert_eq!(made.steps, doc.steps, "{}", t.slug);
            assert_eq!((made.name, made.icon), (doc.name, doc.icon));
        }
        assert!(!crate::is_builtin_recipe("builtin:drink-"));
        assert!(!crate::is_builtin_recipe("builtin:latte"));
        assert!(!crate::is_builtin_recipe("drink-latte"));
    }

    #[test]
    fn with_no_profile_a_drink_with_a_shot_says_so_and_cannot_run() {
        for doc in builtin_drinks(&DrinkProfiles::default()) {
            let has_shot = doc
                .steps
                .iter()
                .any(|s| matches!(s.kind, StepKind::Shot(_)));
            let said: Vec<_> = validate_recipe(&doc, &RecipeFacts::default())
                .into_iter()
                .filter(|i| i.tier == IssueTier::BlocksRun)
                .map(|i| i.text)
                .collect();
            let want: &[&str] = if has_shot {
                &["Pick a profile first: the shot needs one"]
            } else {
                &[]
            };
            assert_eq!(said, want, "{}", doc.name);
        }
    }

    /// Only the two drinks whose amounts come from a source name one, and a
    /// recipe made of one says it is adapted, once.
    #[test]
    fn only_sourced_drinks_are_credited() {
        let credits: Vec<_> = builtin_drinks(&DrinkProfiles::default())
            .into_iter()
            .filter_map(|d| {
                assert_eq!(d.credit.is_some(), d.source_url.is_some());
                Some((d.name, d.credit?))
            })
            .collect();
        let own = |s: &str| s.to_owned();
        assert_eq!(
            credits,
            [
                (own("Mocha"), own("Adapted from Olive magazine")),
                (own("Espresso tonic"), own("Complete Home Barista")),
            ]
        );
        let credit = |slug| {
            let doc = recipe_from_template(slug, &ctx(false), "recipe:t", 5).unwrap();
            doc.credit
        };
        assert_eq!(credit("mocha"), Some(own("Adapted from Olive magazine")));
        assert_eq!(
            credit("espresso-tonic"),
            Some(own("Adapted from Complete Home Barista"))
        );
        assert_eq!(credit("latte"), None);
    }
}
