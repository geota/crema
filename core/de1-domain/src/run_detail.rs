//! The Recipe section of a history row (recipes-unified §4.6): each step of
//! its run asked against measured, how the run ended, and what Make again
//! can arm.
//!
//! Read-only, for both shells. The record keeps the recipe as it ran, so what
//! a step asked reads the same after the recipe is edited or deleted. A
//! number that wasn't recorded isn't shown, and a step, shot row or recipe
//! this build can't read leaves out only its own words.
//!
//! A guided brew from before recipes has no run (§4.5): its section is its
//! name and its stage marks.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use typeshare::typeshare;

use crate::container::{Target, TargetMode};
use crate::cup_lines::{num, temp, weight};
use crate::recipe::{
    ManualKind, ManualStep, ProfileChoice, RecipeDoc, RecipeEntry, RecipeStep, ShotStep, SteamStep,
    StepKind, StepKindName, step_kind_info,
};
use crate::recipe_rules::{ResolveCup, ResolvedRecipe, ResolvedStep, resolve_steps, step_end};
use crate::recipe_run::end_reason;
use crate::recipe_update::{ShotNumbers, is_ratio_in_grams, same_yield, seconds, usable};
use crate::recipe_view::{StepView, ViewUnits, mmss, step_views};
use crate::run_history::{LegacyRunView, detach_run_shot, legacy_run_view};
use crate::run_record::{
    PartDetail, PartRecord, PartStatus, RunPart, RunRecord, RunStatus, WaterSource,
};
use crate::steam_input::SteamTimeSource;
use crate::yield_target::YieldTarget;

/// Some words of a line. The shells join them as they are.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunDetailText {
    pub text: String,
    /// What was asked, or what is missing: drawn quieter.
    pub quiet: bool,
}

/// One step of the run.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunDetailPart {
    /// Its place in the run, from 1.
    pub number: u32,
    /// The step's kind, for its tile; `None` = made on a newer Crema.
    pub kind: Option<StepKindName>,
    pub title: String,
    /// What it did, against what was asked.
    pub value: Vec<RunDetailText>,
    /// The second line: where a number came from, or why there is none.
    pub note: Option<String>,
    /// The history row its shot wrote, when that row was given.
    pub shot_id: Option<String>,
    /// Its shot can be taken out of the run ("Not part of a recipe"), and
    /// what to say then: "Removed from Flat white \u{b7} the steam stays in
    /// the run". `None` = it can't be.
    pub take_out: Option<String>,
}

/// The Recipe section of one history row.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunDetailView {
    /// The recipe's name when it ran.
    pub name: String,
    /// "Complete", "Partial"; `None` when the run doesn't say.
    pub status: Option<String>,
    /// Drawn as a warning.
    pub partial: bool,
    /// What follows the status: "3 min 10 s", "ended early".
    pub facts: Vec<String>,
    pub parts: Vec<RunDetailPart>,
    /// The recipe Make again arms; `None` hides it.
    pub make_again: Option<String>,
    /// The recipe was deleted: the section says so and offers Save as recipe
    /// from the run's copy.
    pub deleted: bool,
    /// When it was deleted, Unix ms, if the library still says.
    #[typeshare(serialized_as = "Option<I64>")]
    pub deleted_at: Option<i64>,
    /// The recipe as it was made ("Shot 18 → 36 g, then Steam 60 g milk"),
    /// with [`Self::deleted`].
    pub made_as: Option<String>,
}

/// A recipe of the library, as far as Make again needs it.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunDetailRecipe {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    #[typeshare(serialized_as = "Option<I64>")]
    pub deleted_at: Option<i64>,
    /// It needs a newer Crema: there, but it can't be made here.
    #[serde(default)]
    pub unreadable: bool,
}

fn said(text: impl Into<String>) -> RunDetailText {
    RunDetailText {
        text: text.into(),
        quiet: false,
    }
}

fn quiet(text: impl Into<String>) -> RunDetailText {
    RunDetailText {
        text: text.into(),
        quiet: true,
    }
}

/// "(asked 130 g)".
fn asked(what: &str) -> RunDetailText {
    quiet(format!("(asked {what})"))
}

/// [`asked`], and what the person set for this cup when that is another:
/// "(asked 130 g · this cup 150 g)".
fn asked_or_cup(recipe: String, cup: Option<String>) -> RunDetailText {
    match cup.filter(|c| *c != recipe) {
        Some(cup) => quiet(format!("(asked {recipe} \u{b7} this cup {cup})")),
        None => asked(&recipe),
    }
}

/// The pieces of one fact, spaced, and the facts separated by dots.
fn joined(facts: Vec<Vec<RunDetailText>>) -> Vec<RunDetailText> {
    let mut out: Vec<RunDetailText> = Vec::new();
    for fact in facts.into_iter().filter(|f| !f.is_empty()) {
        for (i, piece) in fact.into_iter().enumerate() {
            if !out.is_empty() {
                out.push(said(if i == 0 { " \u{b7} " } else { " " }));
            }
            out.push(piece);
        }
    }
    out
}

/// [`joined`], saying "Done" first when nothing was measured.
fn measured(mut facts: Vec<Vec<RunDetailText>>) -> Vec<RunDetailText> {
    if facts.iter().flatten().all(|t| t.quiet) {
        let first = facts.iter().position(|f| !f.is_empty()).unwrap_or(0);
        facts[first].insert(0, said("Done"));
    }
    joined(facts)
}

/// "41 s", "3 min 10 s", "1 h 02 min".
fn long_time(s: u64) -> String {
    match s {
        0..60 => format!("{s} s"),
        60..3600 => format!("{} min {:02} s", s / 60, s % 60),
        _ => format!("{} h {:02} min", s / 3600, (s / 60) % 60),
    }
}

/// The steps of the recipe as it ran.
struct Frozen<'a> {
    doc: &'a RecipeDoc,
    resolved: ResolvedRecipe,
    views: Vec<StepView>,
    /// Its Bloom and Pour totals follow a dose the run doesn't say.
    dose_unknown: bool,
}

impl<'a> Frozen<'a> {
    fn of(run: &'a RunRecord, units: &ViewUnits) -> Option<Self> {
        let RecipeEntry::Doc(doc) = &run.recipe else {
            return None;
        };
        let cup = run
            .resolved_brew
            .as_ref()
            .map_or_else(ResolveCup::default, |b| ResolveCup {
                dose_g: Some(b.dose_g),
                dose_from: b.dose_from,
                ..ResolveCup::default()
            });
        let resolved = resolve_steps(doc, &cup);
        let views = step_views(doc, &resolved, &[], units);
        let by_ratio = resolved.brew.as_ref().is_some_and(|b| b.ratio.is_some());
        Some(Self {
            doc,
            resolved,
            views,
            dose_unknown: by_ratio && run.resolved_brew.is_none(),
        })
    }

    fn step(&self, id: &str) -> Option<(&RecipeStep, &ResolvedStep, &StepView)> {
        let i = self.doc.steps.iter().position(|s| s.id == id)?;
        Some((
            &self.doc.steps[i],
            self.resolved.steps.get(i)?,
            self.views.get(i)?,
        ))
    }
}

struct Writer<'a> {
    units: &'a ViewUnits,
    shots: HashMap<&'a str, &'a Value>,
    /// Why a step that didn't run didn't.
    not_run: Option<&'static str>,
}

impl Writer<'_> {
    fn w(&self, g: f32) -> String {
        weight(g, &self.units.weight)
    }

    fn yield_text(&self, y: YieldTarget) -> String {
        match y {
            YieldTarget::Grams(g) => self.w(g),
            YieldTarget::Ratio(r) => format!("1:{}", num(r, 1)),
        }
    }

    fn part(&self, number: u32, part: &PartRecord, frozen: Option<&Frozen>) -> RunDetailPart {
        let at = frozen.and_then(|f| f.step(&part.step_id));
        let (value, note, shot_id) = match part.status {
            PartStatus::Skipped => (vec![quiet("Skipped")], None, None),
            PartStatus::NotRun => {
                let note = if taken_out(part) {
                    Some("Its shot was taken out of this run")
                } else {
                    self.not_run
                };
                (vec![quiet("Not run")], note.map(str::to_owned), None)
            }
            PartStatus::Done | PartStatus::Redone | PartStatus::Unconfirmed => {
                self.ran(part, at, frozen.is_some_and(|f| f.dose_unknown))
            }
        };
        let (value, note) = if part.status == PartStatus::Unconfirmed {
            let mut v = vec![vec![quiet("Not confirmed")]];
            v.push(value);
            (
                join_facts(v),
                Some("The link was lost, so how it ended isn\u{2019}t known".to_owned()),
            )
        } else {
            (value, note)
        };
        let (title, kind) = at.map_or_else(|| name_of(part), |(.., v)| (v.label.clone(), v.kind));
        RunDetailPart {
            number,
            kind,
            title,
            value,
            note,
            shot_id,
            take_out: None,
        }
    }

    /// What a step that ran did: its words, its second line and its shot row.
    fn ran(
        &self,
        part: &PartRecord,
        at: Option<(&RecipeStep, &ResolvedStep, &StepView)>,
        dose_unknown: bool,
    ) -> (Vec<RunDetailText>, Option<String>, Option<String>) {
        let kind = at.map(|(s, ..)| &s.kind);
        match &part.detail {
            PartDetail::Shot {
                shot_id,
                previous_profile,
            } => {
                let step = match kind {
                    Some(StepKind::Shot(s)) => Some(s),
                    _ => None,
                };
                let row = shot_id
                    .as_deref()
                    .and_then(|id| self.shots.get(id).map(|r| (id, *r)));
                let note = if *previous_profile {
                    Some("Ran on the profile that was loaded before")
                } else if row.is_none() && shot_id.is_some() {
                    Some("Its shot isn\u{2019}t in History any more")
                } else {
                    None
                };
                // On another profile, the step's numbers weren't asked of it.
                let step = step.filter(|_| !previous_profile);
                let value = row.map_or_else(|| vec![quiet("Done")], |(_, r)| self.shot(r, step));
                (
                    value,
                    note.map(str::to_owned),
                    row.map(|(id, _)| id.to_owned()),
                )
            }
            PartDetail::Steam {
                target_g,
                weighed_g,
                set_s,
                ran_s,
                time_source,
                finish_measured_c,
                ..
            } => {
                let step = match kind {
                    Some(StepKind::Steam(s)) => Some(s),
                    _ => None,
                };
                let typed = time_source.as_deref() == Some(SteamTimeSource::TYPED);
                let typed_s = set_s.filter(|_| typed);
                let (value, note) = self.steam(
                    step,
                    [*target_g, typed_s],
                    *weighed_g,
                    *ran_s,
                    *finish_measured_c,
                );
                (value, note, None)
            }
            PartDetail::Water {
                asked_g,
                measured_g,
                source,
                ..
            } => {
                let ask = usable(*asked_g).map(|g| asked(&self.w(g)));
                let (first, note) = match usable(*measured_g) {
                    Some(g) => (
                        said(self.w(g)),
                        source.map(|s| match s {
                            WaterSource::Scale => "Weighed on the scale",
                            WaterSource::PumpEstimate => "Estimated from the pump",
                        }),
                    ),
                    None => (said("Done"), Some("Not weighed")),
                };
                let fact = std::iter::once(first).chain(ask).collect();
                (joined(vec![fact]), note.map(str::to_owned), None)
            }
            PartDetail::Manual {
                reached_g, took_s, ..
            } => {
                let step = match (kind, at) {
                    (Some(StepKind::Manual(m)), Some((s, r, _))) => Some((m, s, r)),
                    _ => None,
                };
                let (value, note) = self.manual(step, dose_unknown, *reached_g, *took_s);
                (value, note, None)
            }
        }
    }

    /// "Example profile · 18.1 g weighed → 36.4 g (asked 36 g) · 29 s".
    fn shot(&self, row: &Value, step: Option<&ShotStep>) -> Vec<RunDetailText> {
        let n = ShotNumbers::read(row);
        let profile = row["profileName"]
            .as_str()
            .or_else(|| match step.map(|s| &s.profile) {
                Some(ProfileChoice::Profile { name, .. }) => Some(name.as_str()),
                _ => None,
            })
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let dose = n.dose.map(|d| {
            let by = match n.dose_source.as_deref() {
                Some("scale") => " weighed",
                Some("typed") => " typed",
                _ => "",
            };
            format!("{}{by}", self.w(d))
        });
        let mut cup = match (dose, n.poured.map(|g| self.w(g))) {
            (Some(d), Some(y)) => vec![said(format!("{d} \u{2192} {y}"))],
            (Some(d), None) => vec![said(d)],
            (None, Some(y)) => vec![said(y)],
            (None, None) => Vec::new(),
        };
        let recipe = step.and_then(|s| s.yield_target.as_ref().map(|y| y.target));
        let doses = [n.dose, step.and_then(|s| s.dose_g)];
        cup.extend(match (recipe, n.asked) {
            (Some(r), Some(c)) if !same_yield(r, c) && !is_ratio_in_grams(r, c, doses) => {
                Some(quiet(format!(
                    "(asked {} \u{b7} this cup {})",
                    self.yield_text(r),
                    self.yield_text(c)
                )))
            }
            (Some(r), _) => Some(asked(&self.yield_text(r))),
            (None, _) => None,
        });
        let ran = row
            .pointer("/record/duration")
            .or_else(|| row.get("duration"))
            .and_then(Value::as_f64)
            .filter(|ms| ms.is_finite() && *ms > 0.0 && *ms < 86_400_000.0)
            .map(|ms| format!("{} s", (ms / 1000.0).floor()));
        joined(vec![
            profile.map(said).into_iter().collect(),
            cup,
            ran.map(said).into_iter().collect(),
        ])
    }

    fn steam(
        &self,
        step: Option<&SteamStep>,
        [cup_g, cup_s]: [Option<f32>; 2],
        weighed_g: Option<f32>,
        ran_s: Option<f32>,
        finish_c: Option<f32>,
    ) -> (Vec<RunDetailText>, Option<String>) {
        // Milk is whole grams everywhere.
        let milk = |g: f32| self.w(g.round());
        let by_milk = step.and_then(|s| usable(s.milk_g));
        let mut weighed: Vec<RunDetailText> = usable(weighed_g)
            .map(|g| said(format!("{} weighed", milk(g))))
            .into_iter()
            .collect();
        if let Some(g) = by_milk {
            weighed.push(asked_or_cup(milk(g), usable(cup_g).map(milk)));
        }
        let mut ran: Vec<RunDetailText> = seconds(ran_s)
            .map(|s| said(format!("ran {s} s")))
            .into_iter()
            .collect();
        if by_milk.is_none()
            && let Some(s) = step.and_then(|s| seconds(s.steam_s))
        {
            let secs = |s: u32| format!("{s} s");
            ran.push(asked_or_cup(secs(s), seconds(cup_s).map(secs)));
        }
        let value = measured(vec![weighed, ran]);
        let mut notes = Vec::new();
        if let Some(m) = step.and_then(|s| s.milk.as_ref()) {
            notes.push(m.name().to_owned());
        }
        if let Some(c) = usable(finish_c) {
            notes.push(format!(
                "finished at {}, measured",
                temp(c, &self.units.temp)
            ));
        }
        if let Some(v) = step.and_then(|s| s.vessel_snapshot.as_ref()) {
            let name = v.name.trim();
            if !name.is_empty() {
                notes.push(name.to_owned());
            }
        }
        let note = (!notes.is_empty()).then(|| notes.join(" \u{b7} "));
        (value, note)
    }

    fn manual(
        &self,
        step: Option<(&ManualStep, &RecipeStep, &ResolvedStep)>,
        dose_unknown: bool,
        reached_g: Option<f32>,
        took_s: Option<f32>,
    ) -> (Vec<RunDetailText>, Option<String>) {
        let target: Option<Target> = step.and_then(|(m, ..)| m.target.as_ref().map(|t| t.target));
        let adds = target.is_some_and(|t| t.mode == TargetMode::Add);
        let reached = reached_g.filter(|g| g.is_finite() && *g >= 0.0);
        let mut grams: Vec<RunDetailText> = reached
            .map(|g| said(format!("{}{}", if adds { "+" } else { "" }, self.w(g))))
            .into_iter()
            .collect();
        // This cup's target; a total that follows an unknown dose isn't known.
        if let (Some(t), Some((m, _, r))) = (target, step) {
            let follows = t.mode == TargetMode::Total
                && matches!(m.kind, ManualKind::Bloom | ManualKind::Pour);
            if !(follows && dose_unknown) {
                let g = r.target.map_or(t.g, |x| x.g);
                let word = if adds { "add" } else { "target" };
                grams.push(quiet(format!("({word} {})", self.w(g))));
            }
        }
        let took = seconds(took_s);
        let mut time: Vec<RunDetailText> = took.map(|s| said(mmss(s))).into_iter().collect();
        if let Some((m, s, _)) = step
            && let Some(asked_s) = m.duration_s.filter(|d| *d > 0)
        {
            // An open-ended step's time is a guide, as its card says.
            if step_end(s).expected_s.is_some() {
                time.push(quiet(format!("(about {})", mmss(asked_s))));
            } else if took.is_none_or(|t| t.abs_diff(asked_s) > 1) {
                time.push(asked(&mmss(asked_s)));
            }
        }
        let value = measured(vec![grams, time]);
        let note = match (reached, target) {
            (Some(_), Some(t)) if t.mode == TargetMode::Total => Some("Running total".to_owned()),
            (None, Some(_)) => Some("Not weighed".to_owned()),
            _ => None,
        };
        (value, note)
    }
}

/// Facts already written, with dots between.
fn join_facts(facts: Vec<Vec<RunDetailText>>) -> Vec<RunDetailText> {
    let mut out = Vec::new();
    for f in facts.into_iter().filter(|f| !f.is_empty()) {
        if !out.is_empty() {
            out.push(said(" \u{b7} "));
        }
        out.extend(f);
    }
    out
}

/// "Not part of a recipe" took its shot away (§4.3).
pub(crate) fn taken_out(part: &PartRecord) -> bool {
    part.extra
        .get("detachedShotId")
        .is_some_and(|v| !v.is_null())
}

/// A step's name and kind without its recipe.
pub(crate) fn name_of(part: &PartRecord) -> (String, Option<StepKindName>) {
    let (kind, title) = match &part.detail {
        PartDetail::Shot { .. } => (StepKindName::Shot, None),
        PartDetail::Steam { .. } => (StepKindName::Steam, None),
        PartDetail::Water { .. } => (StepKindName::Water, None),
        PartDetail::Manual { title, .. } => (StepKindName::Instruction, title.as_deref()),
    };
    let title = title.map(str::trim).filter(|t| !t.is_empty());
    let label = title.map_or_else(|| step_kind_info(kind).default_label, str::to_owned);
    (label, Some(kind))
}

/// What to say once `row` is taken out of `run`, if the history would do it.
fn take_out(run: &RunRecord, step_id: &str, row: &Value) -> Option<String> {
    let keys = ["id", "run", "recipeName", "brewMethod", "runOnly"];
    let row = keys
        .iter()
        .filter_map(|k| Some(((*k).to_owned(), row.get(k)?.clone())))
        .collect();
    let record = serde_json::to_value(run).ok()?;
    detach_run_shot(Value::Object(row), record, run.updated_at).ok()?;

    let mut steps: Vec<(&str, usize)> = Vec::new();
    for part in &run.parts {
        let RunPart::Known(p) = part else { continue };
        if p.step_id == step_id || matches!(p.status, PartStatus::NotRun | PartStatus::Skipped) {
            continue;
        }
        let word = match p.detail {
            PartDetail::Shot { .. } => "shot",
            PartDetail::Steam { .. } => "steam",
            PartDetail::Water { .. } => "water",
            PartDetail::Manual { .. } => "brew",
        };
        match steps.iter_mut().find(|(w, _)| *w == word) {
            Some((_, n)) => *n += 1,
            None => steps.push((word, 1)),
        }
    }
    let one = matches!(steps[..], [("shot", 1) | ("steam" | "water" | "brew", _)]);
    let words: Vec<String> = steps
        .iter()
        .map(|(word, n)| match (*word, *n) {
            ("shot", 1) => "the other shot".to_owned(),
            ("shot", n) => format!("the other {n} shots"),
            (word, _) => format!("the {word}"),
        })
        .collect();
    let name = match run.recipe_name.trim() {
        "" => "the recipe",
        name => name,
    };
    Some(match words.split_last() {
        None => format!("Removed from {name}"),
        Some((last, rest)) => format!(
            "Removed from {name} \u{b7} {}{last} {} in the run",
            if rest.is_empty() {
                String::new()
            } else {
                format!("{} and ", rest.join(", "))
            },
            if one { "stays" } else { "stay" },
        ),
    })
}

/// How a partial run ended, and why its later steps didn't run.
pub(crate) fn ended(reason: Option<&str>) -> (Option<&'static str>, Option<&'static str>) {
    match reason {
        Some(end_reason::ENDED) => (
            Some("ended early"),
            Some("The run was ended before this step"),
        ),
        Some(end_reason::TIMED_OUT) => (
            Some("timed out"),
            Some("The run timed out before this step"),
        ),
        Some(end_reason::TIMED_OUT_CLOSED) => (
            Some("timed out while Crema was closed"),
            Some("The run timed out while Crema was closed"),
        ),
        Some(end_reason::PROFILE_CHANGED) => (
            Some("the DE1\u{2019}s profile was changed elsewhere"),
            Some("The DE1\u{2019}s profile was changed elsewhere before this step"),
        ),
        _ => (None, None),
    }
}

/// "3 min 10 s". A run that timed out lasted as long as nobody came back.
pub(crate) fn run_time(run: &RunRecord) -> Option<String> {
    let timed_out = matches!(
        run.end_reason.as_deref(),
        Some(end_reason::TIMED_OUT | end_reason::TIMED_OUT_CLOSED)
    );
    let ms = run.ended_at?.checked_sub(run.started_at)?;
    let ms = u64::try_from(ms).ok().filter(|ms| *ms >= 1000)?;
    (!timed_out).then(|| long_time(ms / 1000))
}

/// The library doesn't hold the recipe of `run`, or holds it deleted. A
/// library that can't be read says nothing, and nor does this device's about
/// a copy of the hub's run: the recipe is the hub's.
pub(crate) fn gone(run: &RunRecord, library: Option<&[RunDetailRecipe]>) -> bool {
    !run.mirror
        && library.is_some_and(|l| {
            l.iter()
                .find(|r| r.id == run.recipe_id)
                .is_none_or(|r| r.deleted_at.is_some())
        })
}

/// "ratio 1:16.7 of a 16.2 g dose": the water as weighed over the dose used.
fn ratio_fact(run: &RunRecord, frozen: Option<&Frozen>, units: &ViewUnits) -> Option<String> {
    let dose = usable(run.resolved_brew.as_ref().map(|b| b.dose_g))?;
    let frozen = frozen?;
    let water = run.parts.iter().rev().find_map(|p| {
        let RunPart::Known(p) = p else { return None };
        let PartDetail::Manual { reached_g, .. } = p.detail else {
            return None;
        };
        let StepKind::Manual(m) = &frozen.step(&p.step_id)?.0.kind else {
            return None;
        };
        let total = matches!(m.kind, ManualKind::Bloom | ManualKind::Pour)
            && m.target
                .as_ref()
                .is_some_and(|t| t.target.mode == TargetMode::Total);
        usable(reached_g).filter(|_| total && p.status != PartStatus::Unconfirmed)
    })?;
    Some(format!(
        "ratio 1:{} of a {} dose",
        num(water / dose, 1),
        weight(dose, &units.weight)
    ))
}

/// The recipe as it was made: "Shot 18 → 36 g, then Steam 60 g milk".
fn made_as(frozen: &Frozen) -> Option<String> {
    let steps: Vec<String> = frozen
        .views
        .iter()
        .map(|v| match &v.primary {
            Some(p) => format!("{} {p}", v.label),
            None => v.label.clone(),
        })
        .collect();
    (!steps.is_empty()).then(|| steps.join(", then "))
}

/// The Recipe section of a row in `run`. `shots` are the run's shot rows
/// still in the history, in the stored shape (their samples aren't read).
/// `library` is every recipe the library holds, deleted ones too; `None`
/// when it can't be read, which hides Make again and says nothing about the
/// recipe.
#[must_use]
pub fn run_detail_view(
    run: &RunRecord,
    shots: &[Value],
    library: Option<&[RunDetailRecipe]>,
    units: &ViewUnits,
) -> RunDetailView {
    let frozen = Frozen::of(run, units);
    let (why, not_run) = ended(run.end_reason.as_deref());
    let writer = Writer {
        units,
        shots: shots
            .iter()
            .filter_map(|s| Some((s.get("id")?.as_str()?, s)))
            .collect(),
        not_run,
    };
    let parts = (1u32..)
        .zip(&run.parts)
        .filter_map(|(n, p)| match p {
            RunPart::Known(p) => {
                let mut part = writer.part(n, p, frozen.as_ref());
                part.take_out = part
                    .shot_id
                    .as_deref()
                    .and_then(|id| writer.shots.get(id))
                    .and_then(|row| take_out(run, &p.step_id, row));
                Some(part)
            }
            RunPart::Unknown(_) => None,
        })
        .collect();

    let partial = run.status == RunStatus::Partial;
    let mut facts = Vec::new();
    if partial && let Some(why) = why {
        facts.push(why.to_owned());
    }
    facts.extend(run_time(run));
    facts.extend(ratio_fact(run, frozen.as_ref(), units));

    let entry = library.map(|l| l.iter().find(|r| r.id == run.recipe_id));
    let deleted = gone(run, library);
    RunDetailView {
        name: run.recipe_name.trim().to_owned(),
        status: match run.status {
            RunStatus::Complete => Some("Complete".to_owned()),
            RunStatus::Partial => Some("Partial".to_owned()),
            RunStatus::Other(_) => None,
        },
        partial,
        facts,
        parts,
        make_again: entry
            .flatten()
            .filter(|r| !deleted && !r.unreadable)
            .map(|r| r.id.clone()),
        deleted,
        deleted_at: entry.flatten().and_then(|r| r.deleted_at),
        made_as: frozen.as_ref().filter(|_| deleted).and_then(made_as),
    }
}

/// The section of a guided brew from before recipes (§4.5): `None` for any
/// other row. Make again needs exactly one recipe of its name.
fn legacy_detail_view(
    row: &Value,
    library: Option<&[RunDetailRecipe]>,
    units: &ViewUnits,
) -> Result<Option<RunDetailView>, String> {
    let Some(LegacyRunView {
        recipe_name,
        stage_marks,
    }) = legacy_run_view(row)?
    else {
        return Ok(None);
    };
    let end = row.pointer("/record/duration").and_then(Value::as_u64);
    let next = stage_marks
        .iter()
        .skip(1)
        .map(|m| Some(m.elapsed_ms))
        .chain([end]);
    let parts = stage_marks
        .iter()
        .zip(next)
        .zip(1u32..)
        .map(|((mark, next), number)| {
            let mut facts = Vec::new();
            if let Some(g) = usable(mark.target_water_g) {
                facts.push(vec![quiet(format!("target {}", weight(g, &units.weight)))]);
            }
            let took = next
                .and_then(|n| n.checked_sub(mark.elapsed_ms))
                .and_then(|ms| u32::try_from(ms / 1000).ok())
                .filter(|s| *s > 0);
            if let Some(s) = took {
                facts.push(vec![said(mmss(s))]);
            }
            RunDetailPart {
                number,
                kind: Some(StepKindName::Instruction),
                title: format!("Step {}", mark.step_index.saturating_add(1)),
                value: joined(facts),
                note: None,
                shot_id: None,
                take_out: None,
            }
        })
        .collect();
    let name = recipe_name.trim().to_owned();
    let mut twins = library
        .unwrap_or_default()
        .iter()
        .filter(|r| r.deleted_at.is_none() && r.name.trim() == name);
    let only = match (twins.next(), twins.next()) {
        (Some(r), None) if !r.unreadable => Some(r.id.clone()),
        _ => None,
    };
    Ok(Some(RunDetailView {
        name,
        status: None,
        partial: false,
        facts: vec!["Guided, before recipes".to_owned()],
        parts,
        make_again: only,
        deleted: false,
        deleted_at: None,
        made_as: None,
    }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Input {
    #[serde(default)]
    run: Option<RunRecord>,
    #[serde(default)]
    row: Value,
    #[serde(default)]
    shots: Vec<Value>,
    #[serde(default)]
    library: Option<Vec<RunDetailRecipe>>,
    #[serde(default)]
    units: ViewUnits,
}

/// The section over JSON: `{ run, shots?, library?, units? }` for a row in a
/// run, or `{ row, library?, units? }` for one without; a [`RunDetailView`]
/// out, or `null` when the row has no section.
///
/// # Errors
/// Malformed input, or a run this build can't read.
pub fn run_detail_view_json(input_json: &str) -> Result<String, String> {
    let i: Input = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    let library = i.library.as_deref();
    let view = match &i.run {
        Some(run) => Some(run_detail_view(run, &i.shots, library, &i.units)),
        None => legacy_detail_view(&i.row, library, &i.units)?,
    };
    serde_json::to_string(&view).map_err(|e| e.to_string())
}
