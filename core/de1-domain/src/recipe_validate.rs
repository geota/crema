//! A recipe's issues in three tiers (`recipes-unified.md` §2.11, drinks/50
//! decision 16 with the shot rule removed), and the name the editor suggests
//! from its steps. Both shells show these words.
//!
//! The checks that need the household (profiles, bags, grinders) or the
//! devices (scales, the steam calibration) run only when those facts are
//! given: the shell passes library ids in [`RecipeLibraryFacts`], the core
//! fills [`RecipeDeviceFacts`] from what it holds.

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::container::{Contents, DeviceRole, TargetMode};
use crate::recipe::{
    HandWaterTarget, ManualKind, ProfileChoice, RecipeDoc, StepGroup, StepKind, WaterAmountKind,
};
use crate::recipe_rules::{RECIPE_MAX_SHOTS, RECIPE_MAX_WATER_STEP_G, RECIPE_STEP_CAP};
use crate::recipe_view::recipe_weighs_on;
use crate::yield_target::YieldTarget;

/// How much an issue stops.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum IssueTier {
    /// It can't be saved.
    BlocksSave,
    /// It saves, but can't run (amber, on the row).
    BlocksRun,
    /// It runs; this says how (grey).
    Info,
}

/// What the issue is about: one per row of §2.11.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum IssueCode {
    NoSteps,
    ProfileMissing,
    WaterTimesShotWithNoShot,
    TooManyShots,
    WaterOverMax,
    TotalBelowPrevious,
    OnlyUnknownSteps,
    UnknownStep,
    NoScaleForTarget,
    SteamNotCalibrated,
    UsualCoffeeNoBag,
    UsualGrinderRemoved,
    GrinderSettingsOtherModel,
    TotalAboveWater,
    HandBrewNoPours,
    OverStepCap,
    UnsupportedImport,
}

/// One issue: its tier, the step it sits on (`None` = the recipe), and the
/// words both shells show.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipeIssue {
    pub tier: IssueTier,
    pub code: IssueCode,
    pub step_id: Option<String>,
    pub text: String,
}

/// The household's library, as ids the shell holds.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RecipeLibraryFacts {
    /// Every profile id present, hidden built-ins included (a hidden
    /// built-in counts as present).
    pub profile_ids: Vec<String>,
    /// The `coffee_key` of every open (not finished, not archived) bag.
    pub open_coffee_keys: Vec<String>,
    /// Every grinder id in Devices.
    pub grinder_ids: Vec<String>,
    /// The model (preset id) of every grinder in Devices.
    pub grinder_models: Vec<String>,
}

/// What the core holds about the devices.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RecipeDeviceFacts {
    /// The scale roles with a scale assigned.
    pub scales: Vec<DeviceRole>,
    /// A steam calibration exists.
    pub steam_calibrated: bool,
}

/// The facts [`validate_recipe`] checks against; each part only when given.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RecipeFacts {
    pub library: Option<RecipeLibraryFacts>,
    pub device: Option<RecipeDeviceFacts>,
}

fn issue(
    tier: IssueTier,
    code: IssueCode,
    step_id: Option<&str>,
    text: impl Into<String>,
) -> RecipeIssue {
    RecipeIssue {
        tier,
        code,
        step_id: step_id.map(str::to_owned),
        text: text.into(),
    }
}

/// One decimal at most, no trailing ".0".
fn grams(g: f32) -> String {
    let s = format!("{g:.1}");
    format!("{} g", s.trim_end_matches('0').trim_end_matches('.'))
}

fn role_words(role: DeviceRole) -> &'static str {
    match role {
        DeviceRole::DoseScale => "dose scale",
        DeviceRole::CupScale => "cup scale",
        DeviceRole::De1 => "DE1",
        DeviceRole::Grinder => "grinder",
        DeviceRole::Thermometer => "thermometer",
        DeviceRole::Refractometer => "refractometer",
    }
}

/// Every issue of `doc`: the recipe's own first, then each step's, in step
/// order.
#[must_use]
pub fn validate_recipe(doc: &RecipeDoc, facts: &RecipeFacts) -> Vec<RecipeIssue> {
    use IssueCode as C;
    use IssueTier as T;
    let mut out = Vec::new();
    if doc.brew.as_ref().is_some_and(|b| {
        matches!(b.water.target, HandWaterTarget::VolumeMl(_)) || b.water.ratio_ml_per_g.is_some()
    }) {
        out.push(issue(
            T::BlocksRun,
            C::UnsupportedImport,
            None,
            "Imported hand water needs a newer Crema",
        ));
    }
    if doc.steps.is_empty() {
        out.push(issue(T::BlocksSave, C::NoSteps, None, "Add a step to save"));
    }
    let known_runnable = doc
        .steps
        .iter()
        .any(|s| !matches!(s.kind, StepKind::Unknown(_)) || s.group() == StepGroup::Hand);
    if !doc.steps.is_empty() && !known_runnable {
        out.push(issue(
            T::BlocksRun,
            C::OnlyUnknownSteps,
            None,
            "Needs a newer Crema",
        ));
    }
    if doc.steps.len() > RECIPE_STEP_CAP {
        out.push(issue(
            T::Info,
            C::OverStepCap,
            None,
            format!(
                "{} steps: more than the editor adds ({RECIPE_STEP_CAP}). It runs as it is.",
                doc.steps.len()
            ),
        ));
    }
    if doc.brew.is_some() {
        let pours = doc.steps.iter().any(|s| {
            matches!(&s.kind, StepKind::Manual(m) if matches!(m.kind, ManualKind::Bloom | ManualKind::Pour))
        });
        if !pours {
            out.push(issue(
                T::Info,
                C::HandBrewNoPours,
                None,
                "Hand brew with no pours",
            ));
        }
    }
    if let Some(lib) = &facts.library {
        if let Some(c) = &doc.usually.coffee
            && !lib.open_coffee_keys.contains(&c.coffee_key)
        {
            out.push(issue(
                T::Info,
                C::UsualCoffeeNoBag,
                None,
                format!("No open bag of {}", c.name.trim()),
            ));
        }
        if let Some(g) = &doc.usually.grinder_id
            && !lib.grinder_ids.contains(g)
        {
            out.push(issue(
                T::Info,
                C::UsualGrinderRemoved,
                None,
                "The usual grinder was removed from Devices",
            ));
        }
        for gs in &doc.grinder_settings {
            if !lib.grinder_models.contains(&gs.grinder_model) {
                out.push(issue(
                    T::Info,
                    C::GrinderSettingsOtherModel,
                    None,
                    match crate::catalogue_entry(&gs.grinder_model) {
                        Some(g) => {
                            format!("Grinder settings for {}, which isn't in Devices", g.name())
                        }
                        None => "Grinder settings for a grinder that isn't in Devices".to_owned(),
                    },
                ));
            }
        }
    }

    // The water the hand brew's totals are checked against, in grams mode
    // (a ratio has no fixed grams to compare).
    let brew_water = doc.brew.as_ref().and_then(|b| match b.water.target {
        HandWaterTarget::Mass(YieldTarget::Grams(g)) => Some(g),
        _ => None,
    });
    let mut shots = 0usize;
    let on_dose = recipe_weighs_on(doc) == DeviceRole::DoseScale;
    // The last Total target on each scale.
    let mut last_total: Vec<(DeviceRole, f32)> = Vec::new();
    for step in &doc.steps {
        let id = Some(step.id.as_str());
        if crate::recipe::import_step_unsupported(step) {
            out.push(issue(
                T::BlocksRun,
                C::UnsupportedImport,
                id,
                "Imported step needs a newer Crema",
            ));
        }
        match &step.kind {
            StepKind::Unknown(_) => {
                let how = match step.group() {
                    StepGroup::Hand => "shown as an instruction",
                    StepGroup::Machine | StepGroup::Device => "skipped when run here",
                };
                out.push(issue(
                    T::Info,
                    C::UnknownStep,
                    id,
                    format!("Made on a newer Crema. Kept as it is, {how}."),
                ));
            }
            StepKind::Shot(s) => {
                shots += 1;
                if shots == RECIPE_MAX_SHOTS + 1 {
                    out.push(issue(
                        T::BlocksRun,
                        C::TooManyShots,
                        id,
                        format!("{RECIPE_MAX_SHOTS} shots is the most"),
                    ));
                }
                let (pid, name) = match &s.profile {
                    ProfileChoice::Profile { id, name, .. } => (id, name),
                    ProfileChoice::BeanProfile {
                        fallback_id,
                        fallback_name,
                        ..
                    } => (fallback_id, fallback_name),
                };
                if pid == crate::recipe_import::UNRESOLVED_PROFILE_ID
                    || facts
                        .library
                        .as_ref()
                        .is_some_and(|lib| !lib.profile_ids.contains(pid))
                {
                    out.push(issue(
                        T::BlocksRun,
                        C::ProfileMissing,
                        id,
                        crate::recipe_templates::no_profile_issue(pid, name).map_or_else(
                            || format!("{} isn't in your profiles", name.trim()),
                            str::to_owned,
                        ),
                    ));
                }
            }
            StepKind::Water(w) => match w.amount.amount {
                WaterAmountKind::Grams(g) if g > RECIPE_MAX_WATER_STEP_G => out.push(issue(
                    T::BlocksRun,
                    C::WaterOverMax,
                    id,
                    format!(
                        "{} is the most for one Hot water step",
                        grams(RECIPE_MAX_WATER_STEP_G)
                    ),
                )),
                WaterAmountKind::TimesShot(_) if shots == 0 => out.push(issue(
                    T::BlocksRun,
                    C::WaterTimesShotWithNoShot,
                    id,
                    "× the shot needs a Shot before it",
                )),
                _ => {}
            },
            StepKind::Steam(_) => {
                if let Some(dev) = &facts.device
                    && !dev.steam_calibrated
                {
                    out.push(issue(
                        T::Info,
                        C::SteamNotCalibrated,
                        id,
                        "No steam calibration: it steams for the set time",
                    ));
                }
            }
            StepKind::Manual(m) => {
                let Some(t) = m.target.as_ref().map(|t| t.target).filter(|t| t.is_valid()) else {
                    continue;
                };
                let on = if on_dose { DeviceRole::DoseScale } else { t.on };
                if t.mode == TargetMode::Total {
                    if let Some(&(_, prev)) = last_total.iter().find(|(r, _)| *r == on)
                        && t.g < prev
                    {
                        out.push(issue(
                            T::BlocksRun,
                            C::TotalBelowPrevious,
                            id,
                            format!("Lower than the total before it ({})", grams(prev)),
                        ));
                    }
                    last_total.retain(|(r, _)| *r != on);
                    last_total.push((on, t.g));
                    let water_onto_coffee = matches!(m.kind, ManualKind::Bloom | ManualKind::Pour)
                        && m.contents.as_ref().is_none_or(|c| *c == Contents::Water);
                    if water_onto_coffee
                        && let Some(w) = brew_water
                        && t.g > w
                    {
                        out.push(issue(
                            T::Info,
                            C::TotalAboveWater,
                            id,
                            format!("Above the hand brew's water ({})", grams(w)),
                        ));
                    }
                }
                if let Some(dev) = &facts.device {
                    let has = |r: DeviceRole| dev.scales.contains(&r);
                    // A recipe that weighs on the dose scale takes no other.
                    if !has(on) && (on_dose || !has(DeviceRole::CupScale)) {
                        out.push(issue(
                            T::Info,
                            C::NoScaleForTarget,
                            id,
                            if on_dose || on == DeviceRole::CupScale {
                                format!("No {}: it waits for a tap", role_words(on))
                            } else {
                                format!("No {} or cup scale: it waits for a tap", role_words(on))
                            },
                        ));
                    }
                }
            }
        }
    }
    out
}

/// The name the editor suggests from the steps (§6.1, drinks/30 §3.2): a
/// cleared name goes back to it, so a name is never empty.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "content", rename_all = "camelCase")]
pub enum SuggestedName {
    /// A name in words ("Americano").
    #[serde(rename_all = "camelCase")]
    Text { name: String },
    /// A hand brew: the shell's label for this method (a custom method's
    /// own name), as it labels methods everywhere.
    #[serde(rename_all = "camelCase")]
    Method { method: String },
}

/// The name [`SuggestedName`] gives for `doc`.
#[must_use]
pub fn suggested_name(doc: &RecipeDoc) -> SuggestedName {
    if let Some(b) = &doc.brew {
        return SuggestedName::Method {
            method: b.method.clone(),
        };
    }
    #[derive(PartialEq)]
    enum P {
        Shot,
        Water,
        Steam(Option<f32>),
        AddIce,
        AddMilk,
        AddOther(String),
        Steep,
        Other,
    }
    let parts: Vec<P> = doc
        .steps
        .iter()
        .filter_map(|s| match &s.kind {
            StepKind::Shot(_) => Some(P::Shot),
            StepKind::Water(_) => Some(P::Water),
            StepKind::Steam(st) => Some(P::Steam(st.milk_g)),
            StepKind::Manual(m) => Some(match (m.kind, &m.contents) {
                (ManualKind::Add, Some(Contents::Ice)) => P::AddIce,
                (ManualKind::Add, Some(Contents::Milk)) => P::AddMilk,
                (ManualKind::Add, Some(Contents::Other(o))) => P::AddOther(o.to_lowercase()),
                (ManualKind::Steep, _) => P::Steep,
                (ManualKind::Instruction, _) => return None,
                _ => P::Other,
            }),
            StepKind::Unknown(_) => None,
        })
        .collect();
    let name = match parts.as_slice() {
        [P::Shot] => "Espresso",
        [P::Shot, P::Water] => "Americano",
        [P::Water, P::Shot] => "Long black",
        [P::Shot, P::Water, P::Steam(_)] => "White Americano",
        [P::Shot, P::Steam(milk)] | [P::Steam(milk), P::Shot] => match milk {
            Some(g) if *g < 90.0 => "Cortado",
            Some(g) if *g > 170.0 => "Latte",
            _ => "Flat white",
        },
        [P::AddIce, P::Shot, P::AddMilk] => "Iced latte",
        [P::AddOther(t), P::Water, P::Steep] if t == "tea" => "Tea",
        _ => "New recipe",
    };
    SuggestedName::Text {
        name: name.to_owned(),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ValidateInput {
    doc: serde_json::Value,
    #[serde(default)]
    facts: RecipeFacts,
}

/// [`validate_recipe`] over JSON: `{ doc, facts? }` in, `[RecipeIssue]` out.
///
/// # Errors
/// On malformed input, or a recipe that needs a newer Crema.
pub fn validate_recipe_json(input_json: &str) -> Result<String, String> {
    let input: ValidateInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    let doc = RecipeDoc::from_value(input.doc).map_err(|e| e.to_string())?;
    serde_json::to_string(&validate_recipe(&doc, &input.facts)).map_err(|e| e.to_string())
}
