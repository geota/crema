//! A recipe run's rows in the History list (recipes-unified §4.6): the
//! recipe's name and icon, and a line with what the run's other steps did
//! ("+ milk 152 g · 33 s").
//!
//! One call for a page of rows. A row whose run wasn't given, or that this
//! build can't read, gets `None`: the list draws it as any other row. As in
//! [`crate::run_detail`], a number that wasn't recorded isn't written.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use typeshare::typeshare;

use crate::container::{Contents, TargetMode};
use crate::cup_lines::weight;
use crate::recipe::{ManualKind, ManualStep, RecipeDoc, RecipeEntry, StepKind, step_kind_info};
use crate::recipe_update::{seconds, usable};
use crate::recipe_view::{ViewUnits, icon_name, mmss};
use crate::run_detail::{RunDetailRecipe, ended, gone, name_of, run_time, taken_out};
use crate::run_history::legacy_run_view;
use crate::run_record::{
    PartDetail, PartRecord, PartStatus, RunPart, RunRecord, RunRef, RunStatus,
};

/// A small label after a row's name.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunRowTag {
    pub text: String,
    /// Drawn as a warning.
    pub warn: bool,
}

/// What a History row says about the recipe it came from.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunRowView {
    /// The recipe's name when it ran.
    pub name: String,
    /// The recipe's picked glyph, as [`crate::RecipeSummary::icon`].
    pub icon: Option<String>,
    /// The hand brew's method, for a recipe without a glyph.
    pub method: Option<String>,
    /// Who it was for, as the row says now.
    pub drinker: Option<String>,
    /// "1 of 3", "partial", "recipe deleted".
    pub tags: Vec<RunRowTag>,
    /// What the steps did that the row doesn't show itself.
    pub parts: Option<String>,
    /// "A recipe run · no shot", "guided, before recipes".
    pub note: Option<String>,
    /// How long a run with no shot and no hand brew took; the other rows
    /// have their own time.
    pub time: Option<String>,
}

fn tag(text: impl Into<String>, warn: bool) -> RunRowTag {
    RunRowTag {
        text: text.into(),
        warn,
    }
}

fn text_of(v: Option<&Value>) -> Option<String> {
    let s = v?.as_str()?.trim();
    (!s.is_empty()).then(|| s.to_owned())
}

/// Which row of its run this is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    /// The first shot: it carries the run's other steps.
    FirstShot,
    LaterShot,
    /// The whole cup's hand brew.
    HandBrew,
    /// The only row of a run with no shot and no hand brew.
    RunOnly,
    /// The run doesn't name this row.
    Stray,
}

/// The words of one step, or that it didn't run.
enum Word {
    Did(String),
    /// A Bloom or Pour reading in whole grams, without its unit: pours in a row share a word.
    Poured(ManualKind, String),
    NotRun(String),
}

struct Reader<'a> {
    run: &'a RunRecord,
    doc: Option<&'a RecipeDoc>,
    units: &'a ViewUnits,
}

impl Reader<'_> {
    fn known(&self) -> impl Iterator<Item = (usize, &PartRecord)> {
        self.run
            .parts
            .iter()
            .enumerate()
            .filter_map(|(i, p)| match p {
                RunPart::Known(p) => Some((i, p)),
                RunPart::Unknown(_) => None,
            })
    }

    /// The run's shots with a history row: where each is, and its id.
    fn shots(&self) -> Vec<(usize, &str)> {
        self.known()
            .filter_map(|(i, p)| match &p.detail {
                PartDetail::Shot { shot_id, .. } => Some((i, shot_id.as_deref()?)),
                _ => None,
            })
            .collect()
    }

    fn step(&self, part: &PartRecord) -> Option<&StepKind> {
        let step = self.doc?.steps.iter().find(|s| s.id == part.step_id)?;
        Some(&step.kind)
    }

    /// "milk", "water", "bloom", or the step's own name.
    fn word(&self, part: &PartRecord) -> String {
        match (&part.detail, self.step(part)) {
            (PartDetail::Shot { .. }, _) => "shot".to_owned(),
            (PartDetail::Steam { .. }, _) => "milk".to_owned(),
            (PartDetail::Water { .. }, _) => "water".to_owned(),
            (
                PartDetail::Manual { .. },
                Some(StepKind::Manual(ManualStep {
                    contents: Some(Contents::Other(name)),
                    ..
                })),
            ) => name.clone(),
            (PartDetail::Manual { .. }, kind) => {
                let label = name_of(part).0;
                let plain = kind
                    .and_then(StepKind::name)
                    .map(|k| step_kind_info(k).default_label);
                // A name the person gave is kept as they wrote it.
                if plain.is_some_and(|p| p == label) {
                    label.to_lowercase()
                } else {
                    label
                }
            }
        }
    }

    fn w(&self, g: f32) -> String {
        weight(g, &self.units.weight)
    }

    /// [`Self::w`] without its unit.
    fn bare(&self, g: f32) -> String {
        let w = self.w(g);
        w.split_once(' ').map_or(w.clone(), |(n, _)| n.to_owned())
    }

    fn words(&self, part: &PartRecord) -> Option<Word> {
        match part.status {
            PartStatus::NotRun => {
                return (!taken_out(part)).then(|| Word::NotRun(self.word(part)));
            }
            PartStatus::Skipped => {
                return Some(Word::Did(format!("{} skipped", self.word(part))));
            }
            PartStatus::Unconfirmed => {
                return Some(Word::Did(format!("{} not confirmed", self.word(part))));
            }
            PartStatus::Done | PartStatus::Redone => {}
        }
        match &part.detail {
            // Every shot has its own row.
            PartDetail::Shot { .. } => None,
            PartDetail::Steam {
                weighed_g, ran_s, ..
            } => {
                let mut s = self.word(part);
                // Milk is whole grams everywhere.
                if let Some(g) = usable(*weighed_g) {
                    s = format!("{s} {}", self.w(g.round()));
                }
                if let Some(t) = seconds(*ran_s) {
                    s = format!("{s} \u{b7} {t} s");
                }
                Some(Word::Did(s))
            }
            PartDetail::Water { measured_g, .. } => {
                Some(Word::Did(usable(*measured_g).map_or_else(
                    || self.word(part),
                    |g| format!("{} {}", self.word(part), self.w(g)),
                )))
            }
            PartDetail::Manual {
                reached_g, took_s, ..
            } => self.hand(part, usable(*reached_g), seconds(*took_s)),
        }
    }

    /// A hand step, when it has a number worth a place in the list.
    fn hand(&self, part: &PartRecord, reached: Option<f32>, took: Option<u32>) -> Option<Word> {
        let Some(StepKind::Manual(m)) = self.step(part) else {
            return None;
        };
        let adds = m
            .target
            .as_ref()
            .is_some_and(|t| t.target.mode == TargetMode::Add);
        match m.kind {
            ManualKind::Bloom | ManualKind::Pour => reached.map(|g| {
                let sign = if adds { "+" } else { "" };
                Word::Poured(m.kind, format!("{sign}{}", self.bare(g.round())))
            }),
            ManualKind::Steep => took.map(|s| Word::Did(format!("steep {}", mmss(s)))),
            // A running total says nothing about what was added.
            _ => reached
                .filter(|_| adds)
                .map(|g| Word::Did(format!("{} {}", self.word(part), self.w(g)))),
        }
    }

    /// The steps `place` says, in order. Beside a shot, the hand brew's row
    /// says its own steps and the first shot's row the rest.
    fn line(&self, place: Place, says_the_run: bool, brew_ms: Option<u64>) -> Option<String> {
        let left_to_the_brew = place == Place::FirstShot && self.run.summary_shot_id.is_some();
        let mut did: Vec<String> = Vec::new();
        let mut missing: Vec<String> = Vec::new();
        let mut pours: Option<(ManualKind, Vec<String>)> = None;
        let flush = |pours: &mut Option<(ManualKind, Vec<String>)>, did: &mut Vec<String>| {
            if let Some((kind, g)) = pours.take() {
                let word = match (kind, g.len()) {
                    (ManualKind::Bloom, _) => "bloom",
                    (_, 1) => "pour",
                    _ => "pours",
                };
                did.push(format!("{word} {}", g.join(", ")));
            }
        };
        for (_, part) in self.known() {
            let by_hand = matches!(part.detail, PartDetail::Manual { .. });
            if (by_hand && left_to_the_brew) || (!by_hand && !says_the_run) {
                continue;
            }
            match self.words(part) {
                Some(Word::Poured(kind, g)) => {
                    if let Some((_, all)) = pours.as_mut().filter(|(k, _)| *k == kind) {
                        all.push(g);
                    } else {
                        flush(&mut pours, &mut did);
                        pours = Some((kind, vec![g]));
                    }
                }
                Some(Word::Did(s)) => {
                    flush(&mut pours, &mut did);
                    did.push(s);
                }
                Some(Word::NotRun(s)) => missing.push(s),
                None => {}
            }
        }
        flush(&mut pours, &mut did);
        if let Some(s) = brew_ms.and_then(|ms| u32::try_from(ms / 1000).ok())
            && s > 0
        {
            did.push(mmss(s));
        }
        if place == Place::FirstShot
            && let Some(first) = did.first_mut()
        {
            first.insert_str(0, "+ ");
        }
        if !missing.is_empty() {
            did.push(format!("{} not run", missing.join(", ")));
        }
        if says_the_run
            && self.run.status == RunStatus::Partial
            && let (Some(why), _) = ended(self.run.end_reason.as_deref())
        {
            did.push(why.to_owned());
        }
        (!did.is_empty()).then(|| did.join(" \u{b7} "))
    }
}

/// What the list says for `row`, a row of `run`. `library` is as in
/// [`crate::run_detail_view`].
#[must_use]
pub fn run_row_view(
    row: &Value,
    run: &RunRecord,
    library: Option<&[RunDetailRecipe]>,
    units: &ViewUnits,
) -> RunRowView {
    let doc = match &run.recipe {
        RecipeEntry::Doc(d) => Some(&**d),
        _ => None,
    };
    let reader = Reader { run, doc, units };
    let shots = reader.shots();
    let id = row.get("id").and_then(Value::as_str);
    let at = shots.iter().position(|(_, s)| Some(*s) == id);
    let place = if row.get("runOnly").and_then(Value::as_bool) == Some(true) {
        Place::RunOnly
    } else if let Some(i) = at {
        if i == 0 {
            Place::FirstShot
        } else {
            Place::LaterShot
        }
    } else if id.is_some() && run.summary_shot_id.as_deref() == id {
        Place::HandBrew
    } else {
        Place::Stray
    };

    // How the run went is said once.
    let says_the_run = match place {
        Place::FirstShot | Place::RunOnly => true,
        Place::HandBrew => shots.is_empty(),
        Place::LaterShot | Place::Stray => false,
    };
    let mut tags = Vec::new();
    if let Some((n, _)) = at.filter(|_| shots.len() > 1).map(|i| shots[i]) {
        tags.push(tag(format!("{} of {}", n + 1, run.parts.len()), false));
    }
    if says_the_run && run.status == RunStatus::Partial {
        tags.push(tag("partial", true));
    }
    if gone(&run.recipe_id, library) {
        tags.push(tag("recipe deleted", false));
    }
    let brew_ms = (place == Place::HandBrew)
        .then(|| row.pointer("/record/duration").and_then(Value::as_u64))
        .flatten();
    RunRowView {
        name: run.recipe_name.trim().to_owned(),
        icon: doc.and_then(icon_name),
        method: doc.and_then(|d| d.brew.as_ref()).map(|b| b.method.clone()),
        drinker: text_of(row.pointer("/metadata/drinker")),
        tags,
        parts: (says_the_run || place == Place::HandBrew)
            .then(|| reader.line(place, says_the_run, brew_ms))
            .flatten(),
        note: (place == Place::RunOnly).then(|| "A recipe run \u{b7} no shot".to_owned()),
        time: (place == Place::RunOnly).then(|| run_time(run)).flatten(),
    }
}

/// A guided brew from before recipes (§4.5): its name. Its method draws its
/// icon, as it always has.
fn legacy_row_view(row: &Value) -> Option<RunRowView> {
    let legacy = legacy_run_view(row).ok().flatten()?;
    Some(RunRowView {
        name: legacy.recipe_name.trim().to_owned(),
        icon: None,
        method: text_of(row.get("brewMethod")),
        drinker: text_of(row.pointer("/metadata/drinker")),
        tags: Vec::new(),
        parts: None,
        note: Some("guided, before recipes".to_owned()),
        time: None,
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Input {
    rows: Vec<Value>,
    #[serde(default)]
    runs: Vec<Value>,
    #[serde(default)]
    library: Option<Vec<RunDetailRecipe>>,
    #[serde(default)]
    units: ViewUnits,
}

/// The rows of a page over JSON: `{ rows, runs?, library?, units? }`, the runs
/// in any order; one [`RunRowView`] or `null` per row out, in the rows' order.
///
/// # Errors
/// Malformed input. A run or row this build can't read is a `null`, not an
/// error.
pub fn run_row_views_json(input_json: &str) -> Result<String, String> {
    let i: Input = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    let library = i.library.as_deref();
    let runs: HashMap<String, RunRecord> = i
        .runs
        .into_iter()
        .filter_map(|v| RunRecord::from_value(v).ok())
        .map(|r| (r.id.clone(), r))
        .collect();
    let views: Vec<Option<RunRowView>> = i
        .rows
        .iter()
        .map(|row| match row.get("run").and_then(RunRef::from_value) {
            Some(of) => runs
                .get(&of.run_id)
                .map(|run| run_row_view(row, run, library, &i.units)),
            None => legacy_row_view(row),
        })
        .collect();
    serde_json::to_string(&views).map_err(|e| e.to_string())
}
