//! How a recipe's steps end and what their targets are (`recipes-unified.md`
//! §2.6, §2.7): the one place either is decided. The runner, the editor's
//! grey numbers, the Manual page's staircase and the library chain all read
//! them through views; the shells never read a raw target.
//!
//! - [`step_end`] states how a step ends. The hand-step rules are
//!   [`BrewSessionMonitor`](crate::BrewSessionMonitor)'s, kept exactly
//!   (a target only ends the step, a time only counts down, both: the target
//!   says "stop pouring" and the time ends the step, an open Drawdown's time
//!   is guidance). A machine step ends when the machine's session does; this
//!   module never decides when a machine stops (the machine and the stop
//!   rules do), only when the run moves past it.
//! - [`resolve_steps`] computes every target for this cup. In ratio mode the
//!   hand brew's water and its Bloom and Pour totals follow this cup's dose,
//!   rounded to the nearest gram; in grams mode (every migrated recipe)
//!   nothing scales. Water × the shot follows the shot as poured, else its
//!   target (A23).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::brew::StepAdvance;
use crate::container::{DeviceRole, Target, TargetMode};
use crate::recipe::{
    HandWaterTarget, ManualKind, ManualStep, RecipeDoc, RecipeStep, StepGroup, StepKind,
    StepKindName, WaterAmountKind,
};
use crate::recipe_view::recipe_weighs_on;
use crate::yield_target::YieldTarget;

/// The most steps the editor adds (§2.11). Migration and import never
/// truncate: a longer recipe saves and runs, with an info line.
pub const RECIPE_STEP_CAP: usize = 20;

/// More Shot steps than this can't run (§2.11).
pub const RECIPE_MAX_SHOTS: usize = 4;

/// The most one Water step pours, grams: the u8 wire cap (§2.4).
pub const RECIPE_MAX_WATER_STEP_G: f32 = 250.0;

/// A Steam session shorter than this is a purge, not the step (§2.6).
pub const STEAM_STEP_MIN_S: u32 = 5;

/// The machine session that ends a machine step.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MachineSession {
    /// `ShotCompleted`, and the shot is kept, whoever started it (§3.9).
    Shot,
    /// `SteamSessionCompleted` with at least [`STEAM_STEP_MIN_S`] of steam.
    Steam,
    /// `WaterSessionCompleted`.
    Water,
}

/// A weight a step watches: grams on a scale, counted as what the step adds
/// or as the vessel's running total.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WeightRule {
    pub mode: TargetMode,
    pub g: f32,
    /// The scale's role, as the step names it.
    pub on: DeviceRole,
}

/// What ends a step by itself (§2.6). Any step also ends by Skip.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "content", rename_all = "camelCase")]
pub enum EndRule {
    /// Only a tap: Next, Skip or the scale's Next step.
    Tap,
    /// A countdown of this many seconds.
    #[serde(rename_all = "camelCase")]
    Timer { s: u32 },
    /// The weight reaching its target. With no scale for its role (and no
    /// cup scale to fall back to), or once the scale is stale, it waits for a
    /// tap instead; it never ends by itself without a reading.
    #[serde(rename_all = "camelCase")]
    Weight { weight: WeightRule },
    /// The machine's session ending.
    #[serde(rename_all = "camelCase")]
    MachineSession {
        session: MachineSession,
        /// A shorter session doesn't count (Steam's purges).
        min_s: Option<u32>,
    },
    /// Never runs here: an Unknown machine or device step, shown as skipped.
    Skipped,
}

/// How a step ends: the rule, plus what the step shows on the way.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StepEnd {
    pub rule: EndRule,
    /// A weight that says "stop pouring" while the timer runs on (Bloom: a
    /// target and a time). It cues; it doesn't end the step.
    pub stop_pouring: Option<WeightRule>,
    /// A time shown as guidance only, never counted down (an open
    /// Drawdown's "finishes around 3:00", `has_expected_duration`).
    pub expected_s: Option<u32>,
    /// After its own end (or from the start, for [`EndRule::Tap`]) it holds
    /// for a tap, with a Boundary cue: `advance: Manual`, or tap-only.
    pub holds_for_tap: bool,
}

impl StepEnd {
    fn new(rule: EndRule) -> Self {
        let holds_for_tap = rule == EndRule::Tap;
        Self {
            rule,
            stop_pouring: None,
            expected_s: None,
            holds_for_tap,
        }
    }
}

/// A usable target: grams finite and above zero.
fn usable(t: &Target) -> Option<WeightRule> {
    t.is_valid().then_some(WeightRule {
        mode: t.mode,
        g: t.g,
        on: t.on,
    })
}

/// An open Drawdown's time is guidance, not a countdown (today's
/// `BrewStep::has_expected_duration`).
fn has_expected_duration(m: &ManualStep) -> bool {
    m.kind == ManualKind::Drawdown && m.advance == StepAdvance::Manual && m.duration_s.is_some()
}

/// How a hand step ends, with its target as given (stored or resolved).
fn manual_end(m: &ManualStep, target: Option<WeightRule>) -> StepEnd {
    let manual = m.advance == StepAdvance::Manual;
    let duration = m.duration_s.filter(|d| *d > 0);
    if has_expected_duration(m) {
        // Its time is guidance; a target still says "stop pouring", as
        // `BrewSessionMonitor` cues it.
        let mut end = StepEnd::new(EndRule::Tap);
        end.expected_s = duration;
        end.stop_pouring = target;
        return end;
    }
    match (target, duration) {
        (Some(w), Some(s)) => StepEnd {
            rule: EndRule::Timer { s },
            stop_pouring: Some(w),
            expected_s: None,
            holds_for_tap: manual,
        },
        (Some(w), None) => StepEnd {
            rule: EndRule::Weight { weight: w },
            stop_pouring: None,
            expected_s: None,
            holds_for_tap: manual,
        },
        (None, Some(s)) => StepEnd {
            rule: EndRule::Timer { s },
            stop_pouring: None,
            expected_s: None,
            holds_for_tap: manual,
        },
        (None, None) => StepEnd::new(EndRule::Tap),
    }
}

/// How `step` ends, with its stored target (§2.6). For this cup's targets,
/// read [`ResolvedStep::end`].
#[must_use]
pub fn step_end(step: &RecipeStep) -> StepEnd {
    end_with(step, None)
}

fn end_with(step: &RecipeStep, resolved: Option<WeightRule>) -> StepEnd {
    match &step.kind {
        StepKind::Shot(_) => StepEnd::new(EndRule::MachineSession {
            session: MachineSession::Shot,
            min_s: None,
        }),
        StepKind::Steam(_) => StepEnd::new(EndRule::MachineSession {
            session: MachineSession::Steam,
            min_s: Some(STEAM_STEP_MIN_S),
        }),
        StepKind::Water(_) => StepEnd::new(EndRule::MachineSession {
            session: MachineSession::Water,
            min_s: None,
        }),
        StepKind::Manual(m) => {
            let target = resolved.or_else(|| m.target.as_ref().and_then(|t| usable(&t.target)));
            manual_end(m, target)
        }
        StepKind::Unknown(_) => match step.group() {
            // Shown as an instruction: its label and body, until a tap.
            StepGroup::Hand => StepEnd::new(EndRule::Tap),
            StepGroup::Machine | StepGroup::Device => StepEnd::new(EndRule::Skipped),
        },
    }
}

/// Where this cup's dose came from.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CupDoseFrom {
    /// The recipe's `brew.dose_g` (nothing weighed or typed).
    #[default]
    Recipe,
    /// Weighed on a scale this cup.
    Scale,
    /// Typed for this cup.
    Typed,
}

/// What this cup brings to [`resolve_steps`].
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ResolveCup {
    /// This cup's dose, grams; `None` = the recipe's. In a recipe with a hand
    /// brew it is the brew's, never a Shot step's.
    pub dose_g: Option<f32>,
    /// Where [`Self::dose_g`] came from; ignored without one.
    pub dose_from: CupDoseFrom,
    /// The scale roles connected now; `None` = not known (no scale checks).
    pub scales: Option<Vec<DeviceRole>>,
    /// Grams out of each Shot step already poured this cup, by step id.
    pub poured: BTreeMap<String, f32>,
    /// Grams out the DE1 was told to stop each Shot step at, by step id: kept
    /// from its shot, so nothing that changes later moves it. 0 = that shot
    /// had no target. It stands in for the step's own numbers; a step with
    /// none here resolves from those.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub shot_targets: BTreeMap<String, f32>,
}

/// The hand brew for this cup.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedBrew {
    pub method: String,
    /// The dose this cup uses.
    pub dose_g: f32,
    pub dose_from: CupDoseFrom,
    /// The water for this cup, grams: as stored in grams mode, dose × ratio
    /// rounded to the gram in ratio mode.
    pub water_g: f32,
    /// The ratio, in ratio mode.
    pub ratio: Option<f32>,
    /// What Bloom and Pour totals are multiplied by: this cup's dose ÷ the
    /// recipe's in ratio mode, else 1.
    pub factor: f32,
    pub temp_c: Option<f32>,
}

/// A weight target for this cup.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedTarget {
    pub mode: TargetMode,
    /// Grams for this cup: scaled and rounded to the gram, or as stored.
    pub g: f32,
    /// As stored on the step.
    pub stored_g: f32,
    /// Whether it follows this cup's dose (ratio mode, a Bloom or Pour total).
    pub scaled: bool,
    /// The scale's role, as the step names it. Every target of a recipe that
    /// weighs on the dose scale ([`recipe_weighs_on`]) is on the dose scale.
    pub on: DeviceRole,
    /// The scale it is weighed on now: its role, else the cup scale; `None`
    /// = no scale, so the step waits for a tap. Its role when the scales
    /// aren't known, or when the recipe weighs on the dose scale: such a run
    /// waits for that scale and never takes the other one instead.
    pub weighed_on: Option<DeviceRole>,
}

/// One step for this cup.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedStep {
    pub id: String,
    /// The kind, or `None` for an Unknown step.
    pub kind: Option<StepKindName>,
    pub group: StepGroup,
    pub target: Option<ResolvedTarget>,
    /// A Water step's grams: as stored, or × the shot as poured (else its
    /// target), rounded to the gram; `None` when × the shot has no shot.
    pub water_g: Option<f32>,
    /// A Shot step's target grams out: what the DE1 is told
    /// ([`ResolveCup::shot_targets`]), else its grams target, else its ratio ×
    /// its dose (or this cup's); `None` = the profile's. Its measured yield
    /// instead feeds subsequent × shot Water steps.
    pub shot_out_g: Option<f32>,
    pub duration_s: Option<u32>,
    /// How it ends, with this cup's target.
    pub end: StepEnd,
}

/// What [`resolve_steps`] returns.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedRecipe {
    pub brew: Option<ResolvedBrew>,
    pub steps: Vec<ResolvedStep>,
}

fn finite_pos(v: Option<f32>) -> Option<f32> {
    v.filter(|x| x.is_finite() && *x > 0.0)
}

/// The scale a role is weighed on now (§2.3): its own, else the cup scale,
/// else none.
fn weighed_on(on: DeviceRole, scales: Option<&[DeviceRole]>) -> Option<DeviceRole> {
    match scales {
        None => Some(on),
        Some(s) if s.contains(&on) => Some(on),
        Some(s) if s.contains(&DeviceRole::CupScale) => Some(DeviceRole::CupScale),
        Some(_) => None,
    }
}

fn resolve_brew(doc: &RecipeDoc, cup: &ResolveCup) -> Option<ResolvedBrew> {
    let b = doc.brew.as_ref()?;
    let (dose_g, dose_from) = match finite_pos(cup.dose_g) {
        Some(d) => (d, cup.dose_from),
        None => (b.dose_g, CupDoseFrom::Recipe),
    };
    let (water_g, ratio, factor) = match b.water.target {
        HandWaterTarget::VolumeMl(_) => return None,
        HandWaterTarget::Mass(YieldTarget::Grams(g)) => (g, None, 1.0),
        HandWaterTarget::Mass(YieldTarget::Ratio(r)) => {
            let factor = match finite_pos(Some(b.dose_g)) {
                Some(recipe_dose) => dose_g / recipe_dose,
                None => 1.0,
            };
            ((dose_g * r).round(), Some(r), factor)
        }
    };
    Some(ResolvedBrew {
        method: b.method.clone(),
        dose_g,
        dose_from,
        water_g,
        ratio,
        factor,
        temp_c: b.temp_c,
    })
}

/// Every step's targets, grams and end for this cup (§2.7).
#[must_use]
pub fn resolve_steps(doc: &RecipeDoc, cup: &ResolveCup) -> ResolvedRecipe {
    let brew = resolve_brew(doc, cup);
    let ratio_mode = brew.as_ref().is_some_and(|b| b.ratio.is_some());
    let factor = brew.as_ref().map_or(1.0, |b| b.factor);
    let scales = cup.scales.as_deref();
    let on_dose = recipe_weighs_on(doc) == DeviceRole::DoseScale;
    let mut last_shot_out: Option<Option<f32>> = None;
    let mut steps = Vec::with_capacity(doc.steps.len());
    for step in &doc.steps {
        let mut target = None;
        let mut water_g = None;
        let mut shot_out_g = None;
        let mut duration_s = None;
        match &step.kind {
            StepKind::Shot(s) => {
                // A hand brew's dose is the brew's alone: a shot beside it
                // runs its own, or its profile's.
                let cup_dose = finite_pos(cup.dose_g).filter(|_| doc.brew.is_none());
                let dose = finite_pos(s.dose_g).or(cup_dose);
                shot_out_g = match (
                    cup.shot_targets.get(&step.id),
                    s.yield_target.as_ref().map(|y| y.target),
                ) {
                    (Some(g), _) => finite_pos(Some(*g)),
                    (None, Some(YieldTarget::Grams(g))) => finite_pos(Some(g)),
                    (None, Some(YieldTarget::Ratio(r))) => {
                        dose.map(|d| d * r).filter(|g| g.is_finite())
                    }
                    (None, None) => None,
                };
                last_shot_out = Some(finite_pos(cup.poured.get(&step.id).copied()).or(shot_out_g));
            }
            StepKind::Water(w) => {
                water_g = match w.amount.amount {
                    WaterAmountKind::Grams(g) => Some(g),
                    WaterAmountKind::VolumeMl(_) => None,
                    WaterAmountKind::TimesShot(x) => last_shot_out
                        .flatten()
                        .map(|out| (out * x).round())
                        .filter(|g| g.is_finite()),
                };
            }
            StepKind::Manual(m) => {
                duration_s = m.duration_s;
                target = m.target.as_ref().filter(|t| t.target.is_valid()).map(|t| {
                    let t = t.target;
                    let water_total = matches!(m.kind, ManualKind::Bloom | ManualKind::Pour)
                        && t.mode == TargetMode::Total;
                    let scaled = ratio_mode && water_total;
                    let g = if scaled { (t.g * factor).round() } else { t.g };
                    ResolvedTarget {
                        mode: t.mode,
                        g,
                        stored_g: t.g,
                        scaled,
                        on: if on_dose { DeviceRole::DoseScale } else { t.on },
                        weighed_on: if on_dose {
                            Some(DeviceRole::DoseScale)
                        } else {
                            weighed_on(t.on, scales)
                        },
                    }
                });
            }
            StepKind::Steam(_) | StepKind::Unknown(_) => {}
        }
        let rule = target.map(|t| WeightRule {
            mode: t.mode,
            g: t.g,
            on: t.on,
        });
        steps.push(ResolvedStep {
            id: step.id.clone(),
            kind: step.kind.name(),
            group: step.group(),
            target,
            water_g,
            shot_out_g,
            duration_s,
            end: end_with(step, rule),
        });
    }
    ResolvedRecipe { brew, steps }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StepEndInput {
    step: serde_json::Value,
}

/// [`step_end`] over JSON, for the conformance vectors: `{ step }` in (one
/// stored step), a [`StepEnd`] out. The shells read it through views.
///
/// # Errors
/// On malformed input.
pub fn step_end_json(input_json: &str) -> Result<String, String> {
    let input: StepEndInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    let step = RecipeStep::from_value(input.step, "s_00000000");
    serde_json::to_string(&step_end(&step)).map_err(|e| e.to_string())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ResolveInput {
    doc: serde_json::Value,
    #[serde(default)]
    cup: ResolveCup,
}

/// [`resolve_steps`] over JSON, for the conformance vectors: `{ doc, cup }`
/// in, a [`ResolvedRecipe`] out. The shells read it through views.
///
/// # Errors
/// On malformed input, or a recipe that needs a newer Crema.
pub fn resolve_steps_json(input_json: &str) -> Result<String, String> {
    let input: ResolveInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    let doc = RecipeDoc::from_value(input.doc).map_err(|e| e.to_string())?;
    serde_json::to_string(&resolve_steps(&doc, &input.cup)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn hand(kind: &str, target: Option<f32>, duration: Option<u32>, advance: &str) -> RecipeStep {
        let target = target.map(|g| json!({"mode": "total", "g": g, "on": "cupScale"}));
        RecipeStep::from_value(
            json!({"id": "s_1", "kind": kind, "target": target, "durationS": duration, "advance": advance}),
            "s_x",
        )
    }

    /// The cup's dose is the hand brew's, wherever the brew stands: a Shot
    /// step beside it runs its own dose, else what its profile gives.
    #[test]
    fn a_hand_brews_dose_is_never_a_shots() {
        let shot = |dose: Option<f32>| {
            json!({"id": "s_shot0001", "kind": "shot", "doseG": dose,
                   "profile": {"type": "profile", "id": "profile:a", "name": "a"},
                   "yieldTarget": {"mode": "ratio", "value": 2}})
        };
        let water = json!({"id": "s_water001", "kind": "water",
                           "amount": {"mode": "timesShot", "value": 2}});
        let pour = json!({"id": "s_pour0001", "kind": "pour", "advance": "manual",
                          "target": {"mode": "total", "g": 400, "on": "cupScale"}});
        let brew = json!({"method": "pourover", "doseG": 25,
                          "water": {"mode": "ratio", "value": 16}});
        let resolve = |brew: Option<&serde_json::Value>, steps, known: Option<f32>| {
            let mut doc = json!({"v": 1, "id": "recipe:t", "name": "Test",
                                 "createdAt": 1, "updatedAt": 1, "steps": steps});
            if let Some(b) = brew {
                doc["brew"] = b.clone();
            }
            let cup = ResolveCup {
                dose_g: Some(28.0),
                dose_from: CupDoseFrom::Scale,
                shot_targets: known
                    .map(|g| ("s_shot0001".to_owned(), g))
                    .into_iter()
                    .collect(),
                ..ResolveCup::default()
            };
            let r = resolve_steps(&RecipeDoc::from_value(doc).unwrap(), &cup);
            let at = |id: &str| r.steps.iter().find(|s| s.id == id).unwrap().clone();
            (at("s_shot0001").shot_out_g, at("s_water001").water_g)
        };
        for steps in [
            json!([pour, shot(None), water]),
            json!([shot(None), water, pour]),
        ] {
            assert_eq!(resolve(Some(&brew), steps.clone(), None), (None, None));
            let known = (Some(36.0), Some(72.0));
            assert_eq!(resolve(Some(&brew), steps, Some(36.0)), known);
        }
        let own = json!([pour, shot(Some(17.0)), water]);
        assert_eq!(
            resolve(Some(&brew), own, Some(36.0)),
            (Some(36.0), Some(72.0)),
            "what the DE1 is told, not the step's own numbers"
        );
        let own = json!([pour, shot(Some(17.0)), water]);
        assert_eq!(resolve(Some(&brew), own, None), (Some(34.0), Some(68.0)));
        let own = json!([pour, shot(Some(17.0)), water]);
        assert_eq!(resolve(Some(&brew), own, Some(0.0)), (None, None));
        // With no hand brew the cup's dose is the shot's.
        let alone = json!([shot(None), water]);
        assert_eq!(resolve(None, alone, None), (Some(56.0), Some(112.0)));
    }

    #[test]
    fn hand_steps_end_as_the_guided_brew_engine_ends_them() {
        let pour = step_end(&hand("pour", Some(250.0), None, "auto"));
        assert!(matches!(pour.rule, EndRule::Weight { weight } if weight.g == 250.0));
        assert!(!pour.holds_for_tap);
        let bloom = step_end(&hand("bloom", Some(45.0), Some(40), "auto"));
        assert_eq!(bloom.rule, EndRule::Timer { s: 40 });
        assert_eq!(bloom.stop_pouring.map(|w| w.g), Some(45.0));
        let wait = step_end(&hand("wait", None, Some(30), "manual"));
        assert_eq!(wait.rule, EndRule::Timer { s: 30 });
        assert!(wait.holds_for_tap);
        let open = step_end(&hand("drawdown", None, Some(60), "manual"));
        assert_eq!(open.rule, EndRule::Tap);
        assert_eq!(open.expected_s, Some(60));
        let auto = step_end(&hand("drawdown", None, Some(60), "auto"));
        assert_eq!(auto.rule, EndRule::Timer { s: 60 });
        let neither = step_end(&hand("stir", None, None, "auto"));
        assert_eq!(neither.rule, EndRule::Tap);
        assert!(neither.holds_for_tap);
    }

    #[test]
    fn unknown_steps_tap_when_hand_and_skip_otherwise() {
        let hand =
            RecipeStep::from_value(json!({"id": "s_1", "group": "hand", "kind": "shake"}), "x");
        assert_eq!(step_end(&hand).rule, EndRule::Tap);
        let machine = RecipeStep::from_value(
            json!({"id": "s_2", "group": "machine", "kind": "flush"}),
            "x",
        );
        assert_eq!(step_end(&machine).rule, EndRule::Skipped);
    }
}
