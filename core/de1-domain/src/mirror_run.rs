//! A remote's copy of a recipe run on its hub (`recipes-unified.md` §4.3,
//! §7.1). A remote runs no recipe, but its history keeps copies of the
//! hub's shots, so it keeps the run they belong to as well:
//!
//! - **A shot's copy names its run and step** ([`mirror_shot_ref`]), read
//!   from the hub's run as the shot starts.
//! - **The run's record** ([`mirror_run_record`]) comes from the view the
//!   hub relays once the run has closed. That view stays in the snapshot
//!   until the next run closes, so a remote that was away still gets it.
//!
//! Both name the run by an id of this device's own ([`mirror_run_id`]), as a
//! shot's copy has: the record says less than the hub's, so merging a
//! remote's backup into the hub must never put it in the hub's place.
//!
//! The record is marked `mirror` and is history only: nothing here debits a
//! bag, arms a recipe or reaches the hub. The recipe isn't relayed, so the
//! record keeps its id and name in its place, and the history leaves out
//! what each step asked.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::recipe::{RecipeEntry, StepKindName};
use crate::recipe_relay::{RecipeLastRun, recipe_relay_read};
use crate::recipe_run::end_reason;
use crate::recipe_view::{RecipeRunView, RunPhase, StepStatus, StepView};
use crate::run_record::{
    PartDetail, PartRecord, PartStatus, RunPart, RunRecord, RunRef, RunStatus,
};

/// A copy of one of the run's shots in this remote's history.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MirrorShot {
    /// The step it was pulled for, from its [`RunRef`].
    pub step_id: String,
    /// Its row's id here, not the hub's.
    pub shot_id: String,
}

const MIRROR_PREFIX: &str = "mirror:";

/// The id of a remote's copy of the hub's run `hub_run_id`: the same each
/// time, and never the hub's.
#[must_use]
pub fn mirror_run_id(hub_run_id: &str) -> String {
    format!("{MIRROR_PREFIX}{hub_run_id}")
}

/// `run_id` is a copy's id ([`mirror_run_id`]), not a run's of this device.
#[must_use]
pub fn is_mirror_run_id(run_id: &str) -> bool {
    run_id
        .strip_prefix(MIRROR_PREFIX)
        .is_some_and(|hub| !hub.trim().is_empty())
}

/// Whether a history row's `run` link is to a run of this device's own,
/// whose capture wrote the row: its recorded facts (bag, dose, yield, curve)
/// stay as they are, and only its annotations are edited (#1034). A copy of a
/// hub's shot, and a row in no run, is edited as any shot.
#[must_use]
pub fn is_own_run(run: Option<&RunRef>) -> bool {
    run.is_some_and(|r| !is_mirror_run_id(&r.run_id))
}

/// The run (by its copy's id) and step a shot starting now on the hub is
/// for: the first Shot step still to do, as the hub counts it (§3.9). One
/// whose flow was lost is still to do. `None` when no run is open or it has
/// no such step.
#[must_use]
pub fn mirror_shot_ref(run: &RecipeRunView) -> Option<RunRef> {
    if !matches!(
        run.phase,
        RunPhase::Armed | RunPhase::Running | RunPhase::Paused
    ) {
        return None;
    }
    let i = run.steps.iter().position(|s| {
        s.kind == Some(StepKindName::Shot)
            && matches!(
                s.status,
                StepStatus::Pending | StepStatus::Current | StepStatus::Unconfirmed
            )
    })?;
    Some(RunRef {
        run_id: mirror_run_id(run.run_id.as_deref().filter(|id| !id.trim().is_empty())?),
        step_id: run.steps[i].id.clone(),
        step_no: u32::try_from(i + 1).ok()?,
        step_count: u32::try_from(run.steps.len()).ok()?,
    })
}

/// The record of the hub's closed run `last`, with this remote's copies of
/// its `shots` in the order they were pulled: a step's last one is its
/// result, as after a Redo on the hub.
///
/// `seen_at_ms` is this device's wall clock, for a hub that doesn't say when
/// the run ended.
///
/// The hub relays the same run again after every reconnect. With this
/// device's copy of it in `stored`, the result is that copy with the shot
/// links it lacked and the hub's step states, one version on: its times, and
/// whatever the person added or took out here, stay. Pass it whenever there
/// is one: a record made anew would drop them.
///
/// `None` when there is nothing to write: the view isn't a closed run's or
/// is of another run than `last` names, `stored` already says all of it, or
/// `stored` isn't this run's copy.
#[must_use]
pub fn mirror_run_record(
    last: &RecipeLastRun,
    shots: &[MirrorShot],
    seen_at_ms: u64,
    stored: Option<&RunRecord>,
) -> Option<RunRecord> {
    let view = &last.view;
    let status = match view.phase {
        RunPhase::Done => RunStatus::Complete,
        RunPhase::Ended => RunStatus::Partial,
        RunPhase::Armed
        | RunPhase::Running
        | RunPhase::Paused
        | RunPhase::Parked
        | RunPhase::Unknown => return None,
    };
    if last.id.trim().is_empty() || view.run_id.as_ref() != Some(&last.id) {
        return None;
    }
    if let Some(stored) = stored {
        return (stored.mirror && stored.id == mirror_run_id(&last.id))
            .then(|| filled_in(stored, &view.steps, shots))
            .flatten();
    }
    let ended = last.ended_at_ms.unwrap_or(seen_at_ms);
    let wall = |ms: u64| i64::try_from(ms).unwrap_or(i64::MAX);
    let parts: Vec<RunPart> = view.steps.iter().map(|s| part(s, shots)).collect();
    Some(RunRecord {
        id: mirror_run_id(&last.id),
        recipe_id: view.recipe_id.clone(),
        recipe_name: view.recipe_name.clone(),
        recipe: RecipeEntry::Opaque(json!({"id": view.recipe_id, "name": view.recipe_name})),
        drinker: None,
        started_at: wall(ended.saturating_sub(view.clock.elapsed_ms)),
        ended_at: Some(wall(ended)),
        end_reason: (status == RunStatus::Complete).then(|| end_reason::DONE.to_owned()),
        status,
        parts,
        summary_shot_id: None,
        resolved_brew: None,
        summary_brew_live: false,
        measured: Vec::new(),
        mirror: true,
        // The store keeps the later version: the one that knows more shots, a
        // redone step's second one too.
        updated_at: wall(ended.saturating_add(shots.len() as u64)),
        extra: Map::new(),
    })
}

/// `stored` with what the relay adds to it, or `None` when that is nothing.
fn filled_in(stored: &RunRecord, steps: &[StepView], shots: &[MirrorShot]) -> Option<RunRecord> {
    let mut record = stored.clone();
    for part in &mut record.parts {
        // A newer build's part is left as it is, and so is a step whose shot
        // the person took out of the recipe here.
        let RunPart::Known(part) = part else { continue };
        if part
            .extra
            .get("detachedShotId")
            .is_some_and(|v| !v.is_null())
        {
            continue;
        }
        let Some(step) = steps.iter().find(|s| s.id == part.step_id) else {
            continue;
        };
        part.status = part_status(step.status);
        if let PartDetail::Shot { shot_id, .. } = &mut part.detail {
            let copies = || shots.iter().filter(|s| s.step_id == step.id);
            // A link to a shot that isn't among them is not the relay's.
            let ours = shot_id
                .as_ref()
                .is_none_or(|id| copies().any(|s| s.shot_id == *id));
            if ours && let Some(result) = copies().next_back() {
                *shot_id = Some(result.shot_id.clone());
            }
        }
    }
    if record == *stored {
        return None;
    }
    record.updated_at = stored.updated_at.checked_add(1)?;
    Some(record)
}

fn part_status(status: StepStatus) -> PartStatus {
    match status {
        StepStatus::Done => PartStatus::Done,
        StepStatus::Redone => PartStatus::Redone,
        StepStatus::Skipped => PartStatus::Skipped,
        StepStatus::Unconfirmed => PartStatus::Unconfirmed,
        StepStatus::Pending | StepStatus::Current | StepStatus::NotRun => PartStatus::NotRun,
    }
}

fn part(step: &StepView, shots: &[MirrorShot]) -> RunPart {
    let detail = match step.kind {
        Some(StepKindName::Shot) => PartDetail::Shot {
            shot_id: shots
                .iter()
                .rfind(|s| s.step_id == step.id)
                .map(|s| s.shot_id.clone()),
            previous_profile: false,
        },
        Some(StepKindName::Steam) => PartDetail::Steam {
            target_g: None,
            weighed_g: None,
            set_s: None,
            ran_s: None,
            time_source: None,
            milk: None,
            finish_c: None,
            finish_measured_c: None,
            vessel_id: None,
        },
        Some(StepKindName::Water) => PartDetail::Water {
            asked_g: None,
            basis: None,
            measured_g: None,
            source: None,
            temp_c: None,
        },
        // A hand step, or one made on a newer Crema: its words.
        _ => PartDetail::Manual {
            title: Some(step.label.clone()),
            target: None,
            reached_g: None,
            took_s: None,
        },
    };
    RunPart::Known(PartRecord {
        step_id: step.id.clone(),
        status: part_status(step.status),
        measured: Vec::new(),
        detail,
        extra: Map::new(),
    })
}

/// [`mirror_shot_ref`] over JSON: the hub's recipe fields as received
/// (`{ recipeRun }`) in, a [`RunRef`] or `null` out.
///
/// # Errors
/// The input isn't JSON.
pub fn mirror_shot_ref_json(input_json: &str) -> Result<String, String> {
    let fields: Value = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    let run = recipe_relay_read(&fields).recipe_run;
    to_json(&run.as_ref().and_then(mirror_shot_ref))
}

/// [`is_own_run`] over JSON: `{ run }`, the row's link as stored, in; a
/// boolean out. A link that doesn't read is none ([`RunRef::from_value`]).
///
/// # Errors
/// The input isn't JSON.
pub fn is_own_run_json(input_json: &str) -> Result<String, String> {
    let input: Value = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    let run = input.get("run").and_then(RunRef::from_value);
    to_json(&is_own_run(run.as_ref()))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Input {
    last_run: Value,
    shots: Vec<MirrorShot>,
    seen_at_ms: u64,
    #[serde(default)]
    stored: Option<Value>,
}

/// [`mirror_run_record`] over JSON: `{ lastRun, shots, seenAtMs, stored? }`,
/// `lastRun` as received and `stored` as the store holds it, in; the record
/// for the history store, or `null`, out.
///
/// # Errors
/// Malformed input. A `lastRun` or `stored` this build can't read is a
/// `null`.
pub fn mirror_run_record_json(input_json: &str) -> Result<String, String> {
    let i: Input = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    let stored = match i.stored.map(RunRecord::from_value) {
        None => None,
        Some(Ok(record)) => Some(record),
        Some(Err(_)) => return to_json(&None::<RunRecord>),
    };
    let last = recipe_relay_read(&json!({ "lastRun": i.last_run })).last_run;
    to_json(&last.and_then(|l| mirror_run_record(&l, &i.shots, i.seen_at_ms, stored.as_ref())))
}

fn to_json(v: &impl Serialize) -> Result<String, String> {
    serde_json::to_string(v).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        RecipeDoc, RecipeRun, RunAction, RunActionKind, RunArm, RunDetailRecipe, RunEvent, RunNow,
        ViewUnits, run_detail_view, run_row_view,
    };

    fn now(ms: u64) -> RunNow {
        RunNow {
            mono_ms: ms,
            wall_ms: 1_796_000_000_000 + ms,
        }
    }

    /// A run on the hub: the first hand step done, the rest as `then` says.
    /// Its own record, and the last run it relays.
    fn closed_on_the_hub(then: RunActionKind) -> (RunRecord, RecipeLastRun) {
        let doc = RecipeDoc::from_value(json!({
            "v": 1, "id": "recipe:d", "name": " Example drink ", "createdAt": 1, "updatedAt": 1,
            "steps": [
                {"id": "s_grind001", "kind": "instruction", "text": "Grind"},
                {"id": "s_water001", "kind": "water", "amount": {"mode": "grams", "value": 100}},
                {"id": "s_shot0001", "kind": "shot", "profile": {"type": "profile", "id": "p", "name": "Example"}},
                {"id": "s_steam001", "kind": "steam", "milkG": 130}
            ]
        }))
        .unwrap();
        let mut run = RecipeRun::arm(doc, RunArm::default(), "run:one".into(), now(1_000));
        let mut at = 10_000;
        let mut closed = None;
        for action in [RunActionKind::Start, RunActionKind::Next, then, then, then] {
            let step_id = run
                .current_index()
                .map(|i| run.doc().steps[i].id.clone())
                .filter(|_| action != RunActionKind::Start);
            let act = RunAction {
                run_id: "run:one".into(),
                step_id,
                action,
            };
            closed = run.action(&act, now(at)).into_iter().find_map(|e| match e {
                RunEvent::Closed(c) => Some(c.record),
                _ => None,
            });
            if closed.is_some() {
                break;
            }
            at += 20_000;
        }
        let last = run.last_run().expect("a run that uses the DE1 is relayed");
        (closed.expect("closed"), (*last).clone())
    }

    /// What the remote can know is what the hub recorded: which recipe, when,
    /// how it ended and what became of each step. Under an id of its own: the
    /// store keeps the later version of an id, and the hub's record must stay.
    #[test]
    fn the_copy_agrees_with_the_hubs_own_record() {
        for (then, status) in [
            (RunActionKind::Skip, RunStatus::Complete),
            (RunActionKind::End, RunStatus::Partial),
        ] {
            let (hub, last) = closed_on_the_hub(then);
            assert_eq!(hub.status, status);
            // As it arrives: over the wire, through the remote's reader.
            let wire = json!({"lastRun": last, "shots": [], "seenAtMs": 5});
            let text = mirror_run_record_json(&wire.to_string()).unwrap();
            let copy = RunRecord::from_value(serde_json::from_str(&text).unwrap()).unwrap();
            assert!(copy.mirror && !hub.mirror);
            assert_eq!(
                (&copy.recipe_id, &copy.recipe_name, &copy.status),
                (&hub.recipe_id, &hub.recipe_name, &hub.status)
            );
            assert_eq!(copy.id, mirror_run_id(&hub.id));
            assert_ne!(copy.id, hub.id);
            assert_eq!(
                (copy.started_at, copy.ended_at),
                (hub.started_at, hub.ended_at)
            );
            let steps = |r: &RunRecord| -> Vec<_> {
                r.parts
                    .iter()
                    .map(|p| match p {
                        RunPart::Known(p) => (p.step_id.clone(), p.status),
                        RunPart::Unknown(v) => panic!("{v}"),
                    })
                    .collect()
            };
            assert_eq!(steps(&copy), steps(&hub));
        }
    }

    /// The store keeps the later `updated_at`, so a shot's copy that is
    /// stored after the record still gets in, a redone step's too.
    #[test]
    fn a_later_shot_makes_a_later_version() {
        let (_, last) = closed_on_the_hub(RunActionKind::Skip);
        let shot = |id: &str| MirrorShot {
            step_id: "s_shot0001".into(),
            shot_id: id.into(),
        };
        let at = |shots: &[MirrorShot]| mirror_run_record(&last, shots, 5, None).unwrap();
        let (none, one, two) = (at(&[]), at(&[shot("a")]), at(&[shot("a"), shot("b")]));
        assert!(none.updated_at < one.updated_at && one.updated_at < two.updated_at);
        assert_eq!(at(&[shot("a")]), one);
    }

    /// The hub's recipe isn't in this device's library, which says nothing
    /// about it: not that it was deleted, and there is nothing to make again.
    #[test]
    fn history_never_calls_the_hubs_recipe_deleted() {
        let (hub, last) = closed_on_the_hub(RunActionKind::Skip);
        let copy = mirror_run_record(&last, &[], 5, None).unwrap();
        let library: [RunDetailRecipe; 0] = [];
        let units = ViewUnits::default();
        let row = json!({"id": "shot-a"});
        for (run, says) in [(&hub, true), (&copy, false)] {
            let view = run_detail_view(run, &[], Some(&library), &units);
            assert_eq!(view.deleted, says);
            assert_eq!(view.make_again, None);
            let tags = run_row_view(&row, run, Some(&library), &units).tags;
            assert_eq!(tags.iter().any(|t| t.text == "recipe deleted"), says);
        }
    }

    fn shot(id: &str) -> MirrorShot {
        MirrorShot {
            step_id: "s_shot0001".into(),
            shot_id: id.into(),
        }
    }

    /// As the store keeps it: written out and read back.
    fn stored(record: &RunRecord) -> RunRecord {
        let text = serde_json::to_string(record).unwrap();
        RunRecord::from_value(serde_json::from_str(&text).unwrap()).unwrap()
    }

    /// The hub relays its last run until the next one closes, so a remote
    /// gets the same one again after every reconnect: it writes nothing,
    /// whatever its clock says now and whether or not the hub said when the
    /// run ended.
    #[test]
    fn the_same_run_again_changes_nothing() {
        let (_, mut last) = closed_on_the_hub(RunActionKind::Skip);
        for ended in [last.ended_at_ms, None] {
            last.ended_at_ms = ended;
            let copy = stored(&mirror_run_record(&last, &[shot("a")], 1_000, None).unwrap());
            for seen in [0, 1_000, 2_000_000] {
                for shots in [&[][..], &[shot("a")]] {
                    let again = mirror_run_record(&last, shots, seen, Some(&copy));
                    assert_eq!(again, None, "{ended:?} seen at {seen}");
                }
            }
        }
    }

    /// A copy of the shot that comes after the record: only its link is new.
    /// The times, and what the person added here, stay.
    #[test]
    fn a_shot_that_comes_late_adds_its_link_and_nothing_else() {
        let (_, mut last) = closed_on_the_hub(RunActionKind::Skip);
        last.ended_at_ms = None;
        let mut copy = serde_json::to_value(mirror_run_record(&last, &[], 9_000, None)).unwrap();
        copy["measured"] = json!([{"kind": "tds", "value": 9.1, "at": 1, "source": "manual"}]);
        copy["rating"] = json!(4);
        copy["parts"][0]["note"] = json!("Example note");
        copy["updatedAt"] = json!(70_000);
        let copy = RunRecord::from_value(copy).unwrap();
        // The clock went back meanwhile.
        let newer = mirror_run_record(&last, &[shot("a")], 10, Some(&copy)).unwrap();
        let mut want = serde_json::to_value(&copy).unwrap();
        want["parts"][2]["shotId"] = json!("a");
        want["updatedAt"] = json!(70_001);
        assert_eq!(serde_json::to_value(&newer).unwrap(), want);
        // The step's redo, whose copy came later still.
        let redone = mirror_run_record(&last, &[shot("a"), shot("b")], 10, Some(&newer)).unwrap();
        want["parts"][2]["shotId"] = json!("b");
        want["updatedAt"] = json!(70_002);
        assert_eq!(serde_json::to_value(&redone).unwrap(), want);
    }

    /// A link to a shot the caller doesn't list isn't the relay's to change.
    #[test]
    fn a_link_to_another_shot_stays() {
        let (_, last) = closed_on_the_hub(RunActionKind::Skip);
        let copy = mirror_run_record(&last, &[shot("a")], 5, None).unwrap();
        let again = mirror_run_record(&last, &[shot("b")], 5, Some(&copy));
        assert_eq!(again, None);
    }

    /// "Not part of this recipe" on the copy stays: the shot doesn't come
    /// back, nor does the step's state.
    #[test]
    fn a_detached_shot_stays_detached() {
        let (_, mut last) = closed_on_the_hub(RunActionKind::Skip);
        last.view.steps[2].status = StepStatus::Done;
        let copy = mirror_run_record(&last, &[shot("a")], 5, None).unwrap();
        let row = json!({"id": "a", "run": {
            "runId": copy.id, "stepId": "s_shot0001", "stepNo": 3, "stepCount": 4
        }});
        let record = serde_json::to_value(&copy).unwrap();
        let detached = crate::run_history::detach_run_shot(row, record, 50)
            .unwrap()
            .run;
        let detached = RunRecord::from_value(detached).unwrap();
        for shots in [&[shot("a")][..], &[shot("a"), shot("b")]] {
            let again = mirror_run_record(&last, shots, 9_000, Some(&detached));
            assert_eq!(again, None);
        }
    }

    /// What isn't this run's copy is never written over.
    #[test]
    fn only_its_own_copy_is_filled_in() {
        let (hub, last) = closed_on_the_hub(RunActionKind::Skip);
        let copy = mirror_run_record(&last, &[], 5, None).unwrap();
        let other = RunRecord {
            id: "mirror:run:two".into(),
            ..copy.clone()
        };
        let newest = RunRecord {
            updated_at: i64::MAX,
            ..copy
        };
        for record in [hub, other, newest] {
            let shots = [shot("a")];
            assert_eq!(mirror_run_record(&last, &shots, 5, Some(&record)), None);
        }
        // Nor is one this build can't read.
        let input = json!({"lastRun": last, "shots": [], "seenAtMs": 5, "stored": {"id": 3}});
        assert_eq!(mirror_run_record_json(&input.to_string()).unwrap(), "null");
    }

    /// The run in the view is the run the hub names.
    #[test]
    fn two_names_for_one_run_make_no_copy() {
        let (_, last) = closed_on_the_hub(RunActionKind::Skip);
        for id in [Some("run:two".to_owned()), None] {
            let mut other = last.clone();
            other.view.run_id = id;
            assert_eq!(mirror_run_record(&other, &[], 5, None), None);
        }
    }

    /// The copy's step is the one the hub itself counts the shot for, after
    /// a lost flow too: on the same run, at each turn of a two-shot recipe.
    #[test]
    fn the_copy_names_the_step_the_hub_counts_it_for() {
        let doc = RecipeDoc::from_value(json!({
            "v": 1, "id": "recipe:d", "name": "Example drink", "createdAt": 1, "updatedAt": 1,
            "steps": [
                {"id": "s_shot0001", "kind": "shot", "profile": {"type": "profile", "id": "p", "name": "Example"}},
                {"id": "s_grind001", "kind": "instruction", "text": "Grind"},
                {"id": "s_shot0002", "kind": "shot", "profile": {"type": "profile", "id": "p", "name": "Example"}}
            ]
        }))
        .unwrap();
        let mut run = RecipeRun::arm(doc, RunArm::default(), "run:one".into(), now(1_000));
        let mut steps = Vec::new();
        // The first flow is lost, the next one is its shot, then the second;
        // the fourth is the next cup's.
        for (i, lost) in [true, false, false, false].into_iter().enumerate() {
            let at = now(10_000 * (i as u64 + 1));
            let copy = mirror_shot_ref(&run.view(at));
            let (claim, _) = run.flow_started_claim(crate::MachineSession::Shot, at);
            let hub = claim.as_ref().map(|c| RunRef {
                run_id: mirror_run_id(&c.run_ref().run_id),
                ..c.run_ref().clone()
            });
            assert_eq!(copy, hub, "flow {i}");
            steps.push(hub.map(|r| r.step_id));
            let Some(claim) = claim else { continue };
            if lost {
                run.flow_lost_claimed(&claim, crate::MachineSession::Shot);
                assert_eq!(run.step_status(0), Some(StepStatus::Unconfirmed));
            } else {
                let end = crate::FlowEnd {
                    kind: crate::MachineSession::Shot,
                    id: format!("shot:{i}"),
                    kept: true,
                    ran_s: Some(30.0),
                    weighed_g: Some(36.0),
                    finish_measured_c: None,
                    steam_set: None,
                    previous_profile: false,
                    started_ms: at.wall_ms,
                };
                run.flow_ended_claimed(&claim, &end, now(10_000 * (i as u64 + 1) + 5_000));
            }
        }
        let want = [
            Some("s_shot0001"),
            Some("s_shot0001"),
            Some("s_shot0002"),
            Some("s_shot0001"),
        ];
        assert_eq!(steps.iter().map(Option::as_deref).collect::<Vec<_>>(), want);
    }
}
