//! Characterisation tests of the machine-control bugs in
//! `.scratch/machine-control/DESIGN.md` §7 (issues #314 to #320).
//!
//! Each test asserts what the core does **today**, so a change to any of it is
//! a deliberate change. `Flips in PR n` names the PR that inverts the test;
//! that PR rewrites it to the "after" in the note. A test with no such line is
//! expected to stay, and `Fixed in PR n` marks one that has already flipped.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]

use crate::*;
use de1_domain::HotWaterMode;
use std::time::Duration;

fn bookoo(g: f32) -> [u8; 20] {
    let c = (g * 100.0).round() as u32;
    let mut p = [0u8; 20];
    p[..10].copy_from_slice(&[
        3,
        0x0B,
        0,
        0,
        0,
        0,
        b'+',
        (c >> 16) as u8,
        (c >> 8) as u8,
        c as u8,
    ]);
    p[19] = p[..19].iter().fold(0, |a, &b| a ^ b);
    p
}
fn state_writes(o: &CoreOutput) -> Vec<u8> {
    o.state_requests()
}
const SAMPLE: [u8; 19] = [
    0x12, 0x34, 0x90, 0x00, 0x28, 0x00, 0x5C, 0x80, 0x00, 0x58, 0x00, 0x5A, 0x00, 0x5D, 0x00, 0x60,
    0x40, 0x03, 0x96,
];
fn sample(t: u16) -> [u8; 19] {
    let mut s = SAMPLE;
    s[0..2].copy_from_slice(&t.to_be_bytes());
    s
}

fn steam_targets(mode: HotWaterMode) -> SteamHotWaterTargets {
    SteamHotWaterTargets {
        steam_temp_c: 150.0,
        steam_timeout_s: 60.0,
        hot_water_temp_c: 85.0,
        hot_water: de1_domain::HotWaterDose {
            mode,
            time_s: 30.0,
            time_no_limit: false,
            volume_ml: 120.0,
            ratio: 3.0,
        },
    }
}

/// P1: the hot-water weight stop used to be one write: lost, never repeated.
/// The session owns it now (PR 6): retried every second until the machine
/// winds down, then never again.
#[test]
fn p1_a_hot_water_stop_is_retried_until_the_machine_winds_down() {
    let mut core = CremaCore::new();
    core.connect_scale("BOOKOO_SC", &[]);
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 0);
    core.set_auto_tare(false);
    core.set_steam_hotwater_targets(&steam_targets(HotWaterMode::Volume));
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 20);
    core.on_notification(Source::De1State, &[6, 5], 100); // HotWater
    assert!(core.hot_water_stop_target_g().is_some(), "armed");
    let mut stops = vec![];
    let mut t = 200;
    let mut g = 0.0;
    let mut first_stop = None;
    for _ in 0..60 {
        g += 4.0;
        t += 500;
        let o = core.on_notification(Source::ScaleWeight, &bookoo(g), t);
        stops.extend(state_writes(&o));
        let o = core.on_notification(Source::De1ShotSample, &sample((t / 8) as u16), t + 10);
        stops.extend(state_writes(&o));
        if first_stop.is_none() && !stops.is_empty() {
            first_stop = Some(t);
        }
    }
    let first = first_stop.expect("the weight stop");
    // The machine never winds down here: one write a second after the first.
    let expected = (t - first) / 1_000;
    assert!(
        (stops.len() as u64).abs_diff(expected + 1) <= 1,
        "{} writes over {} ms",
        stops.len(),
        t - first
    );
    // Ending honours it: nothing more, and the queue is told.
    let o = core.on_notification(Source::De1State, &[6, 6], t + 100);
    assert!(o.commands.contains(&Command::CancelStop));
    let mut after = vec![];
    for i in 1..20u64 {
        let o = core.on_notification(
            Source::De1ShotSample,
            &sample(1_000 + i as u16),
            t + 100 + i * 250,
        );
        after.extend(state_writes(&o));
    }
    assert!(after.is_empty(), "honoured: {after:?}");
}

// P2 flipped in PR 8: `scale_estimate_tests::p2_hot_water_whose_scale_stalls_stops_near_target_on_estimate`.

/// A scale write that tares a Bookoo.
fn tares(o: &CoreOutput) -> usize {
    o.commands
        .iter()
        .filter(|c| matches!(c, Command::WriteScale { data } if data.starts_with(&[3, 0x0A, 1])))
        .count()
}

/// A connected scale and a 36 g target on a fresh core, with 20 g on the scale.
fn core_with_cup() -> CremaCore {
    let mut core = CremaCore::new();
    core.connect_scale("BOOKOO_SC", &[]);
    core.set_test_profile_yield(Some(36.0));
    core.on_notification(Source::ScaleWeight, &bookoo(20.0), 0);
    core
}

/// P3: first state seen mid-pour: the cup keeps its weight.
#[test]
fn p3_late_join_mid_pour_leaves_the_cup_alone() {
    let mut core = core_with_cup();
    let o = core.on_notification(Source::De1State, &[4, 5], 100);
    assert_eq!(tares(&o), 0);
    assert!(core.tare_gate.is_none());
    assert!(!core.auto_tare_pending);

    // Kept session: the link dropped at Idle, a shot started at the GHC meanwhile.
    let mut core = core_with_cup();
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.de1_link_lost();
    let o = core.on_notification(Source::De1State, &[4, 5], 9000);
    assert_eq!(tares(&o), 0);
    assert!(core.tare_gate.is_none());
}

/// A shot first seen flowing runs on volume and time: its scale reading says
/// nothing about the cup, so no weight stop, however far past target it reads.
#[test]
fn an_unseen_shot_never_stops_on_weight() {
    let mut core = core_with_cup();
    core.set_max_shot_duration(Some(30.0));
    let mut out = core.on_notification(Source::De1State, &[4, 5], 100);
    let (armed, targets) = core.stop_targets_projection();
    assert!(armed);
    assert_eq!(targets.weight, None);
    assert_eq!(targets.max_time, Some(30.0));
    assert_eq!(core.weight_stop_blocked_by(), Some("began-unseen"));
    // Past the 5 s arming delay, or no weight leg could fire anyway.
    for i in 0..100u64 {
        let t = 200 + i * 100;
        let sample = core.on_notification(Source::De1ShotSample, &sample(i as u16 * 12), t);
        assert!(state_writes(&sample).is_empty(), "stopped at {t}");
        out = core.on_notification(Source::ScaleWeight, &bookoo(60.0 + i as f32), t + 1);
        assert!(state_writes(&out).is_empty(), "stopped at {t}");
    }
    assert!(
        out.events.iter().all(|e| !matches!(
            e,
            Event::SawAutoZeroed { .. } | Event::SawSuppressedUntaredCup { .. }
        )),
        "the untared-cup guard is for a shot that was tared"
    );
    let o = core.on_notification(Source::De1ShotSample, &sample(0), 31_000);
    assert_eq!(state_writes(&o), [MachineState::Idle as u8]);
}

/// The bytes of the scale timer's start, stop and reset, on a Bookoo (its
/// reset is a stop then the reset, #654).
fn timer_commands(core: &mut CremaCore) -> Vec<Command> {
    [core.start_timer(), core.stop_timer(), core.reset_timer()]
        .into_iter()
        .flat_map(|o| o.commands)
        .collect()
}

/// How many of `o`'s commands drive the scale's timer.
fn timer_writes(o: &CoreOutput, timer: &[Command]) -> usize {
    o.commands.iter().filter(|c| timer.contains(c)).count()
}

/// Feed a shot's first states, then a shot's worth of samples and readings,
/// then a drop and its end, counting every timer command on the way.
fn timer_writes_across_a_shot(core: &mut CremaCore) -> usize {
    let timer = timer_commands(core);
    assert_eq!(timer.len(), 4, "a Bookoo has a timer");
    let mut outs = vec![core.on_notification(Source::De1State, &[4, 5], 100)];
    outs.push(core.on_notification(Source::ScaleWeight, &bookoo(25.0), 200));
    outs.push(core.de1_link_lost());
    outs.push(core.on_notification(Source::De1State, &[4, 5], 300));
    outs.push(core.on_notification(Source::De1State, &[2, 0], 40_000));
    outs.iter().map(|o| timer_writes(o, &timer)).sum()
}

/// H12's "no beep": a shot first seen mid-pour leaves the scale's timer alone,
/// including the stop, which would otherwise end a timer the user started.
#[test]
fn an_unseen_shot_leaves_the_scale_timer_alone() {
    let mut core = core_with_cup();
    assert_eq!(timer_writes_across_a_shot(&mut core), 0);
}

/// The same run on a shot the app saw from its start sends all of them, so the
/// test above can't pass for want of a timer. Reset (a stop then the reset),
/// start, the drop's stop and the end's stop.
#[test]
fn a_seen_shot_drives_the_scale_timer() {
    let mut core = core_with_cup();
    core.on_notification(Source::De1State, &[2, 0], 10);
    assert_eq!(timer_writes_across_a_shot(&mut core), 5);
}

/// Run an unseen shot past 30 s with a heavy cup on the scale, to its end.
fn finished_unseen_shot() -> (CremaCore, CoreOutput) {
    let mut core = core_with_cup();
    core.on_notification(Source::De1State, &[4, 5], 100);
    for i in 0..300u64 {
        let t = 200 + i * 100;
        core.on_notification(Source::De1ShotSample, &sample(i as u16 * 12), t);
        core.on_notification(Source::ScaleWeight, &bookoo(200.0 + i as f32 / 10.0), t + 1);
    }
    let end = core.on_notification(Source::De1State, &[2, 0], 31_000);
    (core, end)
}

/// A wrong yield is worse than none: an unseen shot's readings are the cup,
/// so it completes at once with no weight, not through the drip settle.
#[test]
fn an_unseen_shot_completes_with_no_weight() {
    let (core, end) = finished_unseen_shot();
    let Some(Event::ShotCompleted {
        peak_weight,
        final_weight,
        disposition,
        ..
    }) = end
        .events
        .iter()
        .find(|e| matches!(e, Event::ShotCompleted { .. }))
    else {
        panic!("completed on the state that ended it: {:?}", end.events);
    };
    assert_eq!(*peak_weight, None);
    assert_eq!(*final_weight, None);
    assert_eq!(*disposition, de1_domain::ShotDisposition::Record);
    assert!(core.post_shot_settle.is_none());
}

/// Every reader of a stored shot's yield falls back to its series, so the
/// series has to be clean too: the shot reads as one with no scale.
#[test]
fn an_unseen_shot_stores_no_yield_anywhere() {
    let (mut core, _) = finished_unseen_shot();
    let shot = core
        .take_stored_shot(de1_domain::ShotCaptureContext {
            completed_at: 1,
            ..de1_domain::ShotCaptureContext::default()
        })
        .expect("the shot is recorded");
    assert!(shot.record.samples.len() > 100);
    assert_eq!(shot.metadata.yield_out, None);
    assert!(shot.record.samples.iter().all(|t| t.scale_weight.is_none()));
    let peaks = shot.peaks();
    assert_eq!(peaks.peak_weight, None);
    assert_eq!(peaks.final_weight, None);

    let export: serde_json::Value =
        serde_json::from_str(&de1_domain::export_v2_json_shot(&shot).expect("exports"))
            .expect("JSON");
    let drink_weight = &export["app"]["data"]["settings"]["drink_weight"];
    assert!(
        drink_weight.is_null() || drink_weight.as_f64() == Some(0.0),
        "uploaded {drink_weight}"
    );

    let stats = de1_domain::history_stats(&[de1_domain::ShotStatInput {
        duration_ms: 30_000,
        final_weight_g: shot.metadata.yield_out,
        peak_weight_g: peaks.peak_weight,
        dose_g: Some(18.0),
        rating: None,
    }]);
    assert_eq!(stats.count, 1);
    assert_eq!(stats.avg_weight_g, None);
    assert_eq!(stats.avg_ratio, None);
}

/// The latch ends with the shot: the next one, seen from its start, weighs.
#[test]
fn the_shot_after_an_unseen_one_has_a_yield() {
    let (mut core, _) = finished_unseen_shot();
    core.on_notification(Source::De1State, &[4, 2], 40_000);
    core.on_notification(Source::De1State, &[4, 5], 41_000);
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 41_100);
    for i in 0..20u64 {
        let t = 41_200 + i * 100;
        core.on_notification(Source::De1ShotSample, &sample(i as u16 * 12), t);
        core.on_notification(Source::ScaleWeight, &bookoo(i as f32), t + 1);
    }
    assert!(core.shot_metrics.final_weight.is_some());
}

/// A mirror joining mid-pour isn't a late join: the hub saw the shot and stops
/// on weight, so the remote shows that, not "Started before Crema connected".
#[test]
fn a_mirror_joining_mid_pour_shows_the_hubs_weight_stop() {
    let mut core = core_with_cup();
    core.set_read_only(true);
    core.on_notification(Source::De1State, &[4, 5], 100);
    assert_eq!(core.weight_stop_blocked_by(), None);
    assert_eq!(core.stop_targets_projection().1.weight, Some(36.0));
    assert!(!core.shot_began_unseen);
}

/// The first substate decides: a first state in a pre-flow substate is a start
/// the app did see, so it's tared and stops on weight.
#[test]
fn a_shot_first_seen_heating_is_tared_and_stops_on_weight() {
    let mut core = core_with_cup();
    let o = core.on_notification(Source::De1State, &[4, 2], 100);
    assert_eq!(core.weight_stop_blocked_by(), None);
    let o2 = core.on_notification(Source::De1State, &[4, 5], 200);
    assert_eq!(tares(&o) + tares(&o2), 1, "the fallback tare at first flow");
    assert_eq!(
        core.stop_targets_projection().1.weight,
        None,
        "pending until the tare lands"
    );
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 300);
    assert_eq!(core.stop_targets_projection().1.weight, Some(36.0));
}

/// A drop mid-shot isn't a late join: the session outlives it (the #15 class).
#[test]
fn a_shot_seen_from_its_start_keeps_its_weight_stop_across_a_drop() {
    let mut core = core_with_cup();
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[4, 5], 20);
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 2_000);
    core.de1_link_lost();
    // The scale reports on through the DE1's outage.
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 2_500);
    let o = core.on_notification(Source::De1State, &[4, 5], 3_000);
    assert_eq!(tares(&o), 0);
    assert_eq!(core.weight_stop_blocked_by(), None);
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 3_050);
    // The first sample back settles it: the same shot.
    core.on_notification(Source::De1ShotSample, &sample(10), 3_060);
    assert_eq!(core.stop_targets_projection().1.weight, Some(36.0));
    let mut stops = vec![];
    for i in 0..60u64 {
        let g = i as f32;
        let o = core.on_notification(Source::ScaleWeight, &bookoo(g), 3_100 + i * 100);
        stops.extend(state_writes(&o));
    }
    assert_eq!(stops.first(), Some(&(MachineState::Idle as u8)));
}

/// `Unseen` ends with its session: the next shot is tared and stops on weight.
#[test]
fn the_shot_after_an_unseen_one_is_seen() {
    let mut core = core_with_cup();
    core.on_notification(Source::De1State, &[4, 5], 100);
    assert_eq!(core.weight_stop_blocked_by(), Some("began-unseen"));
    core.on_notification(Source::De1State, &[2, 0], 5_000);
    core.on_notification(Source::ScaleWeight, &bookoo(20.0), 5_000);
    assert_eq!(core.weight_stop_blocked_by(), None);
    assert_eq!(core.stop_targets_projection().1.weight, Some(36.0));
    let o = core.on_notification(Source::De1State, &[4, 5], 9_000);
    assert_eq!(tares(&o), 1);
}

/// A teardown ends the session, so the same pour is a late join afterwards.
#[test]
fn a_reset_mid_shot_makes_the_pour_a_late_join() {
    let mut core = core_with_cup();
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[4, 5], 20);
    core.reset();
    let o = core.on_notification(Source::De1State, &[4, 5], 3_000);
    assert_eq!(tares(&o), 0);
    assert_eq!(core.weight_stop_blocked_by(), Some("began-unseen"));
}

/// An outage is timed from its first drop, on the core's own clock, and a
/// teardown has none.
#[test]
fn the_link_records_when_an_outage_began() {
    let mut core = CremaCore::new();
    core.on_notification(Source::De1State, &[2, 0], 5_000);
    assert!(core.link.state_seen);
    core.de1_link_lost();
    assert!(!core.link.state_seen);
    assert_eq!(core.link.lost_at, Some(Duration::from_secs(5)));
    // A failed reconnect, with no state heard: the same outage.
    core.on_tick(9_000);
    core.de1_link_lost();
    assert_eq!(core.link.lost_at, Some(Duration::from_secs(5)));
    core.on_notification(Source::De1State, &[2, 0], 12_000);
    core.de1_link_lost();
    assert_eq!(core.link.lost_at, Some(Duration::from_secs(12)));
    core.reset();
    assert_eq!(core.link.lost_at, None);
}

/// P4: nothing armed at first flow; a scale arrives during Pouring. Every
/// flowing shot has its auto-stop, legs or not (PR 7). A scale arriving before
/// the gate reads from a zero nothing checked, so since #753 step 2 the shot is
/// blind: no weight stop, late, never early. (PR 5 armed the weight leg once
/// the scale was trusted, and it stopped at 36 g.)
#[test]
fn p4_a_scale_arriving_after_pouring_begins_leaves_the_shot_blind() {
    let mut core = CremaCore::new();
    core.set_test_profile_yield(Some(36.0));
    // Default settings: max shot 0 = None; no volume limit.
    core.on_notification(Source::De1State, &[4, 1], 0);
    core.on_notification(Source::De1State, &[4, 5], 100);
    core.connect_scale("BOOKOO_SC", &[]);
    let mut stops = vec![];
    let mut stopped_at = None;
    let mut g = 20.0;
    for i in 0..300u64 {
        g += 0.2;
        let o = core.on_notification(Source::ScaleWeight, &bookoo(g), 200 + i * 100);
        if !state_writes(&o).is_empty() && stopped_at.is_none() {
            stopped_at = Some(g);
        }
        stops.extend(state_writes(&o));
        let o = core.on_notification(
            Source::De1ShotSample,
            &sample((i * 12) as u16),
            201 + i * 100,
        );
        stops.extend(state_writes(&o));
    }
    assert!(core.auto_stop.is_some());
    assert_eq!(core.weight_stop_blocked_by(), Some("scale-disturbed"));
    assert!(
        stopped_at.is_none_or(|g| g > 36.0),
        "stopped at {stopped_at:?} g"
    );
}

/// P5: a connected scale that never reports doesn't demote the volume limit:
/// the shot stops at 40 ml. The link is dead 6 s after connect, once. Silent
/// since it connected is a gap before the gate (#753 step 2), so the shot is
/// blind as one whose scale stopped reporting; the first-flow tare's wait no
/// longer hides that past its own length (#802).
#[test]
fn p5_a_silent_scale_leaves_the_volume_limit_live() {
    let mut core = CremaCore::new();
    core.connect_scale("BOOKOO_SC", &[]);
    core.set_test_profile_yield(Some(36.0));
    core.set_test_volume_limit(Some(40.0));
    core.on_notification(Source::De1State, &[2, 0], 0);
    core.on_notification(Source::De1State, &[4, 5], 0);
    let mut stops = vec![];
    let mut watchdog = vec![];
    for i in 1..1500u64 {
        let t = i * 100;
        let o = core.on_notification(Source::De1ShotSample, &sample((i * 12) as u16), t);
        stops.extend(state_writes(&o));
        watchdog.extend(
            o.events
                .iter()
                .filter(|e| matches!(e, Event::ScaleStale | Event::ScaleLinkDead { .. }))
                .map(|e| format!("{e:?}")),
        );
        let o = core.on_tick(t + 1);
        stops.extend(state_writes(&o));
        watchdog.extend(
            o.events
                .iter()
                .filter(|e| matches!(e, Event::ScaleStale | Event::ScaleLinkDead { .. }))
                .map(|e| format!("{e:?}")),
        );
    }
    assert_eq!(stops.first(), Some(&(MachineState::Idle as u8)));
    assert!(core.volume_integrator.pour_ml() >= 40.0);
    assert_eq!(watchdog, ["ScaleLinkDead { reason: Silent }"]);
    assert_eq!(core.weight_stop_blocked_by(), Some("scale-lost"));
}

fn run_shot(core: &mut CremaCore) -> u64 {
    core.set_test_profile_yield(Some(36.0));
    core.on_notification(Source::De1State, &[4, 1], 0);
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 10);
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 20);
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 30);
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 40);
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 50);
    core.on_notification(Source::De1State, &[4, 5], 100);
    let mut t = 200;
    let mut g = 0.0;
    while t < 20_000 {
        core.on_notification(Source::ScaleWeight, &bookoo(g), t);
        core.on_notification(Source::De1ShotSample, &sample((t / 8) as u16), t + 1);
        g += 0.15;
        t += 100;
    }
    t
}

/// The `(final_weight, peak_weight)` of each `ShotCompleted` in `o`.
fn completed_weights(o: &CoreOutput) -> Vec<(Option<f32>, Option<f32>)> {
    o.events
        .iter()
        .filter_map(|e| match e {
            Event::ShotCompleted {
                final_weight,
                peak_weight,
                ..
            } => Some((*final_weight, *peak_weight)),
            _ => None,
        })
        .collect()
}

/// The weights a shot run by `run_shot` completes with, settle undisturbed.
fn settled_weights() -> (Option<f32>, Option<f32>) {
    let mut core = CremaCore::new();
    core.connect_scale("BOOKOO_SC", &[]);
    let t = run_shot(&mut core);
    core.on_notification(Source::De1State, &[2, 0], t);
    let w = completed_weights(&core.on_tick(t + 3100));
    assert_eq!(w.len(), 1);
    assert!(w[0].0.is_some_and(|g| g > 20.0), "{w:?}");
    w[0]
}

/// P6: a link teardown (a user Disconnect) in the settle window used to lose
/// the shot. Fixed in PR 11: the reset finalizes the settle with the weight
/// so far, and the stored shot survives the rebuild.
#[test]
fn p6_reset_in_post_shot_settle_keeps_the_shot() {
    let mut core = CremaCore::new();
    core.connect_scale("BOOKOO_SC", &[]);
    let t = run_shot(&mut core);
    let o = core.on_notification(Source::De1State, &[2, 0], t);
    assert!(completed_weights(&o).is_empty());
    assert!(core.post_shot_settle.is_some());
    let o = core.reset();
    assert_eq!(completed_weights(&o), vec![settled_weights()]);
    assert!(core.post_shot_settle.is_none());
    let shot = core.take_stored_shot(ShotCaptureContext::default());
    assert_eq!(
        shot.and_then(|s| s.metadata.yield_out),
        settled_weights().0,
        "the stored shot keeps its yield"
    );
}

/// P7: a scale drop in the settle window used to wipe the yield. Fixed in
/// PR 11: the shot completes on the settle's deadline with its weights.
#[test]
fn p7_scale_drop_in_settle_keeps_yield() {
    let mut core = CremaCore::new();
    core.connect_scale("BOOKOO_SC", &[]);
    let t = run_shot(&mut core);
    core.on_notification(Source::De1State, &[2, 0], t);
    core.disconnect_scale();
    let o = core.on_tick(t + 3100);
    assert_eq!(completed_weights(&o), vec![settled_weights()]);
}

/// A scale drop mid-pour keeps the readings so far for the shot's yield.
#[test]
fn a_scale_drop_mid_pour_keeps_the_yield_so_far() {
    let mut core = CremaCore::new();
    core.connect_scale("BOOKOO_SC", &[]);
    let t = run_shot(&mut core);
    core.disconnect_scale();
    let o = core.on_notification(Source::De1State, &[2, 0], t);
    let w = completed_weights(&o);
    assert_eq!(w.len(), 1, "no scale, so no settle");
    assert!(
        w[0].0.is_some_and(|g| g > 20.0) && w[0].1.is_some(),
        "{w:?}"
    );
}

/// Outside a shot a scale drop still clears its peaks.
#[test]
fn a_scale_drop_between_shots_clears_the_peaks() {
    let mut core = CremaCore::new();
    core.connect_scale("BOOKOO_SC", &[]);
    let t = run_shot(&mut core);
    core.on_notification(Source::De1State, &[2, 0], t);
    core.on_tick(t + 3100);
    core.shot_metrics.peak_weight = Some(5.0);
    core.disconnect_scale();
    assert_eq!(core.shot_metrics.peak_weight, None);
}

/// The Disconnect prompt's getter (#320): asks only while the machine pours a
/// session this core drives.
#[test]
fn disconnect_asks_first_only_while_pouring() {
    let mut core = CremaCore::new();
    assert!(!core.disconnect_needs_confirm(), "no session");
    core.on_notification(Source::De1State, &[2, 0], 0);
    assert!(!core.disconnect_needs_confirm(), "idle");
    core.on_notification(Source::De1State, &[4, 1], 10);
    assert!(!core.disconnect_needs_confirm(), "heating");
    core.on_notification(Source::De1State, &[4, 5], 20);
    assert!(core.disconnect_needs_confirm(), "pouring");
    core.set_read_only(true);
    assert!(
        !core.disconnect_needs_confirm(),
        "a mirror's stops are the hub's"
    );
    core.set_read_only(false);
    core.on_notification(Source::De1State, &[2, 0], 30);
    assert!(!core.disconnect_needs_confirm(), "the shot ended");
    core.on_notification(Source::De1State, &[5, 5], 40);
    assert!(core.disconnect_needs_confirm(), "steaming");
}

/// P9: an unknown substate byte used to drop the whole state report.
/// Fixed in PR 1.
#[test]
fn p9_unknown_substate_still_ends_the_shot() {
    let mut core = CremaCore::new();
    core.on_notification(Source::De1State, &[4, 5], 0);
    let o = core.on_notification(Source::De1State, &[2, 21], 1000); // Idle + a substate this build lacks
    assert!(
        o.events
            .iter()
            .any(|e| matches!(e, Event::ShotCompleted { .. }))
    );
    assert!(core.shot_started.is_none());
}

// P11 flipped in PR 8: `scale_estimate_tests::a_returning_scale_far_over_its_last_is_refused`
// and `a_returning_scale_within_reach_is_adopted`.

/// A profile with `yield_out` 0 at its id, and `dial` as its Quick Controls
/// yield, as the desired profile.
fn no_target_profile(core: &mut CremaCore, id: &str, dial: Option<f32>) {
    let profile = de1_domain::CremaProfile {
        id: id.to_owned(),
        yield_out: 0.0,
        ..de1_domain::blank_profile(&de1_domain::BrewDefaults::default())
    };
    let qc = de1_domain::CupChanges {
        yield_g: dial,
        ..Default::default()
    };
    core.set_desired_profile(Some(&profile), &qc, Duration::ZERO);
}

/// D1: the web pushed the dot off for a profile with `yield_out` 0, so its
/// Quick Controls yield never stopped the shot, while Android's did (#318).
/// Fixed in PR 10: the core turns the dot back on for each new profile, and
/// both shells stop at the dialled 36 g.
#[test]
fn d1_a_no_target_profile_stops_at_its_dialled_yield() {
    let mut core = CremaCore::new();
    core.connect_scale("BOOKOO_SC", &[]);
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 0);
    core.set_weight_target_disabled(true); // the dot, off on the last profile
    no_target_profile(&mut core, "no-target", Some(36.0));
    assert_eq!(core.stop_targets_projection().1.weight, Some(36.0));
    // With no dial it has no target at all.
    no_target_profile(&mut core, "no-target", None);
    assert_eq!(core.stop_targets_projection().1.weight, None);
    assert_eq!(core.effective_target_weight(), None);
}

/// P8: a step-weight skip used to repeat with no telemetry since the first
/// skip. Fixed in PR 2.
#[test]
fn p8_no_skip_retry_without_fresh_frame_info() {
    let mut core = CremaCore::new();
    core.connect_scale("BOOKOO_SC", &[]);
    core.set_auto_tare(false);
    let mut p = de1_domain::cold_maintenance_profile();
    p.steps[0].weight = Some(3.0);
    let s = p.steps[0].clone();
    p.steps.push(s.clone());
    p.steps.push(s);
    p.steps[1].weight = None;
    p.steps[2].weight = None;
    core.set_active_profile(Some(&p));
    core.on_notification(Source::De1State, &[2, 0], 0);
    // Reporting before the shot: one silent at first flow is blind (#753
    // step 2).
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 0);
    core.on_notification(Source::De1State, &[4, 5], 0);
    let mut f = sample(100);
    f[17] = 0;
    core.on_notification(Source::De1ShotSample, &f, 50);
    let mut skips = 0;
    let mut t = 100;
    let mut g = 2.0;
    for _ in 0..12 {
        // 1.2 s of weight with telemetry silent
        let o = core.on_notification(Source::ScaleWeight, &bookoo(g), t);
        skips += state_writes(&o).iter().filter(|b| **b == 14).count();
        g += 0.3;
        t += 100;
    }
    assert_eq!(skips, 1);
}

/// Q1: eco used to light a steam heater the user turned off. Fixed in PR 2.
#[test]
fn q1_eco_leaves_a_disabled_steam_heater_off() {
    let mut core = CremaCore::new();
    core.on_notification(Source::De1State, &[2, 0], 0);
    let s = de1_domain::ConnectSweepSettings {
        steam_temp_c: 0.0,
        steam_eco: true,
        ..Default::default()
    };
    core.connect_sweep(&s, 10);
    let pkt = |o: &CoreOutput| {
        o.commands
            .iter()
            .filter_map(|c| match c {
                Command::WriteCharacteristic {
                    target: WriteTarget::De1ShotSettings,
                    data,
                    ..
                } => Some(data.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let o = core.on_tick(10 + 601_000);
    assert!(
        o.events
            .iter()
            .any(|e| matches!(e, Event::SteamEcoModeChanged { eco: true }))
    );
    assert!(pkt(&o).iter().all(|packet| packet[1] == 0), "stays at 0 °C");
    assert_eq!(
        core.desired_shot_settings().map(|p| p.steam_temp_c),
        Some(0.0)
    );
}

/// Q3: mirror: notifications carry the hub's clock, ticks the remote's.
/// Flips in PR 12: becomes a Kotlin `ProxyTransport` test.
#[test]
fn q3_mirror_clock_mismatch_kills_scale_every_tick() {
    let mut core = CremaCore::new();
    core.set_read_only(true);
    core.connect_scale("BOOKOO_SC", &[]);
    let hub = 1_000_000u64; // hub booted 17 minutes ago
    let remote = 9_000_000u64; // remote booted 2.5 hours ago
    let mut dead = 0;
    for i in 0..10u64 {
        for j in 0..10u64 {
            core.on_notification(Source::ScaleWeight, &bookoo(0.0), hub + i * 1000 + j * 100);
        }
        let o = core.on_tick(remote + i * 1000 + 950);
        dead += o
            .events
            .iter()
            .filter(|e| matches!(e, Event::ScaleLinkDead { .. }))
            .count();
    }
    assert_eq!(dead, 10);
}

/// Q5: hot water that began during an outage isn't tared and has no weight
/// stop, the same as a pour the app opened on.
#[test]
fn q5_hot_water_begun_during_outage_is_left_alone() {
    let mut core = CremaCore::new();
    core.connect_scale("BOOKOO_SC", &[]);
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 0);
    core.set_steam_hotwater_targets(&steam_targets(HotWaterMode::Volume));
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 20);
    core.de1_link_lost();
    core.on_notification(Source::ScaleWeight, &bookoo(90.0), 30);
    let o = core.on_notification(Source::De1State, &[6, 5], 2000);
    assert_eq!(tares(&o), 0);
    assert!(core.tare_gate.is_none());
    assert_eq!(core.hot_water_stop_target_g(), None);
}

/// Hot water first seen heating is a start the app saw.
#[test]
fn hot_water_first_seen_heating_arms_its_stop() {
    let mut core = CremaCore::new();
    core.connect_scale("BOOKOO_SC", &[]);
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 0);
    core.set_steam_hotwater_targets(&steam_targets(HotWaterMode::Volume));
    let o = core.on_notification(Source::De1State, &[6, 2], 10);
    assert_eq!(tares(&o), 1);
    assert!(core.hot_water_stop_target_g().is_some());
}

// Q6 flipped in PR 8: `scale_estimate_tests::q6_a_physical_tare_mid_shot_stops_near_target_on_estimate`.

/// Q7: a profile with no steps fails at once but reports a 15 s timeout.
/// Deferred (§5), unrelated to stops.
#[test]
fn q7_start_with_rejected_profile_waits_for_timeout() {
    let mut core = CremaCore::new_app_start(1);
    core.on_notification(Source::De1State, &[2, 0], 0);
    core.connect_sweep(&de1_domain::ConnectSweepSettings::default(), 1);
    let mut p = de1_domain::blank_profile(&de1_domain::BrewDefaults::default());
    p.segments.clear();
    let r = core.start_shot(
        &p,
        &de1_domain::CupChanges::default(),
        Duration::from_millis(2),
    );
    assert!(r.accepted);
    assert!(core.shot_starting());
    let o = core.on_tick(16_000);
    assert!(o.events.iter().any(|e| matches!(
        e,
        Event::ShotStartEnded {
            end: StartEnd::UploadTimedOut,
            ..
        }
    )));
}

/// R1: a lost pre-flush used to request Espresso at 30 s, bouncing whatever was
/// running. PR 2 ended it 10 s after the write; with `Start.from` (PR 4) steam
/// begun after the tap ends it at once. No write either way.
#[test]
fn r1_lost_flush_ends_the_start_and_leaves_steam_alone() {
    let mut core = CremaCore::new_app_start(1);
    core.on_notification(Source::De1State, &[2, 0], 0);
    core.connect_sweep(&de1_domain::ConnectSweepSettings::default(), 1);
    core.set_start_settings(true, false, false);
    let p = serde_json::from_str::<Vec<de1_domain::CremaProfile>>(
        &de1_domain::builtin_crema_profiles_json(),
    )
    .unwrap()
    .remove(0);
    let r = core.start_shot(
        &p,
        &de1_domain::CupChanges::default(),
        Duration::from_millis(2),
    );
    assert!(r.accepted);
    // finish the sync upload
    let mut t = 3;
    for c in &r.output.commands {
        if let Command::WriteCharacteristic { target, data, .. } = c {
            match target {
                WriteTarget::De1ProfileHeader => {
                    core.on_notification(Source::De1HeaderAck, data, t);
                }
                WriteTarget::De1ProfileFrame => {
                    core.on_notification(Source::De1FrameAck, data, t);
                }
                _ => {}
            }
        }
    }
    t += 600;
    assert_eq!(
        state_writes(&core.on_tick(t)),
        vec![15],
        "the flush request"
    );
    // the rinse write was lost; the user starts steam at the group head
    let o = core.on_notification(Source::De1State, &[5, 7], 5_000);
    assert!(!core.shot_starting());
    assert!(o.events.iter().any(|e| matches!(
        e,
        Event::ShotStartEnded {
            end: StartEnd::OtherFlowStarted {
                state: MachineState::Steam
            },
            ..
        }
    )));
    assert!(state_writes(&o).is_empty());
    assert!(state_writes(&core.on_tick(t + 10_000)).is_empty());
    assert!(state_writes(&core.on_tick(31_000)).is_empty());
}

/// Review: a scale lost past a 36 ml limit doesn't rearm the limit, which
/// would stop the shot at an empty cup on a preinfusion-free profile. The
/// backstop (114 ml at 36 g) bounds it instead (PR 5).
#[test]
fn review_a_lost_scale_never_rearms_a_passed_volume_limit() {
    let mut core = CremaCore::new();
    core.connect_scale("BOOKOO_SC", &[]);
    core.set_auto_tare(false);
    core.set_test_profile_yield(Some(36.0));
    core.set_test_volume_limit(Some(36.0));
    core.on_notification(Source::De1State, &[2, 0], 0);
    core.on_notification(Source::De1State, &[4, 5], 0);
    let mut t = 100;
    let mut volume_stop = false;
    for i in 0..300u64 {
        t = 100 + i * 200;
        core.on_notification(Source::ScaleWeight, &bookoo(0.0), t);
        let o = core.on_notification(Source::De1ShotSample, &sample((i * 24) as u16), t + 1);
        assert!(state_writes(&o).is_empty(), "the scale holds the limit off");
        if core.volume_integrator.pour_ml() > 40.0 {
            break;
        }
    }
    core.disconnect_scale();
    for i in 1..20u64 {
        let o = core.on_notification(
            Source::De1ShotSample,
            &sample((t / 8 + i * 24) as u16),
            t + i * 200,
        );
        volume_stop |= o.events.iter().any(|e| {
            matches!(
                e,
                Event::StopTriggered {
                    reason: StopReason::Volume
                }
            )
        });
    }
    assert!(!volume_stop);
    assert_eq!(core.weight_stop_blocked_by(), Some("scale-lost"));
    assert_eq!(core.stop_targets_projection().1.volume, Some(114.0));
}

/// Review: a stop owed across a 25 s DE1 outage goes out on the first sample
/// back. PR 6 must keep this: the stop is sent on return, weight stays on.
#[test]
fn review_owed_stop_survives_a_25_s_outage() {
    let mut core = CremaCore::new();
    core.connect_scale("BOOKOO_SC", &[]);
    core.set_auto_tare(false);
    core.set_test_profile_yield(Some(36.0));
    core.on_notification(Source::De1State, &[2, 0], 0);
    // Reporting before the shot: one silent at first flow is blind (#753
    // step 2).
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 0);
    core.on_notification(Source::De1State, &[4, 5], 0);
    let mut t = 0;
    let mut g = 0.0;
    let mut first = vec![];
    while first.is_empty() {
        t += 100;
        g += 1.0;
        assert!(g < 100.0, "the weight stop fires");
        first = state_writes(&core.on_notification(Source::ScaleWeight, &bookoo(g), t));
    }
    core.de1_link_lost();
    let back = t + 25_000;
    core.on_notification(Source::De1State, &[4, 5], back);
    let o = core.on_notification(Source::De1ShotSample, &sample(100), back + 100);
    assert_eq!(state_writes(&o), vec![2]);
}

/// The person's Stop, pressed before the drop or while the link is down, goes
/// out on the new link only if the same shot runs (owner, 2026-12-25), also
/// when samples come before the link's first state, as they mostly do.
#[test]
fn a_stop_across_a_drop_goes_only_to_the_same_shot() {
    for (pressed_down, samples_first, frame_back, sent) in [
        (false, false, 4, true),
        (false, true, 4, true),
        (true, false, 4, true),
        (true, true, 4, true),
        (false, false, 1, false),
        (false, true, 1, false),
        (true, false, 1, false),
        (true, true, 1, false),
    ] {
        let mut core = core_with_cup();
        core.on_notification(Source::De1State, &[2, 0], 10);
        core.on_notification(Source::De1State, &[4, 5], 20);
        let on_frame = |ms: u64, frame: u8| {
            let mut f = sample(u16::try_from(ms / 10).unwrap());
            f[17] = frame;
            f
        };
        core.on_notification(Source::De1ShotSample, &on_frame(500, 4), 500);
        if !pressed_down {
            assert_eq!(
                state_writes(&core.request_machine_state(MachineState::Idle)),
                [2]
            );
        }
        core.de1_link_lost();
        if pressed_down {
            // The shell refuses this one: there is no link.
            let _ = core.request_machine_state(MachineState::Idle);
        }
        let mut writes = vec![];
        if samples_first {
            let early =
                core.on_notification(Source::De1ShotSample, &on_frame(3_000, frame_back), 3_000);
            writes.extend(state_writes(&early));
        }
        let state = core.on_notification(Source::De1State, &[4, 5], 3_100);
        writes.extend(state_writes(&state));
        assert!(writes.is_empty(), "not before it is known: {writes:?}");
        for t in (3_200..9_000).step_by(200) {
            let o = core.on_notification(Source::De1ShotSample, &on_frame(t, frame_back), t);
            writes.extend(state_writes(&o));
            writes.extend(state_writes(&core.on_tick(t + 10)));
        }
        assert_eq!(
            writes.contains(&2),
            sent,
            "pressed down {pressed_down}, samples first {samples_first}, frame {frame_back}"
        );
    }
}

/// The same Stop for a shot still heating at the drop: it never flowed, so the
/// core can't tell it from another on return, and it's stopped (X82).
#[test]
fn a_stop_while_heating_across_a_drop_is_always_sent() {
    for pressed_down in [false, true] {
        for samples_first in [false, true] {
            for substate_back in [1, 4, 5] {
                let mut core = core_with_cup();
                core.on_notification(Source::De1State, &[2, 0], 10);
                core.on_notification(Source::De1State, &[4, 1], 20);
                if !pressed_down {
                    let _ = core.request_machine_state(MachineState::Idle);
                }
                core.de1_link_lost();
                if pressed_down {
                    let _ = core.request_machine_state(MachineState::Idle);
                }
                let mut writes = vec![];
                if samples_first {
                    let early = core.on_notification(Source::De1ShotSample, &sample(300), 3_000);
                    writes.extend(state_writes(&early));
                }
                let state = core.on_notification(Source::De1State, &[4, substate_back], 3_100);
                writes.extend(state_writes(&state));
                for t in (3_200..9_000).step_by(200) {
                    let n = u16::try_from(t / 10).unwrap();
                    let o = core.on_notification(Source::De1ShotSample, &sample(n), t);
                    writes.extend(state_writes(&o));
                    writes.extend(state_writes(&core.on_tick(t + 10)));
                }
                assert!(
                    writes.contains(&2),
                    "pressed down {pressed_down}, samples first {samples_first}, back {substate_back}"
                );
            }
        }
    }
}

/// A Stop the person presses once the link is back, before the core knows
/// which shot runs, is for the one running: a lower frame, or a first state
/// still heating, doesn't call it off, and it's sent again until the machine
/// winds down. Also when the old shot's stop was still owed.
#[test]
fn a_stop_pressed_after_the_return_is_for_the_shot_running() {
    for old_owed in [false, true] {
        for (pressed_first, state_back) in [(false, 5), (true, 5), (true, 1)] {
            let name = format!("old {old_owed}, first {pressed_first}, back {state_back}");
            let on_frame = |ms: u64, frame: u8| {
                let mut f = sample(u16::try_from(ms / 10).unwrap());
                f[17] = frame;
                f
            };
            let mut core = core_with_cup();
            core.on_notification(Source::De1State, &[2, 0], 10);
            core.on_notification(Source::De1State, &[4, 5], 20);
            core.on_notification(Source::De1ShotSample, &on_frame(500, 4), 500);
            if old_owed {
                let _ = core.request_machine_state(MachineState::Idle);
            }
            core.de1_link_lost();
            let press = |core: &mut CremaCore| {
                assert_eq!(
                    state_writes(&core.request_machine_state(MachineState::Idle)),
                    [2],
                    "{name}: sent at once"
                );
            };
            if pressed_first {
                core.on_notification(Source::De1ShotSample, &on_frame(20_000, 1), 20_000);
                press(&mut core);
            }
            let mut outs = vec![core.on_notification(Source::De1State, &[4, state_back], 20_100)];
            if !pressed_first {
                press(&mut core);
            }
            for t in (20_200..26_000).step_by(200) {
                outs.push(core.on_notification(Source::De1ShotSample, &on_frame(t, 1), t));
                outs.push(core.on_tick(t + 10));
            }
            assert!(
                outs.iter()
                    .all(|o| !o.commands.contains(&Command::CancelStop)),
                "{name}: not called off"
            );
            let sent: usize = outs.iter().map(|o| state_writes(o).len()).sum();
            assert!(sent >= 4, "{name}: sent again, {sent} times");
            // Winding down honours it, and it isn't kept for a later drop.
            core.on_notification(Source::De1State, &[4, 6], 26_100);
            assert!(state_writes(&core.on_tick(30_000)).is_empty(), "{name}");
            assert!(!core.stop_for_current, "{name}");
            assert!(core.shot_stopped_by_user, "{name}: the new shot's");
            assert!(!core.carried_user_stop, "{name}");
            let old = core.pending_shot.as_ref().expect("the old shot");
            assert_eq!(old.stopped_by_user, old_owed, "{name}: the old shot's");
        }
    }
}

/// The same press when the same shot still runs is that shot's.
#[test]
fn a_stop_pressed_after_the_return_is_the_same_shots_when_it_still_runs() {
    let on_frame = |ms: u64| {
        let mut f = sample(u16::try_from(ms / 10).unwrap());
        f[17] = 4;
        f
    };
    for (unsure, pressed_first) in [(false, false), (false, true), (true, false)] {
        let mut core = core_with_cup();
        core.on_notification(Source::De1State, &[2, 0], 10);
        core.on_notification(Source::De1State, &[4, 5], 20);
        core.on_notification(Source::De1ShotSample, &on_frame(500), 500);
        core.de1_link_lost();
        if pressed_first {
            core.on_notification(Source::De1ShotSample, &on_frame(2_000), 2_000);
            let _ = core.request_machine_state(MachineState::Idle);
        }
        core.on_notification(Source::De1State, &[4, 5], 2_100);
        if !pressed_first {
            let _ = core.request_machine_state(MachineState::Idle);
        }
        assert!(!core.shot_stopped_by_user, "not known yet");
        // No sample in time leaves it unsure, and the shot goes on as one.
        let next = if unsure { 5_000 } else { 2_200 };
        core.on_notification(Source::De1ShotSample, &on_frame(next), next);
        assert!(core.shot_stopped_by_user, "{unsure} {pressed_first}");
        assert!(!core.carried_user_stop);
    }
}

/// Anything heard from the DE1 says the link is back, whatever ran before:
/// the version read comes before the first state, and a sample can too.
#[test]
fn a_stop_pressed_once_anything_is_heard_is_for_what_runs() {
    for before in [[4, 5], [5, 7], [6, 5]] {
        for (heard, data) in [
            (Source::De1Version, vec![0; 18]),
            (Source::De1ShotSample, sample(2_000).to_vec()),
        ] {
            for back in [[4, 1], [4, 5]] {
                let name = format!("{before:?}, {heard:?}, {back:?}");
                let mut core = core_with_cup();
                core.on_notification(Source::De1State, &[2, 0], 10);
                core.on_notification(Source::De1State, &before, 20);
                let mut f = sample(50);
                f[17] = 4;
                core.on_notification(Source::De1ShotSample, &f, 500);
                core.de1_link_lost();
                core.on_notification(heard, &data, 20_000);
                let _ = core.request_machine_state(MachineState::Idle);
                let mut outs = vec![core.on_notification(Source::De1State, &back, 20_100)];
                for t in (20_200..24_000).step_by(200) {
                    let n = u16::try_from(t / 10).unwrap();
                    outs.push(core.on_notification(Source::De1ShotSample, &sample(n), t));
                    outs.push(core.on_tick(t + 10));
                }
                assert!(
                    outs.iter()
                        .all(|o| !o.commands.contains(&Command::CancelStop)),
                    "{name}: not called off"
                );
                assert!(
                    outs.iter().any(|o| !state_writes(o).is_empty()),
                    "{name}: sent again"
                );
            }
        }
    }
}

/// The machine winds down for the Stop before the sample that shows a new
/// shot: the Stop is honoured, and nothing more is sent.
#[test]
fn a_stop_honoured_before_the_frame_check_is_not_sent_again() {
    let mut core = core_with_cup();
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[4, 5], 20);
    let mut f = sample(50);
    f[17] = 4;
    core.on_notification(Source::De1ShotSample, &f, 500);
    core.de1_link_lost();
    core.on_notification(Source::De1State, &[4, 5], 20_000);
    let _ = core.request_machine_state(MachineState::Idle);
    let mut outs = vec![core.on_notification(Source::De1State, &[4, 6], 20_200)];
    for t in (20_300..24_000).step_by(200) {
        let mut f = sample(u16::try_from(t / 10).unwrap());
        f[17] = 1;
        outs.push(core.on_notification(Source::De1ShotSample, &f, t));
        outs.push(core.on_tick(t + 10));
    }
    assert!(outs.iter().all(|o| state_writes(o).is_empty()));
}

/// A raw Espresso request needs a state from this link, as every start does:
/// it's refused, not sent or held. Idle still goes out.
#[test]
fn a_raw_espresso_request_needs_a_state_from_this_link() {
    let mut core = CremaCore::new();
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.de1_link_lost();
    let out = core.request_machine_state(MachineState::Espresso);
    assert!(state_writes(&out).is_empty());
    assert!(!core.request_held());
    assert!(out.events.contains(&Event::MachineRequestRefused {
        state: MachineState::Espresso,
        reason: crate::MachineRequestRefusal::MachineStateUnknown,
    }));
    assert_eq!(
        state_writes(&core.request_machine_state(MachineState::Idle)),
        [2]
    );
    core.on_notification(Source::De1State, &[2, 0], 5_000);
    assert_eq!(
        state_writes(&core.request_machine_state(MachineState::Espresso)),
        [4]
    );
}

/// Once the returning flow is known, a later Stop is only for that one.
#[test]
fn a_stop_pressed_once_the_flow_is_known_ends_with_its_shot() {
    let mut core = core_with_cup();
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[4, 5], 20);
    let mut f = sample(50);
    f[17] = 4;
    core.on_notification(Source::De1ShotSample, &f, 500);
    core.de1_link_lost();
    core.on_notification(Source::De1State, &[4, 5], 3_000);
    let _ = core.request_machine_state(MachineState::Idle);
    core.on_notification(Source::De1ShotSample, &f, 3_100);
    // The same shot. Its stop is still owed when the link drops again.
    core.de1_link_lost();
    core.on_notification(Source::De1State, &[4, 5], 30_000);
    f[17] = 1;
    let o = core.on_notification(Source::De1ShotSample, &f, 30_100);
    assert!(o.commands.contains(&Command::CancelStop));
    assert!(state_writes(&core.on_tick(33_000)).is_empty());
}

/// Steam heats again in the middle: a person's Stop from before the drop is
/// still sent when it comes back heating.
#[test]
fn a_stop_on_steam_that_flowed_survives_a_return_heating() {
    let mut core = CremaCore::new();
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[5, 7], 1_000);
    let _ = core.request_machine_state(MachineState::Idle);
    core.de1_link_lost();
    let out = core.on_notification(Source::De1State, &[5, 1], 6_000);
    assert!(!out.commands.contains(&Command::CancelStop));
    let sent: usize = (6_100..9_000)
        .step_by(100)
        .map(|t| state_writes(&core.on_tick(t)).len())
        .sum();
    assert!(sent > 0, "sent on the new link");
}

/// Outage evidence (`DESIGN.md` §3.3): an espresso shot coming back on a lower
/// frame is a new shot begun during the outage. It starts unseen, with no
/// tare and no weight stop, and a queued stop is cancelled.
#[test]
fn a_lower_frame_on_return_is_a_new_shot_begun_unseen() {
    let mut core = core_with_cup();
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[4, 5], 20);
    let mut f = sample(100);
    f[17] = 4;
    core.on_notification(Source::De1ShotSample, &f, 500);
    core.de1_link_lost();
    core.on_notification(Source::De1State, &[4, 5], 10_000);
    let mut f = sample(200);
    f[17] = 1;
    let o = core.on_notification(Source::De1ShotSample, &f, 10_100);
    assert!(o.commands.contains(&Command::CancelStop));
    assert!(
        o.events
            .iter()
            .any(|e| matches!(e, Event::ShotCompleted { .. }))
    );
    assert!(o.events.contains(&Event::ShotStarted));
    assert_eq!(tares(&o), 0);
    assert_eq!(core.weight_stop_blocked_by(), Some("began-unseen"));
}

/// The same after an outage's split: the shot begun during the outage has
/// flowed, so its own Heating after it is the next shot, seen from its start.
#[test]
fn heating_after_an_outage_split_is_a_new_shot() {
    let mut core = core_with_cup();
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[4, 5], 20);
    let mut f = sample(100);
    f[17] = 4;
    core.on_notification(Source::De1ShotSample, &f, 500);
    core.de1_link_lost();
    core.on_notification(Source::De1State, &[4, 5], 10_000);
    let mut f = sample(200);
    f[17] = 1;
    let o = core.on_notification(Source::De1ShotSample, &f, 10_100);
    assert!(o.events.contains(&Event::ShotStarted), "split");
    let o = core.on_notification(Source::De1State, &[4, 1], 12_000);
    assert!(o.events.contains(&Event::ShotStarted), "a new shot");
    assert_ne!(core.weight_stop_blocked_by(), Some("began-unseen"));
}

/// Outage evidence compares frames within one shot. A shot heard on frame 4,
/// then a new one heard from Heating (flow can't go backwards, so a new
/// session), then an outage before any sample of the new shot: the first
/// sample back, on frame 0, is the new shot carrying on, not one begun during
/// the outage. Its seen session, auto-stop and weight stop stand.
#[test]
fn a_replaced_shot_forgets_the_old_shots_frame() {
    let mut core = core_with_cup();
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[4, 5], 20);
    let mut f = sample(100);
    f[17] = 4;
    core.on_notification(Source::De1ShotSample, &f, 500);
    core.on_notification(Source::De1State, &[4, 1], 1_000);
    core.on_notification(Source::De1State, &[4, 5], 2_000);
    let started = core
        .auto_stop_view()
        .expect("the new shot's auto-stop")
        .started;
    core.de1_link_lost();
    core.on_notification(Source::De1State, &[4, 5], 8_000);
    let mut f = sample(200);
    f[17] = 0;
    let o = core.on_notification(Source::De1ShotSample, &f, 8_100);
    assert!(!o.commands.contains(&Command::CancelStop));
    assert!(!o.events.contains(&Event::ShotStarted), "the same shot");
    assert_ne!(core.weight_stop_blocked_by(), Some("began-unseen"));
    assert_eq!(core.auto_stop_view().map(|v| v.started), Some(started));
}

/// #427 (the model's check that a new session starts fresh): an espresso
/// on frame 2, then the link drops and the
/// shot ends. The link comes back with its states lost, so a hot-water pour is
/// heard only as samples, on frame 0, and the user's Stop lands on it. The
/// link drops again and a new espresso runs. The hot water's samples came
/// before any state on their link, so they never lowered the frame: the new
/// shot's first sample back, on frame 0, is lower than frame 2, and it's a new
/// shot, with no poured volume and its own auto-stop clock. The Stop was owed
/// on samples whose flow can't be told, so it carries over and goes out
/// (REVIEW-433 B1: the same inputs can be a shot B the user stopped).
#[test]
fn samples_before_a_links_first_state_never_lower_the_frame_before_the_drop() {
    let mut core = CremaCore::new();
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[4, 5], 20);
    let mut f = sample(0);
    f[17] = 2;
    for t in (100..20_000u64).step_by(250) {
        f[0..2].copy_from_slice(&((t / 8) as u16).to_be_bytes());
        core.on_notification(Source::De1ShotSample, &f, t);
    }
    assert!(core.pour_ml() > 10.0, "the shot poured");
    core.de1_link_lost();
    // Back, with its `Idle` and `HotWater` reports lost: frame-0 samples only.
    let mut f = sample(0);
    f[17] = 0;
    for t in (21_700..24_400u64).step_by(250) {
        f[0..2].copy_from_slice(&((t / 8) as u16).to_be_bytes());
        core.on_notification(Source::De1ShotSample, &f, t);
        if t == 21_700 {
            core.request_machine_state(MachineState::Idle);
        }
    }
    core.de1_link_lost();
    // A new espresso, begun during the second drop.
    core.on_notification(Source::De1State, &[4, 5], 31_000);
    f[0..2].copy_from_slice(&((31_100u64 / 8) as u16).to_be_bytes());
    let o = core.on_notification(Source::De1ShotSample, &f, 31_100);
    assert_eq!(state_writes(&o), vec![2], "the owed Stop goes out");
    assert!(
        !o.commands.contains(&Command::CancelStop),
        "{:?}",
        o.commands
    );
    assert!(o.events.contains(&Event::ShotStarted), "a new shot");
    assert_eq!(core.pour_ml(), 0.0);
    assert_eq!(
        core.auto_stop_view().map(|v| v.started),
        Some(Duration::from_millis(31_100))
    );
    let mut later = vec![];
    for at in (31_350..40_000u64).step_by(250) {
        later.extend(state_writes(&core.on_tick(at)));
        f[0..2].copy_from_slice(&((at / 8) as u16).to_be_bytes());
        later.extend(state_writes(&core.on_notification(
            Source::De1ShotSample,
            &f,
            at + 1,
        )));
    }
    assert!(!later.is_empty(), "retried while the machine flows");
}

/// A seen shot on frame 2 with a scale and a 36 g target, on a link that stays
/// up: the samples to `until`, and the time after the last.
fn shot_heard_to_frame_2(core: &mut CremaCore, until: u64) -> u64 {
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[4, 1], 20);
    core.on_notification(Source::De1State, &[4, 5], 1_000);
    let mut f = sample(0);
    f[17] = 2;
    let mut t = 1_100;
    while t < until {
        f[0..2].copy_from_slice(&((t / 8) as u16).to_be_bytes());
        core.on_notification(Source::De1ShotSample, &f, t);
        t += 250;
    }
    t
}

fn frame_0(t: u64) -> [u8; 19] {
    let mut f = sample((t / 8) as u16);
    f[17] = 0;
    f
}

/// REVIEW-433 gap (2): a shot's `Idle` and the next shot's pre-flow reports
/// are lost on a link that stays up, so the next shot is heard as the first's
/// samples. Its first sample, on a lower frame, opens its own session: flow
/// can't go backwards. It starts Unseen, with no pour, its own auto-stop
/// clock, no tare and no weight stop from the old shot's zero.
#[test]
fn a_lower_frame_on_a_live_link_is_a_new_session() {
    let mut core = core_with_cup();
    let t = shot_heard_to_frame_2(&mut core, 20_000);
    assert!(core.pour_ml() > 10.0, "the first shot poured");
    let at = t + 5_000;
    let o = core.on_notification(Source::De1ShotSample, &frame_0(at), at);
    assert!(o.events.contains(&Event::ShotStarted), "a new shot");
    assert!(
        o.events
            .iter()
            .any(|e| matches!(e, Event::ShotCompleted { .. }))
    );
    assert_eq!(core.pour_ml(), 0.0);
    assert_eq!(
        core.auto_stop_view().map(|v| v.started),
        Some(Duration::from_millis(at))
    );
    assert_eq!(core.weight_stop_blocked_by(), Some("began-unseen"));
    assert_eq!(tares(&o), 0);
    assert!(state_writes(&o).is_empty(), "{:?}", o.commands);
}

/// The session a live split opens has flowed: the lower frame was a flow the
/// states missed. So a pre-flow espresso state heard after it is a new shot
/// from its start, as after any flow, and inherits none of the split
/// session's pour or auto-stop clock (the model's seed 6: hot water heard as
/// espresso samples, then the next espresso's Heating).
#[test]
fn heating_after_a_live_split_is_a_new_shot() {
    let mut core = core_with_cup();
    let t = shot_heard_to_frame_2(&mut core, 20_000);
    let mut at = t + 5_000;
    core.on_notification(Source::De1ShotSample, &frame_0(at), at);
    for _ in 0..20 {
        at += 250;
        core.on_notification(Source::De1ShotSample, &frame_0(at), at);
    }
    assert!(core.pour_ml() > 1.0, "the split session poured");
    let at = at + 1_000;
    let o = core.on_notification(Source::De1State, &[4, 1], at);
    assert!(o.events.contains(&Event::ShotStarted), "a new shot");
    assert_eq!(core.pour_ml(), 0.0);
    assert_ne!(core.weight_stop_blocked_by(), Some("began-unseen"));
}

/// The same frame, or a higher one, is the same shot.
#[test]
fn the_same_or_a_higher_frame_on_a_live_link_is_the_same_shot() {
    let mut core = core_with_cup();
    let t = shot_heard_to_frame_2(&mut core, 20_000);
    let started = core.auto_stop_view().map(|v| v.started);
    let mut f = sample((t / 8) as u16);
    f[17] = 2;
    let o = core.on_notification(Source::De1ShotSample, &f, t);
    f[17] = 3;
    f[0..2].copy_from_slice(&(((t + 250) / 8) as u16).to_be_bytes());
    let o2 = core.on_notification(Source::De1ShotSample, &f, t + 250);
    assert!(!o.events.contains(&Event::ShotStarted));
    assert!(!o2.events.contains(&Event::ShotStarted));
    assert_eq!(core.auto_stop_view().map(|v| v.started), started);
    assert_ne!(core.weight_stop_blocked_by(), Some("began-unseen"));
}

/// The DE1 reports the last shot's frame until flow begins on frame 0 (the
/// capture: frame 3 in FinalHeating, 0 at Preinfusion). A heating sample on
/// an old frame is not the shot's, so the first flow on frame 0 is the same
/// shot: seen, with its weight stop.
#[test]
fn the_last_shots_frame_in_heating_is_not_this_shots() {
    let mut core = core_with_cup();
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[4, 2], 20);
    let mut f = sample(100);
    f[17] = 3;
    core.on_notification(Source::De1ShotSample, &f, 500);
    core.on_notification(Source::De1State, &[4, 4], 1_000);
    f[17] = 0;
    f[0..2].copy_from_slice(&200u16.to_be_bytes());
    let o = core.on_notification(Source::De1ShotSample, &f, 1_100);
    assert!(!o.events.contains(&Event::ShotStarted), "the same shot");
    assert_ne!(core.weight_stop_blocked_by(), Some("began-unseen"));
}

/// The same across a drop in heating: the return in flow, on frame 1, is
/// compared with no frame, not the last shot's 3, so it's the same shot.
#[test]
fn a_drop_in_heating_compares_no_frame_from_the_last_shot() {
    let mut core = core_with_cup();
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[4, 2], 20);
    let mut f = sample(100);
    f[17] = 3;
    core.on_notification(Source::De1ShotSample, &f, 500);
    core.de1_link_lost();
    core.on_notification(Source::De1State, &[4, 5], 8_000);
    f[17] = 1;
    f[0..2].copy_from_slice(&1_000u16.to_be_bytes());
    let o = core.on_notification(Source::De1ShotSample, &f, 8_100);
    assert!(
        !o.commands.contains(&Command::CancelStop),
        "{:?}",
        o.commands
    );
    assert!(!o.events.contains(&Event::ShotStarted), "the same shot");
}

/// The split never drops a stop (§3.3): the user's Stop owed on the old shot,
/// unanswered, may be meant for whatever runs now. It carries into the new
/// session, nothing cancels it, and it goes out on the retry clock.
#[test]
fn a_stop_owed_across_a_live_lower_frame_carries_over() {
    let mut core = CremaCore::new();
    let t = shot_heard_to_frame_2(&mut core, 20_000);
    let o = core.request_machine_state(MachineState::Idle);
    assert_eq!(state_writes(&o), vec![2], "the user's Stop");
    let at = t + 300;
    let o = core.on_notification(Source::De1ShotSample, &frame_0(at), at);
    assert!(o.events.contains(&Event::ShotStarted), "a new session");
    assert!(
        !o.commands.contains(&Command::CancelStop),
        "{:?}",
        o.commands
    );
    assert_eq!(core.pour_ml(), 0.0);
    let mut later = vec![];
    for at in (at + 250..at + 3_000).step_by(250) {
        later.extend(state_writes(&core.on_tick(at)));
        later.extend(state_writes(&core.on_notification(
            Source::De1ShotSample,
            &frame_0(at),
            at + 1,
        )));
    }
    assert!(!later.is_empty(), "the owed Stop is retried");
}

/// No sample within a second of the return: unsure. With nothing owed, weight
/// is refused; time and volume go on.
#[test]
fn no_sample_after_a_return_refuses_weight() {
    let mut core = core_with_cup();
    core.set_max_shot_duration(Some(60.0));
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[4, 5], 20);
    core.de1_link_lost();
    core.on_notification(Source::De1State, &[4, 5], 3_000);
    core.on_tick(4_000);
    assert_eq!(core.weight_stop_blocked_by(), Some("began-unseen"));
    assert_eq!(core.stop_targets_projection().1.max_time, Some(60.0));
}

/// Unsure with a stop owed: the stop is kept, sent at once, and raised.
#[test]
fn an_owed_stop_after_a_long_outage_is_sent_and_raised() {
    let mut core = CremaCore::new();
    core.set_max_shot_duration(Some(2.0));
    core.on_notification(Source::De1State, &[2, 0], 0);
    core.on_notification(Source::De1State, &[4, 5], 0);
    core.on_notification(Source::De1ShotSample, &sample(10), 100);
    let o = core.on_notification(Source::De1ShotSample, &sample(300), 2_200);
    assert_eq!(
        state_writes(&o),
        [MachineState::Idle as u8],
        "the time stop"
    );
    core.de1_link_lost();
    core.on_notification(Source::De1State, &[4, 5], 2_300 + 90_000);
    let o = core.on_notification(Source::De1ShotSample, &sample(400), 2_400 + 90_000);
    assert_eq!(state_writes(&o), [MachineState::Idle as u8]);
    assert!(
        o.events
            .iter()
            .any(|e| matches!(e, Event::StopRetried { attempt: 4, .. })),
        "the send is attempt 4"
    );
    assert!(
        !o.events
            .iter()
            .any(|e| matches!(e, Event::StopNotHonoured { .. })),
        "it hasn't failed yet"
    );
    // Still flowing a second later: attempt 5 raises it.
    let o = core.on_notification(Source::De1ShotSample, &sample(500), 3_500 + 90_000);
    assert!(
        o.events
            .iter()
            .any(|e| matches!(e, Event::StopNotHonoured { .. }))
    );
}

/// Retries are held while the evidence is out: none before the first sample.
#[test]
fn no_retry_goes_out_before_the_return_is_settled() {
    let mut core = CremaCore::new();
    core.set_max_shot_duration(Some(2.0));
    core.on_notification(Source::De1State, &[2, 0], 0);
    core.on_notification(Source::De1State, &[4, 5], 0);
    core.on_notification(Source::De1ShotSample, &sample(10), 100);
    core.on_notification(Source::De1ShotSample, &sample(300), 2_200);
    core.de1_link_lost();
    let o = core.on_notification(Source::De1State, &[4, 5], 9_000);
    assert!(state_writes(&o).is_empty());
    let o = core.on_tick(9_500);
    assert!(state_writes(&o).is_empty(), "held for the frame");
    let o = core.on_notification(Source::De1ShotSample, &sample(400), 9_600);
    assert_eq!(
        state_writes(&o),
        [MachineState::Idle as u8],
        "the same shot: at once"
    );
}

/// A shot that winds down honours its stop: no retry in `Ending`, where the
/// old enforcer kept writing until the state left Espresso.
#[test]
fn ending_honours_the_stop() {
    let mut core = CremaCore::new();
    core.set_max_shot_duration(Some(2.0));
    core.on_notification(Source::De1State, &[2, 0], 0);
    core.on_notification(Source::De1State, &[4, 5], 0);
    core.on_notification(Source::De1ShotSample, &sample(10), 100);
    core.on_notification(Source::De1ShotSample, &sample(300), 2_200);
    let o = core.on_notification(Source::De1State, &[4, 6], 2_500);
    assert!(o.commands.contains(&Command::CancelStop));
    let mut writes = vec![];
    for i in 1..20u64 {
        let o = core.on_notification(
            Source::De1ShotSample,
            &sample(400 + i as u16),
            2_500 + i * 250,
        );
        writes.extend(state_writes(&o));
    }
    assert!(writes.is_empty(), "{writes:?}");
}

/// Honoured, then flowing again (`Ending` back to `Pouring`): owed again, at
/// once. Not in steam, where a person at the machine resumes a paused steam.
#[test]
fn flowing_after_an_honoured_stop_owes_it_again_except_in_steam() {
    let mut core = CremaCore::new();
    core.set_max_shot_duration(Some(2.0));
    core.on_notification(Source::De1State, &[2, 0], 0);
    core.on_notification(Source::De1State, &[4, 5], 0);
    core.on_notification(Source::De1ShotSample, &sample(10), 100);
    core.on_notification(Source::De1ShotSample, &sample(300), 2_200);
    core.on_notification(Source::De1State, &[4, 6], 2_500);
    let o = core.on_notification(Source::De1State, &[4, 5], 2_700);
    assert_eq!(state_writes(&o), [MachineState::Idle as u8]);

    let mut core = CremaCore::new();
    core.on_notification(Source::De1State, &[2, 0], 0);
    core.on_notification(Source::De1State, &[5, 7], 100);
    let o = core.request_machine_state(MachineState::Idle);
    assert_eq!(state_writes(&o), [MachineState::Idle as u8]);
    core.on_notification(Source::De1State, &[5, 18], 500);
    let o = core.on_notification(Source::De1State, &[5, 7], 900);
    assert!(state_writes(&o).is_empty(), "steam resumed at the machine");
    let o = core.on_tick(5_000);
    assert!(state_writes(&o).is_empty());
}

/// The second tap of two-tap steam: one write while it winds down, no
/// retries.
#[test]
fn a_tap_while_steam_winds_down_is_one_write() {
    let mut core = CremaCore::new();
    core.on_notification(Source::De1State, &[2, 0], 0);
    core.on_notification(Source::De1State, &[5, 7], 100);
    core.request_machine_state(MachineState::Idle);
    core.on_notification(Source::De1State, &[5, 20], 300);
    let o = core.request_machine_state(MachineState::Idle);
    assert_eq!(state_writes(&o), [MachineState::Idle as u8]);
    let mut writes = vec![];
    for t in (400..10_000).step_by(500) {
        writes.extend(state_writes(&core.on_tick(t)));
    }
    assert!(writes.is_empty(), "{writes:?}");
}

/// Review: a lost state report after the machine stopped. Past attempt 30,
/// a write needs two samples at flow since the last write, so a lost report
/// can't mean Idle every second for ever. From attempt 5 each retry reads the
/// state back, and the alert fires once.
#[test]
fn past_thirty_attempts_a_retry_needs_proof_of_flow() {
    let mut core = CremaCore::new();
    core.set_max_shot_duration(Some(2.0));
    core.on_notification(Source::De1State, &[2, 0], 0);
    core.on_notification(Source::De1State, &[4, 5], 0);
    core.on_notification(Source::De1ShotSample, &sample(10), 100);
    core.on_notification(Source::De1ShotSample, &sample(300), 2_200);
    let mut writes = 0;
    let mut reads = 0;
    let mut alerts = 0;
    let mut t = 2_200;
    for _ in 0..60 {
        t += 1_000;
        let o = core.on_tick(t);
        writes += state_writes(&o).len();
        reads += o
            .commands
            .iter()
            .filter(|c| **c == Command::ReadState)
            .count();
        alerts += o
            .events
            .iter()
            .filter(|e| matches!(e, Event::StopNotHonoured { .. }))
            .count();
    }
    assert_eq!(writes, 30, "on the clock, then stop");
    assert_eq!(reads, 26, "from attempt 5");
    assert_eq!(alerts, 1);
    // Two samples at flow prove water still runs: one more write.
    let mut idle = sample(500);
    idle[4..6].copy_from_slice(&0u16.to_be_bytes());
    for i in 0..3u64 {
        core.on_notification(Source::De1ShotSample, &idle, t + 100 + i * 100);
    }
    assert!(
        state_writes(&core.on_tick(t + 2_000)).is_empty(),
        "no flow, no write"
    );
    let one = core.on_notification(Source::De1ShotSample, &sample(600), t + 2_100);
    assert!(state_writes(&one).is_empty(), "one sample isn't proof");
    let two = core.on_notification(Source::De1ShotSample, &sample(610), t + 2_200);
    assert_eq!(state_writes(&two).len(), 1, "the second is");
    assert!(
        state_writes(&core.on_tick(t + 3_000)).is_empty(),
        "and the proof is spent"
    );
}

/// A mirror never owes a stop: a leg firing is shown, nothing is written.
#[test]
fn a_mirror_never_owes_a_stop() {
    let mut core = CremaCore::new();
    core.set_read_only(true);
    core.set_max_shot_duration(Some(2.0));
    core.on_notification(Source::De1State, &[2, 0], 0);
    core.on_notification(Source::De1State, &[4, 5], 0);
    core.on_notification(Source::De1ShotSample, &sample(10), 100);
    let o = core.on_notification(Source::De1ShotSample, &sample(300), 2_200);
    assert!(
        o.events
            .iter()
            .any(|e| matches!(e, Event::StopTriggered { .. }))
    );
    assert!(o.commands.is_empty());
    assert_eq!(core.stop_state(), Some(de1_domain::stop::StopState::Armed));
}

/// Review: a pour first seen mid-flow never skips a step: the reading is the
/// cup, not the step's yield. PR 5 lists this, but it has to land with the
/// removed tare, or an untared cup would skip at once.
#[test]
fn review_unseen_pour_sends_no_skip_to_next() {
    let mut core = CremaCore::new();
    core.connect_scale("BOOKOO_SC", &[]);
    let mut p = de1_domain::cold_maintenance_profile();
    p.steps[0].weight = Some(3.0);
    let s = p.steps[0].clone();
    p.steps.push(s.clone());
    p.steps.push(s);
    p.steps[1].weight = None;
    p.steps[2].weight = None;
    core.set_active_profile(Some(&p));
    core.on_notification(Source::De1State, &[4, 5], 0);
    let mut skips = 0;
    for i in 0..10u64 {
        let t = 100 + i * 100;
        let mut f = sample(100 + i as u16 * 12);
        f[17] = 0;
        core.on_notification(Source::De1ShotSample, &f, t);
        let o = core.on_notification(Source::ScaleWeight, &bookoo(20.0), t + 1);
        skips += state_writes(&o).iter().filter(|b| **b == 14).count();
    }
    assert_eq!(skips, 0);
}

/// Steam: a Stop the machine ignores is retried every 2 s, not every second
/// (an extra Idle can end a two-tap steam early), and steam never counts as
/// winding down.
#[test]
fn an_ignored_steam_stop_is_retried_every_two_seconds() {
    let mut core = CremaCore::new();
    core.on_notification(Source::De1State, &[2, 0], 0);
    core.on_notification(Source::De1State, &[5, 7], 100);
    core.request_machine_state(MachineState::Idle);
    let mut writes = vec![];
    for t in (200..10_200).step_by(100) {
        // The machine keeps steaming and says so.
        let o = core.on_notification(Source::De1State, &[5, 7], t);
        writes.extend(state_writes(&o).into_iter().map(|_| t));
        let o = core.on_tick(t);
        writes.extend(state_writes(&o).into_iter().map(|_| t));
    }
    assert_eq!(writes.len(), 5, "{writes:?}");
    assert!(
        writes.windows(2).all(|w| w[1] - w[0] >= 2_000),
        "{writes:?}"
    );
}

/// A pre-flow state on return is a new pour: flow can't go backwards. The old
/// shot completes with its record, the new one starts and is tared, and a
/// queued stop is cancelled.
#[test]
fn a_pre_flow_state_on_return_is_a_new_shot() {
    let mut core = core_with_cup();
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[4, 5], 20);
    core.on_notification(Source::De1ShotSample, &sample(100), 200);
    core.de1_link_lost();
    core.on_notification(Source::ScaleWeight, &bookoo(20.0), 59_900);
    let o = core.on_notification(Source::De1State, &[4, 2], 60_000);
    assert!(o.commands.contains(&Command::CancelStop));
    assert!(
        o.events
            .iter()
            .any(|e| matches!(e, Event::ShotCompleted { .. }))
    );
    assert!(o.events.contains(&Event::ShotStarted));
    assert_eq!(core.weight_stop_blocked_by(), None, "seen from its start");
}

/// Review of #373, must-fix 1: the machine honours a weight stop, but its
/// `Ending` and `Idle` reports are lost. The user starts a new shot 4 s later.
/// Its pre-flow report is a new session, on the same link: no `Stop` is sent
/// at it, then or later, and the queued one is cancelled.
#[test]
fn a_new_shot_after_a_lost_idle_report_is_never_stopped() {
    let mut core = CremaCore::new();
    core.set_max_shot_duration(Some(18.5));
    core.on_notification(Source::De1State, &[2, 0], 0);
    core.on_notification(Source::De1State, &[4, 5], 0);
    let mut t = 0;
    while state_writes(&core.on_notification(Source::De1ShotSample, &sample((t / 8) as u16), t))
        .is_empty()
    {
        t += 200;
        assert!(t < 30_000, "the time stop");
    }
    // `[4,6]` and `[2,0]` are lost; the next report is the new shot's.
    let o = core.on_notification(Source::De1State, &[4, 2], t + 4_000);
    assert!(state_writes(&o).is_empty(), "{:?}", o.commands);
    assert!(o.commands.contains(&Command::CancelStop));
    let mut later = vec![];
    for i in 1..60u64 {
        let at = t + 4_000 + i * 250;
        later.extend(state_writes(&core.on_tick(at)));
        later.extend(state_writes(&core.on_notification(
            Source::De1ShotSample,
            &sample((at / 8) as u16),
            at + 1,
        )));
    }
    assert!(later.is_empty(), "{later:?}");
}

/// Review of #373: a leg firing while a return is still being judged writes
/// nothing until the check settles, at most a second.
#[test]
fn a_leg_firing_during_an_outage_check_waits_for_it() {
    let mut core = core_with_cup();
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[4, 5], 20);
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 50);
    core.on_notification(Source::De1ShotSample, &sample(10), 100);
    core.de1_link_lost();
    // The scale reports on through the outage, the cup filling: a gap before
    // the gate would make the shot blind (#753 step 2).
    for (i, t) in (500..=5_500u64).step_by(500).enumerate() {
        core.on_notification(Source::ScaleWeight, &bookoo(i as f32 * 3.3), t);
    }
    core.on_notification(Source::De1State, &[4, 5], 5_500);
    // Past the target, before any sample is back: the weight leg fires.
    let mut held = vec![];
    for (i, g) in [36.0, 39.0, 42.0, 45.0].into_iter().enumerate() {
        let o = core.on_notification(Source::ScaleWeight, &bookoo(g), 5_600 + i as u64 * 100);
        held.extend(state_writes(&o));
    }
    assert!(core.stop_in_hand(), "owed");
    assert!(held.is_empty(), "held: {held:?}");
    let o = core.on_notification(Source::De1ShotSample, &sample(500), 6_100);
    assert_eq!(
        state_writes(&o),
        [MachineState::Idle as u8],
        "the same shot: sent"
    );
}

/// Review of #373: the flush outage bound is the flush timeout the core wrote.
#[test]
fn a_flush_outage_is_judged_on_the_written_flush_timeout() {
    let run = |timeout: Option<u64>| {
        let mut core = CremaCore::new();
        if let Some(s) = timeout {
            core.set_flush_timeout(Duration::from_secs(s));
        }
        core.on_notification(Source::De1State, &[2, 0], 0);
        core.on_notification(Source::De1State, &[15, 5], 100);
        core.request_machine_state(MachineState::Idle);
        core.de1_link_lost();
        let o = core.on_notification(Source::De1State, &[15, 5], 20_000);
        o.events.iter().find_map(|e| match e {
            Event::StopRetried { attempt, .. } => Some(*attempt),
            _ => None,
        })
    };
    assert_eq!(run(Some(10)), Some(4), "past a 10 s timeout: unsure");
    assert_eq!(
        run(None),
        Some(1),
        "within the 60 s default: the same flush"
    );
}

/// The outage evidence rests on the sample's time alone: one at or past the
/// 1 s wait is too late to settle it, as the clock would have been.
#[test]
fn a_sample_at_the_wait_is_too_late_to_settle_a_return() {
    let mut core = core_with_cup();
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[4, 5], 20);
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 50);
    core.on_notification(Source::De1ShotSample, &sample(10), 100);
    core.de1_link_lost();
    core.on_notification(Source::De1State, &[4, 5], 3_000);
    core.on_notification(Source::De1ShotSample, &sample(400), 4_000);
    assert_eq!(core.weight_stop_blocked_by(), Some("began-unseen"));
    // Just inside the wait it settles as the same shot.
    let mut core = core_with_cup();
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[4, 5], 20);
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 50);
    core.on_notification(Source::De1ShotSample, &sample(10), 100);
    core.de1_link_lost();
    core.on_notification(Source::De1State, &[4, 5], 3_000);
    core.on_notification(Source::De1ShotSample, &sample(400), 3_999);
    assert_ne!(core.weight_stop_blocked_by(), Some("began-unseen"));
}

/// A heating sample as both captures show them: water through the group at
/// 0 bar, still on the last shot's frame.
fn heating_sample(core: &mut CremaCore, t: u64, frame: u8) {
    core.on_notification(Source::ScaleWeight, &bookoo(20.0), t.saturating_sub(5));
    let mut f = sample((t / 8) as u16);
    f[17] = frame;
    f[2] = 0;
    f[3] = 0;
    core.on_notification(Source::De1ShotSample, &f, t);
}

/// The shot's first flow sample, on frame 0, with a fresh reading before it.
fn first_flow_sample(core: &mut CremaCore, t: u64) -> CoreOutput {
    core.on_notification(Source::ScaleWeight, &bookoo(20.0), t.saturating_sub(5));
    let mut f = sample((t / 8) as u16);
    f[17] = 0;
    core.on_notification(Source::De1ShotSample, &f, t)
}

/// REVIEW-438 P1: a firmware names a pre-flow moment with a byte this app
/// doesn't know (§3.3 plans for one that "turns out to be more heating").
/// Unknown isn't pre-flow, but its 0-bar samples on the last shot's frame
/// aren't in flow, so they never enter the frame memory: the real flow on
/// frame 0 is the same shot, with its weight stop.
#[test]
fn heating_on_an_unknown_substate_never_splits_the_shot_at_its_first_flow() {
    let mut core = core_with_cup();
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[4, 1], 20);
    core.on_notification(Source::De1State, &[4, 21], 500);
    for t in (600..3_000u64).step_by(250) {
        heating_sample(&mut core, t, 3);
    }
    core.on_notification(Source::De1State, &[4, 5], 3_000);
    let o = first_flow_sample(&mut core, 3_050);
    assert!(!o.events.contains(&Event::ShotStarted), "the same shot");
    assert_ne!(core.weight_stop_blocked_by(), Some("began-unseen"));
}

/// REVIEW-438 P2: one heating sample on the last shot's frame delivered just
/// after the flow state (the captures show the reverse order, 30 and 48 ms
/// apart). At 0 bar it isn't in flow, so the shot doesn't split.
#[test]
fn a_heating_sample_after_the_flow_state_never_splits_the_shot() {
    let mut core = core_with_cup();
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[4, 1], 20);
    core.on_notification(Source::De1State, &[4, 2], 500);
    heating_sample(&mut core, 900, 4);
    core.on_notification(Source::De1State, &[4, 5], 1_000);
    heating_sample(&mut core, 1_010, 4);
    let o = first_flow_sample(&mut core, 1_200);
    assert!(!o.events.contains(&Event::ShotStarted), "the same shot");
    assert_ne!(core.weight_stop_blocked_by(), Some("began-unseen"));
}

/// A shot sample at `flow` ml/s.
fn flow_sample(t: u16, flow: f32) -> [u8; 19] {
    let mut s = sample(t);
    s[4..6].copy_from_slice(&((flow * 4096.0) as u16).to_be_bytes());
    s
}

/// The `ReadState`s in an output.
fn reads(o: &CoreOutput) -> usize {
    o.commands
        .iter()
        .filter(|c| **c == Command::ReadState)
        .count()
}

/// #769: the DE1 streams samples in Idle too, at no flow. A flowing
/// espresso's samples at no flow for 5 s ask the machine its state, and
/// again every 10 s while they stay so. An Espresso answer (a bloom, a long
/// pause) changes nothing; an Idle answer closes the shot whose end the
/// lost reports hid.
#[test]
fn a_flowing_shot_gone_quiet_reads_the_state_back() {
    let mut core = core_with_cup();
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[4, 5], 20);
    let mut asked = vec![];
    let mut t = 200;
    while t <= 4_000 {
        let o = core.on_notification(Source::De1ShotSample, &flow_sample(1, 2.0), t);
        assert_eq!(reads(&o), 0, "flowing");
        t += 200;
    }
    while t <= 30_000 {
        let o = core.on_notification(Source::De1ShotSample, &flow_sample(1, 0.0), t);
        if reads(&o) > 0 {
            asked.push(t);
            core.on_notification(Source::De1State, &[4, 5], t + 50);
        }
        t += 200;
    }
    assert_eq!(asked, [9_200, 19_200, 29_200], "5 s in, then every 10 s");
    assert!(core.session.is_some(), "an Espresso answer keeps the shot");
    // The pour resumes, then goes quiet for good: Idle answers.
    core.on_notification(Source::De1ShotSample, &flow_sample(1, 2.0), 30_200);
    let mut t = 30_400;
    loop {
        let o = core.on_notification(Source::De1ShotSample, &flow_sample(1, 0.0), t);
        if reads(&o) > 0 {
            break;
        }
        t += 200;
        assert!(t < 40_000, "a read");
    }
    assert_eq!(t, 35_400);
    core.on_notification(Source::De1State, &[2, 0], t + 50);
    assert!(core.session.is_none(), "an Idle answer closes it");
    let o = core.on_notification(Source::De1ShotSample, &flow_sample(1, 0.0), 50_000);
    assert_eq!(reads(&o), 0, "nothing open to ask about");
}

/// A mirror never asks: the hub reads its own machine.
#[test]
fn a_mirror_never_reads_the_state_back() {
    let mut core = core_with_cup();
    core.set_read_only(true);
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[4, 5], 20);
    core.on_notification(Source::De1ShotSample, &flow_sample(1, 2.0), 200);
    for t in (400..30_000).step_by(200) {
        let o = core.on_notification(Source::De1ShotSample, &flow_sample(1, 0.0), t);
        assert_eq!(reads(&o), 0, "at {t}");
    }
}

/// A shot whose pour hasn't begun asks nothing: a long preheat or
/// preinfusion heard pre-flow is the machine's to time.
#[test]
fn a_shot_still_pre_flow_asks_nothing() {
    let mut core = core_with_cup();
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[4, 2], 20);
    for t in (200..30_000).step_by(200) {
        let o = core.on_notification(Source::De1ShotSample, &flow_sample(1, 0.0), t);
        assert_eq!(reads(&o), 0, "at {t}");
    }
}

/// #769: the DE1 link drops before first flow, and the pour begins during
/// the outage. The coffee landing on a tared cup is no cup put down in
/// preheat: no pre-flow tare fires until a pre-flow state is heard again,
/// and the cup keeps its zero.
#[test]
fn an_outage_before_first_flow_holds_the_pre_flow_tares() {
    let mut core = core_with_cup();
    core.on_notification(Source::De1State, &[2, 0], 10);
    let mut sent = tares(&core.on_notification(Source::De1State, &[4, 2], 100));
    for (i, t) in (200..1_400).step_by(100).enumerate() {
        let g = if i < 4 { 20.0 } else { 0.0 };
        sent += tares(&core.on_notification(Source::ScaleWeight, &bookoo(g), t));
    }
    assert_eq!(sent, 1, "the shot-start tare, landed");
    core.de1_link_lost();
    let mut sent = 0;
    for (i, t) in (2_000..12_000).step_by(100).enumerate() {
        let g = (i as f32 * 0.2).max(0.0);
        sent += tares(&core.on_notification(Source::ScaleWeight, &bookoo(g), t));
    }
    sent += tares(&core.on_notification(Source::De1State, &[4, 5], 12_000));
    assert_eq!(sent, 0, "the pour's coffee is never tared");
    assert_eq!(core.weight_stop_blocked_by(), None);
}

/// #769: a shot-start tare still waiting (the cell never settled) when the
/// link drops isn't sent into the pour heard after it: the cup may hold
/// coffee already. Never tared, the session refuses weight, as a flow first
/// seen mid-pour does (#317).
#[test]
fn a_shot_start_tare_still_waiting_isnt_sent_into_a_pour_heard_after_an_outage() {
    let mut core = core_with_cup();
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[4, 2], 100);
    for (i, t) in (200..1_000).step_by(100).enumerate() {
        let g = if i % 2 == 0 { 20.0 } else { 23.0 };
        core.on_notification(Source::ScaleWeight, &bookoo(g), t);
    }
    assert!(core.auto_tare_pending, "a ringing cell: the tare waits");
    core.de1_link_lost();
    let mut sent = tares(&core.on_notification(Source::De1State, &[4, 5], 9_000));
    sent += tares(&core.on_notification(Source::De1ShotSample, &flow_sample(1, 2.0), 9_100));
    sent += tares(&core.on_notification(Source::ScaleWeight, &bookoo(30.0), 9_200));
    assert_eq!(sent, 0);
    assert!(!core.auto_tare_pending);
    // The scale was quiet across first flow too: blind for the session
    // (#753 step 2), which outranks the tare never sent.
    assert_eq!(core.weight_stop_blocked_by(), Some("scale-lost"));
}

/// The same outage with a pre-flow state heard on the new link: the machine
/// hadn't begun to pour, and the waiting tare fires as it always did.
#[test]
fn a_pre_flow_state_after_the_outage_lets_the_tare_fire() {
    let mut core = core_with_cup();
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[4, 2], 100);
    for (i, t) in (200..1_000).step_by(100).enumerate() {
        let g = if i % 2 == 0 { 20.0 } else { 23.0 };
        core.on_notification(Source::ScaleWeight, &bookoo(g), t);
    }
    core.de1_link_lost();
    core.on_notification(Source::De1State, &[4, 2], 9_000);
    let mut sent = 0;
    for t in (9_100..10_000).step_by(100) {
        sent += tares(&core.on_notification(Source::ScaleWeight, &bookoo(20.0), t));
    }
    assert_eq!(sent, 1, "settled, pre-flow, heard");
}

/// X82: a Stop pressed while the machine heats is still owed after a drop
/// that finds it heating, so the shot it cancelled can't start to pour.
#[test]
fn a_stop_pressed_while_heating_survives_a_reconnect_still_heating() {
    for (name, state) in [("espresso", 4), ("steam", 5), ("hot water", 6)] {
        let mut core = CremaCore::new();
        core.on_notification(Source::De1State, &[2, 0], 10);
        core.on_notification(Source::De1State, &[state, 1], 1_000);
        let _ = core.request_machine_state(MachineState::Idle);
        core.de1_link_lost();
        let mut out = core.on_notification(Source::De1State, &[state, 1], 6_000);
        assert!(
            !out.commands.contains(&Command::CancelStop),
            "{name}: the stop isn't called off"
        );
        let mut stops = state_writes(&out);
        for t in (6_100..8_500).step_by(100) {
            out = core.on_tick(t);
            stops.extend(state_writes(&out));
        }
        assert!(!stops.is_empty(), "{name}: sent on the new link");
        // Winding down honours it.
        core.on_notification(Source::De1State, &[2, 0], 9_000);
        assert!(core.session.is_none(), "{name}");
        assert!(state_writes(&core.on_tick(12_000)).is_empty(), "{name}");
    }
}

/// An espresso that flowed and heats again on return is a new shot: the old
/// shot's stop isn't sent to it.
#[test]
fn a_stop_owed_by_a_shot_that_flowed_is_not_sent_to_the_next_ones_heating() {
    let mut core = CremaCore::new();
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[4, 1], 1_000);
    core.on_notification(Source::De1State, &[4, 4], 3_000);
    let _ = core.request_machine_state(MachineState::Idle);
    core.de1_link_lost();
    let out = core.on_notification(Source::De1State, &[4, 1], 6_000);
    assert!(out.commands.contains(&Command::CancelStop));
    for t in (6_100..10_000).step_by(100) {
        assert!(state_writes(&core.on_tick(t)).is_empty(), "at {t}");
    }
}
