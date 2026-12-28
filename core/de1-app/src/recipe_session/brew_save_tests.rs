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

/// A recipe of one Shot with nothing to save: its plan is still the recipe's
/// (#1500), so no Save goes to the profile.
fn saves_nothing(core: &CremaCore, stored: &RecipeDoc) {
    let plan = plan(core, stored);
    assert_eq!((plan.changed, plan.recipe_only), (false, Some(true)));
    assert_eq!(plan.doc, serde_json::to_value(stored).unwrap());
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
    tell_on(core, recipe, plan, undo, &profile("profile:a"))
}

/// The same, with `body` as every Shot step's profile.
fn tell_on(
    core: &mut CremaCore,
    recipe: &RecipeDoc,
    plan: &QuickSaveRecipe,
    undo: bool,
    body: &CremaProfile,
) -> CoreOutput {
    while core.take_recipe_session_change().is_some() {}
    let profiles = recipe
        .steps
        .iter()
        .filter(|s| matches!(s.kind, StepKind::Shot(_)))
        .map(|s| (s.id.clone(), body.clone()))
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
    saves_nothing(&core, &recipe);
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
        // Not once its shot was started (#1494).
        let now = if running { 40.0 } else { 45.0 };
        assert_eq!(stop_g(&core), now, "{running}");
        set(&mut core, CupField::Yield, 40.0);
    }
}

/// Undone after Done: the cup already armed runs on as it was, and the one
/// after it is the old recipe's.
#[test]
fn undo_after_done_is_for_the_cup_after_the_armed_one() {
    let (mut core, stored) = one_shot();
    set(&mut core, CupField::Yield, 40.0);
    let (_, plan, _) = save(&mut core, &stored);
    let _ = pull(&mut core, 5_000);
    assert_eq!(stop_g(&core), 40.0);
    let _ = tell(&mut core, &stored, &plan, true);
    assert_eq!(stop_g(&core), 40.0);
    let _ = pull(&mut core, 25_000);
    assert_eq!(stop_g(&core), 45.0);
    assert_eq!(lines(&core), (None, vec![]));
    let run = core.user_session.recipe_run.as_ref().unwrap();
    assert_eq!(run.doc(), &stored);
}

/// What this cup runs: the profile's fingerprint, the stop target and dose,
/// the grams and seconds on the runner, and what the DE1 is told of water and
/// steam.
fn runs(core: &CremaCore) -> Vec<String> {
    let view = core.recipe_run_view().unwrap();
    let steps: Vec<_> = (view.steps.iter())
        .map(|s| (s.primary.clone(), s.status))
        .collect();
    vec![
        format!("{:?}", core.profile_sync.desired_fingerprint()),
        format!("{:?} {}", core.effective_target_weight(), stop_g(core)),
        format!("{:?}", core.shot_dose_g()),
        format!("{:?}", core.recipe_shot_previews()),
        format!("{steps:?} {:?}", view.phase),
        format!("{:?}", core.desired_shot_settings()),
    ]
}

/// The shell sends the saved profile again: what the cup runs is worked out
/// anew, and nothing is uploaded.
fn re_sent(core: &mut CremaCore, profile: &CremaProfile, what: &str) {
    let at = core.clock + ms(10);
    let out = core.set_desired_profile_settling(Some(profile), &CupChanges::default(), at, false);
    assert_eq!(uploads(&out), 0, "{what}");
}

/// The rule: neither Save nor its Undo changes what this cup runs, in any
/// phase, and neither sends anything.
#[test]
fn a_save_and_its_undo_change_nothing_this_cup_runs() {
    let steps = || {
        json!([
            pour_over(),
            shot(STEP, "profile:a", 45.0),
            times_two(),
            shot(SECOND, "profile:a", 50.0),
            {"id": "s_steam001", "kind": "steam", "steamS": 40},
        ])
    };
    let a = two_part_preinfusion();
    for at in [
        "armed",
        "hand step",
        "starting",
        "shot",
        "between",
        "steam",
        "parked",
        "done",
    ] {
        let mut core = synced(&profile("profile:daily"));
        let _ = core.set_steam_hotwater_targets(&crate::SteamHotWaterTargets {
            steam_temp_c: 160.0,
            steam_timeout_s: 60.0,
            hot_water_temp_c: 80.0,
            hot_water: Default::default(),
        });
        arm(&mut core, steps(), &[(STEP, &a), (SECOND, &a)]);
        let _ = core.on_tick(1_000);
        let out = core.on_tick(2_000);
        let _ = ack(&mut core, &out, 2_100);
        let first_shot = |core: &mut CremaCore| {
            hand(core, RunActionKind::Start, 3_000);
            hand(core, RunActionKind::Next, 5_000);
            let _ = real_shot(core, 10_000);
            let _ = take_shot(core);
        };
        let to_steam = |core: &mut CremaCore| {
            first_shot(core);
            hand(core, RunActionKind::Skip, 30_000);
            let _ = real_shot(core, 40_000);
            let _ = take_shot(core);
        };
        match at {
            "hand step" => hand(&mut core, RunActionKind::Start, 3_000),
            "between" => first_shot(&mut core),
            "steam" => to_steam(&mut core),
            "done" => {
                to_steam(&mut core);
                hand(&mut core, RunActionKind::Skip, 60_000);
                assert!(core.recipe_run_view().unwrap().done.is_some());
            }
            _ => {}
        }
        if at == "parked" {
            let _ = core.on_notification(Source::De1State, &[0, 0], 3_000);
            let _ = core.on_notification(Source::De1State, &[2, 0], 4_000);
            assert_eq!(phase(&core), RunPhase::Parked);
            pick(&mut core, Some(&doc(steps())));
        }
        while core.take_recipe_session_change().is_some() {}
        let t = crate::duration_to_ms(core.clock) + 1_000;
        let _ = core.on_tick(t);
        for (field, value) in [
            (CupField::Yield, 40.0),
            (CupField::Dose, 19.0),
            (CupField::BrewTemp, 94.3),
            (CupField::Preinf, 5.0),
        ] {
            set(&mut core, field, value);
        }
        let seconds = Some(de1_domain::SteamSetTo::SteamS(25.0));
        let (run, t) = (run_id(&core), now(crate::duration_to_ms(core.clock)));
        let _ = core
            .recipe_set_steam_step(&run, "s_steam001", seconds, t)
            .unwrap_or_else(|e| panic!("{at}: {e:?}"));
        while core.take_recipe_session_change().is_some() {}
        let t = crate::duration_to_ms(core.clock) + 1_000;
        let out = core.on_tick(t);
        if uploads(&out) > 0 {
            let _ = ack(&mut core, &out, t);
        }
        match at {
            "starting" => {
                let (p, qc) = core.profile_sync.desired_profile().unwrap();
                let (p, qc) = (p.clone(), *qc);
                let _ = core.start_shot(&p, &qc, ms(t + 10));
                assert!(core.start_under_way());
            }
            "shot" => {
                let _ = core.on_notification(Source::De1State, &[4, 5], t + 10);
                let _ = core.on_notification(Source::De1ShotSample, &SAMPLE, t + 260);
                assert!(core.shot_started.is_some());
            }
            "steam" => {
                let _ = core.on_notification(Source::De1State, &[5, 7], t + 10);
            }
            _ => {}
        }
        let before = runs(&core);
        assert!(before[1].contains("40"), "{at}: {before:?}");
        let stored = doc(steps());
        let (_, plan, out) = save(&mut core, &stored);
        assert!(
            plan.cup["steam"][0].is_object() && plan.cup["shot"].is_array(),
            "{at}"
        );
        assert_eq!(runs(&core), before, "{at}: saved");
        assert!(out.commands.is_empty(), "{at}: {:?}", out.commands);
        let tick = |core: &mut CremaCore| {
            let t = crate::duration_to_ms(core.clock) + 200;
            uploads(&core.on_tick(t))
        };
        assert_eq!(tick(&mut core), 0, "{at}: saved");
        re_sent(&mut core, &a, at);
        assert_eq!(runs(&core), before, "{at}: saved, worked out anew");
        let out = tell(&mut core, &stored, &plan, true);
        assert_eq!(runs(&core), before, "{at}: undone");
        assert!(out.commands.is_empty(), "{at}: {:?}", out.commands);
        assert_eq!(tick(&mut core), 0, "{at}: undone");
        re_sent(&mut core, &a, at);
        assert_eq!(runs(&core), before, "{at}: undone, worked out anew");
    }
}

/// `profile:a` with two pre-infusion steps, of 2 and 4 s.
fn two_part_preinfusion() -> CremaProfile {
    let mut p = profile("profile:a");
    let mut second = p.segments[0].clone();
    p.segments[0].time = 2.0;
    second.time = 4.0;
    p.segments.insert(1, second);
    p.preinfuse_step_count = 2;
    p
}

/// The shot began, or another dial turned, between Save and Undo: the recipe
/// has its number back, and this cup finishes as it is.
#[test]
fn a_late_undo_leaves_this_cup_as_it_is() {
    for shot_began in [true, false] {
        let (mut core, stored) = one_shot();
        set(&mut core, CupField::Yield, 40.0);
        let (_, plan, _) = save(&mut core, &stored);
        if shot_began {
            let _ = core.on_notification(Source::De1State, &[4, 5], 5_000);
            let _ = core.on_notification(Source::De1ShotSample, &SAMPLE, 5_250);
        } else {
            set(&mut core, CupField::BrewTemp, 94.3);
        }
        let before = runs(&core);
        let out = tell(&mut core, &stored, &plan, true);
        assert_eq!(runs(&core), before, "{shot_began}");
        let resent = core.set_desired_profile_settling(
            Some(&profile("profile:a")),
            &CupChanges::default(),
            core.clock + ms(10),
            true,
        );
        assert!(resent.commands.is_empty());
        assert_eq!(runs(&core), before, "{shot_began}: worked out anew");
        assert_eq!(stop_g(&core), 40.0);
        let set_here = CupChanges {
            brew_temp: (!shot_began).then_some(94.3),
            ..CupChanges::default()
        };
        assert_eq!(core.user_session.cup.changes, set_here);
        assert!(out.commands.is_empty());
        let end = if shot_began { 17_000 } else { 30_000 };
        if !shot_began {
            let _ = core.on_notification(Source::De1State, &[4, 5], 18_000);
            let _ = core.on_notification(Source::De1ShotSample, &SAMPLE, 18_250);
        }
        let _ = core.on_notification(Source::De1State, &[2, 0], end);
        let _ = take_shot(&mut core);
        let _ = core.on_tick(end + 1_000);
        assert_eq!(phase(&core), RunPhase::Armed);
        assert_eq!(stop_g(&core), 45.0, "the next cup, {shot_began}");
    }
}

/// The armed recipe was edited in the library: a Save of the temperature
/// doesn't bring that edit into this cup. The next one has both.
#[test]
fn a_save_brings_no_library_edit_into_this_cup() {
    let (mut core, _) = one_shot();
    let edited = doc(json!([water(), shot(STEP, "profile:a", 60.0)]));
    set(&mut core, CupField::BrewTemp, 94.3);
    let before = runs(&core);
    let (recipe, _, out) = save(&mut core, &edited);
    assert_eq!(runs(&core), before);
    assert_eq!(stop_g(&core), 45.0);
    assert!(out.commands.is_empty());
    assert_eq!(yield_of(&recipe, STEP), Some(YieldTarget::Grams(60.0)));
    let _ = pull(&mut core, 5_000);
    assert_eq!(stop_g(&core), 60.0);
    let temp = desired(&core).1.brew_temp.unwrap();
    assert!((temp - 94.3).abs() < 0.01, "{temp}");
}

/// Pre-infusion steps of 2 and 4 s that the recipe turns off, dialled to 6 s:
/// 3 + 3 s before the Save, and after it, with nothing uploaded.
#[test]
fn saved_pre_infusion_keeps_the_steps_as_they_ran() {
    let a = two_part_preinfusion();
    let mut core = synced(&profile("profile:daily"));
    let mut step = shot(STEP, "profile:a", 45.0);
    step["preinfS"] = json!(0);
    let steps = json!([step]);
    arm(&mut core, steps.clone(), &[(STEP, &a)]);
    let _ = core.on_tick(1_000);
    set(&mut core, CupField::Preinf, 6.0);
    let out = core.on_tick(2_000);
    let _ = ack(&mut core, &out, 2_100);
    let times = |core: &CremaCore| {
        let (p, qc) = core.profile_sync.desired_profile().unwrap();
        let e = de1_domain::effective_crema_profile(p, qc);
        (e.segments[0].time, e.segments[1].time)
    };
    assert_eq!(times(&core), (3.0, 3.0));
    let _ = save(&mut core, &doc(steps));
    assert_eq!(times(&core), (3.0, 3.0));
    assert_eq!(uploads(&core.on_tick(4_000)), 0);
}

/// Hot water x the shot is one number: the runner's is what the DE1 is told.
#[test]
fn water_by_the_shot_follows_the_saved_yield() {
    let mut core = synced(&profile("profile:daily"));
    let steps = json!([shot(STEP, "profile:a", 45.0), times_two()]);
    arm(&mut core, steps.clone(), &[(STEP, &profile("profile:a"))]);
    let _ = core.on_tick(1_000);
    set(&mut core, CupField::Yield, 40.0);
    let _ = save(&mut core, &doc(steps));
    let water = |core: &CremaCore| shown(core).1;
    assert_eq!(water(&core), "\u{d7} 2 the shot \u{b7} 80 g");
    // A later change moves it, and its reset goes to the saved number.
    set(&mut core, CupField::Yield, 45.0);
    assert_eq!(water(&core), "\u{d7} 2 the shot \u{b7} 90 g");
    let _ = core.reset_cup(core.clock + ms(10));
    let _ = real_shot(&mut core, 5_000);
    let _ = take_shot(&mut core);
    let (_, water, told) = shown(&core);
    assert_eq!(water, "\u{d7} 2 the shot \u{b7} 80 g");
    assert_eq!(told, Some(80.0));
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
    assert_eq!(lines(&core).1, ["Back to 20 g \u{2192} 45 g for next cup"]);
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
    assert_eq!(core.recipe_quick_save(&doc(json!([water()]))), None);
    saves_nothing(&core, &doc(json!([shot(STEP, "profile:b", 45.0)])));
}

/// Weighed beans are this cup's: only a typed dose is saved, and it stays the
/// dose over an older weigh.
#[test]
fn a_weighed_dose_is_not_saved_and_a_typed_one_stays() {
    let (mut core, stored) = one_shot();
    weigh(&mut core, 18.4, 3_000);
    saves_nothing(&core, &stored);
    set(&mut core, CupField::Dose, 19.0);
    let _ = save(&mut core, &stored);
    assert_eq!(dose(&core), 19.0);
    let shows = |core: &CremaCore| core.resolved_cup(&BrewDefaults::default()).dose.value;
    assert_eq!(shows(&core), 19.0);
    // Beans weighed since are newer.
    weigh(&mut core, 18.7, 9_000);
    assert_eq!((dose(&core), shows(&core)), (18.7, 18.7));
}

/// Beans weighed for a big hand brew (#1216) aren't the shot's: a dose typed
/// before or since is saved, and its place among them stays once it is the
/// recipe's.
#[test]
fn a_save_leaves_a_big_brews_beans_as_they_were() {
    for typed_since in [false, true] {
        let mut core = synced(&profile("profile:daily"));
        let mut step = shot(STEP, "profile:a", 45.0);
        step["doseG"] = json!(18);
        let stored = RecipeDoc::from_value(json!({
            "v": 1, "id": "recipe:t", "name": "Test", "createdAt": 1, "updatedAt": 1,
            "brew": {"method": "pourover", "doseG": 32, "water": {"mode": "ratio", "value": 16}},
            "steps": [
                pour_over(),
                step,
            ]
        }))
        .unwrap();
        core.recipe_attributed_arm_with_profiles(
            stored.clone(),
            RunArm::default(),
            BTreeMap::from([(STEP.to_owned(), profile("profile:a"))]),
            &RecipeFacts::default(),
            &authority(),
            now(100),
        )
        .expect("armed");
        let _ = core.on_tick(1_000);
        let out = core.on_tick(2_000);
        let _ = ack(&mut core, &out, 2_100);
        assert!(core.connect_dose_scale("BOOKOO_SC", &[]).is_some());
        if !typed_since {
            set(&mut core, CupField::Dose, 20.0);
        }
        for i in 0..=12 {
            let beans = crate::scale_trust_tests::bookoo(31.0);
            let _ = core.on_notification(Source::DoseScaleWeight, &beans, 3_000 + i * 100);
        }
        if typed_since {
            set(&mut core, CupField::Dose, 20.0);
        }
        let has = |core: &CremaCore| (dose(core), core.run_brew_dose(), core.dose_follow().status);
        let before = has(&core);
        // Typed since or not: that dose is the shot's (#1494).
        let beans = (
            20.0,
            Some(de1_domain::BrewDose::weighed(31.0)),
            crate::DoseFollowStatus::Captured,
        );
        assert_eq!(before, beans);
        let (recipe, plan, _) = save(&mut core, &stored);
        let wrote = recipe.steps.iter().find_map(|s| match &s.kind {
            StepKind::Shot(s) => Some(s.dose_g),
            _ => None,
        });
        assert_eq!(wrote, Some(Some(20.0)), "typed since {typed_since}");
        assert_eq!(recipe.brew, stored.brew, "the brew's own dose");
        assert_eq!(has(&core), before, "saved, typed since {typed_since}");
        let _ = tell(&mut core, &stored, &plan, true);
        assert_eq!(has(&core), before, "undone, typed since {typed_since}");
    }
}

/// A built-in drink isn't written: Save asks for a name and stores this cup's
/// values in the person's own copy, with the profile the drink ran (#1488).
#[test]
fn a_built_in_drinks_save_is_a_copy() {
    let mut core = synced(&profile("profile:daily"));
    let mut stored = doc(json!([shot(STEP, "profile:a", 45.0)]));
    stored.id = "builtin:drink-espresso".into();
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
    let plan = plan(&core, &stored);
    assert!(plan.copy && plan.changed);
    let copy = RecipeDoc::from_value(plan.doc).unwrap();
    assert_eq!(yield_of(&copy, STEP), Some(YieldTarget::Grams(40.0)));
    assert!(matches!(&copy.steps[0].kind, StepKind::Shot(s)
        if matches!(&s.profile, de1_domain::ProfileChoice::Profile { id, .. } if id == "profile:a")));
}

/// The general plan with a custom profile on Brew, this cup's values and what
/// the core gave for the recipe: as a shell asks it.
fn save_plan(
    core: &CremaCore,
    stored: &RecipeDoc,
    to_profile: Option<bool>,
) -> de1_domain::QuickSavePlan {
    de1_domain::quick_save_plan(&de1_domain::QuickSaveInput {
        profile: Some(de1_domain::QuickSaveProfile {
            id: "profile:a".into(),
            name: "Example".into(),
            kind: de1_domain::QuickSaveProfileKind::Custom,
        }),
        recipe_overrides: core.user_session.cup.changes,
        recipe: core.recipe_quick_save(stored),
        to_profile,
        ..Default::default()
    })
}

/// The recipe picked on Brew, or none.
fn pick(core: &mut CremaCore, stored: Option<&RecipeDoc>) {
    let json = stored.map(|d| serde_json::to_string(d).unwrap());
    let _ = core
        .set_picked_recipe_json(json.as_deref(), None, 100)
        .unwrap();
}

/// A drink's Shot, as the library has it with `profile_id` on Brew.
fn drink(profile_id: &str) -> RecipeDoc {
    let mut stored = doc(json!([shot(STEP, profile_id, 45.0)]));
    stored.id = "builtin:drink-espresso".into();
    stored
}

/// With a built-in drink on Brew, Save is a named copy of it with this cup's
/// values, armed or only picked, and never writes the profile (#1488).
#[test]
fn save_with_a_built_in_drink_never_writes_the_profile() {
    let copies = |core: &CremaCore, stored: &RecipeDoc, profile_id: &str| {
        for to_profile in [None, Some(true)] {
            let plan = save_plan(core, stored, to_profile);
            assert!(plan.enabled && plan.needs_name && !plan.writes_recipe);
            assert_eq!(plan.offers_save_to_profile, None);
            assert_eq!(plan.copy_name_seed, format!("{} (copy)", stored.name));
            let copy = RecipeDoc::from_value(plan.recipe.unwrap().doc).unwrap();
            assert_eq!(yield_of(&copy, STEP), Some(YieldTarget::Grams(40.0)));
            assert!(matches!(&copy.steps[0].kind, StepKind::Shot(s)
                if matches!(&s.profile, de1_domain::ProfileChoice::Profile { id, .. } if id == profile_id)));
        }
    };
    // Picked, not armed.
    let stored = drink("profile:a");
    let mut core = synced(&profile("profile:a"));
    set(&mut core, CupField::Yield, 40.0);
    assert!(save_plan(&core, &stored, None).writes_recipe, "no recipe");
    pick(&mut core, Some(&stored));
    copies(&core, &stored, "profile:a");
    let records = [serde_json::to_value(&stored).unwrap()];
    let hub = core.recipe_relay_fields(&records).recipe_save;
    assert!(
        hub.is_some_and(|s| s.copy && s.changed),
        "a remote hears it"
    );
    // The bag links another: the values are on a profile the drink won't run.
    let linked = drink("profile:b");
    pick(&mut core, Some(&linked));
    let plan = save_plan(&core, &linked, None);
    assert!(!plan.enabled && !plan.writes_recipe);
    // Back on the profile, Save is its own again.
    pick(&mut core, None);
    assert!(save_plan(&core, &stored, None).writes_recipe);

    // Armed: the copy keeps the profile the run took, whatever the bag links.
    let mut core = synced(&profile("profile:daily"));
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
    copies(&core, &stored, "profile:a");
    copies(&core, &linked, "profile:a");
}

/// So is one with no Shot: this cup's values are the selected profile's, and
/// Save writes neither them nor the profile.
#[test]
fn save_with_a_built_in_drink_without_a_shot_never_writes_the_profile() {
    let mut stored = doc(json!([{"id": "s_steam001", "kind": "steam", "steamS": 40}]));
    stored.id = "builtin:drink-babyccino".into();
    let mut core = synced(&profile("profile:a"));
    set(&mut core, CupField::Yield, 40.0);
    pick(&mut core, Some(&stored));
    for to_profile in [None, Some(true)] {
        let plan = save_plan(&core, &stored, to_profile);
        assert!(!plan.enabled && !plan.writes_recipe, "{plan:?}");
    }
    // The grind is the bag's, and is saved to it.
    let input = de1_domain::QuickSaveInput {
        bag: Some(de1_domain::Bean::new(
            "bean:1".into(),
            "Example".into(),
            100,
        )),
        recipe: core.recipe_quick_save(&stored),
        brew_grind: Some("2.5".into()),
        ..Default::default()
    };
    let plan = de1_domain::quick_save_plan(&input);
    assert!(plan.enabled && plan.includes_grind && !plan.needs_name);
}

/// A copy saved while the drink isn't finished leaves the drink on Brew; one
/// saved before it starts is picked.
#[test]
fn a_copy_saved_during_a_drink_leaves_it_running() {
    let mut stored = doc(json!([
        {"id": "s_note0001", "kind": "instruction", "text": "Example"},
        shot(STEP, "profile:a", 45.0),
    ]));
    stored.id = "builtin:drink-espresso".into();
    let mut core = synced(&profile("profile:daily"));
    core.recipe_attributed_arm_with_profiles(
        stored.clone(),
        RunArm::default(),
        [(STEP.to_owned(), profile("profile:a"))].into(),
        &RecipeFacts::default(),
        &authority(),
        now(100),
    )
    .expect("armed");
    let _ = core.on_tick(1_000);
    set(&mut core, CupField::Yield, 40.0);
    let armed = save_plan(&core, &stored, None);
    assert!(armed.needs_name && armed.activate_copy && armed.copy_load_note.is_none());
    hand(&mut core, RunActionKind::Start, 3_000);
    set(&mut core, CupField::Yield, 40.0);
    let going = save_plan(&core, &stored, None);
    assert!(going.needs_name && !going.activate_copy);
    assert!(going.copy_load_note.is_some());
}

/// A parked run is Save's only while its recipe is the one selected.
#[test]
fn a_parked_run_takes_no_save_from_another_pick() {
    for built_in in [false, true] {
        let mut stored = doc(json!([shot(STEP, "profile:a", 45.0)]));
        if built_in {
            stored = drink("profile:a");
        }
        let mut core = synced(&profile("profile:daily"));
        core.recipe_attributed_arm_with_profiles(
            stored.clone(),
            RunArm::default(),
            [(STEP.to_owned(), profile("profile:a"))].into(),
            &RecipeFacts::default(),
            &authority(),
            now(100),
        )
        .expect("armed");
        let _ = core.on_tick(1_000);
        let _ = core.on_notification(Source::De1State, &[0, 0], 3_000);
        let _ = core.on_notification(Source::De1State, &[2, 0], 4_000);
        assert_eq!(phase(&core), RunPhase::Parked);
        set(&mut core, CupField::Yield, 40.0);
        let mut other = doc(json!([water()]));
        other.id = "recipe:other".into();
        for picked in [None, Some(&other)] {
            pick(&mut core, picked);
            assert_eq!(core.recipe_quick_save(&stored), None);
            let records = [&stored, &other].map(|d| serde_json::to_value(d).unwrap());
            assert_eq!(core.recipe_relay_fields(&records).recipe_save, None);
        }
        pick(&mut core, Some(&stored));
        assert!(core.recipe_quick_save(&stored).unwrap().changed);
    }
}

/// A hub sends its stored rows, which hold no built-in: a remote still hears
/// that a built-in's Save is a copy to name, picked or armed.
#[test]
fn a_remote_hears_of_a_built_ins_copy_from_stored_rows_only() {
    let own = [serde_json::to_value(doc(json!([water()]))).unwrap()];
    let stored = drink("profile:a");
    let mut core = synced(&profile("profile:a"));
    set(&mut core, CupField::Yield, 40.0);
    pick(&mut core, Some(&stored));
    let target = Some(de1_domain::RecipeSaveTarget {
        name: stored.name.clone(),
        changed: true,
        copy: true,
        recipe_only: Some(true),
    });
    assert_eq!(core.recipe_relay_fields(&own).recipe_save, target);
    core.recipe_attributed_arm_with_profiles(
        stored,
        RunArm::default(),
        [(STEP.to_owned(), profile("profile:a"))].into(),
        &RecipeFacts::default(),
        &authority(),
        now(1_000),
    )
    .expect("armed");
    let _ = core.on_tick(2_000);
    set(&mut core, CupField::Yield, 40.0);
    assert_eq!(core.recipe_relay_fields(&own).recipe_save, target);
}

/// A remote's Save button knows it is the recipe's, and whether there is
/// something to save.
#[test]
fn a_remote_hears_where_save_writes() {
    let (mut core, stored) = one_shot();
    let library = |doc: &RecipeDoc| [serde_json::to_value(doc).unwrap()];
    let names = |core: &mut CremaCore, doc| core.recipe_relay_fields(&library(doc)).recipe_save;
    let target = |changed| {
        Some(de1_domain::RecipeSaveTarget {
            name: stored.name.clone(),
            changed,
            copy: false,
            recipe_only: Some(true),
        })
    };
    assert_eq!(names(&mut core, &stored), target(false));
    set(&mut core, CupField::Yield, 40.0);
    assert_eq!(names(&mut core, &stored), target(true));
    let (recipe, ..) = save(&mut core, &stored);
    assert_eq!(names(&mut core, &recipe), target(false));
}

/// Parked and armed again it is the same cup, and it runs on as saved.
#[test]
fn a_parked_cup_armed_again_keeps_the_values() {
    let (mut core, stored) = one_shot();
    set(&mut core, CupField::Yield, 40.0);
    let edited = doc(json!([shot(STEP, "profile:a", 45.0), water()]));
    let (recipe, ..) = save(&mut core, &edited);
    let again = |core: &mut CremaCore| {
        let at = now(crate::duration_to_ms(core.clock) + 500);
        core.change_recipe_run(|run| run.arm_again(at));
        let _ = core.on_tick(at.mono_ms);
        core.user_session.recipe_run.as_ref().unwrap().doc().clone()
    };
    let _ = core.on_notification(Source::De1State, &[0, 0], 3_000);
    let _ = core.on_notification(Source::De1State, &[2, 0], 4_000);
    assert_eq!(phase(&core), RunPhase::Parked);
    assert_eq!(again(&mut core), stored);
    re_sent(&mut core, &profile("profile:a"), "armed again");
    assert_eq!(stop_g(&core), 40.0);
    // The next cup is the saved recipe all the same.
    let _ = pull(&mut core, 5_000);
    let run = core.user_session.recipe_run.as_ref().unwrap();
    assert_eq!(run.doc(), &recipe);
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
    assert_eq!(run.saved_shot(STEP).unwrap().changes.yield_g, Some(40.0));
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

/// `id`, whose first step ends at `g`.
fn with_exit(id: &str, g: f32) -> CremaProfile {
    let mut p = profile(id);
    p.segments[0].weight = Some(g);
    p
}

fn exits(p: &CremaProfile) -> Vec<Option<f32>> {
    let exits = de1_domain::StepWeightExit::for_profile(&de1_domain::to_wire(p));
    exits.weights().to_vec()
}

/// A profile sent from before the recipe leaves this cup what Save made the
/// recipe's (#1396).
#[test]
fn an_older_profile_sent_after_a_save_changes_nothing_this_cup_runs() {
    let (mut core, stored) = one_shot();
    set(&mut core, CupField::Yield, 40.0);
    let _ = core.on_tick(4_000);
    let _ = save(&mut core, &stored);
    let before = runs(&core);
    for (sent, at) in [(Some(profile("profile:daily")), 5_000), (None, 6_000)] {
        let out = send(&mut core, sent.as_ref(), at);
        assert_eq!(super::stored(&out).len(), 1);
        assert_eq!(runs(&core), before);
    }
}

/// The next cup is armed with the profile's body as it is in the library now:
/// its step exits too.
#[test]
fn the_next_cup_has_the_saved_recipes_step_exits() {
    let (mut core, stored) = one_shot();
    set(&mut core, CupField::Yield, 40.0);
    let plan = plan(&core, &stored);
    let recipe = RecipeDoc::from_value(plan.doc.clone()).unwrap();
    let edited = with_exit("profile:a", 4.0);
    let _ = tell_on(&mut core, &recipe, &plan, false, &edited);
    assert_eq!(core.active_step_weights(), exits(&profile("profile:a")));
    let _ = pull(&mut core, 5_000);
    assert_eq!(core.active_step_weights(), exits(&edited));
    assert_eq!(stop_g(&core), 40.0);
}

/// The saved recipe's step runs another profile, or is gone: the last one's
/// values come off its own body, and the shell stores what the run has now.
#[test]
fn a_saved_recipe_without_the_prepared_step_takes_its_values_off() {
    let b = with_exit("profile:b", 4.0);
    for (steps, on) in [
        (json!([shot(STEP, "profile:b", 50.0)]), Some(&b)),
        (json!([shot(STEP, "profile:b", b.yield_out)]), Some(&b)),
        (json!([water()]), None),
    ] {
        let (mut core, stored) = one_shot();
        set(&mut core, CupField::Yield, 40.0);
        let plan = plan(&core, &stored);
        let _ = tell_on(&mut core, &doc(steps.clone()), &plan, false, &b);
        assert_eq!(stop_g(&core), 40.0, "this cup");
        let _ = real_shot(&mut core, 5_000);
        let mut told: Vec<_> = Vec::new();
        let _ = core.take_recipe_captured_shot(Default::default());
        for at in [18_000, 19_000] {
            told.extend(super::stored(&core.on_tick(at)));
        }
        assert_eq!(phase(&core), RunPhase::Armed);
        let ids: Vec<_> = told.iter().map(|s| s.active_profile_id.clone()).collect();
        if let Some(b) = on {
            assert_eq!(ids, [Some(b.id.clone())], "{steps}");
            assert_eq!(desired(&core).0, b.id);
            assert_eq!(core.active_step_weights(), exits(b));
        } else {
            assert!(ids.is_empty(), "{ids:?}");
            assert_eq!(
                desired(&core),
                ("profile:a".into(), CupChanges::default()),
                "its own values again"
            );
        }
    }
}

/// The recipe's profile edited meanwhile: once the recipe is left, the edit
/// is what the DE1 gets, with the edit's step exits.
#[test]
fn an_edit_sent_during_the_recipe_brings_its_step_exits_once_it_is_left() {
    let (mut core, _) = one_shot();
    let edited = with_exit("profile:a", 4.0);
    core.set_active_profile(Some(&de1_domain::to_wire(&edited)));
    let _ = send(&mut core, Some(&edited), 3_000);
    assert_eq!(core.active_step_weights(), exits(&profile("profile:a")));
    quiet_commit(&mut core, &pick_of(PickTarget::Profile, "profile:a"), 4_000);
    assert_eq!(core.active_step_weights(), exits(&edited));
}

/// What `out` writes of a profile: its header, frames and tail.
fn uploaded(out: &CoreOutput) -> Vec<Vec<u8>> {
    let writes = out.commands.iter().filter_map(|c| match c {
        Command::WriteCharacteristic {
            target: WriteTarget::De1ProfileHeader | WriteTarget::De1ProfileFrame,
            data,
            ..
        } => Some(data.clone()),
        _ => None,
    });
    writes.collect()
}

/// The ready card's preview is the shot that Start sends, byte for byte: no
/// pre-infusion saved to the recipe, then 9 s dialled for this cup, keeps the
/// 2 and 4 s stages' proportions.
#[test]
fn the_preview_is_what_start_sends() {
    let body = two_part_preinfusion();
    let mut core = synced(&profile("profile:daily"));
    let steps = json!([{
        "id": STEP, "kind": "shot", "doseG": 20,
        "profile": {"type": "profile", "id": "profile:a", "name": "a"}
    }]);
    arm(&mut core, steps.clone(), &[(STEP, &body)]);
    let _ = core.on_tick(1_000);
    let out = core.on_tick(2_000);
    let _ = ack(&mut core, &out, 2_100);
    let mut stored = doc(steps);
    let shown = |core: &CremaCore, doc: &RecipeDoc| {
        let request = json!({"doc": doc, "defaults": BrewDefaults::default()});
        let shown = core.recipe_shot_preview_json(&request.to_string()).unwrap();
        serde_json::from_str::<Option<de1_domain::RecipeShotPreview>>(&shown).unwrap()
    };
    set(&mut core, CupField::Preinf, 0.0);
    let plan = plan(&core, &stored);
    stored = RecipeDoc::from_value(plan.doc.clone()).unwrap();
    let _ = tell_on(&mut core, &stored, &plan, false, &body);
    set(&mut core, CupField::Preinf, 9.0);
    set(&mut core, CupField::Yield, 41.0);

    let shown_now = shown(&core, &stored).unwrap();
    let times = |p: &CremaProfile| (p.segments[0].time, p.segments[1].time);
    assert_eq!(times(&shown_now.profile), (3.0, 6.0));

    let at = core.clock + ms(10);
    let started = core.start_shot(&body, &CupChanges::default(), at);
    assert!(started.accepted, "{:?}", started.message);
    let sent = uploaded(&started.output);
    let starting = |core: &CremaCore| core.recipe_run_view().unwrap().starting;
    assert_eq!(starting(&core), Some(MachineSession::Shot));
    // The bytes of the preview itself, picked as a plain profile.
    let mut plain = synced(&profile("profile:daily"));
    let out = plain.set_desired_profile_settling(
        Some(&shown_now.profile),
        &CupChanges::default(),
        ms(500),
        false,
    );
    assert!(!sent.is_empty());
    assert_eq!(sent, uploaded(&out));
    let _ = ack(&mut core, &started.output, 3_000);
    let _ = core.on_notification(Source::De1State, &[4, 1], 5_000);
    assert_eq!(starting(&core), None, "it runs");
    assert_eq!(stop_g(&core), 41.0);

    // A mirror has neither the hub's profile nor its cup: no curve.
    core.read_only = true;
    assert_eq!(shown(&core, &stored), None);
}
