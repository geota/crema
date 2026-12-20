use super::*;
use crate::pull_run::tests_support::Rng;

const TARGET: f32 = 60.0;

/// Generation 0 of `source`.
fn bind(source: ProbeSource) -> ProbeBinding {
    ProbeBinding {
        source,
        generation: 0,
    }
}

/// The steam ended by the machine, honouring Crema's stop.
const HONOURED: StopOutcome = StopOutcome {
    end: SteamEnd::Machine {
        before_backstop: true,
    },
    stop_acknowledged: true,
};

fn ended(end: SteamEnd) -> StopOutcome {
    StopOutcome {
        end,
        stop_acknowledged: true,
    }
}

/// Feeds `c` from the session's own binding; a value outside the valid range
/// never gets past `MilkReading::new`.
fn rd(stop: &mut MilkStop, c: f32, at_ms: u64) -> Option<MilkStopFire> {
    let probe = stop.cfg.probe.unwrap_or(bind(ProbeSource::DecentTemp));
    stop.on_reading(probe, MilkReading::new(c)?, at_ms)
}

fn cfg(
    source: Option<ProbeSource>,
    lead_ms: u64,
    confirmed: bool,
    verified: bool,
) -> MilkStopConfig {
    MilkStopConfig {
        target: MilkTarget::new(TARGET),
        probe: source.map(bind),
        firmware_confirmed: confirmed,
        lead: Duration::from_millis(lead_ms),
        app_stop_verified: verified,
    }
}

/// A BLE thermometer on the app path with `lead_ms`.
fn ble(lead_ms: u64) -> MilkStop {
    MilkStop::new(cfg(Some(ProbeSource::DecentTemp), lead_ms, false, true))
}

/// The Bengle wired probe on the app path (no confirmed firmware target).
fn bengle_app() -> MilkStop {
    MilkStop::new(cfg(Some(ProbeSource::BengleWired), 0, false, true))
}

/// The Bengle wired probe on the firmware path.
fn bengle_firmware() -> MilkStop {
    MilkStop::new(cfg(Some(ProbeSource::BengleWired), 0, true, true))
}

#[allow(clippy::cast_precision_loss, reason = "test times are small")]
fn secs(t_ms: u64) -> f32 {
    t_ms as f32 / 1000.0
}

/// `start + rate × t`.
fn ramp(start: f32, rate: f32) -> impl Fn(u64) -> f32 {
    move |t| start + rate * secs(t)
}

/// Flows from 0 and feeds `f(t)` every `step` ms up to `until`. The first
/// fire and its time.
fn run(
    stop: &mut MilkStop,
    step: u64,
    until: u64,
    f: impl Fn(u64) -> f32,
) -> Option<(MilkStopFire, u64)> {
    stop.set_flowing(true, 0);
    feed(stop, 0, step, until, f)
}

fn feed(
    stop: &mut MilkStop,
    from: u64,
    step: u64,
    until: u64,
    f: impl Fn(u64) -> f32,
) -> Option<(MilkStopFire, u64)> {
    let mut t = from;
    while t <= until {
        if let Some(k) = rd(stop, f(t), t) {
            return Some((k, t));
        }
        t += step;
    }
    None
}

// ---------------------------------------------------------------------------
// Path choice: decaid's firmware-or-app truth table
// (`steam_sequencer_test.dart:291-345`, `useFwAutonomousStop`) plus Crema's
// read-back and GHC rows (spec §3.2, §3.3, P7).
// ---------------------------------------------------------------------------

#[test]
fn path_truth_table() {
    use MilkStopPath::{App, Firmware, ObserveOnly, Off};
    use ProbeSource::{BengleWired, DecentTemp, Meater};
    type Row = (Option<ProbeSource>, Option<f32>, bool, bool, MilkStopPath);
    let rows: &[Row] = &[
        // No probe, or no usable target: the timer.
        (None, Some(60.0), true, true, Off),
        (Some(BengleWired), None, true, true, Off),
        (Some(BengleWired), Some(0.0), true, true, Off),
        (Some(BengleWired), Some(-5.0), true, true, Off),
        (Some(BengleWired), Some(f32::NAN), true, true, Off),
        (Some(DecentTemp), Some(f32::INFINITY), false, true, Off),
        // A Bengle with its probe and a confirmed target: the firmware,
        // whether or not the app stop is verified.
        (Some(BengleWired), Some(60.0), true, true, Firmware),
        (Some(BengleWired), Some(60.0), true, false, Firmware),
        // Not confirmed: the app, or observe-only where the app stop is
        // unverified (GHC).
        (Some(BengleWired), Some(60.0), false, true, App),
        (Some(BengleWired), Some(60.0), false, false, ObserveOnly),
        // BLE thermometers never take the firmware path.
        (Some(DecentTemp), Some(60.0), true, true, App),
        (Some(Meater), Some(60.0), false, true, App),
        (Some(Meater), Some(60.0), false, false, ObserveOnly),
    ];
    for &(source, target_c, confirmed, verified, want) in rows {
        let c = MilkStopConfig {
            target: target_c.and_then(MilkTarget::new),
            probe: source.map(bind),
            firmware_confirmed: confirmed,
            lead: Duration::ZERO,
            app_stop_verified: verified,
        };
        assert_eq!(choose_path(&c), want, "{c:?}");
    }
}

// ---------------------------------------------------------------------------
// Ported from decaid (`steam_sequencer_test.dart:613-690`)
// ---------------------------------------------------------------------------

#[test]
fn no_sensor_means_no_stop() {
    let mut stop = MilkStop::new(cfg(None, 0, false, true));
    assert_eq!(stop.state(0), MilkStopState::Off);
    assert_eq!(run(&mut stop, 500, 60_000, ramp(20.0, 2.0)), None);
    assert_eq!(stop.state(60_000), MilkStopState::Off);
}

#[test]
fn an_app_stop_fires_when_the_reading_crosses_the_target() {
    let mut stop = bengle_app();
    // 60 °C at 20.0 s; the next reading (61 °C at 20.5 s) confirms it.
    assert_eq!(
        run(&mut stop, 500, 60_000, ramp(20.0, 2.0)),
        Some((MilkStopFire::Probe, 20_500))
    );
    assert_eq!(
        stop.state(20_500),
        MilkStopState::Fired(MilkStopFire::Probe)
    );
}

#[test]
fn the_firmware_path_stands_down_at_the_target() {
    let mut stop = bengle_firmware();
    // Climbs through 60 °C to 61.5 °C: the firmware's stop, not the app's.
    assert_eq!(run(&mut stop, 500, 41_500, ramp(20.0, 1.0)), None);
    assert_eq!(stop.state(41_500), MilkStopState::Armed);
}

// ---------------------------------------------------------------------------
// The stop rule
// ---------------------------------------------------------------------------

#[test]
fn the_firmware_backup_fires_at_target_plus_two_held_one_second() {
    let mut stop = bengle_firmware();
    // 62 °C at 42.0 s; held at or above it until 43.0 s.
    assert_eq!(
        run(&mut stop, 500, 60_000, ramp(20.0, 1.0)),
        Some((MilkStopFire::ProbeBackup, 43_000))
    );
}

#[test]
fn the_firmware_backup_needs_the_whole_second() {
    let mut stop = bengle_firmware();
    stop.set_flowing(true, 0);
    feed(&mut stop, 0, 500, 10_000, ramp(30.0, 1.0));
    // At 62 °C for 0.9 s, then back under: no backup.
    assert_eq!(rd(&mut stop, 62.0, 10_100), None);
    assert_eq!(rd(&mut stop, 62.5, 10_600), None);
    assert_eq!(rd(&mut stop, 62.8, 11_000), None);
    assert_eq!(rd(&mut stop, 61.0, 11_200), None);
    assert_eq!(rd(&mut stop, 62.0, 11_700), None);
    assert_eq!(stop.state(11_700), MilkStopState::Armed);
}

#[test]
fn the_lead_moves_the_stop_ahead_by_rate_times_lead() {
    let mut stop = ble(1_000);
    // 2 °C/s with a 1 s lead stops at 58 °C: the reading at 19.0 s is 58 °C
    // and 19.25 s confirms it.
    assert_eq!(
        run(&mut stop, 250, 60_000, ramp(20.0, 2.0)),
        Some((MilkStopFire::Probe, 19_250))
    );
    let rate = stop.rate_c_per_s().unwrap();
    assert!((rate - 2.0).abs() < 1e-3, "{rate}");
}

#[test]
fn the_projection_is_capped_at_three_degrees() {
    let mut stop = ble(3_000);
    // 2 °C/s × 3 s would be 6 °C; the cap holds it to 3 °C, so it stops at
    // 57 °C (18.5 s, confirmed at 18.75 s), not at 54 °C.
    assert_eq!(
        run(&mut stop, 250, 60_000, ramp(20.0, 2.0)),
        Some((MilkStopFire::Probe, 18_750))
    );
}

#[test]
fn a_fall_projects_nothing() {
    let mut stop = ble(3_000);
    stop.set_flowing(true, 0);
    feed(&mut stop, 0, 250, 1_000, |t| 50.0 - secs(t));
    assert!(stop.rate_c_per_s().unwrap() < 0.0);
    assert!(stop.projection_c().abs() < f32::EPSILON);
}

#[test]
fn it_fires_once() {
    let mut stop = bengle_app();
    assert!(run(&mut stop, 500, 60_000, ramp(20.0, 2.0)).is_some());
    for t in 0..20 {
        assert_eq!(rd(&mut stop, 70.0, 21_000 + t * 500), None);
    }
}

#[test]
fn a_ghc_machine_gets_a_cue_not_a_stop() {
    let mut stop = MilkStop::new(cfg(Some(ProbeSource::Meater), 1_000, false, false));
    assert_eq!(stop.path(), MilkStopPath::ObserveOnly);
    let fired = run(&mut stop, 500, 60_000, ramp(20.0, 2.0));
    assert_eq!(fired.map(|f| f.0), Some(MilkStopFire::Cue));
    // The firmware path's backup is a cue there too.
    let mut fw = MilkStop::new(cfg(Some(ProbeSource::BengleWired), 0, true, false));
    let fired = run(&mut fw, 500, 60_000, ramp(20.0, 2.0));
    assert_eq!(fired.map(|f| f.0), Some(MilkStopFire::Cue));
}

// ---------------------------------------------------------------------------
// Arming (spec §3.2)
// ---------------------------------------------------------------------------

#[test]
fn nothing_fires_in_the_first_four_seconds_of_flow() {
    let mut stop = bengle_app();
    // 60 °C at 2.5 s; the stop waits for 4 s of flow.
    assert_eq!(
        run(&mut stop, 250, 10_000, ramp(50.0, 4.0)),
        Some((MilkStopFire::Probe, 4_000))
    );
}

#[test]
fn the_settle_counts_flowing_time_only() {
    let mut stop = bengle_app();
    stop.set_flowing(true, 0);
    assert_eq!(feed(&mut stop, 0, 250, 1_750, |_| 40.0), None);
    stop.set_flowing(false, 2_000);
    // Paused 2 s to 5 s; flowing again, the probe already over the target.
    assert_eq!(feed(&mut stop, 2_000, 250, 4_750, |_| 65.0), None);
    stop.set_flowing(true, 5_000);
    assert_eq!(
        stop.state(5_000),
        MilkStopState::Waiting(MilkStopWait::Settling)
    );
    // 2 s flowed before the pause, so 4 s comes at 7 s.
    assert_eq!(
        feed(&mut stop, 5_000, 250, 10_000, |_| 65.0),
        Some((MilkStopFire::Probe, 7_000))
    );
}

#[test]
fn nothing_fires_while_steam_is_not_flowing() {
    let mut stop = bengle_app();
    stop.set_flowing(true, 0);
    feed(&mut stop, 0, 250, 5_000, |_| 40.0);
    stop.set_flowing(false, 5_000);
    assert_eq!(feed(&mut stop, 5_250, 250, 9_000, |_| 70.0), None);
    assert_eq!(
        stop.state(9_000),
        MilkStopState::Waiting(MilkStopWait::NotFlowing)
    );
}

#[test]
fn a_hot_probe_does_not_stop_until_it_has_read_cold_milk() {
    let mut stop = bengle_app();
    // Still at 65 °C from the last jug.
    assert_eq!(run(&mut stop, 500, 20_000, |_| 65.0), None);
    assert_eq!(
        stop.state(20_000),
        MilkStopState::Waiting(MilkStopWait::ProbeHot)
    );
    // Into cold milk at 20 s, then heating at 2 °C/s from 10 °C.
    let fired = feed(&mut stop, 20_500, 500, 60_000, |t| {
        10.0 + 2.0 * secs(t - 20_500)
    });
    // 60 °C at 45.5 s, confirmed at 46.0 s.
    assert_eq!(fired, Some((MilkStopFire::Probe, 46_000)));
}

#[test]
fn one_low_reading_does_not_arm_a_hot_probe() {
    let mut stop = bengle_app();
    let fired = run(&mut stop, 500, 30_000, |t| {
        if t == 10_000 { 20.0 } else { 65.0 }
    });
    assert_eq!(fired, None);
    assert_eq!(
        stop.state(30_000),
        MilkStopState::Waiting(MilkStopWait::ProbeHot)
    );
}

// ---------------------------------------------------------------------------
// Spikes and noise
// ---------------------------------------------------------------------------

#[test]
fn one_spiky_reading_does_not_stop() {
    let mut stop = bengle_app();
    // A 90 °C spike at 20 s (true 40 °C); the real crossing is at 40 s.
    let fired = run(&mut stop, 500, 60_000, |t| {
        if t == 20_000 { 90.0 } else { 20.0 + secs(t) }
    });
    assert_eq!(fired, Some((MilkStopFire::Probe, 40_500)));
}

#[test]
fn one_low_spike_does_not_disarm() {
    let mut stop = bengle_app();
    let fired = run(&mut stop, 500, 60_000, |t| {
        if t == 30_000 { 5.0 } else { 20.0 + secs(t) }
    });
    assert_eq!(fired, Some((MilkStopFire::Probe, 40_500)));
}

#[test]
fn readings_whose_time_does_not_move_forward_are_dropped() {
    let mut stop = bengle_app();
    stop.set_flowing(true, 0);
    assert_eq!(rd(&mut stop, 40.0, 1_000), None);
    // Out of order, and the same instant again.
    assert_eq!(rd(&mut stop, 99.0, 900), None);
    assert_eq!(rd(&mut stop, 99.0, 1_000), None);
    assert_eq!(stop.dropped_readings(), 2);
    assert!((stop.latest_c().unwrap() - 40.0).abs() < f32::EPSILON);
}

// ---------------------------------------------------------------------------
// Staleness and the fit reset (spec §3.4, pyDE1 `big_gap`)
// ---------------------------------------------------------------------------

#[test]
fn a_stale_reading_does_not_stop() {
    let mut stop = bengle_app();
    stop.set_flowing(true, 0);
    feed(&mut stop, 0, 250, 29_750, ramp(20.0, 1.0));
    // One reading over the target, unconfirmed, then silence.
    assert_eq!(rd(&mut stop, 61.0, 30_000), None);
    assert_eq!(stop.state(30_000), MilkStopState::Armed);
    // Fresh for 2.1 s, to the millisecond.
    assert_eq!(stop.state(32_100), MilkStopState::Armed);
    assert_eq!(
        stop.state(32_101),
        MilkStopState::Waiting(MilkStopWait::Stale)
    );
    // Back after the gap, over the target: it doesn't pair with the stale
    // 61 °C, so one reading alone doesn't stop …
    assert_eq!(rd(&mut stop, 61.0, 40_000), None);
    assert_eq!(
        stop.state(40_000),
        MilkStopState::Waiting(MilkStopWait::NoReading)
    );
    assert_eq!(stop.rate_c_per_s(), None, "the fit reset");
    // … a second fresh one does.
    assert_eq!(rd(&mut stop, 61.2, 40_250), Some(MilkStopFire::Probe));
}

#[test]
fn freshness_stretches_to_three_median_intervals() {
    let mut stop = MilkStop::new(cfg(Some(ProbeSource::Meater), 1_000, false, true));
    stop.set_flowing(true, 0);
    feed(&mut stop, 0, 1_000, 10_000, ramp(20.0, 1.0));
    // Readings every 1 s: fresh for 3 s, not 2.1 s.
    assert_eq!(stop.state(12_500), MilkStopState::Armed);
    assert_eq!(
        stop.state(13_001),
        MilkStopState::Waiting(MilkStopWait::Stale)
    );
}

#[test]
fn a_gap_over_two_point_one_seconds_resets_the_fit() {
    let mut stop = MilkStop::new(cfg(Some(ProbeSource::Meater), 1_000, false, true));
    stop.set_flowing(true, 0);
    feed(&mut stop, 0, 1_000, 10_000, ramp(20.0, 1.0));
    assert!(stop.rate_c_per_s().is_some());
    // 2.5 s later: still fresh enough to pair (3 × 1 s), but the fit restarts.
    assert_eq!(rd(&mut stop, 32.5, 12_500), None);
    assert_eq!(stop.rate_c_per_s(), None);
    assert_eq!(stop.state(12_500), MilkStopState::Armed);
}

// ---------------------------------------------------------------------------
// Disarming (spec §3.4, P4)
// ---------------------------------------------------------------------------

#[test]
fn a_falling_reading_disarms_for_the_session() {
    let mut stop = bengle_app();
    stop.set_flowing(true, 0);
    assert_eq!(feed(&mut stop, 0, 500, 30_000, ramp(20.0, 1.0)), None);
    // Lifted out at 30 s: falls 1 °C a reading.
    let fired = feed(&mut stop, 30_500, 500, 34_000, |t| {
        50.0 - 2.0 * secs(t - 30_000)
    });
    assert_eq!(fired, None);
    assert_eq!(
        stop.state(34_000),
        MilkStopState::Disarmed(MilkDisarmReason::ReadingDropped)
    );
    // Back in, climbing past the target: it stays disarmed.
    assert_eq!(feed(&mut stop, 34_500, 500, 60_000, ramp(40.0, 1.0)), None);
}

#[test]
fn a_lost_probe_disarms_and_leaves_the_timer() {
    let mut stop = ble(1_000);
    stop.set_flowing(true, 0);
    feed(&mut stop, 0, 500, 10_000, ramp(20.0, 2.0));
    stop.on_probe_lost(10_000);
    assert_eq!(
        stop.state(10_000),
        MilkStopState::Disarmed(MilkDisarmReason::ProbeLost)
    );
    // It reconnects and reads past the target: still the timer's stop.
    assert_eq!(feed(&mut stop, 10_500, 500, 60_000, ramp(20.0, 2.0)), None);
    stop.set_flowing(false, 60_000);
    let rec = stop
        .record(ended(SteamEnd::Machine {
            before_backstop: false,
        }))
        .unwrap();
    assert_eq!(rec.stop, MilkStopCause::Timer);
    let d = rec.disarmed.unwrap();
    assert_eq!(d.reason, MilkDisarmReason::ProbeLost);
    assert!((d.at_s - 10.0).abs() < 1e-3);
}

// ---------------------------------------------------------------------------
// Mid-session changes (spec §3.2, §3.3)
// ---------------------------------------------------------------------------

#[test]
fn a_target_change_mid_steam_moves_the_session_to_the_app_path() {
    let mut stop = bengle_firmware();
    stop.set_target(MilkTarget::new(55.0));
    assert_eq!(stop.path(), MilkStopPath::App);
    // 55 °C at 35 s, confirmed at 35.5 s.
    assert_eq!(
        run(&mut stop, 500, 60_000, ramp(20.0, 1.0)),
        Some((MilkStopFire::Probe, 35_500))
    );
    // After the stop, a change is ignored.
    stop.set_target(MilkTarget::new(70.0));
    assert_eq!(stop.target_c(), Some(55.0));
}

/// Nothing makes a running steam longer (X57): a higher target waits for the
/// next one, also by way of off.
#[test]
fn a_higher_target_never_reaches_the_running_steam() {
    let mut stop = bengle_firmware();
    stop.set_target(MilkTarget::new(70.0));
    assert_eq!(stop.target_c(), Some(TARGET));
    assert_eq!(stop.path(), MilkStopPath::Firmware, "nothing changed");
    stop.set_target(MilkTarget::new(50.0));
    stop.set_target(None);
    assert_eq!(stop.path(), MilkStopPath::Off);
    stop.set_target(MilkTarget::new(70.0));
    assert_eq!(stop.target_c(), Some(50.0));
    // One that began with no target takes the first it is given.
    let mut stop = MilkStop::new(MilkStopConfig {
        target: None,
        ..cfg(Some(ProbeSource::DecentTemp), 0, false, true)
    });
    stop.set_target(MilkTarget::new(70.0));
    assert_eq!(stop.target_c(), Some(70.0));
}

// ---------------------------------------------------------------------------
// −5 s with the probe in charge (spec §3.5, X57)
// ---------------------------------------------------------------------------

const FIVE: Duration = Duration::from_secs(5);

#[test]
fn five_seconds_less_lowers_the_target_by_what_the_milk_gains() {
    for mut stop in [bengle_app(), bengle_firmware()] {
        // 42 °C at 22 s, rising 1 °C/s: 60 °C would be at 40 s.
        assert_eq!(run(&mut stop, 500, 22_000, ramp(20.0, 1.0)), None);
        assert_eq!(stop.stop_sooner(FIVE, 22_100), None);
        assert!((stop.target_c().unwrap() - 55.0).abs() < 1e-3);
        let sooner = stop.sooner().unwrap();
        assert_eq!((sooner.seconds, sooner.than_c), (5.0, 60.0));
        // Another 5 s, from there.
        assert_eq!(stop.stop_sooner(FIVE, 22_200), None);
        let sooner = stop.sooner().unwrap();
        assert_eq!((sooner.seconds, sooner.than_c), (10.0, 60.0));
        let (fire, at) = feed(&mut stop, 22_500, 500, 60_000, ramp(20.0, 1.0)).unwrap();
        assert_eq!(fire, MilkStopFire::Probe, "Crema stops it, not the Bengle");
        assert!((30_000..=31_000).contains(&at), "{at}");
        stop.set_flowing(false, at + 500);
        feed(&mut stop, at + 500, 500, at + 3_000, ramp(20.0, 1.0));
        assert!((stop.record(HONOURED).unwrap().target_c.unwrap() - 50.0).abs() < 1e-3);
        assert_eq!(stop.lead_sample_s(HONOURED), None, "teaches no lead");
    }
}

/// Tapped before the rate is known, it counts once it is.
#[test]
fn five_seconds_less_waits_for_the_rate() {
    let mut stop = bengle_app();
    stop.set_flowing(true, 0);
    assert_eq!(stop.stop_sooner(FIVE, 100), None);
    assert_eq!(feed(&mut stop, 500, 500, 3_500, ramp(20.0, 1.0)), None);
    assert_eq!((stop.target_c(), stop.sooner()), (Some(TARGET), None));
    assert_eq!(feed(&mut stop, 4_000, 500, 4_500, ramp(20.0, 1.0)), None);
    assert!((stop.target_c().unwrap() - 55.0).abs() < 1e-3);
    // Milk that isn't warming gives no rate to go by: the target stays.
    let mut flat = bengle_app();
    assert_eq!(run(&mut flat, 500, 10_000, |_| 20.0), None);
    assert_eq!(flat.stop_sooner(FIVE, 10_100), None);
    assert_eq!(flat.target_c(), Some(TARGET));
}

#[test]
fn five_seconds_less_stops_now_when_the_milk_is_there() {
    let mut stop = bengle_app();
    assert_eq!(run(&mut stop, 500, 37_000, ramp(20.0, 1.0)), None);
    assert_eq!(stop.stop_sooner(FIVE, 37_100), Some(MilkStopFire::Probe));
    assert_eq!(stop.stop_sooner(FIVE, 37_200), None, "once");
}

/// A probe that froze still has a rise in its fit. Those readings no longer
/// say where the milk is, so the target waits for two that rise again.
#[test]
fn five_seconds_less_waits_while_the_readings_stand_still() {
    let mut stop = bengle_app();
    assert_eq!(run(&mut stop, 500, 10_000, ramp(5.0, 1.0)), None);
    for (c, at) in [
        (45.0, 10_500),
        (47.0, 11_000),
        (49.0, 11_500),
        (51.0, 12_000),
        (51.0, 12_500),
    ] {
        assert_eq!(rd(&mut stop, c, at), None);
    }
    assert!(stop.rate_c_per_s().unwrap() > 3.0);
    assert_eq!(stop.stop_sooner(FIVE, 12_600), None);
    for at in [13_000, 13_500] {
        assert_eq!(rd(&mut stop, 51.0, at), None, "still frozen");
    }
    assert_eq!((stop.target_c(), stop.sooner()), (Some(TARGET), None));
    // It reads again: the 5 s still owed come off.
    assert_eq!(rd(&mut stop, 52.0, 14_000), None);
    assert!(stop.target_c().unwrap() < TARGET);
    assert_eq!(stop.sooner().unwrap().seconds, 5.0);
}

/// A spike in the fit takes no more off than the fastest milk could gain.
#[test]
fn one_bad_rate_is_held_to_the_fastest_rise() {
    let mut stop = bengle_app();
    assert_eq!(run(&mut stop, 500, 10_000, ramp(5.0, 1.0)), None);
    assert_eq!(rd(&mut stop, 45.0, 10_500), None);
    assert!(stop.rate_c_per_s().unwrap() > MAX_RISE_C_PER_S);
    assert_eq!(stop.stop_sooner(FIVE, 10_600), None);
    assert_eq!(stop.target_c(), Some(TARGET - 5.0 * MAX_RISE_C_PER_S));
}

/// With no probe stop to move there is nothing to do.
#[test]
fn five_seconds_less_without_a_probe_stop_does_nothing() {
    let mut stop = ble(0);
    stop.set_flowing(true, 0);
    feed(&mut stop, 0, 500, 10_000, ramp(20.0, 1.0));
    stop.on_probe_lost(10_000);
    assert_eq!(stop.stop_sooner(FIVE, 10_100), None);
    assert_eq!(stop.target_c(), Some(TARGET));
    let mut off = ble(0);
    off.set_target(None);
    off.set_flowing(true, 0);
    assert_eq!(off.stop_sooner(FIVE, 100), None);
    off.set_target(MilkTarget::new(TARGET));
    feed(&mut off, 500, 500, 10_000, ramp(20.0, 1.0));
    assert_eq!(off.target_c(), Some(TARGET), "nothing was kept for later");
}

/// The yes taken back: a cue goes, a stop only when it was withdrawn.
#[test]
fn turning_off_ends_the_probe_stop() {
    for withdrawn in [true, false] {
        let mut stop = bengle_app();
        assert!(run(&mut stop, 500, 60_000, ramp(20.0, 1.0)).is_some());
        stop.turn_off(withdrawn);
        let state = match withdrawn {
            true => MilkStopState::Off,
            false => MilkStopState::Fired(MilkStopFire::Probe),
        };
        assert_eq!(stop.state(60_000), state);
    }
    let mut cue = MilkStop::new(cfg(Some(ProbeSource::DecentTemp), 0, false, false));
    assert!(run(&mut cue, 500, 60_000, ramp(20.0, 1.0)).is_some());
    cue.turn_off(false);
    assert_eq!(cue.state(60_000), MilkStopState::Off);
}

#[test]
fn a_probe_plugged_in_mid_steam_takes_the_app_path() {
    let mut c = cfg(None, 0, true, true);
    c.firmware_confirmed = true;
    let mut stop = MilkStop::new(c);
    assert_eq!(stop.path(), MilkStopPath::Off);
    stop.on_probe_attached(bind(ProbeSource::BengleWired), BENGLE_WIRED_LEAD);
    assert_eq!(stop.path(), MilkStopPath::App);
    assert_eq!(
        run(&mut stop, 500, 60_000, ramp(20.0, 2.0)),
        Some((MilkStopFire::Probe, 20_500))
    );
}

// ---------------------------------------------------------------------------
// The record and the lead sample (spec §3.6, P5, P6)
// ---------------------------------------------------------------------------

/// A BLE session with a 1 s lead that fired at 19.25 s; steam stops 0.5 s
/// later and the probe keeps rising to 25 s.
fn fired_ble_session(flow_end: u64) -> MilkStop {
    let mut stop = ble(1_000);
    assert_eq!(
        run(&mut stop, 250, 60_000, ramp(20.0, 2.0)),
        Some((MilkStopFire::Probe, 19_250))
    );
    stop.set_flowing(false, flow_end);
    feed(&mut stop, 19_500, 250, 32_000, |t| {
        20.0 + 2.0 * secs(t.min(25_000))
    });
    stop
}

#[test]
fn the_record_keeps_the_reading_at_the_stop_and_the_peak_after() {
    let stop = fired_ble_session(19_750);
    let rec = stop
        .record(ended(SteamEnd::Machine {
            before_backstop: true,
        }))
        .unwrap();
    assert_eq!(rec.source, ProbeSource::DecentTemp);
    assert_eq!(rec.path, MilkStopPath::App);
    assert_eq!(rec.stop, MilkStopCause::Probe);
    assert_eq!(rec.target_c, Some(60.0));
    assert!((rec.lead_s - 1.0).abs() < 1e-6);
    assert!((rec.reading_at_stop_c.unwrap() - 59.5).abs() < 1e-3);
    assert!((rec.peak_after_stop_c.unwrap() - 70.0).abs() < 1e-3);
    assert_eq!(rec.disarmed, None);
}

#[test]
fn the_reading_at_the_stop_is_interpolated() {
    let stop = fired_ble_session(19_850);
    // Between 59.5 °C (19.75 s) and 60.0 °C (20.0 s).
    let rec = stop.record(ended(SteamEnd::User)).unwrap();
    assert!((rec.reading_at_stop_c.unwrap() - 59.7).abs() < 1e-3);
}

#[test]
fn the_lead_sample_is_lead_plus_overshoot_over_rate() {
    // 1 s + (59.5 − 60) / 2 °C/s = 0.75 s.
    let s = fired_ble_session(19_750).lead_sample_s(HONOURED).unwrap();
    assert!((s - 0.75).abs() < 1e-3, "{s}");
}

#[test]
fn a_slow_honour_teaches_nothing() {
    assert_eq!(fired_ble_session(25_000).lead_sample_s(HONOURED), None);
}

#[test]
fn only_app_stops_teach_the_lead() {
    let mut cue = MilkStop::new(cfg(Some(ProbeSource::DecentTemp), 1_000, false, false));
    assert!(run(&mut cue, 250, 60_000, ramp(20.0, 2.0)).is_some());
    cue.set_flowing(false, 19_750);
    feed(&mut cue, 19_500, 250, 22_000, ramp(20.0, 2.0));
    assert_eq!(cue.lead_sample_s(HONOURED), None);

    let mut fw = bengle_firmware();
    assert!(run(&mut fw, 250, 60_000, ramp(20.0, 2.0)).is_some());
    fw.set_flowing(false, 21_500);
    feed(&mut fw, 21_250, 250, 24_000, ramp(20.0, 2.0));
    assert_eq!(fw.lead_sample_s(HONOURED), None);
}

#[test]
fn a_slow_rise_teaches_nothing() {
    let mut stop = ble(1_000);
    // 0.4 °C/s, under the learning floor.
    let fired = run(&mut stop, 250, 200_000, ramp(20.0, 0.4));
    let (_, at) = fired.unwrap();
    stop.set_flowing(false, at + 250);
    feed(&mut stop, at + 250, 250, at + 3_000, ramp(20.0, 0.4));
    assert_eq!(stop.lead_sample_s(HONOURED), None);
}

#[test]
fn a_session_that_ends_by_itself_on_the_firmware_path_is_inferred_firmware() {
    let end = |stop_at_c: f32, before_backstop: bool| {
        let mut stop = bengle_firmware();
        stop.set_flowing(true, 0);
        // 1 °C/s from 20 °C, so `stop_at_c` is reached at (stop_at_c − 20) s.
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a small positive test time"
        )]
        let at = ((stop_at_c - 20.0) * 1000.0) as u64;
        feed(&mut stop, 0, 250, at, ramp(20.0, 1.0));
        stop.set_flowing(false, at);
        stop.record(ended(SteamEnd::Machine { before_backstop }))
            .unwrap()
            .stop
    };
    assert_eq!(end(60.5, true), MilkStopCause::Firmware);
    assert_eq!(end(57.0, true), MilkStopCause::Machine);
    assert_eq!(end(60.5, false), MilkStopCause::Timer);
    let mut stop = bengle_firmware();
    run(&mut stop, 250, 30_000, ramp(20.0, 1.0));
    assert_eq!(
        stop.record(ended(SteamEnd::User)).unwrap().stop,
        MilkStopCause::User
    );
}

#[test]
fn no_probe_no_record() {
    let stop = MilkStop::new(cfg(None, 0, false, true));
    assert_eq!(stop.record(ended(SteamEnd::User)), None);
}

// ---------------------------------------------------------------------------
// The timer backstop (P3)
// ---------------------------------------------------------------------------

#[test]
fn backstop_table() {
    let rows: &[(Option<f32>, f32, f32, f32)] = &[
        // estimate, user time, bound → backstop
        (Some(30.0), 45.0, 120.0, 40.0),   // + 10 s beats × 1.3
        (Some(60.0), 45.0, 120.0, 78.0),   // × 1.3 beats + 10 s
        (Some(100.0), 45.0, 120.0, 120.0), // clamped to the bound
        (None, 45.0, 120.0, 45.0),         // no estimate: the user's time
        (Some(f32::NAN), 45.0, 120.0, 45.0),
        (Some(0.0), 45.0, 120.0, 45.0),
        (Some(-5.0), 45.0, 120.0, 45.0),
        // The user's time is bounded too, and never 0 (the DE1's 255 s).
        (None, 0.0, 60.0, 60.0),
        (None, 90.0, 60.0, 60.0),
        (None, -1.0, 60.0, 60.0),
        (None, f32::NAN, 60.0, 60.0),
        (None, f32::INFINITY, 60.0, 60.0),
        (None, 0.2, 60.0, BACKSTOP_FLOOR_S),
        // A bound that isn't a number of seconds: the floor.
        (Some(30.0), 45.0, f32::NAN, BACKSTOP_FLOOR_S),
        (None, 45.0, 0.0, BACKSTOP_FLOOR_S),
        (None, 45.0, f32::NEG_INFINITY, BACKSTOP_FLOOR_S),
    ];
    for &(e, user, bound, want) in rows {
        let got = probe_backstop_s(e, user, bound);
        assert!((got - want).abs() < 1e-4, "{e:?} {user} {bound}: {got}");
    }
}

#[test]
fn property_the_backstop_is_always_within_floor_and_bound() {
    // Group A: any f32 at all, on both branches.
    let wild = |rng: &mut Rng| -> f32 {
        let bits = u32::try_from(rng.next() >> 32).unwrap_or(0);
        if rng.below(2) == 0 {
            f32::from_bits(bits)
        } else {
            #[allow(clippy::cast_precision_loss, reason = "a small test draw")]
            let v = rng.below(400_000) as f32 / 1000.0 - 100.0;
            v
        }
    };
    for seed in 0..5_000 {
        let mut rng = Rng::new(seed);
        let e = if rng.below(3) == 0 {
            None
        } else {
            Some(wild(&mut rng))
        };
        let (user, bound) = (wild(&mut rng), wild(&mut rng));
        let got = probe_backstop_s(e, user, bound);
        let top = if bound.is_finite() && bound >= BACKSTOP_FLOOR_S {
            bound
        } else {
            BACKSTOP_FLOOR_S
        };
        assert!(
            got.is_finite() && (BACKSTOP_FLOOR_S..=top).contains(&got),
            "seed {seed}: {e:?} {user} {bound} -> {got}"
        );
    }
    for seed in 0..2_000 {
        let mut rng = Rng::new(seed);
        #[allow(clippy::cast_precision_loss, reason = "a small test draw")]
        let e = rng.below(200_000) as f32 / 1000.0;
        #[allow(clippy::cast_precision_loss, reason = "a small test draw")]
        let bound = 20.0 + rng.below(235) as f32;
        let got = probe_backstop_s(Some(e), 45.0, bound);
        assert!(got.is_finite() && got <= bound, "seed {seed}");
        if e > 0.0 {
            assert!(
                got >= (e + BACKSTOP_MIN_EXTRA_S).min(bound) - 1e-3,
                "seed {seed}"
            );
            assert!(
                got >= (e * BACKSTOP_FACTOR).min(bound) - 1e-3,
                "seed {seed}"
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Properties over noisy, spiky sessions
// ---------------------------------------------------------------------------

/// One generated session: the true milk temperature is a ramp; readings
/// carry noise up to `noise` and isolated spikes of any value.
struct Trace {
    target: f32,
    start: f32,
    rate: f32,
    noise: f32,
    /// (time, reading, true temperature)
    readings: Vec<(u64, f32, f32)>,
}

#[allow(clippy::cast_precision_loss, reason = "small test draws")]
fn trace(rng: &mut Rng, spikes: bool) -> Trace {
    let target = 45.0 + rng.below(30) as f32;
    let start = 2.0 + rng.below(28) as f32;
    let rate = 0.5 + rng.below(2_000) as f32 / 1000.0;
    let noise = rng.below(500) as f32 / 1000.0;
    let mut readings = Vec::new();
    let mut t = rng.below(300);
    let mut last_spike = false;
    while t < 200_000 {
        let truth = start + rate * secs(t);
        let jitter = (rng.below(2_001) as f32 / 1000.0 - 1.0) * noise;
        let spike = spikes && !last_spike && rng.below(8) == 0;
        let reading = if spike {
            -10.0 + rng.below(120_000) as f32 / 1000.0
        } else {
            truth + jitter
        };
        last_spike = spike;
        readings.push((t, reading, truth));
        t += 150 + rng.below(1_050);
    }
    Trace {
        target,
        start,
        rate,
        noise,
        readings,
    }
}

fn session(source: ProbeSource, target: f32, lead_ms: u64) -> MilkStop {
    MilkStop::new(MilkStopConfig {
        target: MilkTarget::new(target),
        probe: Some(bind(source)),
        firmware_confirmed: false,
        lead: Duration::from_millis(lead_ms),
        app_stop_verified: true,
    })
}

/// Plays the trace; the fire with the true temperature at that moment.
fn play(stop: &mut MilkStop, tr: &Trace) -> Option<(MilkStopFire, u64, f32)> {
    stop.set_flowing(true, 0);
    for &(t, reading, truth) in &tr.readings {
        if let Some(k) = rd(stop, reading, t) {
            return Some((k, t, truth));
        }
    }
    None
}

/// With no lead, a stop never comes before the true temperature is within
/// the noise of the target, however wild the isolated spikes.
#[test]
fn property_no_lead_never_stops_early_on_noise_or_spikes() {
    for seed in 0..3_000 {
        let mut rng = Rng::new(seed);
        let tr = trace(&mut rng, true);
        let mut stop = session(ProbeSource::BengleWired, tr.target, 0);
        if let Some((_, t, truth)) = play(&mut stop, &tr) {
            assert!(
                truth >= tr.target - tr.noise - 1e-3,
                "seed {seed}: stopped at true {truth} (t {t}) for {}",
                tr.target
            );
        }
    }
}

/// With any lead the stop comes no earlier than the 3 °C cap plus the noise.
#[test]
fn property_a_lead_never_stops_earlier_than_the_cap() {
    for seed in 0..3_000 {
        let mut rng = Rng::new(seed);
        let tr = trace(&mut rng, true);
        let lead = rng.below(ms(Duration::from_secs(4)));
        let mut stop = session(ProbeSource::DecentTemp, tr.target, lead);
        if let Some((_, t, truth)) = play(&mut stop, &tr) {
            assert!(
                truth >= tr.target - MAX_PROJECTION_C - tr.noise - 1e-3,
                "seed {seed}: stopped at true {truth} (t {t}) for {}",
                tr.target
            );
        }
    }
}

/// A clean rise always stops, and no later than two reading intervals past
/// the target (the confirmation costs at most one interval).
#[test]
fn property_a_clean_rise_always_stops_on_time() {
    for seed in 0..2_000 {
        let mut rng = Rng::new(seed);
        let mut tr = trace(&mut rng, false);
        tr.noise = 0.0;
        for r in &mut tr.readings {
            r.1 = r.2;
        }
        let lead = rng.below(3_000);
        let mut stop = session(ProbeSource::Meater, tr.target, lead);
        let fired = play(&mut stop, &tr);
        let (kind, t, truth) = fired.unwrap_or_else(|| panic!("seed {seed}: no stop"));
        assert_eq!(kind, MilkStopFire::Probe);
        // Readings are at most 1.2 s apart.
        let late = tr.target + tr.rate * 2.4 + 1e-3;
        assert!(
            truth <= late,
            "seed {seed}: stopped at {truth} (t {t}), target {}",
            tr.target
        );
        assert!(tr.start < tr.target);
    }
}

/// Once the probe is lost, nothing fires, whatever it reads later.
#[test]
fn property_a_lost_probe_never_stops() {
    for seed in 0..2_000 {
        let mut rng = Rng::new(seed);
        let tr = trace(&mut rng, true);
        let lost_at = rng.below(60_000);
        let mut stop = session(ProbeSource::Meater, tr.target, rng.below(3_000));
        stop.set_flowing(true, 0);
        let mut lost = false;
        for &(t, reading, _) in &tr.readings {
            if !lost && t >= lost_at {
                stop.on_probe_lost(t);
                lost = true;
            }
            let fired = rd(&mut stop, reading, t);
            assert!(
                !(lost && fired.is_some()),
                "seed {seed}: fired after the loss at {t}"
            );
            if fired.is_some() {
                break;
            }
        }
    }
}

/// A probe that never reads below `target − 5 °C` (save isolated spikes)
/// never stops steam.
#[test]
#[allow(clippy::cast_precision_loss, reason = "small test draws")]
fn property_a_hot_probe_never_stops() {
    for seed in 0..2_000 {
        let mut rng = Rng::new(seed);
        let target = 45.0 + rng.below(30) as f32;
        let mut stop = session(ProbeSource::DecentTemp, target, rng.below(3_000));
        stop.set_flowing(true, 0);
        let mut t = 0;
        let mut last_spike = false;
        while t < 60_000 {
            let spike = !last_spike && rng.below(6) == 0;
            let c = if spike {
                rng.below(120) as f32 - 10.0
            } else {
                target - HOT_PROBE_MARGIN_C + 0.01 + rng.below(20_000) as f32 / 1000.0
            };
            last_spike = spike;
            assert_eq!(rd(&mut stop, c, t), None, "seed {seed} at {t}");
            t += 150 + rng.below(1_050);
        }
    }
}

// ---------------------------------------------------------------------------
// Fix round (Codex review of #1030): A bounds, B latches, C one binding,
// D evidence before learning.
// ---------------------------------------------------------------------------

#[test]
fn a_readings_outside_the_valid_range_never_reach_the_logic() {
    for bad in [
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        -10.01,
        110.01,
        655.35,
    ] {
        assert_eq!(MilkReading::new(bad), None, "{bad}");
    }
    assert!(MilkReading::new(MIN_VALID_C).is_some());
    assert!(MilkReading::new(MAX_VALID_C).is_some());
}

#[test]
fn a_targets_must_be_reachable() {
    for bad in [f32::NAN, f32::INFINITY, 0.0, -5.0, 110.01, 120.0] {
        assert_eq!(MilkTarget::new(bad), None, "{bad}");
    }
    assert!(MilkTarget::new(MAX_VALID_C).is_some());
    assert!(MilkTarget::new(0.1).is_some());
}

/// Group A: whatever f32 the shell decodes, the logic sees only valid ones.
#[test]
fn property_a_only_valid_values_pass_the_types() {
    for seed in 0..20_000 {
        let mut rng = Rng::new(seed);
        let x = f32::from_bits(u32::try_from(rng.next() >> 32).unwrap_or(0));
        if let Some(r) = MilkReading::new(x) {
            assert!((MIN_VALID_C..=MAX_VALID_C).contains(&r.celsius()), "{x}");
        }
        if let Some(t) = MilkTarget::new(x) {
            assert!(t.celsius() > 0.0 && t.celsius() <= MAX_VALID_C, "{x}");
        }
    }
}

#[test]
fn b_lowering_the_target_keeps_the_cold_milk_evidence() {
    let mut stop = MilkStop::new(MilkStopConfig {
        target: MilkTarget::new(65.0),
        ..cfg(Some(ProbeSource::BengleWired), 0, false, true)
    });
    stop.set_flowing(true, 0);
    // From 50 °C, armed against 65 °C, up to 58 °C at 16 s.
    assert_eq!(feed(&mut stop, 0, 500, 16_000, ramp(50.0, 0.5)), None);
    assert_eq!(stop.state(16_000), MilkStopState::Armed);
    // Lowered to 55 °C: the milk is already over it, so the next reading stops.
    stop.set_target(MilkTarget::new(55.0));
    assert_eq!(stop.state(16_000), MilkStopState::Armed);
    assert_eq!(rd(&mut stop, 58.3, 16_500), Some(MilkStopFire::Probe));
}

#[test]
fn b_a_loss_while_the_target_is_off_still_disarms_for_the_session() {
    let mut stop = ble(1_000);
    stop.set_flowing(true, 0);
    feed(&mut stop, 0, 500, 10_000, ramp(20.0, 2.0));
    stop.set_target(None);
    stop.on_probe_lost(10_000);
    stop.on_probe_attached(
        ProbeBinding {
            source: ProbeSource::DecentTemp,
            generation: 1,
        },
        Duration::from_secs(1),
    );
    stop.set_target(MilkTarget::new(TARGET));
    assert_eq!(
        stop.state(10_000),
        MilkStopState::Disarmed(MilkDisarmReason::ProbeLost)
    );
    assert_eq!(feed(&mut stop, 10_500, 500, 60_000, ramp(20.0, 2.0)), None);
}

/// Group B: across any mix of target changes, losses and readings, a loss
/// means no fire for the rest of the session, and the cold-milk evidence
/// only ever goes away with a new probe binding.
#[test]
#[allow(clippy::cast_precision_loss, reason = "small test draws")]
fn property_b_session_facts_are_one_way() {
    for seed in 0..3_000 {
        let mut rng = Rng::new(seed);
        let mut stop = ble(rng.below(3_000));
        stop.set_flowing(true, 0);
        let mut lost = false;
        let mut t = 0;
        let mut c = 5.0 + rng.below(30) as f32;
        while t < 90_000 {
            let cold_before = stop.read_cold;
            let mut attached = false;
            match rng.below(40) {
                0 => {
                    stop.on_probe_lost(t);
                    lost = true;
                }
                1 => stop.set_target(None),
                2..=4 => stop.set_target(MilkTarget::new(30.0 + rng.below(60) as f32)),
                5 => {
                    stop.on_probe_attached(
                        ProbeBinding {
                            source: ProbeSource::DecentTemp,
                            generation: u32::try_from(rng.below(3)).unwrap_or(0),
                        },
                        Duration::from_secs(1),
                    );
                    attached = true;
                }
                _ => {
                    c += rng.below(1_500) as f32 / 1000.0;
                    let fired = rd(&mut stop, c.min(MAX_VALID_C), t);
                    assert!(
                        !(lost && fired.is_some()),
                        "seed {seed}: fired after a loss"
                    );
                }
            }
            if cold_before && !attached {
                assert!(
                    stop.read_cold,
                    "seed {seed}: cold-milk evidence lost at {t}"
                );
            }
            if lost {
                assert!(
                    matches!(
                        stop.state(t),
                        MilkStopState::Disarmed(_) | MilkStopState::Fired(_)
                    ),
                    "seed {seed}"
                );
            }
            t += 150 + rng.below(800);
        }
    }
}

#[test]
fn c_readings_from_another_binding_are_ignored() {
    let mut stop = ble(1_000);
    stop.set_flowing(true, 0);
    feed(&mut stop, 0, 500, 10_000, ramp(20.0, 2.0));
    let hot = MilkReading::new(90.0).unwrap();
    let old_link = ProbeBinding {
        source: ProbeSource::DecentTemp,
        generation: 7,
    };
    let other = bind(ProbeSource::BengleWired);
    for (i, b) in [old_link, other, old_link, other].into_iter().enumerate() {
        let at = 10_100 + u64::try_from(i).unwrap() * 100;
        assert_eq!(stop.on_reading(b, hot, at), None);
    }
    assert_eq!(stop.foreign_readings(), 4);
    assert!((stop.latest_c().unwrap() - 40.0).abs() < 1e-3);
}

#[test]
fn c_two_deliveries_at_one_instant_are_not_two_readings() {
    let mut stop = bengle_app();
    stop.set_flowing(true, 0);
    feed(&mut stop, 0, 500, 10_000, ramp(20.0, 1.0));
    assert_eq!(rd(&mut stop, 70.0, 10_200), None);
    assert_eq!(rd(&mut stop, 70.0, 10_200), None);
    assert_eq!(stop.dropped_readings(), 1);
}

#[test]
fn c_after_the_fire_the_probe_lead_and_target_are_frozen() {
    let mut stop = fired_ble_session(19_750);
    stop.on_probe_attached(bind(ProbeSource::BengleWired), BENGLE_WIRED_LEAD);
    stop.set_target(MilkTarget::new(50.0));
    // The Bengle's readings don't enter this session's record.
    let wired = bind(ProbeSource::BengleWired);
    assert_eq!(
        stop.on_reading(wired, MilkReading::new(30.0).unwrap(), 33_000),
        None
    );
    let rec = stop.record(HONOURED).unwrap();
    assert_eq!(rec.source, ProbeSource::DecentTemp);
    assert!((rec.lead_s - 1.0).abs() < 1e-6);
    assert_eq!(rec.target_c, Some(TARGET));
    assert!((rec.peak_after_stop_c.unwrap() - 70.0).abs() < 1e-3);
}

/// Group C: readings from other bindings, at any time and value, change
/// nothing: the session fires exactly as it does without them.
#[test]
#[allow(clippy::cast_precision_loss, reason = "small test draws")]
fn property_c_foreign_readings_change_nothing() {
    for seed in 0..2_000 {
        let mut rng = Rng::new(seed);
        let tr = trace(&mut rng, false);
        let lead = rng.below(3_000);
        let mut clean = session(ProbeSource::Meater, tr.target, lead);
        let want = play(&mut clean, &tr);
        let mut noisy = session(ProbeSource::Meater, tr.target, lead);
        noisy.set_flowing(true, 0);
        let mut got = None;
        for &(t, reading, truth) in &tr.readings {
            for _ in 0..rng.below(3) {
                let b = ProbeBinding {
                    source: [
                        ProbeSource::BengleWired,
                        ProbeSource::DecentTemp,
                        ProbeSource::Meater,
                    ][rng.index(3)],
                    generation: 1 + u32::try_from(rng.below(4)).unwrap_or(0),
                };
                let v = MilkReading::new(rng.below(120) as f32 - 10.0).unwrap();
                assert_eq!(noisy.on_reading(b, v, t), None, "seed {seed}");
            }
            if let Some(k) = rd(&mut noisy, reading, t) {
                got = Some((k, t, truth));
                break;
            }
        }
        assert_eq!(got, want, "seed {seed}");
    }
}

#[test]
fn d_a_user_stop_after_the_fire_teaches_nothing_and_is_recorded_as_the_user() {
    let stop = fired_ble_session(21_250);
    let user = ended(SteamEnd::User);
    assert_eq!(stop.lead_sample_s(user), None);
    assert_eq!(stop.record(user).unwrap().stop, MilkStopCause::User);
}

#[test]
fn d_an_unacknowledged_stop_teaches_nothing() {
    let stop = fired_ble_session(19_750);
    let timer = StopOutcome {
        end: SteamEnd::Machine {
            before_backstop: false,
        },
        stop_acknowledged: false,
    };
    assert_eq!(stop.lead_sample_s(timer), None);
    assert_eq!(stop.record(timer).unwrap().stop, MilkStopCause::Timer);
}

#[test]
fn d_the_sample_uses_the_lead_applied_after_the_cap() {
    // 2 °C/s, readings every 0.5 s, a 2 s lead: capped at 3 °C, so 1.5 s
    // applied. It fires at 19.0 s (58 °C); flow ends at 20.5 s (61 °C).
    let mut stop = ble(2_000);
    assert_eq!(
        run(&mut stop, 500, 60_000, ramp(20.0, 2.0)),
        Some((MilkStopFire::Probe, 19_000))
    );
    stop.set_flowing(false, 20_500);
    feed(&mut stop, 19_500, 500, 23_000, ramp(20.0, 2.0));
    // 1.5 + (61 − 60) / 2 = 2.0: the configured lead was right; 2.5 would
    // drift upward on every capped session.
    let s = stop.lead_sample_s(HONOURED).unwrap();
    assert!((s - 2.0).abs() < 1e-3, "{s}");
}

#[test]
fn d_one_bad_finish_reading_teaches_nothing() {
    let mut stop = ble(1_000);
    run(&mut stop, 250, 60_000, ramp(20.0, 2.0)).unwrap();
    stop.set_flowing(false, 19_750);
    // The jug moved: one 55 °C reading right after the stop.
    for (t, c) in [
        (19_500, 59.0),
        (19_750, 59.5),
        (20_000, 55.0),
        (20_250, 60.5),
        (20_500, 61.0),
    ] {
        rd(&mut stop, c, t);
    }
    assert_eq!(stop.lead_sample_s(HONOURED), None);
}

#[test]
fn d_an_implausible_sample_is_rejected_not_clamped() {
    let mut stop = ble(1_000);
    run(&mut stop, 250, 60_000, ramp(20.0, 2.0)).unwrap();
    stop.set_flowing(false, 19_750);
    // Readings that agree but fall: the finish is 56.5 °C, implying a lead
    // of 1 + (56.5 − 60) / 2 = −0.75 s.
    for (t, c) in [
        (19_500, 59.0),
        (19_750, 56.5),
        (20_000, 54.0),
        (20_250, 51.5),
    ] {
        rd(&mut stop, c, t);
    }
    assert_eq!(stop.lead_sample_s(HONOURED), None);
}

/// Group D: a simulated honoured stop teaches the machine's response delay
/// plus the sampling delay, whatever lead was configured (capped or not),
/// and nothing at all unless the machine honoured the stop.
#[test]
#[allow(clippy::cast_precision_loss, reason = "small test draws")]
fn property_d_learning_only_from_verified_evidence() {
    for seed in 0..3_000 {
        let mut rng = Rng::new(seed);
        let rate = 0.5 + rng.below(2_000) as f32 / 1000.0;
        let step = 250 + rng.below(751);
        let delay = 200 + rng.below(1_701);
        let lead = rng.below(3_001);
        let target = 50.0 + rng.below(25) as f32;
        let start = target - rate * 10.0 - 3.0;
        let mut stop = MilkStop::new(MilkStopConfig {
            target: MilkTarget::new(target),
            ..cfg(Some(ProbeSource::Meater), lead, false, true)
        });
        let (_, fired_at) = run(&mut stop, step, 120_000, ramp(start, rate))
            .unwrap_or_else(|| panic!("seed {seed}: no stop"));
        let end = fired_at + delay;
        stop.set_flowing(false, end);
        feed(
            &mut stop,
            fired_at + step,
            step,
            end + 4 * step,
            ramp(start, rate),
        );
        let outcome = StopOutcome {
            end: if rng.below(4) == 0 {
                SteamEnd::User
            } else {
                SteamEnd::Machine {
                    before_backstop: true,
                }
            },
            stop_acknowledged: rng.below(4) != 0,
        };
        let sample = stop.lead_sample_s(outcome);
        if !outcome.stop_acknowledged || outcome.end == SteamEnd::User {
            assert_eq!(sample, None, "seed {seed}");
            continue;
        }
        let lo = secs(delay + step) - 0.01;
        let hi = secs(delay + 2 * step) + 0.01;
        if hi < MAX_IMPLIED_LEAD_S {
            let s = sample.unwrap_or_else(|| panic!("seed {seed}: no sample"));
            assert!(
                (lo..=hi).contains(&s),
                "seed {seed}: {s} not in {lo}..={hi} (lead {lead} ms, rate {rate})"
            );
        } else if let Some(s) = sample {
            assert!((0.0..=MAX_IMPLIED_LEAD_S).contains(&s), "seed {seed}: {s}");
        }
    }
}
