//! The profile sync and a wake on its way (#768): no upload starts while a
//! wake Crema sent is still going.

use std::time::Duration;

use de1_domain::idle_sleep::IdleSleepInput;
use de1_domain::{BrewDefaults, ConnectSweepSettings, CremaProfile, CupChanges, blank_profile};
use de1_protocol::{MachineState, requested_state};

use crate::power::POWER_EFFECT_WAIT;
use crate::shot_start::START_UPLOAD_TIMEOUT;
use crate::{Command, CoreOutput, CremaCore, Event, Source, WriteTarget};

const SLEEP: [u8; 2] = [0, 0];
const IDLE: [u8; 2] = [2, 0];

#[allow(clippy::cast_possible_truncation)]
const EFFECT_WAIT_MS: u64 = POWER_EFFECT_WAIT.as_millis() as u64;

fn ms(at: u64) -> Duration {
    Duration::from_millis(at)
}

fn profile(id: &str, temp_c: f32) -> CremaProfile {
    let mut p = blank_profile(&BrewDefaults {
        brew_temp_c: temp_c,
        ..BrewDefaults::default()
    });
    p.id = id.to_owned();
    p
}

fn report(core: &mut CremaCore, state: [u8; 2], at: u64) -> CoreOutput {
    core.on_notification(Source::De1State, &state, at)
}

fn pick(core: &mut CremaCore, p: &CremaProfile, at: u64) -> CoreOutput {
    core.set_desired_profile(Some(p), &CupChanges::default(), ms(at))
}

fn sweep(core: &mut CremaCore, at: u64) -> CoreOutput {
    core.connect_sweep(&ConnectSweepSettings::default(), at)
}

/// How many profile uploads `out` starts.
fn uploads(out: &CoreOutput) -> usize {
    out.commands
        .iter()
        .filter(|c| {
            matches!(
                c,
                Command::WriteCharacteristic {
                    target: WriteTarget::De1ProfileHeader,
                    ..
                }
            )
        })
        .count()
}

fn wakes(out: &CoreOutput) -> usize {
    let idle = requested_state(MachineState::Idle);
    out.state_requests().iter().filter(|b| **b == idle).count()
}

/// The last tick `out` asks for, ms.
fn wake_at(out: &CoreOutput) -> Option<u64> {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    out.events.iter().rev().find_map(|e| match e {
        Event::WakeAt { at_ms } => Some(*at_ms as u64),
        _ => None,
    })
}

/// Ack every profile write in `writes`: the fingerprint the DE1 then holds.
fn land(core: &mut CremaCore, writes: &CoreOutput, at: u64) -> (Option<String>, CoreOutput) {
    let mut all = CoreOutput::default();
    for c in &writes.commands {
        if let Command::WriteCharacteristic { target, data } = c {
            let source = match target {
                WriteTarget::De1ProfileHeader => Source::De1HeaderAck,
                WriteTarget::De1ProfileFrame => Source::De1FrameAck,
                _ => continue,
            };
            let out = core.on_notification(source, data, at);
            all.events.extend(out.events);
            all.commands.extend(out.commands);
        }
    }
    let held = all.events.iter().find_map(|e| match e {
        Event::ProfileSyncHolds { fingerprint } => Some(fingerprint.clone()),
        _ => None,
    });
    (held, all)
}

fn fingerprint(p: &CremaProfile) -> Option<String> {
    de1_domain::effective_profile_fingerprint(p, &CupChanges::default()).ok()
}

/// A ready link to a sleeping DE1, its state seen, no connect sweep yet.
fn linked_asleep() -> CremaCore {
    let mut core = CremaCore::new_app_start(1);
    core.set_stop_on_weight(false);
    core.set_start_settings(false, false, false);
    core.idle_sleep(IdleSleepInput::Link { ready: true }, 1_000);
    let _ = report(&mut core, SLEEP, 1_000);
    core
}

/// A settled link to a sleeping DE1 that holds profile "first", at 5 s.
fn holding_asleep() -> CremaCore {
    let mut core = linked_asleep();
    let _ = pick(&mut core, &profile("first", 90.0), 1_000);
    let _ = core.on_tick(1_600);
    let sent = sweep(&mut core, 2_000);
    assert_eq!(uploads(&sent), 1);
    let (held, _) = land(&mut core, &sent, 2_200);
    assert_eq!(held, fingerprint(&profile("first", 90.0)));
    let _ = core.on_tick(5_000);
    core
}

/// A pick just after Wake waits for the DE1 to report awake.
#[test]
fn a_pick_just_after_wake_waits_for_the_de1_to_be_awake() {
    let mut core = holding_asleep();
    assert_eq!(wakes(&core.request_wake().out), 1);
    let second = profile("second", 92.0);
    assert_eq!(uploads(&pick(&mut core, &second, 5_200)), 0);
    for at in [5_700, 6_000, 7_000] {
        assert_eq!(uploads(&core.on_tick(at)), 0, "still waking at {at}");
    }
    let awake = report(&mut core, IDLE, 7_500);
    assert_eq!(uploads(&awake), 1, "on the report, with no tick");
    assert_eq!(land(&mut core, &awake, 7_700).0, fingerprint(&second));
}

/// The web's order on connect: the wake first, then the settings.
#[test]
fn a_wake_before_the_connect_settings_holds_their_profile() {
    let mut core = linked_asleep();
    let first = profile("first", 90.0);
    let _ = pick(&mut core, &first, 1_000);
    let _ = core.on_tick(1_600);
    assert_eq!(wakes(&core.request_wake().out), 1);
    let settings = sweep(&mut core, 1_800);
    assert!(!settings.commands.is_empty(), "the settings go out");
    assert_eq!(uploads(&settings), 0);
    assert_eq!(wake_at(&settings), Some(1_600 + EFFECT_WAIT_MS));
    let awake = report(&mut core, IDLE, 3_000);
    assert_eq!(uploads(&awake), 1);
    assert_eq!(land(&mut core, &awake, 3_200).0, fingerprint(&first));
}

/// A wake that never lands: the profile goes out once the wake's own wait is
/// over, at a tick the core asked for, and no tick before it asks for one
/// already past.
#[test]
fn a_wake_that_never_lands_holds_the_profile_only_for_its_own_wait() {
    let mut core = holding_asleep();
    assert_eq!(wakes(&core.request_wake().out), 1);
    let second = profile("second", 92.0);
    let over = 5_000 + EFFECT_WAIT_MS;
    assert_eq!(wake_at(&pick(&mut core, &second, 5_200)), Some(over));
    for at in [5_700, 9_000, over - 1] {
        let out = core.on_tick(at);
        assert_eq!(uploads(&out), 0, "at {at}");
        assert_eq!(wake_at(&out), Some(over), "at {at}");
    }
    let sent = core.on_tick(over);
    assert_eq!(uploads(&sent), 1, "still asleep, as with no wake");
    assert_eq!(land(&mut core, &sent, over + 200).0, fingerprint(&second));
}

/// A link that drops ends the hold with the wake: the next link's settings
/// carry the profile at once when no wake is sent on it.
#[test]
fn a_drop_ends_the_hold() {
    let mut core = holding_asleep();
    let id = core.request_wake().intent.expect("it stands");
    let _ = pick(&mut core, &profile("second", 92.0), 5_200);
    let _ = core.on_tick(5_700);
    core.cancel_power(id);
    let _ = core.de1_link_lost();
    let _ = report(&mut core, SLEEP, 6_500);
    assert_eq!(uploads(&sweep(&mut core, 6_600)), 1);
}

/// Two picks while the DE1 wakes: only the last goes out, once.
#[test]
fn two_picks_while_waking_send_only_the_last() {
    let mut core = holding_asleep();
    let _ = core.request_wake();
    let third = profile("third", 94.0);
    assert_eq!(
        uploads(&pick(&mut core, &profile("second", 92.0), 5_200)),
        0
    );
    assert_eq!(uploads(&core.on_tick(5_800)), 0);
    assert_eq!(uploads(&pick(&mut core, &third, 6_000)), 0);
    assert_eq!(uploads(&core.on_tick(6_600)), 0);
    let awake = report(&mut core, IDLE, 7_000);
    assert_eq!(uploads(&awake), 1);
    let (held, after) = land(&mut core, &awake, 7_200);
    assert_eq!(held, fingerprint(&third));
    assert_eq!(uploads(&after) + uploads(&core.on_tick(8_000)), 0);
}

/// A pick back to what the DE1 holds leaves nothing to send, or to wait for.
#[test]
fn a_pick_undone_while_waking_sends_nothing() {
    let mut core = holding_asleep();
    let _ = core.request_wake();
    let _ = pick(&mut core, &profile("second", 92.0), 5_200);
    let _ = pick(&mut core, &profile("first", 90.0), 5_400);
    assert_eq!(uploads(&core.on_tick(6_000)), 0);
    assert_eq!(uploads(&report(&mut core, IDLE, 7_000)), 0);
}

/// A shot asked for while the DE1 wakes runs the profile picked: Espresso
/// only after that profile landed.
#[test]
fn a_shot_asked_for_while_waking_runs_the_picked_profile() {
    let mut core = holding_asleep();
    let _ = core.request_wake();
    let second = profile("second", 92.0);
    let _ = pick(&mut core, &second, 5_200);
    let start = core.start_shot(&second, &CupChanges::default(), ms(5_300));
    assert!(start.accepted);
    assert_eq!(uploads(&start.output), 0);
    assert!(start.output.state_requests().is_empty());
    let awake = report(&mut core, IDLE, 7_000);
    assert_eq!(uploads(&awake), 1);
    assert!(awake.state_requests().is_empty(), "not on the old profile");
    let (held, _) = land(&mut core, &awake, 7_200);
    assert_eq!(held, fingerprint(&second));
    assert_eq!(
        core.on_tick(7_700).state_requests(),
        vec![requested_state(MachineState::Espresso)]
    );
}

/// The same shot with a wake that never lands: the profile still goes out in
/// time for the start's own limit.
#[test]
fn a_shot_after_a_lost_wake_still_gets_its_profile() {
    assert!(POWER_EFFECT_WAIT < START_UPLOAD_TIMEOUT);
    let mut core = holding_asleep();
    let _ = core.request_wake();
    let second = profile("second", 92.0);
    let start = core.start_shot(&second, &CupChanges::default(), ms(5_100));
    assert!(start.accepted);
    let over = 5_000 + EFFECT_WAIT_MS;
    assert_eq!(wake_at(&start.output), Some(over));
    let sent = core.on_tick(over);
    assert_eq!(uploads(&sent), 1);
    assert_eq!(land(&mut core, &sent, over + 300).0, fingerprint(&second));
    assert!(core.shot_starting());
}

/// With nothing to upload, a wake (the widget's and MQTT's, attended or not)
/// is the one write, and asks for no tick for the profile.
#[test]
fn a_wake_with_the_profile_held_is_only_a_wake() {
    for unattended in [false, true] {
        let mut core = holding_asleep();
        let (_, out) = core.headless_wake(ms(5_000), unattended);
        assert_eq!(wakes(&out), 1);
        assert_eq!(out.commands.len(), 1);
        assert_eq!(wake_at(&out), None);
        for at in [6_000, 7_000] {
            let out = core.on_tick(at);
            assert_eq!((uploads(&out), wakes(&out)), (0, 0));
        }
        let awake = report(&mut core, IDLE, 7_500);
        assert_eq!((uploads(&awake), wakes(&awake)), (0, 0));
    }
}

/// A pick while the DE1 sleeps, with no wake sent, goes out as before; a wake
/// asked for then still waits for that upload.
#[test]
fn a_pick_during_sleep_still_uploads_and_the_wake_waits_for_it() {
    let mut core = holding_asleep();
    let _ = pick(&mut core, &profile("second", 92.0), 5_200);
    let sent = core.on_tick(5_700);
    assert_eq!(uploads(&sent), 1);
    assert_eq!(wakes(&core.request_wake().out), 0, "behind the upload");
    let _ = land(&mut core, &sent, 6_000);
    assert_eq!(wakes(&core.on_tick(6_500)), 1);
}

/// Android accounts a wake where its write reaches the machine: the hold
/// starts there, and outlives the intent its asker withdraws after (MQTT).
#[test]
fn a_wake_admitted_at_transport_entry_holds_the_profile_too() {
    let mut core = holding_asleep();
    core.set_power_transport_admission(true);
    let asked = core.request_wake();
    let token = asked
        .out
        .events
        .iter()
        .find_map(|e| match e {
            Event::PowerAdmission { token } => Some(token.clone()),
            _ => None,
        })
        .expect("prepared");
    assert!(core.accept_power(&token, ms(5_050)));
    core.cancel_power(asked.intent.expect("it stands"));
    let _ = pick(&mut core, &profile("second", 92.0), 5_200);
    let out = core.on_tick(5_700);
    assert_eq!(uploads(&out), 0);
    assert_eq!(wake_at(&out), Some(5_050 + EFFECT_WAIT_MS));
    assert_eq!(uploads(&report(&mut core, IDLE, 7_000)), 1);
}

/// Only a wake holds the profile: a Sleep sent to a DE1 already asleep, which
/// has nothing to report for it, does not.
#[test]
fn a_sleep_on_its_way_holds_nothing() {
    let mut core = holding_asleep();
    let out = core.request_machine_state(MachineState::Sleep);
    assert_eq!(out.state_requests().len(), 1);
    let _ = pick(&mut core, &profile("second", 92.0), 5_200);
    assert_eq!(uploads(&core.on_tick(5_700)), 1);
}
