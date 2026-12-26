//! M5, arm-only (`recipes-unified.md` §3.8): no sequence of headless arms,
//! ticks and machine events makes the core start a flow, lift eco or write
//! to a grinder. A headless source reaches the runner only through
//! `recipe_arm_headless`, whose `HeadlessArm` can't name a step or a start;
//! this checks that nothing the core does on its own after such an arm
//! starts one either. A person's own start may be waiting when the arm comes:
//! the arm is refused then, and only that start goes out. Picks (X69) are among the steps: one that leaves the
//! armed run sends nothing by itself, tare and timer commands included, and
//! nothing the core does afterwards starts a flow.

use std::collections::BTreeMap;
use std::time::Duration;

use de1_app::{
    Command, CoreOutput, CremaCore, Event, HeadlessArm, Source, SteamHotWaterTargets, WriteTarget,
};
use de1_domain::recipe_pick::{PickOrigin, PickRequest, PickTarget, PickVerdict, RunEffect};
use de1_domain::{
    BrewDefaults, CaptureAuthority, ConnectSweepSettings, CremaProfile, CupChanges, HeadlessSource,
    HotWaterDose, HotWaterMode, RecipeDoc, RecipeFacts, RunArm, RunNow, RunPhase,
};
use de1_protocol::{MachineState, ShotSettings, requested_state};
use proptest::prelude::*;
use serde_json::{Value, json};

const WALL0: u64 = 1_790_000_000_000;

#[derive(Debug, Clone)]
enum Op {
    Arm {
        recipe: usize,
        source: usize,
    },
    Tick {
        ms: u64,
    },
    /// Someone at the machine starts a shot in the app. It may wait for its
    /// profile's upload.
    PersonStart,
    /// A pick, by a person here or a headless source.
    Pick {
        target: PickTarget,
        recipe: usize,
        headless: bool,
    },
    /// The machine reports a state, as a group-head press or its own end.
    State {
        state: u8,
        substate: u8,
    },
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        (0..RECIPES, 0..3usize).prop_map(|(recipe, source)| Op::Arm { recipe, source }),
        (1..30_000u64).prop_map(|ms| Op::Tick { ms }),
        Just(Op::PersonStart),
        (
            prop::sample::select(vec![
                PickTarget::Recipe,
                PickTarget::Profile,
                PickTarget::LibraryLoad,
                PickTarget::Bag,
                PickTarget::Grinder,
            ]),
            0..RECIPES,
            any::<bool>(),
        )
            .prop_map(|(target, recipe, headless)| Op::Pick {
                target,
                recipe,
                headless,
            }),
        prop::sample::select(vec![
            (2u8, 0u8), // Idle
            (0, 0),     // Sleep
            (4, 5),     // Espresso, pouring
            (5, 5),     // Steam
            (6, 5),     // Hot water
            (15, 5),    // Flush
        ])
        .prop_map(|(state, substate)| Op::State { state, substate }),
    ]
}

const RECIPES: usize = 5;

fn shot(id: &str) -> Value {
    json!({"id": id, "kind": "shot",
           "profile": {"type": "profile", "id": "profile:latte", "name": "Latte"},
           "doseG": 20, "yieldTarget": {"mode": "grams", "value": 45}})
}

fn recipe(i: usize) -> Value {
    let water = json!({"id": "s_water001", "kind": "water",
                       "amount": {"mode": "timesShot", "value": 3}, "tempC": 85});
    let steam = json!({"id": "s_milk0001", "kind": "steam", "milkG": 130, "steamS": 30});
    let tap = json!({"id": "s_tap00001", "kind": "instruction", "label": "Add ice"});
    match i {
        0 => json!([shot("s_shot0001"), water]),
        1 => json!([{"id": "s_water001", "kind": "water",
                     "amount": {"mode": "grams", "value": 200}, "tempC": 90}]),
        2 => json!([steam, shot("s_shot0001")]),
        3 => json!([tap, shot("s_shot0001"), steam]),
        _ => json!([tap]),
    }
}

fn latte() -> CremaProfile {
    let mut p = de1_domain::blank_profile(&BrewDefaults::default());
    p.id = "profile:latte".into();
    p.name = "Latte".into();
    p
}

fn arm(i: usize, source: usize) -> HeadlessArm {
    let steps = recipe(i);
    let doc = RecipeDoc::from_value(json!({
        "v": 1, "id": format!("recipe:{i}"), "name": "Drink", "createdAt": 1, "updatedAt": 1,
        "steps": steps
    }))
    .expect("a recipe");
    let has_shot = steps
        .as_array()
        .is_some_and(|a| a.iter().any(|s| s["kind"] == "shot"));
    HeadlessArm {
        source: [
            HeadlessSource::Mqtt,
            HeadlessSource::HomeAssistant,
            HeadlessSource::Widget,
        ][source],
        recipe: doc,
        plan: RunArm::default(),
        shot_profiles: has_shot
            .then(|| ("s_shot0001".to_owned(), latte()))
            .into_iter()
            .collect::<BTreeMap<_, _>>(),
    }
}

/// What a headless arm must never cause: a flow request (anything but Idle
/// or Sleep), a grinder write, or a packet that turns the steam heater on
/// (the user's is off, eco).
fn forbidden(out: &CoreOutput) -> Option<String> {
    let quiet = [
        requested_state(MachineState::Idle),
        requested_state(MachineState::Sleep),
    ];
    out.commands.iter().find_map(|c| match c {
        Command::WriteCharacteristic {
            target: WriteTarget::De1RequestedState,
            data,
            ..
        } if data.first().is_some_and(|b| !quiet.contains(b)) => {
            Some(format!("a flow request {data:?}"))
        }
        Command::WriteGrinder { .. } => Some("a grinder write".to_owned()),
        Command::WriteCharacteristic {
            target: WriteTarget::De1ShotSettings | WriteTarget::De1ShotSettingsWhenIdle,
            data,
            ..
        } => ShotSettings::decode(data)
            .ok()
            .filter(|s| s.steam_temp_c > 0.0)
            .map(|s| format!("the steam heater on: {s:?}")),
        _ => None,
    })
}

fn core() -> CremaCore {
    let mut core = CremaCore::new();
    let _ = core.on_notification(Source::De1State, &[2, 0], 0);
    let _ = core.connect_sweep(&ConnectSweepSettings::default(), 10);
    let _ = core.set_steam_hotwater_targets(&SteamHotWaterTargets {
        steam_temp_c: 0.0,
        steam_timeout_s: 12.0,
        hot_water_temp_c: 80.0,
        hot_water: HotWaterDose {
            mode: HotWaterMode::Volume,
            volume_ml: 150.0,
            ..HotWaterDose::default()
        },
    });
    let mut daily = latte();
    daily.id = "profile:daily".into();
    let _ = core.set_desired_profile(
        Some(&daily),
        &CupChanges::default(),
        Duration::from_millis(20),
    );
    core
}

proptest! {
    #[test]
    fn a_headless_arm_never_starts_a_flow(
        first in (0..RECIPES, 0..3usize),
        ops in prop::collection::vec(op(), 1..40),
    ) {
        let mut core = core();
        let mut t = 1_000u64;
        let mut other = latte();
        other.id = "profile:other".into();
        other.name = "Other".into();
        let authority = CaptureAuthority { generation: 1, epoch: "epoch:model".into() };
        let ops = std::iter::once(Op::Arm { recipe: first.0, source: first.1 }).chain(ops);
        for op in ops {
            t += 100;
            // Only a start a person asked for, still waiting, may go out.
            let mut asked = core.shot_starting();
            let out = match op {
                Op::Arm { recipe, source } => {
                    let at = RunNow { mono_ms: t, wall_ms: WALL0 + t };
                    // An arm returns no machine output; a refused one is fine.
                    let armed = core.recipe_arm_headless(
                        arm(recipe, source),
                        &RecipeFacts::default(),
                        &authority,
                        at,
                    );
                    prop_assert!(!asked || armed.is_err(), "armed under a waiting start");
                    prop_assert_eq!(core.shot_starting(), asked);
                    CoreOutput::default()
                }
                Op::Tick { ms } => {
                    t += ms;
                    core.on_tick(t)
                }
                Op::PersonStart => {
                    asked = true;
                    core.start_shot(&other, &CupChanges::default(), Duration::from_millis(t)).output
                }
                Op::Pick { target, recipe, headless } => {
                    let request = PickRequest {
                        target,
                        id: format!("recipe:{recipe}"),
                        origin: if headless {
                            PickOrigin::Headless(HeadlessSource::Mqtt)
                        } else {
                            PickOrigin::Picker
                        },
                        bag_changes_profile: None,
                    };
                    let before = core.recipe_run_view().map(|v| (v.run_id, v.phase));
                    let at = RunNow { mono_ms: t, wall_ms: WALL0 + t };
                    // Ending a started run needs the write-behind route,
                    // which this core hasn't: an error, nothing sent.
                    let Ok((verdict, out)) = core.commit_pick(&request, at) else {
                        prop_assert!(!headless, "only a person ends a started run");
                        continue;
                    };
                    prop_assert!(out.commands.is_empty(), "a pick sent {:?}", out.commands);
                    let after = core.recipe_run_view().map(|v| (v.run_id, v.phase));
                    match (&verdict, before) {
                        (
                            PickVerdict::Allowed { run_effect: RunEffect::Ended { .. }, .. },
                            Some((id, RunPhase::Armed)),
                        ) => prop_assert_eq!(after, Some((id, RunPhase::Ended))),
                        (_, before) => prop_assert_eq!(after, before),
                    }
                    out
                }
                Op::State { state, substate } => {
                    core.on_notification(Source::De1State, &[state, substate], t)
                }
            };
            let bad = forbidden(&out).filter(|b| !(asked && b == "a flow request [4]"));
            prop_assert!(bad.is_none(), "{bad:?} at {t}");
            // The shell drains the run's checkpoints, as it does live.
            while core.take_recipe_session_change().is_some() {}
        }
    }
}

/// The oracle sees what it must: an app's own hot-water start is a flow
/// request, and every recipe shape arms from the starting core.
#[test]
fn the_check_sees_a_start_and_every_recipe_arms() {
    let out = core().request_machine_state(MachineState::HotWater);
    assert!(forbidden(&out).is_some());
    for i in 0..RECIPES {
        let mut core = core();
        let at = RunNow {
            mono_ms: 1_000,
            wall_ms: WALL0 + 1_000,
        };
        let authority = CaptureAuthority {
            generation: 1,
            epoch: "epoch:model".into(),
        };
        core.recipe_arm_headless(arm(i, i % 3), &RecipeFacts::default(), &authority, at)
            .expect("armed");
        assert!(core.recipe_run_view().and_then(|v| v.armed_by).is_some());
    }
}

/// The user's steam is on and eco has cooled it: no headless arm, a milk
/// drink's included, lifts eco or warms the heater (M5, #855).
#[test]
fn a_headless_arm_never_lifts_eco() {
    for i in 0..RECIPES {
        let mut core = core();
        let _ = core.set_steam_hotwater_targets(&SteamHotWaterTargets {
            steam_temp_c: 148.0,
            steam_timeout_s: 12.0,
            hot_water_temp_c: 80.0,
            hot_water: HotWaterDose::default(),
        });
        let _ = core.enable_steam_eco_mode(true, 1_000);
        let eco = |out: &CoreOutput| {
            out.events.iter().find_map(|e| match e {
                Event::SteamEcoModeChanged { eco } => Some(*eco),
                _ => None,
            })
        };
        assert_eq!(eco(&core.on_tick(700_000)), Some(true), "eco is on");
        let at = RunNow {
            mono_ms: 701_000,
            wall_ms: WALL0 + 701_000,
        };
        let authority = CaptureAuthority {
            generation: 1,
            epoch: "epoch:model".into(),
        };
        core.recipe_arm_headless(arm(i, i % 3), &RecipeFacts::default(), &authority, at)
            .expect("armed");
        let mut times = Vec::new();
        for t in (702_000..1_000_000).step_by(1_000) {
            let out = core.on_tick(t);
            assert_eq!(eco(&out), None, "recipe {i} lifted eco");
            for c in &out.commands {
                if let Command::WriteCharacteristic {
                    target: WriteTarget::De1ShotSettings | WriteTarget::De1ShotSettingsWhenIdle,
                    data,
                    ..
                } = c
                {
                    let packet = ShotSettings::decode(data).expect("a packet");
                    times.push(packet.steam_timeout_s);
                    assert!(packet.steam_temp_c <= 136.0, "recipe {i}: {packet:?}");
                }
            }
        }
        // The packets are watched at all: the armed Steam step's time, and
        // only its, reaches the DE1.
        let steams = recipe(i)
            .as_array()
            .is_some_and(|a| a.iter().any(|s| s["kind"] == "steam"));
        assert_eq!(times.contains(&30.0), steams, "recipe {i}: {times:?}");
    }
}
