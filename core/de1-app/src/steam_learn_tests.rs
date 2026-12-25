//! "Learn from my stops" (#848, A10): only the user's own early end of milk
//! they weighed adds a point, and steaming that milk again takes it back.

use super::*;

/// [`ready`] with the switch on, a wall clock, and 142 g weighed: 32 s.
fn learning() -> CremaCore {
    let mut core = ready();
    core.set_wall_clock(0, 1_700_000_000_000);
    core.set_steam_learn_from_stops(true);
    let _ = weigh(&mut core, 142.0, 1_000);
    core
}

fn learned(core: &CremaCore) -> Vec<CalibrationPoint> {
    let points = core.steam_calibration().points;
    points
        .into_iter()
        .filter(|p| p.source == CalibrationSource::Learned)
        .collect()
}

/// Steam flows from `at` for `ms`, then the user's Stop, the DE1 Idle with it.
fn stopped(core: &mut CremaCore, at: u64, ms: u64) -> CoreOutput {
    let _ = state(core, 5, 7, at);
    let _ = core.on_tick(at + ms);
    let _ = core.request_machine_state(de1_protocol::MachineState::Idle);
    state(core, 2, 0, at + ms)
}

/// The same, ended at the machine.
fn ended(core: &mut CremaCore, at: u64, ms: u64) -> CoreOutput {
    let _ = state(core, 5, 7, at);
    state(core, 2, 0, at + ms)
}

#[test]
fn the_users_early_stop_adds_a_learned_point() {
    let mut core = learning();
    let out = stopped(&mut core, 10_000, 27_000);
    let points = learned(&core);
    assert_eq!(points.len(), 1);
    let p = &points[0];
    assert_eq!((p.flow_ml_s, p.seconds, p.finish_c), (1.5, 27.0, 60.0));
    assert!((p.milk_g - 142.0).abs() < 0.5);
    assert_eq!(p.at_ms, 1_700_000_037_000);
    let saved = |e: &&Event| **e == Event::SteamCalibrationChanged;
    assert_eq!(out.events.iter().filter(saved).count(), 1);

    // At a quarter, 200 g's 45 s becomes 43.6 s: 142 g steams for 31 s.
    let out = weigh(&mut core, 142.0, 60_000);
    assert_eq!(timeouts(&out), [31.0]);
    // Deleted in the list, the time is the old one.
    let _ = core.remove_steam_calibration_point(p.at_ms);
    assert!(learned(&core).is_empty());
    assert_eq!(core.steam_from_milk_view().applied_s, Some(32.0));
}

#[test]
fn five_seconds_less_teaches_the_time_it_steamed() {
    let mut core = learning();
    let _ = state(&mut core, 5, 7, 10_000);
    let _ = core.on_tick(20_000);
    let _ = core.steam_stop_sooner();
    let _ = core.on_tick(37_000);
    let _ = state(&mut core, 2, 0, 37_400);
    let points = learned(&core);
    assert_eq!(points.len(), 1);
    assert!((points[0].seconds - 27.4).abs() < 0.01);
}

#[test]
fn off_at_first_and_off_keeps_what_was_learned() {
    let mut core = ready();
    core.set_wall_clock(0, 1_700_000_000_000);
    let _ = weigh(&mut core, 142.0, 1_000);
    let _ = stopped(&mut core, 10_000, 27_000);
    assert!(learned(&core).is_empty());

    let mut core = learning();
    let _ = stopped(&mut core, 10_000, 27_000);
    core.set_steam_learn_from_stops(false);
    let _ = weigh(&mut core, 142.0, 60_000);
    let _ = stopped(&mut core, 70_000, 26_000);
    assert_eq!(learned(&core).len(), 1);
}

/// The DE1 says only that the steam ended. It was the user only at a group
/// head, well before the timer, with the DE1 going Idle.
#[test]
fn an_end_at_the_machine_teaches_only_where_it_was_the_user() {
    for (ghc, ms, idle, teaches) in [
        (Some(3), 25_000, true, true),
        // The timer, or too close to tell.
        (Some(3), 32_000, true, false),
        (Some(3), 29_500, true, false),
        // Out of water.
        (Some(3), 25_000, false, false),
        // No group head to tap, or not read yet.
        (Some(0), 25_000, true, false),
        (None, 25_000, true, false),
    ] {
        let mut core = learning();
        core.set_ghc_info_for_test(ghc);
        if idle {
            let _ = ended(&mut core, 10_000, ms);
        } else {
            let _ = state(&mut core, 5, 7, 10_000);
            let _ = state(&mut core, 17, 0, 10_000 + ms);
        }
        assert_eq!(learned(&core).len(), usize::from(teaches), "{ghc:?} {ms}");
    }
}

/// A Stop that came as the timer ran out, or that a group-head DE1 ignored
/// until then, was no early end; nor was one whose timer isn't known.
#[test]
fn a_stop_at_the_timer_or_with_none_known_teaches_nothing() {
    let mut core = learning();
    let _ = stopped(&mut core, 10_000, 31_500);
    assert!(learned(&core).is_empty());

    let mut core = learning();
    core.steam_timeout_on_de1 = None;
    let _ = stopped(&mut core, 10_000, 27_000);
    assert!(learned(&core).is_empty());
}

#[test]
fn unweighed_stale_or_too_little_milk_teaches_nothing() {
    let mut core = ready();
    core.set_wall_clock(0, 1_700_000_000_000);
    core.set_steam_learn_from_stops(true);
    let _ = stopped(&mut core, 10_000, 27_000);
    assert!(learned(&core).is_empty());

    let mut core = learning();
    let _ = hold(&mut core, 0.0, 6_000, 8_000);
    let _ = stopped(&mut core, 400_000, 27_000);
    assert!(learned(&core).is_empty());

    let mut core = ready();
    core.set_wall_clock(0, 1_700_000_000_000);
    core.set_steam_learn_from_stops(true);
    let _ = weigh(&mut core, 30.0, 1_000);
    let _ = stopped(&mut core, 10_000, 27_000);
    assert!(learned(&core).is_empty());
}

#[test]
fn a_calibration_steam_teaches_nothing() {
    let mut core = learning();
    let mut open = core.set_steam_calibrating(true);
    report(&mut core, &mut open, true);
    let _ = stopped(&mut core, 10_000, 27_000);
    assert!(learned(&core).is_empty());

    // The sheet opened while it steamed: the user saves that one there.
    let mut core = learning();
    let _ = state(&mut core, 5, 7, 10_000);
    let _ = core.set_steam_calibrating(true);
    let _ = core.on_tick(37_000);
    let _ = core.request_machine_state(de1_protocol::MachineState::Idle);
    let _ = state(&mut core, 2, 0, 37_000);
    assert!(learned(&core).is_empty());
}

#[test]
fn a_steam_across_a_dropped_link_teaches_nothing() {
    let mut core = learning();
    let _ = state(&mut core, 5, 7, 10_000);
    let _ = core.de1_link_lost();
    core.link.settled = true;
    core.steam_timeout_on_de1 = Some(60);
    let _ = mmr(&mut core, MmrRegister::SerialNumber, SERIAL, 12_000);
    let _ = state(&mut core, 5, 7, 15_000);
    let _ = core.request_machine_state(de1_protocol::MachineState::Idle);
    let out = state(&mut core, 2, 0, 37_000);
    assert_eq!(stop_records(&out).len(), 1);
    assert!(learned(&core).is_empty());
}

/// The usual order: purge the wand, steam, purge it. Only the milk's steam
/// teaches.
#[test]
fn purging_the_wand_is_not_steaming_the_milk() {
    let mut core = learning();
    let _ = stopped(&mut core, 8_000, 3_000);
    assert!(learned(&core).is_empty());
    let _ = stopped(&mut core, 15_000, 27_000);
    let _ = stopped(&mut core, 50_000, 3_000);
    assert_eq!(learned(&core).len(), 1);
    assert_eq!(learned(&core)[0].seconds, 27.0);
}

/// Stopped, looked at, and steamed on: the first stop wasn't the finish.
#[test]
fn steaming_the_same_milk_again_takes_the_point_back() {
    let mut core = learning();
    let _ = stopped(&mut core, 10_000, 20_000);
    assert_eq!(learned(&core).len(), 1);
    let out = stopped(&mut core, 40_000, 17_000);
    assert!(learned(&core).is_empty());
    assert!(out.events.contains(&Event::SteamCalibrationChanged));
    // Nor does a third. New milk teaches again.
    let _ = stopped(&mut core, 70_000, 18_000);
    assert!(learned(&core).is_empty());
    let _ = weigh(&mut core, 142.0, 100_000);
    let _ = stopped(&mut core, 110_000, 27_000);
    assert_eq!(learned(&core).len(), 1);

    // So does "Top up 5 s", however little of it ran.
    let mut top_up = core.steam_top_up();
    report(&mut core, &mut top_up, true);
    let _ = stopped(&mut core, 150_000, 4_000);
    assert!(learned(&core).is_empty());
}

/// A false start, or more steam for a jug put back on the scale: 10 s isn't
/// what 142 g takes.
#[test]
fn a_stop_under_half_the_usual_time_teaches_nothing() {
    let mut core = learning();
    let _ = stopped(&mut core, 10_000, 10_000);
    assert!(learned(&core).is_empty());
}

/// A quarter weighs against something: a point the user made at that flow.
/// Not with no calibration, between two calibrated flows, or where only
/// learned points are left. 1.46 ml/s is 1.5 to the stepper.
#[test]
fn only_a_flow_the_user_calibrated_learns() {
    use CalibrationSource::{Guided, Learned, Typed};
    for (points, teaches) in [
        (&[][..], false),
        (&[(1.2, Guided), (2.0, Guided)][..], false),
        (&[(1.5, Learned)][..], false),
        (&[(1.2, Guided), (1.5, Learned)][..], false),
        (&[(1.5, Typed)][..], true),
        (&[(1.46, Guided)][..], true),
    ] {
        let mut core = learning();
        for (at_ms, &(flow_ml_s, source)) in (2..).zip(points) {
            let p = CalibrationPoint {
                flow_ml_s,
                at_ms,
                source,
                ..point()
            };
            let mut added = core.add_steam_calibration_point(p).unwrap();
            report(&mut core, &mut added, true);
        }
        let mut removed = core.remove_steam_calibration_point(1);
        report(&mut core, &mut removed, true);
        assert!(core.known_steam_timeout().is_some());
        let before = core.steam_calibration().points.len();
        let _ = stopped(&mut core, 10_000, 27_000);
        let added = core.steam_calibration().points.len() - before;
        assert_eq!(added, usize::from(teaches), "{points:?}");
    }
}

/// The flow changed while it steamed: the time belongs to neither.
#[test]
fn a_flow_changed_mid_steam_teaches_nothing() {
    let mut core = learning();
    let _ = state(&mut core, 5, 7, 10_000);
    let _ = core.set_steam_flow(2.0);
    let _ = core.on_tick(37_000);
    let _ = core.request_machine_state(de1_protocol::MachineState::Idle);
    let _ = state(&mut core, 2, 0, 37_000);
    assert!(learned(&core).is_empty());
}

/// A full calibration drops its oldest learned point, never the user's own;
/// one with only those takes no more.
#[test]
fn a_full_calibration_drops_the_oldest_learned_point() {
    let fill = |source| {
        let mut core = learning();
        for i in 1..64 {
            let p = CalibrationPoint {
                at_ms: 1 + i,
                source,
                ..point()
            };
            core.add_steam_calibration_point(p).unwrap();
        }
        let _ = stopped(&mut core, 10_000, 27_000);
        core
    };
    let core = fill(CalibrationSource::Learned);
    let points = core.steam_calibration().points;
    assert_eq!(points.len(), 64);
    assert_eq!((points[0].at_ms, points[1].at_ms), (1, 3));
    assert_eq!(points[63].seconds, 27.0);
    assert!(learned(&fill(CalibrationSource::Typed)).is_empty());
}

/// A point is deleted by its time, so a stop with no wall clock gives none.
#[test]
fn a_stop_with_no_wall_clock_teaches_nothing() {
    let mut core = ready();
    core.set_steam_learn_from_stops(true);
    let _ = weigh(&mut core, 142.0, 1_000);
    let out = stopped(&mut core, 10_000, 27_000);
    assert_eq!(stop_records(&out)[0].at_ms, 0);
    assert!(learned(&core).is_empty());
}
