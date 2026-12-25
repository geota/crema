//! The scale's Next step on a recipe run (`recipes-unified.md` §3.11), from
//! the scale's own frame to the run and its queued entry.
use de1_domain::{
    ButtonAction, ButtonContext, ButtonMapEntry, RecipeDoc, RecipeFacts, RunAction, RunActionKind,
    RunArm, RunNow, RunPhase, ScaleRole,
};
use serde_json::{Value, json};

use super::{ActionOrigin, RecipeCaptureEntry, RecipeSessionChange};
use crate::scale_buttons::{ButtonOutcome, ButtonRefusal};
use crate::{CoreOutput, CremaCore, Event, Source};

fn now(ms: u64) -> RunNow {
    RunNow {
        mono_ms: ms,
        wall_ms: 1_790_000_000_000 + ms,
    }
}

fn wait(id: &str) -> Value {
    json!({"id": id, "kind": "wait", "durationS": 30, "advance": "manual"})
}

/// [`begun`] with a Skale II, on wait, steam, wait.
fn running() -> CremaCore {
    let steam =
        json!({"id": "s_steam001", "kind": "steam", "target": {"mode": "time", "value": 20}});
    begun(
        "Skale",
        json!([wait("s_wait0001"), steam, wait("s_wait0002")]),
    )
}

/// An idle DE1 and `scale`, whose second button is Next step during a recipe,
/// with a recipe of `steps` begun on this device at 2 s.
fn begun(scale: &str, steps: Value) -> CremaCore {
    let mut core = CremaCore::new_app_start(1);
    let _ = core.on_notification(Source::De1State, &[2, 0], 0);
    core.connect_scale(scale, &[]);
    core.set_scale_buttons(vec![ButtonMapEntry {
        model: core.scale.codec.as_ref().unwrap().label().to_owned(),
        role: ScaleRole::Cup,
        button: 2,
        long: false,
        context: ButtonContext::Manual,
        action: ButtonAction::NextStep,
    }]);
    let authority = de1_domain::CaptureAuthority {
        generation: 1,
        epoch: "epoch:test".into(),
    };
    core.recipe_open_route(authority.clone(), None, now(500))
        .unwrap();
    let doc = RecipeDoc::from_value(json!({
        "v": 1, "id": "recipe:t", "name": "Test", "createdAt": 1, "updatedAt": 1,
        "steps": steps
    }))
    .unwrap();
    core.recipe_attributed_arm_with_profiles(
        doc,
        RunArm::default(),
        std::collections::BTreeMap::default(),
        &RecipeFacts::default(),
        &authority,
        now(1_000),
    )
    .expect("armed");
    act(&mut core, RunActionKind::Start, 2_000);
    drain(&mut core);
    core
}

/// The screen's own tap on the current step; its change is the caller's.
fn act(core: &mut CremaCore, kind: RunActionKind, at: u64) {
    let run = core.user_session.recipe_run.as_ref().unwrap();
    let action = RunAction {
        run_id: run.run_id().to_owned(),
        step_id: (kind != RunActionKind::Start).then(|| current(core).unwrap()),
        action: kind,
    };
    core.recipe_action(action, &ActionOrigin::LocalTap, now(at), None, None)
        .unwrap();
}

fn drain(core: &mut CremaCore) -> Vec<RecipeSessionChange> {
    std::iter::from_fn(|| {
        let entry = core.recipe_head_entry(None, None)?;
        core.recipe_ack_entry(&entry).unwrap();
        let RecipeCaptureEntry::Session { change, .. } = entry else {
            panic!("not a session entry: {entry:?}");
        };
        Some(*change)
    })
    .collect()
}

fn current(core: &CremaCore) -> Option<String> {
    core.recipe_run_view().and_then(|v| v.current)
}

/// Press the square: what the press did, and the pill's sentence.
fn press(core: &mut CremaCore, at: u64) -> (ButtonOutcome, Option<String>, CoreOutput) {
    let out = core.on_notification(Source::ScaleButton, &[2], at);
    next_step(out)
}

/// The same on a Decent Scale, whose presses come with its weights.
fn press_decent(core: &mut CremaCore, at: u64) -> (ButtonOutcome, Option<String>, CoreOutput) {
    let mut frame = [0x03, 0xAA, 2, 0x01, 0x00, 0x00, 0x00];
    frame[6] = frame[..6].iter().fold(0, |a, b| a ^ b);
    next_step(core.on_notification(Source::ScaleWeight, &frame, at))
}

fn next_step(out: CoreOutput) -> (ButtonOutcome, Option<String>, CoreOutput) {
    let (outcome, message) = out
        .events
        .iter()
        .find_map(|e| match e {
            Event::ScaleButtonAction {
                action: ButtonAction::NextStep,
                outcome,
                message,
                ..
            } => Some((outcome.clone(), message.clone())),
            _ => None,
        })
        .expect("a Next step");
    (outcome, message, out)
}

fn step_refusal(message: &str) -> (ButtonOutcome, Option<String>) {
    let reason = ButtonRefusal::Step {
        message: message.into(),
    };
    (ButtonOutcome::Refused { reason }, Some(message.into()))
}

#[test]
fn a_press_moves_a_hand_step_on_and_saves_it() {
    let mut core = running();
    let (outcome, message, out) = press(&mut core, 3_000);
    assert_eq!(outcome, ButtonOutcome::Done);
    assert_eq!(message.as_deref(), Some("Next step"));
    assert_eq!(current(&core).as_deref(), Some("s_steam001"));
    assert!(out.commands.is_empty(), "nothing is written: {out:?}");
    let saved = drain(&mut core);
    let [change] = &saved[..] else {
        panic!("one entry: {saved:?}");
    };
    assert!(change.session_only);
    assert!(change.session_json.contains("s_steam001"));
}

#[test]
fn a_stray_press_never_skips_the_milk() {
    let mut core = running();
    let _ = press(&mut core, 3_000);
    drain(&mut core);
    // Waiting for the steam: refused, in words.
    let (outcome, message, _) = press(&mut core, 4_000);
    assert_eq!(
        (outcome, message),
        step_refusal("Press Steam on the machine, or Skip on screen")
    );
    // Steaming: nothing, and no pill.
    let _ = core.on_notification(Source::De1State, &[5, 7], 5_000);
    let (outcome, message, _) = press(&mut core, 8_000);
    let reason = ButtonRefusal::StepRunning;
    assert_eq!(outcome, ButtonOutcome::Refused { reason });
    assert_eq!(message, None);
    assert_eq!(current(&core).as_deref(), Some("s_steam001"));
    assert!(drain(&mut core).iter().all(|c| c.events.is_empty()));
}

#[test]
fn a_press_on_the_last_hand_step_finishes_the_recipe() {
    let mut core = running();
    act(&mut core, RunActionKind::Next, 3_000);
    act(&mut core, RunActionKind::Skip, 4_000);
    assert_eq!(current(&core).as_deref(), Some("s_wait0002"));
    let (outcome, ..) = press(&mut core, 5_000);
    assert_eq!(outcome, ButtonOutcome::Done);
    let run = core.user_session.recipe_run.as_ref().unwrap();
    assert_eq!(run.phase(), RunPhase::Armed, "the next cup");
    let saved = drain(&mut core);
    assert!(
        saved
            .iter()
            .any(|c| !c.session_only && c.summary_row.is_some())
    );
    // Armed, the square is back to its ordinary action.
    let after = core.on_notification(Source::ScaleButton, &[2], 6_000);
    assert!(!after.events.iter().any(|e| matches!(
        e,
        Event::ScaleButtonAction {
            action: ButtonAction::NextStep,
            ..
        }
    )));
}

#[test]
fn a_paused_step_refuses_the_press() {
    let mut core = running();
    act(&mut core, RunActionKind::Pause, 3_000);
    let (outcome, message, _) = press(&mut core, 4_000);
    assert_eq!(
        (outcome, message),
        step_refusal("It's paused \u{b7} Resume first")
    );
    assert_eq!(current(&core).as_deref(), Some("s_wait0001"));
    act(&mut core, RunActionKind::Resume, 5_000);
    assert_eq!(press(&mut core, 6_000).0, ButtonOutcome::Done);
}

/// Only the device that runs the recipe acts on its scale.
#[test]
fn a_mirrors_press_moves_nothing() {
    let mut core = running();
    core.set_read_only(true);
    let out = core.on_notification(Source::ScaleButton, &[2], 3_000);
    assert!(out.events.is_empty() && out.commands.is_empty());
    assert_eq!(current(&core).as_deref(), Some("s_wait0001"));
}

/// A pour-over doesn't use the DE1, so its sleep doesn't stop the press, and
/// the Decent Scale's LCD stays lit for the next pour.
#[test]
fn while_the_de1_sleeps_a_hand_brew_still_moves_on() {
    let steps = json!([wait("s_wait0001"), wait("s_wait0002")]);
    let mut core = begun("Decent Scale", steps);
    let _ = core.on_notification(Source::De1State, &[0, 0], 2_500);
    act(&mut core, RunActionKind::Pause, 2_600);
    let (outcome, message, _) = press_decent(&mut core, 3_000);
    assert_eq!(
        (outcome, message),
        step_refusal("It's paused \u{b7} Resume first")
    );
    act(&mut core, RunActionKind::Resume, 3_500);
    let (outcome, _, out) = press_decent(&mut core, 4_000);
    assert_eq!(outcome, ButtonOutcome::Done);
    assert_eq!(current(&core).as_deref(), Some("s_wait0002"));
    assert!(out.commands.is_empty(), "nothing is written: {out:?}");
    assert!(core.on_tick(6_000).commands.is_empty(), "the LCD stays lit");
}

/// One that uses the DE1 waits for it to wake, and so does a press with no
/// recipe; the Decent Scale's LCD goes off again, as before.
#[test]
fn while_the_de1_sleeps_any_other_press_is_refused() {
    let steam =
        json!({"id": "s_steam001", "kind": "steam", "target": {"mode": "time", "value": 20}});
    for no_recipe in [false, true] {
        let mut core = begun("Decent Scale", json!([wait("s_wait0001"), steam.clone()]));
        if no_recipe {
            act(&mut core, RunActionKind::End, 2_200);
            let mut any = core.scale_buttons.map.clone();
            any[0].context = ButtonContext::Any;
            core.set_scale_buttons(any);
        }
        let _ = core.on_notification(Source::De1State, &[0, 0], 2_500);
        let before = current(&core);
        let (outcome, ..) = press_decent(&mut core, 3_000);
        let reason = ButtonRefusal::Asleep;
        assert_eq!(outcome, ButtonOutcome::Refused { reason });
        assert_eq!(current(&core), before);
        assert!(!core.on_tick(6_000).commands.is_empty(), "the LCD goes off");
    }
}
