//! Steam time from milk weight through the core (SM1, #847): the idle-only
//! write, the typed-over time, the switch, the eco lift (never with steam
//! off), the stop records and the per-DE1 calibration.
#![allow(clippy::cast_precision_loss)]

use de1_domain::SteamTimeSource;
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
    // The shells' seed read of the packet.
    core.steam_timeout_on_de1 = Some(60);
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
                ..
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
                ..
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
                ..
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
    *core.user_session.recipe_run.for_test() = Some(de1_domain::RecipeRun::arm(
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

/// A DE1 with the time for 142 g set, and the jug lifted.
fn set_for_142_g() -> CremaCore {
    let mut core = ready();
    let _ = weigh(&mut core, 142.0, 1_000);
    let lifted = hold(&mut core, 0.0, 5_600, 8_000);
    assert!(packets(&lifted).is_empty(), "a lifted jug keeps the time");
    assert_eq!(core.steam_from_milk_view().applied_s, Some(32.0));
    core
}

/// Milk that gives no time doesn't keep the time of the milk before it: the
/// user's own 60 s goes back on, once the new milk is steady.
#[test]
fn a_weigh_that_gives_no_time_brings_the_users_back() {
    type Change = fn(&mut CremaCore);
    let cases: [(SteamMilkStatus, f32, Change); 4] = [
        (SteamMilkStatus::TooLittle, 40.0, |_| {}),
        (SteamMilkStatus::OverCapacity, 320.0, |c| {
            c.set_containers(vec![jug(Some(300.0))]);
        }),
        (SteamMilkStatus::NotCalibrated, 142.0, |c| {
            let _ = c.remove_steam_calibration_point(1);
        }),
        // Calibrated for other flows only.
        (SteamMilkStatus::FlowNotCalibrated, 142.0, |c| {
            let mut other = point();
            (other.flow_ml_s, other.at_ms) = (2.5, 2);
            let _ = c.add_steam_calibration_point(other).unwrap();
            let _ = c.remove_steam_calibration_point(1);
        }),
    ];
    for (want, milk_g, change) in cases {
        let mut core = set_for_142_g();
        change(&mut core);
        assert_eq!(core.steam_from_milk_view().applied_s, Some(32.0));
        let placed = place_jug(&mut core, 60_000);
        let poured = JUG_G + 0.3 + milk_g;
        let settling = hold(&mut core, poured, 62_800, 63_300);
        for out in [placed, settling] {
            assert!(packets(&out).is_empty(), "{want:?}: still settling");
        }
        assert_eq!(core.steam_from_milk_view().applied_s, Some(32.0));
        let out = hold(&mut core, poured, 63_400, 66_000);
        assert_eq!(status(&core), want);
        assert_eq!(timeouts(&out), [60.0], "{want:?}");
        assert!(plain_timeouts(&out).is_empty(), "idle-only");
        assert_eq!(core.steam_from_milk_view().applied_s, None);
    }
}

/// Weighed while the DE1 steams, and lifted again: the user's time goes back
/// when it is idle, never mid-steam.
#[test]
fn the_users_time_comes_back_only_while_idle() {
    let mut core = set_for_142_g();
    // Steam starts before the milk is steady.
    let _ = place_jug(&mut core, 60_000);
    let _ = state(&mut core, 5, 7, 62_750);
    let mut out = hold(&mut core, JUG_G + 40.3, 62_800, 66_000);
    assert_eq!(status(&core), SteamMilkStatus::TooLittle);
    out.commands
        .extend(hold(&mut core, 0.0, 66_100, 68_000).commands);
    assert!(packets(&out).is_empty(), "mid-steam");
    let out = state(&mut core, 2, 0, 70_000);
    assert_eq!(timeouts(&out), [60.0]);
    assert!(stop_records(&out)[0].from_milk, "it ran on the milk's 32 s");
}

#[test]
fn an_uncalibrated_flow_brings_the_users_time_back() {
    // With the jug lifted, and its note gone with the time.
    let mut core = set_for_142_g();
    assert!(core.steam_from_milk_view().note.is_some());
    let out = core.set_steam_flow(2.0);
    assert_eq!(timeouts(&out), [60.0]);
    let v = core.steam_from_milk_view();
    assert_eq!((v.applied_s, v.note), (None, None));

    // With the jug on: the note says why.
    let mut core = ready();
    let _ = weigh(&mut core, 142.0, 1_000);
    let out = core.set_steam_flow(2.0);
    assert_eq!(timeouts(&out), [60.0]);
    assert_eq!(
        core.steam_from_milk_view().note.unwrap().not_set,
        Some(crate::SteamNotSet::FlowNotCalibrated)
    );

    // A flow that is calibrated keeps it.
    let mut core = ready();
    let mut fast = point();
    (fast.flow_ml_s, fast.at_ms) = (2.5, 2);
    let _ = core.add_steam_calibration_point(fast).unwrap();
    let _ = weigh(&mut core, 142.0, 1_000);
    let _ = hold(&mut core, 0.0, 5_600, 8_000);
    assert!(packets(&core.set_steam_flow(2.0)).is_empty());
    assert_eq!(core.steam_from_milk_view().applied_s, Some(32.0));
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

/// #858: the fourth of the user's points over twice the milk gives the fixed
/// part, and the time set follows. Recorded stops alone never move it (A10).
#[test]
fn the_fixed_part_comes_from_the_users_points_not_from_stops() {
    let mut core = ready();
    let add = |core: &mut CremaCore, at_ms, milk_g, seconds| {
        let p = CalibrationPoint {
            milk_g,
            seconds,
            at_ms,
            ..point()
        };
        let mut out = core.add_steam_calibration_point(p).unwrap();
        report(core, &mut out, true);
        out
    };
    // With the 200 g in 45 s: 5 s + 0.2 s/g.
    let _ = add(&mut core, 2, 120.0, 29.0);
    let _ = add(&mut core, 3, 260.0, 57.0);
    // Three points: their mean seconds per gram, 55 s.
    let mut out = weigh(&mut core, 240.0, 1_000);
    assert_eq!(timeouts(&out), [55.0]);
    report(&mut core, &mut out, true);

    // Ten steams stopped early at the machine, all recorded.
    for i in 0..10 {
        let at = 10_000 + i * 30_000;
        let _ = state(&mut core, 5, 7, at);
        let out = state(&mut core, 2, 0, at + 20_000);
        assert_eq!(stop_records(&out).len(), 1);
        assert!(milk_times(&out).iter().all(|&t| t == 55.0));
    }
    // The jug still on the scale: the same milk, the same time.
    let still = hold(&mut core, JUG_G + 240.3, 310_000, 312_000);
    assert!(milk_times(&still).iter().all(|&t| t == 55.0));
    assert_eq!(core.steam_from_milk_view().applied_s, Some(55.0));

    // The fourth point: the line's 53 s, written while idle.
    assert_eq!(
        core.steam_from_milk_view().model,
        Some(de1_domain::SteamTimeModel::PerGram)
    );
    assert_eq!(timeouts(&add(&mut core, 4, 160.0, 37.0)), [53.0]);
    assert_eq!(
        core.steam_from_milk_view().model,
        Some(de1_domain::SteamTimeModel::FixedPart)
    );
    // Taken back, the mean again.
    assert_eq!(timeouts(&core.remove_steam_calibration_point(4)), [55.0]);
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

/// #848: the link drops mid-steam and another DE1 answers next (Android
/// connects to a picked DE1 while the old one is still being redialled, with
/// no reset). The stop, its milk and its timeout are the first DE1's: filed
/// on it by serial, or kept for its link id, and never on the second.
#[test]
fn a_steam_cut_off_by_a_drop_is_filed_on_its_own_de1() {
    const A: &str = "AA:BB:CC:DD:EE:01";
    const B: &str = "AA:BB:CC:DD:EE:02";
    let stops = |core: &CremaCore, serial: u32| {
        de1_domain::SteamCalibrationDoc::load_json(Some(&core.steam_calibration_json()))
            .machines
            .get(&serial.to_string())
            .map_or_else(Vec::new, |m| m.stops.clone())
    };
    let next_de1 = |core: &mut CremaCore, id: &str, serial: u32| {
        let _ = core.de1_link_lost();
        core.set_de1_link_id(id);
        core.link.settled = true;
        core.steam_timeout_on_de1 = Some(90);
        let _ = mmr(core, MmrRegister::SerialNumber, serial, 12_000);
        state(core, 2, 0, 12_100)
    };
    // A's serial is known: filed on A, with A's 60 s timeout.
    let mut core = ready();
    core.set_de1_link_id(A);
    let _ = state(&mut core, 5, 7, 1_000);
    let out = next_de1(&mut core, B, SERIAL + 1);
    assert_eq!(stop_records(&out).len(), 1);
    assert!(out.events.contains(&Event::SteamCalibrationChanged));
    assert_eq!(stops(&core, SERIAL).len(), 1);
    assert_eq!(stops(&core, SERIAL)[0].timeout_s, Some(60.0));
    assert!(stops(&core, SERIAL + 1).is_empty());
    // The next steam is B's own.
    let _ = state(&mut core, 5, 7, 20_000);
    let _ = state(&mut core, 2, 0, 29_000);
    assert_eq!(stops(&core, SERIAL).len(), 1);
    assert_eq!(stops(&core, SERIAL + 1).len(), 1);
    assert_eq!(stops(&core, SERIAL + 1)[0].timeout_s, Some(90.0));

    // A dropped before its serial reply: kept for A's link id until it is
    // back.
    let mut core = ready();
    let _ = core.reset();
    core.set_de1_link_id(A);
    core.link.settled = true;
    let _ = state(&mut core, 5, 7, 1_000);
    let _ = next_de1(&mut core, B, SERIAL + 1);
    assert!(stops(&core, SERIAL + 1).is_empty());
    let _ = next_de1(&mut core, A, SERIAL);
    assert_eq!(stops(&core, SERIAL).len(), 1);

    // The same DE1 back after a brief drop, its serial read before or after
    // the steam ends.
    for serial_first in [true, false] {
        let mut core = ready();
        let _ = core.reset();
        core.set_de1_link_id(A);
        core.link.settled = true;
        let _ = state(&mut core, 5, 7, 1_000);
        let _ = core.de1_link_lost();
        core.set_de1_link_id(A);
        core.link.settled = true;
        if serial_first {
            let _ = mmr(&mut core, MmrRegister::SerialNumber, SERIAL, 4_000);
        }
        let _ = state(&mut core, 2, 0, 9_000);
        let _ = mmr(&mut core, MmrRegister::SerialNumber, SERIAL, 9_500);
        assert_eq!(stops(&core, SERIAL).len(), 1, "serial first {serial_first}");
    }

    // An unreadable serial: under A's id for the session, never B's.
    let mut core = ready();
    core.set_de1_link_id(A);
    let _ = mmr(&mut core, MmrRegister::SerialNumber, 0, 500);
    let _ = state(&mut core, 5, 7, 1_000);
    let _ = next_de1(&mut core, B, 0);
    assert_eq!(core.steam_milk.stops_by_id(A), 1);
    assert_eq!(core.steam_milk.stops_by_id(B), 0);
}

/// #1095: with the seed read failed the DE1's time is unknown: a time from
/// milk is "set" only once its write is confirmed.
#[test]
fn a_time_is_not_shown_set_while_the_de1s_is_unknown() {
    let mut core = ready();
    core.steam_timeout_on_de1 = None;
    let queued = weigh_queued(&mut core, 142.0, 1_000);
    assert_eq!(timeouts(&queued).last(), Some(&32.0));
    assert_eq!(status(&core), SteamMilkStatus::Waiting);
    for data in idle_only(&queued) {
        let _ = core.shot_settings_write_result(&data, true);
    }
    assert_eq!(status(&core), SteamMilkStatus::Set);
}

/// #848: a time from milk, queued twice because a read-back of the old
/// packet came between. The guard holds both once steam starts, and the jug
/// is gone when the DE1 is idle again: the user's time stays.
#[test]
fn a_held_time_queued_behind_a_read_is_not_set_later() {
    let mut core = ready();
    let queued = weigh_queued(&mut core, 142.0, 1_000);
    let mut sent = idle_only(&queued);
    assert_eq!(timeouts(&queued), [32.0]);
    let mut old = packets(&queued)[0].clone();
    old.steam_timeout_s = 60.0;
    let read = core.on_notification(Source::De1ShotSettings, &old.encode(), 5_600);
    sent.extend(idle_only(&read));
    let _ = state(&mut core, 5, 7, 6_000);
    for data in &sent {
        let _ = core.shot_settings_write_result(data, false);
    }
    let _ = hold(&mut core, 0.0, 6_100, 9_000);
    let idle = state(&mut core, 2, 0, 40_000);
    assert!(timeouts(&idle).iter().all(|&t| t == 60.0), "not the milk's");
    assert_eq!(core.effective_steam_timeout(60.0), 60.0);
}

/// #848: milk lifts eco, and the DE1 falls asleep before the packet leaves
/// the queue. The guard holds it; the steam target goes out when the DE1 is
/// next idle, so it doesn't stay at the eco target with eco off.
#[test]
fn an_eco_lift_held_by_sleep_reaches_the_next_idle_de1() {
    let mut core = eco_engaged(148.0);
    let queued = weigh_queued(&mut core, 142.0, 601_000);
    assert_eq!(eco_lifts(&queued), 1);
    let _ = state(&mut core, 0, 0, 606_000);
    let mut after = Vec::new();
    for data in idle_only(&queued) {
        after.extend(packets(&core.shot_settings_write_result(&data, false)));
    }
    let _ = hold(&mut core, 0.0, 606_100, 609_000);
    after.extend(packets(&state(&mut core, 2, 0, 700_000)));
    assert_eq!(after.last().map(|p| p.steam_temp_c), Some(148.0));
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
    core.steam_timeout_on_de1 = Some(60);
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

/// A recipe's Steam step on the DE1 (#855; recipes-unified §3.6, M1, M2).
mod steam_step {
    use de1_domain::{
        RecipeDoc, RecipeRun, RunAction, RunActionKind, RunArm, RunEvent, StepStatus,
    };
    use serde_json::{Value, json};
    use std::time::Duration;

    use super::*;

    pub(super) const STEP: &str = "s_steam001";

    /// 130 g of milk: 29 s at this DE1's calibration.
    pub(super) fn by_milk() -> Value {
        json!({"id": STEP, "kind": "steam", "milkG": 130, "steamS": 25, "steamTempC": 160})
    }

    pub(super) fn for_a_time(id: &str, steam_s: f32) -> Value {
        json!({"id": id, "kind": "steam", "steamS": steam_s})
    }

    pub(super) fn pour() -> Value {
        json!({"id": "s_pour0001", "kind": "pour", "targetWaterG": 250})
    }

    /// Arm `steps` as the attributed run `run_id`, the one whose flows count.
    fn arm_as(core: &mut CremaCore, run_id: &str, steps: Value) {
        let doc = RecipeDoc::from_value(json!({
            "v": 1, "id": "recipe:example", "name": "Example drink",
            "steps": steps, "createdAt": 1, "updatedAt": 1
        }))
        .unwrap();
        let now = core.recipe_now(core.clock);
        core.user_session.recipe_attribution = true;
        *core.user_session.recipe_run.for_test() =
            Some(RecipeRun::arm(doc, RunArm::default(), run_id.into(), now));
    }

    fn arm(core: &mut CremaCore, steps: Value) {
        arm_as(core, "run:1", steps);
    }

    /// A card action on the run, at the core's clock.
    fn act(core: &mut CremaCore, action: RunActionKind, step_id: Option<&str>) {
        let now = core.recipe_now(core.clock);
        let run = core
            .user_session
            .recipe_run
            .for_test()
            .as_mut()
            .expect("a run");
        let events = run.action(
            &RunAction {
                run_id: run.run_id().to_owned(),
                step_id: step_id.map(ToOwned::to_owned),
                action,
            },
            now,
        );
        assert!(
            !events.iter().any(|e| matches!(e, RunEvent::Refused { .. })),
            "{action:?}: {events:?}"
        );
    }

    fn start(core: &mut CremaCore) {
        act(core, RunActionKind::Start, None);
    }

    /// A tick, its idle-only packets delivered.
    pub(super) fn tick(core: &mut CremaCore, at: u64) -> CoreOutput {
        let mut out = core.on_tick(at);
        report(core, &mut out, true);
        out
    }

    /// The steam (time, temperature) of the packet the DE1 is to hold.
    pub(super) fn wanted(core: &CremaCore) -> (f32, f32) {
        let p = core.desired_shot_settings().unwrap();
        (p.steam_timeout_s, p.steam_temp_c)
    }

    pub(super) fn step_statuses(core: &CremaCore) -> Vec<StepStatus> {
        let run = core.user_session.recipe_run.as_ref().expect("a run");
        let now = core.recipe_now(core.clock);
        run.view(now).steps.iter().map(|s| s.status).collect()
    }

    pub(super) fn users(core: &CremaCore) -> Option<SteamHotWaterTargets> {
        core.user_session.steam_hotwater_targets.clone()
    }

    /// The time is on the DE1 from the arm on, so the group head steams for
    /// it; the heater waits for the run to start. The steam counts for the
    /// step, and the user's values come back at Idle.
    #[test]
    fn a_steam_step_sets_its_values_and_the_users_come_back_after_it() {
        let mut core = ready();
        let mine = users(&core);
        arm(&mut core, json!([by_milk(), pour()]));
        let out = tick(&mut core, 1_000);
        // 130 g × 0.225 s/g = 29.25 s, on the idle-only path.
        assert_eq!(timeouts(&out), [29.0]);
        assert!(plain_timeouts(&out).iter().all(|&t| t == 60.0));
        assert!(
            packets(&out).iter().all(|p| p.steam_temp_c == 148.0),
            "arming warms nothing"
        );
        start(&mut core);
        assert_eq!(packets(&tick(&mut core, 2_000))[0].steam_temp_c, 160.0);
        assert!(packets(&tick(&mut core, 3_000)).is_empty(), "written once");
        assert_eq!(users(&core), mine, "nothing is stored");

        let _ = state(&mut core, 5, 7, 10_000);
        assert!(packets(&core.on_tick(20_000)).is_empty(), "held in Steam");
        assert_eq!(step_statuses(&core)[0], StepStatus::Current);
        let mut out = state(&mut core, 2, 0, 39_000);
        report(&mut core, &mut out, true);
        assert_eq!(wanted(&core), (60.0, 148.0));
        assert_eq!(timeouts(&out), [60.0]);
        assert_eq!(
            step_statuses(&core),
            [StepStatus::Done, StepStatus::Current]
        );
        assert_eq!(users(&core), mine);
        let change = core.take_recipe_session_change().expect("a checkpoint");
        assert!(change.events.iter().any(|e| matches!(e,
            RunEvent::FlowCounted { run_ref, .. } if run_ref.step_id == STEP)));
        // A second steam is the user's own and counts for nothing.
        let _ = state(&mut core, 5, 7, 50_000);
        assert!(packets(&state(&mut core, 2, 0, 60_000)).is_empty());
        assert_eq!(
            step_statuses(&core),
            [StepStatus::Done, StepStatus::Current]
        );
    }

    /// A top-up, or a steam on the calibration sheet, counts for no step: the
    /// next jug's is still to do (#848).
    #[test]
    fn a_top_up_and_a_calibration_steam_leave_the_step_pending() {
        for sheet in [false, true] {
            let mut core = ready();
            let _ = state(&mut core, 5, 7, 1_000);
            let _ = state(&mut core, 2, 0, 9_000);
            arm(&mut core, json!([by_milk(), pour()]));
            start(&mut core);
            let mut out = if sheet {
                core.set_steam_calibrating(true)
            } else {
                core.steam_top_up()
            };
            report(&mut core, &mut out, true);
            assert_eq!(wanted(&core).0, if sheet { 120.0 } else { 5.0 });
            let _ = state(&mut core, 5, 7, 10_000);
            let _ = state(&mut core, 2, 0, 16_000);
            assert_eq!(step_statuses(&core)[0], StepStatus::Current, "{sheet}");
            let _ = core.set_steam_calibrating(false);
            assert_eq!(wanted(&core).0, 29.0, "the step's time is back");
        }
    }

    /// Under 5 s of steam is a purge: the armed run stays armed, its step
    /// pending and its time on the DE1, and the next steam counts.
    #[test]
    fn a_purge_leaves_the_step_pending() {
        let mut core = ready();
        arm(&mut core, json!([by_milk(), pour()]));
        let _ = tick(&mut core, 1_000);
        let _ = state(&mut core, 5, 7, 2_000);
        let _ = state(&mut core, 2, 0, 5_000);
        let run = core.user_session.recipe_run.as_ref().unwrap();
        assert_eq!(run.phase(), de1_domain::RunPhase::Armed);
        assert!(core.take_recipe_session_change().is_none());
        assert_eq!(wanted(&core).0, 29.0);
        // Its claim is let go: the card's actions are free again.
        start(&mut core);
        act(&mut core, RunActionKind::Skip, Some(STEP));

        arm_as(&mut core, "run:2", json!([by_milk(), pour()]));
        let _ = state(&mut core, 5, 7, 6_000);
        let _ = state(&mut core, 2, 0, 35_000);
        assert_eq!(
            step_statuses(&core),
            [StepStatus::Done, StepStatus::Current]
        );
    }

    #[test]
    fn skip_end_and_parking_drop_the_step() {
        for action in [RunActionKind::Skip, RunActionKind::End] {
            let mut core = ready();
            arm(&mut core, json!([by_milk(), pour()]));
            start(&mut core);
            let _ = tick(&mut core, 1_000);
            assert_eq!(wanted(&core), (29.0, 160.0));
            act(&mut core, action, Some(STEP));
            assert_eq!(timeouts(&tick(&mut core, 2_000)), [60.0], "{action:?}");
            assert_eq!(wanted(&core), (60.0, 148.0), "{action:?}");
        }
        let mut core = ready();
        arm(&mut core, json!([by_milk()]));
        let _ = tick(&mut core, 1_000);
        let _ = state(&mut core, 0, 0, 2_000);
        assert_eq!(wanted(&core).0, 60.0, "asleep parks an armed run");
    }

    /// The step's temperature never lights a heater the user has off, and
    /// never turns one off.
    #[test]
    fn a_steam_that_is_off_stays_off() {
        for off in [0.0, 130.0] {
            let mut core = eco_engaged(off);
            arm(&mut core, json!([by_milk()]));
            start(&mut core);
            for at in (601_000..620_000).step_by(1_000) {
                let out = tick(&mut core, at);
                assert!(packets(&out).iter().all(|p| p.steam_temp_c == 0.0));
                assert_eq!(eco_lifts(&out), 0, "{off} °C");
            }
            assert_eq!(wanted(&core).1, 0.0);
        }
        for step_c in [0.0, 134.0, -5.0] {
            let mut core = ready();
            let mut step = by_milk();
            step["steamTempC"] = json!(step_c);
            arm(&mut core, json!([step]));
            start(&mut core);
            assert_eq!(wanted(&core).1, 148.0, "{step_c} °C is no temperature");
        }
    }

    /// M2: eco is off while a started run has a Steam step pending, and its
    /// delay runs from the step's end. Arming lifts nothing.
    #[test]
    fn eco_is_off_while_the_step_is_pending_in_a_started_run() {
        let mut core = eco_engaged(148.0);
        arm(&mut core, json!([pour(), by_milk()]));
        let armed = tick(&mut core, 601_000);
        assert_eq!(eco_lifts(&armed), 0, "armed");
        assert_eq!(wanted(&core).1, 136.0);

        start(&mut core);
        let out = tick(&mut core, 602_000);
        assert_eq!(eco_lifts(&out), 1);
        assert_eq!(packets(&out).last().unwrap().steam_temp_c, 160.0);
        // Past eco's delay, the step still pending: it stays hot.
        for at in (700_000..1_700_000).step_by(100_000) {
            let _ = tick(&mut core, at);
            assert_eq!(wanted(&core).1, 160.0, "at {at}");
        }
        // Skipped: eco comes back after its own delay, not before.
        act(&mut core, RunActionKind::Next, Some("s_pour0001"));
        act(&mut core, RunActionKind::Skip, Some(STEP));
        let _ = tick(&mut core, 1_700_000);
        assert_eq!(wanted(&core).1, 148.0);
        let _ = tick(&mut core, 2_300_000);
        assert_eq!(wanted(&core).1, 136.0);
    }

    /// A mirror and a DE1 a firmware update holds write nothing, so eco
    /// stays shown as it is on the machine.
    #[test]
    fn a_core_that_cant_write_lifts_no_eco() {
        for mirror in [true, false] {
            let mut core = eco_engaged(148.0);
            arm(&mut core, json!([by_milk()]));
            start(&mut core);
            if mirror {
                core.set_read_only(true);
            } else {
                core.firmware_lock_override = true;
            }
            let out = core.on_tick(602_000);
            assert_eq!(eco_lifts(&out), 0, "mirror {mirror}");
            assert!(packets(&out).is_empty());
            core.set_read_only(false);
            core.firmware_lock_override = false;
            assert_eq!(eco_lifts(&core.on_tick(603_000)), 1);
        }
    }

    /// A run left alone holds the heater for its 20 minutes at most, with no
    /// runner open to close it: then eco's own 10 minutes run.
    #[test]
    fn an_abandoned_run_lets_eco_back() {
        let mut core = eco_engaged(148.0);
        arm(&mut core, json!([pour(), by_milk()]));
        start(&mut core);
        let mut temps: Vec<(u64, f32)> = Vec::new();
        for at in (601_000..3_600_000).step_by(1_000) {
            for p in packets(&tick(&mut core, at)) {
                if temps.last().is_none_or(|&(_, c)| c != p.steam_temp_c) {
                    temps.push((at, p.steam_temp_c));
                }
            }
        }
        // Started at 600 s: the step's temperature for 1200 s without
        // progress, the user's, then eco's after its own 600 s.
        assert_eq!(
            temps,
            [(601_000, 160.0), (1_800_000, 148.0), (2_399_000, 136.0)]
        );
    }

    /// By milk: the milk weighed for the step replaces its grams; the jug's
    /// own standalone time stays out of it.
    #[test]
    fn the_milk_weighed_sets_the_steps_time() {
        let mut core = ready();
        arm(&mut core, json!([by_milk(), pour()]));
        let _ = tick(&mut core, 500);
        let out = weigh(&mut core, 200.0, 1_000);
        assert_eq!(timeouts(&out), [45.0]);
        let v = core.steam_from_milk_view();
        assert_eq!(v.status, SteamMilkStatus::Recipe);
        assert_eq!((v.seconds, v.applied_s), (Some(45.0), None));
        assert_eq!(v.model, Some(de1_domain::SteamTimeModel::PerGram));
        assert!((v.milk_g.unwrap() - 200.0).abs() < 0.5);
        // The jug goes to the wand: the time stays, over a dropped link too.
        let _ = hold(&mut core, 0.0, 6_000, 8_000);
        assert_eq!(wanted(&core).0, 45.0);
        core.steam_milk.new_link(None, false);
        assert_eq!(wanted(&core).0, 25.0, "this link's DE1 isn't known yet");
        let _ = mmr(&mut core, MmrRegister::SerialNumber, SERIAL, 8_100);
        assert_eq!(wanted(&core).0, 45.0);
        // The stop record knows the milk and that it set the time.
        let _ = tick(&mut core, 8_200);
        let _ = weigh(&mut core, 200.0, 8_300);
        let _ = state(&mut core, 5, 7, 14_000);
        let stop = &stop_records(&state(&mut core, 2, 0, 59_000))[0];
        assert!(stop.from_milk && (stop.milk_g.unwrap() - 200.0).abs() < 0.5);
        // The steamed jug back on the scale is no weigh for a later run.
        assert_eq!(step_statuses(&core)[0], StepStatus::Done);
    }

    /// The user's time, where a step's milk gives none and it names no
    /// seconds, keeps to 120 s (A13); 0 is the DE1's 255 s otherwise. Outside
    /// the recipe it is the user's again.
    #[test]
    fn the_users_time_for_a_steps_milk_keeps_to_the_cap() {
        for (mine, want) in [(0.0, 120.0), (180.0, 120.0), (90.0, 90.0)] {
            let mut core = ready();
            let mut out = core.set_steam_hotwater_targets(&targets(148.0, mine));
            report(&mut core, &mut out, true);
            let user = users(&core);
            let mut step = by_milk();
            step["steamS"] = json!(null);
            arm(&mut core, json!([step]));
            let _ = weigh(&mut core, 40.0, 1_000);
            let sent = core.desired_shot_settings().unwrap().steam_timeout_s;
            assert_eq!(sent, want, "{mine}");
            let time = core.steam_from_milk_view().step.unwrap().time;
            assert_eq!(time.seconds, Some(want));
            assert_eq!(time.source, SteamTimeSource::Machine);
            assert_eq!(time.not_set, Some(SteamNotSet::TooLittle));
            assert_eq!(users(&core), user, "the user's own is untouched");
        }
    }

    /// The finished run says what was steamed, and for how long: the milk
    /// weighed for the step, none without a weigh.
    #[test]
    fn the_done_card_and_the_record_say_what_was_steamed() {
        for (milk, line) in [
            (Some(200.0), "Steam \u{b7} 200 g \u{b7} 0:45"),
            (None, "Steam \u{b7} 0:45"),
        ] {
            let mut core = ready();
            arm(&mut core, json!([by_milk()]));
            start(&mut core);
            if let Some(g) = milk {
                let _ = weigh(&mut core, g, 1_000);
            }
            let _ = state(&mut core, 5, 7, 20_000);
            let _ = state(&mut core, 2, 0, 65_000);
            let change = core.take_recipe_session_change().expect("the run closed");
            let closed = change.events.iter().find_map(|e| match e {
                RunEvent::Closed(c) => Some(c),
                _ => None,
            });
            let part = serde_json::to_value(&closed.unwrap().record.parts[0]).unwrap();
            assert_eq!(part["ranS"], 45.0, "{part}");
            let g = part["weighedG"].as_f64();
            assert_eq!(g.map(f64::round), milk.map(f64::from));
            let now = core.recipe_now(core.clock);
            let run = core.user_session.recipe_run.as_ref().unwrap();
            assert_eq!(run.view(now).done.unwrap().lines[0], line);
        }
    }

    /// Two drinks: the jug steamed for the first is not the second's weigh
    /// until it changes.
    #[test]
    fn a_weigh_belongs_to_its_own_step() {
        let mut core = ready();
        let mut second = by_milk();
        second["id"] = json!("s_steam002");
        arm(&mut core, json!([by_milk(), second, pour()]));
        let _ = weigh(&mut core, 200.0, 1_000);
        assert_eq!(wanted(&core).0, 45.0);
        let _ = state(&mut core, 5, 7, 6_000);
        let _ = state(&mut core, 2, 0, 51_000);
        let _ = hold(&mut core, JUG_G + 200.3, 51_100, 53_000);
        assert_eq!(wanted(&core).0, 29.0, "the second step's own grams");
        let _ = hold(&mut core, JUG_G + 160.3, 53_100, 55_000);
        assert_eq!(wanted(&core).0, 36.0);
    }

    /// Too little milk, or more than the jug holds, is never steamed for the
    /// step's grams: the step's seconds, else the user's time, and the next
    /// usable weigh sets it again. A weigh with "Steam from milk weight" off
    /// leaves the step's own grams; with no calibration its seconds; with
    /// neither, the user's time.
    #[test]
    fn what_cannot_be_computed_falls_back() {
        let mut core = ready();
        core.set_containers(vec![jug(Some(300.0))]);
        arm(&mut core, json!([by_milk()]));
        for milk in [30.0, 320.0] {
            let at = core.clock.as_secs() * 1_000 + 1_000;
            let _ = weigh(&mut core, milk, at);
            assert_eq!(wanted(&core).0, 25.0, "{milk} g");
            let _ = weigh(&mut core, 200.0, at + 5_000);
            assert_eq!(wanted(&core).0, 45.0, "after {milk} g");
        }
        let _ = core.set_steam_from_milk(false);
        let _ = weigh(&mut core, 200.0, 20_000);
        assert_eq!(wanted(&core).0, 29.0, "the switch is off");

        let _ = core.remove_steam_calibration_point(1);
        assert_eq!(wanted(&core).0, 25.0, "uncalibrated");
        for (steam_s, want) in [
            (0.0, 60.0),
            (-3.0, 60.0),
            (0.4, 5.0),
            (3.0, 5.0),
            (500.0, 120.0),
        ] {
            arm(&mut core, json!([for_a_time(STEP, steam_s)]));
            assert_eq!(wanted(&core).0, want, "{steam_s} s");
        }
        arm(
            &mut core,
            json!([{"id": STEP, "kind": "steam", "milkG": 130}]),
        );
        assert_eq!(wanted(&core).0, 60.0);
    }

    /// What the Steam card shows of its step: the milk weighed and its jug,
    /// the time and what gave it, and why milk gives none (#856).
    #[test]
    fn the_card_hears_what_set_the_time_and_why_milk_didnt() {
        use {SteamNotSet as N, SteamTimeSource as S};
        let shown = |core: &CremaCore| {
            let step = core.steam_from_milk_view().step.expect("a Steam step");
            assert_eq!(step.step_id, STEP);
            assert!(step.on_de1, "{step:?}");
            assert_eq!(
                step.time.seconds,
                Some(wanted(core).0),
                "what it steams for"
            );
            (
                step.milk_g.map(f32::round),
                step.time.source,
                step.time.not_set,
            )
        };
        let mut no_seconds = by_milk();
        no_seconds["steamS"] = json!(null);
        for (step, falls_to) in [(by_milk(), S::Step), (no_seconds, S::Machine)] {
            let mut core = ready();
            core.set_containers(vec![jug(Some(300.0))]);
            assert!(core.steam_from_milk_view().step.is_none());
            arm(&mut core, json!([step, pour()]));
            let _ = tick(&mut core, 500);
            assert_eq!(shown(&core), (None, S::Planned, None));
            // An empty jug is no weigh: the milk is still to pour.
            let _ = place_jug(&mut core, 1_000);
            let _ = hold(&mut core, JUG_G + 2.0, 3_800, 7_000);
            assert!(core.steam_from_milk_view().milk_g.is_some(), "on the scale");
            assert_eq!(shown(&core), (None, S::Planned, None));
            for (milk, source, not_set) in [
                (40.0, falls_to, Some(N::TooLittle)),
                (128.0, S::Weighed, None),
                (320.0, falls_to, Some(N::OverCapacity)),
            ] {
                let at = crate::duration_to_ms(core.clock) + 1_000;
                let _ = weigh(&mut core, milk, at);
                assert_eq!(shown(&core), (Some(milk), source, not_set));
                // The jug goes to the wand.
                let _ = hold(&mut core, 0.0, at + 4_600, at + 7_000);
                assert_eq!(shown(&core), (Some(milk), source, not_set), "lifted");
            }
            let jug_id = core.steam_from_milk_view().step.unwrap().container_id;
            assert_eq!(jug_id.as_deref(), Some("container:jug"));
            let at = crate::duration_to_ms(core.clock) + 1_000;
            let _ = weigh(&mut core, 128.0, at);
            let _ = core.set_steam_flow(2.5);
            let _ = tick(&mut core, at + 5_000);
            let flow = Some(N::FlowNotCalibrated);
            assert_eq!(shown(&core), (Some(128.0), falls_to, flow));
            let _ = core.remove_steam_calibration_point(1);
            let _ = tick(&mut core, at + 6_000);
            let none = Some(N::NotCalibrated);
            assert_eq!(shown(&core), (Some(128.0), falls_to, none));
            // Typed over: the machine's, and that is no fault of the milk.
            let mut out = core.set_steam_time(40.0);
            report(&mut core, &mut out, true);
            assert_eq!(shown(&core), (None, S::Machine, None));
            // Steamed: the step is done, and the card's line goes.
            let _ = state(&mut core, 5, 7, at + 10_000);
            let _ = state(&mut core, 2, 0, at + 50_000);
            assert!(core.steam_from_milk_view().step.is_none());
        }
    }

    /// Milk that needs more than the longest steam says so; a time still on
    /// its way isn't on the DE1.
    #[test]
    fn the_card_hears_a_capped_time_and_one_on_its_way() {
        let mut core = ready();
        arm(&mut core, json!([by_milk()]));
        let _ = tick(&mut core, 500);
        let _ = weigh(&mut core, 560.0, 1_000);
        let step = core.steam_from_milk_view().step.unwrap();
        assert_eq!(step.time.seconds, Some(120.0));
        assert_eq!(step.time.needed_s, Some(126.0));
        let _ = weigh_queued(&mut core, 200.0, 10_000);
        let step = core.steam_from_milk_view().step.unwrap();
        assert_eq!((step.time.seconds, step.on_de1), (Some(45.0), false));
    }

    /// A step whose milk gives no time is never steamed for milk weighed
    /// before the recipe.
    #[test]
    fn a_weigh_before_the_recipe_is_not_the_machines_time() {
        let mut core = ready();
        let _ = weigh(&mut core, 200.0, 1_000);
        assert_eq!(wanted(&core).0, 45.0);
        let _ = hold(&mut core, 0.0, 5_600, 8_000);
        arm(
            &mut core,
            json!([{"id": STEP, "kind": "steam", "milkG": 40}]),
        );
        assert_eq!(timeouts(&tick(&mut core, 8_100)), [60.0]);
        assert_eq!(wanted(&core).0, 60.0);
    }

    /// The editor's line under a step, before any recipe runs: its grams at
    /// this DE1's calibration, in the jug it names.
    #[test]
    fn the_editor_previews_a_steps_time() {
        use {SteamNotSet as N, SteamTimeSource as S};
        let mut core = ready();
        core.set_containers(vec![jug(Some(300.0))]);
        let preview = |core: &CremaCore, step: Value| -> SteamStepTime {
            let json = core.steam_step_preview_json(&step.to_string()).unwrap();
            serde_json::from_str(&json).unwrap()
        };
        let step = |milk_g: f32, steam_s: Option<f32>, jug: Option<&str>| {
            json!({"group": "machine", "kind": "steam", "milkG": milk_g,
                   "steamS": steam_s, "vesselId": jug})
        };
        let jug_id = Some("container:jug");
        for (step, want) in [
            (step(130.0, None, jug_id), (Some(29.0), S::Planned, None)),
            (
                step(40.0, None, None),
                (Some(60.0), S::Machine, Some(N::TooLittle)),
            ),
            (
                step(40.0, Some(25.0), None),
                (Some(25.0), S::Step, Some(N::TooLittle)),
            ),
            (step(320.0, None, None), (Some(72.0), S::Planned, None)),
            (
                step(320.0, None, jug_id),
                (Some(60.0), S::Machine, Some(N::OverCapacity)),
            ),
            (for_a_time(STEP, 40.0), (Some(40.0), S::Step, None)),
        ] {
            let t = preview(&core, step.clone());
            assert_eq!((t.seconds, t.source, t.not_set), want, "{step}");
            assert_eq!(t.finish_c, 60.0);
        }
        let mut oat = step(130.0, None, None);
        oat["milk"] = json!("oat");
        assert_eq!(preview(&core, oat).finish_c, 55.0);
        assert_eq!(wanted(&core).0, 60.0, "nothing is set");
        assert!(core.steam_step_preview_json(&pour().to_string()).is_none());
        // Before the DE1 has said which one it is, no reason is claimed.
        core.steam_milk.new_link(None, false);
        let t = preview(&core, step(130.0, None, None));
        assert_eq!((t.source, t.not_set), (S::Machine, None));
    }

    /// The same in a run: the step's grams are more than its jug holds.
    #[test]
    fn a_steps_grams_over_its_jug_set_no_time() {
        let mut core = ready();
        core.set_containers(vec![jug(Some(100.0))]);
        let mut step = by_milk();
        step["vesselId"] = json!("container:jug");
        arm(&mut core, json!([step]));
        assert_eq!(wanted(&core).0, 25.0);
    }

    /// A link that drops in a purge, back with the DE1 idle: the gap is no
    /// steam, so the step is still to do (#856).
    #[test]
    fn a_link_dropped_in_a_purge_leaves_the_step_pending() {
        let mut core = ready();
        arm(&mut core, json!([by_milk(), pour()]));
        start(&mut core);
        let _ = state(&mut core, 5, 7, 2_000);
        let _ = core.on_tick(4_000);
        let _ = core.de1_link_lost();
        let _ = core.on_tick(30_000);
        let _ = state(&mut core, 2, 0, 31_000);
        assert_eq!(step_statuses(&core)[0], StepStatus::Current);
    }

    /// "Steam from milk weight" turned off after the weigh: the step's own
    /// grams set the time again, and the weigh's once it is back on.
    #[test]
    fn turning_the_feature_off_drops_the_steps_weigh() {
        let mut core = ready();
        arm(&mut core, json!([by_milk()]));
        let _ = weigh(&mut core, 200.0, 1_000);
        assert_eq!(wanted(&core).0, 45.0);
        let mut off = core.set_steam_from_milk(false);
        assert_eq!(timeouts(&off), [29.0]);
        report(&mut core, &mut off, true);
        assert_eq!(timeouts(&core.set_steam_from_milk(true)), [45.0]);
    }

    /// A step's time always lets the runner count its steam: one run to the
    /// DE1's timer finishes even a step of 3 s.
    #[test]
    fn a_short_step_can_finish() {
        let mut core = ready();
        arm(&mut core, json!([for_a_time(STEP, 3.0), pour()]));
        let _ = tick(&mut core, 1_000);
        let s = wanted(&core).0;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let ms = s as u64 * 1_000;
        let _ = state(&mut core, 5, 7, 2_000);
        let _ = state(&mut core, 2, 0, 2_000 + ms);
        assert_eq!(step_statuses(&core)[0], StepStatus::Done);
    }

    /// The finish: the step's own, else its milk's (oat 55 °C, dairy 60 °C).
    #[test]
    fn the_finish_follows_the_step_and_its_milk() {
        let mut core = ready();
        let time = |core: &mut CremaCore, milk: Option<&str>, finish_c: Option<f32>| {
            let mut step = by_milk();
            step["milkG"] = json!(200);
            step["milk"] = json!(milk);
            step["finishC"] = json!(finish_c);
            arm(core, json!([step]));
            wanted(core).0
        };
        let dairy = time(&mut core, Some("dairy"), None);
        assert_eq!(dairy, 45.0);
        assert_eq!(time(&mut core, None, None), dairy);
        let oat = time(&mut core, Some("oat"), None);
        assert!(oat < dairy, "{oat} s");
        assert_eq!(time(&mut core, Some("dairy"), Some(55.0)), oat);
    }

    /// "Learn from my stops" (A10): a step teaches when its time came from
    /// the milk weighed for it and its finish is the one learned points are
    /// for; never when the recipe or the user typed the time.
    #[test]
    fn only_a_step_timed_by_its_own_weigh_teaches() {
        let oat = {
            let mut step = by_milk();
            step["milk"] = json!("oat");
            step
        };
        for (step, typed, teaches) in [
            (by_milk(), false, true),
            (by_milk(), true, false),
            (for_a_time(STEP, 40.0), false, false),
            (oat, false, false),
        ] {
            let mut core = ready();
            core.set_wall_clock(0, 1_700_000_000_000);
            core.set_steam_learn_from_stops(true);
            arm(&mut core, json!([step, pour()]));
            let _ = tick(&mut core, 500);
            let _ = weigh(&mut core, 142.0, 1_000);
            if typed {
                let mut out = core.set_steam_time(40.0);
                report(&mut core, &mut out, true);
            }
            let _ = state(&mut core, 5, 7, 10_000);
            let _ = core.on_tick(33_000);
            let _ = core.request_machine_state(MachineState::Idle);
            let _ = state(&mut core, 2, 0, 33_000);
            let points = core.steam_calibration().points;
            assert_eq!(points.len() == 2, teaches, "{step} typed: {typed}");
        }
    }

    /// A time the user types wins over the step's until the next weigh, for
    /// this step only.
    #[test]
    fn a_typed_time_wins_until_the_next_weigh() {
        let mut core = ready();
        arm(
            &mut core,
            json!([by_milk(), for_a_time("s_steam002", 20.0)]),
        );
        let _ = tick(&mut core, 500);
        // An echo of the read-back is no edit.
        let _ = core.set_steam_hotwater_targets(&targets(148.0, 29.0));
        assert_eq!(wanted(&core).0, 29.0);
        assert_eq!(users(&core).unwrap().steam_timeout_s, 60.0);
        let mut typed = core.set_steam_time(40.0);
        assert_eq!(timeouts(&typed), [40.0]);
        report(&mut core, &mut typed, true);
        let _ = weigh(&mut core, 200.0, 1_000);
        assert_eq!(wanted(&core).0, 45.0, "the next weigh");
        let _ = core.set_steam_time(40.0);
        assert_eq!(wanted(&core).0, 40.0);
        let _ = state(&mut core, 5, 7, 7_000);
        let _ = state(&mut core, 2, 0, 47_000);
        assert_eq!(wanted(&core).0, 20.0, "the next step's own time");
    }

    /// The step's time reaches the DE1 only while it is idle: armed
    /// mid-steam, it waits, and that steam counts for nothing.
    #[test]
    fn a_step_armed_mid_steam_waits_for_idle() {
        let mut core = ready();
        let _ = state(&mut core, 5, 7, 1_000);
        arm(&mut core, json!([by_milk()]));
        start(&mut core);
        assert!(packets(&core.on_tick(2_000)).is_empty());
        let out = state(&mut core, 2, 0, 30_000);
        assert_eq!(timeouts(&out), [29.0]);
        assert_eq!(step_statuses(&core), [StepStatus::Current]);
    }

    /// A run that doesn't count flows, or whose close waits for Mark done,
    /// asks for nothing; a drop mid-steam leaves the step to do again.
    #[test]
    fn only_a_live_attributed_run_has_a_step() {
        let mut core = ready();
        arm(&mut core, json!([by_milk()]));
        start(&mut core);
        assert_eq!(wanted(&core), (29.0, 160.0));
        core.user_session.recipe_attribution = false;
        assert_eq!(wanted(&core), (60.0, 148.0));
        core.user_session.recipe_attribution = true;
        core.user_session.recipe_close_pending = Some("run:1".into());
        assert_eq!(wanted(&core), (60.0, 148.0));
        core.user_session.recipe_close_pending = None;
        let _ = state(&mut core, 5, 7, 1_000);
        assert!(core.recipe_rowless_claim.is_some());
        let _ = core.reset();
        assert!(core.recipe_rowless_claim.is_none());
        assert!(core.overlay_steam().is_some());
        assert_eq!(core.clock, Duration::from_secs(1));
    }
}

/// #1095: a thermometer connects after the time from milk is set, and the DE1
/// refuses the longer backstop as a steam has begun. It still holds the time
/// from milk, so that stays set.
#[test]
fn a_refused_backstop_keeps_the_time_the_de1_holds() {
    let mut core = ready();
    let _ = weigh(&mut core, 142.0, 1_000);
    assert_eq!(core.steam_milk.override_s(), Some(32.0));
    let _ = core.set_milk_stop_target(Some(60.0));
    let services = [de1_thermometer::decent_temp::SERVICE.to_owned()];
    assert!(
        core.connect_thermometer("thermometer-a", &services)
            .is_some()
    );
    core.thermometer_subscribed(6_000);
    let cold = 500i16.to_le_bytes();
    let stretched = core.on_notification(Source::ThermometerNotify, &cold, 6_000);
    let queued = idle_only(&stretched);
    assert_eq!(queued.len(), 1, "the backstop");
    let _ = state(&mut core, 5, 7, 6_100);
    let _ = core.shot_settings_write_result(&queued[0], false);
    assert_eq!(core.steam_milk.override_s(), Some(32.0));
}

/// −5 s, Top up 5 s, the calibration timer and Brew's note (#848).
#[path = "steam_timers_tests.rs"]
mod timers;

/// "Learn from my stops" (A10).
#[path = "steam_learn_tests.rs"]
mod learn;

/// A recipe's Steam step set for this cup (#1207).
#[path = "steam_one_off_tests.rs"]
mod one_off;
