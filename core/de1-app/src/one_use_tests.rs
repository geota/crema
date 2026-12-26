//! The one-use request slot (#864): the water after a shot, and what it
//! shares with a wake or a sleep.

use std::time::Duration;

use de1_domain::idle_sleep::IdleSleepInput;
use de1_domain::{BrewDefaults, ConnectSweepSettings, CupChanges, HotWaterDose, blank_profile};
use de1_protocol::{MachineState, requested_state};

use crate::{Command, CoreOutput, CremaCore, Source, SteamHotWaterTargets, WriteTarget};

const IDLE: u8 = MachineState::Idle as u8;
const T: u64 = 10_000;

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// A core of a shell that asks at the queue's head, linked to a DE1 that
/// reports `state`.
fn linked(state: MachineState) -> CremaCore {
    let mut core = CremaCore::new();
    core.follow_water_override = true;
    core.set_transport_admission(true);
    let _ = core.connect_sweep(&ConnectSweepSettings::default(), 1_000);
    let _ = core.idle_sleep(IdleSleepInput::Link { ready: true }, 1_050);
    let _ = report(&mut core, state, 1_100);
    let _ = core.on_tick(T);
    core
}

fn report(core: &mut CremaCore, state: MachineState, at: u64) -> CoreOutput {
    core.on_notification(Source::De1State, &[state as u8, 0], at)
}

/// The machine states `out` asks for.
fn requests(out: &CoreOutput) -> Vec<u8> {
    out.commands
        .iter()
        .filter_map(|c| match c {
            Command::WriteCharacteristic {
                target: WriteTarget::De1RequestedState,
                data,
                ..
            } => Some(data[0]),
            _ => None,
        })
        .collect()
}

fn token(out: &CoreOutput) -> Option<String> {
    out.admission()
}

/// The water, prepared at [`T`] to be let out within a second.
fn prepared(core: &mut CremaCore) -> String {
    let mut out = CoreOutput::default();
    assert!(core.prepare_follow_water(ms(T + 1_000), &mut out));
    assert_eq!(out.commands.len(), 1, "the request, and no packet");
    assert_eq!(requests(&out), [requested_state(MachineState::HotWater)]);
    token(&out).expect("a token")
}

fn refused(core: &mut CremaCore) -> bool {
    let mut out = CoreOutput::default();
    let refused = !core.prepare_follow_water(ms(T + 1_000), &mut out);
    assert_eq!(refused, out.commands.is_empty() && out.events.is_empty());
    refused
}

/// One yes, and only then does the request count as on its way.
#[test]
fn a_water_is_let_out_once() {
    let mut core = linked(MachineState::Idle);
    let token = prepared(&mut core);
    assert!(!core.state_request_outstanding(), "queued isn't sent");
    assert!(core.accept_request(&token, ms(T + 400), Some(IDLE), false));
    assert!(core.state_request_outstanding());
    assert!(!core.accept_request(&token, ms(T + 401), Some(IDLE), false));
    assert!(refused(&mut core), "nor another behind it");
}

/// What the link knows at the queue's head, and the deadline. A refusal is
/// final, also when the reason passes.
#[test]
fn a_water_late_or_not_idle_on_the_link_is_refused_for_good() {
    for (at, latest) in [
        (T + 1_001, Some(IDLE)),
        (T + 400, None),
        (T + 400, Some(MachineState::Espresso as u8)),
        (T + 400, Some(MachineState::Sleep as u8)),
        (T + 400, Some(MachineState::SchedIdle as u8)),
    ] {
        let mut core = linked(MachineState::Idle);
        let token = prepared(&mut core);
        assert!(
            !core.accept_request(&token, ms(at), latest, false),
            "{latest:?}"
        );
        assert!(!core.accept_request(&token, ms(T + 400), Some(IDLE), false));
        assert!(!core.state_request_outstanding());
        assert!(token_free(&core.on_tick(T + 500)), "not prepared again");
    }
    let mut core = linked(MachineState::Idle);
    let token = prepared(&mut core);
    assert!(core.accept_request(&token, ms(T + 1_000), Some(IDLE), false));
}

fn token_free(out: &CoreOutput) -> bool {
    token(out).is_none() && requests(out).is_empty()
}

/// Everything that happens while the write is queued, and what it leaves.
#[test]
fn anything_between_drops_a_queued_water() {
    type Between = fn(&mut CremaCore);
    let cases: [(&str, Between); 11] = [
        ("Stop", |c| {
            let _ = c.request_machine_state(MachineState::Idle);
        }),
        ("Start by hand", |c| {
            let _ = c.request_machine_state(MachineState::HotWater);
        }),
        ("steam", |c| {
            let _ = c.request_machine_state(MachineState::Steam);
        }),
        ("a sleep", |c| {
            let _ = c.request_machine_state(MachineState::Sleep);
        }),
        ("a headless sleep", |c| {
            let _ = c.headless_sleep(ms(T + 100));
        }),
        ("a guarded sleep, only asked", |c| {
            let _ = c.ask_headless_sleep_until(ms(T + 100), None);
        }),
        ("a shot", |c| {
            let _ = c.start_shot(
                &blank_profile(&BrewDefaults::default()),
                &CupChanges::default(),
                ms(T + 100),
            );
        }),
        ("a state report", |c| {
            let _ = report(c, MachineState::HotWaterRinse, T + 100);
            let _ = report(c, MachineState::Idle, T + 200);
        }),
        ("the link", |c| {
            let _ = c.reset();
            let _ = report(c, MachineState::Idle, T + 200);
        }),
        ("a mirror", |c| {
            c.set_read_only(true);
            c.set_read_only(false);
        }),
        ("a firmware flash", |c| c.firmware_lock_override = true),
    ];
    for (what, between) in cases {
        let mut core = linked(MachineState::Idle);
        let token = prepared(&mut core);
        between(&mut core);
        assert!(
            !core.accept_request(&token, ms(T + 400), Some(IDLE), false),
            "{what}"
        );
    }
}

/// It needs a shell that asks, a DE1 known Idle and nothing else pending.
#[test]
fn a_water_is_prepared_only_on_an_idle_quiet_machine() {
    for state in [
        MachineState::Sleep,
        MachineState::SchedIdle,
        MachineState::HotWater,
        MachineState::Espresso,
        MachineState::Refill,
    ] {
        assert!(refused(&mut linked(state)), "{state:?}");
    }
    let mut core = linked(MachineState::Idle);
    core.set_transport_admission(false);
    assert!(refused(&mut core), "a shell that never asks");
    let mut core = linked(MachineState::Idle);
    let _ = core.request_machine_state(MachineState::Steam);
    assert!(refused(&mut core), "a steam on its way");
    let mut core = linked(MachineState::Idle);
    let _ = core.ask_headless_sleep_until(ms(T), None);
    assert!(refused(&mut core), "a sleep asked for");
    let mut core = linked(MachineState::Idle);
    let _ = core.on_tick(T + 1_001);
    assert!(refused(&mut core), "too late");
}

/// The slot is one: a water never takes a queued sleep's, and a sleep asked
/// after a water goes instead of it.
#[test]
fn a_queued_sleep_and_a_water_never_both_go() {
    let mut core = linked(MachineState::Idle);
    let (_, out) = core.headless_sleep(ms(T));
    let sleep = token(&out).expect("prepared");
    assert!(refused(&mut core));
    assert!(core.accept_request(&sleep, ms(T + 100), Some(IDLE), false));

    let mut core = linked(MachineState::Idle);
    let water = prepared(&mut core);
    let (_, out) = core.headless_sleep(ms(T + 100));
    assert_eq!(requests(&out), [requested_state(MachineState::Sleep)]);
    let sleep = token(&out).expect("prepared at once");
    assert!(!core.accept_request(&water, ms(T + 200), Some(IDLE), false));
    assert!(core.accept_request(&sleep, ms(T + 200), Some(IDLE), false));
}

/// A write that never left the queue doesn't hold the slot past its deadline.
#[test]
fn a_water_never_asked_about_gives_the_slot_back() {
    let mut core = linked(MachineState::Idle);
    let _ = prepared(&mut core);
    let _ = core.on_tick(T + 1_000);
    assert!(core.state_prepared());
    let _ = core.on_tick(T + 1_001);
    assert!(!core.state_prepared());
}

/// A sleep's own entry never lets a water out.
#[test]
fn a_waters_token_is_no_sleeps() {
    let mut core = linked(MachineState::Idle);
    let water = prepared(&mut core);
    assert!(!core.accept_headless_sleep(&water, ms(T + 100)));
    assert!(core.accept_request(&water, ms(T + 200), Some(IDLE), false));
}

/// A core built anew never says yes to the old one's queued write.
#[test]
fn a_new_core_refuses_the_old_ones_water() {
    let old = prepared(&mut linked(MachineState::Idle));
    let mut core = linked(MachineState::Idle);
    let _ = core.on_tick(T + 50);
    let new = prepared(&mut core);
    assert!(!core.accept_request(&old, ms(T + 100), Some(IDLE), false));
    assert!(core.accept_request(&new, ms(T + 100), Some(IDLE), false));
}

/// Nor is one replaced within the same millisecond let out as the next.
#[test]
fn each_preparation_has_its_own_token() {
    let mut core = linked(MachineState::Idle);
    let old = prepared(&mut core);
    core.drop_prepared_water();
    let new = prepared(&mut core);
    assert!(!core.accept_request(&old, ms(T), Some(IDLE), false));
    assert!(core.accept_request(&new, ms(T), Some(IDLE), false));
}

/// No machine may have it yet, asked at both ends (#864's PR 3 says which).
#[test]
fn a_machine_that_may_not_have_it_gets_no_water() {
    let mut core = linked(MachineState::Idle);
    core.follow_water_override = false;
    assert!(refused(&mut core));
    core.follow_water_override = true;
    let token = prepared(&mut core);
    core.follow_water_override = false;
    assert!(!core.accept_request(&token, ms(T + 100), Some(IDLE), false));
    assert!(!core.state_request_outstanding());
}

/// A sleep let out and then withdrawn can still put the DE1 to sleep, also
/// after it reported Idle once more: no water until its time is up.
#[test]
fn a_withdrawn_sleep_still_on_its_way_holds_the_water() {
    let until = ms(T + 60_000);
    let ask = |core: &mut CremaCore| core.prepare_follow_water(until, &mut CoreOutput::default());
    let mut core = linked(MachineState::Idle);
    let (_, out) = core.headless_sleep(ms(T));
    let sleep = token(&out).expect("prepared");
    assert!(core.accept_request(&sleep, ms(T + 100), Some(IDLE), false));
    let id = core.power_intent().expect("stands").id;
    core.cancel_power(id);
    let _ = report(&mut core, MachineState::Idle, T + 200);
    assert!(core.power_intent().is_none() && core.quiet_dispatch_ready());
    assert!(!ask(&mut core));
    let _ = core.on_tick(T + 10_099);
    assert!(!ask(&mut core), "to the end of its time");
    let _ = core.on_tick(T + 10_100);
    assert!(ask(&mut core));
}

/// The token is on the write it lets out, so nothing else in the output can
/// use it up.
#[test]
fn only_the_prepared_write_names_the_token() {
    let mut core = linked(MachineState::Idle);
    let mut out = core.request_machine_state(MachineState::Steam);
    let _ = report(&mut core, MachineState::Steam, T + 10);
    let _ = report(&mut core, MachineState::Idle, T + 20);
    assert!(core.prepare_follow_water(ms(T + 1_000), &mut out));
    let named: Vec<(u8, bool)> = out
        .commands
        .iter()
        .filter_map(|c| match c {
            Command::WriteCharacteristic {
                target: WriteTarget::De1RequestedState,
                data,
                token,
            } => Some((data[0], token.is_some())),
            _ => None,
        })
        .collect();
    assert_eq!(
        named,
        [
            (requested_state(MachineState::Steam), false),
            (requested_state(MachineState::HotWater), true),
        ]
    );
}

/// A replay sets the core aside: nothing prepared is left behind.
#[test]
fn a_replay_drops_what_is_prepared() {
    let mut core = linked(MachineState::Idle);
    let token = prepared(&mut core);
    core.drop_prepared_request();
    assert!(!core.accept_request(&token, ms(T + 100), Some(IDLE), false));
}

/// A pour the user asks for brings a waiting settings packet along. This one
/// never does: its packet was confirmed first, or it doesn't go.
#[test]
fn a_water_never_brings_a_packet_along() {
    let waiting = || {
        let mut core = linked(MachineState::Idle);
        let _ = core.set_steam_hotwater_targets(&SteamHotWaterTargets {
            steam_temp_c: 160.0,
            steam_timeout_s: 30.0,
            hot_water_temp_c: 80.0,
            hot_water: HotWaterDose::default(),
        });
        let _ = core.on_tick(T);
        core.shot_settings_written = None;
        core
    };
    let packets = |out: &CoreOutput| out.commands.len() - requests(out).len();
    let by_hand = waiting().request_machine_state(MachineState::HotWater);
    assert_eq!(packets(&by_hand), 1);
    let mut core = waiting();
    let water = prepared(&mut core);
    assert!(core.accept_request(&water, ms(T + 100), Some(IDLE), false));
}
