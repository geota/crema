//! What a recipe's shot was started with is a record of its own (#1500, round
//! 2): the card of a made shot, its Save and Done's read it, whatever is set,
//! weighed or undone since. And a recipe's Undo is whole, or refused. A child
//! of the recipe shot's tests, for their helpers.
use super::orders::{pick_with, settle, water, weigh};
use super::*;
use de1_domain::{MOVED_ON, SHOT_DOSE_LOCKED, SHOT_DOSE_OTHER_RECIPE, SteamSetTo};

/// The recipe with milk behind it.
fn with_milk() -> Value {
    json!([grams()[0], {"id": MILK, "kind": "steam", "milkG": 180}])
}

fn tap(core: &mut CremaCore, step: &str, action: RunActionKind) {
    stored_all(core);
    let action = RunAction {
        run_id: run_id(core),
        step_id: (action != RunActionKind::Start).then(|| step.into()),
        action,
    };
    let t = now(crate::duration_to_ms(core.clock) + 1);
    let _ = core
        .recipe_action(action, &ActionOrigin::LocalTap, t, None, None)
        .unwrap();
    stored_all(core);
}

fn set_milk(core: &mut CremaCore, g: f32) {
    let (run, t) = (run_id(core), now(crate::duration_to_ms(core.clock) + 1));
    let to = Some(SteamSetTo::MilkG(g));
    let _ = core.recipe_set_steam_step(&run, MILK, to, t).unwrap();
    stored_all(core);
}

/// Half an hour later: a weigh is no weigh any more.
fn expire(core: &mut CremaCore) {
    let t = crate::duration_to_ms(core.clock) + crate::dose_follow::DOSE_WINDOW_MS;
    let _ = core.on_tick(t + 1_000);
}

/// The app is closed and opened again, on the same recipe.
fn relaunched(core: &mut CremaCore, doc: &RecipeDoc) -> CremaCore {
    let t = crate::duration_to_ms(core.clock) + 1;
    let checkpoint = core.recipe_local_checkpoint(now(t)).unwrap();
    let stamp = de1_domain::CaptureRevision {
        authority: authority(),
        lineage: "local-test".into(),
        revision: 1,
    };
    let saved = de1_domain::CaptureCheckpoint {
        stamp: stamp.clone(),
        open_run: checkpoint.open_run,
        session_json: checkpoint.session_json,
    };
    let mut core = CremaCore::new_app_start(1);
    let _ = core
        .recipe_resume_local(&saved, &stamp, now(t + 1_000))
        .unwrap();
    let _ = pick(&mut core, Some(doc));
    core
}

fn done(core: &CremaCore) -> bool {
    core.recipe_run_view().unwrap().done.is_some()
}

/// What the Done card's Save writes: the dose and the yield, or nothing.
fn done_writes(core: &CremaCore, doc: &RecipeDoc) -> Option<(Option<f32>, Option<YieldTarget>)> {
    core.recipe_done_save(doc).map(|save| {
        assert_eq!((save.changed, save.recipe_only), (true, Some(true)));
        saved_shot(&save)
    })
}

fn line(core: &CremaCore) -> Option<String> {
    cup_view(core, 0).lines.first().map(|l| l.text.clone())
}

const TWENTY: Option<(Option<f32>, Option<YieldTarget>)> =
    Some((Some(20.0), Some(YieldTarget::Grams(40.0))));

// ── Each finding ────────────────────────────────────────────────────────

/// 1: beans weighed for the next cup while Done shows are no part of the last
/// one's Save. With it stored the next cup is of that recipe, and its Undo
/// brings the old one back.
#[test]
fn dones_save_is_of_the_cup_that_was_made() {
    let (mut core, doc) = ready(json!([grams()[0]]));
    let _ = set(&mut core, CupField::Dose, 20.0);
    let _ = set(&mut core, CupField::Yield, 45.0);
    settle(&mut core);
    pull(&mut core);
    stored_all(&mut core);
    assert!(done(&core));
    weigh(&mut core, 17.0);
    let save = core.recipe_done_save(&doc).expect("Done's Save");
    let writes = (Some(20.0), Some(YieldTarget::Grams(45.0)));
    assert_eq!(saved_shot(&save), writes);
    assert_eq!(core.cup().changes, NONE, "the next cup is as it was");

    let stored = RecipeDoc::from_value(save.doc).unwrap();
    let cup: de1_domain::RecipeCupSave = serde_json::from_value(save.cup).unwrap();
    for (recipe, undo, runs) in [(&stored, false, 45.0), (&doc, true, 36.0)] {
        let t = now(crate::duration_to_ms(core.clock) + 1);
        let profiles = BTreeMap::from([(STEP.to_owned(), a())]);
        let facts = RecipeFacts::default();
        let _ = core
            .recipe_saved(recipe.clone(), profiles, &facts, &cup, undo, t)
            .unwrap();
        stored_all(&mut core);
        let _ = pick(&mut core, Some(recipe));
        settle(&mut core);
        assert_eq!((shows(&core, recipe), stop_g(&core)), ((17.0, runs), runs));
        assert_eq!(core.recipe_done_save(recipe).is_some(), undo);
        assert_eq!(line(&core).is_some(), undo);
    }
}

/// 2: a weigh whose time is up stays the dose, and is still nobody's to save.
#[test]
fn an_expired_weigh_is_never_saved() {
    for steps in [grams(), json!([grams()[0]])] {
        let (mut core, doc) = ready(steps);
        weigh(&mut core, 20.0);
        let _ = put(&mut core, RecipeShotSet::KeepYield { keep: false }).unwrap();
        expire(&mut core);
        assert_eq!(core.cup().changes.dose, Some(20.0));
        settle(&mut core);
        assert_eq!((shows(&core, &doc), stop_g(&core)), ((20.0, 40.0), 40.0));
        assert!(!plan(&core, &doc).changed, "before the shot");
        pull(&mut core);
        stored_all(&mut core);
        assert!(!plan(&core, &doc).changed, "after it");
        assert_eq!((done_writes(&core, &doc), line(&core)), (None, None));
        if !done(&core) {
            assert_eq!(shows(&core, &doc), (20.0, 40.0), "as it was made");
            tap(&mut core, STEP, RunActionKind::Redo);
            assert_eq!(shows(&core, &doc), (18.0, 36.0), "its beans are used");
        }
    }
}

/// 2: the same grams typed over a weigh are the person's.
#[test]
fn a_dose_typed_as_the_scale_read_it_is_saved() {
    let (mut core, doc) = ready(grams());
    weigh(&mut core, 20.0);
    let _ = set(&mut core, CupField::Dose, 20.0);
    assert_eq!(shows(&core, &doc), (20.0, 40.0));
    let saves = plan(&core, &doc);
    assert_eq!(Some(saved_shot(&saves)), TWENTY);
}

/// 3: an edit, a newer weigh or another recipe since, and nothing of the reset
/// comes back.
#[test]
fn a_recipes_undo_is_whole_or_refused() {
    let edit = |core: &mut CremaCore| drop(set(core, CupField::BrewTemp, 91.0));
    let weighs = |core: &mut CremaCore| weigh(core, 17.0);
    let other = |core: &mut CremaCore| {
        let other = RecipeDoc {
            id: "recipe:other".into(),
            ..doc(grams())
        };
        let _ = pick(core, Some(&other));
    };
    type Since<'a> = Option<&'a dyn Fn(&mut CremaCore)>;
    let cases: [(Since, Option<&str>); 4] = [
        (None, None),
        (Some(&edit), Some(MOVED_ON)),
        (Some(&weighs), Some(MOVED_ON)),
        (Some(&other), Some(SHOT_DOSE_OTHER_RECIPE)),
    ];
    for one in [false, true] {
        for (since, why) in &cases {
            let (mut core, doc) = picked(grams());
            let _ = set(&mut core, CupField::Dose, 20.0);
            let _ = put(&mut core, RecipeShotSet::KeepYield { keep: true }).unwrap();
            if one {
                let _ = set(&mut core, CupField::Dose, None);
            } else {
                let now = at(&core);
                let _ = core.reset_cup(now);
            }
            if let Some(since) = since {
                since(&mut core);
            }
            let (now, before) = (at(&core), core.cup().clone());
            let refused = core.cup_undo_refusal(now);
            assert_eq!(refused.as_ref().map(|r| r.message.as_str()), *why);
            let out = core.undo_cup_end(now);
            if why.is_some() {
                assert_eq!((out, core.cup()), (CoreOutput::default(), &before));
            } else {
                assert_eq!(shows(&core, &doc), (20.0, 36.0), "Keep came back too");
            }
        }
    }
}

/// 5: a repeat that was set up and skipped leaves the shot that was made.
#[test]
fn a_skipped_repeat_leaves_the_shot_that_was_made() {
    for kind in [RunActionKind::Redo, RunActionKind::Back] {
        let (mut core, doc) = ready(grams());
        let _ = set(&mut core, CupField::Dose, 20.0);
        settle(&mut core);
        pull(&mut core);
        let back = kind == RunActionKind::Back;
        tap(&mut core, if back { "s_water001" } else { STEP }, kind);
        let _ = set(&mut core, CupField::Dose, 22.0);
        assert_eq!(shows(&core, &doc), (22.0, 44.0));
        tap(&mut core, STEP, RunActionKind::Skip);
        settle(&mut core);
        assert_eq!((shows(&core, &doc), stop_g(&core)), ((20.0, 40.0), 40.0));
        assert_eq!(water(&core, &doc).0, Some(120.0));
        assert_eq!(Some(saved_shot(&plan(&core, &doc))), TWENTY);
        tap(&mut core, "s_water001", RunActionKind::Skip);
        assert!(done(&core));
        assert_eq!(done_writes(&core, &doc), TWENTY);
        assert_eq!(shows(&core, &doc), (18.0, 36.0), "the next cup");
    }
}

/// 6: a restart while Done shows keeps its line and its Save; one after the
/// card's fade brings neither back.
#[test]
fn a_restart_keeps_dones_save() {
    let (mut core, doc) = ready(with_milk());
    let _ = set(&mut core, CupField::Dose, 20.0);
    set_milk(&mut core, 150.0);
    settle(&mut core);
    pull(&mut core);
    tap(&mut core, MILK, RunActionKind::Skip);
    let says = "Back to 18 g \u{2192} 36 g \u{b7} 180 g milk for next cup";
    assert_eq!(line(&core).as_deref(), Some(says));
    let mut core = relaunched(&mut core, &doc);
    assert!(done(&core));
    assert_eq!(line(&core).as_deref(), Some(says));
    let save = core.recipe_done_save(&doc).expect("Done's Save");
    assert_eq!(Some(saved_shot(&save)), TWENTY);
    assert_eq!(save.doc["steps"][1]["milkG"], json!(150.0));
    fade(&mut core);
    assert_eq!(line(&core).as_deref(), Some(says));
    assert!(core.recipe_done_save(&doc).is_some());
    let core = relaunched(&mut core, &doc);
    assert_eq!((line(&core), core.recipe_done_save(&doc)), (None, None));
}

/// The cup that is Done, past its card's fade: gone with another pick, the
/// next cup, or its Save, whose Undo alone brings it back.
#[test]
fn a_faded_done_cup_ends_with_a_pick_the_next_cup_or_its_save() {
    let faded = || {
        let (mut core, doc) = ready(with_milk());
        let _ = set(&mut core, CupField::Dose, 20.0);
        settle(&mut core);
        pull(&mut core);
        tap(&mut core, MILK, RunActionKind::Skip);
        fade(&mut core);
        assert!(line(&core).is_some());
        assert_eq!(done_writes(&core, &doc), TWENTY);
        (core, doc)
    };
    let gone = |core: &CremaCore, doc: &RecipeDoc| {
        assert_eq!((line(core), core.recipe_done_save(doc)), (None, None));
    };
    // The same recipe sent again is no other pick.
    let (mut core, doc) = faded();
    let _ = pick(&mut core, Some(&doc));
    assert!(line(&core).is_some());
    // Another recipe, or a profile, and this one again.
    let other = RecipeDoc {
        id: "recipe:other".into(),
        ..doc
    };
    for to in [Some(&other), None] {
        let (mut core, doc) = faded();
        let _ = pick(&mut core, to);
        let _ = pick(&mut core, Some(&doc));
        gone(&core, &doc);
    }
    // The next cup, as made: no line while it runs.
    let (mut core, doc) = faded();
    pull(&mut core);
    gone(&core, &doc);
    // Its Save. An edit of the recipe later doesn't offer it again.
    let (mut core, doc) = faded();
    let save = core.recipe_done_save(&doc).expect("Done's Save");
    let stored = RecipeDoc::from_value(save.doc).unwrap();
    let cup: de1_domain::RecipeCupSave = serde_json::from_value(save.cup).unwrap();
    for (recipe, undo) in [(&stored, false), (&doc, true)] {
        let t = now(crate::duration_to_ms(core.clock) + 1);
        let profiles = BTreeMap::from([(STEP.to_owned(), a())]);
        let facts = RecipeFacts::default();
        let _ = core
            .recipe_saved(recipe.clone(), profiles, &facts, &cup, undo, t)
            .unwrap();
        stored_all(&mut core);
        let _ = pick(&mut core, Some(recipe));
        settle(&mut core);
        assert_eq!(line(&core).is_some(), undo);
        assert_eq!(core.recipe_done_save(&doc).is_some(), undo);
    }
}

/// A recipe on the bag's profile: with another bag's, or none, the values of
/// the cup that is Done aren't for its shot any more. An edit of the same
/// profile keeps them.
#[test]
fn a_faded_done_cup_ends_with_another_profile_for_its_shot() {
    let edited = CremaProfile {
        name: "A, edited".into(),
        ..a()
    };
    let b = json!({ STEP: profile("profile:b") });
    for (shots, stays) in [
        (json!({ STEP: edited }), true),
        (b, false),
        (json!({}), false),
    ] {
        let (mut core, doc) = ready(json!([on_the_bags()[0]]));
        let _ = set(&mut core, CupField::Dose, 20.0);
        settle(&mut core);
        pull(&mut core);
        fade(&mut core);
        assert!(line(&core).is_some() && core.recipe_done_save(&doc).is_some());
        let json = serde_json::to_string(&doc).unwrap();
        let t = crate::duration_to_ms(at(&core));
        let _ = core
            .set_picked_recipe_json(Some(&json), Some(&shots.to_string()), t)
            .unwrap();
        assert_eq!(line(&core).is_some(), stays, "{shots}");
        assert_eq!(core.recipe_done_save(&doc).is_some(), stays, "{shots}");
    }
}

/// Milk set on the ready card, before any Start: as the ready card's own.
fn set_waiting(core: &mut CremaCore, g: impl Into<Option<f32>>) -> Result<(), String> {
    let t = now(crate::duration_to_ms(core.clock) + 1);
    let to = g.into().map(SteamSetTo::MilkG);
    match core.recipe_set_steam_step("", MILK, to, t) {
        Ok(RecipeHandChange::Observed(events)) if events.is_empty() => Ok(()),
        Err(RecipeActionError::Refused(message)) => Err(message),
        other => panic!("{other:?}"),
    }
}

fn milk_shown(core: &CremaCore, doc: &RecipeDoc) -> (Option<String>, bool) {
    let chip = cup_view(core, 0).chip;
    (chip, row(&card(core, doc), MILK).contains("150 g"))
}

/// Milk set on a picked recipe waits for its Start, on the chip and the card;
/// ↺, Reset, another pick and their Undo do as they do for an armed one.
#[test]
fn milk_set_before_the_first_start_waits_for_it() {
    let other = RecipeDoc {
        id: "recipe:other".into(),
        ..doc(with_milk())
    };
    let (mut core, doc) = picked(with_milk());
    assert!(core.recipe_run_view().is_none());
    set_waiting(&mut core, 150.0).unwrap();
    let set = milk_shown(&core, &doc);
    assert!(set.0.is_some() && set.1, "{set:?}");
    assert!(core.take_recipe_session_change().is_none());
    // The chip's ↺, by the run view's id.
    let (run, t) = (run_id(&core), now(crate::duration_to_ms(core.clock) + 1));
    let _ = core.recipe_set_steam_step(&run, MILK, None, t).unwrap();
    assert_eq!(milk_shown(&core, &doc), (None, false));
    // Reset, and its Undo over a newer value.
    set_waiting(&mut core, 150.0).unwrap();
    let t = at(&core);
    let _ = core.reset_cup(t);
    assert_eq!(milk_shown(&core, &doc), (None, false));
    set_waiting(&mut core, 160.0).unwrap();
    let t = at(&core);
    assert_eq!(core.cup_undo_refusal(t), None);
    let _ = core.undo_cup_end(t);
    assert_eq!(milk_shown(&core, &doc), set);
    // Another pick, and its Undo; not over that recipe's own milk.
    let out = pick(&mut core, Some(&other));
    let says = "This cup\u{2019}s 150 g milk cleared";
    assert_eq!(cleared(&out).as_deref(), Some(says));
    assert_eq!(milk_shown(&core, &other), (None, false));
    let t = at(&core);
    let _ = core.undo_cup_end(t);
    let _ = pick(&mut core, Some(&doc));
    assert_eq!(milk_shown(&core, &doc), set);
    let _ = pick(&mut core, Some(&other));
    let (run, t) = (run_id(&core), now(crate::duration_to_ms(core.clock) + 1));
    let to = Some(SteamSetTo::MilkG(160.0));
    let stale = core.recipe_set_steam_step(&run, MILK, to, t).unwrap_err();
    assert_eq!(stale, RecipeActionError::refused(MOVED_ON));
    set_waiting(&mut core, 160.0).unwrap();
    assert_eq!(core.cup_undo_refusal(at(&core)).unwrap().message, MOVED_ON);
    // Back by hand: the recipe's own.
    let _ = pick(&mut core, Some(&doc));
    assert_eq!(milk_shown(&core, &doc), (None, false));

    // Start takes it, and has the run's own id from then on.
    set_waiting(&mut core, 150.0).unwrap();
    armed(&mut core, &doc);
    assert_eq!(cup_view(&core, 0).chip, set.0);
    let run = core.user_session.recipe_run.as_ref().unwrap();
    let to: Vec<_> = run.steam_set().collect();
    assert_eq!(to, [(MILK, SteamSetTo::MilkG(150.0))]);
    assert_eq!(set_waiting(&mut core, 170.0), Err(MOVED_ON.to_owned()));
}

/// An armed run with nothing prepared on the DE1 isn't replaced either.
#[test]
fn milk_with_no_run_id_never_replaces_an_armed_run() {
    let (mut core, doc) = picked(json!([with_milk()[1]]));
    let t = now(crate::duration_to_ms(core.clock) + 1);
    let (arm, facts) = (RunArm::default(), RecipeFacts::default());
    core.recipe_attributed_arm_with_profiles(doc, arm, BTreeMap::new(), &facts, &authority(), t)
        .unwrap();
    stored_all(&mut core);
    let run = run_id(&core);
    assert_eq!(set_waiting(&mut core, 150.0), Err(MOVED_ON.to_owned()));
    assert_eq!(run_id(&core), run);
}

/// Save's recipe as the library holds it, and the word the shell passes on.
fn saved_as(save: QuickSaveRecipe) -> (RecipeDoc, de1_domain::RecipeCupSave) {
    let stored = RecipeDoc::from_value(save.doc).unwrap();
    (stored, serde_json::from_value(save.cup).unwrap())
}

/// The library has `recipe`: the pick and the Save's own word, in either order.
fn store(
    core: &mut CremaCore,
    recipe: &RecipeDoc,
    cup: &de1_domain::RecipeCupSave,
    undo: bool,
    pick_first: bool,
) {
    assert!(!cup.run_id.is_empty(), "the shells tell only of a run");
    if pick_first {
        assert_eq!(pick(core, Some(recipe)).commands, Vec::new());
    }
    let t = now(crate::duration_to_ms(core.clock) + 1);
    let profiles = BTreeMap::from([(STEP.to_owned(), a())]);
    let facts = RecipeFacts::default();
    let told = core.recipe_saved(recipe.clone(), profiles, &facts, cup, undo, t);
    let Ok(RecipeHandChange::Checkpoint { output, .. }) = told else {
        panic!("{told:?}");
    };
    assert_eq!(output.commands, Vec::new());
    stored_all(core);
    if !pick_first {
        assert_eq!(pick(core, Some(recipe)).commands, Vec::new());
    }
}

/// Save before the first Start writes the milk that waits, alone or with the
/// dose. The recipe has it then: nothing is changed, and Start runs it as the
/// recipe's own. Undo brings back all of it.
#[test]
fn a_save_before_start_writes_the_milk_too() {
    for (dose, pick_first) in [(false, true), (false, false), (true, true), (true, false)] {
        let case = format!("dose: {dose}, pick first: {pick_first}");
        let (mut core, doc) = picked(with_milk());
        if dose {
            let _ = set(&mut core, CupField::Dose, 20.0);
        }
        set_waiting(&mut core, 150.0).unwrap();
        let chip = cup_view(&core, 0).chip;
        let save = plan(&core, &doc);
        assert!(save.changed && !save.copy, "{case}");
        assert_eq!(save.doc["steps"][1]["milkG"], json!(150.0), "{case}");
        let shot = if dose { (20.0, 40.0) } else { (18.0, 36.0) };
        assert_eq!(saved_shot(&save).0, Some(shot.0), "{case}");
        let (stored, cup) = saved_as(save);

        store(&mut core, &stored, &cup, false, pick_first);
        assert_eq!(milk_shown(&core, &stored), (None, true), "{case}");
        assert_eq!(shows(&core, &stored), shot, "{case}");
        assert!(!plan(&core, &stored).changed, "{case}");

        store(&mut core, &doc, &cup, true, pick_first);
        assert_eq!(milk_shown(&core, &doc), (chip, true), "{case}");
        assert_eq!(shows(&core, &doc), shot, "{case}");
        assert!(plan(&core, &doc).changed, "{case}");

        // Saved again, then Start: once, and not as this cup's own.
        let (stored, cup) = saved_as(plan(&core, &doc));
        store(&mut core, &stored, &cup, false, pick_first);
        armed(&mut core, &stored);
        assert_eq!(cup_view(&core, 0).chip, None, "{case}");
        let run = core.user_session.recipe_run.as_ref().unwrap();
        assert_eq!(run.steam_set().count(), 0, "{case}");
        assert!(row(&card(&core, &stored), MILK).contains("150 g"), "{case}");
        assert!(!plan(&core, &stored).changed, "{case}");
    }
}

/// A recipe of milk alone, with no Shot step, saves it too.
#[test]
fn a_save_before_start_writes_the_milk_of_a_recipe_with_no_shot() {
    let (mut core, doc) = picked(json!([with_milk()[1]]));
    assert_eq!(core.recipe_quick_save(&doc), None);
    set_waiting(&mut core, 150.0).unwrap();
    let save = plan(&core, &doc);
    assert_eq!(save.doc["steps"][0]["milkG"], json!(150.0));
}

/// A built-in's Save is a copy with the milk in it, on the profile the bag
/// gives now, not at the time the milk was set.
#[test]
fn a_built_ins_copy_before_start_has_the_milk() {
    for dose in [false, true] {
        let (mut core, doc) = picked(with_milk());
        let of = |profile: &str| {
            let mut doc = RecipeDoc {
                id: "builtin:drink-latte".into(),
                ..doc.clone()
            };
            if let StepKind::Shot(shot) = &mut doc.steps[0].kind {
                shot.profile = de1_domain::ProfileChoice::Profile {
                    id: profile.into(),
                    name: "Bag".into(),
                    extra: Default::default(),
                };
            }
            doc
        };
        let body = |id: &str| CremaProfile {
            id: id.into(),
            ..a()
        };
        let _ = pick_with(&mut core, &of("profile:a"), &a());
        set_waiting(&mut core, 150.0).unwrap();
        let latte = of("profile:b");
        let _ = pick_with(&mut core, &latte, &body("profile:b"));
        if dose {
            let (t, w) = (at(&core), wall(&core));
            let _ = core.set_cup_value(CupField::Dose, Some(20.0), t, w);
        }
        let save = plan(&core, &latte);
        assert!(save.copy && save.changed);
        assert_eq!(save.keep_run, None);
        assert_eq!(save.doc["steps"][0]["profile"]["id"], "profile:b");
        assert_eq!(save.doc["steps"][1]["milkG"], json!(150.0));
        assert_eq!(saved_shot(&save).0, Some(if dose { 20.0 } else { 18.0 }));
        // The copy is picked: the milk is its own, and none waits for it.
        let copy = RecipeDoc {
            id: "recipe:copy".into(),
            ..saved_as(save).0
        };
        let _ = pick_with(&mut core, &copy, &body("profile:b"));
        assert_eq!(milk_shown(&core, &copy), (None, true));
        assert!(!plan(&core, &copy).changed);
    }
}

/// Seconds go to a step that steams for a time. A recipe has no place for
/// them on a step by milk: Save says nothing changed, and they stay this
/// cup's. A value the edited recipe no longer takes is dropped from both.
#[test]
fn a_save_before_start_never_claims_what_it_cannot_write() {
    let timed = json!([grams()[0], {"id": MILK, "kind": "steam", "steamS": 20}]);
    for (steps, writes) in [(timed.clone(), true), (with_milk(), false)] {
        let (mut core, doc) = picked(steps);
        let t = now(crate::duration_to_ms(core.clock) + 1);
        let to = Some(SteamSetTo::SteamS(25.0));
        let _ = core.recipe_set_steam_step("", MILK, to, t).unwrap();
        let save = plan(&core, &doc);
        assert_eq!(save.changed, writes);
        assert_eq!(save.doc["steps"][1]["steamS"] == json!(25.0), writes);
        assert!(cup_view(&core, 0).chip.is_some());
    }
    let (mut core, _) = picked(with_milk());
    set_waiting(&mut core, 150.0).unwrap();
    let edited = doc(timed);
    let _ = pick(&mut core, Some(&edited));
    assert_eq!(cup_view(&core, 0).chip, None);
    assert!(!plan(&core, &edited).changed);
}

/// The word of a Save made before Start, late: the cup that is Done since
/// keeps its own Save.
#[test]
fn a_save_from_before_start_leaves_dones_save() {
    let (mut core, doc) = picked(json!([grams()[0], with_milk()[1]]));
    set_waiting(&mut core, 150.0).unwrap();
    let (stored, cup) = saved_as(plan(&core, &doc));
    armed(&mut core, &doc);
    let _ = set(&mut core, CupField::Dose, 20.0);
    settle(&mut core);
    pull(&mut core);
    tap(&mut core, MILK, RunActionKind::Skip);
    assert!(done(&core) && line(&core).is_some());
    for (recipe, undo) in [(&stored, false), (&doc, true)] {
        store(&mut core, recipe, &cup, undo, true);
        assert_eq!(done_writes(&core, recipe), TWENTY, "undo: {undo}");
        assert!(line(&core).is_some(), "undo: {undo}");
    }
}

/// A value the step doesn't take changes nothing, and neither does milk with
/// a profile on Brew.
#[test]
fn milk_before_the_first_start_is_refused_as_for_an_armed_run() {
    let (mut core, doc) = picked(with_milk());
    set_waiting(&mut core, 150.0).unwrap();
    let set = milk_shown(&core, &doc);
    assert!(set_waiting(&mut core, 9_999.0).is_err());
    assert_eq!(milk_shown(&core, &doc), set);
    let _ = pick(&mut core, None);
    assert_eq!(set_waiting(&mut core, 150.0), Err(MOVED_ON.to_owned()));
}

/// 7: the milk alone, reset while the shot runs, comes back on its own.
#[test]
fn milk_reset_during_the_shot_is_undone_during_it() {
    let (mut core, _) = ready(with_milk());
    let _ = set(&mut core, CupField::Dose, 20.0);
    set_milk(&mut core, 150.0);
    settle(&mut core);
    let t = crate::duration_to_ms(core.clock);
    let _ = core.on_notification(Source::De1State, &[4, 5], t + 100);
    let _ = core.on_notification(Source::De1ShotSample, &SAMPLE, t + 350);
    let now = at(&core);
    assert!(ended(&core.reset_cup(now)));
    assert_eq!(core.cup_undo_refusal(now), None);
    let _ = core.undo_cup_end(now);
    let chip = cup_view(&core, 0).chip;
    let all = "This cup \u{b7} 20 g \u{b7} 40 g \u{b7} 150 g milk";
    assert_eq!(chip.as_deref(), Some(all));
}

/// What a pick told the shell it cleared, in words.
fn cleared(out: &CoreOutput) -> Option<String> {
    out.events.iter().find_map(|e| match e {
        Event::CupEnded { ended, steam, .. } => {
            de1_domain::cup_cleared_line(&de1_domain::CupClearedInput {
                ended: *ended,
                steam: steam.clone(),
                ..Default::default()
            })
        }
        _ => None,
    })
}

/// 8: another recipe ends the milk with the rest, and that pick's Undo brings
/// both back, to this recipe only.
#[test]
fn another_pick_ends_the_milk_and_its_undo_brings_it_back() {
    let other = RecipeDoc {
        id: "recipe:other".into(),
        ..doc(with_milk())
    };
    for shot in [false, true] {
        let (mut core, doc) = ready(with_milk());
        if shot {
            let _ = set(&mut core, CupField::Dose, 20.0);
        }
        set_milk(&mut core, 150.0);
        let chip = cup_view(&core, 0).chip;
        let leave = |core: &mut CremaCore, to: &RecipeDoc| {
            let request = de1_domain::PickRequest {
                target: de1_domain::PickTarget::Recipe,
                id: to.id.clone(),
                origin: de1_domain::PickOrigin::Picker,
                bag_changes_profile: None,
            };
            let t = now(crate::duration_to_ms(core.clock) + 1);
            let _ = core.commit_pick(&request, t).unwrap();
            stored_all(core);
            pick(core, Some(to))
        };
        let out = leave(&mut core, &other);
        let says = if shot {
            "This cup\u{2019}s 20 g dose, 40 g, 150 g milk cleared"
        } else {
            "This cup\u{2019}s 150 g milk cleared"
        };
        assert_eq!(cleared(&out).as_deref(), Some(says));
        assert_eq!(cup_view(&core, 0).chip, None);
        assert_eq!(shows(&core, &other), (18.0, 36.0));

        // As the shell does: Undo, then the recipe from before again.
        let now = at(&core);
        assert_eq!(core.cup_undo_refusal(now), None);
        let out = core.undo_cup_end(now);
        assert!(out.events.iter().any(|e| matches!(e, Event::CupChanged)));
        assert!(cup_view(&core, 0).chip.is_none_or(|c| !c.contains("milk")));
        let _ = pick(&mut core, Some(&doc));
        assert_eq!(cup_view(&core, 0).chip, chip, "before it is armed");
        assert!(row(&card(&core, &doc), MILK).contains("150 g"));
        armed(&mut core, &doc);
        assert_eq!(cup_view(&core, 0).chip, chip, "and after");

        // Not onto another recipe's steps, once that one is armed.
        let _ = leave(&mut core, &other);
        armed(&mut core, &other);
        let now = at(&core);
        let refused = core.cup_undo_refusal(now).expect("refused");
        assert_eq!(refused.message, MOVED_ON);
        assert_eq!(core.undo_cup_end(now), CoreOutput::default());
        assert_eq!(cup_view(&core, 0).chip, None);
        // Nor by itself, with no Undo.
        let _ = leave(&mut core, &doc);
        armed(&mut core, &doc);
        assert_eq!(cup_view(&core, 0).chip, None);
    }
}

/// 9: History has the water the DE1 was asked for, with the shot skipped too.
#[test]
fn history_has_the_water_that_was_asked_for() {
    let mut steps = grams();
    let hand = json!({"id": "s_hand0001", "kind": "instruction", "body": "Wipe"});
    steps.as_array_mut().unwrap().insert(0, hand);
    let (mut core, doc) = ready(steps);
    let _ = set(&mut core, CupField::Dose, 20.0);
    tap(&mut core, "s_hand0001", RunActionKind::Start);
    tap(&mut core, "s_hand0001", RunActionKind::Next);
    tap(&mut core, STEP, RunActionKind::Skip);
    assert_eq!(water(&core, &doc).0, Some(120.0));
    let mut out = CoreOutput::default();
    let t = core.clock + ms(1_000);
    core.recipe_rowless_started(MachineSession::Water, t, &mut out);
    let ran = Duration::from_secs(8);
    let end = t + ms(9_000);
    core.recipe_rowless_completed(MachineSession::Water, ran, None, end, &mut out);
    let closed = std::iter::from_fn(|| core.take_recipe_session_change())
        .flat_map(|change| change.events)
        .find_map(|event| match event {
            RunEvent::Closed(closed) => Some(closed),
            _ => None,
        });
    let parts = closed.expect("the run closed").record.parts;
    let asked = parts.iter().find_map(|part| match part {
        de1_domain::RunPart::Known(p) => match &p.detail {
            de1_domain::PartDetail::Water { asked_g, .. } => *asked_g,
            _ => None,
        },
        _ => None,
    });
    assert_eq!(asked, Some(120.0));
}

// ── Every order ─────────────────────────────────────────────────────────

/// How this cup's shot came to be, and what of it Save may keep.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Cup {
    /// 20 g typed.
    Typed,
    /// 20 g typed, the yield kept.
    Kept,
    /// 20 g typed, and 45 g out.
    Yield,
    /// 20 g weighed, the yield scaled.
    Weighed,
    /// The same, half an hour before the shot.
    Expired,
}

/// What happens after the shot, in every order.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Then {
    /// Redo or Back, 22 g typed for it, and Skip.
    Repeat(RunActionKind),
    /// 17 g weighed for the next cup.
    Weigh,
    /// The app restarted.
    Restart,
    /// The recipe's last step passed: Done.
    Finish,
}

fn orders(of: &[Then]) -> Vec<Vec<Then>> {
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

/// Whatever comes after the shot, and in whatever order, it stays the shot
/// that was made: on its card, in its water, and in what Save and Done write.
#[test]
fn what_was_made_stays_what_was_made() {
    let mut seen = 0;
    for cup in [
        Cup::Typed,
        Cup::Kept,
        Cup::Yield,
        Cup::Weighed,
        Cup::Expired,
    ] {
        let (yields, writes) = match cup {
            Cup::Typed => (40.0, TWENTY),
            Cup::Kept => (36.0, Some((Some(20.0), Some(YieldTarget::Grams(36.0))))),
            Cup::Yield => (45.0, Some((Some(20.0), Some(YieldTarget::Grams(45.0))))),
            Cup::Weighed | Cup::Expired => (40.0, None),
        };
        for repeat in [RunActionKind::Redo, RunActionKind::Back] {
            let then = [
                Then::Repeat(repeat),
                Then::Weigh,
                Then::Restart,
                Then::Finish,
            ];
            for order in orders(&then) {
                let why = format!("{cup:?}, {order:?}");
                let (mut core, doc) = ready(grams());
                if matches!(cup, Cup::Weighed | Cup::Expired) {
                    weigh(&mut core, 20.0);
                    let _ = put(&mut core, RecipeShotSet::KeepYield { keep: false }).unwrap();
                } else {
                    let _ = set(&mut core, CupField::Dose, 20.0);
                }
                match cup {
                    Cup::Kept => {
                        let _ = put(&mut core, RecipeShotSet::KeepYield { keep: true }).unwrap();
                    }
                    Cup::Yield => drop(set(&mut core, CupField::Yield, 45.0)),
                    Cup::Expired => expire(&mut core),
                    _ => {}
                }
                settle(&mut core);
                pull(&mut core);
                stored_all(&mut core);
                for step in order {
                    match step {
                        Then::Repeat(_) if done(&core) => continue,
                        Then::Repeat(kind) => {
                            let back = kind == RunActionKind::Back;
                            tap(&mut core, if back { "s_water001" } else { STEP }, kind);
                            let _ = set(&mut core, CupField::Dose, 22.0);
                            tap(&mut core, STEP, RunActionKind::Skip);
                        }
                        Then::Weigh => weigh(&mut core, 17.0),
                        Then::Restart => core = relaunched(&mut core, &doc),
                        Then::Finish => tap(&mut core, "s_water001", RunActionKind::Skip),
                    }
                    if done(&core) {
                        assert_eq!(done_writes(&core, &doc), writes, "{why} at {step:?}");
                        assert_eq!(line(&core).is_some(), writes.is_some(), "{why}");
                        continue;
                    }
                    assert_eq!(shows(&core, &doc), (20.0, yields), "{why} at {step:?}");
                    assert_eq!(water(&core, &doc).0, Some(yields * 3.0), "{why}");
                    let save = plan(&core, &doc);
                    assert_eq!(save.changed, writes.is_some(), "{why} at {step:?}");
                    if let Some(writes) = writes {
                        assert_eq!(saved_shot(&save), writes, "{why} at {step:?}");
                    }
                }
                seen += 1;
            }
        }
    }
    assert_eq!(seen, 240);
}

/// A reset's Undo, among an edit, a weigh and another pick, in every order: it
/// is the reset cup again, or nothing moves and it says why.
#[test]
fn every_undo_is_whole_or_nothing() {
    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Do {
        Edit,
        Weigh,
        Away,
        Start,
        Undo,
    }
    let all = [Do::Edit, Do::Weigh, Do::Away, Do::Start];
    let mut undone = 0;
    // Every set of them before the Undo, both ways round.
    for some in 0..16_usize {
        for reverse in [false, true] {
            let mut ops: Vec<Do> = (0..4)
                .filter(|i| some & (1 << i) != 0)
                .map(|i| all[i])
                .collect();
            if reverse {
                ops.reverse();
            }
            ops.push(Do::Undo);
            let (mut core, doc) = ready(with_milk());
            let _ = set(&mut core, CupField::Dose, 20.0);
            set_milk(&mut core, 150.0);
            let chip = cup_view(&core, 0).chip;
            let now = at(&core);
            let _ = core.reset_cup(now);
            settle(&mut core);
            let mut newer = false;
            for op in &ops {
                match op {
                    // Refused once it was started.
                    Do::Edit => {
                        let (field, value) = (CupField::Yield, Some(50.0));
                        let _ = put(&mut core, RecipeShotSet::Value { field, value });
                    }
                    Do::Weigh => weigh(&mut core, 17.0),
                    Do::Away => {
                        let other = RecipeDoc {
                            id: "recipe:other".into(),
                            ..doc.clone()
                        };
                        // Of an edit made since, and that has its own Undo.
                        newer = ended(&pick(&mut core, Some(&other)));
                    }
                    Do::Start => start(&mut core),
                    Do::Undo => {
                        let (now, before) = (at(&core), core.cup().clone());
                        let was = cup_view(&core, 0).chip;
                        let refused = core.cup_undo_refusal(now);
                        let out = core.undo_cup_end(now);
                        let Some(refused) = refused else {
                            if newer {
                                assert_eq!(core.cup().changes.yield_g, Some(50.0));
                                continue;
                            }
                            assert_eq!(cup_view(&core, 0).chip, chip, "{ops:?}");
                            undone += 1;
                            continue;
                        };
                        assert_eq!(out, CoreOutput::default(), "{ops:?}");
                        assert_eq!(core.cup(), &before, "{ops:?}");
                        assert_eq!(cup_view(&core, 0).chip, was, "{ops:?}");
                        let locked = refused.message == SHOT_DOSE_LOCKED;
                        assert_eq!(locked, ops.contains(&Do::Start), "{ops:?}");
                        // Only while there is something to wait for.
                        let waits = locked && before.last_ended.is_some();
                        assert_eq!(refused.waits, waits, "{ops:?}");
                    }
                }
            }
        }
    }
    assert_eq!(undone, 2, "with nothing in between only");
}
