//! The Steam card's own timers (#848): −5 s is a stop request and never a
//! write, the top-up and the calibration timer change the DE1's only while it
//! is idle and give the user's time back, and Brew's note says what became of
//! a milk weigh.

use de1_protocol::{MachineState, requested_state};

use super::*;
use crate::{SteamCalibrating, SteamMilkNote, SteamNotSet, SteamRunView, SteamTopUp};

const A_DE1: &str = "AA:BB:CC:DD:EE:01";

/// Steam starts flowing at `at`.
fn steam(core: &mut CremaCore, at: u64) -> CoreOutput {
    state(core, 5, 7, at)
}

/// The DE1 is Idle at `at`, its idle-only packets delivered.
fn idle(core: &mut CremaCore, at: u64) -> CoreOutput {
    let mut out = state(core, 2, 0, at);
    report(core, &mut out, true);
    out
}

fn tick(core: &mut CremaCore, at: u64) -> CoreOutput {
    let mut out = core.on_tick(at);
    report(core, &mut out, true);
    out
}

fn top_up(core: &mut CremaCore) -> CoreOutput {
    let mut out = core.steam_top_up();
    report(core, &mut out, true);
    out
}

fn calibrating(core: &mut CremaCore, open: bool) -> CoreOutput {
    let mut out = core.set_steam_calibrating(open);
    report(core, &mut out, true);
    out
}

fn stops(out: &CoreOutput) -> usize {
    let idle = requested_state(MachineState::Idle);
    out.state_requests().iter().filter(|&&b| b == idle).count()
}

fn running(core: &CremaCore) -> SteamRunView {
    core.steam_from_milk_view().running.expect("a steam runs")
}

fn note(core: &CremaCore) -> Option<SteamMilkNote> {
    core.steam_from_milk_view().note
}

fn held(core: &CremaCore) -> Option<u8> {
    core.steam_timeout_on_de1
}

// ── −5 s ─────────────────────────────────────────────────────────────────

#[test]
fn five_seconds_less_stops_the_steam_sooner_and_writes_nothing() {
    let mut core = ready();
    let _ = weigh(&mut core, 142.0, 1_000);
    let _ = steam(&mut core, 10_000);
    let run = running(&core);
    assert_eq!(run.stops_at_s, Some(32.0));
    assert!((run.milk_g.unwrap() - 142.0).abs() < 0.5);
    assert!(run.app_stop && run.can_stop_sooner && !run.puffing);

    let _ = core.on_tick(22_000);
    let tap = core.steam_stop_sooner();
    assert!(tap.commands.is_empty(), "nothing is written: {tap:?}");
    assert_eq!(view(&tap).unwrap().running.unwrap().stops_at_s, Some(27.0));

    // 26.9 s of steam: not yet. 27 s: the stop, once, and no timer write.
    assert_eq!(stops(&core.on_tick(36_900)), 0);
    let due = core.on_tick(37_000);
    assert_eq!(stops(&due), 1);
    assert!(due.commands.contains(&Command::Stop));
    assert!(packets(&due).is_empty());
    assert!(!running(&core).can_stop_sooner);
    assert_eq!(running(&core).stops_at_s, Some(27.0));
    assert!(core.steam_stop_sooner().commands.is_empty(), "stopped");

    let out = idle(&mut core, 37_600);
    assert_eq!(stop_records(&out)[0].by, SteamStopBy::App);
    assert_eq!(core.steam_from_milk_view().running, None);
    // The next steam runs its full time.
    let _ = steam(&mut core, 50_000);
    assert_eq!(running(&core).stops_at_s, Some(32.0));
    assert_eq!(stops(&core.on_tick(81_000)), 0);
}

#[test]
fn each_tap_takes_five_more_and_the_last_stops_now() {
    let mut core = ready();
    let _ = steam(&mut core, 10_000);
    let _ = core.on_tick(48_000);
    for left in [55.0, 50.0, 45.0, 40.0] {
        assert_eq!(stops(&core.steam_stop_sooner()), 0);
        assert_eq!(running(&core).stops_at_s, Some(left));
    }
    // 38 s in, 35 s is past: now.
    assert_eq!(stops(&core.steam_stop_sooner()), 1);
}

/// Only flowing steam counts, as the DE1's timer and the card's clock do.
#[test]
fn heating_before_the_steam_counts_for_nothing() {
    let mut core = ready();
    let _ = state(&mut core, 5, 1, 10_000);
    let _ = core.steam_stop_sooner();
    let _ = steam(&mut core, 40_000);
    assert_eq!(stops(&core.on_tick(94_000)), 0);
    assert_eq!(stops(&core.on_tick(95_000)), 1);
}

/// P7: an app stop isn't known to end steam under a Group Head Controller,
/// nor before the DE1 said whether it has one.
#[test]
fn a_group_head_de1_gets_no_sooner_stop() {
    for ghc in [None, Some(3)] {
        let mut core = ready();
        core.set_ghc_info_for_test(ghc);
        let _ = steam(&mut core, 10_000);
        let run = running(&core);
        assert!(!run.app_stop && !run.can_stop_sooner, "{ghc:?}");
        assert!(core.steam_stop_sooner().commands.is_empty());
        assert_eq!(running(&core).stops_at_s, Some(60.0));
        assert_eq!(stops(&core.on_tick(69_000)), 0, "{ghc:?}");
    }
    // Read while the steam runs: the buttons show.
    let mut core = ready();
    core.set_ghc_info_for_test(None);
    let _ = steam(&mut core, 10_000);
    let _ = mmr(&mut core, MmrRegister::GhcInfo, 0, 11_000);
    assert!(running(&core).app_stop);
}

#[test]
fn a_mirror_asks_for_nothing() {
    let mut core = ready();
    let _ = steam(&mut core, 10_000);
    let _ = core.on_tick(67_000);
    core.set_read_only(true);
    assert!(core.steam_stop_sooner().commands.is_empty());
    assert!(core.set_steam_calibrating(true).commands.is_empty());
    assert_eq!(stops(&core.on_tick(69_000)), 0);
}

/// Crema is back on the DE1 at `A_DE1`, which holds 60 s.
fn relink(core: &mut CremaCore) {
    core.set_de1_link_id(A_DE1);
    core.link.settled = true;
    core.steam_timeout_on_de1 = Some(60);
    core.set_ghc_info_for_test(Some(0));
}

/// −5 s goes with the link: the steam flowing after even a short drop may be
/// another one, so the DE1's timer ends it.
#[test]
fn a_sooner_stop_goes_with_the_link() {
    for back_at in [31_000, 62_000, 200_000] {
        let mut core = ready();
        core.set_de1_link_id(A_DE1);
        let _ = steam(&mut core, 10_000);
        let _ = core.on_tick(30_000);
        let _ = core.steam_stop_sooner();
        let _ = core.steam_stop_sooner();
        let lost = core.de1_link_lost();
        let run = view(&lost).expect("the card hears").running.unwrap();
        assert_eq!((run.stops_at_s, run.can_stop_sooner), (None, false));
        assert_eq!(stops(&core.on_tick(30_500)), 0, "no link");
        relink(&mut core);
        let back = steam(&mut core, back_at);
        let mut sent = stops(&back);
        for t in (back_at + 1_000..back_at + 50_000).step_by(1_000) {
            sent += stops(&core.on_tick(t));
        }
        assert_eq!(sent, 0, "back at {back_at}");
        assert_eq!(running(&core).stops_at_s, Some(60.0));
    }
}

/// The user's 60 s went out after a top-up and its reply was lost: the DE1
/// may hold either. −5 s from the 5 s would stop the steam at once.
#[test]
fn no_sooner_stop_from_a_timer_crema_is_not_sure_of() {
    let mut core = ready();
    let _ = steam(&mut core, 10_000);
    let _ = idle(&mut core, 30_000);
    let _ = top_up(&mut core);
    let _ = steam(&mut core, 40_000);
    let back = state(&mut core, 2, 0, 45_000);
    assert_eq!(timeouts(&back), [60.0]);
    // On its way: not known yet either.
    let _ = steam(&mut core, 46_000);
    assert_eq!(running(&core).stops_at_s, None);
    let _ = core.shot_settings_write_unknown(&idle_only(&back)[0]);
    let _ = core.on_tick(56_000);
    let run = running(&core);
    assert_eq!((run.stops_at_s, run.can_stop_sooner), (None, false));
    assert!(run.app_stop, "Stop is still there");
    assert_eq!(stops(&core.steam_stop_sooner()), 0);
    assert_eq!(stops(&core.on_tick(57_000)), 0);
    // The read-back says which: the button is there.
    let held = ShotSettings::decode(&idle_only(&back)[0]).unwrap();
    let _ = core.on_notification(Source::De1ShotSettings, &held.encode(), 58_000);
    let run = running(&core);
    assert_eq!((run.stops_at_s, run.can_stop_sooner), (Some(60.0), true));
}

/// The wand paused at the machine ends the request: a steam resumed there
/// runs to the DE1's own timer, and a new tap counts from it.
#[test]
fn a_steam_resumed_at_the_machine_runs_on() {
    let mut core = ready();
    let _ = steam(&mut core, 10_000);
    let _ = core.steam_stop_sooner();
    let _ = state(&mut core, 5, 20, 40_000);
    assert!(running(&core).puffing);
    let _ = steam(&mut core, 42_000);
    assert_eq!(running(&core).stops_at_s, Some(60.0));
    assert_eq!(stops(&core.on_tick(69_000)), 0);
    let _ = core.steam_stop_sooner();
    assert_eq!(running(&core).stops_at_s, Some(55.0));
}

// ── Top up 5 s ───────────────────────────────────────────────────────────

/// A steam of 32 s for 142 g, ended at 42 s.
fn steamed() -> CremaCore {
    let mut core = ready();
    let _ = weigh(&mut core, 142.0, 1_000);
    let _ = steam(&mut core, 10_000);
    assert_eq!(core.steam_from_milk_view().top_up, None);
    let _ = idle(&mut core, 42_000);
    assert_eq!(
        core.steam_from_milk_view().top_up,
        Some(SteamTopUp::Offered)
    );
    core
}

#[test]
fn a_top_up_is_five_seconds_for_one_steam() {
    let mut core = steamed();
    let mut out = core.steam_top_up();
    assert_eq!(timeouts(&out), [5.0], "idle-only");
    assert!(plain_timeouts(&out).is_empty());
    assert_eq!(view(&out).unwrap().top_up, Some(SteamTopUp::Waiting));
    report(&mut core, &mut out, true);
    assert_eq!(core.steam_from_milk_view().top_up, Some(SteamTopUp::Set));
    // The milk's time is kept behind it, not shown as the DE1's.
    assert_eq!(core.steam_from_milk_view().applied_s, Some(32.0));

    let _ = steam(&mut core, 50_000);
    assert_eq!(running(&core).stops_at_s, Some(5.0));
    let out = idle(&mut core, 55_000);
    assert_eq!(timeouts(&out), [32.0], "the milk's time is back");
    // Its 5 s say nothing about the 142 g.
    let record = &stop_records(&out)[0];
    assert_eq!((record.milk_g, record.from_milk), (None, false));
    assert_eq!(record.timeout_s, Some(5.0));
    // And another is offered.
    assert_eq!(
        core.steam_from_milk_view().top_up,
        Some(SteamTopUp::Offered)
    );
}

/// A top-up's 5 s lapse after a minute (#1193 review): a Start steam of its
/// own that never began offers no Try again, which could then run the full
/// time. Brew's own steam still does.
#[test]
fn a_top_up_that_never_began_offers_no_try_again() {
    let retries = |core: &mut CremaCore, at: u64| {
        let _ = core.request_machine_state(MachineState::Steam);
        let out = tick(core, at);
        out.events
            .iter()
            .filter_map(|e| match e {
                Event::FlowNotEntered { retry, .. } => Some(*retry),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let mut core = steamed();
    let _ = top_up(&mut core);
    assert_eq!(held(&core), Some(5));
    assert_eq!(retries(&mut core, 50_000), [false]);
    let _ = tick(&mut core, 103_000);
    assert_eq!(held(&core), Some(32), "the top-up lapsed");
    assert_eq!(retries(&mut core, 110_000), [true]);
}

#[test]
fn a_top_up_asked_for_while_the_de1_is_busy_waits_for_idle() {
    let mut core = steamed();
    let _ = state(&mut core, 15, 0, 43_000);
    let out = core.steam_top_up();
    assert!(packets(&out).is_empty());
    assert_eq!(view(&out).unwrap().top_up, Some(SteamTopUp::Waiting));
    assert_eq!(timeouts(&idle(&mut core, 46_000)), [5.0]);
    assert_eq!(core.steam_from_milk_view().top_up, Some(SteamTopUp::Set));
}

#[test]
fn an_offer_lasts_a_minute_and_so_does_a_top_up_with_no_steam() {
    let mut core = steamed();
    let _ = tick(&mut core, 101_900);
    assert!(core.steam_from_milk_view().top_up.is_some());
    assert_eq!(
        view(&tick(&mut core, 102_000)).expect("it goes").top_up,
        None
    );
    assert!(top_up(&mut core).commands.is_empty(), "no longer offered");

    let mut core = steamed();
    let _ = tick(&mut core, 90_000);
    let _ = top_up(&mut core);
    assert!(timeouts(&tick(&mut core, 149_900)).is_empty());
    assert_eq!(timeouts(&tick(&mut core, 150_000)), [32.0]);
    assert_eq!(core.steam_from_milk_view().top_up, None);
}

/// A top-up's minute never ends mid-steam: that steam is the top-up.
#[test]
fn a_top_up_steam_started_in_time_is_its_own() {
    let mut core = steamed();
    let _ = top_up(&mut core);
    let _ = steam(&mut core, 101_000);
    assert!(packets(&tick(&mut core, 104_000)).is_empty());
    assert_eq!(core.steam_from_milk_view().top_up, Some(SteamTopUp::Set));
    assert_eq!(stop_records(&idle(&mut core, 106_000))[0].milk_g, None);
}

#[test]
fn a_top_up_ends_with_a_typed_time_steam_off_or_another_link() {
    let mut core = steamed();
    let _ = top_up(&mut core);
    assert_eq!(timeouts(&core.set_steam_time(40.0)), [40.0]);
    assert_eq!(core.steam_from_milk_view().top_up, None);

    let mut core = steamed();
    let _ = top_up(&mut core);
    let mut off = core.set_steam_hotwater_targets(&targets(0.0, 5.0));
    report(&mut core, &mut off, true);
    assert_eq!(core.steam_from_milk_view().top_up, None);
    assert_eq!(held(&core), Some(32));

    let mut core = steamed();
    let _ = top_up(&mut core);
    let _ = core.de1_link_lost();
    assert_eq!(core.effective_steam_timeout(60.0), 60.0);
}

/// The shells' targets still carry the 5 s, the milk's 32 s or the user's own
/// 60 s while a top-up stands: none of them is a time the user typed.
#[test]
fn an_echo_during_a_top_up_is_not_a_typed_time() {
    for echo in [5.0, 32.0, 60.0] {
        let mut core = steamed();
        let _ = top_up(&mut core);
        let out = core.set_steam_hotwater_targets(&targets(148.0, echo));
        assert!(timeouts(&out).is_empty(), "{echo}");
        assert_eq!(core.steam_from_milk_view().top_up, Some(SteamTopUp::Set));
        let _ = steam(&mut core, 50_000);
        assert_eq!(timeouts(&idle(&mut core, 55_000)), [32.0], "{echo}");
    }
}

/// A refused top-up is written again at the next Idle, and the milk's time
/// isn't lost for it.
#[test]
fn a_refused_top_up_keeps_the_milks_time() {
    let mut core = steamed();
    let mut out = core.steam_top_up();
    report(&mut core, &mut out, false);
    assert_eq!(core.steam_from_milk_view().applied_s, Some(32.0));
    assert_eq!(
        core.steam_from_milk_view().top_up,
        Some(SteamTopUp::Waiting)
    );
}

/// The link drops mid-steam and the user connects another DE1: the shell
/// resets the core, and the steam before isn't that machine's to top up.
#[test]
fn no_top_up_on_another_de1() {
    let mut core = ready();
    core.set_de1_link_id(A_DE1);
    let _ = steam(&mut core, 10_000);
    let _ = core.de1_link_lost();
    let _ = core.reset();
    core.set_de1_link_id("AA:BB:CC:DD:EE:02");
    core.link.settled = true;
    core.steam_timeout_on_de1 = Some(60);
    let _ = idle(&mut core, 20_000);
    let _ = mmr(&mut core, MmrRegister::SerialNumber, SERIAL + 1, 20_100);
    assert_eq!(core.steam_from_milk_view().top_up, None);
    assert!(top_up(&mut core).commands.is_empty());
}

#[test]
fn no_top_up_is_offered_for_no_steam() {
    let mut core = ready();
    // Stopped while still heating.
    let _ = state(&mut core, 5, 1, 10_000);
    let _ = idle(&mut core, 12_000);
    assert_eq!(core.steam_from_milk_view().top_up, None);
    assert!(top_up(&mut core).commands.is_empty());
}

// ── The calibration timer ────────────────────────────────────────────────

#[test]
fn the_calibration_sheet_holds_120_s_and_gives_the_time_back() {
    let mut core = ready();
    let out = calibrating(&mut core, true);
    assert_eq!(timeouts(&out), [120.0]);
    assert_eq!(
        core.steam_from_milk_view().calibrating,
        Some(SteamCalibrating::Set)
    );
    // A weigh on the sheet changes nothing on the DE1.
    let out = weigh(&mut core, 142.0, 1_000);
    assert!(timeouts(&out).is_empty());
    assert!((core.steam_from_milk_view().milk_g.unwrap() - 142.0).abs() < 0.5);

    let _ = steam(&mut core, 10_000);
    assert_eq!(running(&core).stops_at_s, Some(120.0));
    // Closed mid-steam: the DE1's timer stays until it is idle.
    assert!(packets(&calibrating(&mut core, false)).is_empty());
    let out = idle(&mut core, 46_000);
    let record = &stop_records(&out)[0];
    assert!((record.milk_g.unwrap() - 142.0).abs() < 0.5);
    assert!(!record.from_milk);
    assert_eq!(timeouts(&out), [32.0]);
    assert_eq!(core.steam_from_milk_view().calibrating, None);
}

/// With "Steam from milk weight" off the sheet still reads the jug, once it is
/// steady, and the DE1 gets no time from it.
#[test]
fn the_calibration_sheet_weighs_the_milk_with_the_feature_off() {
    let milk = |core: &CremaCore| core.steam_from_milk_view().milk_g.map(f32::round);
    let mut core = ready();
    let _ = core.set_steam_from_milk(false);
    let _ = calibrating(&mut core, true);
    let _ = place_jug(&mut core, 1_000);
    // Poured, then steady.
    for t in (3_800..7_500).step_by(100) {
        let poured = 142.0_f32.min((t - 3_700) as f32 / 10.0);
        let _ = hold(&mut core, JUG_G + 0.3 + poured, t, t);
        let seen = milk(&core);
        assert!(
            seen.is_none() || seen == Some(142.0),
            "only steady milk: {seen:?} at {t}"
        );
    }
    let v = core.steam_from_milk_view();
    assert_eq!((v.status, milk(&core)), (SteamMilkStatus::Off, Some(142.0)));
    assert_eq!(v.container_id.as_deref(), Some("container:jug"));
    assert_eq!((v.seconds, v.applied_s, v.note), (None, None, None));
    assert_eq!(held(&core), Some(120));

    let _ = hold(&mut core, 0.0, 7_500, 9_000);
    assert_eq!(milk(&core), None, "lifted");
    let _ = steam(&mut core, 10_000);
    let out = idle(&mut core, 46_000);
    assert_eq!(stop_records(&out)[0].milk_g.map(f32::round), Some(142.0));
    let closed = calibrating(&mut core, false);
    assert_eq!(timeouts(&closed), [60.0], "the user's own");
}

/// Off and with the sheet closed, nothing follows the scale: the sheet's milk
/// leaves the view, and isn't the next steam's.
#[test]
fn the_sheets_milk_goes_with_the_sheet_when_the_feature_is_off() {
    let mut core = ready();
    let _ = core.set_steam_from_milk(false);
    let _ = calibrating(&mut core, true);
    let _ = weigh(&mut core, 142.0, 1_000);
    assert!(core.steam_from_milk_view().milk_g.is_some());
    let _ = calibrating(&mut core, false);
    assert_eq!(core.steam_from_milk_view().milk_g, None);
    let _ = hold(&mut core, JUG_G + 200.0, 5_600, 8_000);
    assert_eq!(core.steam_from_milk_view().milk_g, None);
    let _ = steam(&mut core, 10_000);
    let out = idle(&mut core, 40_000);
    assert_eq!(stop_records(&out)[0].milk_g, None);
}

/// With no calibration yet, it is the user's own time that comes back.
#[test]
fn a_cancelled_first_calibration_restores_the_users_time() {
    let mut core = ready();
    let _ = core.remove_steam_calibration_point(1);
    let _ = calibrating(&mut core, true);
    assert_eq!(held(&core), Some(120));
    assert_eq!(timeouts(&calibrating(&mut core, false)), [60.0]);
}

#[test]
fn a_forgotten_calibration_sheet_lets_the_timer_go() {
    let mut core = ready();
    let _ = calibrating(&mut core, true);
    let _ = steam(&mut core, 600_000);
    let _ = idle(&mut core, 630_000);
    assert_eq!(core.steam_from_milk_view().top_up, None, "not on the sheet");
    // 15 minutes from the last steam, not from the opening.
    assert!(timeouts(&tick(&mut core, 1_529_000)).is_empty());
    assert_eq!(timeouts(&tick(&mut core, 1_530_000)), [60.0]);
    assert_eq!(core.steam_from_milk_view().calibrating, None);
}

/// The sheet is the app's: it stays open across a drop, and the next link's
/// sweep writes its 120 s.
#[test]
fn the_calibration_timer_outlives_a_drop() {
    let mut core = ready();
    let _ = calibrating(&mut core, true);
    let _ = core.de1_link_lost();
    assert_eq!(core.effective_steam_timeout(60.0), 120.0);
}

/// Disconnected, or another DE1 connected: that one isn't given 120 s, and an
/// open sheet hears that it has to ask again.
#[test]
fn a_reset_lets_the_calibration_timer_go() {
    let mut core = ready();
    let _ = calibrating(&mut core, true);
    let out = core.reset();
    assert_eq!(view(&out).expect("the sheet hears").calibrating, None);
    assert_eq!(core.effective_steam_timeout(60.0), 60.0);
    let _ = core.set_steam_calibrating(true);
    assert_eq!(core.effective_steam_timeout(60.0), 120.0);
}

/// Behind the sheet's 120 s or a top-up's 5 s the DE1 doesn't hold the time
/// from milk: refused once those are over, with the jug gone, it was never
/// set.
#[test]
fn a_time_behind_a_stand_in_has_not_landed() {
    let behind_sheet = || {
        let mut core = ready();
        let _ = calibrating(&mut core, true);
        let _ = weigh(&mut core, 200.0, 1_000);
        let _ = hold(&mut core, 0.0, 5_600, 7_000);
        let out = core.set_steam_calibrating(false);
        (core, out)
    };
    let behind_top_up = || {
        let mut core = ready();
        let _ = steam(&mut core, 1_000);
        let _ = idle(&mut core, 11_000);
        let _ = top_up(&mut core);
        let _ = weigh(&mut core, 200.0, 12_000);
        let _ = hold(&mut core, 0.0, 16_600, 18_000);
        let out = core.on_tick(80_000);
        (core, out)
    };
    for (what, (mut core, mut out)) in [("sheet", behind_sheet()), ("top-up", behind_top_up())] {
        assert_eq!(core.steam_from_milk_view().applied_s, Some(45.0), "{what}");
        assert_eq!(timeouts(&out), [45.0], "{what}");
        report(&mut core, &mut out, false);
        assert_eq!(core.steam_from_milk_view().applied_s, None, "{what}");
    }
}

#[test]
fn the_preview_is_the_time_with_the_point_saved() {
    let mut core = ready();
    let _ = core.remove_steam_calibration_point(1);
    let p = CalibrationPoint {
        flow_ml_s: 1.2,
        milk_g: 150.0,
        seconds: 36.0,
        ..point()
    };
    assert_eq!(core.steam_calibration_preview(p.clone(), 142.0), Some(34.0));
    assert!(core.steam_calibration().points.is_empty(), "nothing saved");
    let json = serde_json::to_string(&p).unwrap();
    assert_eq!(
        core.steam_calibration_preview_json(&json, 142.0),
        Some(34.0)
    );
    assert_eq!(core.steam_calibration_preview(p, 20.0), None);
    assert_eq!(core.steam_calibration_preview_json("{}", 142.0), None);
}

/// Milk weighed on the sheet before its 120 s is on the DE1, and that packet
/// refused: the milk's time is still the one that comes back.
#[test]
fn a_refused_calibration_timer_keeps_the_milks_time() {
    let mut core = ready();
    let mut out = core.set_steam_calibrating(true);
    let _ = weigh_queued(&mut core, 142.0, 1_000);
    let _ = hold_queued(&mut core, 0.0, 5_600, 7_000);
    report(&mut core, &mut out, false);
    assert_eq!(core.steam_from_milk_view().applied_s, Some(32.0));
    assert_eq!(timeouts(&calibrating(&mut core, false)), [32.0]);
}

// ── Brew's note ──────────────────────────────────────────────────────────

#[test]
fn the_note_says_the_time_set_until_a_steam_or_a_shot() {
    for flow in [5, 4] {
        let mut core = ready();
        let mut out = weigh_queued(&mut core, 142.0, 1_000);
        assert_eq!(note(&core), None, "not on the DE1 yet");
        report(&mut core, &mut out, true);
        let n = note(&core).expect("set");
        assert_eq!((n.seconds, n.not_set, n.needed_s), (Some(32.0), None, None));
        assert!((n.milk_g - 142.0).abs() < 0.5);
        assert_eq!(n.container_id, "container:jug");
        let _ = hold(&mut core, 0.0, 6_000, 8_000);
        assert_eq!(note(&core), Some(n), "the jug lifted");
        let _ = state(&mut core, flow, 7, 9_000);
        assert_eq!(note(&core), None, "state {flow}");
    }
    // The jug that never left the scale isn't weighed again by its steam.
    let mut core = ready();
    let _ = weigh(&mut core, 142.0, 1_000);
    let _ = steam(&mut core, 6_000);
    let _ = idle(&mut core, 9_000);
    let _ = hold(&mut core, JUG_G + 142.3, 9_100, 12_000);
    assert_eq!(status(&core), SteamMilkStatus::Set);
    assert_eq!(note(&core), None);
}

/// The jug is lifted while its time is still on its way: the note comes when
/// the DE1 takes it, and never for one it refused.
#[test]
fn a_jug_lifted_before_its_time_lands_still_gets_its_note() {
    for delivered in [true, false] {
        let mut core = ready();
        let mut out = weigh_queued(&mut core, 142.0, 1_000);
        let _ = hold_queued(&mut core, 0.0, 4_600, 6_000);
        assert_eq!(note(&core), None);
        report(&mut core, &mut out, delivered);
        assert_eq!(
            note(&core).map(|n| n.seconds),
            delivered.then_some(Some(32.0))
        );
    }
}

#[test]
fn the_note_says_why_no_time_is_set() {
    let why = |core: &mut CremaCore, milk_g: f32| {
        let _ = weigh(core, milk_g, 1_000);
        let _ = hold(core, 0.0, 5_600, 7_000);
        let n = note(core).expect("a note, the jug lifted");
        assert_eq!((n.seconds, n.needed_s), (None, None));
        assert!((n.milk_g - milk_g).abs() < 0.5);
        n.not_set.expect("a reason")
    };
    assert_eq!(why(&mut ready(), 32.0), SteamNotSet::TooLittle);

    let mut core = ready();
    core.set_containers(vec![jug(Some(300.0))]);
    assert_eq!(why(&mut core, 320.0), SteamNotSet::OverCapacity);

    let mut core = ready();
    let _ = core.remove_steam_calibration_point(1);
    assert_eq!(why(&mut core, 142.0), SteamNotSet::NotCalibrated);

    let mut core = ready();
    let _ = core.set_steam_flow(2.0);
    assert_eq!(why(&mut core, 142.0), SteamNotSet::FlowNotCalibrated);

    let mut core = ready();
    let _ = core.set_steam_hotwater_targets(&targets(0.0, 60.0));
    assert_eq!(why(&mut core, 142.0), SteamNotSet::SteamOff);
}

#[test]
fn the_note_follows_what_changes_the_answer() {
    let mut core = ready();
    let _ = core.remove_steam_calibration_point(1);
    let _ = weigh(&mut core, 142.0, 1_000);
    let mut out = core.add_steam_calibration_point(point()).unwrap();
    report(&mut core, &mut out, true);
    assert_eq!(note(&core).unwrap().seconds, Some(32.0), "calibrated");
    // Typed over: the user's own.
    let _ = core.set_steam_time(40.0);
    assert_eq!(note(&core), None);

    // Steam turned off with the jug gone: the time isn't set any more.
    let mut core = ready();
    let _ = weigh(&mut core, 142.0, 1_000);
    let _ = hold(&mut core, 0.0, 5_600, 7_000);
    let _ = core.set_steam_hotwater_targets(&targets(0.0, 60.0));
    assert_eq!(note(&core), None);

    // The feature off, or no DE1 known: no note.
    let mut core = ready();
    let _ = core.set_steam_from_milk(false);
    let _ = weigh(&mut core, 32.0, 1_000);
    assert_eq!(note(&core), None);
    let mut core = ready();
    let _ = core.reset();
    let _ = weigh(&mut core, 142.0, 1_000);
    assert_eq!(note(&core), None);
}

#[test]
fn milk_that_needs_more_than_120_s_gets_120_and_says_so() {
    let mut core = ready();
    core.set_containers(vec![jug(None)]);
    let out = weigh(&mut core, 560.0, 1_000);
    assert_eq!(timeouts(&out), [120.0]);
    let v = core.steam_from_milk_view();
    assert_eq!((v.seconds, v.needed_s), (Some(120.0), Some(126.0)));
    let n = note(&core).unwrap();
    assert_eq!((n.seconds, n.needed_s), (Some(120.0), Some(126.0)));
    assert_eq!(v.container_id.as_deref(), Some("container:jug"));
}

/// A new weigh that gives the same time is the one the card names.
#[test]
fn the_same_time_for_new_milk_names_the_new_milk() {
    let mut core = ready();
    let _ = weigh(&mut core, 141.0, 1_000);
    let _ = hold(&mut core, 0.0, 5_600, 7_000);
    let out = weigh(&mut core, 143.0, 60_000);
    assert!(timeouts(&out).is_empty(), "32 s both");
    let v = core.steam_from_milk_view();
    assert!((v.applied_milk_g.unwrap() - 143.0).abs() < 0.5);
    assert!(v.applied_at_ms.unwrap() > 60_000);
}
