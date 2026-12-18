//! Steam time from milk weight through the core (SM1, #847): the idle-only
//! write, the typed-over time, the switch, the eco lift (never with steam
//! off), the stop records and the per-DE1 calibration.
#![allow(clippy::cast_precision_loss)]

use de1_domain::{
    CalibrationPoint, CalibrationSource, Container, ContainerShape, Contents, SteamStopBy,
};
use de1_protocol::{MmrRegister, ShotSettings};

use crate::scale_trust_tests::bookoo;
use crate::steam_milk::{SteamMilkStatus, SteamMilkView};
use crate::*;

const SERIAL: u32 = 4242;
const JUG_G: f32 = 226.0;

fn jug(capacity_g: Option<f32>) -> Container {
    Container {
        id: "container:jug".to_owned(),
        name: "Small jug".to_owned(),
        empty_g: JUG_G,
        capacity_g,
        shape: ContainerShape::Jug,
        usual_scale: ContainerShape::Jug.default_usual_scale(),
        usual_contents: Some(Contents::Milk),
        ..Container::default()
    }
}

fn targets(steam_temp_c: f32, steam_timeout_s: f32) -> SteamHotWaterTargets {
    SteamHotWaterTargets {
        steam_temp_c,
        steam_timeout_s,
        hot_water_temp_c: 80.0,
        hot_water: de1_domain::HotWaterDose::default(),
    }
}

fn state(core: &mut CremaCore, s: u8, sub: u8, now_ms: u64) -> CoreOutput {
    core.on_notification(Source::De1State, &[s, sub], now_ms)
}

fn mmr(core: &mut CremaCore, register: MmrRegister, value: u32, t: u64) -> CoreOutput {
    let addr = register.address().to_be_bytes();
    let mut data = vec![4, addr[1], addr[2], addr[3]];
    data.extend_from_slice(&value.to_le_bytes());
    data.resize(20, 0);
    core.on_notification(Source::De1MmrRead, &data, t)
}

/// 200 g in 45 s at 1.5 ml/s: 0.225 s/g.
fn point() -> CalibrationPoint {
    CalibrationPoint {
        flow_ml_s: 1.5,
        milk_g: 200.0,
        seconds: 45.0,
        finish_c: 60.0,
        at_ms: 1,
        source: CalibrationSource::Guided,
    }
}

/// A settled DE1 (`SERIAL`), Idle, steam at 148 °C for 60 s by hand, flow
/// 1.5 ml/s, calibrated, a Bookoo on the cup scale and the milk jug in the
/// library.
fn ready() -> CremaCore {
    let mut core = CremaCore::new();
    core.set_ghc_info_for_test(Some(0));
    core.link.settled = true;
    let _ = state(&mut core, 2, 0, 0);
    let _ = core.set_steam_hotwater_targets(&targets(148.0, 60.0));
    let _ = mmr(&mut core, MmrRegister::SerialNumber, SERIAL, 0);
    let _ = core.set_steam_flow(1.5);
    core.add_steam_calibration_point(point()).unwrap();
    core.connect_scale("BOOKOO_SC", &[]);
    core.set_containers(vec![jug(Some(600.0))]);
    // The scale's first reading makes it operational: the packet's hot-water
    // backstop moves now, not in a test's weigh.
    let _ = core.on_notification(Source::ScaleWeight, &bookoo(0.0), 0);
    core
}

/// Hold `g` on the cup scale at 10 Hz over `[from, to]`; every output.
fn hold(core: &mut CremaCore, g: f32, from: u64, to: u64) -> CoreOutput {
    let mut out = CoreOutput::default();
    for t in (from..=to).step_by(100) {
        let o = core.on_notification(Source::ScaleWeight, &bookoo(g), t);
        out.events.extend(o.events);
        out.commands.extend(o.commands);
    }
    out
}

/// The empty jug placed on a zeroed scale and recognised: from `at`, 2.7 s.
fn place_jug(core: &mut CremaCore, at: u64) -> CoreOutput {
    let mut out = hold(core, 0.0, at, at + 1_200);
    let o = hold(core, JUG_G + 0.3, at + 1_300, at + 2_700);
    out.events.extend(o.events);
    out.commands.extend(o.commands);
    out
}

/// The jug placed, then `milk_g` poured and held steady: from `at`, 4.5 s.
fn weigh(core: &mut CremaCore, milk_g: f32, at: u64) -> CoreOutput {
    let mut out = place_jug(core, at);
    let o = hold(core, JUG_G + 0.3 + milk_g, at + 2_800, at + 4_500);
    out.events.extend(o.events);
    out.commands.extend(o.commands);
    out
}

fn packets(out: &CoreOutput) -> Vec<ShotSettings> {
    out.commands
        .iter()
        .filter_map(|c| match c {
            Command::WriteCharacteristic {
                target: WriteTarget::De1ShotSettings,
                data,
            } => ShotSettings::decode(data).ok(),
            _ => None,
        })
        .collect()
}

fn timeouts(out: &CoreOutput) -> Vec<f32> {
    packets(out).iter().map(|p| p.steam_timeout_s).collect()
}

/// The steam timeouts written other than the user's own 60 s (a packet
/// also moves for the hot-water backstop as the scale comes and goes).
fn milk_times(out: &CoreOutput) -> Vec<f32> {
    timeouts(out).into_iter().filter(|&t| t != 60.0).collect()
}

fn view(out: &CoreOutput) -> Option<SteamMilkView> {
    out.events.iter().rev().find_map(|e| match e {
        Event::SteamFromMilk { view } => Some(view.clone()),
        _ => None,
    })
}

fn status(core: &CremaCore) -> SteamMilkStatus {
    core.steam_from_milk_view().status
}

fn eco_lifts(out: &CoreOutput) -> usize {
    out.events
        .iter()
        .filter(|e| matches!(e, Event::SteamEcoModeChanged { eco: false }))
        .count()
}

fn stop_records(out: &CoreOutput) -> Vec<de1_domain::SteamStopRecord> {
    out.events
        .iter()
        .filter_map(|e| match e {
            Event::SteamStopRecorded { record } => Some(record.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_steady_milk_weigh_sets_the_steam_time_while_idle() {
    let mut core = ready();
    let out = weigh(&mut core, 142.0, 1_000);
    // 142 g × 0.225 s/g = 31.95 s: the DE1 holds whole seconds.
    assert_eq!(timeouts(&out), [32.0]);
    let v = view(&out).unwrap();
    assert_eq!(v.status, SteamMilkStatus::Set);
    assert_eq!(v.applied_s, Some(32.0));
    assert!((v.applied_milk_g.unwrap() - 142.0).abs() < 0.5);
    // Steady on: nothing more is written.
    assert!(milk_times(&hold(&mut core, JUG_G + 142.3, 4_600, 8_000)).is_empty());
    // The read-back shows the time set (a remote sees it).
    let shown = core.set_steam_hotwater_targets(&targets(148.0, 60.0));
    assert!(shown.events.iter().any(|e| matches!(
        e,
        Event::ShotSettingsRead { steam_timeout, .. } if *steam_timeout == 32.0
    )));
    // The jug lifted: the time stays.
    let lifted = hold(&mut core, 0.0, 8_100, 10_000);
    assert!(milk_times(&lifted).is_empty());
    assert_eq!(view(&lifted).unwrap().status, SteamMilkStatus::NoMilk);
    assert_eq!(view(&lifted).unwrap().applied_s, Some(32.0));
}

#[test]
fn a_weigh_while_steaming_is_set_once_the_de1_is_idle() {
    let mut core = ready();
    let _ = place_jug(&mut core, 1_000);
    // Steam starts before the milk is steady.
    let _ = state(&mut core, 5, 7, 3_000);
    let out = hold(&mut core, JUG_G + 142.3, 3_100, 5_000);
    assert!(milk_times(&out).is_empty(), "no timeout write mid-steam");
    assert_eq!(view(&out).unwrap().status, SteamMilkStatus::Waiting);
    // Puffing and the purge: still Steam.
    assert!(milk_times(&state(&mut core, 5, 20, 6_000)).is_empty());
    assert!(
        timeouts(&state(&mut core, 2, 0, 7_000))
            .iter()
            .all(|&t| t == 60.0)
    );
    // The next steady reading on an idle DE1 sets it.
    let idle = hold(&mut core, JUG_G + 142.3, 7_100, 7_300);
    assert_eq!(timeouts(&idle), [32.0], "set after this one");
}

#[test]
fn a_weigh_while_asleep_waits_for_idle() {
    let mut core = ready();
    let _ = state(&mut core, 0, 0, 500);
    let out = weigh(&mut core, 142.0, 1_000);
    assert!(milk_times(&out).is_empty());
    let _ = state(&mut core, 2, 0, 7_000);
    assert_eq!(
        timeouts(&hold(&mut core, JUG_G + 142.3, 7_100, 7_300)),
        [32.0]
    );
}

#[test]
fn typing_over_is_manual_until_the_next_weigh() {
    let mut core = ready();
    let _ = weigh(&mut core, 142.0, 1_000);
    // A shell echoing the time set is not an edit.
    let echo = core.set_steam_hotwater_targets(&targets(148.0, 32.0));
    assert!(milk_times(&echo).is_empty());
    assert_eq!(status(&core), SteamMilkStatus::Set);
    // A hot-water edit carrying the user's own time isn't one either.
    let other = core.set_steam_hotwater_targets(&targets(148.0, 60.0));
    assert!(milk_times(&other).is_empty());
    // Typed over.
    let typed = core.set_steam_hotwater_targets(&targets(148.0, 20.0));
    assert_eq!(timeouts(&typed), [20.0]);
    assert_eq!(status(&core), SteamMilkStatus::Manual);
    // The same milk stays manual.
    assert!(milk_times(&hold(&mut core, JUG_G + 142.3, 5_000, 7_000)).is_empty());
    // More milk is the next weigh.
    let more = hold(&mut core, JUG_G + 160.3, 7_100, 9_000);
    assert_eq!(timeouts(&more), [36.0]);
    assert_eq!(status(&core), SteamMilkStatus::Set);
}

#[test]
fn turning_it_off_restores_the_users_time_on_the_idle_rule() {
    let mut core = ready();
    let _ = weigh(&mut core, 142.0, 1_000);
    let _ = state(&mut core, 5, 7, 5_000);
    let off = core.set_steam_from_milk(false);
    assert!(timeouts(&off).is_empty(), "not mid-steam");
    assert_eq!(timeouts(&state(&mut core, 2, 0, 6_000)), [60.0]);
    assert_eq!(status(&core), SteamMilkStatus::Off);
    // Off computes nothing.
    assert!(milk_times(&hold(&mut core, JUG_G + 170.3, 6_100, 8_000)).is_empty());
    // Back on, the milk sets it again.
    let on = core.set_steam_from_milk(true);
    assert_eq!(timeouts(&on), [38.0]);
}

#[test]
fn too_little_over_capacity_or_uncalibrated_writes_nothing() {
    let mut core = ready();
    let out = weigh(&mut core, 40.0, 1_000);
    assert!(milk_times(&out).is_empty());
    assert_eq!(view(&out).unwrap().status, SteamMilkStatus::TooLittle);

    let mut core = ready();
    core.set_containers(vec![jug(Some(300.0))]);
    let out = weigh(&mut core, 320.0, 1_000);
    assert!(milk_times(&out).is_empty());
    assert_eq!(view(&out).unwrap().status, SteamMilkStatus::OverCapacity);

    // A flow off the calibration: no extrapolation.
    let mut core = ready();
    let _ = core.set_steam_flow(2.0);
    let out = weigh(&mut core, 142.0, 1_000);
    assert!(milk_times(&out).is_empty());
    assert_eq!(
        view(&out).unwrap().status,
        SteamMilkStatus::FlowNotCalibrated
    );

    // Another DE1 has no calibration.
    let mut core = ready();
    let _ = mmr(&mut core, MmrRegister::SerialNumber, SERIAL + 1, 500);
    let out = weigh(&mut core, 142.0, 1_000);
    assert!(milk_times(&out).is_empty());
    assert_eq!(view(&out).unwrap().status, SteamMilkStatus::NotCalibrated);
}

#[test]
fn a_change_of_flow_recomputes() {
    let mut core = ready();
    let mut fast = point();
    fast.flow_ml_s = 2.5;
    fast.seconds = 25.0;
    fast.at_ms = 2;
    core.add_steam_calibration_point(fast).unwrap();
    let _ = weigh(&mut core, 200.0, 1_000);
    // 200 g: 45 s at 1.5, 25 s at 2.5, 35 s at 2.0.
    let out = core.set_steam_flow(2.0);
    assert_eq!(timeouts(&out), [35.0]);
}

#[test]
fn milk_lifts_eco_and_never_lights_steam_that_is_off() {
    let mut core = ready();
    let _ = core.enable_steam_eco_mode(true, 0);
    let engaged = core.on_tick(600_000);
    assert_eq!(packets(&engaged)[0].steam_temp_c, 136.0);
    let out = weigh(&mut core, 142.0, 601_000);
    assert_eq!(eco_lifts(&out), 1, "milk on the scale lifts eco");
    assert_eq!(packets(&out).last().unwrap().steam_temp_c, 148.0);
    // The same milk steady on lifts nothing more: eco may engage again.
    let _ = core.on_tick(1_300_000);
    assert_eq!(
        eco_lifts(&hold(&mut core, JUG_G + 142.3, 1_300_100, 1_302_000)),
        0
    );

    // Steam off (0 °C): a weigh computes nothing and lifts nothing.
    let mut core = ready();
    let _ = core.enable_steam_eco_mode(true, 0);
    let _ = core.set_steam_hotwater_targets(&targets(0.0, 60.0));
    let _ = core.on_tick(600_000);
    let out = weigh(&mut core, 142.0, 601_000);
    assert_eq!(eco_lifts(&out), 0);
    assert!(packets(&out).iter().all(|p| p.steam_temp_c == 0.0));
    assert!(milk_times(&out).is_empty());
    assert_eq!(status(&core), SteamMilkStatus::SteamOff);
    // Turning steam on is the user's tap, and the milk then counts.
    let on = core.set_steam_hotwater_targets(&targets(148.0, 60.0));
    assert_eq!(timeouts(&on), [32.0]);
}

#[test]
fn every_stop_is_recorded_with_who_stopped() {
    let mut core = ready();
    core.set_wall_clock(0, 1_700_000_000_000);
    let _ = weigh(&mut core, 142.0, 1_000);
    // The timer: steam flows its 32 s.
    let _ = state(&mut core, 5, 7, 10_000);
    let out = state(&mut core, 2, 0, 42_000);
    let timer = stop_records(&out);
    assert_eq!(timer.len(), 1);
    assert_eq!(timer[0].by, SteamStopBy::Timer);
    assert!(timer[0].from_milk);
    assert_eq!(timer[0].timeout_s, Some(32.0));
    assert_eq!(timer[0].flow_ml_s, Some(1.5));
    assert!((timer[0].milk_g.unwrap() - 142.0).abs() < 0.5);
    assert!((timer[0].steaming_s - 32.0).abs() < 0.01);
    assert_eq!(timer[0].at_ms, 1_700_000_042_000);
    assert!(out.events.contains(&Event::SteamCalibrationChanged));

    // Crema's Stop, early.
    let _ = state(&mut core, 5, 7, 50_000);
    let _ = core.request_machine_state(de1_protocol::MachineState::Idle);
    let _ = state(&mut core, 5, 20, 70_000);
    let app = stop_records(&state(&mut core, 2, 0, 71_000));
    assert_eq!(app[0].by, SteamStopBy::App);

    // Stopped at the machine, early.
    let _ = state(&mut core, 5, 7, 80_000);
    let machine = stop_records(&state(&mut core, 2, 0, 95_000));
    assert_eq!(machine[0].by, SteamStopBy::Machine);
    assert!((machine[0].steaming_s - 15.0).abs() < 0.01);

    // All three persisted on this DE1.
    let doc = de1_domain::SteamCalibrationDoc::load_json(Some(&core.steam_calibration_json()));
    let stops = &doc.machines[&SERIAL.to_string()].stops;
    assert_eq!(
        stops.iter().map(|s| s.by).collect::<Vec<_>>(),
        [SteamStopBy::Timer, SteamStopBy::App, SteamStopBy::Machine]
    );
}

#[test]
fn the_calibration_persists_per_de1_and_survives_a_reset() {
    let mut core = ready();
    let _ = weigh(&mut core, 142.0, 1_000);
    let blob = core.steam_calibration_json();

    // A relaunch loads it; the DE1's serial selects it.
    let mut fresh = ready();
    let _ = fresh.load_steam_calibration_json(None);
    assert!(fresh.steam_calibration().points.is_empty());
    let _ = fresh.load_steam_calibration_json(Some(&blob));
    assert_eq!(fresh.steam_calibration().points, [point()]);

    // A reset (the shells' disconnect) keeps the calibration and the time
    // set; the serial comes back with the link.
    let _ = core.reset();
    assert!(core.steam_calibration().points.is_empty(), "no serial yet");
    let _ = mmr(&mut core, MmrRegister::SerialNumber, SERIAL, 6_000);
    assert_eq!(core.steam_calibration().points, [point()]);
    assert_eq!(core.effective_steam_timeout(60.0), 32.0);
    // Another DE1 doesn't keep this one's time.
    let _ = core.reset();
    let _ = mmr(&mut core, MmrRegister::SerialNumber, SERIAL + 1, 7_000);
    assert_eq!(core.effective_steam_timeout(60.0), 60.0);

    // Points are refused at a fifth flow and removed by their time.
    let mut core = ready();
    for (i, flow) in [0.8_f32, 1.0, 2.0].into_iter().enumerate() {
        let mut p = point();
        p.flow_ml_s = flow;
        p.at_ms = 10 + i as i64;
        core.add_steam_calibration_point(p).unwrap();
    }
    let mut fifth = point();
    fifth.flow_ml_s = 2.5;
    assert!(core.add_steam_calibration_point(fifth).is_err());
    let out = core.remove_steam_calibration_point(10);
    assert!(out.events.contains(&Event::SteamCalibrationChanged));
    assert_eq!(core.steam_calibration().points.len(), 3);
}

#[test]
fn a_remote_mirror_computes_and_writes_nothing() {
    let mut core = ready();
    core.set_read_only(true);
    let out = weigh(&mut core, 142.0, 1_000);
    assert!(milk_times(&out).is_empty());
    assert!(view(&out).is_none());
}
