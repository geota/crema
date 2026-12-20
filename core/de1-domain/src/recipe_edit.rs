//! Every edit to a recipe is a core op (`recipes-unified.md` §2.1, §6.3):
//! [`recipe_edit`] takes the stored document and one [`RecipeEditOp`] and
//! returns the new document, the editor view and the op that undoes it. The
//! editor rules live here: when the hand brew appears, a new step's id and
//! defaults, the step cap, and that an Unknown step can only move or go.
//!
//! An op changes only the fields it names. Everything else, unknown keys at
//! every depth included, is written back as it was (`recipe.rs`'s
//! passthrough). Edits never touch `updatedAt`: Save does.
//!
//! [`recipe_dirty`] is the leave-with-changes guard (drinks/50 decisions
//! 17–20): whether a draft differs from what is saved.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use typeshare::typeshare;

use crate::brew::{StepAdvance, brew_method_preset, normalize_brew_method};
use crate::container::{Contents, DeviceRole, Target, TargetMode};
use crate::hot_water::HOT_WATER_DEFAULT_RATIO;
use crate::recipe::{
    CoffeeRef, GrinderSettingsFor, HandBrew, HandWater, HandWaterTarget, ManualKind, ManualStep,
    MilkKind, ProfileChoice, RecipeDoc, RecipeIcon, RecipeStep, RecipeYield, ShotStep, SteamStep,
    StepKind, StepKindName, StepTarget, Texture, WaterAmount, WaterAmountKind, WaterStep,
    derived_step_id, is_scale, json_value_eq, step_kind_info,
};
use crate::recipe_rules::RECIPE_STEP_CAP;
use crate::recipe_validate::RecipeFacts;
use crate::recipe_view::{RecipeEditorView, ViewUnits, WaterMode, recipe_editor_view};
use crate::yield_target::{YieldMode, YieldTarget};

/// A new hand brew's dose with no method preset, grams (as `blank_recipe`).
const FALLBACK_DOSE_G: f32 = 15.0;
/// A new hand brew's water with no method preset, grams (as `blank_recipe`).
const FALLBACK_WATER_G: f32 = 250.0;
/// The method a hand brew gets when an op names none.
const DEFAULT_METHOD: &str = "pourover";
/// A new Bloom: twice the dose, for 45 s (a common bloom; the sheet opens).
const NEW_BLOOM_S: u32 = 45;
/// A new Wait, seconds.
const NEW_WAIT_S: u32 = 30;
/// A new Steep, seconds (the Tea template's 3:00).
const NEW_STEEP_S: u32 = 180;
/// A new Hot water step with no shot before it: the Long black's 100 g.
const NEW_WATER_G: f32 = 100.0;
/// A new Steam step's milk: the Flat white's 130 g.
const NEW_STEAM_MILK_G: f32 = 130.0;

/// The usual coffee, as [`RecipeEditOp::SetUsually`] sets it.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsualCoffee {
    pub coffee_key: String,
    pub name: String,
    pub roaster: Option<String>,
}

/// The profile a Shot step pins.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShotProfile {
    pub id: String,
    pub name: String,
    /// "The bean's profile": the active bag's link at arm, else this one.
    pub bean_profile: bool,
}

/// One change to the hand brew.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "content", rename_all = "camelCase")]
pub enum BrewChange {
    #[serde(rename_all = "camelCase")]
    Method { method: String },
    #[serde(rename_all = "camelCase")]
    DoseG { g: f32 },
    /// The water as typed, in its mode.
    #[serde(rename_all = "camelCase")]
    Water { water: YieldTarget },
    /// The `g | 1:x` toggle: the same water in the other mode (grams ÷ dose,
    /// or dose × ratio rounded to the gram).
    #[serde(rename_all = "camelCase")]
    WaterMode { mode: YieldMode },
    #[serde(rename_all = "camelCase")]
    TempC { c: Option<f32> },
}

/// One field of one step.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "content", rename_all = "camelCase")]
pub enum StepField {
    #[serde(rename_all = "camelCase")]
    Prep { text: Option<String> },
    // Hand steps.
    #[serde(rename_all = "camelCase")]
    HandKind { kind: ManualKind },
    #[serde(rename_all = "camelCase")]
    Body { text: Option<String> },
    #[serde(rename_all = "camelCase")]
    Target { target: Option<Target> },
    #[serde(rename_all = "camelCase")]
    Contents { contents: Option<Contents> },
    #[serde(rename_all = "camelCase")]
    DurationS { s: Option<u32> },
    #[serde(rename_all = "camelCase")]
    Advance { advance: StepAdvance },
    /// A hand, Water or Steam step's vessel.
    #[serde(rename_all = "camelCase")]
    VesselId { id: Option<String> },
    // Shot steps.
    #[serde(rename_all = "camelCase")]
    Profile { profile: ShotProfile },
    #[serde(rename_all = "camelCase")]
    ShotDoseG { g: Option<f32> },
    #[serde(rename_all = "camelCase")]
    ShotYield { yield_target: Option<YieldTarget> },
    #[serde(rename_all = "camelCase")]
    TempOffsetC { c: Option<f32> },
    #[serde(rename_all = "camelCase")]
    PreinfS { s: Option<f32> },
    // Water steps.
    #[serde(rename_all = "camelCase")]
    WaterAmount { mode: WaterMode, value: f32 },
    #[serde(rename_all = "camelCase")]
    WaterTempC { c: Option<f32> },
    // Steam steps.
    #[serde(rename_all = "camelCase")]
    MilkG { g: Option<f32> },
    #[serde(rename_all = "camelCase")]
    SteamS { s: Option<f32> },
    #[serde(rename_all = "camelCase")]
    SteamTempC { c: Option<f32> },
    /// The milk kind's wire name; `None` = dairy.
    #[serde(rename_all = "camelCase")]
    Milk { milk: Option<String> },
    #[serde(rename_all = "camelCase")]
    FinishC { c: Option<f32> },
    #[serde(rename_all = "camelCase")]
    Texture { texture: Option<Texture> },
}

/// An edit (§6.3).
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "content", rename_all = "camelCase")]
pub enum RecipeEditOp {
    /// The name as typed; a cleared name is stored empty and shown as the
    /// suggestion.
    #[serde(rename_all = "camelCase")]
    SetName {
        name: String,
    },
    #[serde(rename_all = "camelCase")]
    SetDetails {
        drinker: Option<String>,
        notes: Option<String>,
    },
    /// The user's order among pins; `None` = not pinned.
    #[serde(rename_all = "camelCase")]
    SetPinned {
        rank: Option<u32>,
    },
    /// A cup, a brewer or a glyph; `None` = drawn from the steps.
    #[serde(rename_all = "camelCase")]
    SetIcon {
        glyph: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    SetUsually {
        coffee: Option<UsualCoffee>,
        grinder_id: Option<String>,
    },
    /// The scale a recipe with no machine step weighs on (DECISIONS X48):
    /// the cup scale or the dose scale.
    #[serde(rename_all = "camelCase")]
    SetWeighOn {
        on: DeviceRole,
    },
    /// One grinder model's settings, a JSON object; `None` removes them.
    #[serde(rename_all = "camelCase")]
    SetGrinderSettings {
        model: String,
        settings_json: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    SetBrew {
        change: BrewChange,
    },
    RemoveHandBrew,
    /// Add a step of `kind` at `at` (the end when `None`). A kind that
    /// suggests a hand brew adds one when there is none, for `method` (else
    /// a pour-over). A Shot needs its `profile`.
    #[serde(rename_all = "camelCase")]
    AddStep {
        kind: StepKindName,
        at: Option<u32>,
        method: Option<String>,
        profile: Option<ShotProfile>,
    },
    #[serde(rename_all = "camelCase")]
    RemoveStep {
        id: String,
    },
    /// Move a step to index `to`; ids are kept.
    #[serde(rename_all = "camelCase")]
    MoveStep {
        id: String,
        to: u32,
    },
    /// The label; `None` or blank = the kind's default.
    #[serde(rename_all = "camelCase")]
    SetStepLabel {
        id: String,
        label: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    SetStepField {
        id: String,
        field: StepField,
    },
    /// Put top-level fields back as they were: the undo of every other op.
    /// `fields` is an object of the stored keys and their values.
    #[serde(rename_all = "camelCase")]
    RestoreFields {
        #[typeshare(serialized_as = "Json")]
        fields: Value,
    },
}

/// Why an op changed nothing.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EditRefusal {
    /// [`RECIPE_STEP_CAP`] steps already.
    StepCap,
    /// No step has that id.
    NoSuchStep,
    /// An Unknown step can only move or be removed.
    UnknownStep,
    /// The field isn't one this step's kind has.
    NotThisKind,
    /// There is no hand brew to change.
    NoHandBrew,
    /// A Shot step needs a profile.
    NeedsProfile,
    /// A number that isn't finite, or below zero; a target of 0 g; settings
    /// that aren't an object; a device that isn't a scale; fields that don't
    /// make a recipe.
    BadValue,
}

/// What [`recipe_edit`] returns.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipeEditResult {
    /// The document after the op (unchanged when refused).
    pub doc: RecipeDoc,
    pub view: RecipeEditorView,
    /// The op that puts it back; `None` when nothing changed.
    pub undo: Option<RecipeEditOp>,
    pub refused: Option<EditRefusal>,
}

type Edit = Result<(), EditRefusal>;

fn finite(v: f32) -> Result<f32, EditRefusal> {
    if v.is_finite() && v >= 0.0 {
        Ok(v)
    } else {
        Err(EditRefusal::BadValue)
    }
}

fn opt_finite(v: Option<f32>) -> Result<Option<f32>, EditRefusal> {
    v.map(finite).transpose()
}

fn text(v: Option<String>) -> Option<String> {
    v.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
}

fn profile_choice(p: ShotProfile, old: Option<&ProfileChoice>) -> ProfileChoice {
    // A profile's unknown keys stay when the same kind of choice is re-set.
    let extra = match (old, p.bean_profile) {
        (Some(ProfileChoice::Profile { extra, .. }), false)
        | (Some(ProfileChoice::BeanProfile { extra, .. }), true) => extra.clone(),
        _ => Map::new(),
    };
    if p.bean_profile {
        ProfileChoice::BeanProfile {
            fallback_id: p.id,
            fallback_name: p.name,
            extra,
        }
    } else {
        ProfileChoice::Profile {
            id: p.id,
            name: p.name,
            extra,
        }
    }
}

/// A hand brew seeded from `method`'s preset (§2.8), as `blank_recipe`.
fn new_hand_brew(method: Option<&str>) -> HandBrew {
    let raw = method
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .unwrap_or(DEFAULT_METHOD);
    let preset = brew_method_preset(raw);
    let water = preset
        .as_ref()
        .and_then(|p| p.seed_water_g.or(p.seed_yield_g))
        .unwrap_or(FALLBACK_WATER_G);
    HandBrew {
        method: if raw.starts_with("custom:") {
            raw.to_owned()
        } else {
            normalize_brew_method(raw).unwrap_or_else(|| raw.to_owned())
        },
        dose_g: preset.as_ref().map_or(FALLBACK_DOSE_G, |p| p.seed_dose_g),
        water: HandWater::new(YieldTarget::Grams(water)),
        temp_c: preset.and_then(|p| p.seed_temp_c),
        extra: Map::new(),
    }
}

/// The hand brew's water in grams at its own dose.
fn brew_water_g(b: &HandBrew) -> Option<f32> {
    match b.water.target {
        HandWaterTarget::Mass(YieldTarget::Grams(g)) => Some(g),
        HandWaterTarget::Mass(YieldTarget::Ratio(r)) => Some((b.dose_g * r).round()),
        HandWaterTarget::VolumeMl(_) => None,
    }
}

/// A fresh step id: [`derived_step_id`] over a salt no step in `doc` has.
fn new_step_id(doc: &RecipeDoc) -> String {
    (0u32..)
        .map(|n| derived_step_id(&doc.id, &format!("new/{n}")))
        .find(|id| doc.steps.iter().all(|s| &s.id != id))
        .unwrap_or_default()
}

/// A new step of `kind` with its kind's defaults (§6.2: the row lands with
/// its sheet open on these).
fn new_step(
    doc: &RecipeDoc,
    kind: StepKindName,
    at: usize,
    profile: Option<ShotProfile>,
) -> Result<RecipeStep, EditRefusal> {
    let info = step_kind_info(kind);
    let body = match kind {
        StepKindName::Shot => StepKind::Shot(ShotStep {
            profile: profile_choice(profile.ok_or(EditRefusal::NeedsProfile)?, None),
            dose_g: None,
            yield_target: None,
            temp_offset_c: None,
            preinf_s: None,
            target_volume_ml: None,
        }),
        StepKindName::Steam => StepKind::Steam(SteamStep {
            milk_g: Some(NEW_STEAM_MILK_G),
            ..SteamStep::default()
        }),
        StepKindName::Water => {
            let shot_before = doc.steps[..at]
                .iter()
                .any(|s| matches!(s.kind, StepKind::Shot(_)));
            StepKind::Water(WaterStep {
                amount: WaterAmount {
                    amount: if shot_before {
                        WaterAmountKind::TimesShot(HOT_WATER_DEFAULT_RATIO)
                    } else {
                        WaterAmountKind::Grams(NEW_WATER_G)
                    },
                    extra: Map::new(),
                },
                temp_c: None,
                vessel_id: None,
                flow_ml_per_sec: None,
                vessel_snapshot: None,
            })
        }
        other => {
            let mk = other.manual().unwrap_or_default();
            let brew = doc.brew.as_ref();
            let total = |g: f32| {
                Some(StepTarget::new(Target {
                    mode: info.default_target_mode.unwrap_or(TargetMode::Total),
                    g,
                    on: crate::container::DeviceRole::CupScale,
                }))
            };
            let (target, duration_s, advance) = match mk {
                ManualKind::Pour => (
                    brew.and_then(brew_water_g).and_then(total),
                    None,
                    StepAdvance::Auto,
                ),
                ManualKind::Bloom => (
                    brew.and_then(|b| total((b.dose_g * 2.0).round())),
                    Some(NEW_BLOOM_S),
                    StepAdvance::Auto,
                ),
                ManualKind::Wait => (None, Some(NEW_WAIT_S), StepAdvance::Auto),
                ManualKind::Steep => (None, Some(NEW_STEEP_S), StepAdvance::Auto),
                ManualKind::Drawdown | ManualKind::Instruction => (None, None, StepAdvance::Manual),
                ManualKind::Add | ManualKind::Stir | ManualKind::Press => {
                    (None, None, StepAdvance::Auto)
                }
            };
            StepKind::Manual(ManualStep {
                kind: mk,
                target,
                duration_s,
                advance,
                ..ManualStep::default()
            })
        }
    };
    Ok(RecipeStep {
        id: new_step_id(doc),
        label: None,
        prep: None,
        kind: body,
        extra: Map::new(),
    })
}

fn step_mut<'a>(doc: &'a mut RecipeDoc, id: &str) -> Result<&'a mut RecipeStep, EditRefusal> {
    let step = doc
        .steps
        .iter_mut()
        .find(|s| s.id == id)
        .ok_or(EditRefusal::NoSuchStep)?;
    if matches!(step.kind, StepKind::Unknown(_)) {
        return Err(EditRefusal::UnknownStep);
    }
    Ok(step)
}

fn set_field(step: &mut RecipeStep, field: StepField) -> Edit {
    use StepField as F;
    let bad = Err(EditRefusal::NotThisKind);
    match (field, &mut step.kind) {
        (F::Prep { text: t }, _) => step.prep = text(t),
        (F::HandKind { kind }, StepKind::Manual(m)) => m.kind = kind,
        (F::Body { text: t }, StepKind::Manual(m)) => m.body = text(t),
        (F::Target { target }, StepKind::Manual(m)) => match target {
            None => m.target = None,
            Some(t) if t.is_valid() => match &mut m.target {
                Some(old) => old.target = t,
                None => m.target = Some(StepTarget::new(t)),
            },
            Some(_) => return Err(EditRefusal::BadValue),
        },
        (F::Contents { contents }, StepKind::Manual(m)) => m.contents = contents,
        (F::DurationS { s }, StepKind::Manual(m)) => m.duration_s = s.filter(|s| *s > 0),
        (F::Advance { advance }, StepKind::Manual(m)) => m.advance = advance,
        (F::VesselId { id }, StepKind::Manual(ManualStep { vessel_id, .. }))
        | (F::VesselId { id }, StepKind::Water(WaterStep { vessel_id, .. }))
        | (F::VesselId { id }, StepKind::Steam(SteamStep { vessel_id, .. })) => {
            *vessel_id = text(id)
        }
        (F::Profile { profile }, StepKind::Shot(s)) => {
            s.profile = profile_choice(profile, Some(&s.profile))
        }
        (F::ShotDoseG { g }, StepKind::Shot(s)) => s.dose_g = opt_finite(g)?,
        (F::ShotYield { yield_target }, StepKind::Shot(s)) => match yield_target {
            None => s.yield_target = None,
            Some(y) => {
                let (YieldTarget::Grams(v) | YieldTarget::Ratio(v)) = y;
                finite(v)?;
                match &mut s.yield_target {
                    Some(old) => old.target = y,
                    None => s.yield_target = Some(RecipeYield::new(y)),
                }
            }
        },
        (F::TempOffsetC { c }, StepKind::Shot(s)) => {
            s.temp_offset_c = c
                .map(|c| {
                    if c.is_finite() {
                        Ok(c)
                    } else {
                        Err(EditRefusal::BadValue)
                    }
                })
                .transpose()?;
        }
        (F::PreinfS { s: v }, StepKind::Shot(s)) => s.preinf_s = opt_finite(v)?,
        (F::WaterAmount { mode, value }, StepKind::Water(w)) => {
            let v = finite(value)?;
            w.amount.amount = match mode {
                WaterMode::Grams => WaterAmountKind::Grams(v),
                WaterMode::TimesShot => WaterAmountKind::TimesShot(v),
            };
        }
        (F::WaterTempC { c }, StepKind::Water(w)) => w.temp_c = opt_finite(c)?,
        (F::MilkG { g }, StepKind::Steam(s)) => s.milk_g = opt_finite(g)?,
        (F::SteamS { s: v }, StepKind::Steam(s)) => s.steam_s = opt_finite(v)?,
        (F::SteamTempC { c }, StepKind::Steam(s)) => s.steam_temp_c = opt_finite(c)?,
        (F::Milk { milk }, StepKind::Steam(s)) => s.milk = text(milk).map(MilkKind::from_wire),
        (F::FinishC { c }, StepKind::Steam(s)) => s.finish_c = opt_finite(c)?,
        (F::Texture { texture }, StepKind::Steam(s)) => s.texture = texture,
        _ => return bad,
    }
    Ok(())
}

fn set_brew(b: &mut HandBrew, change: BrewChange) -> Edit {
    match change {
        BrewChange::Method { method } => {
            let m = method.trim();
            if m.is_empty() {
                return Err(EditRefusal::BadValue);
            }
            b.method = if m.starts_with("custom:") {
                m.to_owned()
            } else {
                normalize_brew_method(m).unwrap_or_else(|| m.to_owned())
            };
        }
        BrewChange::DoseG { g } => b.dose_g = finite(g)?,
        BrewChange::Water { water } => {
            let (YieldTarget::Grams(v) | YieldTarget::Ratio(v)) = water;
            finite(v)?;
            if !matches!(b.water.target, HandWaterTarget::Mass(_)) {
                return Err(EditRefusal::BadValue);
            }
            b.water.target = HandWaterTarget::Mass(water);
        }
        BrewChange::WaterMode { mode } => {
            let HandWaterTarget::Mass(target) = b.water.target else {
                return Err(EditRefusal::BadValue);
            };
            b.water.target = HandWaterTarget::Mass(match (mode, target) {
                (YieldMode::Grams, YieldTarget::Ratio(r)) => {
                    YieldTarget::Grams((b.dose_g * r).round())
                }
                (YieldMode::Ratio, YieldTarget::Grams(g)) if b.dose_g > 0.0 => {
                    YieldTarget::Ratio(((g / b.dose_g) * 10.0).round() / 10.0)
                }
                (_, same) => same,
            });
        }
        BrewChange::TempC { c } => b.temp_c = opt_finite(c)?,
    }
    Ok(())
}

/// Write `doc` and read it back as JSON (so an `f32` reads as written).
fn written(doc: &RecipeDoc) -> Value {
    serde_json::to_string(doc)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(Value::Null)
}

fn apply(doc: &mut RecipeDoc, op: RecipeEditOp) -> Edit {
    use RecipeEditOp as O;
    match op {
        O::SetName { name } => doc.name = name.trim().to_owned(),
        O::SetDetails { drinker, notes } => {
            doc.drinker = text(drinker);
            doc.notes = text(notes);
        }
        O::SetPinned { rank } => doc.pin_rank = rank,
        O::SetIcon { glyph } => doc.icon = text(glyph).map(RecipeIcon::Glyph),
        O::SetUsually { coffee, grinder_id } => {
            doc.usually.coffee = coffee.map(|c| {
                // The same coffee keeps its unknown keys.
                let extra = doc
                    .usually
                    .coffee
                    .as_ref()
                    .filter(|old| old.coffee_key == c.coffee_key)
                    .map(|old| old.extra.clone())
                    .unwrap_or_default();
                CoffeeRef {
                    coffee_key: c.coffee_key,
                    name: c.name,
                    roaster: text(c.roaster),
                    extra,
                }
            });
            doc.usually.grinder_id = text(grinder_id);
        }
        O::SetWeighOn { on } => {
            if !is_scale(on) {
                return Err(EditRefusal::BadValue);
            }
            doc.weigh_on = on;
        }
        O::SetGrinderSettings {
            model,
            settings_json,
        } => {
            let at = doc
                .grinder_settings
                .iter()
                .position(|g| g.grinder_model == model);
            match settings_json {
                None => {
                    if let Some(i) = at {
                        doc.grinder_settings.remove(i);
                    }
                }
                Some(json) => {
                    let Ok(Value::Object(settings)) = serde_json::from_str::<Value>(&json) else {
                        return Err(EditRefusal::BadValue);
                    };
                    match at {
                        Some(i) => doc.grinder_settings[i].settings = settings,
                        None => doc.grinder_settings.push(GrinderSettingsFor {
                            grinder_model: model,
                            settings,
                            extra: Map::new(),
                        }),
                    }
                }
            }
        }
        O::SetBrew { change } => {
            set_brew(doc.brew.as_mut().ok_or(EditRefusal::NoHandBrew)?, change)?
        }
        O::RemoveHandBrew => {
            if doc.brew.take().is_none() {
                return Err(EditRefusal::NoHandBrew);
            }
        }
        O::AddStep {
            kind,
            at,
            method,
            profile,
        } => {
            if doc.steps.len() >= RECIPE_STEP_CAP {
                return Err(EditRefusal::StepCap);
            }
            let at = at
                .and_then(|a| usize::try_from(a).ok())
                .map_or(doc.steps.len(), |a| a.min(doc.steps.len()));
            if doc.brew.is_none() && step_kind_info(kind).suggests_hand_brew {
                doc.brew = Some(new_hand_brew(method.as_deref()));
            }
            let step = new_step(doc, kind, at, profile)?;
            doc.steps.insert(at, step);
        }
        O::RemoveStep { id } => {
            let i = doc
                .steps
                .iter()
                .position(|s| s.id == id)
                .ok_or(EditRefusal::NoSuchStep)?;
            doc.steps.remove(i);
        }
        O::MoveStep { id, to } => {
            let i = doc
                .steps
                .iter()
                .position(|s| s.id == id)
                .ok_or(EditRefusal::NoSuchStep)?;
            let step = doc.steps.remove(i);
            let to = usize::try_from(to).map_or(doc.steps.len(), |t| t.min(doc.steps.len()));
            doc.steps.insert(to, step);
        }
        O::SetStepLabel { id, label } => step_mut(doc, &id)?.label = text(label),
        O::SetStepField { id, field } => set_field(step_mut(doc, &id)?, field)?,
        O::RestoreFields { fields } => {
            let Value::Object(fields) = fields else {
                return Err(EditRefusal::BadValue);
            };
            let Value::Object(mut v) = written(doc) else {
                return Err(EditRefusal::BadValue);
            };
            // The id and shape version stay: an undo never makes another recipe.
            for (k, val) in fields {
                if k != "id" && k != "v" {
                    v.insert(k, val);
                }
            }
            *doc = RecipeDoc::from_value(Value::Object(v)).map_err(|_| EditRefusal::BadValue)?;
        }
    }
    Ok(())
}

/// The undo of a change from `before` to `after`: the stored top-level
/// fields that differ, as they were. One only written after the change (the
/// dose scale's `weighOn`) goes back to unset.
fn undo_of(before: &Value, after: &Value) -> Option<RecipeEditOp> {
    let (Value::Object(b), Value::Object(a)) = (before, after) else {
        return None;
    };
    let mut fields = Map::new();
    for (k, v) in b {
        if !a.get(k).is_some_and(|w| json_value_eq(v, w)) {
            fields.insert(k.clone(), v.clone());
        }
    }
    for k in a.keys().filter(|k| !b.contains_key(*k)) {
        fields.insert(k.clone(), Value::Null);
    }
    (!fields.is_empty()).then_some(RecipeEditOp::RestoreFields {
        fields: Value::Object(fields),
    })
}

/// Apply `op` to `doc` (§6.3). A refused op returns the document unchanged
/// and says why.
#[must_use]
pub fn recipe_edit(
    doc: RecipeDoc,
    op: RecipeEditOp,
    facts: &RecipeFacts,
    units: &ViewUnits,
) -> RecipeEditResult {
    recipe_edits(doc, vec![op], facts, units)
}

/// Several ops as one edit, with one undo: all of them, or none when one is
/// refused.
pub(crate) fn recipe_edits(
    doc: RecipeDoc,
    ops: Vec<RecipeEditOp>,
    facts: &RecipeFacts,
    units: &ViewUnits,
) -> RecipeEditResult {
    let before = written(&doc);
    let mut next = doc.clone();
    let (doc, refused) = match ops.into_iter().try_for_each(|op| apply(&mut next, op)) {
        Ok(()) => (next, None),
        Err(r) => (doc, Some(r)),
    };
    let undo = undo_of(&before, &written(&doc));
    RecipeEditResult {
        view: recipe_editor_view(&doc, facts, units),
        doc,
        undo,
        refused,
    }
}

/// Keys a draft may differ in without being dirty: not the user's edits.
const NOT_EDITS: &[&str] = &["updatedAt", "lastUsedAt"];

/// A stored recipe as the editor compares it: decoded and written back (so
/// a row written by an older build, with keys missing, compares by value),
/// without [`NOT_EDITS`].
fn comparable(v: Value) -> Value {
    let mut out = match RecipeDoc::from_value(v.clone()) {
        Ok(doc) => written(&doc),
        Err(_) => v,
    };
    if let Value::Object(m) = &mut out {
        for k in NOT_EDITS {
            m.remove(*k);
        }
    }
    out
}

/// Whether `draft` has changes against `saved` (the leave guard, §6.2).
#[must_use]
pub fn recipe_dirty(saved: Value, draft: Value) -> bool {
    !json_value_eq(&comparable(saved), &comparable(draft))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EditInput {
    doc: Value,
    op: RecipeEditOp,
    #[serde(default)]
    facts: RecipeFacts,
    #[serde(default)]
    units: ViewUnits,
}

/// [`recipe_edit`] over JSON: `{ doc, op, facts?, units? }` in, a
/// [`RecipeEditResult`] out.
///
/// # Errors
/// On malformed input, or a recipe that needs a newer Crema (it can't be
/// edited here).
pub fn recipe_edit_json(input_json: &str) -> Result<String, String> {
    let input: EditInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    let doc = RecipeDoc::from_value(input.doc).map_err(|e| e.to_string())?;
    serde_json::to_string(&recipe_edit(doc, input.op, &input.facts, &input.units))
        .map_err(|e| e.to_string())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ViewInput {
    doc: Value,
    #[serde(default)]
    facts: RecipeFacts,
    #[serde(default)]
    units: ViewUnits,
}

/// [`recipe_editor_view`] over JSON: `{ doc, facts?, units? }` in, a
/// [`RecipeEditorView`] out (opening the editor).
///
/// # Errors
/// On malformed input, or a recipe that needs a newer Crema.
pub fn recipe_editor_view_json(input_json: &str) -> Result<String, String> {
    let input: ViewInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    let doc = RecipeDoc::from_value(input.doc).map_err(|e| e.to_string())?;
    serde_json::to_string(&recipe_editor_view(&doc, &input.facts, &input.units))
        .map_err(|e| e.to_string())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DirtyInput {
    saved: Value,
    draft: Value,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DirtyOutput {
    dirty: bool,
}

/// [`recipe_dirty`] over JSON: `{ saved, draft }` in, `{ dirty }` out.
///
/// # Errors
/// On malformed input.
pub fn recipe_dirty_json(input_json: &str) -> Result<String, String> {
    let input: DirtyInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&DirtyOutput {
        dirty: recipe_dirty(input.saved, input.draft),
    })
    .map_err(|e| e.to_string())
}
