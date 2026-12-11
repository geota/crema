use super::*;
use crate::pull_run::tests_support::Rng;

const TARGET: f32 = 60.0;

fn cfg(
    source: Option<ProbeSource>,
    lead_ms: u64,
    confirmed: bool,
    verified: bool,
) -> MilkStopConfig {
    MilkStopConfig {
        target_c: Some(TARGET),
        source,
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
        if let Some(k) = stop.on_reading(f(t), t) {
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
            target_c,
            source,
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
    assert_eq!(stop.on_reading(62.0, 10_100), None);
    assert_eq!(stop.on_reading(62.5, 10_600), None);
    assert_eq!(stop.on_reading(62.8, 11_000), None);
    assert_eq!(stop.on_reading(61.0, 11_200), None);
    assert_eq!(stop.on_reading(62.0, 11_700), None);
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
        assert_eq!(stop.on_reading(70.0, 21_000 + t * 500), None);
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
fn unusable_readings_are_dropped() {
    let mut stop = bengle_app();
    stop.set_flowing(true, 0);
    assert_eq!(stop.on_reading(40.0, 1_000), None);
    assert_eq!(stop.on_reading(f32::NAN, 1_100), None);
    assert_eq!(stop.on_reading(f32::INFINITY, 1_200), None);
    // Out of order.
    assert_eq!(stop.on_reading(99.0, 900), None);
    assert_eq!(stop.dropped_readings(), 3);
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
    assert_eq!(stop.on_reading(61.0, 30_000), None);
    assert_eq!(stop.state(30_000), MilkStopState::Armed);
    // Fresh for 2.1 s, to the millisecond.
    assert_eq!(stop.state(32_100), MilkStopState::Armed);
    assert_eq!(
        stop.state(32_101),
        MilkStopState::Waiting(MilkStopWait::Stale)
    );
    // Back after the gap, over the target: it doesn't pair with the stale
    // 61 °C, so one reading alone doesn't stop …
    assert_eq!(stop.on_reading(61.0, 40_000), None);
    assert_eq!(
        stop.state(40_000),
        MilkStopState::Waiting(MilkStopWait::NoReading)
    );
    assert_eq!(stop.rate_c_per_s(), None, "the fit reset");
    // … a second fresh one does.
    assert_eq!(stop.on_reading(61.2, 40_250), Some(MilkStopFire::Probe));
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
    assert_eq!(stop.on_reading(32.5, 12_500), None);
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
        .record(SteamEnd::Machine {
            before_backstop: false,
        })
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
    stop.set_target(Some(55.0));
    assert_eq!(stop.path(), MilkStopPath::App);
    // 55 °C at 35 s, confirmed at 35.5 s.
    assert_eq!(
        run(&mut stop, 500, 60_000, ramp(20.0, 1.0)),
        Some((MilkStopFire::Probe, 35_500))
    );
    // After the stop, a change is ignored.
    stop.set_target(Some(70.0));
    assert_eq!(stop.target_c(), Some(55.0));
}

#[test]
fn a_probe_plugged_in_mid_steam_takes_the_app_path() {
    let mut c = cfg(None, 0, true, true);
    c.firmware_confirmed = true;
    let mut stop = MilkStop::new(c);
    assert_eq!(stop.path(), MilkStopPath::Off);
    stop.on_probe_attached(ProbeSource::BengleWired, BENGLE_WIRED_LEAD);
    assert_eq!(stop.path(), MilkStopPath::App);
    assert_eq!(
        run(&mut stop, 500, 60_000, ramp(20.0, 2.0)),
        Some((MilkStopFire::Probe, 20_500))
    );
    // Another probe change keeps readings in order: an older time is dropped.
    stop.on_probe_attached(ProbeSource::Meater, Duration::from_secs(1));
    assert_eq!(stop.on_reading(40.0, 10_000), None);
    assert_eq!(stop.dropped_readings(), 1);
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
        .record(SteamEnd::Machine {
            before_backstop: true,
        })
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
    let rec = stop.record(SteamEnd::User).unwrap();
    assert!((rec.reading_at_stop_c.unwrap() - 59.7).abs() < 1e-3);
}

#[test]
fn the_lead_sample_is_lead_plus_overshoot_over_rate() {
    // 1 s + (59.5 − 60) / 2 °C/s = 0.75 s.
    let s = fired_ble_session(19_750).lead_sample_s().unwrap();
    assert!((s - 0.75).abs() < 1e-3, "{s}");
}

#[test]
fn a_slow_honour_teaches_nothing() {
    assert_eq!(fired_ble_session(25_000).lead_sample_s(), None);
}

#[test]
fn only_app_stops_teach_the_lead() {
    let mut cue = MilkStop::new(cfg(Some(ProbeSource::DecentTemp), 1_000, false, false));
    assert!(run(&mut cue, 250, 60_000, ramp(20.0, 2.0)).is_some());
    cue.set_flowing(false, 19_750);
    feed(&mut cue, 19_500, 250, 22_000, ramp(20.0, 2.0));
    assert_eq!(cue.lead_sample_s(), None);

    let mut fw = bengle_firmware();
    assert!(run(&mut fw, 250, 60_000, ramp(20.0, 2.0)).is_some());
    fw.set_flowing(false, 21_500);
    feed(&mut fw, 21_250, 250, 24_000, ramp(20.0, 2.0));
    assert_eq!(fw.lead_sample_s(), None);
}

#[test]
fn a_slow_rise_teaches_nothing() {
    let mut stop = ble(1_000);
    // 0.4 °C/s, under the learning floor.
    let fired = run(&mut stop, 250, 200_000, ramp(20.0, 0.4));
    let (_, at) = fired.unwrap();
    stop.set_flowing(false, at + 250);
    feed(&mut stop, at + 250, 250, at + 3_000, ramp(20.0, 0.4));
    assert_eq!(stop.lead_sample_s(), None);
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
        stop.record(SteamEnd::Machine { before_backstop })
            .unwrap()
            .stop
    };
    assert_eq!(end(60.5, true), MilkStopCause::Firmware);
    assert_eq!(end(57.0, true), MilkStopCause::Machine);
    assert_eq!(end(60.5, false), MilkStopCause::Timer);
    let mut stop = bengle_firmware();
    run(&mut stop, 250, 30_000, ramp(20.0, 1.0));
    assert_eq!(
        stop.record(SteamEnd::User).unwrap().stop,
        MilkStopCause::User
    );
}

#[test]
fn no_probe_no_record() {
    let stop = MilkStop::new(cfg(None, 0, false, true));
    assert_eq!(stop.record(SteamEnd::User), None);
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
    ];
    for &(e, user, bound, want) in rows {
        let got = probe_backstop_s(e, user, bound);
        assert!((got - want).abs() < 1e-4, "{e:?} {user} {bound}: {got}");
    }
}

#[test]
fn property_the_backstop_always_stands() {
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
        target_c: Some(target),
        source: Some(source),
        firmware_confirmed: false,
        lead: Duration::from_millis(lead_ms),
        app_stop_verified: true,
    })
}

/// Plays the trace; the fire with the true temperature at that moment.
fn play(stop: &mut MilkStop, tr: &Trace) -> Option<(MilkStopFire, u64, f32)> {
    stop.set_flowing(true, 0);
    for &(t, reading, truth) in &tr.readings {
        if let Some(k) = stop.on_reading(reading, t) {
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
            let fired = stop.on_reading(reading, t);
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
            assert_eq!(stop.on_reading(c, t), None, "seed {seed} at {t}");
            t += 150 + rng.below(1_050);
        }
    }
}
