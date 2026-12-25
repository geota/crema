//! What a recipe run says outside Crema, in a line or two: Home Assistant's
//! recipe sensors and event (recipes-unified §7.4).
//!
//! Only a recipe that uses the DE1 is told, as a paired remote only gets
//! those (O1): the others can't be picked from there either.
use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::recipe_relay::RecipeLastRun;
use crate::recipe_view::{RecipeRunView, RunPhase};

/// The step while the last cup's Done card shows.
pub const STEP_DONE: &str = "done";
/// The longest step line, in characters: a label has no limit of its own,
/// and Home Assistant takes no state over 255.
const MAX_STEP_CHARS: usize = 120;

/// The last run that closed.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipeStatusRun {
    pub run_id: String,
    pub name: String,
    /// Every step done or skipped; else it ended early.
    pub completed: bool,
}

/// The run now, and the last one that closed.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RecipeStatus {
    /// The recipe armed or in progress; `None` for none, one that was left
    /// or parked, or one that doesn't use the DE1.
    pub name: Option<String>,
    /// Its step ("Shot · 1 of 2"), or [`STEP_DONE`].
    pub step: Option<String>,
    pub last_run: Option<RecipeStatusRun>,
}

/// The status of `view`, a run that uses the DE1, and of the `last` run.
#[must_use]
pub fn recipe_status(view: Option<&RecipeRunView>, last: Option<&RecipeLastRun>) -> RecipeStatus {
    let run = view.filter(|v| {
        matches!(
            v.phase,
            RunPhase::Armed | RunPhase::Running | RunPhase::Paused
        )
    });
    RecipeStatus {
        name: run.map(|v| v.recipe_name.clone()),
        step: run.and_then(step_line),
        last_run: last.map(|l| RecipeStatusRun {
            run_id: l.id.clone(),
            name: l.view.recipe_name.clone(),
            completed: l.view.phase == RunPhase::Done,
        }),
    }
}

fn step_line(view: &RecipeRunView) -> Option<String> {
    if view.phase == RunPhase::Armed && view.done.is_some() {
        return Some(STEP_DONE.to_owned());
    }
    let step = view
        .steps
        .iter()
        .find(|s| Some(&s.id) == view.current.as_ref())?;
    let label: String = step.label.chars().take(MAX_STEP_CHARS).collect();
    Some(if view.steps.len() > 1 {
        format!("{label} · {} of {}", step.number, view.steps.len())
    } else {
        label
    })
}
