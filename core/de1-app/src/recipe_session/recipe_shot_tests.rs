//! This cup's dose, yield and milk for a recipe with one Shot step (#1494),
//! through the real pick, arm, start, shot, Done and relay paths. The recipe
//! is 18 g → 36 g on profile A, with hot water × 3 behind it.
use de1_domain::{CupField, QuickSaveRecipe, RecipeRunView, RecipeShotSet, StepKind, YieldTarget};

use super::*;
use crate::recipe_session::RecipeHandChange;

const RECIPE: &str = "recipe:t";
const STEP: &str = "s_shot0001";
const MILK: &str = "s_steam001";
const NONE: CupChanges = CupChanges {
    dose: None,
    yield_g: None,
    ratio: None,
    brew_temp: None,
    preinf: None,
};

fn a() -> CremaProfile {
    CremaProfile {
        dose: 18.0,
        yield_out: 36.0,
        ..profile("profile:a")
    }
}

fn long_black(target: Value) -> Value {
    json!([
        {"id": STEP, "kind": "shot", "doseG": 18, "yieldTarget": target,
         "profile": {"type": "profile", "id": "profile:a", "name": "A"}},
        {"id": "s_water001", "kind": "water", "amount": {"mode": "timesShot", "value": 3}}
    ])
}

fn grams() -> Value {
    long_black(json!({"mode": "grams", "value": 36}))
}

fn at(core: &CremaCore) -> Duration {
    core.clock + ms(10)
}

fn wall(core: &CremaCore) -> u64 {
    WALL0 + crate::duration_to_ms(at(core))
}

fn pick(core: &mut CremaCore, doc: Option<&RecipeDoc>) -> CoreOutput {
    let json = doc.map(|d| serde_json::to_string(d).unwrap());
    let shots: serde_json::Map<String, Value> = (doc.iter().flat_map(|d| &d.steps))
        .filter(|s| matches!(s.kind, StepKind::Shot(_)))
        .map(|s| (s.id.clone(), serde_json::to_value(a()).unwrap()))
        .collect();
    let shots = Value::from(shots).to_string();
    let now = crate::duration_to_ms(at(core));
    core.set_picked_recipe_json(json.as_deref(), Some(&shots), now)
        .unwrap()
}

fn put(core: &mut CremaCore, set: RecipeShotSet) -> Result<CoreOutput, String> {
    let (now, wall) = (at(core), wall(core));
    core.set_recipe_shot(RECIPE, STEP, set, now, wall)
}

fn set(core: &mut CremaCore, field: CupField, value: impl Into<Option<f32>>) -> CoreOutput {
    let value = value.into();
    put(core, RecipeShotSet::Value { field, value }).unwrap()
}

/// The recipe `steps` picked and not armed, with another profile on the DE1.
fn picked(steps: Value) -> (CremaCore, RecipeDoc) {
    let mut core = synced(&profile("profile:daily"));
    core.set_shot_selections(de1_domain::ShotSelections::default());
    let doc = doc(steps);
    let _ = pick(&mut core, Some(&doc));
    (core, doc)
}

/// What Start does first: arm the pick, and prepare its shot.
fn armed(core: &mut CremaCore, doc: &RecipeDoc) {
    let now = now(crate::duration_to_ms(at(core)));
    core.recipe_attributed_arm_with_profiles(
        doc.clone(),
        RunArm::default(),
        BTreeMap::from([(STEP.to_owned(), a())]),
        &RecipeFacts::default(),
        &authority(),
        now,
    )
    .expect("armed");
    let t = crate::duration_to_ms(core.clock);
    let _ = core.on_tick(t + 1_000);
    let out = core.on_tick(t + 2_000);
    if uploads(&out) > 0 {
        let _ = ack(core, &out, t + 2_100);
    }
    while core.take_recipe_session_change().is_some() {}
}

/// Armed and prepared.
fn ready(steps: Value) -> (CremaCore, RecipeDoc) {
    let (mut core, doc) = picked(steps);
    armed(&mut core, &doc);
    (core, doc)
}

fn card(core: &CremaCore, doc: &RecipeDoc) -> RecipeRunView {
    if core.recipe_selected_run().is_some() {
        return core.recipe_run_view().unwrap();
    }
    let request = json!({"doc": doc}).to_string();
    serde_json::from_str(&core.recipe_ready_view_json(&request).unwrap()).unwrap()
}

fn row(view: &RecipeRunView, id: &str) -> String {
    let step = view.steps.iter().find(|s| s.id == id).unwrap();
    step.primary.clone().unwrap_or_default()
}

/// This cup's dose and yield, as the card has them.
fn shows(core: &CremaCore, doc: &RecipeDoc) -> (f32, f32) {
    let shot = card(core, doc).shot.expect("the shot");
    (shot.dose_g, shot.yield_g)
}

fn cup_view(core: &CremaCore, after_ms: u64) -> de1_domain::CupView {
    core.cup_view(&de1_domain::CupViewRequest {
        defaults: BrewDefaults::default(),
        grind: None,
        now_ms: WALL0 + crate::duration_to_ms(core.clock) + after_ms,
        tz_offset_min: 0,
        temp_unit: "C".into(),
        weight_unit: "g".into(),
    })
}

fn plan(core: &CremaCore, stored: &RecipeDoc) -> QuickSaveRecipe {
    core.recipe_quick_save(stored).expect("something to save")
}

fn saved_shot(plan: &QuickSaveRecipe) -> (Option<f32>, Option<YieldTarget>) {
    let doc = RecipeDoc::from_value(plan.doc.clone()).unwrap();
    let step = doc.steps.iter().find(|s| s.id == STEP).unwrap();
    match &step.kind {
        StepKind::Shot(s) => (s.dose_g, s.yield_target.as_ref().map(|y| y.target)),
        _ => unreachable!(),
    }
}

fn ended(out: &CoreOutput) -> bool {
    out.events
        .iter()
        .any(|e| matches!(e, Event::CupEnded { .. }))
}

/// A tap on Start: the DE1 hasn't begun.
fn start(core: &mut CremaCore) {
    let now = at(core);
    let _ = core.start_shot(&a(), &NONE, now);
}

/// The shot begins, runs and stops.
fn pull(core: &mut CremaCore) {
    let t = crate::duration_to_ms(core.clock);
    let _ = real_shot(core, t + 100);
    let _ = core.on_tick(t + 12_300);
    let _ = core.on_tick(t + 16_300);
}

// ── Before Start ────────────────────────────────────────────────────────

/// Set while the recipe is only picked, the values are on its card at once and
/// go to the DE1 with its prepare, not before (#1490).
#[test]
fn values_set_before_start_are_the_recipes_and_send_nothing() {
    let (mut core, doc) = picked(grams());
    assert_eq!(shows(&core, &doc), (18.0, 36.0));
    let before = desired(&core);
    let mut out = set(&mut core, CupField::Dose, 20.0);
    let tick = crate::duration_to_ms(core.clock) + 2_000;
    let ticked = core.on_tick(tick);
    out.commands.extend(ticked.commands);
    assert_eq!(out.commands, Vec::new());
    assert_eq!(
        desired(&core),
        before,
        "the profile on the DE1 is as it was"
    );

    let view = card(&core, &doc);
    assert!(
        row(&view, STEP).contains("20 \u{2192} 40 g"),
        "{}",
        row(&view, STEP)
    );
    assert!(row(&view, "s_water001").contains("120 g"));
    let shot = view.shot.unwrap();
    assert_eq!(shot.line.as_deref(), Some("Yield follows: 40 g \u{b7} 1:2"));
    let water = shot.water.unwrap().line;
    assert_eq!(water, "Hot water 120 g \u{b7} 160 g in the cup");
    let chip = cup_view(&core, 0).chip;
    assert_eq!(chip.as_deref(), Some("This cup \u{b7} 20 g \u{b7} 40 g"));
    let preview = core
        .recipe_shot_preview(super::super::ShotPreviewRequest {
            doc: serde_json::to_value(&doc).unwrap(),
            shot_profiles: BTreeMap::from([(STEP.to_owned(), a())]),
            defaults: BrewDefaults::default(),
        })
        .unwrap()
        .unwrap();
    assert_eq!(
        (preview.cup.dose.value, preview.cup.yield_g.value),
        (20.0, 40.0)
    );

    armed(&mut core, &doc);
    assert_eq!(shows(&core, &doc), (20.0, 40.0));
    assert_eq!(stop_g(&core), 40.0);
    assert_eq!(core.shot_dose_g(), Some(20.0));
    let view = card(&core, &doc);
    assert!(row(&view, STEP).contains("20 \u{2192} 40 g"));
    assert!(row(&view, "s_water001").contains("120 g"));
}

/// Quick Controls go to the same set.
#[test]
fn quick_controls_set_the_picked_recipes_shot() {
    let (mut core, doc) = picked(grams());
    let (now, w) = (at(&core), wall(&core));
    let _ = core.set_cup_value(CupField::Dose, Some(20.0), now, w);
    assert!(core.cup().is_for_step(RECIPE, STEP));
    assert_eq!(shows(&core, &doc), (20.0, 40.0));
    let (now, w) = (at(&core), wall(&core));
    let _ = core.set_cup_value(CupField::Yield, Some(42.0), now, w);
    assert_eq!(shows(&core, &doc), (20.0, 42.0));
}

/// A profile's own changes were never the recipe's: they end with the pick,
/// and Undo has them. The DE1 follows as on a Reset: its stop and the hot
/// water's packet at once, the upload once it settles.
#[test]
fn a_profiles_changes_end_when_a_recipe_is_picked() {
    let mut core = synced(&profile("profile:a"));
    let (now, w) = (at(&core), wall(&core));
    let _ = core.set_cup_value(CupField::Yield, Some(50.0), now, w);
    let doc = doc(grams());
    let out = pick(&mut core, Some(&doc));
    assert!(ended(&out));
    assert_eq!((uploads(&out), out.commands.len()), (0, 1));
    assert_eq!(stop_g(&core), 36.0);
    assert_eq!(shows(&core, &doc), (18.0, 36.0));
    armed(&mut core, &doc);
    assert_eq!(stop_g(&core), 36.0);
}

#[test]
fn another_pick_ends_them_with_undo_and_the_same_one_keeps_them() {
    let (mut core, first) = picked(grams());
    let _ = set(&mut core, CupField::Dose, 20.0);
    assert!(!ended(&pick(&mut core, Some(&first))));
    let mut other = first.clone();
    other.id = "recipe:other".into();
    let out = pick(&mut core, Some(&other));
    assert!(ended(&out));
    assert_eq!(shows(&core, &other), (18.0, 36.0));
    // Undo, and the shell picks the first again.
    let now = at(&core);
    let _ = core.undo_cup_end(now);
    let _ = pick(&mut core, Some(&first));
    assert_eq!(shows(&core, &first), (20.0, 40.0));
    // A profile, too.
    assert!(ended(&pick(&mut core, None)));
    assert!(core.cup().changes.is_empty());
}

#[test]
fn a_recipe_with_two_shots_is_as_before() {
    let mut steps = grams();
    let mut second = steps[0].clone();
    second["id"] = json!("s_shot0002");
    steps.as_array_mut().unwrap().push(second);
    let (mut core, doc) = picked(steps);
    assert_eq!(card(&core, &doc).shot, None);
    let value = RecipeShotSet::Value {
        field: CupField::Dose,
        value: Some(20.0),
    };
    let refused = put(&mut core, value).unwrap_err();
    assert_eq!(refused, "Another recipe is picked now");
}

/// Sleep, a relaunch and a DE1 that drops leave them.
#[test]
fn a_reset_and_a_relaunch_keep_them() {
    let (mut core, doc) = picked(grams());
    let _ = set(&mut core, CupField::Dose, 20.0);
    let _ = put(&mut core, RecipeShotSet::KeepYield { keep: true }).unwrap();
    core.reset();
    assert_eq!(shows(&core, &doc), (20.0, 36.0));

    let blob = core.cup_json();
    let mut core = CremaCore::new_app_start(1);
    let _ = core.load_cup_json(Some(&blob), ms(10));
    let _ = pick(&mut core, Some(&doc));
    assert_eq!(shows(&core, &doc), (20.0, 36.0));
    assert!(!core.shot_starting());
}

// ── The lock ────────────────────────────────────────────────────────────

/// From the moment Start is accepted no setter, Reset, weigh or remote moves
/// the shot; a start that ends without one frees it, with the weigh.
#[test]
fn an_accepted_start_locks_the_shot_until_it_ends() {
    let (mut core, doc) = ready(grams());
    let _ = set(&mut core, CupField::Dose, 20.0);
    let t = crate::duration_to_ms(core.clock);
    let out = core.on_tick(t + 1_000);
    assert_eq!(uploads(&out), 0, "the DE1 holds the same frames");
    start(&mut core);
    assert!(core.shot_starting());

    let locked = "The shot has started, so it can\u{2019}t change now";
    for set in [
        RecipeShotSet::Value {
            field: CupField::Dose,
            value: Some(21.0),
        },
        RecipeShotSet::Value {
            field: CupField::Yield,
            value: None,
        },
        RecipeShotSet::KeepYield { keep: true },
    ] {
        assert_eq!(put(&mut core, set).unwrap_err(), locked);
    }
    assert_eq!(core.cup_change_refusal().as_deref(), Some(locked));
    let now = at(&core);
    assert_eq!(core.reset_cup(now), CoreOutput::default());
    let view = card(&core, &doc).shot.unwrap();
    assert!(!view.open);
    let line = "20 g \u{2192} 40 g for this cup";
    assert_eq!(view.locked_line.as_deref(), Some(line));
    // Beans on the dose scale now are the next cup's.
    let t = crate::duration_to_ms(core.clock);
    assert!(core.connect_dose_scale("BOOKOO_SC", &[]).is_some());
    for i in 0..=12 {
        let beans = crate::scale_trust_tests::bookoo(17.0);
        let _ = core.on_notification(Source::DoseScaleWeight, &beans, t + i * 100);
    }
    assert!(core.cup().held_reading.is_some());
    assert_eq!((shows(&core, &doc), stop_g(&core)), ((20.0, 40.0), 40.0));

    let _ = core.request_machine_state(de1_protocol::MachineState::Idle);
    assert!(!core.shot_starting());
    assert_eq!(core.cup_change_refusal(), None);
    // The weigh is newer than the typed dose, and is this cup's after all.
    let t = crate::duration_to_ms(core.clock);
    let _ = core.on_tick(t + 1_000);
    assert_eq!(core.cup().held_reading, None);
    assert_eq!(shows(&core, &doc), (17.0, 36.0));
    let _ = set(&mut core, CupField::Dose, 19.0);
    assert_eq!(shows(&core, &doc), (19.0, 38.0));
}

/// Started at the group head: locked once seen, to Done. Then the next cup is
/// the recipe's, and the line says so.
#[test]
fn a_group_head_shot_locks_when_seen_and_done_ends_the_cup() {
    let (mut core, doc) = ready(json!([grams()[0]]));
    let _ = set(&mut core, CupField::Dose, 20.0);
    let t = crate::duration_to_ms(core.clock);
    let out = core.on_tick(t + 1_000);
    assert_eq!(uploads(&out), 0, "the DE1 holds the same frames");
    let _ = core.on_notification(Source::De1State, &[4, 5], t + 1_200);
    let _ = core.on_notification(Source::De1ShotSample, &SAMPLE, t + 1_450);
    assert!(core.cup_change_refusal().is_some());
    assert_eq!(stop_g(&core), 40.0);
    let _ = core.on_notification(Source::De1State, &[2, 0], t + 13_000);
    let _ = core.on_tick(t + 14_000);
    let _ = core.on_tick(t + 18_000);
    assert!(core.recipe_run_view().unwrap().done.is_some());
    assert_eq!(core.cup_change_refusal(), None);
    assert_eq!(stop_g(&core), 36.0);
    let lines = cup_view(&core, 0).lines;
    assert_eq!(lines[0].text, "Back to 18 g \u{2192} 36 g for next cup");

    // Save on the Done card, 45 s later.
    let _ = core.on_tick(t + 63_000);
    assert!(!cup_view(&core, 0).lines.is_empty());
    let saves = core.recipe_done_save(&doc).expect("Done's Save");
    assert_eq!(
        saved_shot(&saves),
        (Some(20.0), Some(YieldTarget::Grams(40.0)))
    );
}

/// 61 s on: the Done card has faded, by the wake the shell gives the run.
fn fade(core: &mut CremaCore) {
    let t = crate::duration_to_ms(core.clock) + 61_000;
    let _ = core.on_tick(t);
    stored_all(core);
    let _ = core
        .recipe_live_hand_input(crate::RecipeHandInput::Tick, now(t), None)
        .unwrap();
    stored_all(core);
    assert!(core.recipe_run_view().unwrap().done.is_none());
}

/// The apps keep the card on screen past the core's fade.
#[test]
fn a_done_cup_can_be_saved_after_its_card_fades() {
    let (mut core, doc) = ready(json!([grams()[0]]));
    let lines = |core: &CremaCore| cup_view(core, 0).lines.len();
    let _ = set(&mut core, CupField::Dose, 20.0);
    pull(&mut core);
    assert!(core.recipe_run_view().unwrap().done.is_some());
    assert!(core.recipe_done_save(&doc).is_some());
    fade(&mut core);
    assert_eq!(lines(&core), 1);
    assert!(core.recipe_done_save(&doc).is_some());
    // A change for the next cup hides the line; taken off, it is back.
    let _ = set(&mut core, CupField::Dose, 19.0);
    assert_eq!(lines(&core), 0);
    let _ = set(&mut core, CupField::Dose, None);
    assert_eq!(lines(&core), 1);
    // Left open until the next day.
    let _ = core.on_tick(crate::duration_to_ms(core.clock) + 8 * 3_600_000);
    assert_eq!(lines(&core), 0);
    assert_eq!(core.recipe_done_save(&doc), None);
}

/// A relaunch mid-shot: the values are the shot's still, and still locked.
#[test]
fn a_relaunch_mid_shot_keeps_the_lock() {
    let (mut core, doc) = ready(grams());
    let _ = set(&mut core, CupField::Dose, 20.0);
    let t = crate::duration_to_ms(core.clock);
    let _ = core.on_notification(Source::De1State, &[4, 5], t + 100);
    let _ = core.on_notification(Source::De1ShotSample, &SAMPLE, t + 350);
    let checkpoint = core.recipe_local_checkpoint(now(t + 500)).unwrap();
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
        .recipe_resume_local(&saved, &stamp, now(1_000))
        .unwrap();
    let _ = pick(&mut core, Some(&doc));
    let _ = core.on_notification(Source::De1State, &[4, 5], 1_100);
    let _ = core.on_notification(Source::De1ShotSample, &SAMPLE, 1_350);
    assert!(core.cup_change_refusal().is_some());
    assert_eq!(core.cup().changes.dose, Some(20.0));
}

/// The DE1 drops out mid-shot, for a moment or for good: the values are the
/// shot's while it is away and once it is back pouring.
#[test]
fn a_link_lost_mid_shot_keeps_the_lock() {
    for reset in [false, true] {
        let (mut core, doc) = ready(grams());
        let _ = set(&mut core, CupField::Dose, 20.0);
        let t = crate::duration_to_ms(core.clock);
        let _ = core.on_notification(Source::De1State, &[4, 5], t + 100);
        let _ = core.on_notification(Source::De1ShotSample, &SAMPLE, t + 350);
        let _ = if reset {
            core.reset()
        } else {
            core.de1_link_lost()
        };
        let locked = |core: &mut CremaCore| {
            let dose = RecipeShotSet::Value {
                field: CupField::Dose,
                value: Some(15.0),
            };
            assert!(core.cup_change_refusal().is_some(), "reset: {reset}");
            assert!(put(core, dose).is_err(), "reset: {reset}");
            let now = at(core);
            assert!(!ended(&core.reset_cup(now)), "reset: {reset}");
            assert_eq!(shows(core, &doc), (20.0, 40.0), "reset: {reset}");
        };
        locked(&mut core);
        let _ = core.on_notification(Source::De1State, &[4, 5], t + 2_000);
        let _ = core.on_notification(Source::De1ShotSample, &SAMPLE, t + 2_250);
        locked(&mut core);
    }
}

/// A shot from the group head with the recipe picked and not armed is the
/// profile's: its targets are what the cup shows, and nothing changes until
/// it is over. The recipe's values wait for its own shot.
#[test]
fn a_group_head_shot_without_a_run_shows_what_the_de1_runs() {
    let (mut core, doc) = picked(grams());
    let _ = set(&mut core, CupField::Dose, 20.0);
    let yield_g = |core: &CremaCore| core.resolved_cup(&BrewDefaults::default()).yield_g.value;
    assert_eq!(yield_g(&core), 40.0);
    let t = crate::duration_to_ms(core.clock);
    let _ = core.on_notification(Source::De1State, &[4, 5], t + 100);
    let _ = core.on_notification(Source::De1ShotSample, &SAMPLE, t + 350);
    let daily = profile("profile:daily").yield_out;
    assert_ne!(daily, 40.0);
    assert_eq!((yield_g(&core), stop_g(&core)), (daily, daily));
    assert!(core.cup_change_refusal().is_some());
    let _ = core.on_notification(Source::De1State, &[2, 0], t + 30_000);
    let _ = core.on_tick(t + 45_000);
    assert_eq!(core.cup_change_refusal(), None);
    assert_eq!(yield_g(&core), 40.0);
    assert_eq!(shows(&core, &doc), (20.0, 40.0));
}

/// Lost mid-shot and found idle, the shot is unconfirmed and its values stay
/// what it ran with; Redo is another shot, open again.
#[test]
fn redo_opens_the_shot_the_de1_was_lost_in() {
    let (mut core, doc) = ready(grams());
    let _ = set(&mut core, CupField::Dose, 20.0);
    let t = crate::duration_to_ms(core.clock);
    let _ = core.on_notification(Source::De1State, &[4, 5], t + 100);
    let _ = core.on_notification(Source::De1ShotSample, &SAMPLE, t + 350);
    let _ = core.reset();
    let _ = core.on_notification(Source::De1State, &[2, 0], t + 60_000);
    let _ = core.on_tick(t + 61_000);
    let status = |core: &CremaCore| core.recipe_run_view().unwrap().steps[0].status;
    assert_eq!(status(&core), de1_domain::StepStatus::Unconfirmed);
    assert!(core.cup_change_refusal().is_some());
    let redo = RunAction {
        run_id: run_id(&core),
        step_id: Some(STEP.into()),
        action: RunActionKind::Redo,
    };
    let _ = core
        .recipe_action(redo, &ActionOrigin::LocalTap, now(t + 62_000), None, None)
        .unwrap();
    assert_eq!(status(&core), de1_domain::StepStatus::Current);
    assert_eq!(core.cup_change_refusal(), None);
    let _ = set(&mut core, CupField::Dose, 19.0);
    assert_eq!(shows(&core, &doc), (19.0, 38.0));
}

// ── The hand brew's beans, and the hot water ────────────────────────────

/// Beans weighed for the pour-over before the shot stay the brew's while the
/// shot has a dose of its own.
#[test]
fn a_dose_typed_for_the_shot_leaves_the_hand_brews_beans() {
    let mut core = brew_and_shot(None, Some(true));
    assert_eq!(core.run_brew_dose().map(|d| d.g), Some(28.0));
    let _ = set(&mut core, CupField::Dose, 20.0);
    assert_eq!(core.run_brew_dose().map(|d| d.g), Some(28.0));
    let (shot, water, _) = shown(&core);
    assert!(shot.contains("20 \u{2192} 40 g"), "{shot}");
    assert!(water.contains("80 g"), "{water}");
    brew(&mut core);
    assert_eq!(core.desired_target_yield(), Some(40.0));
    let _ = real_shot(&mut core, 40_000);
    let _ = core.on_tick(56_000);
    assert_ran(&core, 40.0, "after the shot");
}

/// Past the water limit the row says what runs, and Save keeps × 3.
#[test]
fn hot_water_past_the_limit_is_said_and_saved_as_it_was() {
    let (mut core, doc) = picked(grams());
    let _ = set(&mut core, CupField::Yield, 90.0);
    let water = card(&core, &doc).shot.unwrap().water.unwrap();
    let limit = "3 \u{d7} the shot is 270 g \u{b7} limited to 250 g";
    assert_eq!(water.limit.as_deref(), Some(limit));
    let saves = RecipeDoc::from_value(plan(&core, &doc).doc).unwrap();
    assert_eq!(saves.steps[1], doc.steps[1]);
}

// ── Save ────────────────────────────────────────────────────────────────

/// Only picked: Save writes the recipe, the stored one is the pick from then
/// on, and the values are this cup's again once it is put back.
#[test]
fn a_picked_recipe_saves_without_a_run_and_undoes() {
    let (mut core, doc) = picked(grams());
    let _ = set(&mut core, CupField::Dose, 20.0);
    let saves = plan(&core, &doc);
    assert!(saves.changed && !saves.copy);
    assert_eq!(
        saved_shot(&saves),
        (Some(20.0), Some(YieldTarget::Grams(40.0)))
    );
    let stored = RecipeDoc::from_value(saves.doc).unwrap();
    let _ = pick(&mut core, Some(&stored));
    assert!(core.cup().changes.is_empty());
    assert_eq!(shows(&core, &stored), (20.0, 40.0));
    assert_eq!(cup_view(&core, 0).chip, None);
    let _ = pick(&mut core, Some(&doc));
    assert_eq!(shows(&core, &doc), (20.0, 40.0));
    let chip = cup_view(&core, 0).chip;
    assert_eq!(chip.as_deref(), Some("This cup \u{b7} 20 g \u{b7} 40 g"));
}

/// Beans weighed for the cup, and a yield scaled to them, are this cup's only:
/// after the shot has used the weigh too, Save and the Done line leave them.
#[test]
fn what_follows_a_weigh_is_never_saved() {
    for steps in [grams(), json!([grams()[0]])] {
        let done = steps.as_array().unwrap().len() == 1;
        let (mut core, doc) = ready(steps);
        let (now, w) = (at(&core), wall(&core));
        let _ = core.set_cup_dose_reading(20.0, now, w);
        assert_eq!(shows(&core, &doc), (20.0, 36.0));
        let _ = put(&mut core, RecipeShotSet::KeepYield { keep: false }).unwrap();
        assert_eq!(shows(&core, &doc), (20.0, 40.0));
        assert!(!plan(&core, &doc).changed, "before the shot");
        let t = crate::duration_to_ms(core.clock);
        let out = core.on_tick(t + 1_000);
        assert_eq!(uploads(&out), 0, "the DE1 holds the same frames");
        pull(&mut core);
        assert!(!plan(&core, &doc).changed, "after it, done: {done}");
        assert_eq!(cup_view(&core, 0).lines, Vec::new());
        assert_eq!(core.recipe_done_save(&doc), None);
    }
}

/// A ratio recipe's kept grams are stored as the ratio that gives them, and
/// this cup runs on the same.
#[test]
fn a_ratio_recipe_stays_one_when_its_grams_are_kept() {
    let (mut core, doc) = ready(long_black(json!({"mode": "ratio", "value": 2})));
    let _ = set(&mut core, CupField::Dose, 20.0);
    let _ = put(&mut core, RecipeShotSet::KeepYield { keep: true }).unwrap();
    assert_eq!(stop_g(&core), 36.0);
    let saves = plan(&core, &doc);
    let (dose, target) = saved_shot(&saves);
    assert_eq!(dose, Some(20.0));
    match target {
        Some(YieldTarget::Ratio(r)) => assert!((r - 1.8).abs() < 1e-4, "{r}"),
        other => panic!("{other:?}"),
    }
    let cup = serde_json::from_value(saves.cup).unwrap();
    let stored = RecipeDoc::from_value(saves.doc).unwrap();
    let profiles = BTreeMap::from([(STEP.to_owned(), a())]);
    let at = now(crate::duration_to_ms(core.clock) + 1);
    let facts = RecipeFacts::default();
    let told = core.recipe_saved(stored, profiles, &facts, &cup, false, at);
    assert!(matches!(told, Ok(RecipeHandChange::Checkpoint { .. })));
    assert_eq!(stop_g(&core), 36.0);
    assert!(core.cup().changes.is_empty());
}

/// A built-in's values go to a copy, armed or not, and a profile's Save never
/// takes a recipe's values.
#[test]
fn a_built_in_saves_a_copy_and_the_profile_never_takes_them() {
    let mut core = synced(&a());
    let mut doc = doc(grams());
    doc.id = "builtin:drink-espresso".into();
    let _ = pick(&mut core, Some(&doc));
    let (now, w) = (at(&core), wall(&core));
    let _ = core.set_cup_value(CupField::Dose, Some(20.0), now, w);
    let saves = plan(&core, &doc);
    assert!(saves.copy);
    assert_eq!(
        saved_shot(&saves),
        (Some(20.0), Some(YieldTarget::Grams(40.0)))
    );

    let now = at(&core);
    let _ = core.cup_saved(Some(&a()), now);
    assert_eq!(core.cup().changes.dose, Some(20.0));
}

/// Saved between the shot and the milk, the copy waits in the library: picking
/// it doesn't end the drink, whose cup keeps its values.
#[test]
fn a_copy_saved_mid_drink_leaves_the_cup_as_it_is() {
    let mut core = synced(&a());
    let mut steps = grams();
    steps.as_array_mut().unwrap().truncate(1);
    let milk = json!({"id": MILK, "kind": "steam", "milkG": 150, "targetC": 60});
    steps.as_array_mut().unwrap().push(milk);
    let mut doc = doc(steps);
    doc.id = "builtin:drink-latte".into();
    let _ = pick(&mut core, Some(&doc));
    armed(&mut core, &doc);
    let (t, w) = (at(&core), wall(&core));
    let _ = core.set_cup_value(CupField::Dose, Some(20.0), t, w);
    pull(&mut core);
    assert_eq!(core.recipe_run_view().unwrap().phase, RunPhase::Running);
    let saves = plan(&core, &doc);
    assert_eq!((saves.copy, saves.keep_run), (true, Some(true)));
    assert_eq!(
        saved_shot(&saves),
        (Some(20.0), Some(YieldTarget::Grams(40.0)))
    );
    let copy = PickRequest {
        origin: PickOrigin::SaveAsNew,
        ..pick_of(PickTarget::Recipe, "recipe:copy")
    };
    let t = crate::duration_to_ms(at(&core));
    let (verdict, out) = core.commit_pick(&copy, now(t)).unwrap();
    assert!(
        matches!(verdict, PickVerdict::Refused { .. }),
        "{verdict:?}"
    );
    assert!(!ended(&out));
    assert_eq!(core.cup().changes.dose, Some(20.0));
    assert_eq!(core.recipe_run_view().unwrap().phase, RunPhase::Running);
}

/// A drink on the bag's profile, picked or armed: another bag brings another
/// profile (#1488), and this cup's dose stays the drink's.
#[test]
fn another_bags_profile_keeps_this_cups_dose() {
    let b = CremaProfile {
        dose: 18.0,
        yield_out: 36.0,
        ..profile("profile:b")
    };
    for run in [false, true] {
        let mut steps = grams();
        steps[0]["profile"] =
            json!({"type": "beanProfile", "fallbackId": "profile:a", "fallbackName": "A"});
        let (mut core, doc) = picked(steps);
        if run {
            armed(&mut core, &doc);
        }
        let _ = set(&mut core, CupField::Dose, 20.0);
        let sent = json!({ STEP: b });
        let json = serde_json::to_string(&doc).unwrap();
        let now = crate::duration_to_ms(at(&core));
        let out = core
            .set_picked_recipe_json(Some(&json), Some(&sent.to_string()), now)
            .unwrap();
        assert!(!ended(&out), "run: {run}");
        let t = crate::duration_to_ms(core.clock);
        let _ = core.on_tick(t + 1_000);
        assert_eq!(shows(&core, &doc), (20.0, 40.0), "run: {run}");
        let chip = cup_view(&core, 0).chip;
        assert_eq!(chip.as_deref(), Some("This cup \u{b7} 20 g \u{b7} 40 g"));
        if run {
            assert_eq!(desired(&core).0, "profile:b");
            assert_eq!(stop_g(&core), 40.0);
        }
        let saves = plan(&core, &doc);
        assert_eq!(saved_shot(&saves).0, Some(20.0), "run: {run}");
        let now = at(&core);
        assert!(ended(&core.reset_cup(now)));
        assert_eq!(shows(&core, &doc), (18.0, 36.0), "run: {run}");
    }
}

/// A step with no dose or yield of its own takes its profile's: with another
/// profile the typed dose stays, and its yield is that profile's ratio.
#[test]
fn a_typed_dose_scales_the_new_profiles_yield() {
    let b = CremaProfile {
        dose: 18.0,
        yield_out: 45.0,
        ..profile("profile:b")
    };
    for run in [false, true] {
        let (mut core, doc) = picked(json!([{
            "id": STEP, "kind": "shot",
            "profile": {"type": "beanProfile", "fallbackId": "profile:a", "fallbackName": "A"}
        }]));
        if run {
            armed(&mut core, &doc);
        }
        let _ = set(&mut core, CupField::Dose, 20.0);
        assert_eq!(shows(&core, &doc), (20.0, 40.0), "run: {run}");
        let shots = json!({ STEP: b }).to_string();
        let json = serde_json::to_string(&doc).unwrap();
        let now = crate::duration_to_ms(at(&core));
        let out = core
            .set_picked_recipe_json(Some(&json), Some(&shots), now)
            .unwrap();
        assert!(!ended(&out), "run: {run}");
        assert_eq!(shows(&core, &doc), (20.0, 50.0), "run: {run}");
        if run {
            let t = crate::duration_to_ms(core.clock);
            let _ = core.on_tick(t + 1_000);
            assert_eq!(desired(&core).0, "profile:b");
            assert_eq!(stop_g(&core), 50.0);
        }
    }
}

/// A long black on the bean's profile, its dose and yield that profile's:
/// 18 g to 36 g on profile A.
fn on_the_bags() -> Value {
    let mut steps = grams();
    steps[0] = json!({
        "id": STEP, "kind": "shot",
        "profile": {"type": "beanProfile", "fallbackId": "profile:a", "fallbackName": "A"}
    });
    steps
}

/// Start, with what the shell's selection gives the shot at that moment.
fn start_bringing(core: &mut CremaCore, profiles: &Value) -> Value {
    let request = json!({
        "at": now(crate::duration_to_ms(at(core))),
        "action": {"runId": run_id(core), "stepId": STEP, "action": "startMachine"},
        "picked": {"recipeId": RECIPE, "shotProfiles": profiles},
    });
    let answer = core.recipe_start_machine_outcome_json(&request.to_string());
    serde_json::from_str(&answer.unwrap()).unwrap()
}

/// The Start itself brings another profile, or an edit of the same one: this
/// cup's dose and yield stay the shot's, what follows from the dose is worked
/// out from the new body, and the lock holds from there.
#[test]
fn a_start_that_brings_another_body_keeps_this_cups_values() {
    let body = |id: &str, yield_out: f32| CremaProfile {
        dose: 18.0,
        yield_out,
        ..profile(id)
    };
    for (to, typed_yield, runs) in [
        (body("profile:b", 45.0), None, 50.0),
        (body("profile:a", 27.0), None, 30.0),
        (body("profile:b", 45.0), Some(42.0), 42.0),
        (body("profile:a", 27.0), Some(42.0), 42.0),
    ] {
        let why = format!("{} {} {typed_yield:?}", to.id, to.yield_out);
        let (mut core, doc) = ready(on_the_bags());
        let _ = set(&mut core, CupField::Dose, 20.0);
        if typed_yield.is_some() {
            let _ = set(&mut core, CupField::Yield, typed_yield);
        }
        let _ = start_bringing(&mut core, &json!({ STEP: to }));
        assert!(core.shot_starting(), "{why}");
        assert_eq!(shows(&core, &doc), (20.0, runs), "{why}");
        assert_eq!(desired(&core).0, to.id, "{why}");
        assert_eq!(stop_g(&core), runs, "{why}");
        let water = format!("\u{d7} 3 the shot \u{b7} {} g", runs * 3.0);
        assert_eq!(row(&card(&core, &doc), "s_water001"), water, "{why}");

        let dose = |value| RecipeShotSet::Value {
            field: CupField::Dose,
            value,
        };
        assert!(put(&mut core, dose(Some(15.0))).is_err(), "{why}");
        // The shell's own word, behind it, and one older still.
        for late in [to.clone(), a()] {
            let shots = json!({ STEP: late }).to_string();
            let json = serde_json::to_string(&doc).unwrap();
            let now = crate::duration_to_ms(at(&core));
            let out = core
                .set_picked_recipe_json(Some(&json), Some(&shots), now)
                .unwrap();
            assert!(!ended(&out), "{why}");
        }
        assert!(core.cup_change_refusal().is_some(), "{why}");
        assert_eq!(shows(&core, &doc), (20.0, runs), "{why}");
        assert_eq!(stop_g(&core), runs, "{why}");

        let saved = saved_shot(&plan(&core, &doc));
        assert_eq!(saved.0, Some(20.0), "{why}");
        assert_eq!(saved.1, Some(YieldTarget::Grams(runs)), "{why}");
    }
}

/// The hot water's limit goes by the yield the Start brought.
#[test]
fn the_water_limit_follows_what_a_start_brings() {
    let (mut core, doc) = ready(on_the_bags());
    let _ = set(&mut core, CupField::Dose, 20.0);
    let limit = |core: &CremaCore| card(core, &doc).shot.unwrap().water.unwrap().limit;
    assert!(limit(&core).is_none());
    let long = CremaProfile {
        dose: 18.0,
        yield_out: 90.0,
        ..profile("profile:b")
    };
    let _ = start_bringing(&mut core, &json!({ STEP: long }));
    assert_eq!(shows(&core, &doc), (20.0, 100.0));
    assert!(limit(&core).is_some());
}

/// The profile was deleted and there is none to use: Start is refused, with
/// this cup's values kept for when there is one again.
#[test]
fn a_start_that_brings_no_profile_keeps_this_cups_values() {
    let (mut core, doc) = ready(on_the_bags());
    let _ = set(&mut core, CupField::Dose, 20.0);
    let answer = start_bringing(&mut core, &json!({}));
    assert!(!core.shot_starting());
    assert!(
        answer.to_string().contains(de1_domain::NO_PROFILE_ISSUE),
        "{answer}"
    );
    assert!(card(&core, &doc).shot.is_none());
    // Nothing set now is the recipe's, nor takes the place of what is.
    let now = at(&core);
    let _ = core.set_cup_value(CupField::Dose, Some(15.0), now, WALL0);
    assert_eq!(core.cup().changes.dose, Some(20.0));
    let refusal = core.cup_change_refusal();
    assert_eq!(refusal.as_deref(), Some(de1_domain::NO_PROFILE_ISSUE));
    let keep = RecipeShotSet::KeepYield { keep: true };
    assert_eq!(
        put(&mut core, keep).unwrap_err(),
        de1_domain::NO_PROFILE_ISSUE
    );
    let _ = pick(&mut core, Some(&doc));
    assert_eq!(shows(&core, &doc), (20.0, 40.0));
    let _ = start_bringing(&mut core, &json!({ STEP: a() }));
    assert!(core.shot_starting());
    assert_eq!(stop_g(&core), 40.0);
}

// ── Milk ────────────────────────────────────────────────────────────────

/// Reset all covers the milk, with one Undo, and the chip lists it. Once the
/// shot runs it is all that Reset still puts back.
#[test]
fn reset_all_covers_the_milk() {
    let steps = json!([
        grams()[0],
        {"id": MILK, "kind": "steam", "milkG": 180}
    ]);
    let (mut core, _) = ready(steps);
    let _ = set(&mut core, CupField::Dose, 20.0);
    let milk = |core: &mut CremaCore, g: f32| {
        let (run, at) = (run_id(core), now(crate::duration_to_ms(core.clock) + 1));
        core.recipe_set_steam_step(&run, MILK, Some(de1_domain::SteamSetTo::MilkG(g)), at)
            .map(|_| ())
            .unwrap();
        while core.take_recipe_session_change().is_some() {}
    };
    milk(&mut core, 150.0);
    let all = "This cup \u{b7} 20 g \u{b7} 40 g \u{b7} 150 g milk";
    assert_eq!(cup_view(&core, 0).chip.as_deref(), Some(all));
    let now = at(&core);
    assert!(ended(&core.reset_cup(now)));
    assert_eq!(cup_view(&core, 0).chip, None);
    let now = at(&core);
    let _ = core.undo_cup_end(now);
    assert_eq!(cup_view(&core, 0).chip.as_deref(), Some(all));

    let t = crate::duration_to_ms(core.clock);
    let _ = core.on_notification(Source::De1State, &[4, 5], t + 100);
    let _ = core.on_notification(Source::De1ShotSample, &SAMPLE, t + 350);
    let now = at(&core);
    assert!(ended(&core.reset_cup(now)));
    let chip = cup_view(&core, 0).chip;
    assert_eq!(chip.as_deref(), Some("This cup \u{b7} 20 g \u{b7} 40 g"));
}

// ── A remote ────────────────────────────────────────────────────────────

/// A remote names the run and its Shot step; a late, stale or locked change is
/// refused in words and sends nothing.
#[test]
fn a_remote_sets_the_shot_of_the_hubs_run() {
    let (mut core, doc) = ready(grams());
    let own = run_id(&core);
    let ask = |core: &mut CremaCore, run: &str, step: &str, value: &str, age: u64| {
        let t = crate::duration_to_ms(core.clock) + 4_000;
        let args = format!("{run},{step},{value},{}", t - age);
        match core.hub_apply_relay_command("setShotStep", &args, now(t), None, None) {
            Ok(RecipeHandChange::Checkpoint { .. }) => Ok(()),
            Err(RecipeActionError::Refused(why)) => Err(why),
            other => panic!("{other:?}"),
        }
    };
    for (value, cup) in [
        ("dose:200", (20.0, 40.0)),
        ("keep", (20.0, 36.0)),
        ("scale", (20.0, 40.0)),
        ("yield:450", (20.0, 45.0)),
        ("ratio:250", (20.0, 50.0)),
        ("yield:reset", (20.0, 40.0)),
        ("dose:reset", (18.0, 36.0)),
        ("dose:200", (20.0, 40.0)),
    ] {
        assert_eq!(ask(&mut core, &own, STEP, value, 0), Ok(()), "{value}");
        assert_eq!(shows(&core, &doc), cup, "{value}");
    }
    let bounds = de1_domain::quick_control_bounds().dose_g;
    let range = format!("The dose can be {} to {} g", bounds.min, bounds.max);
    for (run, step, value, age, why) in [
        (
            own.as_str(),
            STEP,
            "dose:210",
            3_001,
            "That tap came too late",
        ),
        ("run:other", STEP, "dose:210", 0, de1_domain::MOVED_ON),
        (
            &own,
            "s_water001",
            "dose:210",
            0,
            "Another recipe is picked now",
        ),
        (&own, STEP, "dose:9999", 0, range.as_str()),
    ] {
        assert_eq!(ask(&mut core, run, step, value, age), Err(why.into()));
        assert_eq!(shows(&core, &doc), (20.0, 40.0), "{why}");
    }
    let t = crate::duration_to_ms(core.clock);
    let _ = core.on_notification(Source::De1State, &[4, 5], t + 100);
    let _ = core.on_notification(Source::De1ShotSample, &SAMPLE, t + 350);
    let refused = ask(&mut core, &own, STEP, "dose:210", 0).unwrap_err();
    assert_eq!(Some(refused), core.cup_change_refusal());
}

// ── What is sent ────────────────────────────────────────────────────────

/// Every command of `out`, as text; an upload is acknowledged.
fn sent(core: &mut CremaCore, out: &CoreOutput, log: &mut String) {
    use std::fmt::Write as _;
    for command in &out.commands {
        writeln!(log, "{command:?}").unwrap();
    }
    if uploads(out) > 0 {
        let t = crate::duration_to_ms(core.clock) + 50;
        let _ = ack(core, out, t);
    }
}

/// The shell stored what the core queued.
fn stored_all(core: &mut CremaCore) {
    while core.take_recipe_captured_shot(Default::default()).is_some()
        || core.take_recipe_session_change().is_some()
    {}
}

/// Ticks of 500 ms for `for_ms`.
fn ticks(core: &mut CremaCore, for_ms: u64, log: &mut String) {
    for _ in 0..for_ms / 500 {
        let t = crate::duration_to_ms(core.clock) + 500;
        let out = core.on_tick(t);
        sent(core, &out, log);
    }
}

/// Start, the shot, a change of the yield while it runs (a profile's), and
/// its end.
fn logged_shot(core: &mut CremaCore, p: &CremaProfile, mid: Option<f32>, log: &mut String) {
    log.push_str("- Start\n");
    let now = at(core);
    let out = core.start_shot(p, &NONE, now).output;
    sent(core, &out, log);
    ticks(core, 2_000, log);
    for (state, for_ms) in [([4, 1], 1_500), ([4, 5], 6_000), ([2, 0], 6_000)] {
        writeln_state(state, log);
        let t = crate::duration_to_ms(core.clock) + 50;
        let out = core.on_notification(Source::De1State, &state, t);
        sent(core, &out, log);
        if state == [4, 5] {
            let out = core.on_notification(Source::De1ShotSample, &SAMPLE, t + 250);
            sent(core, &out, log);
            if let Some(g) = mid {
                let (now, w) = (at(core), wall(core));
                let out = core.set_cup_value(CupField::Yield, Some(g), now, w);
                sent(core, &out, log);
                assert_eq!(stop_g(core), g, "a profile's stop moves mid-shot");
            }
        }
        ticks(core, for_ms, log);
        stored_all(core);
    }
}

fn writeln_state(state: [u8; 2], log: &mut String) {
    use std::fmt::Write as _;
    writeln!(log, "- the DE1 says {state:?}").unwrap();
}

/// A profile with changes before and during its shot, and a recipe picked,
/// armed and run with none: every command, as main at `0a865d47a` sent them,
/// before a recipe's shot had this cup's changes.
#[test]
fn profiles_and_unchanged_recipes_send_what_they_did() {
    let mut log = String::new();
    let daily = profile("profile:daily");
    let mut core = synced(&daily);
    core.set_shot_selections(de1_domain::ShotSelections::default());
    log.push_str("- a profile, 20 g and 45 g\n");
    for (field, value) in [(CupField::Dose, 20.0), (CupField::Yield, 45.0)] {
        let (now, w) = (at(&core), wall(&core));
        let out = core.set_cup_value(field, Some(value), now, w);
        sent(&mut core, &out, &mut log);
        ticks(&mut core, 2_000, &mut log);
    }
    logged_shot(&mut core, &daily, Some(50.0), &mut log);
    log.push_str("- reset\n");
    let now_ = at(&core);
    let out = core.reset_cup(now_);
    sent(&mut core, &out, &mut log);
    ticks(&mut core, 2_000, &mut log);

    for ratio in [false, true] {
        log.push_str("- a recipe is picked\n");
        let steps = if ratio {
            long_black(json!({"mode": "ratio", "value": 2}))
        } else {
            grams()
        };
        let mut doc = doc(steps);
        if ratio {
            doc.id = "recipe:ratio".into();
        }
        let out = pick(&mut core, Some(&doc));
        sent(&mut core, &out, &mut log);
        ticks(&mut core, 2_000, &mut log);
        log.push_str("- it is armed\n");
        let at = now(crate::duration_to_ms(core.clock) + 1);
        core.recipe_attributed_arm_with_profiles(
            doc,
            RunArm::default(),
            BTreeMap::from([(STEP.to_owned(), a())]),
            &RecipeFacts::default(),
            &authority(),
            at,
        )
        .expect("armed");
        ticks(&mut core, 3_000, &mut log);
        logged_shot(&mut core, &a(), None, &mut log);
        assert_eq!(stop_g(&core), 36.0);
        let now = now(crate::duration_to_ms(core.clock) + 1);
        let _ = core.change_recipe_run(|run| {
            let end = RunAction {
                run_id: run.run_id().to_owned(),
                step_id: None,
                action: RunActionKind::End,
            };
            run.action(&end, now)
        });
        stored_all(&mut core);
        ticks(&mut core, 2_000, &mut log);
    }
    assert!(log.contains("De1ProfileHeader"));
    crate::recorded_commands_tests::assert_recorded("cup-commands.txt", &log);
}

#[path = "recipe_shot_order_tests.rs"]
mod orders;

#[path = "recipe_shot_made_tests.rs"]
mod made;
