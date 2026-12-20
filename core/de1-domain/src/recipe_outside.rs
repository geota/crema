//! A recipe as a file for another app (recipes-unified §7.3, drinks/50 §3):
//! a decaid workflow or a Decenza recipe, beside Crema's own share file.
//!
//! Both apps hold one drink state with no sequence, so a file keeps the
//! first Shot, the first Steam and the first Water step, and
//! [`ShareFormat::detail`] says what it leaves out. Neither app gets the
//! drinker, the grind or anything else that stays home
//! ([`crate::recipe_share`]).
//!
//! - **decaid** (d86e830d, `lib/src/models/data/workflow.dart`): the profile
//!   is embedded with the step's temperature and pre-infusion applied, since
//!   a workflow has no field for either. A block decaid reads must be whole
//!   (its parser throws on a missing number), so a half-set Steam or Water
//!   step takes decaid's own defaults for the rest. The whole Crema share
//!   file rides in `context.extras["crema.recipe"]`, which decaid keeps as it
//!   is; the importer reads it back unless the shot was changed in decaid
//!   ([`decaid_shot_seal`]).
//! - **Decenza** (f85c5921, `src/network/shotserver_recipes.cpp`
//!   `recipeFieldsFromBody`): the body its `POST /api/recipes` takes. Its
//!   whole-number fields must be integers (Qt reads `100.5` as 0). Water is
//!   applied only with a vessel's name, so an unnamed one gets the recipe's.
//!   A pitcher's name is left out: Decenza makes a missing pitcher from the
//!   file, with a steam flow of 0, as a Crema step has none.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use typeshare::typeshare;

use crate::crema_profile::{CremaProfile, from_wire, to_wire};
use crate::effective_profile::effective_crema_profile;
use crate::recipe::{ProfileChoice, RecipeDoc, ShotStep, SteamStep, StepKind, WaterStep};
use crate::recipe_import::{ImportContainer, ImportGrinder, read_profile};
use crate::recipe_rules::{ResolveCup, resolve_steps};
use crate::recipe_share::{
    ExportInput, ExportPlan, NEEDS_NEWER_CREMA, recipe_export_plan, share_file, stem,
};
use crate::yield_target::YieldTarget;

/// Where a decaid workflow carries the Crema share file it was made from.
pub(crate) const DECAID_EXTRAS_KEY: &str = "crema.recipe";

/// decaid's own steam and hot water defaults (`SteamSettings.defaults`,
/// `HotWaterData.defaults`).
const DECAID_STEAM_TEMP_C: u32 = 150;
const DECAID_STEAM_S: u32 = 50;
const DECAID_STEAM_FLOW: f64 = 0.8;
const DECAID_WATER_TEMP_C: u32 = 75;
const DECAID_WATER_S: u32 = 30;
const DECAID_WATER_FLOW: u32 = 10;

/// Why a recipe made by hand has no outside format.
const MACHINE_ONLY: &str = "Machine recipes only";

/// What a recipe without a name is called.
const UNTITLED: &str = "Untitled recipe";

/// What one row of "In the file" is, for its icon.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ShareItemKind {
    Recipe,
    Profile,
    Coffee,
    Container,
    Grinder,
}

/// One thing a share file holds.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShareItem {
    pub kind: ShareItemKind,
    pub title: String,
    /// How it travels: "custom · embedded in full".
    pub detail: String,
    /// The profile's or container's id on this device, to draw it.
    pub id: Option<String>,
}

impl ShareItem {
    fn new(kind: ShareItemKind, title: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            kind,
            title: title.into(),
            detail: detail.into(),
            id: None,
        }
    }

    fn profile(id: &str, name: impl Into<String>, detail: &str) -> Self {
        Self {
            id: Some(id.into()),
            ..Self::new(ShareItemKind::Profile, name, detail)
        }
    }
}

/// One format of the share sheet.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShareFormat {
    /// `crema`, `decaid` or `decenza`, as the importer names them.
    pub format: String,
    pub label: String,
    /// What the file keeps and leaves out, or why there is none.
    pub detail: String,
    /// The file; `None` = this recipe has no such file.
    pub file: Option<ExportPlan>,
    /// What is in the file; empty when there is none.
    pub contents: Vec<ShareItem>,
}

/// What [`recipe_share_formats`] returns: the share sheet.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipeShareSheet {
    /// In the sheet's order, Crema's own first.
    pub formats: Vec<ShareFormat>,
    /// The line under them.
    pub note: Option<String>,
}

/// A format's words, file and contents.
type Made = (String, ExportPlan, Vec<ShareItem>);

/// The stored recipe `doc` in every share format. The lists are as for
/// [`recipe_export_plan`]; built-in profiles are the core's.
///
/// # Errors
/// What [`recipe_export_plan`] refuses: there is nothing to share.
pub fn recipe_share_formats(
    doc: &Value,
    profiles: &[CremaProfile],
    grinders: &[ImportGrinder],
    containers: &[ImportContainer],
) -> Result<RecipeShareSheet, String> {
    let own = recipe_export_plan(doc, profiles, grinders, containers)?;
    let share = share_file(doc, profiles, grinders, containers)?;
    let contents = share_contents(&share, profiles);
    let typed = RecipeDoc::from_value(doc.clone()).map_err(|_| NEEDS_NEWER_CREMA.to_owned());
    let cup = typed
        .as_ref()
        .map_err(Clone::clone)
        .and_then(|doc| Cup::of(doc, profiles, grinders, containers));
    let by_hand = matches!(&cup, Err(why) if why == MACHINE_ONLY);
    let coffee = contents.iter().any(|i| i.kind == ShareItemKind::Coffee);
    let cup = cup.as_ref().map_err(Clone::clone);
    let row = |format: &str, label: &str, made: Result<Made, String>| {
        let (detail, file, contents) = match made {
            Ok((detail, file, contents)) => (detail, Some(file), contents),
            Err(why) => (why, None, Vec::new()),
        };
        ShareFormat {
            format: format.into(),
            label: label.into(),
            detail,
            file,
            contents,
        }
    };
    let everything = ".crema-recipe.json \u{b7} everything, read back exactly";
    Ok(RecipeShareSheet {
        formats: vec![
            row(
                "crema",
                "Crema recipe",
                Ok((everything.into(), own, contents)),
            ),
            row(
                "decaid",
                "decaid workflow",
                cup.clone().and_then(|c| c.decaid(share)),
            ),
            row("decenza", "Decenza recipe", cup.and_then(Cup::decenza)),
        ],
        note: if by_hand {
            Some(NOTE_BY_HAND.into())
        } else {
            coffee.then(|| NOTE_COFFEE.into())
        },
    })
}

const NOTE_COFFEE: &str =
    "Your coffee goes by name and roaster only; grind never travels (it belongs to the bag).";
const NOTE_BY_HAND: &str =
    "No other app has a format for hand-brew recipes, so Crema\u{2019}s is the only choice.";

/// "3 steps".
fn steps(n: usize) -> String {
    format!("{n} {}", if n == 1 { "step" } else { "steps" })
}

/// "Example coffee \u{b7} Example roaster".
fn coffee_title(name: &str, roaster: Option<&str>) -> String {
    match roaster.filter(|r| !r.trim().is_empty()) {
        Some(roaster) => format!("{name} \u{b7} {roaster}"),
        None => name.into(),
    }
}

/// What Crema's own `share` file holds, read from the file itself.
fn share_contents(share: &Value, profiles: &[CremaProfile]) -> Vec<ShareItem> {
    let recipe = &share["recipe"];
    let named = |v: &Value| {
        v.as_str()
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(str::to_owned)
    };
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let all = list(&recipe["steps"]);
    let count = steps(all.len());
    let mut items = vec![ShareItem::new(
        ShareItemKind::Recipe,
        named(&recipe["name"]).unwrap_or_else(|| UNTITLED.into()),
        if recipe["brew"].is_object() {
            format!("hand brew \u{b7} {count}")
        } else {
            count
        },
    )];
    let embedded = list(&share["profiles"]);
    let mut seen: Vec<&str> = Vec::new();
    for step in all.iter().filter(|s| s["kind"] == "shot") {
        let Some(id) = crate::recipe_import::crema_profile_id(step) else {
            continue;
        };
        if seen.contains(&id) {
            continue;
        }
        seen.push(id);
        let builtin = crate::builtin_profiles().iter().find(|p| p.id == id);
        let own = profiles.iter().find(|p| p.id == id);
        let name = own
            .map(|p| p.name.clone())
            .or_else(|| builtin.map(|p| p.title.clone()))
            .or_else(|| named(&step["profile"]["name"]))
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| "Untitled profile".into());
        let detail = if embedded.iter().any(|p| p["id"] == id) {
            "custom \u{b7} embedded in full"
        } else if own.is_some() || builtin.is_some() {
            "built-in \u{b7} by id"
        } else {
            "by id \u{b7} not on this device"
        };
        items.push(ShareItem::profile(id, name, detail));
    }
    let usually = &recipe["usually"];
    if let Some(name) = named(&usually["coffee"]["name"]) {
        items.push(ShareItem::new(
            ShareItemKind::Coffee,
            coffee_title(&name, usually["coffee"]["roaster"].as_str()),
            "usually with, by name",
        ));
    }
    for c in list(&share["refs"]["containers"]) {
        if let (Some(name), Some(g)) = (named(&c["name"]), c["emptyWeightG"].as_f64()) {
            items.push(ShareItem {
                id: named(&c["id"]),
                ..ShareItem::new(
                    ShareItemKind::Container,
                    format!("{name} \u{b7} {} g empty", (g * 10.0).round() / 10.0),
                    "container ref",
                )
            });
        }
    }
    for g in list(&share["refs"]["grinders"]) {
        if let Some(name) = named(&g["name"]) {
            items.push(ShareItem::new(
                ShareItemKind::Grinder,
                name,
                "grinder ref (usually with)",
            ));
        }
    }
    items
}

/// [`recipe_share_formats`] over JSON: [`recipe_export_plan`]'s input in, a
/// [`RecipeShareSheet`] out.
///
/// # Errors
/// Malformed input, or what [`recipe_share_formats`] refuses.
pub fn recipe_share_formats_json(input: &str) -> Result<String, String> {
    let i: ExportInput = serde_json::from_str(input).map_err(|e| e.to_string())?;
    let formats = recipe_share_formats(&i.doc, &i.profiles, &i.grinders, &i.containers)?;
    serde_json::to_string(&formats).map_err(|e| e.to_string())
}

/// What the workflow `v` says of its shot, as one string to compare: the
/// profile's steps and limits, the dose and the yield. Only what decaid
/// keeps when it reads a workflow and writes it again. `None` = no readable
/// profile.
pub(crate) fn decaid_shot_seal(v: &Value) -> Option<String> {
    let mut wire = to_wire(&read_profile(&v["profile"].to_string()).ok()?);
    for step in &mut wire.steps {
        step.name.clear();
    }
    let context = |key: &str| v["context"][key].as_f64();
    let content = json!([
        wire.steps,
        wire.preinfuse_step_count,
        wire.max_total_volume_ml,
        wire.tank_temperature,
        wire.target_weight,
        context("targetDoseWeight"),
        context("targetYield"),
    ]);
    Some(crate::firmware_image::sha256_hex(
        content.to_string().as_bytes(),
    ))
}

/// `g` as the decimal it shows as: 18.2, not 18.200000762939453.
fn number(g: f32) -> Value {
    g.to_string()
        .parse::<f64>()
        .map_or(Value::Null, |g| json!(g))
}

/// A set amount: `None` for zero, a negative or no number, which a file from
/// elsewhere can hold and both apps read as "unset" or refuse.
fn amount(v: Option<f32>) -> Option<f32> {
    v.filter(|v| v.is_finite() && *v > 0.0)
}

/// `v` as a whole number from 1 to 10 000, or `None`.
fn whole(v: f32) -> Option<u32> {
    let v = v.round();
    // In range, so the cast is exact.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    (1.0..=10_000.0).contains(&v).then_some(v as u32)
}

/// A Shot step with the profile it runs.
struct Shot<'a> {
    step: &'a ShotStep,
    profile: CremaProfile,
    /// The profile with the step's values applied.
    effective: CremaProfile,
}

/// The one drink state both apps hold, out of a recipe's steps.
struct Cup<'a> {
    doc: &'a RecipeDoc,
    /// Both apps refuse a recipe or a profile without a name.
    name: &'a str,
    shot: Option<Shot<'a>>,
    steam: Option<&'a SteamStep>,
    /// The Water step and its grams.
    water: Option<(&'a WaterStep, u32)>,
    water_first: bool,
    /// Steam comes before the shot or the water.
    steam_early: bool,
    vessel: Option<&'a str>,
    grinder: Option<&'a str>,
    /// What neither app can hold, in the detail's words.
    dropped: Vec<&'static str>,
}

impl<'a> Cup<'a> {
    fn of(
        doc: &'a RecipeDoc,
        profiles: &[CremaProfile],
        grinders: &'a [ImportGrinder],
        containers: &'a [ImportContainer],
    ) -> Result<Self, String> {
        let find = |f: fn(&StepKind) -> bool| doc.steps.iter().position(|s| f(&s.kind));
        let count = |f: fn(&StepKind) -> bool| doc.steps.iter().filter(|s| f(&s.kind)).count();
        let shot_at = find(|k| matches!(k, StepKind::Shot(_)));
        let steam_at = find(|k| matches!(k, StepKind::Steam(_)));
        let water_at = find(|k| matches!(k, StepKind::Water(_)));
        if shot_at.is_none() && steam_at.is_none() && water_at.is_none() {
            return Err(MACHINE_ONLY.into());
        }
        let shot = match shot_at.map(|i| &doc.steps[i].kind) {
            Some(StepKind::Shot(step)) => {
                let id = match &step.profile {
                    ProfileChoice::Profile { id, .. } => id,
                    ProfileChoice::BeanProfile { fallback_id, .. } => fallback_id,
                };
                let builtin = || {
                    crate::builtin_profiles()
                        .iter()
                        .find(|p| p.id == *id)
                        .map(from_wire)
                };
                let mut profile = profiles
                    .iter()
                    .find(|p| p.id == *id)
                    .cloned()
                    .or_else(builtin)
                    .ok_or("Its profile isn\u{2019}t on this device")?;
                if profile.name.trim().is_empty() {
                    profile.name = "Untitled profile".into();
                }
                let effective = effective_crema_profile(&profile, &step.cup_changes(&profile));
                Some(Shot {
                    step,
                    profile,
                    effective,
                })
            }
            _ => None,
        };
        // "× the shot" counts the profile's yield when the step has none.
        let poured: BTreeMap<String, f32> = shot_at
            .zip(shot.as_ref())
            .map(|(i, s)| (doc.steps[i].id.clone(), s.effective.yield_out))
            .into_iter()
            .collect();
        let resolved = resolve_steps(
            doc,
            &ResolveCup {
                poured,
                ..ResolveCup::default()
            },
        );
        let water = water_at.and_then(|i| match &doc.steps[i].kind {
            StepKind::Water(w) => Some((w, resolved.steps[i].water_g.and_then(whole)?)),
            _ => None,
        });
        let steam = steam_at.and_then(|i| match &doc.steps[i].kind {
            StepKind::Steam(s) => Some(s),
            _ => None,
        });
        let vessel = water.and_then(|(w, _)| {
            let own = w.vessel_id.as_ref();
            containers
                .iter()
                .find(|c| Some(&c.id) == own)
                .map(|c| c.name.as_str())
                .or(w.vessel_snapshot.as_ref().map(|v| v.name.as_str()))
                .filter(|n| !n.trim().is_empty())
        });
        let grinder = grinders
            .iter()
            .find(|g| Some(&g.id) == doc.usually.grinder_id.as_ref())
            .map(|g| g.name.as_str());
        let mut dropped = Vec::new();
        match count(|k| matches!(k, StepKind::Shot(_))) {
            0 | 1 => {}
            2 => dropped.push("shot 2"),
            _ => dropped.push("the other shots"),
        }
        if count(|k| matches!(k, StepKind::Water(_))) > usize::from(water.is_some()) {
            dropped.push(if water.is_some() {
                "the other water"
            } else {
                "the water"
            });
        }
        if count(|k| matches!(k, StepKind::Steam(_))) > 1 {
            dropped.push("the other steam");
        }
        if count(|k| matches!(k, StepKind::Manual(_) | StepKind::Unknown(_))) > 0 {
            dropped.push("hand steps");
        }
        Ok(Self {
            doc,
            name: Some(doc.name.trim())
                .filter(|n| !n.is_empty())
                .unwrap_or(UNTITLED),
            shot,
            steam,
            water,
            water_first: water_at < shot_at,
            steam_early: steam_at.is_some_and(|s| Some(s) < shot_at || Some(s) < water_at),
            vessel,
            grinder,
            dropped,
        })
    }

    /// "one shot, steam; order and shot 2 dropped".
    fn detail(&self, kept: &[&str], dropped: &[&str]) -> String {
        let mut words: Vec<&str> = Vec::new();
        if self.shot.is_some() {
            words.push("one shot");
        }
        words.extend(kept);
        let kept = words.join(", ");
        match dropped {
            [] => kept,
            [one] => format!("{kept}; {one} dropped"),
            [most @ .., last] => format!("{kept}; {} and {last} dropped", most.join(", ")),
        }
    }

    fn plan(&self, ending: &str, label: &str, file: &Value) -> Result<ExportPlan, String> {
        Ok(ExportPlan {
            file_name: format!("{}.{ending}.json", stem(&self.doc.name)),
            label: label.into(),
            text: serde_json::to_string_pretty(file).map_err(|e| e.to_string())?,
        })
    }

    /// What an outside file holds; `recipe` says how much of the recipe.
    fn contents(
        &self,
        recipe: String,
        grinder: Option<&str>,
        vessel: Option<&str>,
    ) -> Vec<ShareItem> {
        let by_name = "by name";
        let mut items = vec![ShareItem::new(ShareItemKind::Recipe, self.name, recipe)];
        if let Some(shot) = &self.shot {
            items.push(ShareItem::profile(
                &shot.profile.id,
                shot.profile.name.clone(),
                "embedded in full",
            ));
        }
        if let Some(c) = &self.doc.usually.coffee {
            items.push(ShareItem::new(
                ShareItemKind::Coffee,
                coffee_title(&c.name, c.roaster.as_deref()),
                by_name,
            ));
        }
        if let Some(name) = vessel {
            items.push(ShareItem::new(ShareItemKind::Container, name, by_name));
        }
        if let Some(name) = grinder {
            items.push(ShareItem::new(ShareItemKind::Grinder, name, by_name));
        }
        items
    }

    fn decaid(&self, mut share: Value) -> Result<Made, String> {
        let shot = self.shot.as_ref().ok_or("Recipes with a shot only")?;
        let mut context = json!({});
        if let Some(g) = amount(shot.step.dose_g) {
            context["targetDoseWeight"] = number(g);
        }
        let yield_g = shot.step.yield_target.as_ref();
        if let Some(g) = amount(yield_g.map(|_| shot.effective.yield_out)) {
            context["targetYield"] = number(g);
        }
        if let Some(c) = &self.doc.usually.coffee {
            context["coffeeName"] = json!(c.name);
            if let Some(roaster) = &c.roaster {
                context["coffeeRoaster"] = json!(roaster);
            }
        }
        if let Some(name) = self.grinder {
            context["grinderModel"] = json!(name);
        }
        let mut file = json!({
            "id": self.doc.id,
            "name": self.name,
            "description": self.doc.notes.as_deref().unwrap_or_default(),
            "profile": profile_v2(&shot.effective)?,
            "context": context,
        });
        let mut kept = Vec::new();
        let mut dropped = self.dropped.clone();
        if let Some(s) = self.steam {
            let time = s.steam_s.and_then(whole);
            let temp = s.steam_temp_c.and_then(whole);
            if time.is_some() || temp.is_some() {
                kept.push("steam");
                file["steamSettings"] = json!({
                    "targetTemperature": temp.unwrap_or(DECAID_STEAM_TEMP_C),
                    "duration": time.unwrap_or(DECAID_STEAM_S),
                    "flow": DECAID_STEAM_FLOW,
                    "stopAtTemperature": 0,
                });
            } else {
                // Only a milk weight, which a workflow has no field for.
                dropped.push("steam");
            }
        }
        if let Some((w, grams)) = self.water {
            kept.push("water");
            file["hotWaterData"] = json!({
                "targetTemperature": w.temp_c.and_then(whole).unwrap_or(DECAID_WATER_TEMP_C),
                // Long enough for the volume at that flow.
                "duration": DECAID_WATER_S.max(grams / DECAID_WATER_FLOW + 10),
                "volume": grams,
                "flow": DECAID_WATER_FLOW,
            });
        }
        if !kept.is_empty() {
            dropped.insert(0, "order");
        }
        share["shotSeal"] = json!(decaid_shot_seal(&file));
        file["context"]["extras"] = json!({ DECAID_EXTRAS_KEY: share });
        Ok((
            self.detail(&kept, &dropped),
            self.plan("workflow", "decaid workflow", &file)?,
            self.contents(
                "with the whole Crema recipe inside".into(),
                self.grinder,
                None,
            ),
        ))
    }

    fn decenza(&self) -> Result<Made, String> {
        if self.shot.is_none() && self.water.is_none() {
            return Err("Recipes with a shot or hot water only".into());
        }
        let mut file = json!({ "id": 0, "name": self.name, "profileTitle": "" });
        let mut dropped = self.dropped.clone();
        if let Some(shot) = &self.shot {
            file["profileTitle"] = json!(shot.profile.name);
            // Used when Decenza has no profile of that title.
            file["profileJson"] = json!(profile_v2(&shot.profile)?.to_string());
            if let Some(g) = amount(shot.step.dose_g) {
                file["doseG"] = number(g);
            }
            let (key, value) = match shot.step.yield_target.as_ref().map(|y| y.target) {
                Some(YieldTarget::Grams(g)) => ("yieldG", Some(g)),
                Some(YieldTarget::Ratio(r)) => ("yieldRatio", Some(r)),
                None => ("", None),
            };
            if let Some(value) = amount(value) {
                file[key] = number(value);
            }
            if let Some(c) = shot.step.temp_offset_c {
                file["tempOffsetC"] = number(c);
            }
            if shot.step.preinf_s.is_some() {
                dropped.push("pre-infusion time");
            }
        }
        if let Some(c) = &self.doc.usually.coffee {
            file["coffeeName"] = json!(c.name);
            if let Some(roaster) = &c.roaster {
                file["roasterName"] = json!(roaster);
            }
        }
        let mut kept = Vec::new();
        if let Some(s) = self.steam {
            kept.push("steam");
            let mut steam = json!({ "hasMilk": true });
            if let Some(g) = amount(s.milk_g) {
                steam["milkWeightG"] = number(g);
            }
            if let Some(s) = s.steam_s.and_then(whole) {
                steam["durationSec"] = json!(s);
            }
            if let Some(c) = s.steam_temp_c.and_then(whole) {
                steam["temperatureC"] = json!(c);
            }
            file["steam"] = steam;
        }
        if let Some((w, grams)) = self.water {
            kept.push(match (&self.shot, self.water_first) {
                (None, _) => "water",
                (_, true) => "water before",
                (_, false) => "water after",
            });
            let mut water = json!({
                "hasWater": true,
                "vesselName": self.vessel.unwrap_or(self.name),
                "volume": grams,
                "mode": "weight",
                "order": if self.water_first { "before" } else { "after" },
            });
            if let Some(c) = w.temp_c.and_then(whole) {
                water["temperatureC"] = json!(c);
            }
            file["hotWater"] = water;
        }
        if self.steam_early {
            dropped.insert(0, "steaming first");
        }
        let held = kept.len() + usize::from(self.shot.is_some());
        let all = self.doc.steps.len();
        Ok((
            self.detail(&kept, &dropped),
            self.plan("decenza", "Decenza recipe", &file)?,
            self.contents(
                if held == all {
                    steps(all)
                } else {
                    format!("{held} of {}", steps(all))
                },
                None,
                self.vessel.filter(|_| self.water.is_some()),
            ),
        ))
    }
}

/// `p` in community v2.
fn profile_v2(p: &CremaProfile) -> Result<Value, String> {
    crate::profile_import::export_v2_json(&to_wire(p))
        .and_then(|text| serde_json::from_str(&text))
        .map_err(|e| e.to_string())
}
