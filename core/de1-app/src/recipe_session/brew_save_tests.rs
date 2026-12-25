//! Brew's Save on an armed recipe (settings-layering §2.9, #1390), through
//! the real cup, shot, Done and resume paths. The stored recipe is the
//! shell's: here a `RecipeDoc`.
use de1_domain::{
    CupField, CupViewRequest, QuickSaveRecipe, RecipeEntry, RunRecord, StepKind, YieldTarget,
};

use super::*;
use crate::recipe_session::RecipeHandChange;

const STEP: &str = "s_shot0001";
const SECOND: &str = "s_shot0002";

fn set(core: &mut CremaCore, field: CupField, value: f32) {
    let at = core.clock + ms(10);
    let wall = WALL0 + crate::duration_to_ms(at);
    let _ = core.set_cup_value(field, Some(value), at, wall);
}

/// One Shot step on profile A, prepared on the DE1, with the stored recipe.
fn one_shot() -> (CremaCore, RecipeDoc) {
    let mut core = synced(&profile("profile:daily"));
    let steps = json!([shot(STEP, "profile:a", 45.0)]);
    arm(&mut core, steps.clone(), &[(STEP, &profile("profile:a"))]);
    let _ = core.on_tick(1_000);
    let out = core.on_tick(2_000);
    let _ = ack(&mut core, &out, 2_100);
    while core.take_recipe_session_change().is_some() {}
    (core, doc(steps))
}

fn plan(core: &CremaCore, stored: &RecipeDoc) -> QuickSaveRecipe {
    core.recipe_quick_save(stored)
        .expect("the recipe's to save")
}

/// The shell stored `recipe`, and tells the core.
fn tell(
    core: &mut CremaCore,
    recipe: &RecipeDoc,
    plan: &QuickSaveRecipe,
    undo: bool,
) -> CoreOutput {
    while core.take_recipe_session_change().is_some() {}
    let profiles = recipe
        .steps
        .iter()
        .filter(|s| matches!(s.kind, StepKind::Shot(_)))
        .map(|s| (s.id.clone(), profile("profile:a")))
        .collect();
    let cup = serde_json::from_value(plan.cup.clone()).unwrap();
    let at = now(crate::duration_to_ms(core.clock) + 1);
    let facts = RecipeFacts::default();
    match core.recipe_saved(recipe.clone(), profiles, &facts, &cup, undo, at) {
        Ok(RecipeHandChange::Checkpoint { output, .. }) => output,
        other => panic!("{other:?}"),
    }
}

/// Save, as a tap on it does. The recipe as stored after it.
fn save(core: &mut CremaCore, stored: &RecipeDoc) -> (RecipeDoc, QuickSaveRecipe, CoreOutput) {
    let plan = plan(core, stored);
    assert!(plan.changed);
    let recipe = RecipeDoc::from_value(plan.doc.clone()).unwrap();
    let out = tell(core, &recipe, &plan, false);
    (recipe, plan, out)
}

fn yield_of(doc: &RecipeDoc, step: &str) -> Option<YieldTarget> {
    let step = doc.steps.iter().find(|s| s.id == step).unwrap();
    match &step.kind {
        StepKind::Shot(s) => s.yield_target.as_ref().map(|y| y.target),
        _ => None,
    }
}

/// The chip and the ready card's lines.
fn lines(core: &CremaCore) -> (Option<String>, Vec<String>) {
    let view = core.cup_view(&CupViewRequest {
        defaults: BrewDefaults::default(),
        grind: None,
        now_ms: WALL0 + crate::duration_to_ms(core.clock),
        tz_offset_min: 0,
        temp_unit: "C".into(),
        weight_unit: "g".into(),
    });
    (view.chip, view.lines.into_iter().map(|l| l.text).collect())
}

/// Pull the next shot, and what it closed, if it did.
fn pull(core: &mut CremaCore, at: u64) -> Option<RunRecord> {
    let _ = real_shot(core, at);
    let mut record = None;
    let mut look = |events: Vec<RunEvent>| {
        for event in events {
            if let RunEvent::Closed(closed) = event {
                record = Some(closed.record);
            }
        }
    };
    if let Some(shot) = core.take_recipe_captured_shot(Default::default()) {
        look(shot.events.clone());
    }
    while let Some(change) = core.take_recipe_session_change() {
        look(change.events);
    }
    let _ = core.on_tick(at + 13_000);
    let _ = core.on_tick(at + 14_000);
    record
}

/// The point of the feature: Save, make the cup, and the next one is the
/// recipe as saved, with nothing left over from the old number.
#[test]
fn the_next_cup_runs_the_saved_recipe() {
    let (mut core, stored) = one_shot();
    set(&mut core, CupField::Yield, 40.0);
    set(&mut core, CupField::Dose, 19.0);
    set(&mut core, CupField::BrewTemp, 94.3);
    set(&mut core, CupField::Preinf, 7.0);
    let before = desired(&core);
    let (recipe, _, out) = save(&mut core, &stored);
    assert_eq!(uploads(&out), 0, "the DE1 holds these already");
    assert_eq!(yield_of(&recipe, STEP), Some(YieldTarget::Grams(40.0)));
    let first = run_id(&core);
    let _ = pull(&mut core, 5_000);
    assert_ne!(run_id(&core), first);
    assert_eq!(phase(&core), RunPhase::Armed);
    let run = core.user_session.recipe_run.as_ref().unwrap();
    assert_eq!(run.doc(), &recipe);
    let after = desired(&core);
    assert_eq!(after.0, before.0);
    assert_eq!(after.1.dose, Some(19.0));
    assert_eq!(after.1.yield_g, Some(40.0));
    assert_eq!(after.1.preinf, Some(7.0));
    let (is, was) = (after.1.brew_temp.unwrap(), before.1.brew_temp.unwrap());
    assert!((is - was).abs() < 0.01, "{is} {was}");
    assert_eq!(stop_g(&core), 40.0);
    assert_eq!(lines(&core), (None, vec![]));
    assert_eq!(core.recipe_quick_save(&recipe), None);
}

/// This cup keeps the values until Done, with nothing left to reset.
#[test]
fn this_cup_keeps_the_values_and_reset_cannot_take_them_back() {
    let (mut core, stored) = one_shot();
    set(&mut core, CupField::Yield, 40.0);
    let _ = core.on_tick(4_000);
    let (_, _, out) = save(&mut core, &stored);
    assert!(out.events.iter().any(|e| matches!(e,
        Event::CupEnded { reason, .. } if *reason == de1_domain::CupEndReason::Saved)));
    assert_eq!(lines(&core), (None, vec![]));
    let _ = core.reset_cup(core.clock + ms(10));
    assert_eq!(stop_g(&core), 40.0);
    // A later change is this cup's again, and its reset goes to the saved one.
    set(&mut core, CupField::Yield, 42.0);
    assert_eq!(stop_g(&core), 42.0);
    let _ = core.reset_cup(core.clock + ms(10));
    assert_eq!(stop_g(&core), 40.0);
}

/// A shot runs: its stop doesn't move, and its record says what the recipe
/// asked for when the run began.
#[test]
fn a_save_during_the_shot_moves_no_target_and_not_the_record() {
    let (mut core, stored) = one_shot();
    set(&mut core, CupField::Yield, 40.0);
    let _ = core.on_notification(Source::De1State, &[4, 5], 5_000);
    let _ = core.on_notification(Source::De1ShotSample, &SAMPLE, 5_250);
    assert_eq!(phase(&core), RunPhase::Running);
    let (recipe, _, out) = save(&mut core, &stored);
    assert!(out.commands.is_empty(), "{:?}", out.commands);
    assert_eq!(stop_g(&core), 40.0);
    let run = core.user_session.recipe_run.as_ref().unwrap();
    assert_eq!(run.doc(), &stored, "the run's copy is frozen");
    let _ = core.on_notification(Source::De1State, &[2, 0], 17_000);
    let shot = core
        .take_recipe_captured_shot(Default::default())
        .expect("a capture");
    let record = shot
        .events
        .iter()
        .find_map(|e| match e {
            RunEvent::Closed(closed) => Some(closed.record.clone()),
            _ => None,
        })
        .expect("closed");
    let RecipeEntry::Doc(asked) = &record.recipe else {
        panic!("no recipe in the record");
    };
    assert_eq!(**asked, stored);
    let _ = core.on_tick(18_000);
    let run = core.user_session.recipe_run.as_ref().unwrap();
    assert_eq!(run.doc(), &recipe);
    assert_eq!(stop_g(&core), 40.0);
    assert_eq!(lines(&core).1, Vec::<String>::new());
}

/// Undo: the recipe's own number again, and the change this cup's again.
#[test]
fn undo_puts_the_cup_back_too() {
    let (mut core, stored) = one_shot();
    set(&mut core, CupField::Yield, 40.0);
    for running in [false, true] {
        if running {
            let _ = core.on_notification(Source::De1State, &[4, 5], 9_000);
            let _ = core.on_notification(Source::De1ShotSample, &SAMPLE, 9_250);
        }
        let (_, plan, _) = save(&mut core, &stored);
        let _ = tell(&mut core, &stored, &plan, true);
        assert_eq!(stop_g(&core), 40.0, "{running}");
        assert_eq!(lines(&core).0.as_deref(), Some("This cup \u{b7} 40 g"));
        let _ = core.set_cup_value(CupField::Yield, None, core.clock + ms(5), 0);
        assert_eq!(stop_g(&core), 45.0, "{running}");
        set(&mut core, CupField::Yield, 40.0);
    }
}

/// Undone after Done: the next cup is the old recipe, and the change was the
/// last cup's.
#[test]
fn undo_after_done_gives_the_next_cup_the_old_recipe() {
    let (mut core, stored) = one_shot();
    set(&mut core, CupField::Yield, 40.0);
    let (_, plan, _) = save(&mut core, &stored);
    let _ = pull(&mut core, 5_000);
    assert_eq!(stop_g(&core), 40.0);
    let _ = tell(&mut core, &stored, &plan, true);
    assert_eq!(stop_g(&core), 45.0);
    assert_eq!(lines(&core), (None, vec![]));
    let run = core.user_session.recipe_run.as_ref().unwrap();
    assert_eq!(run.doc(), &stored);
}

/// Two Shot steps on one profile: the value is the prepared one's.
#[test]
fn a_value_goes_to_the_shot_step_it_was_set_on() {
    let mut core = two_shots();
    let stored = doc(json!([
        shot(STEP, "profile:a", 45.0),
        shot(SECOND, "profile:a", 50.0)
    ]));
    let _ = pull(&mut core, 2_000);
    set(&mut core, CupField::Yield, 48.0);
    let (recipe, ..) = save(&mut core, &stored);
    assert_eq!(yield_of(&recipe, STEP), Some(YieldTarget::Grams(45.0)));
    assert_eq!(yield_of(&recipe, SECOND), Some(YieldTarget::Grams(48.0)));
    assert_eq!(stop_g(&core), 48.0);
    let _ = pull(&mut core, 20_000);
    assert_eq!(stop_g(&core), 45.0, "the next cup's first shot");
    let _ = pull(&mut core, 40_000);
    assert_eq!(stop_g(&core), 48.0, "and its second");
}

/// The last shot's change, not saved: the next cup begins on the first step,
/// so no line offers to save it there.
#[test]
fn the_done_line_never_offers_another_steps_change() {
    let mut core = two_shots();
    let _ = pull(&mut core, 2_000);
    set(&mut core, CupField::Yield, 48.0);
    let _ = pull(&mut core, 20_000);
    assert_eq!(lines(&core).1, Vec::<String>::new());

    let (mut core, _) = one_shot();
    set(&mut core, CupField::Yield, 40.0);
    let _ = pull(&mut core, 5_000);
    assert_eq!(lines(&core).1, ["Back to 45 g for next cup"]);
}

/// The recipe edited meanwhile: the edit stays, and a step that is gone or
/// runs another profile takes nothing.
#[test]
fn the_stored_recipe_keeps_its_own_edits() {
    let (mut core, _) = one_shot();
    set(&mut core, CupField::Yield, 40.0);
    let edited = doc(json!([shot(STEP, "profile:a", 45.0), water()]));
    let (recipe, ..) = save(&mut core, &edited);
    assert_eq!(recipe.steps.len(), 2);
    assert_eq!(yield_of(&recipe, STEP), Some(YieldTarget::Grams(40.0)));

    let (mut core, _) = one_shot();
    set(&mut core, CupField::Yield, 40.0);
    for steps in [json!([water()]), json!([shot(STEP, "profile:b", 45.0)])] {
        assert_eq!(core.recipe_quick_save(&doc(steps)), None);
    }
}

/// Weighed beans are this cup's: only a typed dose is saved, and it stays the
/// dose over an older weigh.
#[test]
fn a_weighed_dose_is_not_saved_and_a_typed_one_stays() {
    let (mut core, stored) = one_shot();
    weigh(&mut core, 18.4, 3_000);
    assert_eq!(core.recipe_quick_save(&stored), None);
    set(&mut core, CupField::Dose, 19.0);
    let _ = save(&mut core, &stored);
    assert_eq!(dose(&core), 19.0);
}

/// A built-in recipe can't be edited: Save does what it does without one.
#[test]
fn a_built_in_recipe_takes_no_save() {
    let mut core = synced(&profile("profile:daily"));
    let mut stored = doc(json!([shot(STEP, "profile:a", 45.0)]));
    stored.id = "builtin:stumptown-chemex".into();
    core.recipe_attributed_arm_with_profiles(
        stored.clone(),
        RunArm::default(),
        [(STEP.to_owned(), profile("profile:a"))].into(),
        &RecipeFacts::default(),
        &authority(),
        now(crate::duration_to_ms(core.clock) + 1),
    )
    .expect("armed");
    let _ = core.on_tick(1_000);
    let out = core.on_tick(2_000);
    let _ = ack(&mut core, &out, 2_100);
    set(&mut core, CupField::Yield, 40.0);
    assert_eq!(stop_g(&core), 40.0);
    assert_eq!(core.recipe_quick_save(&stored), None);
}

/// A restart after the Save, mid-cup: this cup and the next as saved.
#[test]
fn a_restart_keeps_the_save() {
    let (mut core, stored) = one_shot();
    set(&mut core, CupField::Yield, 40.0);
    let _ = core.on_notification(Source::De1State, &[4, 5], 5_000);
    let (recipe, ..) = save(&mut core, &stored);
    let (checkpoint, stamp) = saved(&core, 6_000);
    let mut next = fresh();
    next.recipe_resume_local(&checkpoint, &stamp, now(7_000))
        .unwrap();
    let run = next.user_session.recipe_run.as_ref().unwrap();
    assert_eq!((run.doc(), run.phase()), (&stored, RunPhase::Running));
    assert_eq!(
        yield_of(run.cup_doc(), STEP),
        Some(YieldTarget::Grams(40.0))
    );
    let step = run.view(now(7_000)).current.unwrap();
    while next.take_recipe_session_change().is_some() {}
    let done = RunAction {
        run_id: run_id(&next),
        step_id: Some(step),
        action: RunActionKind::MarkDone,
    };
    let evidence = RecipeCaptureGroupEvidence {
        run_id: done.run_id.clone(),
        stamp,
        has_linked_rows: false,
    };
    next.recipe_live_runner_action(done, now(8_000), None, Some(&evidence))
        .expect("done");
    let run = next.user_session.recipe_run.as_ref().unwrap();
    assert_eq!((run.doc(), run.phase()), (&recipe, RunPhase::Armed));
}
