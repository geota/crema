//! "Update … from this" (recipes-unified §4.6, Core A.14): what one run did
//! differently from its recipe, as rows to tick, and the recipe with the
//! ticked ones written in.
//!
//! The run record says what its recipe asked (the frozen copy) and what each
//! step reached. A shot's own numbers are on its history row, so the caller
//! passes the run's shot rows too.
//!
//! # What is ticked
//!
//! A row starts ticked only when the record proves the person asked for that
//! value for this cup:
//! - **a shot's yield:** the row stores the target the cup ran with, in the
//!   mode it was set. Where that isn't the target the recipe asked for, the
//!   person set it;
//! - **a hand brew's dose:** the record says `typed`;
//! - **a Steam step's milk or time:** the record keeps the grams the cup asked
//!   for, and says `typed` for seconds. Milk weighed instead is measured.
//!
//! Everything else starts unticked. Most of it is measured: what was poured,
//! weighed or timed. Two can't be told apart from a measurement or the
//! machine's rounding: a shot's `typed` dose (an edit in History writes the
//! same), and its pre-infusion (a profile may not hold the time asked). Where
//! the recipe's own value has changed since the run, the row is unticked too:
//! the later edit stands until the person says otherwise.
//!
//! A one-off brew temperature has no row: the shot stores degrees, the recipe
//! an offset from a profile whose temperature then isn't recorded.
//!
//! Nothing here sends or stores anything, and a run keeps its own frozen
//! copy, so one that is armed doesn't change.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use typeshare::typeshare;

use crate::container::{Target, TargetMode};
use crate::cup_lines::{num, weight};
use crate::recipe::{
    HandWaterTarget, ManualKind, ManualStep, RecipeDoc, RecipeEntry, RecipeStep, ShotStep,
    SteamStep, StepKind, WaterAmountKind, WaterStep,
};
use crate::recipe_edit::{BrewChange, RecipeEditOp, RecipeEditResult, StepField, recipe_edits};
use crate::recipe_rules::{CupDoseFrom, ResolveCup, resolve_steps, step_end};
use crate::recipe_validate::RecipeFacts;
use crate::recipe_view::{ViewUnits, WaterMode, mmss, step_views};
use crate::run_record::{PartDetail, PartStatus, RunPart, RunRecord};
use crate::steam_input::SteamTimeSource;
use crate::yield_target::YieldTarget;

/// One difference, as the sheet draws it.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipeUpdateRow {
    /// The step it is on; `None` for the hand brew's dose.
    pub step_id: Option<String>,
    /// "Yield"; "Pour · step 3" when another row has the same name.
    pub label: String,
    /// What the recipe says now.
    pub from: String,
    /// What this cup would write.
    pub to: String,
    /// Where the new value comes from.
    pub note: String,
    pub default_ticked: bool,
    /// The edit that writes it.
    pub change: RecipeEditOp,
}

/// What [`recipe_update_diff`] returns.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipeUpdateDiff {
    /// The differences in the recipe's order; empty when there is none.
    pub rows: Vec<RecipeUpdateRow>,
    /// The line under the rows; `None` when there are none.
    pub note: Option<String>,
}

const NOTE_TICKED: &str = "Grind isn\u{2019}t on a recipe: it stays on the bag. Nothing is written until you tap Update recipe.";
const NOTE_NONE_TICKED: &str = "Nothing was changed on purpose this cup, so nothing is ticked.";

/// Where a person's own value comes from.
const SET_BY_HAND: &str = "you set it for this cup";
/// What an unset value shows.
const PROFILES: &str = "the profile\u{2019}s";
const MACHINES: &str = "the machine\u{2019}s";

/// A weight or time of a recipe: finite and above zero.
pub(crate) fn usable(v: Option<f32>) -> Option<f32> {
    v.filter(|x| x.is_finite() && *x > 0.0)
}

fn tenth(v: f32) -> f32 {
    (v * 10.0).round() / 10.0
}

/// Whole seconds, or `None` past any recipe's.
pub(crate) fn seconds(v: Option<f32>) -> Option<u32> {
    let s = usable(v)?.round();
    // In range and whole, checked here.
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    (1.0..=86_400.0).contains(&s).then_some(s as u32)
}

fn same(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.05
}

pub(crate) fn same_yield(a: YieldTarget, b: YieldTarget) -> bool {
    match (a, b) {
        (YieldTarget::Grams(a), YieldTarget::Grams(b))
        | (YieldTarget::Ratio(a), YieldTarget::Ratio(b)) => same(a, b),
        _ => false,
    }
}

/// Whether `cup` is only the grams of the recipe's ratio: a row from a build
/// that doesn't keep the mode. The grams were set from the cup's dose or the
/// recipe's; with neither known it can't be told, and isn't called a change.
pub(crate) fn is_ratio_in_grams(
    recipe: YieldTarget,
    cup: YieldTarget,
    doses: [Option<f32>; 2],
) -> bool {
    let (YieldTarget::Ratio(r), YieldTarget::Grams(g)) = (recipe, cup) else {
        return false;
    };
    let known = || doses.into_iter().filter_map(usable);
    known().next().is_none() || known().any(|d| (r * d - g).abs() < 0.5)
}

/// A linked shot row's numbers, read leniently: a row may be from any build.
pub(crate) struct ShotNumbers {
    /// Grams in, and `scale`, `typed` or `profile`.
    pub(crate) dose: Option<f32>,
    pub(crate) dose_source: Option<String>,
    /// What the cup asked for, in the mode it was set.
    pub(crate) asked: Option<YieldTarget>,
    /// Weighed in the cup; never the flow's estimate.
    pub(crate) poured: Option<f32>,
    preinf_s: Option<f32>,
}

impl ShotNumbers {
    pub(crate) fn read(row: &Value) -> Self {
        // Recipe quantities are f32; past its range isn't finite.
        #[expect(clippy::cast_possible_truncation)]
        let n = |v: &Value| usable(v.as_f64().map(|x| x as f32));
        let meta = &row["metadata"];
        let ratio = meta["yieldMode"].as_str() == Some("ratio");
        Self {
            dose: n(&meta["dose"]),
            dose_source: meta["doseSource"].as_str().map(str::to_owned),
            asked: if ratio {
                n(&meta["targetRatio"]).map(YieldTarget::Ratio)
            } else {
                n(&row["yieldTarget"]).map(YieldTarget::Grams)
            },
            poured: n(&meta["yieldOut"]),
            preinf_s: n(&row["preinfuseTarget"]),
        }
    }
}

/// A Steam part's numbers.
struct SteamNumbers {
    /// The grams the cup asked for.
    target_g: Option<f32>,
    weighed_g: Option<f32>,
    /// The seconds the person set for it, when it steamed for them.
    typed_s: Option<f32>,
    ran_s: Option<f32>,
}

struct Rows<'a> {
    units: &'a ViewUnits,
    rows: Vec<RecipeUpdateRow>,
}

/// One step of the recipe now, with its name.
struct At<'a> {
    step: &'a RecipeStep,
    label: &'a str,
}

impl Rows<'_> {
    fn w(&self, g: f32) -> String {
        weight(g, &self.units.weight)
    }

    fn yield_text(&self, y: YieldTarget) -> String {
        match y {
            YieldTarget::Grams(g) => self.w(g),
            YieldTarget::Ratio(r) => format!("1:{}", num(r, 1)),
        }
    }

    /// A row for a step's field, unless it reads the same in these units.
    fn add(
        &mut self,
        at: &At,
        label: &str,
        (from, to): (String, String),
        note: String,
        ticked: bool,
        field: StepField,
    ) {
        if from != to {
            self.rows.push(RecipeUpdateRow {
                step_id: Some(at.step.id.clone()),
                label: label.to_owned(),
                from,
                to,
                note,
                default_ticked: ticked,
                change: RecipeEditOp::SetStepField {
                    id: at.step.id.clone(),
                    field,
                },
            });
        }
    }

    fn shot(&mut self, at: &At, now: &ShotStep, asked: &ShotStep, shot: &ShotNumbers) {
        if let Some(dose) = shot.dose.map(tenth)
            && let Some(note) = match shot.dose_source.as_deref() {
                Some("scale") => Some("weighed"),
                Some("typed") => Some("typed"),
                _ => None,
            }
            && !now.dose_g.is_some_and(|d| same(d, dose))
        {
            let from = now
                .dose_g
                .map_or_else(|| PROFILES.to_owned(), |d| self.w(d));
            let to = self.w(dose);
            let field = StepField::ShotDoseG { g: Some(dose) };
            self.add(at, "Dose", (from, to), note.to_owned(), false, field);
        }
        self.shot_yield(at, now, asked, shot);
        if let (Some(now_s), Some(ran)) = (now.preinf_s, seconds(shot.preinf_s))
            && seconds(Some(now_s)) != Some(ran)
        {
            let text = (format!("{} s", num(now_s, 1)), format!("{ran} s"));
            #[expect(clippy::cast_precision_loss)] // at most a day
            let field = StepField::PreinfS {
                s: Some(ran as f32),
            };
            let note = "as the shot ran".to_owned();
            self.add(at, "Pre-infusion", text, note, false, field);
        }
    }

    fn shot_yield(&mut self, at: &At, now: &ShotStep, asked: &ShotStep, shot: &ShotNumbers) {
        let now_y = now.yield_target.as_ref().map(|y| y.target);
        let recipe_y = asked.yield_target.as_ref().map(|y| y.target);
        // The recipe asked for one target and the cup ran with another.
        if let (Some(r), Some(cup)) = (recipe_y, shot.asked)
            && !same_yield(r, cup)
            && !is_ratio_in_grams(r, cup, [shot.dose, asked.dose_g])
        {
            if now_y.is_some_and(|n| same_yield(n, cup)) {
                return;
            }
            let from = now_y.map_or_else(|| PROFILES.to_owned(), |n| self.yield_text(n));
            let to = self.yield_text(cup);
            let field = StepField::ShotYield {
                yield_target: Some(cup),
            };
            let ticked = now_y.is_some_and(|n| same_yield(n, r));
            self.add(
                at,
                "Yield",
                (from, to),
                SET_BY_HAND.to_owned(),
                ticked,
                field,
            );
            return;
        }
        // As poured, in the mode the recipe holds its yield in.
        let Some(poured) = shot.poured else { return };
        let Some(base) = now_y.or(shot.asked) else {
            return;
        };
        let to = match base {
            YieldTarget::Grams(_) => YieldTarget::Grams(tenth(poured)),
            YieldTarget::Ratio(_) => match shot.dose {
                Some(d) => YieldTarget::Ratio(tenth(poured / d)),
                None => return,
            },
        };
        let (YieldTarget::Grams(v) | YieldTarget::Ratio(v)) = to;
        if same_yield(base, to) || usable(Some(v)).is_none() {
            return;
        }
        let note = shot.asked.map_or_else(
            || "as poured".to_owned(),
            |a| format!("as poured; the target was {}", self.yield_text(a)),
        );
        let from = now_y.map_or_else(|| PROFILES.to_owned(), |n| self.yield_text(n));
        let text = (from, self.yield_text(to));
        let field = StepField::ShotYield {
            yield_target: Some(to),
        };
        self.add(at, "Yield", text, note, false, field);
    }

    /// Whole grams of milk for a step by milk, whole seconds for a timed one:
    /// what the person set for this cup, else what was measured.
    fn steam(&mut self, at: &At, now: &SteamStep, asked: &SteamStep, cup: &SteamNumbers) {
        let secs =
            |s: Option<f32>| s.map_or_else(|| MACHINES.to_owned(), |s| format!("{} s", num(s, 0)));
        if let Some(g) = now.milk_g {
            let (milk, note, ticked) = match (asked.milk_g, usable(cup.target_g)) {
                // The recipe asked for some grams and the cup for others.
                (Some(r), Some(set)) if !same(r, set) => (Some(set), SET_BY_HAND, same(g, r)),
                _ => (usable(cup.weighed_g.map(f32::round)), "weighed", false),
            };
            if let Some(milk) = milk {
                let text = (self.w(g), self.w(milk));
                let field = StepField::MilkG { g: Some(milk) };
                self.add(at, "Milk", text, note.to_owned(), ticked, field);
            }
            return;
        }
        let (to, note, ticked) = match (asked.milk_g, usable(cup.typed_s)) {
            (None, Some(set)) if asked.steam_s.is_none_or(|r| !same(r, set)) => {
                let unchanged = match (now.steam_s, asked.steam_s) {
                    (Some(n), Some(r)) => same(n, r),
                    (n, r) => n.is_none() && r.is_none(),
                };
                (Some(set), SET_BY_HAND, unchanged)
            }
            #[expect(clippy::cast_precision_loss)] // at most a day
            _ => (
                now.steam_s.and(seconds(cup.ran_s)).map(|s| s as f32),
                "as it ran",
                false,
            ),
        };
        if let Some(to) = to {
            let text = (secs(now.steam_s), secs(Some(to)));
            let field = StepField::SteamS { s: Some(to) };
            self.add(at, "Steam time", text, note.to_owned(), ticked, field);
        }
    }

    fn water(
        &mut self,
        at: &At,
        now: &WaterStep,
        asked: &WaterStep,
        asked_g: Option<f32>,
        measured_g: Option<f32>,
    ) {
        let Some(poured) = usable(measured_g) else {
            return;
        };
        let (text, mode, value) = match (now.amount.amount, asked.amount.amount) {
            (WaterAmountKind::Grams(g), _) => {
                let to = poured.round();
                ((self.w(g), self.w(to)), WaterMode::Grams, to)
            }
            // What was poured over the same shot.
            (WaterAmountKind::TimesShot(now_x), WaterAmountKind::TimesShot(x)) => {
                let Some(asked_g) = usable(asked_g) else {
                    return;
                };
                let to = tenth(x * poured / asked_g);
                let t = |x: f32| format!("\u{d7} {} the shot", num(x, 1));
                ((t(now_x), t(to)), WaterMode::TimesShot, to)
            }
            _ => return,
        };
        if usable(Some(value)).is_none() {
            return;
        }
        let field = StepField::WaterAmount { mode, value };
        self.add(at, "Water", text, "as poured".to_owned(), false, field);
    }

    /// `dose` says how the cup's Bloom and Pour totals relate to the recipe's.
    fn manual(
        &mut self,
        at: &At,
        now: &ManualStep,
        dose: Follows,
        reached_g: Option<f32>,
        took_s: Option<f32>,
    ) {
        let target = now.target.as_ref().map(|t| t.target);
        if let (Some(t), Some(reached)) = (target, usable(reached_g)) {
            // Back to the recipe's own dose, as the target is stored.
            let factor = if follows_dose(now, t) {
                match dose {
                    Follows::Not => Some(1.0),
                    Follows::By(f) => Some(f),
                    Follows::Unknown => None,
                }
            } else {
                Some(1.0)
            };
            if let Some(f) = factor
                && let Some(g) = usable(Some((reached / f).round()))
            {
                let by = num(f, 2);
                let note = if by == "1" {
                    "weighed".to_owned()
                } else {
                    format!("reached {} \u{f7} {by}", self.w(reached.round()))
                };
                let text = (self.w(t.g), self.w(g));
                let field = StepField::Target {
                    target: Some(Target { g, ..t }),
                };
                self.add(at, at.label, text, note, false, field);
            }
        }
        if let (Some(s), Some(took)) = (now.duration_s.filter(|s| *s > 0), seconds(took_s)) {
            let label = if target.is_some() {
                format!("{} time", at.label)
            } else {
                at.label.to_owned()
            };
            let field = StepField::DurationS { s: Some(took) };
            // An open-ended step's time is a guide, as its card says.
            let about = if step_end(at.step).expected_s.is_some() {
                "about "
            } else {
                ""
            };
            let text = (
                format!("{about}{}", mmss(s)),
                format!("{about}{}", mmss(took)),
            );
            self.add(at, &label, text, "as it ran".to_owned(), false, field);
        }
    }
}

/// How this cup's Bloom and Pour totals relate to the recipe's.
#[derive(Clone, Copy)]
enum Follows {
    /// Grams mode: as stored.
    Not,
    /// Ratio mode: this cup's dose ÷ the recipe's dose now.
    By(f32),
    /// Ratio mode, and the run doesn't say what dose it used.
    Unknown,
}

fn follows_dose(m: &ManualStep, t: Target) -> bool {
    matches!(m.kind, ManualKind::Bloom | ManualKind::Pour) && t.mode == TargetMode::Total
}

/// Whether the hand brew's water is a ratio, so its totals follow the dose.
fn by_ratio(doc: &RecipeDoc) -> bool {
    doc.brew
        .as_ref()
        .is_some_and(|b| matches!(b.water.target, HandWaterTarget::Mass(YieldTarget::Ratio(_))))
}

/// What `run` did differently from `doc`, the recipe as it is now. `shots`
/// are the history rows of the run's shots, by id; one that is missing only
/// leaves its step's rows out.
///
/// # Errors
/// The run is another recipe's, or its frozen copy needs a newer Crema.
pub fn recipe_update_diff(
    doc: &RecipeDoc,
    run: &RunRecord,
    shots: &[Value],
    units: &ViewUnits,
) -> Result<RecipeUpdateDiff, String> {
    if run.recipe_id != doc.id {
        return Err("That run is of another recipe".into());
    }
    let RecipeEntry::Doc(frozen) = &run.recipe else {
        return Err("This recipe needs a newer Crema".into());
    };
    let shots: HashMap<&str, &Value> = shots
        .iter()
        .filter_map(|s| Some((s["id"].as_str()?, s)))
        .collect();
    let mut out = Rows {
        units,
        rows: Vec::new(),
    };

    let mut follows = if by_ratio(doc) {
        Follows::Unknown
    } else {
        Follows::Not
    };
    if let (Some(now), Some(asked), Some(cup)) = (&doc.brew, &frozen.brew, &run.resolved_brew)
        && let Some(dose) = usable(Some(cup.dose_g))
    {
        if by_ratio(doc)
            && let Some(d) = usable(Some(now.dose_g))
        {
            follows = Follows::By(dose / d);
        }
        let to = tenth(dose);
        let by = match cup.dose_from {
            CupDoseFrom::Recipe => None,
            CupDoseFrom::Scale => Some("weighed"),
            CupDoseFrom::Typed => Some(SET_BY_HAND),
        };
        if let Some(by) = by
            && out.w(now.dose_g) != out.w(to)
        {
            out.rows.push(RecipeUpdateRow {
                step_id: None,
                label: "Coffee".to_owned(),
                from: out.w(now.dose_g),
                to: out.w(to),
                note: if by_ratio(doc) {
                    format!("{by}; the pours already follow it in ratio mode")
                } else {
                    by.to_owned()
                },
                default_ticked: cup.dose_from == CupDoseFrom::Typed
                    && same(now.dose_g, asked.dose_g),
                change: RecipeEditOp::SetBrew {
                    change: BrewChange::DoseG { g: to },
                },
            });
        }
    }

    let views = step_views(doc, &resolve_steps(doc, &ResolveCup::default()), &[], units);
    for (step, view) in doc.steps.iter().zip(&views) {
        let part = run.parts.iter().find_map(|p| match p {
            RunPart::Known(p)
                if p.step_id == step.id
                    && matches!(p.status, PartStatus::Done | PartStatus::Redone) =>
            {
                Some(p)
            }
            _ => None,
        });
        let asked = frozen.steps.iter().find(|s| s.id == step.id);
        let (Some(part), Some(asked)) = (part, asked) else {
            continue;
        };
        let at = At {
            step,
            label: &view.label,
        };
        match (&step.kind, &asked.kind, &part.detail) {
            (
                StepKind::Shot(now),
                StepKind::Shot(asked),
                PartDetail::Shot {
                    shot_id: Some(id),
                    // It ran on another profile: not this step's numbers.
                    previous_profile: false,
                },
            ) => {
                if let Some(row) = shots.get(id.as_str()) {
                    out.shot(&at, now, asked, &ShotNumbers::read(row));
                }
            }
            (
                StepKind::Steam(now),
                StepKind::Steam(asked),
                PartDetail::Steam {
                    target_g,
                    weighed_g,
                    set_s,
                    ran_s,
                    time_source,
                    ..
                },
            ) => {
                let typed = time_source.as_deref() == Some(SteamTimeSource::TYPED);
                let cup = SteamNumbers {
                    target_g: *target_g,
                    weighed_g: *weighed_g,
                    typed_s: set_s.filter(|_| typed),
                    ran_s: *ran_s,
                };
                out.steam(&at, now, asked, &cup);
            }
            (
                StepKind::Water(now),
                StepKind::Water(asked),
                PartDetail::Water {
                    asked_g,
                    measured_g,
                    ..
                },
            ) => out.water(&at, now, asked, *asked_g, *measured_g),
            (
                StepKind::Manual(now),
                StepKind::Manual(_),
                PartDetail::Manual {
                    reached_g, took_s, ..
                },
            ) => out.manual(&at, now, follows, *reached_g, *took_s),
            _ => {}
        }
    }
    let mut rows = out.rows;
    name_twins(&mut rows, doc);
    let note = if rows.is_empty() {
        None
    } else if rows.iter().any(|r| r.default_ticked) {
        Some(NOTE_TICKED.to_owned())
    } else {
        Some(NOTE_NONE_TICKED.to_owned())
    };
    Ok(RecipeUpdateDiff { rows, note })
}

/// Rows with the same name say which step they are on.
fn name_twins(rows: &mut [RecipeUpdateRow], doc: &RecipeDoc) {
    let mut count: HashMap<String, usize> = HashMap::new();
    for r in rows.iter() {
        *count.entry(r.label.clone()).or_default() += 1;
    }
    for r in rows {
        if count[&r.label] > 1
            && let Some(i) = doc
                .steps
                .iter()
                .position(|s| Some(&s.id) == r.step_id.as_ref())
        {
            r.label = format!("{} \u{b7} step {}", r.label, i + 1);
        }
    }
}

/// `doc` with the `ticked` rows of `diff` (one tick per row) written in, as
/// one edit with one undo. As for any edit, Save is the caller's. A step that
/// has gone since refuses the whole edit.
///
/// With the dose ticked on a recipe whose water is a ratio, its Bloom and
/// Pour totals move with the dose, so the recipe makes the cup this run made.
///
/// # Errors
/// `ticked` doesn't match the rows.
pub fn apply_recipe_update(
    doc: RecipeDoc,
    diff: &RecipeUpdateDiff,
    ticked: &[bool],
    facts: &RecipeFacts,
    units: &ViewUnits,
) -> Result<RecipeEditResult, String> {
    if ticked.len() != diff.rows.len() {
        return Err("One tick per row".into());
    }
    let mut ops: Vec<RecipeEditOp> = diff
        .rows
        .iter()
        .zip(ticked)
        .filter(|(_, t)| **t)
        .map(|(r, _)| r.change.clone())
        .collect();
    let dose = ops.iter().find_map(|op| match op {
        RecipeEditOp::SetBrew {
            change: BrewChange::DoseG { g },
        } => Some(*g),
        _ => None,
    });
    if let Some(dose) = dose
        && by_ratio(&doc)
    {
        // The other ticks first: a total ticked too is at the old dose.
        let others = ops
            .iter()
            .filter(|op| !matches!(op, RecipeEditOp::SetBrew { .. }))
            .cloned()
            .collect();
        let edited = recipe_edits(doc.clone(), others, facts, units).doc;
        let cup = ResolveCup {
            dose_g: Some(dose),
            ..ResolveCup::default()
        };
        for (step, r) in edited.steps.iter().zip(resolve_steps(&edited, &cup).steps) {
            if let StepKind::Manual(m) = &step.kind
                && let Some(stored) = &m.target
                && let Some(t) = r.target.filter(|t| t.scaled)
            {
                ops.push(RecipeEditOp::SetStepField {
                    id: r.id,
                    field: StepField::Target {
                        target: Some(Target {
                            g: t.g,
                            ..stored.target
                        }),
                    },
                });
            }
        }
    }
    Ok(recipe_edits(doc, ops, facts, units))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DiffInput {
    doc: Value,
    run: RunRecord,
    #[serde(default)]
    shots: Vec<Value>,
    #[serde(default)]
    units: ViewUnits,
}

/// [`recipe_update_diff`] over JSON: `{ doc, run, shots?, units? }` in, a
/// [`RecipeUpdateDiff`] out.
///
/// # Errors
/// Malformed input, or what [`recipe_update_diff`] refuses.
pub fn recipe_update_diff_json(input_json: &str) -> Result<String, String> {
    let i: DiffInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    let doc = RecipeDoc::from_value(i.doc).map_err(|e| e.to_string())?;
    serde_json::to_string(&recipe_update_diff(&doc, &i.run, &i.shots, &i.units)?)
        .map_err(|e| e.to_string())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ApplyInput {
    doc: Value,
    diff: RecipeUpdateDiff,
    ticked: Vec<bool>,
    #[serde(default)]
    facts: RecipeFacts,
    #[serde(default)]
    units: ViewUnits,
}

/// [`apply_recipe_update`] over JSON: `{ doc, diff, ticked, facts?, units? }`
/// in, a [`RecipeEditResult`] out, as `recipe_edit` returns.
///
/// # Errors
/// Malformed input, or ticks that don't match the rows.
pub fn apply_recipe_update_json(input_json: &str) -> Result<String, String> {
    let i: ApplyInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    let doc = RecipeDoc::from_value(i.doc).map_err(|e| e.to_string())?;
    serde_json::to_string(&apply_recipe_update(
        doc, &i.diff, &i.ticked, &i.facts, &i.units,
    )?)
    .map_err(|e| e.to_string())
}
