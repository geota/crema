use de1_domain::recipe_pick::{PickLockReason, RunEffect};
use de1_domain::{
    RecipeDoc, RecipeRunView, RunAction, RunActionKind, RunArm, RunEvent, RunPhase, StepStatus,
    recipe_relay_read,
};
use serde_json::json;

use super::*;
use crate::{Source, ms_to_duration};

const WALL: u64 = 1_796_000_000_000;

/// A drink with a pour by hand first, then a shot and milk.
fn drink(id: &str, name: &str) -> Value {
    json!({
        "v": 1, "id": id, "name": name, "createdAt": 1, "updatedAt": 1, "pinRank": 0,
        "steps": [
            {"id": "s_wait0001", "kind": "wait", "durationS": 60, "advance": "manual"},
            {"id": "s_shot0001", "kind": "shot", "doseG": 18, "yieldTarget": {"mode": "grams", "value": 36},
             "profile": {"type": "profile", "id": "profile:example", "name": "Example"}},
            {"id": "s_steam001", "kind": "steam", "milkG": 130}
        ]
    })
}

fn hand_brew() -> Value {
    json!({
        "v": 1, "id": "recipe:hand", "name": "Example pour", "createdAt": 1, "updatedAt": 1, "pinRank": 1,
        "brew": {"method": "pourover", "doseG": 15, "water": {"mode": "ratio", "value": 16}},
        "steps": [{"id": "s_pour0001", "kind": "pour", "target": {"mode": "total", "g": 240, "on": "cupScale"}, "advance": "manual"}]
    })
}

fn library() -> Vec<Value> {
    let mut gone = drink("recipe:gone", "Gone");
    gone["deletedAt"] = json!(5);
    vec![
        drink("recipe:white", "Example white"),
        hand_brew(),
        gone,
        json!({"v": 99, "id": "recipe:newer", "name": "From a newer Crema"}),
    ]
}

fn arm(core: &mut CremaCore, doc: Value, run_id: &str, at_ms: u64) {
    let now = core.recipe_now(ms_to_duration(at_ms));
    core.clock = ms_to_duration(at_ms);
    let doc = RecipeDoc::from_value(doc).unwrap();
    core.set_recipe_run(Some(RecipeRun::arm(
        doc,
        RunArm::default(),
        run_id.into(),
        now,
    )));
}

fn act(core: &mut CremaCore, kind: RunActionKind, at_ms: u64) {
    let now = core.recipe_now(ms_to_duration(at_ms));
    core.clock = ms_to_duration(at_ms);
    let run = core.user_session.recipe_run.as_ref().unwrap();
    let view = run.view(now);
    let step_id = (!matches!(
        kind,
        RunActionKind::Start | RunActionKind::End | RunActionKind::Pause | RunActionKind::Resume
    ))
    .then(|| view.current.clone().unwrap());
    let action = RunAction {
        run_id: run.run_id().to_owned(),
        step_id,
        action: kind,
    };
    let events = core
        .change_recipe_run(|run| run.action(&action, now))
        .unwrap();
    assert!(
        !events.iter().any(|e| matches!(e, RunEvent::Refused { .. })),
        "{kind:?}: {events:?}"
    );
}

/// A hub whose wall clock is known.
fn hub() -> CremaCore {
    let mut core = CremaCore::new();
    core.set_wall_clock(0, WALL);
    core
}

fn run_of(core: &mut CremaCore) -> RecipeRunView {
    core.recipe_relay_fields(&library()).recipe_run.unwrap()
}

/// A run ended early, then the same drink again, 12 s into its first step.
fn hub_with_a_run() -> CremaCore {
    let mut core = hub();
    arm(&mut core, library().remove(0), "run:one", 1_000);
    act(&mut core, RunActionKind::Start, 2_000);
    act(&mut core, RunActionKind::Skip, 8_000);
    act(&mut core, RunActionKind::End, 10_000);
    arm(&mut core, library().remove(0), "run:two", 20_000);
    act(&mut core, RunActionKind::Start, 21_000);
    core.clock = ms_to_duration(33_000);
    core
}

#[test]
fn the_fields_are_the_golden_the_snapshot_embeds() {
    let mut core = hub_with_a_run();
    let text = core
        .recipe_relay_fields_json(&json!({ "records": library() }).to_string())
        .unwrap();
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../de1-relay-app/tests/golden/v4/config-snapshot/recipe-fields.json");
    if std::env::var("CREMA_UPDATE_GOLDEN").as_deref() == Ok("1") {
        std::fs::write(&path, format!("{text}\n")).unwrap();
    }
    let golden = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        text,
        golden.trim_end(),
        "The wire form changed. If that is intended, rerun with CREMA_UPDATE_GOLDEN=1 \
         and review the diff: hubs and remotes in the field still send and expect the old form."
    );

    let fields: RecipeRelayFields = serde_json::from_str(&text).unwrap();
    let menu: Vec<_> = fields.recipe_menu.unwrap();
    assert_eq!(menu.len(), 1, "only the live recipe that needs the DE1");
    assert_eq!(menu[0].id, "recipe:white");
    let last = fields.last_run.unwrap();
    assert_eq!(
        (last.id.as_str(), last.view.phase),
        ("run:one", RunPhase::Ended)
    );
    assert_eq!(last.view.steps[0].status, StepStatus::Skipped);
    assert_eq!(last.view.steps[1].status, StepStatus::NotRun);
    assert_eq!(fields.pick_lock.unwrap().reason, PickLockReason::Brew);
    // A remote of this build reads back exactly what the hub sent.
    let sent: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        serde_json::to_value(recipe_relay_read(&sent)).unwrap(),
        sent
    );
}

/// The hub pushes a snapshot when its fields change, so a running timer or
/// a live weight must not change them: only a transition does.
#[test]
fn a_running_step_relays_the_same_run_until_something_happens() {
    let mut core = hub_with_a_run();
    let first = run_of(&mut core);
    assert_eq!(
        first.clock.at_ms,
        WALL + 21_000,
        "anchored where it started"
    );
    assert_eq!(first.steps[0].progress, None);
    for (at, jitter) in [(33_250, 3), (40_000, -8), (50_000, 400), (79_000, -2)] {
        core.set_wall_clock(at, WALL.saturating_add(at).saturating_add_signed(jitter));
        core.clock = ms_to_duration(at);
        assert_eq!(run_of(&mut core), first, "at {at}");
        // What a remote computes is what the hub shows.
        let live = core.recipe_run_view().unwrap();
        let (clock, step) = (first.clock, first.step_clock.unwrap());
        let now = WALL + at;
        assert_eq!(
            clock.elapsed_ms + (now - clock.at_ms),
            live.clock.elapsed_ms
        );
        assert_eq!(
            step.remaining_ms - (now - step.at_ms),
            live.step_clock.unwrap().remaining_ms
        );
    }
    // The hub's clock was set right: the anchors follow it.
    core.set_wall_clock(79_500, WALL + 79_500 + 60_000);
    assert_eq!(run_of(&mut core).clock.at_ms, WALL + 81_000);

    act(&mut core, RunActionKind::Pause, 80_000);
    let paused = run_of(&mut core);
    assert_eq!(
        (paused.phase, paused.clock.elapsed_ms),
        (RunPhase::Paused, 59_000)
    );
    core.clock = ms_to_duration(90_000);
    assert_eq!(run_of(&mut core), paused, "a paused clock doesn't move");
}

/// A remote that was away when a run closed still gets it: through the next
/// cup's arm, another recipe's, and a dropped one, until the next close.
#[test]
fn the_last_run_stays_until_the_next_one_closes() {
    let last = |core: &mut CremaCore| core.recipe_relay_fields(&[]).last_run;
    let mut core = hub();
    arm(&mut core, library().remove(0), "run:one", 1_000);
    assert_eq!(last(&mut core), None, "nothing has closed");
    act(&mut core, RunActionKind::Start, 2_000);
    for at in [3_000, 4_000, 5_000] {
        act(&mut core, RunActionKind::Skip, at);
    }
    let done = last(&mut core).unwrap();
    assert_eq!(
        (done.id.as_str(), done.view.phase),
        ("run:one", RunPhase::Done)
    );
    assert_eq!(done.view.current, None);
    let armed = run_of(&mut core);
    assert_eq!(armed.phase, RunPhase::Armed, "the next cup");
    assert_ne!(armed.run_id.as_deref(), Some("run:one"));

    arm(&mut core, library().remove(0), "run:two", 10_000);
    assert_eq!(last(&mut core), Some(done.clone()));
    core.drop_hand_brew();
    assert_eq!(core.recipe_relay_fields(&[]).recipe_run, None);
    assert_eq!(last(&mut core), Some(done));

    arm(&mut core, library().remove(0), "run:three", 20_000);
    act(&mut core, RunActionKind::Start, 21_000);
    act(&mut core, RunActionKind::End, 22_000);
    assert_eq!(last(&mut core).unwrap().id, "run:three");
    let now = core.recipe_now(ms_to_duration(23_000));
    core.change_recipe_run(|run| run.arm_again(now)).unwrap();
    assert_eq!(last(&mut core).unwrap().id, "run:three", "armed again");
    core.user_session.recipe_attribution = true;
    core.recipe_retire_route();
    assert_eq!(
        last(&mut core),
        None,
        "another role or library starts clean"
    );
}

/// O1: a brew by hand isn't a remote's. It sends neither the run nor its
/// last run, only the lock; a drink's last run stays through it.
#[test]
fn a_run_without_the_de1_stays_on_the_hub() {
    let mut core = hub();
    arm(&mut core, library().remove(0), "run:one", 1_000);
    act(&mut core, RunActionKind::Start, 2_000);
    act(&mut core, RunActionKind::End, 3_000);
    arm(&mut core, hand_brew(), "run:two", 10_000);
    act(&mut core, RunActionKind::Start, 11_000);
    let fields = core.recipe_relay_fields(&library());
    assert_eq!(fields.recipe_run, None);
    assert_eq!(fields.pick_lock.unwrap().reason, PickLockReason::Brew);
    assert_eq!(fields.last_run.unwrap().id, "run:one");
    act(&mut core, RunActionKind::End, 12_000);
    let fields = core.recipe_relay_fields(&library());
    assert_eq!((fields.recipe_run, fields.pick_lock), (None, None));
    assert_eq!(fields.last_run.unwrap().id, "run:one");
}

/// The hub's own recipe can be longer than a message may be.
#[test]
fn a_recipe_too_long_for_a_message_is_cut_to_fit() {
    let mut core = hub();
    let mut doc = drink("recipe:long", "Example long");
    doc["steps"][0] = json!({"id": "s_warm0001", "kind": "instruction", "label": "Warm", "body": "long ".repeat(200_000)});
    arm(&mut core, doc.clone(), "run:one", 1_000);
    let text = core
        .recipe_relay_fields_json(&json!({ "records": [doc] }).to_string())
        .unwrap();
    assert!(text.len() < RECIPE_FIELDS_MAX_BYTES, "{}", text.len());
    let run = run_of(&mut core);
    assert_eq!((run.steps.len(), run.steps[0].label.as_str()), (3, "Warm"));
}

fn pick(core: &CremaCore, id: &str) -> RelayRecipePick {
    let text = core
        .relay_recipe_pick_json(
            &json!({"id": id, "remote": "relay:example", "hub": "Kitchen tablet", "records": library()})
                .to_string(),
        )
        .unwrap();
    serde_json::from_str(&text).unwrap()
}

fn refused(message: &str) -> RelayRecipePick {
    RelayRecipePick::Refused {
        message: message.into(),
    }
}

#[test]
fn a_remote_picks_only_the_hubs_live_recipes_that_need_the_de1() {
    let core = hub();
    assert_eq!(
        pick(&core, "recipe:white"),
        RelayRecipePick::Allowed {
            run_effect: RunEffect::None,
            offer_undo: false
        }
    );
    let missing = refused("That recipe isn\u{2019}t on Kitchen tablet");
    assert_eq!(pick(&core, "recipe:elsewhere"), missing);
    assert_eq!(pick(&core, "recipe:gone"), missing, "deleted");
    assert_eq!(
        pick(&core, "recipe:newer"),
        refused("That recipe needs a newer Crema on Kitchen tablet")
    );
    assert_eq!(
        pick(&core, "recipe:hand"),
        refused(
            "That recipe doesn\u{2019}t use the machine, so it can only be picked on Kitchen tablet"
        )
    );
    assert!(
        core.relay_recipe_pick_json(r#"{"id":"recipe:white"}"#)
            .is_err()
    );
}

/// M6: a remote moves the hub's run, so its pick meets the gate the hub's
/// own picker does, and the answer itself moves nothing.
#[test]
fn a_remotes_pick_goes_through_the_pick_gate() {
    // Espresso, steam, hot water and flush, by the DE1's state byte.
    for (state, message) in [
        (4, "Finish the current shot first"),
        (5, "Finish steaming first"),
        (6, "Finish the hot water first"),
        (15, "Finish flushing first"),
    ] {
        let mut core = hub();
        core.on_notification(Source::De1State, &[state, 5], 1_000);
        assert_eq!(pick(&core, "recipe:white"), refused(message), "{state}");
        assert_eq!(
            core.recipe_relay_fields(&[]).pick_lock.unwrap().note,
            message,
            "the remote shows the same words before it asks"
        );
    }

    let mut core = hub();
    let armed = || drink("recipe:armed", "Example armed");
    arm(&mut core, armed(), "run:one", 1_000);
    let ended = |partial| RelayRecipePick::Allowed {
        run_effect: RunEffect::Ended { partial },
        offer_undo: true,
    };
    assert_eq!(pick(&core, "recipe:white"), ended(false));
    act(&mut core, RunActionKind::Start, 2_000);
    assert_eq!(
        pick(&core, "recipe:white"),
        refused("Finish the current brew first"),
        "a hand step is being made"
    );
    // Its library check comes first: the words name what is wrong with it.
    assert_eq!(
        pick(&core, "recipe:gone"),
        refused("That recipe isn\u{2019}t on Kitchen tablet")
    );
    act(&mut core, RunActionKind::Next, 3_000);
    let before = core.session_state_json(3_000, WALL + 3_000);
    assert_eq!(
        pick(&core, "recipe:white"),
        refused("Finish the current brew first"),
        "between steps: a remote never ends a started recipe (X69)"
    );
    assert_eq!(
        core.session_state_json(3_000, WALL + 3_000),
        before,
        "the answer changes nothing"
    );
    // The recipe already armed is picked already.
    let mut core = hub();
    arm(&mut core, library().remove(0), "run:one", 1_000);
    assert_eq!(
        pick(&core, "recipe:white"),
        RelayRecipePick::Allowed {
            run_effect: RunEffect::None,
            offer_undo: false
        }
    );
}

#[test]
fn the_status_names_the_run_its_step_and_how_the_last_one_closed() {
    let mut core = hub();
    assert_eq!(core.recipe_status(), RecipeStatus::default());
    arm(&mut core, library().remove(0), "run:one", 1_000);
    let status = core.recipe_status();
    assert_eq!(status.name.as_deref(), Some("Example white"));
    assert_eq!(status.step.as_deref(), Some("Wait · 1 of 3"));
    assert_eq!(status.last_run, None);

    act(&mut core, RunActionKind::Start, 2_000);
    act(&mut core, RunActionKind::Skip, 8_000);
    assert_eq!(core.recipe_status().step.as_deref(), Some("Shot · 2 of 3"));
    act(&mut core, RunActionKind::End, 10_000);
    let ended = core.recipe_status();
    assert_eq!((ended.name, ended.step), (None, None));
    let last = ended.last_run.unwrap();
    assert_eq!((last.run_id.as_str(), last.completed), ("run:one", false));

    // Done: the next cup is armed, and the step says so while the card shows.
    arm(&mut core, library().remove(0), "run:two", 20_000);
    act(&mut core, RunActionKind::Start, 21_000);
    for at in [22_000, 23_000, 24_000] {
        act(&mut core, RunActionKind::Skip, at);
    }
    let done = core.recipe_status();
    assert_eq!(done.step.as_deref(), Some("done"));
    assert_eq!(done.name.as_deref(), Some("Example white"));
    let last = done.last_run.unwrap();
    assert_eq!((last.run_id.as_str(), last.completed), ("run:two", true));

    // A brew by hand isn't told, as it can't be picked from there.
    arm(&mut core, hand_brew(), "run:hand", 40_000);
    assert_eq!(core.recipe_status().name, None);
}

/// A pour in a drink: the card leads with the weight while the scale reads,
/// from the step's own zero. Only what happens is relayed, not each reading.
#[test]
fn a_pour_relays_its_lead_and_not_each_reading() {
    let mut core = hub();
    core.connect_scale("BOOKOO_SC", &[]);
    let mut doc = library().remove(0);
    doc["steps"][0] = json!({
        "id": "s_add00001", "kind": "add", "advance": "manual",
        "target": {"mode": "add", "g": 50, "on": "cupScale"}
    });
    let weigh = |core: &mut CremaCore, g: f32, at: u64| {
        let packet = crate::scale_trust_tests::bookoo(g);
        let _ = core.on_notification(Source::ScaleWeight, &packet, at);
        // The shell hands the run each reading.
        let reading = de1_domain::RunReading {
            role: de1_domain::DeviceRole::CupScale,
            weight_g: g,
            flow_g_s: None,
        };
        let now = core.recipe_now(ms_to_duration(at));
        let _ = core.change_recipe_run(|run| run.reading(&reading, now));
    };
    for at in 0..10 {
        weigh(&mut core, 20.0, at * 100);
    }
    arm(&mut core, doc, "run:pour", 1_000);
    for at in 10..20 {
        weigh(&mut core, 20.0, at * 100);
    }
    act(&mut core, RunActionKind::Start, 2_000);
    weigh(&mut core, 20.0, 2_100);
    let first = run_of(&mut core);
    assert_eq!(first.lead, Some(de1_domain::RunLead::Weight));
    assert_eq!(first.steps[0].weighs_from_g, Some(20.0));
    for at in 0..10_u8 {
        weigh(&mut core, 20.0 + f32::from(at), 2_200 + u64::from(at) * 100);
        assert_eq!(run_of(&mut core), first, "{at}");
    }
    let _ = core.on_tick(9_000);
    let lost = run_of(&mut core);
    assert_eq!(lost.lead, Some(de1_domain::RunLead::Instruction));
    assert_eq!(lost.steps[0].weighs_from_g, None);
    assert!(lost.waits_for_next);
}

/// Steam from the group head during a hand step, and with the recipe only
/// armed: it leads while it runs, and changes neither step nor phase.
#[test]
fn steam_outside_its_step_leads_while_it_runs() {
    const STEAM: u8 = de1_protocol::MachineState::Steam as u8;
    for started in [true, false] {
        let mut core = hub();
        let _ = core.on_notification(Source::De1State, &[2, 0], 100);
        arm(&mut core, library().remove(0), "run:one", 1_000);
        if started {
            act(&mut core, RunActionKind::Start, 2_000);
        }
        let before = run_of(&mut core);
        assert_eq!(before.lead.is_some(), started);
        assert_ne!(before.lead, Some(de1_domain::RunLead::Steam));
        let _ = core.on_notification(Source::De1State, &[STEAM, 5], 2_500);
        let steaming = run_of(&mut core);
        assert_eq!(steaming.lead, Some(de1_domain::RunLead::Steam));
        assert_eq!(
            (&steaming.current, steaming.phase),
            (&before.current, before.phase)
        );
        // A purge: nothing counted.
        let _ = core.on_notification(Source::De1State, &[2, 0], 4_000);
        let after = run_of(&mut core);
        assert_eq!((after.lead, after.phase), (before.lead, before.phase));
        assert_eq!(after.current, before.current);
    }
}

/// The card goes by whether the scale reads. A dose scale gone quiet leaves
/// a timed bloom its clock, still connected; a cup scale too slow for a
/// weight stop still leads, and still ends the step.
#[test]
fn the_lead_goes_by_the_scales_readings() {
    let start = |on: &str, more: Value| {
        let mut core = hub();
        core.connect_scale("BOOKOO_SC", &[]);
        let _ = core.connect_dose_scale("BOOKOO_SC", &[]);
        let mut step = json!({
            "id": "s_bloom001", "kind": "bloom", "target": {"mode": "total", "g": 50, "on": on}
        });
        let more = more.as_object().unwrap().clone();
        step.as_object_mut().unwrap().extend(more);
        let mut doc = hand_brew();
        doc["steps"] = json!([step, {"id": "s_wait0001", "kind": "wait", "durationS": 90}]);
        arm(&mut core, doc, "run:hand", 1_000);
        act(&mut core, RunActionKind::Start, 2_000);
        core
    };
    let reads = |core: &mut CremaCore, dose: bool, g: f32, at: u64| {
        let (source, role) = if dose {
            (Source::DoseScaleWeight, de1_domain::DeviceRole::DoseScale)
        } else {
            (Source::ScaleWeight, de1_domain::DeviceRole::CupScale)
        };
        let _ = core.on_notification(source, &crate::scale_trust_tests::bookoo(g), at);
        let reading = de1_domain::RunReading {
            role,
            weight_g: g,
            flow_g_s: None,
        };
        let now = core.recipe_now(ms_to_duration(at));
        let _ = core.change_recipe_run(|run| run.reading(&reading, now));
        let _ = core.on_tick(at + 1);
    };
    let lead = |core: &CremaCore| core.recipe_run_view().unwrap().lead.unwrap();

    let mut core = start("doseScale", json!({"durationS": 45, "advance": "manual"}));
    for i in 0..10 {
        reads(&mut core, true, 20.0, 2_100 + i * 100);
    }
    assert_eq!(lead(&core), de1_domain::RunLead::Weight);
    let quiet = core.on_tick(4_200);
    assert!(quiet.events.contains(&crate::Event::DoseScaleStale));
    assert!(core.run_scale_state().is_none(), "still connected");
    assert_eq!(lead(&core), de1_domain::RunLead::Time);
    reads(&mut core, true, 25.0, 4_300);
    assert_eq!(lead(&core), de1_domain::RunLead::Weight);

    let mut core = start("cupScale", json!({}));
    for i in 0..8 {
        reads(&mut core, false, 20.0, 2_100 + i * 900);
    }
    assert!(!core.scale_operational(), "too slow to stop a shot");
    let view = core.recipe_run_view().unwrap();
    assert_eq!(view.lead, Some(de1_domain::RunLead::Weight));
    assert!(!view.waits_for_next);
    reads(&mut core, false, 51.0, 9_300);
    let view = core.recipe_run_view().unwrap();
    assert_eq!(view.current.as_deref(), Some("s_wait0001"), "by itself");
}
