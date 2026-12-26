//! The start policy (#653): no app start unless the DE1 takes them, the
//! policy reported to the shells, and a "didn't start" for steam, hot water
//! and flush the machine never reports.

use std::time::Duration;

use de1_domain::{
    BrewDefaults, ConnectSweepSettings, CremaProfile, CupChanges, FLOW_NOT_ENTERED_MESSAGE,
    StartPolicy, blank_profile, to_wire,
};
use de1_protocol::{MachineState, MmrRegister, requested_state};

use crate::machine_requests::Initiator;
use crate::{
    Command, CoreOutput, CremaCore, Event, FLOW_ENTRY_TIMEOUT, GROUP_HEAD_PRESS_WAIT, Source,
    mmr_reply,
};

const IDLE: [u8; 2] = [2, 0];
const SLEEP: [u8; 2] = [0, 0];
const ESPRESSO: [u8; 2] = [4, 5];
const STEAM: [u8; 2] = [5, 7];
const HOT_WATER: [u8; 2] = [6, 5];
const FLUSH: [u8; 2] = [15, 5];

/// The flows the app starts.
const FLOWS: [MachineState; 4] = [
    MachineState::Espresso,
    MachineState::Steam,
    MachineState::HotWater,
    MachineState::HotWaterRinse,
];
/// The flows that get the "didn't start" timeout (espresso has its own).
const TIMED_FLOWS: [(MachineState, [u8; 2]); 3] = [
    (MachineState::Steam, STEAM),
    (MachineState::HotWater, HOT_WATER),
    (MachineState::HotWaterRinse, FLUSH),
];

/// A connected, idle, settled core whose GhcInfo read `ghc` (`None`: not
/// read yet), stop-on-weight off, at 1 s.
fn connected(ghc: Option<u32>) -> CremaCore {
    let mut core = CremaCore::new_with_model(1);
    core.set_stop_on_weight(false);
    core.set_start_settings(false, false, false);
    if let Some(value) = ghc {
        let _ = read_ghc(&mut core, value, 500);
    }
    let _ = report(&mut core, IDLE, 1_000);
    let _ = core.connect_sweep(&ConnectSweepSettings::default(), 1_000);
    core
}

fn read_ghc(core: &mut CremaCore, value: u32, at_ms: u64) -> CoreOutput {
    core.on_notification(
        Source::De1MmrRead,
        &mmr_reply(MmrRegister::GhcInfo, value),
        at_ms,
    )
}

fn report(core: &mut CremaCore, packet: [u8; 2], at_ms: u64) -> CoreOutput {
    core.on_notification(Source::De1State, &packet, at_ms)
}

fn profile() -> CremaProfile {
    blank_profile(&BrewDefaults::default())
}

fn start(core: &mut CremaCore, at_ms: u64) -> crate::StartShotResult {
    core.start_shot(
        &profile(),
        &CupChanges::default(),
        Duration::from_millis(at_ms),
    )
}

fn policies(out: &CoreOutput) -> Vec<StartPolicy> {
    out.events
        .iter()
        .filter_map(|e| match e {
            Event::StartPolicyChanged { policy } => Some(*policy),
            _ => None,
        })
        .collect()
}

fn not_entered(out: &CoreOutput) -> Vec<(MachineState, String)> {
    out.events
        .iter()
        .filter_map(|e| match e {
            Event::FlowNotEntered {
                state,
                message,
                retry,
            } => {
                assert!(*retry, "the app's own flow request retries as itself");
                Some((*state, message.clone()))
            }
            _ => None,
        })
        .collect()
}

fn not_pressed(out: &CoreOutput) -> Vec<MachineState> {
    out.events
        .iter()
        .filter_map(|e| match e {
            Event::GroupHeadNotPressed { state } => Some(*state),
            _ => None,
        })
        .collect()
}

fn hints(out: &CoreOutput) -> Vec<(MachineState, String)> {
    out.events
        .iter()
        .filter_map(|e| match e {
            Event::StartHint { state, message } => Some((*state, message.clone())),
            _ => None,
        })
        .collect()
}

fn wakes(out: &CoreOutput) -> Vec<f64> {
    out.events
        .iter()
        .filter_map(|e| match e {
            Event::WakeAt { at_ms } => Some(*at_ms),
            _ => None,
        })
        .collect()
}

/// The machine-state requests in `out`, Stop included, as `Some(byte)` /
/// `None` (Stop).
fn machine_writes(out: &CoreOutput) -> Vec<Option<u8>> {
    out.commands
        .iter()
        .filter_map(|c| match c {
            Command::WriteCharacteristic {
                target: crate::WriteTarget::De1RequestedState,
                data,
                ..
            } => Some(data.first().copied()),
            Command::Stop => Some(None),
            _ => None,
        })
        .collect()
}

// ── The policy ────────────────────────────────────────────────────────────

/// The core reads the same table as the domain function; before the read
/// it's `Unknown`, which behaves as `AppStart` (#811).
#[test]
fn the_core_policy_follows_the_ghc_read() {
    let core = connected(None);
    assert_eq!(core.start_policy(), StartPolicy::Unknown);
    for (ghc, want) in [
        (0, StartPolicy::AppStart),
        (1, StartPolicy::AppStart),
        (2, StartPolicy::AppStart),
        (3, StartPolicy::GroupHeadOnly),
        (4, StartPolicy::AppStart),
        (5, StartPolicy::GroupHeadOnly),
        (8, StartPolicy::GroupHeadOnly),
        (u32::MAX, StartPolicy::GroupHeadOnly),
    ] {
        let mut core = connected(None);
        let out = read_ghc(&mut core, ghc, 2_000);
        assert_eq!(core.start_policy(), want, "{ghc}");
        assert_eq!(policies(&out), vec![want], "{ghc}: the read reports it");
        // The raw register still reaches the shells, before the policy.
        let mmr = out
            .events
            .iter()
            .position(|e| matches!(e, Event::MmrValue { register: MmrRegister::GhcInfo, value } if *value == ghc));
        let policy = out
            .events
            .iter()
            .position(|e| matches!(e, Event::StartPolicyChanged { .. }));
        assert!(mmr.is_some() && mmr < policy, "{ghc}: {:?}", out.events);
    }
}

/// Other registers say nothing about the policy.
#[test]
fn only_the_ghc_read_reports_the_policy() {
    let mut core = connected(None);
    for register in [
        MmrRegister::FirmwareVersion,
        MmrRegister::MachineModel,
        MmrRegister::SerialNumber,
    ] {
        let out = core.on_notification(Source::De1MmrRead, &mmr_reply(register, 3), 2_000);
        assert!(policies(&out).is_empty(), "{register:?}");
    }
    assert_eq!(core.start_policy(), StartPolicy::Unknown);
}

/// A reset (the shells' disconnect) forgets the read: Unknown again, and
/// reported, until the next connection's read lands.
#[test]
fn a_reset_forgets_the_policy_until_the_next_read() {
    let mut core = connected(Some(0));
    assert_eq!(core.start_policy(), StartPolicy::AppStart);
    let out = core.reset();
    assert_eq!(policies(&out), vec![StartPolicy::Unknown]);
    assert_eq!(core.start_policy(), StartPolicy::Unknown);
    let _ = report(&mut core, IDLE, 5_000);
    let out = core.request_machine_state(MachineState::Steam);
    assert_eq!(
        machine_writes(&out),
        vec![Some(requested_state(MachineState::Steam))],
        "before the read a start goes out, as de1app's and Decenza's: {out:?}"
    );
    let _ = read_ghc(&mut core, 3, 5_100);
    assert_eq!(core.start_policy(), StartPolicy::GroupHeadOnly);
}

/// A read-only mirror never reports the policy, never refuses with it and
/// never times a flow (#653: "never applies or emits any of this").
#[test]
fn a_mirror_emits_none_of_it() {
    let mut core = CremaCore::new_with_model(1);
    core.set_read_only(true);
    assert!(policies(&read_ghc(&mut core, 3, 500)).is_empty());
    assert!(policies(&core.reset()).is_empty(), "nor on a reset");
    let _ = read_ghc(&mut core, 3, 600);
    let _ = report(&mut core, IDLE, 1_000);
    for state in FLOWS {
        let out = core.request_machine_state(state);
        assert!(out.commands.is_empty(), "{state:?}");
        assert!(
            !out.events
                .iter()
                .any(|e| matches!(e, Event::MachineRequestRefused { .. })),
            "{state:?}: {out:?}"
        );
    }
    assert!(
        hints(&core.on_tick(6_000)).is_empty(),
        "no hint on a mirror"
    );
    assert!(not_entered(&core.on_tick(20_000)).is_empty());
    assert!(not_pressed(&core.on_tick(90_000)).is_empty());
}

// ── Every flow tap goes out (#808, #811) ────────────────────────────────

/// `start_shot` and every flow request go out under every policy, as
/// de1app's `start_*` do (`de1plus/machine.tcl`): from Idle the flow state,
/// from Sleep the go-idle bounce (which wakes the machine) and then the flow
/// state. On a group-head machine the request lights the matching button.
#[test]
fn every_flow_tap_goes_out_under_every_policy() {
    for ghc in [None, Some(0), Some(3), Some(5), Some(u32::MAX)] {
        let mut core = connected(ghc);
        let r = start(&mut core, 2_000);
        assert!(r.accepted, "{ghc:?}: {:?}", r.refusal);
        assert!(core.shot_starting(), "{ghc:?}");
        for (from, bounce) in [(IDLE, false), (SLEEP, true)] {
            for state in FLOWS {
                let mut core = connected(ghc);
                let _ = report(&mut core, from, 1_500);
                let out = core.request_machine_state(state);
                let mut want = vec![];
                if bounce {
                    want.push(Some(requested_state(MachineState::Idle)));
                }
                want.push(Some(requested_state(state)));
                assert_eq!(
                    machine_writes(&out),
                    want,
                    "{ghc:?} {state:?} from {from:?}"
                );
                assert!(
                    !out.events
                        .iter()
                        .any(|e| matches!(e, Event::MachineRequestRefused { .. })),
                    "{ghc:?} {state:?}: {out:?}"
                );
            }
        }
    }
}

/// The same requests go out on a machine that takes app starts.
#[test]
fn app_start_sends_every_flow() {
    for ghc in [0, 1, 2, 4] {
        for state in FLOWS {
            let mut core = connected(Some(ghc));
            let out = core.request_machine_state(state);
            assert_eq!(
                machine_writes(&out),
                vec![Some(requested_state(state))],
                "{ghc} {state:?}"
            );
        }
        let mut core = connected(Some(ghc));
        assert!(start(&mut core, 2_000).accepted, "{ghc}");
    }
}

/// On a group-head machine a request is held through a profile upload like
/// any other, and goes out after it.
#[test]
fn a_group_head_request_is_held_through_an_upload() {
    let mut core = connected(Some(3));
    let profile = to_wire(&profile());
    let _ = core
        .upload_profile(&profile, Duration::from_millis(1_200))
        .unwrap();
    assert!(core.profile_upload_in_progress());
    let out = core.request_machine_state(MachineState::Steam);
    assert!(
        out.events
            .iter()
            .any(|e| matches!(e, Event::MachineRequestHeld { .. })),
        "{out:?}"
    );
    assert!(core.request_held());
}

/// Stop, Idle and Sleep are never gated: the app may always stop a flow,
/// started at the group head or not.
#[test]
fn stop_and_sleep_are_never_gated() {
    for ghc in [None, Some(3)] {
        // A flow running (started at the group head): Idle is the session's
        // Stop.
        for running in [ESPRESSO, STEAM, HOT_WATER, FLUSH] {
            let mut core = connected(ghc);
            let _ = report(&mut core, running, 2_000);
            let out = core.request_machine_state(MachineState::Idle);
            assert_eq!(machine_writes(&out), vec![None], "{ghc:?} {running:?}");
        }
        // Sleep and wake from Idle / Sleep are plain writes.
        let mut core = connected(ghc);
        assert_eq!(
            machine_writes(&core.request_machine_state(MachineState::Sleep)),
            vec![Some(requested_state(MachineState::Sleep))]
        );
        let _ = report(&mut core, SLEEP, 3_000);
        assert_eq!(
            machine_writes(&core.request_machine_state(MachineState::Idle)),
            vec![Some(requested_state(MachineState::Idle))]
        );
    }
}

/// The request gate lets the user's and a start's flow requests through
/// under every policy, and holds back what the core starts by itself (the
/// post-steam purge) unless the machine is known to take the app's start: on
/// a group-head machine it would light a button nobody asked for, and an
/// unread word may be one (review-739, #811).
#[test]
fn the_request_gate_holds_back_only_the_cores_own_starts() {
    for initiator in [Initiator::User, Initiator::Start, Initiator::Core] {
        for state in FLOWS {
            for ghc in [Some(3), None] {
                let mut core = connected(ghc);
                let mut out = CoreOutput::default();
                let sent = core.request_state(state, initiator, &mut out);
                assert_eq!(
                    sent,
                    initiator != Initiator::Core,
                    "{ghc:?} {initiator:?} {state:?}"
                );
            }
            // Under AppStart every initiator's call writes.
            let mut core = connected(Some(0));
            let mut out = CoreOutput::default();
            assert!(core.request_state(state, initiator, &mut out), "{state:?}");
            assert_eq!(machine_writes(&out), vec![Some(requested_state(state))]);
        }
    }
}

/// The post-steam auto-purge (an app `HotWaterRinse`) runs only on a machine
/// known to take the app's start: a group-head machine, or one whose word
/// never landed (#811's), gets none.
#[test]
fn the_auto_purge_needs_a_known_app_start() {
    for (ghc, purges) in [(Some(0), true), (Some(3), false), (None, false)] {
        let mut core = connected(ghc);
        core.set_start_settings(false, false, true);
        let _ = report(&mut core, STEAM, 5_000);
        let _ = report(&mut core, IDLE, 10_000);
        let out = core.on_tick(11_500);
        assert_eq!(
            machine_writes(&out) == vec![Some(requested_state(MachineState::HotWaterRinse))],
            purges,
            "{ghc:?}: {out:?}"
        );
        assert!(machine_writes(&core.on_tick(30_000)).is_empty(), "{ghc:?}");
    }
}

/// A GhcInfo that lands after a purge was armed still stops it.
#[test]
fn a_purge_armed_before_a_group_head_only_read_never_fires() {
    let mut core = connected(Some(0));
    core.set_start_settings(false, false, true);
    let _ = report(&mut core, STEAM, 5_000);
    let _ = report(&mut core, IDLE, 10_000);
    core.set_ghc_info_for_test(Some(3));
    assert!(machine_writes(&core.on_tick(11_500)).is_empty());
}

// ── Didn't start ──────────────────────────────────────────────────────────

/// An app steam, hot water or flush the machine doesn't report within 5 s
/// ends in one `FlowNotEntered`; entered at 4.9 s, none.
#[test]
fn steam_water_flush_time_out_when_not_entered() {
    assert_eq!(FLOW_ENTRY_TIMEOUT, Duration::from_secs(5));
    for (state, packet) in TIMED_FLOWS {
        // Not entered.
        let mut core = connected(Some(0));
        let out = core.request_machine_state(state);
        assert_eq!(machine_writes(&out), vec![Some(requested_state(state))]);
        assert!(
            wakes(&out).contains(&6_000.0),
            "{state:?}: the wake hint asks for the deadline: {out:?}"
        );
        assert!(not_entered(&core.on_tick(5_999)).is_empty(), "{state:?}");
        assert_eq!(
            not_entered(&core.on_tick(6_000)),
            vec![(state, FLOW_NOT_ENTERED_MESSAGE.to_owned())],
            "{state:?}"
        );
        assert!(
            not_entered(&core.on_tick(7_000)).is_empty(),
            "{state:?}: once"
        );
        assert!(
            not_entered(&core.on_tick(60_000)).is_empty(),
            "{state:?}: once"
        );
        // No retry: nothing more is written.
        assert!(machine_writes(&core.on_tick(61_000)).is_empty());

        // Entered at 4.9 s.
        let mut core = connected(Some(0));
        let _ = core.request_machine_state(state);
        let _ = report(&mut core, packet, 5_900);
        for t in [6_000, 7_000, 60_000] {
            assert!(not_entered(&core.on_tick(t)).is_empty(), "{state:?} @ {t}");
        }
    }
    assert_eq!(
        FLOW_NOT_ENTERED_MESSAGE,
        "Didn’t start · press it on the machine"
    );
}

/// On a machine that may be waiting for its group-head press (a group-head
/// machine, or one whose word never landed) the wait is the walk to it
/// (60 s): one quiet `StartHint` at 5 s, worded by `de1_domain::start_hint`,
/// then a quiet `GroupHeadNotPressed` at 60 s, never `FlowNotEntered` (Espresso:
/// `shot_start`'s own test).
#[test]
fn a_tap_that_may_wait_for_the_press_hints_then_ends_quietly() {
    assert_eq!(GROUP_HEAD_PRESS_WAIT, Duration::from_secs(60));
    for ghc in [Some(3), None] {
        let policy = de1_domain::start_policy(ghc);
        for (state, packet) in TIMED_FLOWS {
            let mut core = connected(ghc);
            let out = core.request_machine_state(state);
            // Unread, the GhcInfo retry's earlier wake comes first.
            if ghc.is_some() {
                assert!(wakes(&out).contains(&6_000.0), "{state:?}: {out:?}");
            }
            assert!(hints(&core.on_tick(5_999)).is_empty());
            let hinted = core.on_tick(6_000);
            assert_eq!(
                hints(&hinted),
                vec![(state, de1_domain::start_hint(state, policy).unwrap())],
                "{ghc:?} {state:?}"
            );
            if ghc.is_some() {
                assert!(wakes(&hinted).contains(&61_000.0), "{hinted:?}");
            }
            assert!(not_entered(&hinted).is_empty());
            assert!(hints(&core.on_tick(7_000)).is_empty(), "once");
            assert!(
                not_pressed(&core.on_tick(60_999)).is_empty(),
                "{ghc:?} {state:?}"
            );
            let end = core.on_tick(61_000);
            assert_eq!(not_pressed(&end), vec![state], "{ghc:?} {state:?}");
            assert!(not_entered(&end).is_empty() && hints(&end).is_empty());
            assert!(machine_writes(&core.on_tick(90_000)).is_empty(), "no retry");
            // Pressed at 30 s: no end at all.
            let mut core = connected(ghc);
            let _ = core.request_machine_state(state);
            let _ = core.on_tick(6_000);
            let _ = report(&mut core, packet, 31_000);
            assert!(
                not_pressed(&core.on_tick(61_000)).is_empty(),
                "{ghc:?} {state:?}"
            );
            // Asleep at 20 s: the lit button went out, the wait ends silently.
            let mut core = connected(ghc);
            let _ = core.request_machine_state(state);
            let _ = report(&mut core, SLEEP, 20_000);
            let rest: Vec<_> = (21_000..=70_000)
                .step_by(1_000)
                .map(|t| core.on_tick(t))
                .collect();
            assert!(
                rest.iter()
                    .all(|o| not_pressed(o).is_empty() && hints(o).is_empty()),
                "{ghc:?} {state:?}"
            );
        }
    }
    // A known AppStart machine gets no hint: its "didn't start" at 5 s.
    let mut core = connected(Some(0));
    let _ = core.request_machine_state(MachineState::Steam);
    let out = core.on_tick(6_000);
    assert!(hints(&out).is_empty());
    assert_eq!(not_entered(&out).len(), 1);
}

/// review-739: the wait's mode is the policy at the request. A GhcInfo that
/// lands as `AppStart` mid-wait changes nothing: no "didn't start" at 5 s,
/// one hint, the quiet end at 60 s.
#[test]
fn a_read_landing_mid_wait_keeps_the_waits_mode() {
    let mut core = connected(None);
    let _ = core.request_machine_state(MachineState::Steam);
    let landed = read_ghc(&mut core, 0, 3_000);
    assert_eq!(policies(&landed), vec![StartPolicy::AppStart]);
    let five = core.on_tick(6_000);
    assert!(not_entered(&five).is_empty(), "{five:?}");
    assert_eq!(hints(&five).len(), 1, "{five:?}");
    let mut rest = vec![];
    for t in (7_000..=60_000).step_by(1_000) {
        rest.push(core.on_tick(t));
    }
    assert!(
        rest.iter()
            .all(|o| hints(o).is_empty() && not_entered(o).is_empty() && not_pressed(o).is_empty())
    );
    assert_eq!(
        not_pressed(&core.on_tick(61_000)),
        vec![MachineState::Steam]
    );
}

/// review-739: the hint goes out at most once, and none when the request
/// was cancelled, the link dropped or the core reset before 5 s.
#[test]
fn no_hint_after_a_cancel_a_link_drop_or_a_reset() {
    type Undo = fn(&mut CremaCore);
    let undos: [(&str, Undo); 3] = [
        ("cancel", |c| {
            let _ = c.request_machine_state(MachineState::Idle);
        }),
        ("link drop", |c| {
            let _ = c.de1_link_lost();
        }),
        ("reset", |c| {
            let _ = c.reset();
        }),
    ];
    for (name, undo) in undos {
        for ghc in [Some(3), None] {
            let mut core = connected(ghc);
            let _ = core.request_machine_state(MachineState::HotWater);
            let _ = core.on_tick(3_000);
            undo(&mut core);
            for t in (4_000..=70_000).step_by(1_000) {
                let out = core.on_tick(t);
                assert!(hints(&out).is_empty(), "{name} {ghc:?} @ {t}");
                assert!(not_pressed(&out).is_empty(), "{name} {ghc:?} @ {t}");
            }
        }
    }
}

/// Espresso keeps its own `StartEnd::NotEntered`: no `FlowNotEntered`.
#[test]
fn espresso_reports_through_the_start_not_flow_not_entered() {
    let mut core = connected(Some(0));
    let r = start(&mut core, 1_000);
    assert!(r.accepted);
    for t in (1_000..=30_000).step_by(500) {
        assert!(not_entered(&core.on_tick(t)).is_empty(), "@ {t}");
    }
}

/// Anything the user does next, a link drop or a reset settles the watch; a
/// different flow beginning does too.
#[test]
fn the_watch_is_settled_by_what_comes_next() {
    type Next = fn(&mut CremaCore);
    let nexts: [(&str, Next); 6] = [
        ("stop", |c| {
            let _ = c.request_machine_state(MachineState::Idle);
        }),
        ("sleep", |c| {
            let _ = c.request_machine_state(MachineState::Sleep);
        }),
        ("a start", |c| {
            let _ = start(c, 2_000);
        }),
        ("a link drop", |c| {
            let _ = c.de1_link_lost();
        }),
        ("a reset", |c| {
            let _ = c.reset();
        }),
        ("another flow at the group head", |c| {
            let _ = report(c, ESPRESSO, 2_000);
        }),
    ];
    for (state, _) in TIMED_FLOWS {
        for (name, next) in nexts {
            let mut core = connected(Some(0));
            let _ = core.request_machine_state(state);
            next(&mut core);
            for t in [6_000, 7_000, 60_000] {
                assert!(
                    not_entered(&core.on_tick(t)).is_empty(),
                    "{state:?} then {name} @ {t}"
                );
            }
        }
    }
}

/// A second request replaces the first: only the newer one is watched, from
/// its own write.
#[test]
fn a_newer_request_restarts_the_watch() {
    let mut core = connected(Some(0));
    let _ = core.request_machine_state(MachineState::Steam);
    let _ = report(&mut core, IDLE, 4_000);
    let _ = core.request_machine_state(MachineState::HotWater);
    assert!(
        not_entered(&core.on_tick(6_000)).is_empty(),
        "steam's deadline is gone"
    );
    assert_eq!(
        not_entered(&core.on_tick(9_000)),
        vec![(MachineState::HotWater, FLOW_NOT_ENTERED_MESSAGE.to_owned())]
    );
}

/// A request held through a profile upload is timed from its write, not the
/// tap; one dropped never goes out and is never timed.
#[test]
fn a_held_request_is_timed_from_its_write() {
    let mut core = connected(Some(0));
    let wire = to_wire(&profile());
    let upload = core
        .upload_profile(&wire, Duration::from_millis(1_000))
        .unwrap();
    let out = core.request_machine_state(MachineState::Steam);
    assert!(machine_writes(&out).is_empty(), "held");
    // The upload completes at 2 s; the request goes out past the guard.
    for c in &upload.commands {
        if let Command::WriteCharacteristic { target, data, .. } = c {
            let source = match target {
                crate::WriteTarget::De1ProfileHeader => Source::De1HeaderAck,
                crate::WriteTarget::De1ProfileFrame => Source::De1FrameAck,
                _ => continue,
            };
            let _ = core.on_notification(source, data, 2_000);
        }
    }
    let released = core.on_tick(2_500);
    assert_eq!(
        machine_writes(&released),
        vec![Some(requested_state(MachineState::Steam))]
    );
    assert!(
        not_entered(&core.on_tick(7_499)).is_empty(),
        "timed from 2.5 s"
    );
    assert_eq!(not_entered(&core.on_tick(7_500)).len(), 1);
}

/// Steam reported in any substate (heating up, say) is the entry.
#[test]
fn a_steam_report_in_any_substate_is_the_entry() {
    let mut core = connected(Some(0));
    let _ = core.request_machine_state(MachineState::Steam);
    let _ = report(&mut core, [5, 3], 3_000);
    assert!(not_entered(&core.on_tick(6_000)).is_empty());
}

// ── Group-head starts are unchanged ───────────────────────────────────────

/// On a GHC-required machine a shot started at the group head is followed
/// as before: recorded, its stop armed (as
/// `stop_targets_survive_a_reset_so_a_ghc_shot_still_arms`).
#[test]
fn group_head_start_is_unchanged() {
    for ghc in [None, Some(3)] {
        let mut core = connected(ghc);
        core.set_test_profile_yield(Some(36.0));
        core.set_max_shot_duration(Some(80.0));
        let out = report(&mut core, ESPRESSO, 2_000);
        assert!(
            out.events.iter().any(|e| matches!(e, Event::ShotStarted)),
            "{ghc:?}: {out:?}"
        );
        let armed = &core
            .auto_stop
            .as_ref()
            .expect("a group-head shot arms its stop")
            .stop;
        assert_eq!(armed.targets().max_time, Some(80.0), "{ghc:?}");
        // Nothing is refused, nothing written for the start, no timeout.
        assert!(
            !out.events.iter().any(|e| matches!(
                e,
                Event::MachineRequestRefused { .. } | Event::FlowNotEntered { .. }
            )),
            "{ghc:?}"
        );
        assert!(machine_writes(&out).is_empty(), "{ghc:?}");
        // Steam at the group head opens its session as before.
        let mut core = connected(ghc);
        let out = report(&mut core, STEAM, 2_000);
        assert!(
            out.events
                .iter()
                .any(|e| matches!(e, Event::SteamSessionStarted)),
            "{ghc:?}: {out:?}"
        );
        assert!(not_entered(&core.on_tick(30_000)).is_empty());
    }
}

// ── The GhcInfo read, asked again while unread ────────────────────────────

/// The `GhcInfo` read requests in `out`.
fn ghc_reads(out: &CoreOutput) -> usize {
    let read = CremaCore::new().read_mmr(MmrRegister::GhcInfo).commands;
    out.commands.iter().filter(|c| read.contains(c)).count()
}

/// A first read whose reply is dropped is asked again by the core, with the
/// gap doubling up to 30 s; the reply landing ends it, and the app can start.
#[test]
fn a_dropped_ghc_read_is_asked_again_until_it_lands() {
    use crate::{GHC_READ_FIRST_RETRY, GHC_READ_MAX_GAP};
    assert_eq!(GHC_READ_FIRST_RETRY, Duration::from_secs(3));
    assert_eq!(GHC_READ_MAX_GAP, Duration::from_secs(30));
    // The shells' read went out with the identity; its reply never lands.
    let mut core = connected(None);
    assert_eq!(core.start_policy(), StartPolicy::Unknown);
    // The link's first state was at 1 s: the first retry at 4 s.
    assert_eq!(ghc_reads(&core.on_tick(3_999)), 0);
    let first = core.on_tick(4_000);
    assert_eq!(ghc_reads(&first), 1, "{first:?}");
    assert!(
        wakes(&first).contains(&10_000.0),
        "the next try is hinted: {first:?}"
    );
    // Still unread: 6 s, 12 s, 24 s, then every 30 s.
    let mut sent = Vec::new();
    for t in (4_001..=140_000).step_by(1_000) {
        let out = core.on_tick(t);
        if ghc_reads(&out) > 0 {
            sent.push(t);
        }
    }
    assert_eq!(sent, vec![10_001, 22_001, 46_001, 76_001, 106_001, 136_001]);
    // Meanwhile a start goes out, as before the read on any app (#811).
    assert!(start(&mut core, 140_500).accepted);
    core.cancel_start(&mut CoreOutput::default());
    // A retry's reply lands: AppStart, no more reads, the start goes.
    let landed = read_ghc(&mut core, 0, 141_000);
    assert_eq!(policies(&landed), vec![StartPolicy::AppStart]);
    for t in (142_000..=300_000).step_by(1_000) {
        assert_eq!(ghc_reads(&core.on_tick(t)), 0, "@ {t}");
    }
    assert!(start(&mut core, 300_500).accepted);
}

/// A word read before the link's first state is never asked again; a link
/// drop stops the reads, and the next link starts them over.
#[test]
fn the_reads_follow_the_link() {
    let mut core = connected(Some(0));
    for t in (1_000..=60_000).step_by(1_000) {
        assert_eq!(ghc_reads(&core.on_tick(t)), 0, "read already: @ {t}");
    }
    let mut core = connected(None);
    let _ = core.de1_link_lost();
    for t in (1_000..=60_000).step_by(1_000) {
        assert_eq!(ghc_reads(&core.on_tick(t)), 0, "link down: @ {t}");
    }
    // The next link's first state arms it again.
    let _ = report(&mut core, IDLE, 61_000);
    assert_eq!(ghc_reads(&core.on_tick(64_000)), 1);
    // A reset (the shells' disconnect) forgets it until the next link.
    let _ = core.reset();
    assert_eq!(ghc_reads(&core.on_tick(120_000)), 0);
}

/// A read-only mirror never asks.
#[test]
fn a_mirror_never_asks_for_the_ghc_word() {
    let mut core = CremaCore::new_with_model(1);
    core.set_read_only(true);
    let _ = report(&mut core, IDLE, 1_000);
    for t in (1_000..=60_000).step_by(1_000) {
        assert!(core.on_tick(t).commands.is_empty(), "@ {t}");
    }
}
