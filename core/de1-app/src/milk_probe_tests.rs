//! The milk probe through the core (MP4, #852): the steam stop, who may make
//! it, a dropped DE1 link, the Bengle's own target, the timer backstop and
//! what a session leaves behind.

use de1_domain::{
    CalibrationPoint, CalibrationSource, MilkProbeRecord, MilkStopCause, MilkStopPath, ProbeSource,
};
use de1_protocol::{MachineState, MmrRegister, ShotSettings};
use de1_thermometer::{decent_temp, meater};

use crate::milk_probe::MilkProbeStatus;
use crate::*;

const SERIAL: u32 = 4242;
const PROBE_ID: &str = "thermometer-a";
/// Above the hot-probe check, a drop back from the stop.
const STEAM: (u8, u8) = (5, 7);
const IDLE: (u8, u8) = (2, 0);
const PUFFING: (u8, u8) = (5, 20);
const BENGLE: u32 = 128;

/// Every output of a scenario, merged.
fn add(all: &mut CoreOutput, out: CoreOutput) {
    all.events.extend(out.events);
    all.commands.extend(out.commands);
}

fn state(core: &mut CremaCore, s: (u8, u8), t: u64) -> CoreOutput {
    core.on_notification(Source::De1State, &[s.0, s.1], t)
}

fn mmr(core: &mut CremaCore, register: MmrRegister, value: u32, t: u64) -> CoreOutput {
    let addr = register.address().to_be_bytes();
    let mut data = vec![4, addr[1], addr[2], addr[3]];
    data.extend_from_slice(&value.to_le_bytes());
    data.resize(20, 0);
    core.on_notification(Source::De1MmrRead, &data, t)
}

/// [`machine_off`] with the probe stop on at 60 °C.
fn machine(ghc: Option<u32>) -> CremaCore {
    let mut core = machine_off(ghc);
    let _ = core.set_milk_stop_target(Some(60.0));
    core
}

/// A settled, idle DE1 whose `GhcInfo` word is `ghc`, steam at 148 °C for the
/// user's 60 s, the probe stop as a new core has it: off.
fn machine_off(ghc: Option<u32>) -> CremaCore {
    let mut core = CremaCore::new();
    settle(&mut core, ghc);
    core
}

/// The DE1 of [`machine_off`] linked to `core`.
fn settle(core: &mut CremaCore, ghc: Option<u32>) {
    core.set_ghc_info_for_test(ghc);
    core.set_wall_clock(0, 1_700_000_000_000);
    core.link.settled = true;
    let _ = state(core, IDLE, 0);
    let out = core.set_steam_hotwater_targets(&SteamHotWaterTargets {
        steam_temp_c: 148.0,
        steam_timeout_s: 60.0,
        hot_water_temp_c: 80.0,
        hot_water: de1_domain::HotWaterDose::default(),
    });
    // The DE1 takes it.
    for c in &out.commands {
        if let Command::WriteCharacteristic { data, .. } = c {
            let _ = core.shot_settings_write_result(data, true);
        }
    }
    let _ = mmr(core, MmrRegister::SerialNumber, SERIAL, 0);
}

/// A Decent Temp connected and reading 5 °C at `t`.
fn with_ble(core: &mut CremaCore, id: &str, t: u64) -> CoreOutput {
    assert_eq!(
        core.connect_thermometer(id, &[decent_temp::SERVICE.to_owned()]),
        Some("decent-temp".to_owned())
    );
    core.thermometer_subscribed(t);
    ble(core, 5.0, t)
}

/// No GHC, a Decent Temp reading cold milk.
fn ready() -> CremaCore {
    let mut core = machine(Some(0));
    let _ = with_ble(&mut core, PROBE_ID, 500);
    core
}

/// A Bengle with the wired probe in cold milk, its target not read back yet.
fn bengle(ghc: u32) -> (CremaCore, CoreOutput) {
    let mut core = machine(Some(ghc));
    let mut out = mmr(&mut core, MmrRegister::MachineModel, BENGLE, 100);
    add(&mut out, wired(&mut core, 5.0, 500));
    (core, out)
}

/// [`bengle`], holding the 60 °C target.
fn bengle_confirmed(ghc: u32) -> CremaCore {
    let (mut core, _) = bengle(ghc);
    // The connect's 0, then the target.
    let _ = mmr(&mut core, MmrRegister::TargetMilkTemp, 0, 600);
    let _ = mmr(&mut core, MmrRegister::TargetMilkTemp, 600, 700);
    core
}

fn ble(core: &mut CremaCore, c: f32, t: u64) -> CoreOutput {
    #[allow(clippy::cast_possible_truncation)]
    let raw = (c * 100.0).round() as i16;
    core.on_notification(Source::ThermometerNotify, &raw.to_le_bytes(), t)
}

fn wired(core: &mut CremaCore, c: f32, t: u64) -> CoreOutput {
    let mut data = [0u8; 28];
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let raw = (c * 100.0).round() as u16;
    data[25..27].copy_from_slice(&raw.to_be_bytes());
    core.on_notification(Source::De1BengleSample, &data, t)
}

type Feed = fn(&mut CremaCore, f32, u64) -> CoreOutput;

/// Milk from `from_c` rising `rate` °C/s over `[from, to]` ms, read at 2 Hz.
/// Stops feeding at the first Stop; returns everything and when that was.
#[allow(clippy::cast_precision_loss)]
fn heat(
    core: &mut CremaCore,
    feed: Feed,
    (from_c, rate): (f32, f32),
    (from, to): (u64, u64),
) -> (CoreOutput, Option<u64>) {
    let mut all = CoreOutput::default();
    for t in (from..=to).step_by(500) {
        let out = feed(core, from_c + rate * (t - from) as f32 / 1000.0, t);
        let stopped = stops(&out) > 0;
        add(&mut all, out);
        if stopped {
            return (all, Some(t));
        }
    }
    (all, None)
}

/// Steam from 1 s, the milk 5 °C rising 2 °C/s until the stop goes out.
/// Returns when.
fn steam_to_stop(core: &mut CremaCore, feed: Feed) -> u64 {
    let _ = state(core, STEAM, 1_000);
    let (_, at) = heat(core, feed, (5.0, 2.0), (1_500, 50_000));
    at.expect("a stop")
}

fn stops(out: &CoreOutput) -> usize {
    out.commands
        .iter()
        .filter(|c| matches!(c, Command::Stop))
        .count()
}

/// The `TargetMilkTemp` values written.
fn targets(out: &CoreOutput) -> Vec<u32> {
    out.commands
        .iter()
        .filter_map(|c| match c {
            Command::WriteCharacteristic {
                target: WriteTarget::De1MmrWrite,
                data,
                ..
            } if data[1..4] == [0x80, 0x38, 0xA8] => {
                Some(u32::from_le_bytes([data[4], data[5], data[6], data[7]]))
            }
            _ => None,
        })
        .collect()
}

/// The steam timeouts in the packets written.
fn timeouts(out: &CoreOutput) -> Vec<f32> {
    out.commands
        .iter()
        .filter_map(|c| match c {
            Command::WriteCharacteristic {
                target: WriteTarget::De1ShotSettings | WriteTarget::De1ShotSettingsWhenIdle,
                data,
                ..
            } => ShotSettings::decode(data).ok().map(|p| p.steam_timeout_s),
            _ => None,
        })
        .collect()
}

fn records(out: &CoreOutput) -> Vec<(i64, MilkProbeRecord)> {
    out.events
        .iter()
        .filter_map(|e| match e {
            Event::MilkProbeRecorded { at_ms, record } => Some((*at_ms, record.clone())),
            _ => None,
        })
        .collect()
}

fn lead_changes(out: &CoreOutput) -> usize {
    out.events
        .iter()
        .filter(|e| matches!(e, Event::MilkLeadChanged))
        .count()
}

fn status(core: &CremaCore) -> MilkProbeStatus {
    core.milk_probe_view().status
}

// ── The stop (spec §3.2) ─────────────────────────────────────────────────

/// The path table, from decaid's truth table: the Bengle stops itself with
/// the wired probe and its target confirmed, the app stops otherwise, and
/// nothing does without a probe or a target.
#[test]
fn who_stops_the_steam() {
    let path = |core: &mut CremaCore| {
        let _ = state(core, STEAM, 1_000);
        core.milk_probe_view().path
    };
    assert_eq!(path(&mut ready()), MilkStopPath::App, "a BLE probe");
    assert_eq!(path(&mut bengle(0).0), MilkStopPath::App, "unconfirmed");
    assert_eq!(path(&mut bengle_confirmed(0)), MilkStopPath::Firmware);
    assert_eq!(
        path(&mut bengle_confirmed(3)),
        MilkStopPath::Firmware,
        "the Bengle stops itself whatever its group head"
    );
    let mut off = ready();
    let _ = off.set_milk_stop_target(None);
    assert_eq!(path(&mut off), MilkStopPath::Off, "no target");
    assert_eq!(path(&mut machine(Some(0))), MilkStopPath::Off, "no probe");
    // Both connected: the wired one, as decaid picks.
    let mut both = bengle_confirmed(0);
    let _ = with_ble(&mut both, PROBE_ID, 800);
    assert_eq!(
        both.milk_probe_view().source,
        Some(ProbeSource::BengleWired)
    );
}

#[test]
fn the_app_stops_steam_when_the_milk_reaches_the_target() {
    let mut core = ready();
    let _ = state(&mut core, STEAM, 1_000);
    let (out, at) = heat(&mut core, ble, (5.0, 2.0), (1_500, 50_000));
    // 60 °C comes at 29 s; the 1 s lead and the two-reading rule put the
    // stop a little before it.
    let at = at.expect("a stop");
    assert!((27_500..=29_000).contains(&at), "stopped at {at} ms");
    assert!(out.events.contains(&Event::StopTriggered {
        reason: StopReason::MilkTemperature
    }));
    assert_eq!(status(&core), MilkProbeStatus::Stopping);
    // Never a timeout write: the timer stays what it was.
    assert!(timeouts(&out).is_empty());
    // Once: later readings add none.
    let more = ble(&mut core, 63.0, at + 500);
    assert_eq!(stops(&more), 0);
}

#[test]
fn no_probe_or_no_target_stops_nothing() {
    let mut core = machine(Some(0));
    let _ = state(&mut core, STEAM, 1_000);
    let (_, at) = heat(&mut core, ble, (5.0, 2.0), (1_500, 50_000));
    assert_eq!(at, None, "readings with no thermometer connected");

    let mut core = ready();
    let _ = core.set_milk_stop_target(None);
    let _ = state(&mut core, STEAM, 1_000);
    let (_, at) = heat(&mut core, ble, (5.0, 2.0), (1_500, 50_000));
    assert_eq!(at, None);
}

/// P7: on a machine with a Group Head Controller, or one not read yet, the
/// app shows "Stop now" and sends nothing.
#[test]
fn a_ghc_de1_gets_a_cue_and_no_stop() {
    for ghc in [Some(1), Some(2), Some(3), Some(4), None] {
        let mut core = machine(ghc);
        let _ = with_ble(&mut core, PROBE_ID, 500);
        let _ = state(&mut core, STEAM, 1_000);
        let (out, at) = heat(&mut core, ble, (5.0, 2.0), (1_500, 40_000));
        assert_eq!(at, None, "GhcInfo {ghc:?}");
        assert!(
            !out.events
                .iter()
                .any(|e| matches!(e, Event::StopTriggered { .. }))
        );
        assert_eq!(status(&core), MilkProbeStatus::StopNow);
        assert_eq!(core.milk_probe_view().path, MilkStopPath::ObserveOnly);
    }
}

/// P7 holds on every send: a Group Head Controller read after steam began
/// turns an armed stop, and one already owed, into the cue.
#[test]
fn a_ghc_read_mid_steam_withdraws_the_stop() {
    let cue_only = |core: &mut CremaCore, all: &CoreOutput| {
        assert_eq!(stops(all), 0);
        assert_eq!(status(core), MilkProbeStatus::StopNow);
        assert_eq!(core.milk_probe_view().path, MilkStopPath::ObserveOnly);
    };
    // Armed.
    let mut core = ready();
    let _ = state(&mut core, STEAM, 1_000);
    let _ = heat(&mut core, ble, (5.0, 2.0), (1_500, 20_000));
    let _ = mmr(&mut core, MmrRegister::GhcInfo, 3, 20_200);
    let (out, _) = heat(&mut core, ble, (43.0, 2.0), (20_500, 40_000));
    cue_only(&mut core, &out);

    // Owed: no retry, and a write the shell still holds is cancelled.
    let mut core = ready();
    let at = steam_to_stop(&mut core, ble);
    let mut all = mmr(&mut core, MmrRegister::GhcInfo, 3, at + 100);
    for t in (at + 500..at + 12_000).step_by(500) {
        add(&mut all, core.on_tick(t));
        add(&mut all, ble(&mut core, 62.0, t + 100));
    }
    assert!(all.commands.contains(&Command::CancelStop));
    cue_only(&mut core, &all);
    let mut end = state(&mut core, IDLE, at + 13_000);
    add(&mut end, core.on_tick(at + 24_000));
    assert_ne!(records(&end)[0].1.stop, MilkStopCause::Probe);
    assert_eq!(lead_changes(&end), 0);

    // Owed, with no further reading: the retry itself checks.
    let mut core = ready();
    let at = steam_to_stop(&mut core, ble);
    let mut all = mmr(&mut core, MmrRegister::GhcInfo, 3, at + 100);
    for t in (at + 500..at + 12_000).step_by(500) {
        add(&mut all, core.on_tick(t));
    }
    cue_only(&mut core, &all);

    // Owed across a dropped link, the controller read after the return.
    let mut core = ready();
    let at = steam_to_stop(&mut core, ble);
    let _ = core.de1_link_lost();
    let mut all = state(&mut core, STEAM, at + 3_000);
    add(
        &mut all,
        mmr(&mut core, MmrRegister::GhcInfo, 3, at + 3_200),
    );
    add(&mut all, ble(&mut core, 64.0, at + 3_500));
    add(&mut all, core.on_tick(at + 9_000));
    cue_only(&mut core, &all);

    // The user's Stop is theirs on any machine.
    let mut core = ready();
    let _ = state(&mut core, STEAM, 1_000);
    let _ = mmr(&mut core, MmrRegister::GhcInfo, 3, 1_200);
    assert_eq!(stops(&core.request_machine_state(MachineState::Idle)), 1);
}

/// On the firmware path the Bengle stops; the app only backs it up 2 °C over
/// the target, and on a group-head Bengle not even that.
#[test]
fn the_app_stands_down_for_the_bengle() {
    let mut core = bengle_confirmed(0);
    let _ = state(&mut core, STEAM, 1_000);
    let (_, at) = heat(&mut core, wired, (5.0, 2.0), (1_500, 29_500));
    assert_eq!(at, None, "61 °C is the Bengle's to stop");
    let (_, at) = heat(&mut core, wired, (62.5, 1.0), (30_000, 35_000));
    assert!(at.is_some_and(|t| t >= 31_000), "the backup: {at:?}");

    let mut core = bengle_confirmed(3);
    let _ = state(&mut core, STEAM, 1_000);
    let (_, at) = heat(&mut core, wired, (5.0, 2.0), (1_500, 40_000));
    assert_eq!(at, None);
    assert_eq!(status(&core), MilkProbeStatus::StopNow);
}

#[test]
fn a_probe_plugged_in_mid_steam_takes_the_app_path() {
    let mut core = machine(Some(0));
    let _ = mmr(&mut core, MmrRegister::MachineModel, BENGLE, 100);
    let _ = state(&mut core, STEAM, 1_000);
    let (_, at) = heat(&mut core, wired, (5.0, 2.0), (1_500, 50_000));
    assert!(at.is_some());
    assert_eq!(core.milk_probe_view().path, MilkStopPath::App);
}

#[test]
fn a_hot_probe_never_stops_the_next_steam() {
    let mut core = ready();
    let _ = ble(&mut core, 61.0, 900);
    let _ = state(&mut core, STEAM, 1_000);
    let (_, at) = heat(&mut core, ble, (61.0, 0.1), (1_500, 20_000));
    assert_eq!(at, None);
    assert_eq!(status(&core), MilkProbeStatus::ProbeHot);
}

#[test]
fn a_stale_reading_never_stops() {
    let mut core = ready();
    let _ = state(&mut core, STEAM, 1_000);
    let _ = heat(&mut core, ble, (40.0, 2.0), (1_500, 10_000));
    assert_eq!(status(&core), MilkProbeStatus::Armed);
    let _ = core.on_tick(13_000);
    assert_eq!(status(&core), MilkProbeStatus::Stale);
    // The first reading after the silence stands alone.
    assert_eq!(stops(&ble(&mut core, 61.0, 13_500)), 0);
    assert_eq!(stops(&ble(&mut core, 61.5, 14_000)), 1, "two agree");
}

#[test]
fn a_probe_lifted_out_disarms() {
    let mut core = ready();
    let _ = state(&mut core, STEAM, 1_000);
    let _ = heat(&mut core, ble, (40.0, 2.0), (1_500, 8_000));
    let _ = ble(&mut core, 45.0, 8_500);
    let _ = ble(&mut core, 44.0, 9_000);
    assert_eq!(status(&core), MilkProbeStatus::ReadingDropped);
    let (_, at) = heat(&mut core, ble, (44.0, 4.0), (9_500, 20_000));
    assert_eq!(at, None, "for the rest of the session");
}

/// P4: a probe lost mid-steam leaves the timer, even when it comes back.
#[test]
fn a_lost_probe_leaves_the_timer() {
    // The shell's drop, and the driver's own silence verdict.
    for silent in [false, true] {
        let mut core = ready();
        let _ = state(&mut core, STEAM, 1_000);
        let _ = heat(&mut core, ble, (20.0, 2.0), (1_500, 8_000));
        let out = if silent {
            core.on_tick(13_500)
        } else {
            core.disconnect_thermometer()
        };
        assert_eq!(stops(&out), 0, "a loss is no stop");
        assert!(timeouts(&out).is_empty(), "nor a timer write mid-steam");
        assert_eq!(status(&core), MilkProbeStatus::ProbeLost);
        assert_eq!(
            silent,
            out.events
                .iter()
                .any(|e| matches!(e, Event::ThermometerLinkDead { device_id, .. }
                    if device_id == PROBE_ID))
        );
        let _ = core.disconnect_thermometer();
        let _ = with_ble(&mut core, PROBE_ID, 14_000);
        let (_, at) = heat(&mut core, ble, (40.0, 2.0), (14_500, 40_000));
        assert_eq!(at, None);
    }
}

/// One bad wired sample is no unplugged probe; three are.
#[test]
fn the_wired_probe_is_gone_after_three_empty_samples() {
    let mut core = bengle(0).0;
    let _ = state(&mut core, STEAM, 1_000);
    let _ = heat(&mut core, wired, (30.0, 2.0), (1_500, 8_000));
    let _ = wired(&mut core, 0.0, 8_100);
    let _ = wired(&mut core, 0.0, 8_200);
    let _ = wired(&mut core, 43.5, 8_300);
    assert_eq!(status(&core), MilkProbeStatus::Armed);
    for t in [8_400, 8_500, 8_600] {
        let _ = wired(&mut core, 0.0, t);
    }
    assert_eq!(status(&core), MilkProbeStatus::ProbeLost);
}

/// A stop the machine ignores is retried, then raised, as any stop is.
#[test]
fn a_stop_not_honoured_is_retried_and_raised() {
    let mut core = ready();
    let at = steam_to_stop(&mut core, ble);
    let mut all = CoreOutput::default();
    for t in (at + 500..at + 12_000).step_by(500) {
        add(&mut all, core.on_tick(t));
    }
    assert!(stops(&all) >= 3, "retried");
    assert!(
        all.events
            .iter()
            .any(|e| matches!(e, Event::StopNotHonoured { .. }))
    );
}

#[test]
fn a_remote_never_stops() {
    let mut core = ready();
    core.set_read_only(true);
    let _ = state(&mut core, STEAM, 1_000);
    let (out, at) = heat(&mut core, ble, (5.0, 2.0), (1_500, 50_000));
    assert_eq!(at, None);
    assert!(
        !out.events
            .iter()
            .any(|e| matches!(e, Event::StopTriggered { .. } | Event::MilkProbe { .. }))
    );
}

/// A new "Stop at" mid-steam counts for this steam.
#[test]
fn a_new_target_counts_mid_steam() {
    let mut core = ready();
    let _ = state(&mut core, STEAM, 1_000);
    let _ = heat(&mut core, ble, (5.0, 2.0), (1_500, 10_000));
    let out = core.set_milk_stop_target(Some(40.0));
    assert!(timeouts(&out).is_empty(), "no packet mid-steam");
    let (_, at) = heat(&mut core, ble, (22.5, 2.0), (10_500, 40_000));
    assert!(at.is_some_and(|t| t < 20_000), "{at:?}");
}

// ── One physical steam (the merge requirements of MP3's review) ──────────

/// The DE1's link drops, then the milk reaches the target: nothing is
/// written into the void, and the stop is still owed when the link is back.
#[test]
fn a_stop_that_comes_due_while_the_link_is_down_goes_out_on_return() {
    let mut core = ready();
    let _ = state(&mut core, STEAM, 1_000);
    let _ = heat(&mut core, ble, (5.0, 2.0), (1_500, 26_000));
    let _ = core.de1_link_lost();
    let (out, at) = heat(&mut core, ble, (55.0, 2.0), (26_500, 32_000));
    assert_eq!(at, None, "no Stop to a machine that isn't there");
    assert!(out.events.contains(&Event::StopTriggered {
        reason: StopReason::MilkTemperature
    }));
    for t in [33_000, 35_000] {
        assert_eq!(stops(&core.on_tick(t)), 0);
    }
    // Back, still steaming inside the timer: the next reading proves it.
    let back = state(&mut core, STEAM, 36_000);
    assert!(
        !back
            .events
            .iter()
            .any(|e| matches!(e, Event::StopRetried { .. } | Event::StopTriggered { .. }))
    );
    assert_eq!(stops(&back), 0, "not on the outage alone");
    assert_eq!(stops(&core.on_tick(36_200)), 0);
    assert_eq!(stops(&ble(&mut core, 68.0, 36_500)), 1);
}

/// The same for a stop written just before the drop.
#[test]
fn an_unanswered_stop_goes_out_again_on_return() {
    let mut core = ready();
    let at = steam_to_stop(&mut core, ble);
    let lost = core.de1_link_lost();
    assert!(lost.commands.contains(&Command::CancelStop));
    let _ = ble(&mut core, 62.0, at + 1_000);
    let _ = state(&mut core, STEAM, at + 3_000);
    assert_eq!(stops(&ble(&mut core, 64.0, at + 3_500)), 1);
}

/// A steam begun during the outage, with other milk: the old stop is dropped,
/// and nothing of the old session stops it later either.
#[test]
fn a_stop_never_reaches_the_next_steam() {
    let mut core = ready();
    let at = steam_to_stop(&mut core, ble);
    let _ = core.de1_link_lost();
    // The thermometer's own link stays up: out of the jug, into cold milk.
    let _ = heat(&mut core, ble, (50.0, -9.0), (at + 500, at + 4_500));
    let _ = state(&mut core, STEAM, at + 5_000);
    assert_eq!(stops(&ble(&mut core, 8.0, at + 5_500)), 0, "cold milk");
    let mut all = heat(&mut core, ble, (8.0, 2.0), (at + 6_000, at + 40_000)).0;
    for t in (at + 40_500..at + 60_000).step_by(1_000) {
        add(&mut all, core.on_tick(t));
    }
    assert_eq!(stops(&all), 0, "the DE1's timer stops it");
}

/// Longer than the DE1's own timer allows: another steam, however hot the
/// milk reads.
#[test]
fn a_stop_is_dropped_once_the_timer_must_have_run_out() {
    // Found on the return.
    let mut core = ready();
    let at = steam_to_stop(&mut core, ble);
    let _ = core.de1_link_lost();
    let _ = heat(&mut core, ble, (65.0, 0.0), (at + 500, 61_500));
    let _ = state(&mut core, STEAM, 62_000);
    assert_eq!(stops(&ble(&mut core, 65.0, 62_500)), 0);
    assert_eq!(stops(&core.on_tick(66_000)), 0);

    // And while waiting for a reading that doesn't come in time.
    let mut core = ready();
    let at = steam_to_stop(&mut core, ble);
    let _ = core.de1_link_lost();
    let _ = heat(&mut core, ble, (65.0, 0.0), (at + 500, 58_500));
    let _ = state(&mut core, STEAM, 59_000);
    let _ = core.on_tick(62_000);
    assert_eq!(stops(&ble(&mut core, 65.0, 62_500)), 0);
    assert_eq!(stops(&core.on_tick(66_000)), 0);
}

/// A new steam seen from its heating on owes nothing.
#[test]
fn a_replaced_steam_owes_nothing() {
    let mut core = ready();
    let at = steam_to_stop(&mut core, ble);
    let _ = core.de1_link_lost();
    let mut all = state(&mut core, (5, 1), at + 4_000);
    add(&mut all, ble(&mut core, 64.0, at + 4_500));
    add(&mut all, core.on_tick(at + 8_000));
    assert_eq!(stops(&all), 0);
}

/// The user's own Stop still goes out on the outage rule.
#[test]
fn a_users_stop_owed_across_a_drop_is_not_held() {
    let mut core = ready();
    let _ = state(&mut core, STEAM, 1_000);
    let _ = core.request_machine_state(MachineState::Idle);
    let _ = core.de1_link_lost();
    assert_eq!(stops(&state(&mut core, STEAM, 5_000)), 1);
}

/// The app starts, or its core is reset, with steam already running: it
/// never stops it, whatever the probe reads, and records nothing.
#[test]
fn a_steam_the_app_didnt_see_begin_gets_no_stop() {
    for confirmed in [false, true] {
        let mut core = if confirmed {
            bengle_confirmed(0)
        } else {
            ready()
        };
        let feed: Feed = if confirmed { wired } else { ble };
        let _ = state(&mut core, STEAM, 1_000);
        let _ = heat(&mut core, feed, (5.0, 2.0), (1_500, 10_000));
        let _ = core.reset();
        core.set_ghc_info_for_test(Some(0));
        core.link.settled = true;
        // The reset turned the stop off: on again, as a shell does on connect.
        let _ = core.set_milk_stop_target(Some(60.0));
        let _ = state(&mut core, STEAM, 12_000);
        let (_, at) = heat(&mut core, feed, (26.0, 2.0), (12_500, 50_000));
        assert_eq!(at, None);
        assert_eq!(core.milk_probe_view().path, MilkStopPath::ObserveOnly);
        let mut end = state(&mut core, IDLE, 51_000);
        add(&mut end, core.on_tick(62_000));
        assert!(records(&end).is_empty());
        assert_eq!(lead_changes(&end), 0);
    }
}

// ── The Bengle's target (spec §3.3) ──────────────────────────────────────

#[test]
fn a_bengle_is_told_the_target_while_idle_and_read_back() {
    let (mut core, out) = bengle(0);
    // 0 on connect: an old target can't stop a later steam. The probe came
    // while that write was out; the latest value goes next.
    assert_eq!(targets(&out), [0, 600]);
    assert!(core.milk_probe_view().firmware_pending);
    let older = mmr(&mut core, MmrRegister::TargetMilkTemp, 0, 600);
    assert!(
        targets(&older).is_empty() && core.milk_probe_view().firmware_pending,
        "the first write's reply says nothing about the second"
    );
    let done = mmr(&mut core, MmrRegister::TargetMilkTemp, 600, 700);
    assert!(targets(&done).is_empty());
    assert!(!core.milk_probe_view().firmware_pending);
    // A new target, then off, then the probe unplugged.
    assert_eq!(targets(&core.set_milk_stop_target(Some(55.0))), [550]);
    let _ = mmr(&mut core, MmrRegister::TargetMilkTemp, 550, 800);
    assert_eq!(targets(&core.set_milk_stop_target(None)), [0]);
    let _ = mmr(&mut core, MmrRegister::TargetMilkTemp, 0, 900);
    let _ = core.set_milk_stop_target(Some(60.0));
    let _ = mmr(&mut core, MmrRegister::TargetMilkTemp, 600, 1_000);
    let mut gone = CoreOutput::default();
    for t in [1_100, 1_200, 1_300] {
        add(&mut gone, wired(&mut core, 0.0, t));
    }
    assert_eq!(targets(&gone), [0]);
}

/// The Bengle takes no target over 85 °C: the app stops there too, so the
/// two never differ (#1095).
#[test]
fn a_target_past_the_bengles_own_limit_is_85() {
    let (mut core, _) = bengle(0);
    let _ = mmr(&mut core, MmrRegister::TargetMilkTemp, 0, 600);
    let out = core.set_milk_stop_target(Some(95.0));
    assert_eq!(targets(&out).last(), Some(&850));
    assert_eq!(core.milk_probe_view().target_c, Some(85.0));
    let _ = core.set_milk_stop_target(Some(f32::NAN));
    assert_eq!(core.milk_probe_view().target_c, None, "still off");
}

#[test]
fn only_a_bengle_is_told() {
    let mut core = machine(Some(0));
    let mut out = mmr(&mut core, MmrRegister::MachineModel, 3, 100);
    add(&mut out, with_ble(&mut core, PROBE_ID, 500));
    add(&mut out, core.set_milk_stop_target(Some(55.0)));
    add(&mut out, core.on_tick(1_000));
    assert!(targets(&out).is_empty());
}

/// No write in Steam or any other flow, asleep, or before the link's first
/// state; the latest change goes out on the next Idle.
#[test]
fn the_bengles_target_is_written_only_while_idle() {
    for busy in [STEAM, (4, 5), (6, 5), (15, 5), (16, 7), (0, 0), (18, 13)] {
        let mut core = bengle_confirmed(0);
        let _ = state(&mut core, busy, 1_000);
        let mut held = core.set_milk_stop_target(Some(55.0));
        add(&mut held, core.set_milk_stop_target(Some(58.0)));
        add(&mut held, wired(&mut core, 6.0, 1_500));
        add(&mut held, core.on_tick(2_000));
        assert!(targets(&held).is_empty(), "in {busy:?}");
        let mut idle = state(&mut core, IDLE, 5_000);
        for t in (5_500..20_000).step_by(500) {
            add(&mut idle, wired(&mut core, 6.0, t));
        }
        assert_eq!(targets(&idle).first(), Some(&580), "after {busy:?}");
    }
    let mut core = bengle_confirmed(0);
    let _ = core.de1_link_lost();
    let mut down = core.set_milk_stop_target(Some(55.0));
    add(&mut down, core.on_tick(3_000));
    assert!(targets(&down).is_empty(), "the link is down");
}

/// A Bengle that answers with another value is tried three times, and the
/// app stops its steam.
#[test]
fn a_read_back_mismatch_takes_the_app_path() {
    let (mut core, _) = bengle(0);
    let mut all = mmr(&mut core, MmrRegister::TargetMilkTemp, 0, 600);
    for t in (700..2_000).step_by(100) {
        add(
            &mut all,
            mmr(&mut core, MmrRegister::TargetMilkTemp, 500, t),
        );
    }
    assert_eq!(targets(&all), [600, 600]);
    let _ = state(&mut core, STEAM, 3_000);
    assert_eq!(core.milk_probe_view().path, MilkStopPath::App);
}

/// A reply that never comes: written again after its deadline, bounded.
#[test]
fn a_lost_read_back_is_bounded() {
    let (mut core, _) = bengle(0);
    let mut all = CoreOutput::default();
    for t in (1_000..60_000).step_by(1_000) {
        add(&mut all, wired(&mut core, 5.0, t));
    }
    assert_eq!(targets(&all), [600, 600]);
    assert!(core.milk_probe_view().firmware_pending);
}

/// A firmware update owns the link: the target waits for it.
#[test]
fn the_target_waits_out_a_firmware_update() {
    let mut core = bengle_confirmed(0);
    core.firmware_lock_override = true;
    let _ = core.set_milk_stop_target(Some(55.0));
    core.firmware_lock_override = false;
    assert_eq!(targets(&core.on_tick(2_000)), [550]);
}

// ── The timer backstop (P3) ──────────────────────────────────────────────

/// 200 g in 45 s at 1.5 ml/s.
fn calibrate(core: &mut CremaCore) {
    let _ = core.set_steam_flow(1.5);
    let _ = core
        .add_steam_calibration_point(CalibrationPoint {
            flow_ml_s: 1.5,
            milk_g: 200.0,
            seconds: 45.0,
            finish_c: 60.0,
            at_ms: 1,
            source: CalibrationSource::Guided,
        })
        .unwrap();
}

/// A recipe's Steam step by milk, armed.
fn arm_step(core: &mut CremaCore, step: serde_json::Value) {
    let doc = de1_domain::RecipeDoc::from_value(serde_json::json!({
        "v": 1, "id": "recipe:example", "name": "Example drink",
        "steps": [step, {"id": "s_pour0001", "kind": "pour", "targetWaterG": 50}],
        "createdAt": 1, "updatedAt": 1
    }))
    .unwrap();
    core.user_session.recipe_attribution = true;
    let now = core.recipe_now(core.clock);
    *core.user_session.recipe_run.for_test() = Some(de1_domain::RecipeRun::arm(
        doc,
        de1_domain::RunArm::default(),
        "run:1".to_owned(),
        now,
    ));
}

fn by_milk() -> serde_json::Value {
    serde_json::json!({"id": "s_milk0001", "kind": "steam", "milkG": 200})
}

#[test]
fn a_time_from_milk_is_stretched_behind_a_probe() {
    let stretch = |core: &mut CremaCore, step| {
        calibrate(core);
        arm_step(core, step);
        timeouts(&core.on_tick(1_000))
    };
    // 45 s by milk: × 1.3, past 45 + 10.
    assert_eq!(stretch(&mut ready(), by_milk()), [58.0]);
    // No probe, and a machine Crema may not stop: the time stays the stop.
    assert_eq!(stretch(&mut machine(Some(0)), by_milk()), [45.0]);
    let mut ghc = machine(Some(3));
    let _ = with_ble(&mut ghc, PROBE_ID, 500);
    assert_eq!(stretch(&mut ghc, by_milk()), [45.0]);
    // A time somebody chose is kept.
    let timed = serde_json::json!({"id": "s_milk0001", "kind": "steam", "steamS": 30});
    assert_eq!(stretch(&mut ready(), timed), [30.0]);
}

/// A probe too hot to arm won't stop the steam, so the time isn't stretched
/// until it reads cold milk; while steam runs the first judgement holds.
#[test]
fn a_hot_probe_doesnt_stretch_the_time() {
    let mut core = ready();
    calibrate(&mut core);
    let _ = ble(&mut core, 59.0, 800);
    arm_step(&mut core, by_milk());
    assert_eq!(timeouts(&core.on_tick(1_000)), [45.0]);
    assert!(timeouts(&ble(&mut core, 55.0, 1_500)).is_empty());
    assert_eq!(timeouts(&ble(&mut core, 54.9, 2_000)), [58.0]);
    let _ = state(&mut core, STEAM, 3_000);
    let _ = heat(&mut core, ble, (20.0, 2.0), (3_500, 22_000));
    assert_eq!(core.effective_steam_timeout(60.0), 58.0, "57 °C by now");
}

/// The stretch goes with the probe, on the idle rule.
#[test]
fn losing_the_probe_while_idle_puts_the_time_back() {
    let mut core = ready();
    calibrate(&mut core);
    arm_step(&mut core, by_milk());
    let _ = core.on_tick(1_000);
    assert_eq!(timeouts(&core.disconnect_thermometer()), [45.0]);
}

/// The user's own time is untouched, and "no timeout" gets a bound while a
/// probe stops the steam. A shell echoing that back doesn't change it.
#[test]
fn the_users_own_time_is_kept() {
    let mut core = machine(Some(0));
    let mut all = with_ble(&mut core, PROBE_ID, 500);
    add(&mut all, core.on_tick(1_000));
    assert!(timeouts(&all).is_empty());
    assert_eq!(timeouts(&core.set_steam_time(150.0)), [150.0]);
    assert_eq!(timeouts(&core.set_steam_time(0.0)), [120.0]);
    let echo = SteamHotWaterTargets {
        steam_timeout_s: 120.0,
        ..core
            .user_session
            .steam_hotwater_targets
            .clone()
            .expect("targets")
    };
    let _ = core.set_steam_hotwater_targets(&echo);
    assert_eq!(timeouts(&core.disconnect_thermometer()), [255.0]);
}

/// The 120 s cap holds for a time worked out from milk, whatever longer time
/// the user keeps for themselves.
#[test]
fn a_stretched_time_stays_under_the_cap() {
    let mut core = ready();
    calibrate(&mut core);
    let _ = core.set_steam_time(200.0);
    arm_step(
        &mut core,
        serde_json::json!({"id": "s_milk0001", "kind": "steam", "milkG": 450}),
    );
    // 101 s by milk, 132 s stretched.
    assert_eq!(timeouts(&core.on_tick(1_000)), [120.0]);
}

/// A recipe's Steam step by milk sets the target it stops at, and its measured
/// finish is recorded on the run.
#[test]
fn a_recipe_steps_finish_is_the_target_and_is_measured() {
    let mut core = ready();
    arm_step(
        &mut core,
        serde_json::json!({
            "id": "s_milk0001", "kind": "steam", "milkG": 200, "steamS": 50, "finishC": 50
        }),
    );
    let _ = core.on_tick(900);
    assert_eq!(core.milk_probe_view().target_c, Some(50.0));
    let at = steam_to_stop(&mut core, ble);
    assert!(at < 25_000, "stopped at {at} ms for 50 °C");
    let _ = state(&mut core, PUFFING, at + 500);
    let _ = ble(&mut core, 51.0, at + 1_000);
    let _ = state(&mut core, IDLE, at + 2_000);
    let run = serde_json::to_value(core.user_session.recipe_run.as_ref()).unwrap();
    let finish = run["steps"][0]["finishMeasuredC"]
        .as_f64()
        .expect("measured");
    assert!((finish - 50.0).abs() < 2.0, "{finish}");
}

/// A step "for a time" keeps its time (X57): the finish it happens to carry
/// reaches neither Crema's stop, nor "Stop now", nor a Bengle, and neither
/// does the Steam card's, set while it steams.
#[test]
fn a_step_for_a_time_never_uses_the_probe() {
    for finish in [serde_json::json!(60), serde_json::Value::Null] {
        for (ghc, over_ble) in [(0, true), (3, true), (0, false), (3, false)] {
            let case = format!("finish {finish}, ghc {ghc}, ble {over_ble}");
            let mut core = if over_ble {
                let mut core = machine(Some(ghc));
                let _ = with_ble(&mut core, PROBE_ID, 500);
                core
            } else {
                bengle_confirmed(ghc)
            };
            let feed: Feed = if over_ble { ble } else { wired };
            arm_step(
                &mut core,
                serde_json::json!({
                    "id": "s_milk0001", "kind": "steam", "steamS": 50, "finishC": finish
                }),
            );
            let mut all = core.on_tick(900);
            assert_eq!(timeouts(&all), [50.0], "{case}");
            assert_eq!(targets(&all).last().copied(), (!over_ble).then_some(0));
            let _ = mmr(&mut core, MmrRegister::TargetMilkTemp, 0, 950);
            add(&mut all, state(&mut core, STEAM, 1_000));
            let (out, at) = heat(&mut core, feed, (5.0, 2.0), (1_500, 20_000));
            assert_eq!(at, None, "{case}");
            add(&mut all, out);
            add(&mut all, core.set_milk_stop_target(Some(50.0)));
            let (out, at) = heat(&mut core, feed, (43.0, 1.0), (20_500, 48_000));
            assert_eq!(at, None, "{case}");
            add(&mut all, out);
            let view = core.milk_probe_view();
            assert_eq!(view.status, MilkProbeStatus::Off, "{case}");
            assert_eq!((view.target_c, view.path), (None, MilkStopPath::Off));
            assert!(
                !all.events
                    .iter()
                    .any(|e| matches!(e, Event::StopTriggered { .. })),
                "{case}"
            );
        }
    }
}

/// The calibration sheet's steam runs until the person stops it: a probe
/// neither stops it nor says "Stop now", and the Bengle holds no target.
#[test]
fn no_probe_stops_a_calibration_steam() {
    for (over_ble, ghc) in [(true, 0), (false, 0), (true, 3)] {
        let case = format!("ble={over_ble} ghc={ghc}");
        let (mut core, feed): (CremaCore, Feed) = if over_ble {
            let mut core = machine(Some(ghc));
            let _ = with_ble(&mut core, PROBE_ID, 500);
            (core, ble)
        } else {
            (bengle_confirmed(ghc), wired)
        };
        assert_ne!(core.milk_probe_view().path, MilkStopPath::Off, "{case}");
        let all = core.set_steam_calibrating(true);
        assert_eq!(targets(&all).last().copied(), (!over_ble).then_some(0));
        assert_eq!(timeouts(&all), [120.0], "{case}");
        let _ = mmr(&mut core, MmrRegister::TargetMilkTemp, 0, 950);
        let _ = state(&mut core, STEAM, 1_000);
        let (out, at) = heat(&mut core, feed, (5.0, 2.0), (1_500, 36_500));
        assert_eq!(at, None, "{case}");
        assert!(
            !out.events
                .iter()
                .any(|e| matches!(e, Event::StopTriggered { .. })),
            "{case}"
        );
        let view = core.milk_probe_view();
        assert_eq!(
            (view.status, view.target_c, view.path),
            (MilkProbeStatus::Off, None, MilkStopPath::Off),
            "{case}"
        );
        // Closing the sheet mid-steam changes nothing for this one.
        let _ = core.set_steam_calibrating(false);
        assert_eq!(stops(&feed(&mut core, 76.0, 37_000)), 0, "{case}");
        assert_eq!(status(&core), MilkProbeStatus::Off, "{case}");
        // The next steam is the probe's again.
        let _ = state(&mut core, IDLE, 38_000);
        let _ = core.on_tick(49_000);
        assert_eq!(core.milk_probe_view().target_c, Some(60.0), "{case}");
    }
}

// ── The person's yes (X57) ───────────────────────────────────────────────

/// Taken back while it steams: the timer stops this one, at once and for
/// good, and a cue goes too.
#[test]
fn taking_back_the_yes_leaves_the_steam_to_its_timer() {
    for (ghc, until) in [(0, 20_000), (3, 40_000)] {
        let mut core = machine(Some(ghc));
        let _ = with_ble(&mut core, PROBE_ID, 500);
        let _ = state(&mut core, STEAM, 1_000);
        let _ = heat(&mut core, ble, (5.0, 2.0), (1_500, until));
        let was = match ghc {
            0 => MilkProbeStatus::Armed,
            _ => MilkProbeStatus::StopNow,
        };
        assert_eq!(status(&core), was);
        let out = core.set_milk_stop_target(None);
        assert!(out.commands.is_empty(), "nothing to send mid-steam");
        assert_eq!(status(&core), MilkProbeStatus::Off);
        let (_, at) = heat(&mut core, ble, (45.0, 2.0), (until + 500, 58_000));
        assert_eq!(at, None);
    }
}

/// A stop the DE1 hasn't taken yet is withdrawn with it, the write a shell
/// may still hold included, and never sent again.
#[test]
fn taking_back_the_yes_withdraws_a_stop_still_owed() {
    let mut core = ready();
    let at = steam_to_stop(&mut core, ble);
    let out = core.set_milk_stop_target(None);
    assert_eq!(out.commands, [Command::CancelStop]);
    let mut all = CoreOutput::default();
    for t in (at + 500..at + 15_000).step_by(500) {
        add(&mut all, ble(&mut core, 70.0, t));
        add(&mut all, core.on_tick(t + 100));
    }
    assert_eq!(stops(&all), 0);
    assert_eq!(status(&core), MilkProbeStatus::Off);
    // The user's own Stop is never withdrawn.
    let mut core = ready();
    let _ = state(&mut core, STEAM, 1_000);
    let _ = core.request_machine_state(MachineState::Idle);
    assert!(core.set_milk_stop_target(None).commands.is_empty());
}

/// Nothing makes a running steam longer: a higher "Stop at" is the next
/// one's.
#[test]
fn a_higher_stop_at_waits_for_the_next_steam() {
    let mut core = ready();
    let _ = state(&mut core, STEAM, 1_000);
    let _ = heat(&mut core, ble, (5.0, 2.0), (1_500, 10_000));
    let _ = core.set_milk_stop_target(Some(75.0));
    assert_eq!(core.milk_probe_view().target_c, Some(60.0));
    let (_, at) = heat(&mut core, ble, (23.0, 2.0), (10_500, 50_000));
    let at = at.expect("a stop");
    assert!(at < 30_000, "{at}");
    let _ = state(&mut core, IDLE, at + 1_000);
    assert_eq!(core.milk_probe_view().target_c, Some(75.0));
}

// ── −5 s with the probe in charge ────────────────────────────────────────

/// The probe's stop comes 5 s sooner: a lower temperature for this steam
/// only, and the DE1's timer keeps its time.
#[test]
fn five_seconds_less_moves_the_probes_stop() {
    let mut core = ready();
    let usual = steam_to_stop(&mut core, ble);
    let _ = state(&mut core, IDLE, usual + 1_000);
    let _ = core.on_tick(usual + 15_000);

    let mut core = ready();
    let _ = state(&mut core, STEAM, 1_000);
    let _ = heat(&mut core, ble, (5.0, 2.0), (1_500, 15_000));
    let tap = core.steam_stop_sooner();
    assert!(tap.commands.is_empty(), "{tap:?}");
    let view = core.milk_probe_view();
    assert!((view.target_c.unwrap() - 50.0).abs() < 0.1, "{view:?}");
    assert_eq!((view.sooner_s, view.sooner_than_c), (Some(5.0), Some(60.0)));
    assert_eq!(view.timer_s, Some(60.0), "the DE1's own");
    let (_, at) = heat(&mut core, ble, (33.0, 2.0), (15_500, 50_000));
    assert_eq!(at, Some(usual - 5_000));
    let _ = state(&mut core, IDLE, usual);
    let view = core.milk_probe_view();
    assert_eq!((view.target_c, view.sooner_s), (Some(60.0), None));
}

/// With less than 5 s to go it stops now; and it still counts for the timer
/// when the probe is lost after it.
#[test]
fn five_seconds_less_near_the_end_or_before_a_lost_probe() {
    let mut core = ready();
    let _ = state(&mut core, STEAM, 1_000);
    let _ = heat(&mut core, ble, (5.0, 2.0), (1_500, 26_000));
    assert_eq!(stops(&core.steam_stop_sooner()), 1);
    assert_eq!(status(&core), MilkProbeStatus::Stopping);

    let mut core = ready();
    let _ = state(&mut core, STEAM, 1_000);
    let _ = heat(&mut core, ble, (5.0, 1.0), (1_500, 10_000));
    let _ = core.steam_stop_sooner();
    let _ = core.disconnect_thermometer();
    assert_eq!(status(&core), MilkProbeStatus::ProbeLost);
    assert_eq!(stops(&core.on_tick(55_900)), 0);
    assert_eq!(stops(&core.on_tick(56_000)), 1, "5 s before the 60 s");
}

// ── What the cards show ──────────────────────────────────────────────────

#[test]
fn the_view_says_the_timer_behind_the_probe() {
    let mut core = ready();
    let _ = core.on_tick(900);
    let view = core.milk_probe_view();
    assert_eq!((view.timer_s, view.timer_from_milk), (Some(60.0), false));
    calibrate(&mut core);
    arm_step(&mut core, by_milk());
    let _ = core.on_tick(1_000);
    let view = core.milk_probe_view();
    assert_eq!((view.timer_s, view.timer_from_milk), (Some(58.0), true));
    // Hot from the last jug: said before the steam, and no longer timer.
    let _ = ble(&mut core, 58.0, 1_500);
    let _ = core.on_tick(1_600);
    let view = core.milk_probe_view();
    assert_eq!(view.status, MilkProbeStatus::ProbeHot);
    assert_eq!(view.timer_s, Some(45.0));
}

/// "Stopped at 60 °C", at once; its peak when that is known; gone with the
/// next steam.
#[test]
fn the_view_keeps_the_last_steam() {
    let mut core = ready();
    let at = steam_to_stop(&mut core, ble);
    let _ = ble(&mut core, 61.0, at + 500);
    let _ = state(&mut core, IDLE, at + 1_000);
    let done = core.milk_probe_view().done.expect("done");
    assert_eq!(done.stop, MilkStopCause::Probe);
    assert!(done.reading_at_stop_c.is_some_and(|c| c > 59.0));
    assert_eq!(done.peak_after_stop_c, None);
    let _ = ble(&mut core, 63.0, at + 4_000);
    assert_eq!(
        core.milk_probe_view().done.unwrap().peak_after_stop_c,
        None,
        "not while it may still rise"
    );
    let _ = core.on_tick(at + 12_000);
    let done = core.milk_probe_view().done.unwrap();
    assert_eq!(done.peak_after_stop_c, Some(63.0));
    let _ = state(&mut core, STEAM, at + 20_000);
    let _ = core.on_tick(at + 20_100);
    assert_eq!(core.milk_probe_view().done, None);
}

/// The recipe editor's Backstop: only for a step by milk, and only where a
/// probe would stop it.
#[test]
fn a_steps_preview_says_its_backstop() {
    let step = |v| {
        let step = de1_domain::RecipeStep::from_value(v, "");
        let de1_domain::StepKind::Steam(steam) = step.kind else {
            panic!("a steam step");
        };
        steam
    };
    let timed = serde_json::json!({"id": "s_milk0001", "kind": "steam", "steamS": 30});
    let backstop = |core: &mut CremaCore, v| {
        calibrate(core);
        core.steam_step_preview(&step(v)).backstop_s
    };
    assert_eq!(backstop(&mut ready(), by_milk()), Some(58.0));
    assert_eq!(backstop(&mut ready(), timed), None);
    assert_eq!(backstop(&mut machine(Some(0)), by_milk()), None, "no probe");
    assert_eq!(backstop(&mut bengle_confirmed(3), by_milk()), Some(58.0));
    let mut ghc = machine(Some(3));
    let _ = with_ble(&mut ghc, PROBE_ID, 500);
    assert_eq!(backstop(&mut ghc, by_milk()), None, "only a cue");
    let mut off = ready();
    let _ = off.set_milk_stop_target(None);
    assert_eq!(backstop(&mut off, by_milk()), None, "no yes");
}

/// Nothing a probe reads stops or changes a steam until a shell turns the
/// stop on, a recipe's Steam step with its own finish included: no stop, no
/// "Stop now", no target in a Bengle and no stretched time. The same with the
/// stop turned off, and after a reset of a core that had it on.
#[test]
fn until_it_is_turned_on_the_stop_is_off_for_a_recipe_step_too() {
    let by_default = |ghc| machine_off(Some(ghc));
    let turned_off = |ghc| {
        let mut core = machine(Some(ghc));
        let _ = core.set_milk_stop_target(None);
        core
    };
    let after_reset = |ghc| {
        let mut core = machine(Some(ghc));
        let _ = core.reset();
        settle(&mut core, Some(ghc));
        core
    };
    let starts: [(&str, &dyn Fn(u32) -> CremaCore); 3] = [
        ("new", &by_default),
        ("off", &turned_off),
        ("reset", &after_reset),
    ];
    for (start, core_for) in starts {
        // With no Group Head Controller the app could stop; with one it
        // would show "Stop now".
        for ghc in [0, 3] {
            for over_ble in [true, false] {
                let case = format!("{start}, ghc {ghc}, ble {over_ble}");
                let mut core = core_for(ghc);
                calibrate(&mut core);
                let mut all = CoreOutput::default();
                let feed: Feed = if over_ble {
                    add(&mut all, with_ble(&mut core, PROBE_ID, 500));
                    ble
                } else {
                    add(
                        &mut all,
                        mmr(&mut core, MmrRegister::MachineModel, BENGLE, 100),
                    );
                    add(&mut all, wired(&mut core, 5.0, 500));
                    wired
                };
                arm_step(
                    &mut core,
                    serde_json::json!({
                        "id": "s_milk0001", "kind": "steam", "milkG": 200, "finishC": 50
                    }),
                );
                add(&mut all, core.on_tick(900));
                let set = timeouts(&all).last().copied().expect("a time from milk");
                assert!(set < 45.1, "{case}: {set} s is stretched");
                if !over_ble {
                    add(
                        &mut all,
                        mmr(&mut core, MmrRegister::TargetMilkTemp, 0, 1_000),
                    );
                }
                add(&mut all, state(&mut core, STEAM, 1_100));
                let (out, at) = heat(&mut core, feed, (5.0, 2.0), (1_500, 41_500));
                add(&mut all, out);
                assert_eq!(at, None, "{case}");
                assert_eq!(stops(&all), 0, "{case}");
                let cleared: &[u32] = if over_ble { &[] } else { &[0] };
                assert_eq!(targets(&all), cleared, "{case}: the connect's clear alone");
                for event in &all.events {
                    if let Event::MilkProbe { view } = event {
                        assert_eq!(view.target_c, None, "{case}");
                        assert!(
                            !matches!(
                                view.status,
                                MilkProbeStatus::Armed
                                    | MilkProbeStatus::Stopping
                                    | MilkProbeStatus::StopNow
                            ),
                            "{case}: {:?}",
                            view.status
                        );
                    }
                }
                assert!(
                    core.milk_probe_view().milk_c > Some(80.0),
                    "{case}: it reads"
                );
            }
        }
    }
}

// ── What a session leaves (spec §3.6) ────────────────────────────────────

/// A whole steam the probe stops, from `t0`: 5 °C up 2 °C/s, honoured 1 s
/// after the stop, with carryover. Everything, the record window included.
#[allow(clippy::cast_precision_loss)]
fn whole_steam(core: &mut CremaCore, t0: u64) -> CoreOutput {
    let mut all = state(core, STEAM, t0);
    let (out, at) = heat(core, ble, (5.0, 2.0), (t0 + 500, t0 + 50_000));
    add(&mut all, out);
    let at = at.expect("a stop");
    let c = 5.0 + 2.0 * (at - t0 - 500) as f32 / 1000.0;
    add(&mut all, ble(core, c + 1.0, at + 500));
    add(&mut all, state(core, PUFFING, at + 1_000));
    add(&mut all, ble(core, c + 2.5, at + 1_250));
    add(&mut all, ble(core, c + 3.0, at + 1_750));
    add(&mut all, state(core, IDLE, at + 3_000));
    add(&mut all, ble(core, c + 5.0, at + 5_000));
    for t in (at + 6_000..=at + 13_000).step_by(1_000) {
        add(&mut all, ble(core, c + 4.0, t));
    }
    all
}

#[test]
fn a_session_is_recorded_once_on_its_stop() {
    let mut core = ready();
    let out = whole_steam(&mut core, 1_000);
    let got = records(&out);
    assert_eq!(got.len(), 1);
    let (at_ms, record) = &got[0];
    assert_eq!(record.source, ProbeSource::DecentTemp);
    assert_eq!(record.path, MilkStopPath::App);
    assert_eq!(record.stop, MilkStopCause::Probe);
    assert_eq!(record.target_c, Some(60.0));
    let finish = record.reading_at_stop_c.expect("a finish");
    let peak = record.peak_after_stop_c.expect("a peak");
    assert!(peak > finish && finish > 58.0, "{finish} then {peak}");
    // On the stop it belongs to, in the document that is saved.
    let doc = de1_domain::SteamCalibrationDoc::load_json(Some(&core.steam_calibration_json()));
    let stop = &doc.machines[&SERIAL.to_string()].stops[0];
    assert_eq!(stop.at_ms, *at_ms);
    assert_eq!(stop.milk_probe.as_ref(), Some(record));
    // Nothing more comes of it.
    let mut later = CoreOutput::default();
    for t in (60_000..120_000).step_by(1_000) {
        add(&mut later, core.on_tick(t));
    }
    assert!(records(&later).is_empty());
    assert_eq!(lead_changes(&out) + lead_changes(&later), 1);
}

/// The lead is taught to the thermometer that fired, even when another one is
/// connected, or the DE1 link is reset, before the record is made.
#[test]
fn the_lead_is_the_thermometers_that_fired() {
    for reset in [false, true] {
        let mut core = ready();
        let at = steam_to_stop(&mut core, ble);
        let _ = ble(&mut core, 62.0, at + 500);
        let _ = state(&mut core, PUFFING, at + 800);
        let _ = ble(&mut core, 62.5, at + 1_000);
        let _ = ble(&mut core, 63.0, at + 1_500);
        let _ = state(&mut core, IDLE, at + 2_000);
        let _ = core.disconnect_thermometer();
        let _ = with_ble(&mut core, "thermometer-b", at + 2_500);
        if reset {
            let _ = core.reset();
        }
        let mut out = CoreOutput::default();
        for t in (at + 3_000..at + 20_000).step_by(1_000) {
            add(&mut out, core.on_tick(t));
        }
        assert_eq!(records(&out).len(), 1);
        assert_eq!(lead_changes(&out), 1);
        let leads: serde_json::Value = serde_json::from_str(&core.milk_lead_json()).unwrap();
        let devices = leads["devices"].as_object().unwrap();
        assert_eq!(devices.keys().collect::<Vec<_>>(), [PROBE_ID]);
    }
}

/// Three alike sessions change the lead in use, and the document carries it
/// whole to a fresh core.
#[test]
fn the_lead_is_learned_and_restored() {
    let mut core = ready();
    let mut changes = 0;
    for i in 0..3_u64 {
        let t0 = 1_000 + i * 100_000;
        // The silent link was dropped and came back, in cold milk.
        let _ = with_ble(&mut core, PROBE_ID, t0 - 400);
        changes += lead_changes(&whole_steam(&mut core, t0));
    }
    assert_eq!(changes, 3);
    let saved = core.milk_lead_json();
    let mut next = CremaCore::new();
    next.load_milk_lead_json(Some(&saved));
    assert_eq!(next.milk_lead_json(), saved);
    next.load_milk_lead_json(Some("not json"));
    assert_eq!(next.milk_lead_json(), CremaCore::new().milk_lead_json());
}

/// The user's Stop, the timer, and a link that dropped teach nothing.
#[test]
fn only_an_honoured_probe_stop_teaches() {
    let finish = |core: &mut CremaCore, end: u64| {
        let mut out = state(core, IDLE, end);
        for t in (end + 500..end + 12_000).step_by(500) {
            add(&mut out, ble(core, 50.0, t));
        }
        assert_eq!(lead_changes(&out), 0);
        records(&out)[0].1.stop
    };
    let mut core = ready();
    let _ = state(&mut core, STEAM, 1_000);
    let _ = heat(&mut core, ble, (5.0, 2.0), (1_500, 20_000));
    let _ = core.request_machine_state(MachineState::Idle);
    assert_eq!(finish(&mut core, 21_000), MilkStopCause::User);

    let mut core = ready();
    let _ = state(&mut core, STEAM, 1_000);
    let _ = heat(&mut core, ble, (5.0, 0.5), (1_500, 60_500));
    assert_eq!(finish(&mut core, 61_000), MilkStopCause::Timer);

    // The stop went out, and the DE1 ignored it until its own timer (#1095).
    let mut core = ready();
    let _ = steam_to_stop(&mut core, ble);
    assert_eq!(finish(&mut core, 61_000), MilkStopCause::Timer);
    let doc = de1_domain::SteamCalibrationDoc::load_json(Some(&core.steam_calibration_json()));
    assert_eq!(
        doc.machines[&SERIAL.to_string()].stops[0].by,
        de1_domain::SteamStopBy::Machine
    );

    let mut core = ready();
    let at = steam_to_stop(&mut core, ble);
    let _ = core.de1_link_lost();
    assert_ne!(finish(&mut core, at + 2_000), MilkStopCause::Probe);
}

/// #1095: a steam time whose write failed may not be on the DE1. A stop by the
/// probe past it is the probe's: neither the time before the write nor the one
/// in it can be said to have ended the steam.
#[test]
fn a_time_in_doubt_never_takes_the_probes_stop() {
    for (before, after) in [(60.0, 20.0), (20.0, 60.0)] {
        let mut core = ready();
        let written = |out: &CoreOutput| {
            out.commands.iter().find_map(|c| match c {
                Command::WriteCharacteristic {
                    target: WriteTarget::De1ShotSettingsWhenIdle,
                    data,
                    ..
                } => Some(data.clone()),
                _ => None,
            })
        };
        if let Some(data) = written(&core.set_steam_time(before)) {
            let _ = core.shot_settings_write_result(&data, true);
        }
        let data = written(&core.set_steam_time(after)).expect("a write");
        let again = written(&core.shot_settings_write_unknown(&data));
        let at = steam_to_stop(&mut core, ble);
        if let Some(data) = again {
            let _ = core.shot_settings_write_unknown(&data);
        }
        assert!(at > 22_000, "past 20 s of steam: {at}");
        let mut out = state(&mut core, IDLE, at + 500);
        add(&mut out, core.on_tick(at + 15_000));
        assert_eq!(records(&out)[0].1.stop, MilkStopCause::Probe, "{before}");
        let doc = de1_domain::SteamCalibrationDoc::load_json(Some(&core.steam_calibration_json()));
        assert_eq!(
            doc.machines[&SERIAL.to_string()].stops[0].by,
            de1_domain::SteamStopBy::Probe,
            "{before}"
        );
    }
}

/// "Learn from my stops" (#848): a steam the probe ended, Crema's or the
/// Bengle's own, teaches nothing. The user's Stop with a probe in the milk
/// does, and so does the group head where no probe stops the steam.
#[test]
fn only_the_users_stop_teaches_the_calibration() {
    let taught = |mut core: CremaCore, stop: fn(&mut CremaCore)| {
        core.set_wall_clock(0, 1_700_000_000_000);
        core.set_steam_learn_from_stops(true);
        calibrate(&mut core);
        core.steam_milk
            .weighed_for_test(142.0, Duration::from_millis(900));
        stop(&mut core);
        core.steam_calibration().points.len() == 2
    };
    let probe: fn(&mut CremaCore) = |core| {
        let at = steam_to_stop(core, ble);
        let _ = state(core, IDLE, at + 500);
    };
    let user: fn(&mut CremaCore) = |core| {
        let _ = state(core, STEAM, 1_000);
        let _ = core.on_tick(25_000);
        let _ = core.request_machine_state(de1_protocol::MachineState::Idle);
        let _ = state(core, IDLE, 25_000);
    };
    let at_the_machine: fn(&mut CremaCore) = |core| {
        let _ = state(core, STEAM, 1_000);
        let _ = state(core, IDLE, 25_000);
    };
    assert!(!taught(ready(), probe));
    assert!(taught(ready(), user));
    assert!(!taught(bengle_confirmed(3), at_the_machine));
    assert!(taught(bengle_confirmed(0), user));
    assert!(taught(machine(Some(3)), at_the_machine));
}

/// The second tap of two-tap steam, after the probe's stop, only purges.
#[test]
fn a_purge_tap_is_not_the_users_stop() {
    let mut core = ready();
    let at = steam_to_stop(&mut core, ble);
    let _ = state(&mut core, (5, 18), at + 500);
    let _ = core.request_machine_state(MachineState::Idle);
    let mut out = state(&mut core, IDLE, at + 2_000);
    add(&mut out, core.on_tick(at + 15_000));
    assert_eq!(records(&out)[0].1.stop, MilkStopCause::Probe);
}

/// The steam samples carry the milk temperature.
#[test]
fn steam_samples_carry_the_milk() {
    let mut core = ready();
    let _ = ble(&mut core, 42.0, 900);
    assert_eq!(core.milk_now_c(), Some(42.0));
    let _ = core.on_tick(6_500);
    assert_eq!(core.milk_now_c(), None, "an old reading is no reading");
}

// ── Devices ──────────────────────────────────────────────────────────────

#[test]
fn thermometers_join_the_scan() {
    let one = |name: &str| identify_device(name, &[]).expect("a thermometer");
    assert_eq!(one("Decent Temp 1A2B").kind, DeviceKind::Thermometer);
    assert_eq!(one("MEATER+ 1234").model, "meater");
    let by_service = identify_device("Renamed", &[meater::SERVICE.to_owned()]).unwrap();
    assert_eq!(by_service.model, "meater");
    let filters = device_scan_filters(Some(DeviceKind::Thermometer));
    assert_eq!(filters.name_prefixes, ["Decent Temp", "MEATER"]);
    assert!(
        device_scan_filters(None)
            .service_uuids
            .contains(&meater::SERVICE)
    );
}

#[test]
fn an_unknown_device_is_no_thermometer() {
    let mut core = machine(Some(0));
    assert_eq!(core.connect_thermometer("x", &["abcd".to_owned()]), None);
    assert_eq!(core.thermometer_uuids(), None);
    assert!(ble(&mut core, 20.0, 1_000).events.is_empty());
}

/// The view goes out on a change the card shows, not on every reading.
#[test]
fn the_view_is_sent_when_it_changes() {
    let views = |out: &CoreOutput| {
        out.events
            .iter()
            .filter(|e| matches!(e, Event::MilkProbe { .. }))
            .count()
    };
    let mut core = machine(Some(0));
    assert_eq!(views(&core.on_tick(100)), 0, "nothing before a probe");
    assert_eq!(views(&with_ble(&mut core, PROBE_ID, 500)), 1);
    assert_eq!(views(&ble(&mut core, 5.04, 1_000)), 0);
    assert_eq!(views(&ble(&mut core, 5.5, 1_500)), 1);
    assert_eq!(views(&core.disconnect_thermometer()), 1);
    assert_eq!(status(&core), MilkProbeStatus::NoProbe);
}

/// The DE1's link goes (a shell's disconnect calls `reset`, after which
/// nothing ticks the core): the wired probe leaves the view with it.
#[test]
fn a_lost_bengle_takes_its_wired_probe_out_of_the_view() {
    let (mut core, _) = bengle(0);
    assert_ne!(status(&core), MilkProbeStatus::NoProbe, "control");
    let last = |out: &CoreOutput| {
        out.events.iter().rev().find_map(|e| match e {
            Event::MilkProbe { view } => Some(view.status),
            _ => None,
        })
    };
    assert_eq!(last(&core.reset()), Some(MilkProbeStatus::NoProbe));
    assert_eq!(status(&core), MilkProbeStatus::NoProbe);
}
