//! The first-step guard on the wire and in a shot (X102): which machine gets
//! it, when a late firmware reply changes that, and whose frame numbers are
//! compared with whose.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]

use std::time::Duration;

use de1_domain::{ConnectSweepSettings, CremaProfile, CupChanges, Profile, from_wire};
use de1_protocol::{MachineState, MmrRegister, requested_state};

use crate::*;

const DE1: u32 = 3;
const BENGLE: u32 = 128;
const LONDONIUM: &str = "Londonium";

/// The 16 profiles as they were stored, and sent, before the change.
fn doubled() -> Vec<Profile> {
    serde_json::from_str(include_str!(
        "../../de1-domain/tests/fixtures/doubled-first-step-profiles.json"
    ))
    .unwrap()
}

fn builtin(id: &str) -> CremaProfile {
    let found = de1_domain::builtin_profiles().iter().find(|p| p.id == id);
    from_wire(found.unwrap())
}

fn titled(title: &str) -> CremaProfile {
    let found = de1_domain::builtin_profiles()
        .iter()
        .find(|p| p.title == title);
    from_wire(found.unwrap())
}

fn read(core: &mut CremaCore, register: MmrRegister, value: u32, at: u64) -> CoreOutput {
    core.on_notification(Source::De1MmrRead, &mmr_reply(register, value), at)
}

fn build(core: &mut CremaCore, value: u32, at: u64) -> CoreOutput {
    read(core, MmrRegister::FirmwareVersion, value, at)
}

fn state(core: &mut CremaCore, state: u8, substate: u8, at: u64) -> CoreOutput {
    core.on_notification(Source::De1State, &[state, substate], at)
}

/// The header, frame, extension and tail packets `out` writes, in order.
fn program(out: &CoreOutput) -> Vec<Vec<u8>> {
    out.commands
        .iter()
        .filter_map(|c| match c {
            Command::WriteCharacteristic {
                target: WriteTarget::De1ProfileHeader | WriteTarget::De1ProfileFrame,
                data,
                ..
            } => Some(data.clone()),
            _ => None,
        })
        .collect()
}

/// The step count in `out`'s header write; `None` when it uploads nothing.
fn steps(out: &CoreOutput) -> Option<u8> {
    program(out).first().map(|header| header[1])
}

/// Ack every profile write of `writes`, the tail last.
fn land(core: &mut CremaCore, writes: &CoreOutput, at: u64) -> CoreOutput {
    let mut all = CoreOutput::default();
    for (i, packet) in program(writes).iter().enumerate() {
        let source = if i == 0 {
            Source::De1HeaderAck
        } else {
            Source::De1FrameAck
        };
        let out = core.on_notification(source, packet, at);
        all.events.extend(out.events);
        all.commands.extend(out.commands);
    }
    all
}

fn holds(out: &CoreOutput) -> bool {
    out.events
        .iter()
        .any(|e| matches!(e, Event::ProfileSyncHolds { .. }))
}

/// A `model` in Idle, its build read when `fw` is given, `profile` desired
/// and its connect upload on the way.
fn connect(model: u32, fw: Option<u32>, profile: &CremaProfile) -> (CremaCore, CoreOutput) {
    let mut core = CremaCore::new_app_start(model);
    core.set_auto_tare(false);
    let _ = state(&mut core, 2, 0, 0);
    if let Some(fw) = fw {
        let _ = build(&mut core, fw, 1);
    }
    let _ = core.set_desired_profile_settled(
        Some(profile),
        &CupChanges::default(),
        Duration::from_millis(2),
    );
    let sweep = core.connect_sweep(&ConnectSweepSettings::default(), 3);
    (core, sweep)
}

/// A DE1 on `fw` holding `profile`.
fn holding(fw: Option<u32>, profile: &CremaProfile) -> CremaCore {
    let (mut core, sweep) = connect(DE1, fw, profile);
    let landed = land(&mut core, &sweep, 10);
    assert!(holds(&landed));
    core
}

/// A sample at 9 bar and 2 ml/s on the machine's `frame`.
fn flow(core: &mut CremaCore, frame: u8, at: u64) -> CoreOutput {
    let mut s = [
        0x12, 0x34, 0x90, 0x00, 0x20, 0x00, 0x58, 0x00, 0x5C, 0x80, 0x00, 0x5A, 0x00, 0x5D, 0x00,
        0x90, 0x00, 0x00, 0x96,
    ];
    s[0..2].copy_from_slice(&((at / 8) as u16).to_be_bytes());
    s[17] = frame;
    core.on_notification(Source::De1ShotSample, &s, at)
}

/// The steps `out` says the shot moved to.
fn moved_to(out: &CoreOutput) -> Vec<u8> {
    out.events
        .iter()
        .filter_map(|e| match e {
            Event::ShotFrameChanged { frame } => Some(*frame),
            _ => None,
        })
        .collect()
}

fn started(out: &CoreOutput) -> bool {
    out.events.contains(&Event::ShotStarted)
}

// ── What goes out ───────────────────────────────────────────────────────────

/// On older, withdrawn and unknown firmware the DE1 gets, byte for byte, what
/// Crema sent before: the old bodies go out as they are.
#[test]
fn old_firmware_gets_todays_bytes_for_all_sixteen() {
    let all = doubled();
    assert_eq!(all.len(), 16);
    for old in all {
        for fw in [
            None,
            Some(0),
            Some(1293),
            Some(1333),
            Some(1336),
            Some(1363),
        ] {
            let (_, today) = connect(DE1, fw, &from_wire(&old));
            let (_, now) = connect(DE1, fw, &builtin(&old.id));
            assert!(!program(&today).is_empty());
            assert_eq!(program(&now), program(&today), "{} on {fw:?}", old.title);
        }
    }
}

#[test]
fn fixed_firmware_and_a_bengle_get_the_profile_as_it_is() {
    for old in doubled() {
        let own = builtin(&old.id).segments.len() as u8;
        for (model, fw) in [
            (DE1, Some(1337)),
            (DE1, Some(1358)),
            (DE1, Some(1400)),
            (BENGLE, None),
            (BENGLE, Some(1333)),
        ] {
            let (_, out) = connect(model, fw, &builtin(&old.id));
            assert_eq!(steps(&out), Some(own), "{} on {model} {fw:?}", old.title);
        }
    }
}

/// No firmware changes what any other profile sends.
#[test]
fn the_other_profiles_are_the_same_on_any_firmware() {
    let sixteen: Vec<_> = doubled().into_iter().map(|p| p.id).collect();
    for p in de1_domain::builtin_profiles() {
        if sixteen.contains(&p.id) {
            continue;
        }
        let (_, old) = connect(DE1, Some(1333), &from_wire(p));
        let (_, new) = connect(DE1, Some(1358), &from_wire(p));
        assert_eq!(program(&old), program(&new), "{}", p.title);
    }
}

/// An upload parked for the machine model takes the build and the model as
/// they are when it goes out.
#[test]
fn a_parked_upload_is_guarded_by_what_is_known_when_it_leaves() {
    for (model, fw, own) in [
        (DE1, Some(1333), 7),
        (DE1, None, 7),
        (DE1, Some(1358), 6),
        (BENGLE, None, 6),
    ] {
        let mut core = CremaCore::new();
        let _ = state(&mut core, 2, 0, 0);
        let _ = core.set_desired_profile_settled(
            Some(&titled(LONDONIUM)),
            &CupChanges::default(),
            Duration::ZERO,
        );
        let parked = core.connect_sweep(&ConnectSweepSettings::default(), 1);
        assert_eq!(steps(&parked), None);
        if let Some(fw) = fw {
            let _ = build(&mut core, fw, 2);
        }
        let sent = read(&mut core, MmrRegister::MachineModel, model, 3);
        assert_eq!(steps(&sent), Some(own), "{model} {fw:?}");
        let landed = land(&mut core, &sent, 4);
        assert!(holds(&landed));
        assert_eq!(steps(&landed), None);
    }
}

/// The dial is the profile's own pre-infusion; the guard's 2 s are on top.
#[test]
fn the_preinfusion_dial_leaves_the_guard_alone() {
    let p = titled(LONDONIUM);
    let qc = CupChanges {
        preinf: Some(10.0),
        ..CupChanges::default()
    };
    let core = holding(Some(1333), &p);
    let wire = de1_domain::to_wire(&de1_domain::effective_crema_profile(&p, &qc));
    let guarded = de1_domain::with_first_step_guard(&wire).unwrap();
    let times: Vec<_> = guarded.steps.iter().map(|s| s.duration_seconds).collect();
    assert_eq!(times[..2], [2.0, 10.0]);
    let sent = core.crema_profile_writes(&p, &qc).unwrap();
    let expected: Vec<_> = guarded.assemble().unwrap().frame_packets();
    assert_eq!(sent.frames.len(), expected.len());
    assert_eq!(
        sent.frames[..2],
        [expected[0].to_vec(), expected[1].to_vec()]
    );
}

// ── A build read late ───────────────────────────────────────────────────────

#[test]
fn a_build_read_after_the_upload_sends_the_profile_again_once() {
    let mut core = holding(None, &titled(LONDONIUM));
    let again = build(&mut core, 1358, 5_000);
    assert_eq!(steps(&again), Some(6));
    assert!(!core.profile_sync_status().holds_desired());
    assert!(!holds(&again));
    let landed = land(&mut core, &again, 5_100);
    assert!(holds(&landed));
    assert!(core.profile_sync_status().holds_desired());
    for at in [6_000, 7_000] {
        assert_eq!(steps(&build(&mut core, 1358, at)), None, "read again");
        assert_eq!(steps(&core.on_tick(at + 500)), None);
    }
}

#[test]
fn a_build_that_changes_nothing_sends_nothing() {
    for fw in [0, 1333, 1363] {
        let mut core = holding(None, &titled(LONDONIUM));
        assert_eq!(steps(&build(&mut core, fw, 5_000)), None, "{fw}");
        assert!(core.profile_sync_status().holds_desired());
    }
    // A profile that takes no guard.
    let mut core = holding(None, &titled("Default"));
    assert_eq!(steps(&build(&mut core, 1358, 5_000)), None);
    assert!(core.profile_sync_status().holds_desired());
}

/// The build lands mid-upload: that upload's end is no "holds", and the right
/// one follows.
#[test]
fn a_build_read_before_the_tail_ack_doesnt_count_the_old_upload() {
    let (mut core, first) = connect(DE1, None, &titled(LONDONIUM));
    assert_eq!(steps(&first), Some(7));
    assert_eq!(steps(&build(&mut core, 1358, 5)), None, "one at a time");
    let second = land(&mut core, &first, 10);
    assert!(!holds(&second));
    assert_eq!(steps(&second), Some(6));
    assert!(holds(&land(&mut core, &second, 20)));
}

/// A start waiting for its profile doesn't go on the upload the build made
/// obsolete.
#[test]
fn a_waiting_start_waits_for_the_right_upload() {
    let p = titled(LONDONIUM);
    let (mut core, first) = connect(DE1, None, &p);
    let start = core.start_shot(&p, &CupChanges::default(), Duration::from_millis(5));
    assert!(start.accepted && core.start_awaits_sync());
    let _ = build(&mut core, 1358, 6);
    let second = land(&mut core, &first, 10);
    assert!(second.state_requests().is_empty());
    assert!(core.start_awaits_sync(), "still waiting");
    let _ = land(&mut core, &second, 20);
    assert!(core.shot_starting() && !core.start_awaits_sync());
}

/// The build arrives while the start's Espresso waits out the 500 ms after
/// its upload: the start goes on, once, with the program the DE1 holds, the
/// shot's steps and weights go by that program, and the right form follows it.
#[test]
fn a_build_read_while_the_request_is_held_uploads_after_the_shot() {
    let mut p = titled(LONDONIUM);
    p.segments[0].exit = None;
    p.segments[0].weight = Some(4.0);
    p.yield_out = 0.0;
    let (mut core, first) = connect(DE1, None, &p);
    core.connect_scale("BOOKOO_SC", &[]);
    assert_eq!(steps(&first), Some(7));
    let start = core.start_shot(&p, &CupChanges::default(), Duration::from_millis(5));
    assert!(start.accepted);
    let landed = land(&mut core, &first, 10);
    assert!(landed.state_requests().is_empty() && core.request_held());

    let read = build(&mut core, 1358, 100);
    assert_eq!(steps(&read), None);
    assert!(read.state_requests().is_empty() && core.request_held());
    let mut sent = Vec::new();
    for at in [300, 600, 700, 900] {
        let out = core.on_tick(at);
        assert_eq!(steps(&out), None);
        sent.extend(out.state_requests());
    }
    assert_eq!(sent, [requested_state(MachineState::Espresso)]);

    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 950);
    let _ = state(&mut core, 4, 4, 1_000);
    assert_eq!(moved_to(&flow(&mut core, 0, 1_020)), [0]);
    assert_eq!(skips_on(&mut core, 0, 1_100), 0, "the guard");
    assert!(skips_on(&mut core, 1, 2_600) >= 1, "the first step");
    assert_eq!(moved_to(&flow(&mut core, 2, 4_100)), [1]);
    assert_eq!(steps(&state(&mut core, 2, 0, 9_000)), Some(6));
}

/// The same with the build read once the DE1 already held it: the start
/// waits for the new upload.
#[test]
fn a_start_after_a_late_build_waits_for_the_new_upload() {
    let p = titled(LONDONIUM);
    let mut core = holding(None, &p);
    let again = build(&mut core, 1358, 5_000);
    let start = core.start_shot(&p, &CupChanges::default(), Duration::from_millis(5_010));
    assert!(start.accepted && core.start_awaits_sync());
    let _ = land(&mut core, &again, 5_100);
    assert!(core.shot_starting() && !core.start_awaits_sync());
}

/// A build read while a shot runs waits for its end, and the shot keeps its
/// numbers and its profile.
#[test]
fn a_build_read_mid_shot_uploads_after_it() {
    let mut core = holding(None, &titled(LONDONIUM));
    let _ = state(&mut core, 4, 4, 1_000);
    let _ = flow(&mut core, 0, 1_100);
    assert_eq!(steps(&build(&mut core, 1358, 1_200)), None);
    assert_eq!(moved_to(&flow(&mut core, 2, 1_300)), [1]);
    assert!(core.shot_as_run.is_some());
    assert_eq!(steps(&state(&mut core, 2, 0, 9_000)), Some(6));
}

/// The build belongs to its link: another DE1 may answer next.
#[test]
fn a_build_from_before_a_drop_doesnt_count() {
    let mut core = holding(Some(1358), &titled(LONDONIUM));
    let _ = core.de1_link_lost();
    let _ = state(&mut core, 2, 0, 5_000);
    let back = core.connect_sweep(&ConnectSweepSettings::default(), 5_100);
    assert_eq!(steps(&back), Some(7));
    let landed = land(&mut core, &back, 5_200);
    assert!(holds(&landed));
    assert_eq!(steps(&build(&mut core, 1358, 5_300)), Some(6));
}

/// A Bengle needs no build, so a reconnect uploads once.
#[test]
fn a_bengle_uploads_once_per_link() {
    let (mut core, first) = connect(BENGLE, None, &titled(LONDONIUM));
    let _ = land(&mut core, &first, 10);
    let _ = core.de1_link_lost();
    let _ = state(&mut core, 2, 0, 5_000);
    let back = core.connect_sweep(&ConnectSweepSettings::default(), 5_100);
    assert_eq!(steps(&back), Some(6));
    let landed = land(&mut core, &back, 5_200);
    assert!(holds(&landed));
    assert_eq!(steps(&landed), None);
}

// ── A shot's steps ──────────────────────────────────────────────────────────

#[test]
fn the_guard_and_the_first_step_read_as_one_step() {
    let mut core = holding(Some(1333), &titled(LONDONIUM));
    assert!(started(&state(&mut core, 4, 4, 1_000)));
    let seen: Vec<_> = [0, 0, 1, 1, 2, 3]
        .into_iter()
        .zip((1_100..).step_by(250))
        .flat_map(|(frame, at)| moved_to(&flow(&mut core, frame, at)))
        .collect();
    assert_eq!(seen, [0, 1, 2]);

    let mut core = holding(Some(1358), &titled(LONDONIUM));
    let _ = state(&mut core, 4, 4, 1_000);
    let seen: Vec<_> = [0, 1, 2]
        .into_iter()
        .zip((1_100..).step_by(250))
        .flat_map(|(frame, at)| moved_to(&flow(&mut core, frame, at)))
        .collect();
    assert_eq!(seen, [0, 1, 2]);
}

/// The guard's 2 s are in the first step's time and not in its limit, live
/// and in the stored shot (step endings).
#[test]
fn the_guards_seconds_are_not_the_first_steps_own() {
    let mut p = titled("80's Espresso");
    p.segments[0].exit = None; // 6 s
    let first = |fw, frames: [u8; 3], ends: u64| {
        let mut core = holding(Some(fw), &p);
        let _ = state(&mut core, 4, 5, 1_000);
        for at in (1_100..=1_100 + ends + 1_000).step_by(100) {
            let ran = at - 1_100;
            let frame = frames[usize::from(ran >= 2_000) + usize::from(ran >= ends)];
            let _ = flow(&mut core, frame, at);
        }
        let live = core
            .running_shot_steps(&de1_domain::step_endings::StepUnits::default())
            .swap_remove(0);
        let _ = state(&mut core, 2, 0, 1_200 + ends + 1_000);
        for at in (0..15).map(|s| 10_500 + s * 1_000) {
            let _ = core.on_tick(at);
        }
        let stored = core
            .take_stored_shot(ShotCaptureContext::default())
            .expect("a shot");
        let kept = de1_domain::step_endings::stored_shot_steps(
            &stored,
            &de1_domain::step_endings::StepUnits::default(),
        );
        assert_eq!(kept[0], live);
        (stored.first_step_guard, live.time, live.long)
    };
    let up = || Some("Time was up".to_owned());
    assert_eq!(first(1333, [0, 1, 2], 8_000), (true, "8 s".into(), up()));
    assert_eq!(first(1333, [0, 1, 2], 6_000), (true, "6 s".into(), None));
    assert_eq!(first(1358, [0, 0, 1], 6_000), (false, "6 s".into(), up()));
}

/// The machine going from its frame 1 to 0 is a new shot, though both are the
/// profile's first step: after an outage, and with the states lost.
#[test]
fn the_machines_frame_1_to_0_is_a_new_shot() {
    let mut core = holding(Some(1333), &titled(LONDONIUM));
    let _ = state(&mut core, 4, 5, 1_000);
    let _ = flow(&mut core, 1, 1_100);
    let _ = core.de1_link_lost();
    let _ = state(&mut core, 4, 5, 9_000);
    let out = flow(&mut core, 0, 9_100);
    assert!(started(&out));
    assert!(out.commands.contains(&Command::CancelStop));
    assert_eq!(moved_to(&flow(&mut core, 2, 9_300)), [1], "guarded still");

    let mut core = holding(Some(1333), &titled(LONDONIUM));
    let _ = state(&mut core, 4, 5, 1_000);
    let _ = flow(&mut core, 1, 1_100);
    assert!(started(&flow(&mut core, 0, 1_300)));
}

/// The DE1 reports the last shot's frame until flow begins.
#[test]
fn the_last_shots_frame_in_heating_is_no_new_shot() {
    let mut core = holding(Some(1333), &titled(LONDONIUM));
    let _ = state(&mut core, 4, 2, 1_000);
    let mut heating = [0u8; 19];
    heating[17] = 3;
    let _ = core.on_notification(Source::De1ShotSample, &heating, 1_100);
    let _ = state(&mut core, 4, 4, 3_000);
    let out = flow(&mut core, 0, 3_100);
    assert!(!started(&out));
    assert_eq!(moved_to(&out), [0]);
}

/// The DE1 keeps its program over a drop and a disconnect, and so does what
/// the core knows of it.
#[test]
fn a_shot_after_a_drop_keeps_its_numbers() {
    let mut core = holding(Some(1333), &titled(LONDONIUM));
    let _ = state(&mut core, 4, 4, 1_000);
    let _ = flow(&mut core, 1, 1_100);
    let _ = core.de1_link_lost();
    let _ = state(&mut core, 4, 5, 6_000);
    let out = flow(&mut core, 2, 6_100);
    assert!(!started(&out));
    assert_eq!(moved_to(&out), [1]);

    let _ = core.reset();
    assert!(started(&state(&mut core, 4, 5, 8_000)));
    assert_eq!(moved_to(&flow(&mut core, 3, 8_100)), [2]);
}

/// An upload that didn't finish leaves the DE1 with the program it had.
#[test]
fn a_failed_upload_changes_no_numbers() {
    let mut core = holding(None, &titled(LONDONIUM));
    let again = build(&mut core, 1358, 5_000);
    assert_eq!(steps(&again), Some(6));
    let _ = core.cancel_profile_upload();
    let _ = state(&mut core, 4, 4, 5_100);
    assert_eq!(moved_to(&flow(&mut core, 2, 5_200)), [1]);
}

/// Any completed upload replaces it: the one-step cold-maintenance profile.
#[test]
fn cold_maintenance_replaces_the_guarded_program() {
    let mut core = holding(Some(1333), &titled(LONDONIUM));
    assert!(core.first_step_guard());
    let cold = core
        .upload_profile_with(
            &de1_domain::cold_maintenance::cold_maintenance_profile(),
            Duration::from_secs(5),
            false,
        )
        .unwrap();
    assert!(core.first_step_guard(), "not before it lands");
    let back = land(&mut core, &cold, 5_100);
    assert!(!core.first_step_guard());
    // The desired profile goes back, guard and all.
    assert_eq!(steps(&back), Some(7));
    let _ = land(&mut core, &back, 5_200);
    assert!(core.first_step_guard());
}

// ── Step weights ────────────────────────────────────────────────────────────

fn bookoo(g: f32) -> [u8; 20] {
    let c = (g * 100.0).round() as u32;
    let mut p = [0u8; 20];
    p[0] = 3;
    p[1] = 0x0B;
    p[6] = b'+';
    p[7..10].copy_from_slice(&c.to_be_bytes()[1..]);
    p[19] = p[..19].iter().fold(0, |a, &b| a ^ b);
    p
}

/// How many skips 1.5 s on `frame` gets, the cup filling at 4 g/s from 1 s.
fn skips_on(core: &mut CremaCore, frame: u8, from: u64) -> usize {
    let skip = requested_state(MachineState::SkipToNext);
    (from..from + 1_500)
        .step_by(100)
        .map(|at| {
            let _ = flow(core, frame, at);
            let out = core.on_notification(
                Source::ScaleWeight,
                &bookoo((at - 1_000) as f32 * 0.004),
                at + 20,
            );
            out.state_requests().iter().filter(|b| **b == skip).count()
        })
        .sum()
}

/// A weight on the first step isn't judged on the guard, and is from the
/// machine's frame 1, though the shells saw no step change.
#[test]
fn step_weights_wait_out_the_guard() {
    let mut p = titled(LONDONIUM);
    p.segments[0].exit = None;
    p.segments[0].weight = Some(4.0);
    p.yield_out = 0.0;
    let mut core = holding(Some(1333), &p);
    core.connect_scale("BOOKOO_SC", &[]);
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 900);
    let _ = state(&mut core, 4, 4, 1_000);
    let _ = flow(&mut core, 0, 1_020);
    assert_eq!(skips_on(&mut core, 0, 1_100), 0, "the guard");
    assert!(skips_on(&mut core, 1, 2_600) >= 1, "the first step");
    assert_eq!(skips_on(&mut core, 2, 4_100), 0, "the second has none");
}

// ── Captures, replays, remotes ──────────────────────────────────────────────

/// A shot on `fw`, its capture, and the steps it showed.
fn captured(fw: u32) -> (String, Vec<u8>) {
    let mut core = holding(Some(fw), &titled(LONDONIUM));
    let mut seen = Vec::new();
    let _ = state(&mut core, 4, 4, 1_000);
    for (frame, at) in [0, 1, 2, 3].into_iter().zip((1_100..).step_by(250)) {
        seen.extend(moved_to(&flow(&mut core, frame, at)));
    }
    let _ = state(&mut core, 2, 0, 3_000);
    (core.capture_slice_jsonl(1_000, 3_000), seen)
}

/// Feed `capture`'s samples to a fresh core told `guard`.
fn replayed(capture: &str, guard: Option<bool>) -> Vec<u8> {
    let mut core = CremaCore::new();
    core.set_first_step_guard(guard);
    let mut seen = Vec::new();
    for line in capture.lines() {
        let line: serde_json::Value = serde_json::from_str(line).unwrap();
        let hex = line["hex"].as_str().unwrap();
        let data: Vec<u8> = (0..hex.len() / 2)
            .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
            .collect();
        let source = match line["src"].as_str().unwrap() {
            "DE1_STATE" => Source::De1State,
            "DE1_SHOT_SAMPLE" => Source::De1ShotSample,
            _ => continue,
        };
        let out = core.on_notification(source, &data, line["t"].as_u64().unwrap());
        seen.extend(moved_to(&out));
    }
    seen
}

fn meta(capture: &str) -> de1_domain::ReplayMeta {
    let line: serde_json::Value = serde_json::from_str(capture.lines().next().unwrap()).unwrap();
    de1_domain::fold_meta_jsonl(&[&line["meta"].to_string()]).unwrap()
}

#[test]
fn a_capture_replays_with_its_own_steps() {
    let (capture, seen) = captured(1333);
    assert_eq!(seen, [0, 1, 2]);
    assert_eq!(meta(&capture).first_step_guard, Some(true));
    assert_eq!(replayed(&capture, Some(true)), seen);

    // No flag: the frames are the steps, as in every older capture.
    let (capture, seen) = captured(1358);
    assert_eq!(seen, [0, 1, 2, 3]);
    assert!(!capture.contains("firstStepGuard"));
    assert_eq!(replayed(&capture, meta(&capture).first_step_guard), seen);
}

/// A remote's core uploads nothing: its hub says, before the shot or, for one
/// that joins in the middle, during it.
#[test]
fn a_remote_follows_its_hub() {
    let mut core = CremaCore::new();
    core.set_read_only(true);
    core.set_first_step_guard(Some(true));
    let _ = state(&mut core, 2, 0, 0);
    let _ = state(&mut core, 4, 4, 1_000);
    let _ = flow(&mut core, 0, 1_100);
    assert_eq!(moved_to(&flow(&mut core, 2, 1_300)), [1]);

    let mut joined = CremaCore::new();
    joined.set_read_only(true);
    let _ = state(&mut joined, 4, 5, 1_000);
    joined.set_first_step_guard(Some(true));
    assert_eq!(moved_to(&flow(&mut joined, 2, 1_300)), [1]);
    assert!(joined.first_step_guard());

    // Off the hub, its own uploads count again.
    joined.set_read_only(false);
    let _ = state(&mut joined, 2, 0, 9_000);
    assert!(!joined.first_step_guard());
}

/// What the core was told wins over an upload it makes: an Android replay
/// acks its own writes.
#[test]
fn a_replays_word_wins_over_an_upload() {
    let mut core = holding(Some(1333), &titled(LONDONIUM));
    core.set_first_step_guard(Some(false));
    let _ = state(&mut core, 4, 4, 1_000);
    assert_eq!(moved_to(&flow(&mut core, 2, 1_100)), [2]);
    // Back on its own Bluetooth, its own upload counts again.
    let _ = state(&mut core, 2, 0, 9_000);
    core.set_read_only(false);
    assert!(core.first_step_guard());
}
