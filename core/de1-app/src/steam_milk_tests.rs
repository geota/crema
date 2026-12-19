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

/// The shell's outcome for each idle-only packet in `out`, merged into it.
fn report(core: &mut CremaCore, out: &mut CoreOutput, delivered: bool) {
    for data in idle_only(out) {
        let o = core.shot_settings_write_result(&data, delivered);
        out.events.extend(o.events);
        out.commands.extend(o.commands);
    }
}

/// Hold `g` on the cup scale at 10 Hz over `[from, to]`, the idle-only
/// packets delivered as they go; every output.
fn hold(core: &mut CremaCore, g: f32, from: u64, to: u64) -> CoreOutput {
    let mut out = CoreOutput::default();
    for t in (from..=to).step_by(100) {
        let mut o = core.on_notification(Source::ScaleWeight, &bookoo(g), t);
        report(core, &mut o, true);
        out.events.extend(o.events);
        out.commands.extend(o.commands);
    }
    out
}

/// Hold `g` without reporting: the idle-only packets wait in the queue.
fn hold_queued(core: &mut CremaCore, g: f32, from: u64, to: u64) -> CoreOutput {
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

/// [`weigh`], its idle-only packets left in the shell's queue.
fn weigh_queued(core: &mut CremaCore, milk_g: f32, at: u64) -> CoreOutput {
    let mut out = place_jug(core, at);
    let o = hold_queued(core, JUG_G + 0.3 + milk_g, at + 2_800, at + 4_500);
    out.events.extend(o.events);
    out.commands.extend(o.commands);
    out
}

/// The idle-only packets' bytes.
fn idle_only(out: &CoreOutput) -> Vec<Vec<u8>> {
    out.commands
        .iter()
        .filter_map(|c| match c {
            Command::WriteCharacteristic {
                target: WriteTarget::De1ShotSettingsWhenIdle,
                data,
            } => Some(data.clone()),
            _ => None,
        })
        .collect()
}

/// Every packet, either target.
fn packets(out: &CoreOutput) -> Vec<ShotSettings> {
    out.commands
        .iter()
        .filter_map(|c| match c {
            Command::WriteCharacteristic {
                target: WriteTarget::De1ShotSettings | WriteTarget::De1ShotSettingsWhenIdle,
                data,
            } => ShotSettings::decode(data).ok(),
            _ => None,
        })
        .collect()
}

/// The ordinary packets' steam timeouts.
fn plain_timeouts(out: &CoreOutput) -> Vec<f32> {
    out.commands
        .iter()
        .filter_map(|c| match c {
            Command::WriteCharacteristic {
                target: WriteTarget::De1ShotSettings,
                data,
            } => ShotSettings::decode(data).ok().map(|p| p.steam_timeout_s),
            _ => None,
        })
        .collect()
}

/// The steam timeouts of the packets that change it: every one idle-only.
fn timeouts(out: &CoreOutput) -> Vec<f32> {
    idle_only(out)
        .iter()
        .filter_map(|d| ShotSettings::decode(d).ok())
        .map(|p| p.steam_timeout_s)
        .collect()
}

/// The steam timeouts written other than the user's own 60 s.
fn milk_times(out: &CoreOutput) -> Vec<f32> {
    packets(out)
        .iter()
        .map(|p| p.steam_timeout_s)
        .filter(|&t| t != 60.0)
        .collect()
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

/// A recipe run armed.
fn arm_recipe(core: &mut CremaCore) {
    let doc = de1_domain::RecipeDoc::from_value(serde_json::json!({
        "v": 1, "id": "recipe:example", "name": "Example drink",
        "steps": [{"id": "s_pour0001", "kind": "pour", "targetWaterG": 250, "advance": "auto"}],
        "createdAt": 1, "updatedAt": 1
    }))
    .unwrap();
    let now = core.recipe_now(std::time::Duration::from_millis(10));
    core.user_session.recipe_run = Some(de1_domain::RecipeRun::arm(
        doc,
        de1_domain::RunArm::default(),
        "run:example".into(),
        now,
    ));
}

#[test]
fn a_steady_milk_weigh_sets_the_steam_time_while_idle() {
    let mut core = ready();
    let mut out = weigh(&mut core, 142.0, 1_000);
    // 142 g × 0.225 s/g = 31.95 s: the DE1 holds whole seconds. The packet
    // that changes it is idle-only.
    assert_eq!(timeouts(&out), [32.0]);
    assert!(plain_timeouts(&out).iter().all(|&t| t == 60.0));
    report(&mut core, &mut out, true);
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
    assert!(milk_times(&state(&mut core, 2, 0, 7_000)).is_empty());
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
    assert_eq!(status(&core), SteamMilkStatus::Waiting);
    let _ = state(&mut core, 2, 0, 7_000);
    assert_eq!(
        timeouts(&hold(&mut core, JUG_G + 142.3, 7_100, 7_300)),
        [32.0]
    );
}

/// The packet waits in the shell's queue and steam starts before it goes:
/// the shell's guard holds it, and the next idle DE1 gets it, nothing else
/// having changed.
#[test]
fn a_timeout_change_held_in_the_queue_is_written_on_the_next_idle() {
    let mut core = ready();
    let queued = weigh_queued(&mut core, 142.0, 1_000);
    let held = idle_only(&queued);
    assert_eq!(timeouts(&queued), [32.0]);
    assert_eq!(
        status(&core),
        SteamMilkStatus::Waiting,
        "not on the DE1 yet"
    );
    let _ = state(&mut core, 5, 7, 6_000);
    for data in &held {
        let o = core.shot_settings_write_result(data, false);
        assert!(packets(&o).is_empty(), "nothing mid-steam");
    }
    assert_eq!(status(&core), SteamMilkStatus::Waiting);
    // The scale reads on through the steam, so nothing else in the packet
    // moves.
    assert!(packets(&hold(&mut core, JUG_G + 142.3, 6_100, 17_900)).is_empty());
    let mut idle = state(&mut core, 2, 0, 18_000);
    assert_eq!(timeouts(&idle), [32.0], "the next idle DE1 gets it");
    report(&mut core, &mut idle, true);
    assert_eq!(status(&core), SteamMilkStatus::Set);
    // A stale outcome changes nothing.
    let _ = core.shot_settings_write_result(&held[0], false);
    assert_eq!(status(&core), SteamMilkStatus::Set);
}

/// #1095: the guard holds the time from milk (a pour starts first), and the
/// jug is lifted off before the DE1 is idle again: no retry sets the time
/// for milk that is gone. The DE1 keeps the user's.
#[test]
fn a_held_time_is_not_retried_once_the_jug_is_gone() {
    let mut core = ready();
    let queued = weigh_queued(&mut core, 142.0, 1_000);
    assert_eq!(timeouts(&queued), [32.0]);
    let _ = state(&mut core, 6, 7, 6_000);
    for data in idle_only(&queued) {
        let _ = core.shot_settings_write_result(&data, false);
    }
    let _ = hold(&mut core, 0.0, 6_100, 9_000);
    let idle = state(&mut core, 2, 0, 18_000);
    assert!(timeouts(&idle).is_empty(), "no time for milk that is gone");
    assert!(plain_timeouts(&idle).iter().all(|&t| t == 60.0));
    assert_ne!(status(&core), SteamMilkStatus::Set);
}

/// #1095: milk lifts eco, and steam starts at the group head before the
/// packet with the steam target leaves the queue. The guard holds it; the
/// steam target goes at once on the DE1's own timeout, so the DE1 doesn't
/// steam at its eco temperature.
#[test]
fn a_held_eco_lift_still_restores_the_steam_target() {
    let mut core = eco_engaged(148.0);
    let queued = weigh_queued(&mut core, 142.0, 601_000);
    assert_eq!(eco_lifts(&queued), 1);
    // The lift's steam target rides in the idle-only packet with the time.
    assert_eq!(timeouts(&queued), [32.0]);
    assert_eq!(packets(&queued).last().map(|p| p.steam_temp_c), Some(148.0));
    let _ = state(&mut core, 5, 7, 606_000);
    let mut out = CoreOutput::default();
    for data in idle_only(&queued) {
        out = core.shot_settings_write_result(&data, false);
    }
    assert_eq!(
        packets(&out)
            .last()
            .map(|p| (p.steam_temp_c, p.steam_timeout_s)),
        Some((148.0, 60.0))
    );
    assert!(idle_only(&out).is_empty());
    assert_eq!(plain_timeouts(&out), [60.0]);
}

/// A packet built while the DE1 sleeps keeps the timeout it holds; the
/// change waits for Idle.
#[test]
fn a_packet_built_asleep_keeps_the_de1s_timeout() {
    let mut core = ready();
    let queued = weigh_queued(&mut core, 142.0, 1_000);
    let _ = state(&mut core, 0, 0, 6_000);
    for data in idle_only(&queued) {
        let _ = core.shot_settings_write_result(&data, false);
    }
    // The jug stays on the scale while the DE1 sleeps.
    let _ = hold(&mut core, JUG_G + 142.3, 6_100, 6_900);
    let mut edit = targets(148.0, 60.0);
    edit.hot_water_temp_c = 85.0;
    let asleep = core.set_steam_hotwater_targets(&edit);
    assert!(idle_only(&asleep).is_empty());
    assert_eq!(plain_timeouts(&asleep), [60.0]);
    assert_eq!(timeouts(&state(&mut core, 2, 0, 7_000)), [32.0]);
}

#[test]
fn the_users_edit_wins_and_an_echo_is_not_one() {
    let mut core = ready();
    let _ = weigh(&mut core, 142.0, 1_000);
    // A shell echoing the read-back is no edit: the user's 60 s stays theirs.
    let echo = core.set_steam_hotwater_targets(&targets(148.0, 32.0));
    assert!(timeouts(&echo).is_empty());
    assert_eq!(status(&core), SteamMilkStatus::Set);
    // Typed over, to the user's own time: it wins over the time set.
    let mut typed = core.set_steam_time(60.0);
    assert_eq!(timeouts(&typed), [60.0]);
    report(&mut core, &mut typed, true);
    assert_eq!(status(&core), SteamMilkStatus::Manual);
    // The same milk stays manual.
    assert!(milk_times(&hold(&mut core, JUG_G + 142.3, 5_000, 7_000)).is_empty());
    // Lifted and set down again: the next weigh.
    let _ = hold(&mut core, 0.0, 7_100, 8_000);
    let _ = place_jug(&mut core, 8_100);
    let again = hold(&mut core, JUG_G + 142.3, 10_900, 12_600);
    assert_eq!(timeouts(&again), [32.0]);
    assert_eq!(status(&core), SteamMilkStatus::Set);
    // Typed to the very time set: still the user's, and kept when the
    // feature goes off.
    let _ = core.set_steam_time(32.0);
    assert_eq!(status(&core), SteamMilkStatus::Manual);
    let off = core.set_steam_from_milk(false);
    assert!(timeouts(&off).is_empty(), "32 s is the user's now");
    assert_eq!(core.effective_steam_timeout(60.0), 60.0);
    assert_eq!(
        core.user_session
            .steam_hotwater_targets
            .as_ref()
            .unwrap()
            .steam_timeout_s,
        32.0
    );
}

/// #1095: a shell still on the bulk setter sends a typed time with the
/// targets. With 60 s the user's and 32 s from milk, 45 s is neither: it is
/// the user's new time, not swallowed; an echo of either stays none.
#[test]
fn a_distinct_time_through_the_targets_is_the_users() {
    let mut core = ready();
    let _ = weigh(&mut core, 142.0, 1_000);
    assert!(timeouts(&core.set_steam_hotwater_targets(&targets(148.0, 60.0))).is_empty());
    assert_eq!(status(&core), SteamMilkStatus::Set);
    let mut typed = core.set_steam_hotwater_targets(&targets(148.0, 45.0));
    assert_eq!(timeouts(&typed), [45.0]);
    report(&mut core, &mut typed, true);
    assert_eq!(status(&core), SteamMilkStatus::Manual);
    let kept = core
        .user_session
        .steam_hotwater_targets
        .as_ref()
        .map(|t| t.steam_timeout_s);
    assert_eq!(kept, Some(45.0), "the user's time now");
}

#[test]
fn turning_it_off_restores_the_users_time_on_the_idle_rule() {
    let mut core = ready();
    let _ = weigh(&mut core, 142.0, 1_000);
    let _ = state(&mut core, 5, 7, 5_000);
    let off = core.set_steam_from_milk(false);
    assert!(packets(&off).is_empty(), "not mid-steam");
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

/// The DE1 to `steam_temp_c` with eco engaged at 600 s.
fn eco_engaged(steam_temp_c: f32) -> CremaCore {
    let mut core = ready();
    let _ = core.enable_steam_eco_mode(true, 0);
    let _ = core.set_steam_hotwater_targets(&targets(steam_temp_c, 60.0));
    let _ = core.on_tick(600_000);
    core
}

#[test]
fn milk_lifts_eco_and_never_lights_steam_that_is_off() {
    let mut core = eco_engaged(148.0);
    let out = weigh(&mut core, 142.0, 601_000);
    assert_eq!(eco_lifts(&out), 1, "milk on the scale lifts eco");
    assert_eq!(packets(&out).last().unwrap().steam_temp_c, 148.0);
    // The same milk steady on lifts nothing more: eco may engage again.
    let _ = core.on_tick(1_300_000);
    assert_eq!(
        eco_lifts(&hold(&mut core, JUG_G + 142.3, 1_300_100, 1_302_000)),
        0
    );

    // Steam off (0 °C, or 130 °C snapped to it): a weigh computes nothing
    // and lifts nothing.
    for off in [0.0, 130.0] {
        let mut core = eco_engaged(off);
        let out = weigh(&mut core, 142.0, 601_000);
        assert_eq!(eco_lifts(&out), 0, "{off} °C");
        assert!(packets(&out).iter().all(|p| p.steam_temp_c == 0.0));
        assert!(milk_times(&out).is_empty());
        assert_eq!(status(&core), SteamMilkStatus::SteamOff);
    }
    // Turning steam on is the user's tap, and the milk then counts.
    let mut core = eco_engaged(0.0);
    let _ = weigh(&mut core, 142.0, 601_000);
    let on = core.set_steam_hotwater_targets(&targets(148.0, 60.0));
    assert_eq!(timeouts(&on), [32.0]);
}

/// Only a weigh that gives a time lifts eco: not one over the jug's
/// capacity, nor one on an uncalibrated DE1, nor one gone stale by the time
/// the DE1 is idle.
#[test]
fn a_weigh_that_gives_no_time_lifts_nothing() {
    let mut core = eco_engaged(148.0);
    core.set_containers(vec![jug(Some(300.0))]);
    assert_eq!(eco_lifts(&weigh(&mut core, 320.0, 601_000)), 0);

    let mut core = eco_engaged(148.0);
    let _ = core.remove_steam_calibration_point(1);
    assert_eq!(eco_lifts(&weigh(&mut core, 142.0, 601_000)), 0);

    // Weighed asleep; the scale goes quiet; the DE1 wakes.
    let mut core = eco_engaged(148.0);
    let _ = state(&mut core, 0, 0, 600_500);
    assert_eq!(eco_lifts(&weigh(&mut core, 142.0, 601_000)), 0);
    let woke = state(&mut core, 2, 0, 640_000);
    assert_eq!(eco_lifts(&woke), 0);
    assert!(milk_times(&woke).is_empty());
}

#[test]
fn every_stop_is_recorded_with_who_stopped_it() {
    let mut core = ready();
    core.set_wall_clock(0, 1_700_000_000_000);
    let _ = weigh(&mut core, 142.0, 1_000);
    // Steam flows its 32 s and the DE1 ends it: the machine's.
    let _ = state(&mut core, 5, 7, 10_000);
    let out = state(&mut core, 2, 0, 42_000);
    let timed = stop_records(&out);
    assert_eq!(timed.len(), 1);
    assert_eq!(timed[0].by, SteamStopBy::Machine);
    assert!(timed[0].from_milk);
    assert_eq!(timed[0].timeout_s, Some(32.0));
    assert_eq!(timed[0].flow_ml_s, Some(1.5));
    assert!((timed[0].milk_g.unwrap() - 142.0).abs() < 0.5);
    assert!((timed[0].steaming_s - 32.0).abs() < 0.01);
    assert_eq!(timed[0].at_ms, 1_700_000_042_000);
    assert!(out.events.contains(&Event::SteamCalibrationChanged));

    // Crema's Stop half a second before the timer: the app's, not the
    // timer's.
    let _ = state(&mut core, 5, 7, 50_000);
    let _ = core.request_machine_state(de1_protocol::MachineState::Idle);
    let _ = state(&mut core, 5, 20, 81_500);
    let app = stop_records(&state(&mut core, 2, 0, 82_000));
    assert_eq!(app[0].by, SteamStopBy::App);

    // Stopped at the machine, early.
    let _ = state(&mut core, 5, 7, 90_000);
    let machine = stop_records(&state(&mut core, 2, 0, 105_000));
    assert_eq!(machine[0].by, SteamStopBy::Machine);
    assert!((machine[0].steaming_s - 15.0).abs() < 0.01);

    // All three persisted on this DE1.
    let doc = de1_domain::SteamCalibrationDoc::load_json(Some(&core.steam_calibration_json()));
    let stops = &doc.machines[&SERIAL.to_string()].stops;
    assert_eq!(
        stops.iter().map(|s| s.by).collect::<Vec<_>>(),
        [SteamStopBy::Machine, SteamStopBy::App, SteamStopBy::Machine]
    );

    // Hours later with no jug weighed since: the milk isn't known.
    let _ = state(&mut core, 5, 7, 4_000_000);
    let late = stop_records(&state(&mut core, 2, 0, 4_020_000));
    assert_eq!(late[0].milk_g, None);
}

/// A stop before the DE1's serial reply is held and filed on it when it
/// comes, not lost.
#[test]
fn a_stop_before_the_serial_is_filed_when_it_arrives() {
    let mut core = ready();
    let _ = core.reset();
    core.link.settled = true;
    let _ = state(&mut core, 5, 7, 1_000);
    let out = state(&mut core, 2, 0, 9_000);
    assert_eq!(stop_records(&out).len(), 1);
    assert!(!out.events.contains(&Event::SteamCalibrationChanged));
    let filed = mmr(&mut core, MmrRegister::SerialNumber, SERIAL, 9_500);
    assert!(filed.events.contains(&Event::SteamCalibrationChanged));
    let doc = de1_domain::SteamCalibrationDoc::load_json(Some(&core.steam_calibration_json()));
    assert_eq!(doc.machines[&SERIAL.to_string()].stops.len(), 1);
}

/// #1095: a stop that ends before the serial reply waits across a drop
/// under the link's id, and is filed when that DE1's serial arrives; a stop
/// with no link id goes with its link.
#[test]
fn a_stop_before_the_serial_waits_across_a_drop_for_its_de1() {
    let mut core = ready();
    let _ = core.reset();
    core.set_de1_link_id("aa:bb:cc:dd:ee:01");
    core.link.settled = true;
    let _ = state(&mut core, 5, 7, 1_000);
    assert_eq!(stop_records(&state(&mut core, 2, 0, 9_000)).len(), 1);
    // The link drops before the serial reply, and comes back to that DE1.
    let _ = core.de1_link_lost();
    core.set_de1_link_id("AA:BB:CC:DD:EE:01");
    core.link.settled = true;
    let _ = state(&mut core, 2, 0, 12_000);
    let filed = mmr(&mut core, MmrRegister::SerialNumber, SERIAL, 12_500);
    assert!(filed.events.contains(&Event::SteamCalibrationChanged));
    let doc = de1_domain::SteamCalibrationDoc::load_json(Some(&core.steam_calibration_json()));
    assert_eq!(doc.machines[&SERIAL.to_string()].stops.len(), 1);

    // Another DE1 next: a waiting stop isn't its.
    let mut core = ready();
    let _ = core.reset();
    core.set_de1_link_id("AA:BB:CC:DD:EE:01");
    core.link.settled = true;
    let _ = state(&mut core, 5, 7, 1_000);
    let _ = state(&mut core, 2, 0, 9_000);
    let _ = core.de1_link_lost();
    core.set_de1_link_id("AA:BB:CC:DD:EE:02");
    core.link.settled = true;
    let _ = state(&mut core, 2, 0, 12_000);
    let other = mmr(&mut core, MmrRegister::SerialNumber, SERIAL + 1, 12_500);
    assert!(!other.events.contains(&Event::SteamCalibrationChanged));
}

/// #1095: a DE1 with no readable serial keeps its calibration and stops
/// for the app session under its link id, through a brief drop; another
/// DE1, or one with no link id, gets none of them.
#[test]
fn an_unreadable_serial_keeps_its_data_for_the_session() {
    let connect = |core: &mut CremaCore, id: &str, at: u64| {
        core.set_de1_link_id(id);
        core.link.settled = true;
        let _ = state(core, 2, 0, at);
        let _ = mmr(core, MmrRegister::SerialNumber, 0, at);
    };
    let mut core = ready();
    let _ = core.reset();
    connect(&mut core, "AA:BB:CC:DD:EE:01", 1_000);
    let _ = core.add_steam_calibration_point(point()).unwrap();
    let _ = core.de1_link_lost();
    connect(&mut core, "AA:BB:CC:DD:EE:01", 5_000);
    assert_eq!(
        core.steam_calibration().points,
        [point()],
        "kept through the drop"
    );
    let _ = core.de1_link_lost();
    connect(&mut core, "AA:BB:CC:DD:EE:02", 9_000);
    assert!(
        core.steam_calibration().points.is_empty(),
        "another DE1's own"
    );
    let doc = de1_domain::SteamCalibrationDoc::load_json(Some(&core.steam_calibration_json()));
    assert!(!doc.machines.contains_key("0"), "never persisted");
}

/// One DE1's time never reaches another: a disconnect forgets it, and
/// nothing is set until this link's serial is read.
#[test]
fn the_time_is_bound_to_the_connected_de1() {
    let mut core = ready();
    let _ = weigh(&mut core, 142.0, 1_000);
    assert_eq!(core.effective_steam_timeout(60.0), 32.0);
    let _ = core.reset();
    assert_eq!(core.effective_steam_timeout(60.0), 60.0, "forgotten");
    // The next DE1, its serial not read yet: the milk sets nothing.
    core.link.settled = true;
    let _ = state(&mut core, 2, 0, 6_000);
    let out = weigh(&mut core, 142.0, 6_100);
    assert!(milk_times(&out).is_empty());
    assert_eq!(status(&core), SteamMilkStatus::NotCalibrated);
    // Another DE1's serial: its own (empty) calibration.
    let out = mmr(&mut core, MmrRegister::SerialNumber, SERIAL + 1, 11_000);
    assert!(milk_times(&out).is_empty());
    assert_eq!(status(&core), SteamMilkStatus::NotCalibrated);
}

/// A DE1 whose serial reads 0 gets a calibration for this link only: never
/// in the blob, so two such machines share nothing.
#[test]
fn an_unreadable_serial_shares_nothing() {
    let mut core = ready();
    let _ = core.reset();
    core.link.settled = true;
    let _ = state(&mut core, 2, 0, 1_000);
    let _ = mmr(&mut core, MmrRegister::SerialNumber, 0, 1_000);
    let out = core.add_steam_calibration_point(point()).unwrap();
    assert!(!out.events.contains(&Event::SteamCalibrationChanged));
    let set = weigh(&mut core, 142.0, 2_000);
    assert_eq!(timeouts(&set), [32.0]);
    let doc = de1_domain::SteamCalibrationDoc::load_json(Some(&core.steam_calibration_json()));
    assert!(!doc.machines.contains_key("0"));
    // The next unreadable DE1 starts empty.
    let _ = core.reset();
    core.link.settled = true;
    let _ = mmr(&mut core, MmrRegister::SerialNumber, 0, 9_000);
    assert!(core.steam_calibration().points.is_empty());
}

/// A recipe armed or running: no standalone time from the jug (#855 owns a
/// recipe's Steam step).
#[test]
fn nothing_is_set_while_a_recipe_is_armed() {
    let mut core = ready();
    arm_recipe(&mut core);
    let out = weigh(&mut core, 142.0, 1_000);
    assert!(milk_times(&out).is_empty());
    assert_eq!(status(&core), SteamMilkStatus::Recipe);
}

#[test]
fn the_calibration_persists_per_de1_and_survives_a_reset() {
    let mut core = ready();
    let blob = core.steam_calibration_json();

    // A relaunch loads it; the DE1's serial selects it.
    let mut fresh = ready();
    let _ = fresh.load_steam_calibration_json(None);
    assert!(fresh.steam_calibration().points.is_empty());
    let _ = fresh.load_steam_calibration_json(Some(&blob));
    assert_eq!(fresh.steam_calibration().points, [point()]);

    // A reset (the shells' disconnect) keeps the calibration; the serial
    // comes back with the link.
    let _ = core.reset();
    assert!(core.steam_calibration().points.is_empty(), "no serial yet");
    let _ = mmr(&mut core, MmrRegister::SerialNumber, SERIAL, 6_000);
    assert_eq!(core.steam_calibration().points, [point()]);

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
