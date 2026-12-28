//! One answer to what a recipe's shot runs for this cup (#1500, round 1): the
//! card, Start's checks, the stop, the water and Save agree whatever came
//! first. A child of the recipe shot's tests, for their helpers.
use super::*;
use crate::StartRefusal;

/// Arm the pick, and nothing after it.
fn arm_only(core: &mut CremaCore, doc: &RecipeDoc, body: &CremaProfile) {
    let now = now(crate::duration_to_ms(at(core)));
    core.recipe_attributed_arm_with_profiles(
        doc.clone(),
        RunArm::default(),
        BTreeMap::from([(STEP.to_owned(), body.clone())]),
        &RecipeFacts::default(),
        &authority(),
        now,
    )
    .expect("armed");
    while core.take_recipe_session_change().is_some() {}
}

pub(super) fn pick_with(core: &mut CremaCore, doc: &RecipeDoc, body: &CremaProfile) -> CoreOutput {
    let json = serde_json::to_string(doc).unwrap();
    let shots = json!({ STEP: body }).to_string();
    let now = crate::duration_to_ms(at(core));
    core.set_picked_recipe_json(Some(&json), Some(&shots), now)
        .unwrap()
}

pub(super) fn settle(core: &mut CremaCore) {
    let t = crate::duration_to_ms(core.clock);
    for after in [1_000, 2_000] {
        let out = core.on_tick(t + after);
        if uploads(&out) > 0 {
            let _ = ack(core, &out, t + after + 100);
        }
    }
}

fn a_with(yield_out: f32) -> CremaProfile {
    CremaProfile { yield_out, ..a() }
}

pub(super) fn weigh(core: &mut CremaCore, g: f32) {
    let (now, w) = (at(core), wall(core));
    let _ = core.set_cup_dose_reading(g, now, w);
}

/// The hot water behind the shot, and its row. Once the shot is made, what
/// the DE1 is set to is the same.
pub(super) fn water(core: &CremaCore, doc: &RecipeDoc) -> (Option<f32>, String) {
    let view = card(core, doc);
    let step = view.steps.iter().find(|s| s.id == "s_water001").unwrap();
    let run = core.user_session.recipe_run.as_ref();
    let sent = run.and_then(|run| run.pending_water(|| core.recipe_shot_previews()));
    if let Some(sent) = sent {
        assert_eq!(sent.water_g, step.water_g);
    }
    (step.water_g, row(&view, "s_water001"))
}

// ── Each finding ────────────────────────────────────────────────────────

/// 1: Undo is a change like any other: not once Start was accepted, the milk
/// that went with the shot's values included. It is there again, whole, when
/// the start ends without a shot.
#[test]
fn undo_waits_for_a_start_that_was_accepted() {
    let steps = json!([
        grams()[0],
        {"id": MILK, "kind": "steam", "milkG": 180}
    ]);
    let (mut core, doc) = ready(steps);
    let _ = set(&mut core, CupField::Yield, 50.0);
    let (run, t) = (run_id(&core), now(crate::duration_to_ms(core.clock) + 1));
    let to = Some(de1_domain::SteamSetTo::MilkG(150.0));
    let _ = core.recipe_set_steam_step(&run, MILK, to, t).unwrap();
    let now = at(&core);
    assert!(ended(&core.reset_cup(now)));
    settle(&mut core);
    start(&mut core);
    assert!(core.shot_starting());

    let now = at(&core);
    let refused = core.cup_undo_refusal(now).expect("refused");
    assert_eq!(refused.message, de1_domain::SHOT_DOSE_LOCKED);
    assert!(refused.waits);
    assert_eq!(core.undo_cup_end(now), CoreOutput::default());
    assert_eq!((shows(&core, &doc), stop_g(&core)), ((18.0, 36.0), 36.0));
    assert_eq!(cup_view(&core, 0).chip, None);

    // The start takes longer than Undo is offered for, and fails.
    let _ = core.on_tick(crate::duration_to_ms(core.clock) + 14_000);
    let _ = core.request_machine_state(de1_protocol::MachineState::Idle);
    assert!(!core.shot_starting());
    let now = at(&core);
    assert_eq!(core.cup_undo_refusal(now), None);
    let _ = core.undo_cup_end(now);
    assert_eq!((shows(&core, &doc), stop_g(&core)), ((18.0, 50.0), 50.0));
    let chip = cup_view(&core, 0).chip;
    assert_eq!(
        chip.as_deref(),
        Some("This cup \u{b7} 50 g \u{b7} 150 g milk")
    );
}

/// 2: a target only this cup has is a target for Start's checks, before the
/// tick that prepares the step.
#[test]
fn an_immediate_start_checks_the_shot_it_will_run() {
    let mut steps = grams();
    steps[0].as_object_mut().unwrap().remove("yieldTarget");
    let none = a_with(0.0);
    for tick in [false, true] {
        for require in [false, true] {
            let mut core = synced(&profile("profile:daily"));
            let doc = doc(steps.clone());
            let _ = pick_with(&mut core, &doc, &none);
            let _ = set(&mut core, CupField::Yield, 40.0);
            core.set_start_settings(false, require, false);
            arm_only(&mut core, &doc, &none);
            if tick {
                settle(&mut core);
            }
            let now = at(&core);
            let r = core.start_shot(&none, &NONE, now);
            let why = format!("tick: {tick}, require: {require}");
            if require {
                assert_eq!(r.refusal, Some(StartRefusal::ScaleRequired), "{why}");
                continue;
            }
            assert!(r.accepted, "{why}");
            let notice = |e: &Event| matches!(e, Event::StartNotice { .. });
            assert!(r.output.events.iter().any(notice), "{why}");
            assert_eq!(stop_g(&core), 40.0, "{why}");
        }
    }
}

/// 3: an edit of the profile the shot runs, sent to a prepared run, or
/// brought by the arm itself, moves the stop and the water with the card.
#[test]
fn an_edited_profile_moves_the_stop_with_the_card() {
    for by_arm in [false, true] {
        let mut core = synced(&profile("profile:daily"));
        let doc = doc(on_the_bags());
        let _ = pick_with(&mut core, &doc, &a());
        if !by_arm {
            arm_only(&mut core, &doc, &a());
            settle(&mut core);
        }
        let _ = set(&mut core, CupField::Dose, 20.0);
        if by_arm {
            arm_only(&mut core, &doc, &a_with(45.0));
            assert_eq!(core.cup().changes.yield_g, Some(50.0));
        } else {
            let _ = pick_with(&mut core, &doc, &a_with(45.0));
        }
        settle(&mut core);
        assert_eq!(shows(&core, &doc), (20.0, 50.0), "by arm: {by_arm}");
        assert_eq!(stop_g(&core), 50.0, "by arm: {by_arm}");
        assert_eq!(water(&core, &doc).0, Some(150.0), "by arm: {by_arm}");
    }
}

/// 4: a profile's own change ends with the pick, so a shot from the group
/// head stops where the profile and the cup say.
#[test]
fn a_profiles_change_leaves_the_stop_with_the_cup() {
    let mut core = synced(&a());
    let (now, w) = (at(&core), wall(&core));
    let _ = core.set_cup_value(CupField::Yield, Some(50.0), now, w);
    settle(&mut core);
    assert_eq!(stop_g(&core), 50.0);
    let _ = pick(&mut core, Some(&doc(grams())));
    assert_eq!(stop_g(&core), 36.0);
    let t = crate::duration_to_ms(core.clock);
    let _ = core.on_notification(Source::De1State, &[4, 5], t + 100);
    let _ = core.on_notification(Source::De1ShotSample, &SAMPLE, t + 350);
    let cup = core.resolved_cup(&BrewDefaults::default());
    assert_eq!((cup.yield_g.value, stop_g(&core)), (36.0, 36.0));
}

/// 5: beans weighed after the shot are the next one's. What was made keeps
/// its numbers, and Redo or Back begins with the beans that are there.
#[test]
fn a_late_weigh_is_the_redone_shots_and_not_the_made_ones() {
    for kind in [RunActionKind::Redo, RunActionKind::Back] {
        let back = kind == RunActionKind::Back;
        let (mut core, doc) = ready(grams());
        let _ = set(&mut core, CupField::Dose, 20.0);
        settle(&mut core);
        pull(&mut core);
        stored_all(&mut core);
        weigh(&mut core, 17.0);
        assert_eq!(shows(&core, &doc), (20.0, 40.0), "{kind:?}");
        assert_eq!(water(&core, &doc).0, Some(120.0), "{kind:?}");
        let action = RunAction {
            run_id: run_id(&core),
            step_id: Some(if back { "s_water001" } else { STEP }.into()),
            action: kind,
        };
        let t = now(crate::duration_to_ms(core.clock) + 1);
        let _ = core
            .recipe_action(action, &ActionOrigin::LocalTap, t, None, None)
            .unwrap();
        assert_eq!(shows(&core, &doc), (17.0, 36.0), "{kind:?}");
        assert_eq!(stop_g(&core), 36.0, "{kind:?}");
        let _ = core.on_tick(crate::duration_to_ms(core.clock) + 1_000);
        start(&mut core);
        assert_eq!(stop_g(&core), 36.0, "{kind:?}");
        assert_eq!(water(&core, &doc).0, Some(108.0), "{kind:?}");
    }
}

/// 6: a recipe with one Shot is all a Save can write, with something to save
/// or nothing: a profile never takes its values.
#[test]
fn the_plan_for_a_one_shot_recipe_is_the_recipes_only() {
    use de1_domain::{QuickSaveInput, QuickSaveProfile, QuickSaveProfileKind, quick_save_plan};
    for run in [false, true] {
        for typed in [false, true] {
            let mut core = synced(&a());
            let doc = doc(grams());
            let _ = pick(&mut core, Some(&doc));
            if run {
                armed(&mut core, &doc);
            }
            if typed {
                let _ = set(&mut core, CupField::Dose, 20.0);
            } else {
                weigh(&mut core, 20.0);
                let _ = put(&mut core, RecipeShotSet::KeepYield { keep: false }).unwrap();
            }
            assert_eq!(shows(&core, &doc), (20.0, 40.0));
            let recipe = plan(&core, &doc);
            assert_eq!((recipe.recipe_only, recipe.copy), (Some(true), false));
            assert_eq!(recipe.changed, typed);
            // What a shell reads off the screen.
            let on_screen = CupChanges {
                yield_g: Some(40.0),
                ..NONE
            };
            for to_profile in [None, Some(true)] {
                let plan = quick_save_plan(&QuickSaveInput {
                    profile: Some(QuickSaveProfile {
                        id: "profile:a".into(),
                        name: "A".into(),
                        kind: QuickSaveProfileKind::Custom,
                    }),
                    recipe_overrides: on_screen,
                    recipe: Some(recipe.clone()),
                    to_profile,
                    ..QuickSaveInput::default()
                });
                assert!(!plan.writes_recipe, "run: {run}, typed: {typed}");
                assert_eq!(plan.enabled, typed, "run: {run}");
                assert_eq!(plan.offers_save_to_profile, None);
            }
        }
    }
}

/// 7: the card, the row and the DE1 have the same hot water, at both ends.
#[test]
fn the_water_is_what_the_de1_pours() {
    let times = |x: f32| {
        let mut steps = grams();
        steps[1]["amount"]["value"] = json!(x);
        steps
    };
    let least = "1 \u{d7} the shot is 15 g \u{b7} raised to 20 g";
    let most = "3 \u{d7} the shot is 270 g \u{b7} limited to 250 g";
    for (x, yield_g, pours, line, limit) in [
        (
            1.0,
            15.0,
            20.0,
            "Hot water 20 g \u{b7} 35 g in the cup",
            least,
        ),
        (
            3.0,
            90.0,
            250.0,
            "Hot water 250 g \u{b7} 340 g in the cup",
            most,
        ),
    ] {
        let (mut core, doc) = ready(times(x));
        let _ = set(&mut core, CupField::Yield, yield_g);
        let shot = card(&core, &doc).shot.unwrap();
        let follows = shot.water.unwrap();
        assert_eq!(follows.line, line);
        assert_eq!(follows.limit.as_deref(), Some(limit));
        assert_eq!(water(&core, &doc).0, Some(pours));
        let view = card(&core, &doc);
        let step = view.steps.iter().find(|s| s.id == "s_water001").unwrap();
        assert_eq!(step.water_g, Some(pours));
        let _ = core.on_tick(crate::duration_to_ms(core.clock) + 1_000);
        let saves = RecipeDoc::from_value(plan(&core, &doc).doc).unwrap();
        assert_eq!(saves.steps[1], doc.steps[1], "Save keeps the \u{d7}");
    }
}

/// 8: a remote's change without a name can't tell which recipe it is for.
#[test]
fn a_remotes_nameless_change_is_refused_with_a_recipe() {
    let yield_g = CupChanges {
        yield_g: Some(42.0),
        ..NONE
    };
    for run in [false, true] {
        let (mut core, doc) = picked(grams());
        if run {
            armed(&mut core, &doc);
        }
        let _ = set(&mut core, CupField::Dose, 20.0);
        let refusal = core.remote_cup_refusal();
        assert_eq!(refusal.as_deref(), Some(de1_domain::SHOT_CUP_NAMELESS));
        let (now, w) = (at(&core), wall(&core));
        assert_eq!(core.adjust_cup(&yield_g, now, w), CoreOutput::default());
        assert_eq!(shows(&core, &doc), (20.0, 40.0), "run: {run}");
    }
    let mut core = synced(&a());
    assert_eq!(core.remote_cup_refusal(), None);
    let (now, w) = (at(&core), wall(&core));
    let _ = core.adjust_cup(&yield_g, now, w);
    assert_eq!(core.cup().changes.yield_g, Some(42.0));
}

/// 8: Reset all by name, for the run the remote shows, milk included.
#[test]
fn a_remote_resets_the_cup_of_the_run_it_names() {
    let (mut core, doc) = ready(grams());
    let own = run_id(&core);
    let _ = set(&mut core, CupField::Dose, 20.0);
    let ask = |core: &mut CremaCore, run: &str| {
        let t = crate::duration_to_ms(core.clock) + 1;
        let args = format!("{run},{STEP},reset,{t}");
        core.hub_apply_relay_command("setShotStep", &args, now(t), None, None)
    };
    assert!(ask(&mut core, "run:other").is_err());
    assert_eq!(shows(&core, &doc), (20.0, 40.0));
    let done = ask(&mut core, &own);
    assert!(matches!(done, Ok(RecipeHandChange::Checkpoint { .. })));
    assert_eq!(shows(&core, &doc), (18.0, 36.0));
    let _ = set(&mut core, CupField::Dose, 20.0);
    start(&mut core);
    let Err(RecipeActionError::Refused(why)) = ask(&mut core, &own) else {
        panic!("a started shot was reset")
    };
    assert_eq!(why, de1_domain::SHOT_DOSE_LOCKED);
}

/// 9: a session saved before a recipe's shot had this cup's changes resumes,
/// and starts on the recipe's own values. Nothing else of it is lost.
#[test]
fn an_older_saved_run_starts_on_the_recipes_own_values() {
    let steps = json!([
        grams()[0],
        {"id": MILK, "kind": "steam", "milkG": 180}
    ]);
    let (mut core, doc) = ready(steps);
    let (run, t) = (run_id(&core), now(crate::duration_to_ms(core.clock) + 1));
    let to = Some(de1_domain::SteamSetTo::MilkG(150.0));
    let _ = core.recipe_set_steam_step(&run, MILK, to, t).unwrap();
    weigh(&mut core, 18.4);
    let checkpoint = core
        .recipe_local_checkpoint(now(crate::duration_to_ms(core.clock) + 1))
        .unwrap();
    // As it wrote them: this cup's yield, for the profile the step ran.
    let mut session: Value = serde_json::from_str(&checkpoint.session_json).unwrap();
    let cup = session["cup"].as_object_mut().expect("the cup");
    assert!(!cup.contains_key("recipeShot"));
    cup.insert("changes".into(), json!({"yield": 45.0}));
    cup.insert("profileId".into(), json!("profile:a"));
    let stamp = de1_domain::CaptureRevision {
        authority: authority(),
        lineage: "local-test".into(),
        revision: 1,
    };
    let saved = de1_domain::CaptureCheckpoint {
        stamp: stamp.clone(),
        open_run: checkpoint.open_run,
        session_json: session.to_string(),
    };
    let mut core = CremaCore::new_app_start(1);
    let _ = core
        .recipe_resume_local(&saved, &stamp, now(1_000))
        .unwrap();
    assert_eq!(core.cup().changes.yield_g, Some(45.0), "it was read");
    let _ = core.on_notification(Source::De1State, &[2, 0], 1_100);
    let _ = core.connect_sweep(&ConnectSweepSettings::default(), 1_200);
    let _ = pick(&mut core, Some(&doc));
    assert_eq!(run_id(&core), run);
    assert_eq!(shows(&core, &doc), (18.4, 36.0));
    let chip = cup_view(&core, 0).chip;
    assert_eq!(chip.as_deref(), Some("This cup \u{b7} 150 g milk"));
    start(&mut core);
    assert!(core.shot_starting());
    assert_eq!(stop_g(&core), 36.0);
}

/// 11: \u{21ba} on one value is undone with the choice that went with it.
#[test]
fn undoing_one_reset_brings_its_choice_back() {
    for more in [false, true] {
        let (mut core, doc) = ready(grams());
        if more {
            let _ = set(&mut core, CupField::BrewTemp, 91.0);
        }
        let _ = set(&mut core, CupField::Dose, 20.0);
        let _ = put(&mut core, RecipeShotSet::KeepYield { keep: true }).unwrap();
        assert_eq!(shows(&core, &doc), (20.0, 36.0));
        let _ = set(&mut core, CupField::Dose, None);
        assert_eq!(shows(&core, &doc), (18.0, 36.0));
        let now = at(&core);
        let _ = core.undo_cup_end(now);
        assert_eq!(shows(&core, &doc), (20.0, 36.0), "more: {more}");
        assert_eq!(stop_g(&core), 36.0, "more: {more}");
        // A change since is newer than the Undo.
        let _ = set(&mut core, CupField::Dose, None);
        let _ = set(&mut core, CupField::Dose, 21.0);
        let now = at(&core);
        let _ = core.undo_cup_end(now);
        assert_eq!(shows(&core, &doc), (21.0, 42.0), "more: {more}");
    }
}

/// 12: milk on its own has its line on the Done card, and Save.
#[test]
fn milk_alone_is_offered_on_the_done_card() {
    let steps = json!([{"id": MILK, "kind": "steam", "milkG": 180}, grams()[0]]);
    let (mut core, doc) = ready(steps);
    let (run, t) = (run_id(&core), now(crate::duration_to_ms(core.clock) + 1));
    let to = Some(de1_domain::SteamSetTo::MilkG(150.0));
    let _ = core.recipe_set_steam_step(&run, MILK, to, t).unwrap();
    stored_all(&mut core);
    for action in [RunActionKind::Start, RunActionKind::Skip] {
        let tap = RunAction {
            run_id: run.clone(),
            step_id: Some(MILK.into()),
            action,
        };
        let t = now(crate::duration_to_ms(core.clock) + 1);
        let _ = core
            .recipe_action(tap, &ActionOrigin::LocalTap, t, None, None)
            .unwrap();
        stored_all(&mut core);
    }
    settle(&mut core);
    pull(&mut core);
    stored_all(&mut core);
    assert!(core.recipe_run_view().unwrap().done.is_some());
    let lines = cup_view(&core, 0).lines;
    assert_eq!(lines[0].text, "Back to 180 g milk for next cup");
    let saves = core.recipe_done_save(&doc).expect("Done's Save");
    assert_eq!(saves.doc["steps"][0]["milkG"], json!(150.0));
}

// ── Every order ─────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq)]
enum Do {
    /// 20 g typed.
    Type,
    /// The yield kept.
    Keep,
    /// 17 g weighed.
    Weigh,
    /// The profile edited: 18 g to 45 g.
    Edit,
    /// The run armed, with the profile the shell has then.
    Arm,
    /// The first tick after it.
    Tick,
}

/// Every order of `of`.
fn orders(of: &[Do]) -> Vec<Vec<Do>> {
    if of.is_empty() {
        return vec![Vec::new()];
    }
    let mut all = Vec::new();
    for i in 0..of.len() {
        let mut rest = of.to_vec();
        let first = rest.remove(i);
        for mut order in orders(&rest) {
            order.insert(0, first);
            all.push(order);
        }
    }
    all
}

/// Whatever the order, the newest of a typed dose and a weigh counts, its
/// yield is worked out from the profile as it is at Start, and the card, the
/// row, the stop, the water and Save have the same numbers.
#[test]
fn every_order_ends_in_the_same_shot() {
    let mut seen = 0;
    for ops in [
        vec![Do::Type, Do::Weigh, Do::Edit, Do::Arm, Do::Tick],
        vec![Do::Type, Do::Keep, Do::Edit, Do::Arm, Do::Tick],
        vec![Do::Type, Do::Keep, Do::Weigh, Do::Edit, Do::Arm],
    ] {
        for order in orders(&ops) {
            // A yield is kept with a changed dose, not before it.
            let place = |what| order.iter().position(|o| *o == what);
            if place(Do::Keep).is_some_and(|k| k < place(Do::Type).unwrap()) {
                continue;
            }
            seen += 1;
            let mut core = synced(&profile("profile:daily"));
            core.set_shot_selections(de1_domain::ShotSelections::default());
            let doc = doc(on_the_bags());
            let mut body = a();
            let _ = pick_with(&mut core, &doc, &body);
            for op in &order {
                match op {
                    Do::Type => drop(set(&mut core, CupField::Dose, 20.0)),
                    Do::Keep => {
                        let _ = put(&mut core, RecipeShotSet::KeepYield { keep: true });
                    }
                    Do::Weigh => weigh(&mut core, 17.0),
                    Do::Edit => {
                        body = a_with(45.0);
                        let _ = pick_with(&mut core, &doc, &body);
                    }
                    Do::Arm => arm_only(&mut core, &doc, &body),
                    Do::Tick => settle(&mut core),
                }
                // On the way too: the card is what a Start now would run.
                let armed = core.recipe_selected_run().is_some();
                if armed && core.user_session.recipe_prepared.is_some() {
                    assert_eq!(shows(&core, &doc).1, stop_g(&core), "{order:?} at {op:?}");
                }
            }
            let typed_last = match (place(Do::Weigh), place(Do::Type)) {
                (Some(w), Some(t)) => t > w,
                _ => true,
            };
            // A choice made after the weigh is about the weigh.
            let kept = place(Do::Keep).is_some_and(|k| place(Do::Weigh).is_none_or(|w| k > w));
            let runs = match (typed_last, kept) {
                (true, false) => (20.0, 50.0),
                (true, true) => (20.0, 45.0),
                (false, _) => (17.0, 45.0),
            };
            let before = shows(&core, &doc);
            assert_eq!(before, runs, "{order:?}");
            start(&mut core);
            assert!(core.shot_starting(), "{order:?}");
            assert_eq!(shows(&core, &doc), runs, "{order:?}");
            assert_eq!(stop_g(&core), runs.1, "{order:?}");
            let (pours, line) = water(&core, &doc);
            assert_eq!(pours, Some(runs.1 * 3.0), "{order:?}");
            assert!(line.contains(&format!("{} g", runs.1 * 3.0)), "{line}");
            let shot = row(&card(&core, &doc), STEP);
            let words = format!("{} \u{2192} {} g", runs.0, runs.1);
            assert!(shot.contains(&words), "{order:?}: {shot}");
            let saves = plan(&core, &doc);
            let writes = match (typed_last, kept) {
                (true, false) => (Some(20.0), Some(YieldTarget::Grams(50.0))),
                (true, true) => (Some(20.0), None),
                (false, _) => (None, None),
            };
            assert_eq!(saved_shot(&saves), writes, "{order:?}");
            assert_eq!(saves.changed, typed_last, "{order:?}");
        }
    }
    assert_eq!(seen, 240);
}
