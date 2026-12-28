//! Bookoo tare fallback and scale-timer check (#654).
//!
//! A Mini in Auto gets `01` alone; `07` follows once, only when the `01` did
//! not zero the scale (Auto *done*) and only on V1.4.2 and later. An Ultra
//! gets `07` then `01` only on a fresh Done, and never a fallback. Every tare
//! path watches for the landing. The scale timer is stopped before its reset,
//! and checked after the shot's reset and start.

use de1_domain::{HotWaterDose, HotWaterMode};
use de1_scale::bookoo;

use crate::tests::{hotwater_settings, set_packet};
use crate::{Command, CoreOutput, CremaCore, Event, ScaleTimerStage, Source, SteamHotWaterTargets};

/// A Bookoo weight frame for `g` grams with the timer at `timer_ms`.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn frame(g: f32, timer_ms: u32) -> [u8; 20] {
    let c = (g.abs() * 100.0).round() as u32;
    let mut p = [0u8; 20];
    p[..10].copy_from_slice(&[
        0x03,
        0x0B,
        (timer_ms >> 16) as u8,
        (timer_ms >> 8) as u8,
        timer_ms as u8,
        0x01,
        if g < 0.0 { b'-' } else { b'+' },
        (c >> 16) as u8,
        (c >> 8) as u8,
        c as u8,
    ]);
    p[10] = b'+';
    p[19] = p[..19].iter().fold(0, |a, &b| a ^ b);
    p
}

/// A weight frame with the timer at 0.
fn grams(g: f32) -> [u8; 20] {
    frame(g, 0)
}

/// `t` as the scale timer's milliseconds.
fn ms(t: u64) -> u32 {
    u32::try_from(t).expect("a test time")
}

/// A `03 0c` serial reply reporting firmware `fw`.
pub(crate) fn serial(fw: u16) -> Vec<u8> {
    let mut f = vec![0u8; 20];
    f[..2].copy_from_slice(&[0x03, 0x0C]);
    f[2..4].copy_from_slice(&fw.to_be_bytes());
    f[19] = f[..19].iter().fold(0, |a, &b| a ^ b);
    f
}

/// A `03 0e` settings reply with `mode` active (0 Flow-Rate, 1 Timer, 2 Auto).
pub(crate) fn settings(mode: u8) -> Vec<u8> {
    let mut f = vec![0u8; 20];
    f[..2].copy_from_slice(&[0x03, 0x0E]);
    f[2] = mode;
    f[3] = 0b111;
    f[19] = f[..19].iter().fold(0, |a, &b| a ^ b);
    f
}

/// An Ultra `03 0D` automatic-mode event.
fn ultra_event(event: u8) -> Vec<u8> {
    let mut f = vec![0u8; 20];
    f[..3].copy_from_slice(&[0x03, 0x0D, event]);
    f[19] = f[..19].iter().fold(0, |a, &b| a ^ b);
    f
}

/// A core with a Bookoo on firmware `fw`, reporting `mode` if given.
fn bookoo_core(fw: u16, mode: Option<u8>) -> CremaCore {
    let mut core = CremaCore::new();
    core.connect_scale("BOOKOO_SC", &[]);
    core.set_test_profile_yield(Some(36.0));
    core.on_notification(Source::ScaleCommand, &serial(fw), 100);
    if let Some(mode) = mode {
        core.on_notification(Source::ScaleCommand, &settings(mode), 200);
    }
    core
}

/// A Mini on V1.4.3 in Auto.
fn mini_auto() -> CremaCore {
    bookoo_core(143, Some(2))
}

fn writes(out: &CoreOutput) -> Vec<Vec<u8>> {
    out.commands
        .iter()
        .filter_map(|c| match c {
            Command::WriteScale { data } => Some(data.clone()),
            _ => None,
        })
        .collect()
}

fn count(out: &CoreOutput, wanted: [u8; 6]) -> usize {
    writes(out).iter().filter(|w| **w == wanted).count()
}

/// Feed `g` every 100 ms over `[from, to)` and collect the outputs.
fn feed(core: &mut CremaCore, g: f32, from: u64, to: u64) -> Vec<(u64, CoreOutput)> {
    (from..to)
        .step_by(100)
        .map(|t| (t, core.on_notification(Source::ScaleWeight, &grams(g), t)))
        .collect()
}

/// When each `wanted` frame went out in `outs`.
fn sent_at(outs: &[(u64, CoreOutput)], wanted: [u8; 6]) -> Vec<u64> {
    outs.iter()
        .flat_map(|(t, o)| std::iter::repeat_n(*t, count(o, wanted)))
        .collect()
}

/// Enter Espresso preheat (no flow yet) at 1 000 ms.
fn preheat(core: &mut CremaCore) {
    let out = core.on_notification(Source::De1State, &[4, 1], 1_000);
    assert!(out.events.contains(&Event::ShotStarted));
}

/// Settle `g` on the scale from `from` until the shot-start (or late-cup)
/// tare fires; returns when it fired.
fn settle_until_tare(core: &mut CremaCore, g: f32, from: u64) -> u64 {
    for t in (from..from + 2_000).step_by(100) {
        let out = core.on_notification(Source::ScaleWeight, &grams(g), t);
        if count(&out, bookoo::TARE) > 0 {
            assert_eq!(count(&out, bookoo::TARE_AND_START), 0, "01 alone");
            return t;
        }
    }
    panic!("no tare fired");
}

/// A tare sent at `at` that never lands: `07` once, at its timeout, then the
/// wait ends after one more window with no second fallback.
fn assert_falls_back_once(core: &mut CremaCore, g: f32, at: u64) {
    let outs = feed(core, g, at + 100, at + 3_100);
    assert_eq!(
        sent_at(&outs, bookoo::TARE_AND_START),
        vec![at + 1_500],
        "07 once, at the timeout"
    );
    assert!(core.tare_gate.is_none(), "the extra window ended");
}

/// A tare sent at `at` that lands on the next reading: no `07`.
fn assert_lands_without_fallback(core: &mut CremaCore, at: u64) {
    let outs = feed(core, 0.0, at + 100, at + 3_100);
    assert!(sent_at(&outs, bookoo::TARE_AND_START).is_empty());
    assert!(core.tare_gate.is_none());
}

#[test]
fn mini_auto_manual_tare_sends_tare_and_start_only_when_it_did_not_land() {
    // Lands: 01 alone, and nothing more.
    let mut core = mini_auto();
    core.on_notification(Source::ScaleWeight, &grams(250.0), 300);
    assert_eq!(writes(&core.tare_scale()), vec![bookoo::TARE.to_vec()]);
    let mut outs = feed(&mut core, 250.0, 400, 600);
    outs.extend(feed(&mut core, 0.0, 600, 4_000));
    outs.extend(feed(&mut core, 250.0, 4_000, 6_000));
    assert!(sent_at(&outs, bookoo::TARE_AND_START).is_empty());

    // Doesn't land: 07 once at the timeout, one more window, never a second;
    // the watch never holds the weight at zero.
    let mut core = mini_auto();
    core.on_notification(Source::ScaleWeight, &grams(250.0), 300);
    assert_eq!(writes(&core.tare_scale()), vec![bookoo::TARE.to_vec()]);
    let outs = feed(&mut core, 250.0, 400, 6_000);
    assert_eq!(sent_at(&outs, bookoo::TARE_AND_START), vec![1_800]);
    for (t, out) in &outs {
        let weight = out.events.iter().find_map(|e| match e {
            Event::ScaleReading { weight, .. } => Some(*weight),
            _ => None,
        });
        assert!(weight.is_some_and(|w| w > 200.0), "{t}: held at {weight:?}");
    }
}

#[test]
fn mini_auto_settled_shot_start_tare_falls_back_once() {
    let mut core = mini_auto();
    preheat(&mut core);
    let at = settle_until_tare(&mut core, 250.0, 1_100);
    assert_falls_back_once(&mut core, 250.0, at);

    let mut core = mini_auto();
    preheat(&mut core);
    let at = settle_until_tare(&mut core, 250.0, 1_100);
    assert_lands_without_fallback(&mut core, at);
}

#[test]
fn mini_auto_first_flow_tare_falls_back_once() {
    for lands in [false, true] {
        let mut core = mini_auto();
        preheat(&mut core);
        // A reading that drifts never settles: no tare before flow.
        let mut t = 1_100;
        for i in 0..12u16 {
            let out =
                core.on_notification(Source::ScaleWeight, &grams(200.0 - 0.47 * f32::from(i)), t);
            assert_eq!(count(&out, bookoo::TARE), 0);
            t += 100;
        }
        // First flow: the fallback shot-start tare, 01 alone.
        let out = core.on_notification(Source::De1State, &[4, 4], t);
        assert_eq!(count(&out, bookoo::TARE), 1);
        assert_eq!(count(&out, bookoo::TARE_AND_START), 0);
        if lands {
            assert_lands_without_fallback(&mut core, t);
        } else {
            assert_falls_back_once(&mut core, 195.0, t);
        }
    }
}

#[test]
fn mini_auto_late_cup_retare_falls_back_once() {
    for lands in [false, true] {
        let mut core = mini_auto();
        preheat(&mut core);
        // Empty platform: the shot-start tare fires and lands.
        let at = settle_until_tare(&mut core, 0.0, 1_100);
        let outs = feed(&mut core, 0.0, at + 100, at + 1_200);
        assert!(sent_at(&outs, bookoo::TARE_AND_START).is_empty());
        // A 180 g cup goes down and settles: the late-cup re-tare, 01 alone.
        let at = settle_until_tare(&mut core, 180.0, at + 1_200);
        if lands {
            assert_lands_without_fallback(&mut core, at);
        } else {
            assert_falls_back_once(&mut core, 180.0, at);
        }
    }
}

#[test]
fn mini_auto_hot_water_tare_falls_back_once() {
    for lands in [false, true] {
        let mut core = mini_auto();
        core.on_notification(Source::ScaleWeight, &grams(0.0), 300);
        set_packet(&mut core, hotwater_settings(150.0));
        let out = core.on_notification(Source::De1State, &[6, 5], 1_000);
        assert_eq!(count(&out, bookoo::TARE), 1);
        assert_eq!(count(&out, bookoo::TARE_AND_START), 0);
        if lands {
            assert_lands_without_fallback(&mut core, 1_000);
        } else {
            assert_falls_back_once(&mut core, 300.0, 1_000);
        }
    }
}

/// The hot-water modes, each with a target of its own.
fn water_modes() -> [HotWaterMode; 3] {
    [
        HotWaterMode::Volume,
        HotWaterMode::Ratio,
        HotWaterMode::Time,
    ]
}

/// A Mini in Auto holding a 250 g jug, hot water set to `mode`.
fn jug_for(mode: HotWaterMode, auto_tare: bool) -> CremaCore {
    let mut core = mini_auto();
    core.set_auto_tare(auto_tare);
    set_packet(&mut core, hotwater_settings(150.0));
    let _ = core.set_steam_hotwater_targets(&SteamHotWaterTargets {
        steam_temp_c: 150.0,
        steam_timeout_s: 120.0,
        hot_water_temp_c: 85.0,
        hot_water: HotWaterDose {
            mode,
            ..HotWaterDose::default()
        },
    });
    core.on_notification(Source::ScaleWeight, &grams(250.0), 300);
    core
}

/// #1120: zeroing the scale under a pour resets the weight it is measured
/// by. Refused from the pour's start to its end, in every mode, with auto-tare
/// on or off.
#[test]
fn a_manual_tare_is_refused_while_hot_water_pours() {
    for mode in water_modes() {
        for auto_tare in [true, false] {
            let case = format!("{mode:?}, auto-tare {auto_tare}");
            let mut core = jug_for(mode, auto_tare);
            // Heating, then pouring, then ending.
            for (substate, at) in [(1, 1_000), (5, 2_000), (6, 4_000)] {
                core.on_notification(Source::De1State, &[6, substate], at);
                let out = core.tare_scale();
                assert!(writes(&out).is_empty(), "{case}, substate {substate}");
                assert_eq!(out.events, [Event::TareRefusedHotWater], "{case}");
            }
            core.on_notification(Source::De1State, &[2, 0], 5_000);
            let out = core.tare_scale();
            assert_eq!(writes(&out), vec![bookoo::TARE.to_vec()], "{case}");
            assert!(out.events.is_empty(), "{case}");
        }
    }
    // A flush is not measured by weight: its tare goes out.
    let mut core = jug_for(HotWaterMode::Volume, true);
    core.on_notification(Source::De1State, &[15, 5], 1_000);
    assert_eq!(writes(&core.tare_scale()), vec![bookoo::TARE.to_vec()]);
}

/// The water session outlives a dropped DE1 link: the tare goes out until the
/// DE1 is back and still pouring.
#[test]
fn a_manual_tare_goes_out_while_the_de1_link_is_down() {
    let mut core = jug_for(HotWaterMode::Volume, true);
    core.on_notification(Source::De1State, &[6, 5], 1_000);
    assert_eq!(core.tare_scale().events, [Event::TareRefusedHotWater]);
    let _ = core.de1_link_lost();
    let out = core.tare_scale();
    assert_eq!(writes(&out), vec![bookoo::TARE.to_vec()]);
    assert!(out.events.is_empty());
    core.on_notification(Source::De1State, &[6, 5], 5_000);
    let out = core.tare_scale();
    assert!(writes(&out).is_empty());
    assert_eq!(out.events, [Event::TareRefusedHotWater]);
}

/// #1120: the pour's own tare is unchanged, its fallback included.
#[test]
fn the_pours_own_tare_still_goes_out_with_its_fallback() {
    for mode in [HotWaterMode::Volume, HotWaterMode::Ratio] {
        let mut core = jug_for(mode, true);
        let out = core.on_notification(Source::De1State, &[6, 5], 1_000);
        assert_eq!(writes(&out), vec![bookoo::TARE.to_vec()], "{mode:?}");
        // A refused tare in between leaves its wait alone.
        let _ = core.tare_scale();
        let outs = feed(&mut core, 250.0, 1_100, 6_000);
        assert_eq!(sent_at(&outs, bookoo::TARE_AND_START).len(), 1, "{mode:?}");
    }
}

/// #1120: a tare sent just before the pour that didn't land gets no fallback
/// once the water runs, nor after it.
#[test]
fn a_tare_before_the_pour_sends_no_fallback_into_it() {
    for (mode, auto_tare) in [
        (HotWaterMode::Time, true),
        (HotWaterMode::Time, false),
        (HotWaterMode::Volume, false),
        (HotWaterMode::Ratio, false),
    ] {
        let case = format!("{mode:?}, auto-tare {auto_tare}");
        let mut core = jug_for(mode, auto_tare);
        assert_eq!(writes(&core.tare_scale()), vec![bookoo::TARE.to_vec()]);
        let out = core.on_notification(Source::De1State, &[6, 5], 1_000);
        assert!(writes(&out).is_empty(), "{case}: no tare of the pour's own");
        let mut outs = feed(&mut core, 250.0, 1_100, 4_000);
        core.on_notification(Source::De1State, &[2, 0], 4_000);
        outs.extend(feed(&mut core, 250.0, 4_100, 8_000));
        for (t, out) in &outs {
            assert!(writes(out).is_empty(), "{case}: {t}");
        }
    }
}

#[test]
fn mini_auto_on_1_4_1_never_sends_tare_and_start() {
    // A manual tare and a shot-start tare that never land.
    let mut core = bookoo_core(141, Some(2));
    core.on_notification(Source::ScaleWeight, &grams(250.0), 300);
    assert_eq!(writes(&core.tare_scale()), vec![bookoo::TARE.to_vec()]);
    let mut outs = feed(&mut core, 250.0, 400, 900);
    preheat(&mut core);
    outs.extend(feed(&mut core, 250.0, 1_100, 8_000));
    assert!(!sent_at(&outs, bookoo::TARE).is_empty(), "the shot tared");
    assert!(sent_at(&outs, bookoo::TARE_AND_START).is_empty());
}

#[test]
fn ultra_fresh_stopped_tares_with_tare_and_start_then_tare() {
    let mut core = bookoo_core(403, None);
    core.on_notification(Source::ScaleWeight, &grams(250.0), 300);
    core.on_notification(Source::ScaleCommand, &ultra_event(0), 400);
    assert_eq!(
        writes(&core.tare_scale()),
        vec![bookoo::TARE_AND_START.to_vec(), bookoo::TARE.to_vec()]
    );
    // It doesn't land: no fallback on an Ultra.
    let outs = feed(&mut core, 250.0, 500, 5_000);
    assert!(sent_at(&outs, bookoo::TARE_AND_START).is_empty());
    // The 07 left done: the next tare is 01 alone.
    assert_eq!(writes(&core.tare_scale()), vec![bookoo::TARE.to_vec()]);
    // A new Stopped event is fresh again, and one that lands is the same.
    core.on_notification(Source::ScaleWeight, &ultra_event(0), 5_100);
    assert_eq!(
        writes(&core.tare_scale()),
        vec![bookoo::TARE_AND_START.to_vec(), bookoo::TARE.to_vec()]
    );
    let outs = feed(&mut core, 0.0, 5_200, 8_000);
    assert!(sent_at(&outs, bookoo::TARE_AND_START).is_empty());
}

#[test]
fn ultra_without_fresh_stopped_never_falls_back() {
    // No event, a stale done (another event after it), and V3.2.4.
    for (fw, events) in [(403, &[][..]), (403, &[0, 1][..]), (324, &[0][..])] {
        let mut core = bookoo_core(fw, None);
        core.on_notification(Source::ScaleWeight, &grams(250.0), 300);
        for &e in events {
            core.on_notification(Source::ScaleCommand, &ultra_event(e), 400);
        }
        assert_eq!(
            writes(&core.tare_scale()),
            vec![bookoo::TARE.to_vec()],
            "fw {fw}, events {events:?}"
        );
        let mut outs = feed(&mut core, 250.0, 500, 1_000);
        preheat(&mut core);
        outs.extend(feed(&mut core, 250.0, 1_100, 8_000));
        assert!(
            sent_at(&outs, bookoo::TARE_AND_START).is_empty(),
            "fw {fw}, events {events:?}"
        );
    }
}

// ----- Scale timer ------------------------------------------------------

/// The timer frames in `out`, in order.
fn timer_writes(out: &CoreOutput) -> Vec<Vec<u8>> {
    let timer = [
        bookoo::TIMER_START.to_vec(),
        bookoo::TIMER_STOP.to_vec(),
        bookoo::TIMER_RESET.to_vec(),
    ];
    writes(out)
        .into_iter()
        .filter(|w| timer.contains(w))
        .collect()
}

fn timer_events(outs: &[CoreOutput]) -> Vec<ScaleTimerStage> {
    outs.iter()
        .flat_map(|o| &o.events)
        .filter_map(|e| match e {
            Event::ScaleTimerUnresponsive { stage } => Some(*stage),
            _ => None,
        })
        .collect()
}

/// Run a seen shot on `core` with auto-tare off: idle, preheat at 1 000 ms
/// (the reset) with readings whose timer is `reset_timer(t)` every 100 ms
/// from 1 100 ms, first flow at 2 500 ms (the start), then readings whose
/// timer is `run_timer(t)` from 2 600 ms to 5 900 ms. Returns the shot-start
/// output, the flow output and the readings' outputs (14 before the flow).
fn timer_shot(
    core: &mut CremaCore,
    reset_timer: impl Fn(u64) -> u32,
    run_timer: impl Fn(u64) -> u32,
) -> (CoreOutput, CoreOutput, Vec<CoreOutput>) {
    core.set_auto_tare(false);
    core.on_notification(Source::De1State, &[2, 0], 900);
    let start = core.on_notification(Source::De1State, &[4, 1], 1_000);
    let mut outs = Vec::new();
    for t in (1_100..2_500).step_by(100) {
        outs.push(core.on_notification(Source::ScaleWeight, &frame(0.0, reset_timer(t)), t));
    }
    let flow = core.on_notification(Source::De1State, &[4, 4], 2_500);
    for t in (2_600..6_000).step_by(100) {
        outs.push(core.on_notification(Source::ScaleWeight, &frame(1.0, run_timer(t)), t));
    }
    (start, flow, outs)
}

/// The index in [`timer_shot`]'s readings of the reading at `t` ms.
fn reading_at(t: u64) -> usize {
    let index = |from: u64| usize::try_from((t - from) / 100).expect("an index");
    if t < 2_500 {
        index(1_100)
    } else {
        14 + index(2_600)
    }
}

#[test]
fn bookoo_shot_start_sends_stop_then_reset() {
    for (fw, mode) in [(143, Some(1)), (143, Some(2)), (403, None)] {
        let mut core = bookoo_core(fw, mode);
        let (start, flow, _) = timer_shot(&mut core, |_| 0, |t| ms(t - 2_500));
        assert_eq!(
            timer_writes(&start),
            vec![bookoo::TIMER_STOP.to_vec(), bookoo::TIMER_RESET.to_vec()],
            "fw {fw}, mode {mode:?}"
        );
        assert_eq!(timer_writes(&flow), vec![bookoo::TIMER_START.to_vec()]);
    }
}

#[test]
fn a_timer_that_does_not_move_is_restarted_once_and_reported() {
    // A Mini in Timer mode, and an Ultra in any mode.
    for (fw, mode) in [(143, Some(1)), (403, None)] {
        let mut core = bookoo_core(fw, mode);
        let (_, _, outs) = timer_shot(&mut core, |_| 0, |_| 0);
        let resent: Vec<_> = outs.iter().flat_map(timer_writes).collect();
        assert_eq!(
            resent,
            vec![
                bookoo::TIMER_STOP.to_vec(),
                bookoo::TIMER_RESET.to_vec(),
                bookoo::TIMER_START.to_vec(),
            ],
            "fw {fw}: stop, reset, start once"
        );
        assert_eq!(timer_events(&outs), vec![ScaleTimerStage::AfterStart]);
        // On the first reading at least 1 s after the start, not before.
        let at = outs
            .iter()
            .position(|o| !timer_writes(o).is_empty())
            .expect("the resend");
        assert_eq!(at, reading_at(3_500));
    }
    // A timer stuck at its value when the start went out isn't running
    // either (and wasn't reset).
    let mut core = bookoo_core(403, None);
    let (_, _, outs) = timer_shot(&mut core, |_| 7_000, |_| 7_000);
    assert_eq!(
        timer_events(&outs),
        vec![ScaleTimerStage::AfterReset, ScaleTimerStage::AfterStart]
    );
}

#[test]
fn a_moving_timer_is_left_alone() {
    for (fw, mode) in [(143, Some(1)), (403, None)] {
        let mut core = bookoo_core(fw, mode);
        let (_, _, outs) = timer_shot(&mut core, |_| 0, |t| ms(t - 2_500));
        assert!(outs.iter().all(|o| timer_writes(o).is_empty()), "fw {fw}");
        assert!(timer_events(&outs).is_empty(), "fw {fw}");
    }
}

#[test]
fn a_nonzero_timer_after_reset_is_reported() {
    // The reset didn't take: the timer runs on from 12 s.
    let mut core = bookoo_core(143, Some(1));
    let (_, _, outs) = timer_shot(&mut core, |t| ms(12_000 + t), |t| ms(12_000 + t));
    assert_eq!(timer_events(&outs), vec![ScaleTimerStage::AfterReset]);
    // Reported, nothing sent: the only timer writes are the shot's own.
    assert!(outs.iter().all(|o| timer_writes(o).is_empty()));
    // On the first reading at least 1 s after the reset.
    let at = outs
        .iter()
        .position(|o| !timer_events(std::slice::from_ref(o)).is_empty())
        .expect("the report");
    assert_eq!(at, reading_at(2_000));
    // A timer at 0 after the reset is fine.
    let mut core = bookoo_core(143, Some(1));
    let (_, _, outs) = timer_shot(&mut core, |_| 0, |t| ms(t - 2_500));
    assert!(timer_events(&outs).is_empty());
}

#[test]
fn no_timer_check_on_a_mini_outside_timer_mode() {
    // Flow-Rate, Auto, and the mode unknown: the timer ignores commands.
    for mode in [Some(0), Some(2), None] {
        let mut core = bookoo_core(143, mode);
        let (_, _, outs) = timer_shot(&mut core, |_| 9_000, |_| 0);
        assert!(timer_events(&outs).is_empty(), "mode {mode:?}");
        assert!(
            outs.iter().all(|o| timer_writes(o).is_empty()),
            "mode {mode:?}"
        );
    }
}

#[test]
fn no_timer_check_after_an_unseen_start() {
    let mut core = bookoo_core(403, None);
    core.on_notification(Source::ScaleWeight, &grams(20.0), 300);
    // First seen mid-pour: no reset, no start, no check.
    let out = core.on_notification(Source::De1State, &[4, 5], 1_000);
    assert!(timer_writes(&out).is_empty());
    let outs: Vec<_> = (1_100..6_000)
        .step_by(100)
        .map(|t| core.on_notification(Source::ScaleWeight, &frame(25.0, 4_000), t))
        .collect();
    assert!(timer_events(&outs).is_empty());
    assert!(outs.iter().all(|o| timer_writes(o).is_empty()));
}

#[test]
fn no_timer_check_on_a_read_only_mirror() {
    let mut core = bookoo_core(403, None);
    core.set_read_only(true);
    let (_, _, outs) = timer_shot(&mut core, |_| 9_000, |_| 0);
    assert!(timer_events(&outs).is_empty());
}

// ── A lost scale link (X82) ─────────────────────────────────────────

/// The scale's link goes and comes back, as each shell tells the core:
/// Android disconnects and identifies the scale again, web keeps it.
const SHELLS: [bool; 2] = [true, false];

fn lose_link(core: &mut CremaCore, identified_again: bool) {
    if identified_again {
        core.disconnect_scale();
    } else {
        core.scale_link_lost();
    }
}

fn link_back(core: &mut CremaCore, identified_again: bool, t: u64) {
    if identified_again {
        core.connect_scale("BOOKOO_SC", &[]);
        core.on_notification(Source::ScaleCommand, &serial(143), t);
        core.on_notification(Source::ScaleCommand, &settings(2), t);
    } else {
        core.scale_link_ready();
    }
}

/// The shot-start tare went out on a link that dropped before it landed: the
/// next link gets no fallback, which would zero the coffee in the cup, and
/// the weight is not trusted.
#[test]
fn an_automatic_tare_lost_with_its_link_gets_no_fallback_on_the_next() {
    for again in SHELLS {
        let mut core = mini_auto();
        preheat(&mut core);
        let at = settle_until_tare(&mut core, 250.0, 1_100);
        core.on_notification(Source::ScaleWeight, &grams(250.0), at + 100);
        lose_link(&mut core, again);
        core.on_notification(Source::De1State, &[4, 4], at + 200);
        link_back(&mut core, again, at + 3_000);
        let outs = feed(&mut core, 262.0, at + 3_100, at + 8_000);
        for (t, out) in &outs {
            assert_eq!(count(out, bookoo::TARE_AND_START), 0, "{again}: at {t}");
            assert_eq!(count(out, bookoo::TARE), 0, "{again}: at {t}");
        }
        assert!(core.tare_gate.is_none(), "{again}: the wait ended");
        assert!(
            matches!(
                core.session.expect("a shot").baseline,
                de1_domain::session::Baseline::Refused { .. }
            ),
            "{again}: weight isn't trusted"
        );
    }
}

/// A tare that went nowhere, sent while the link was down, is no reason for a
/// fallback either; the next tare on the new link has its own.
#[test]
fn a_tare_sent_with_no_link_gets_no_fallback_once_it_is_back() {
    let mut core = mini_auto();
    preheat(&mut core);
    core.scale_link_lost();
    // First flow sends the shot-start tare the scale never settled for.
    let out = core.on_notification(Source::De1State, &[4, 4], 2_000);
    assert_eq!(count(&out, bookoo::TARE), 1);
    core.scale_link_ready();
    let outs = feed(&mut core, 262.0, 5_000, 9_000);
    assert!(sent_at(&outs, bookoo::TARE_AND_START).is_empty());

    let mut core = mini_auto();
    core.on_notification(Source::ScaleWeight, &grams(250.0), 300);
    core.scale_link_lost();
    // Its readings are back before it can be written to: this tare goes nowhere.
    core.on_notification(Source::ScaleWeight, &grams(250.0), 4_000);
    let _ = core.tare_scale();
    core.scale_link_ready();
    let outs = feed(&mut core, 250.0, 5_000, 9_000);
    assert!(sent_at(&outs, bookoo::TARE_AND_START).is_empty());
    let _ = core.tare_scale();
    let outs = feed(&mut core, 250.0, 9_000, 12_000);
    assert_eq!(sent_at(&outs, bookoo::TARE_AND_START).len(), 1);
}

/// A manual tare that dropped with its link gets no fallback on the next.
#[test]
fn a_manual_tare_lost_with_its_link_gets_no_fallback_on_the_next() {
    for again in SHELLS {
        let mut core = mini_auto();
        core.on_notification(Source::ScaleWeight, &grams(250.0), 300);
        assert_eq!(writes(&core.tare_scale()), vec![bookoo::TARE.to_vec()]);
        lose_link(&mut core, again);
        link_back(&mut core, again, 3_000);
        let outs = feed(&mut core, 250.0, 3_100, 8_000);
        assert!(sent_at(&outs, bookoo::TARE_AND_START).is_empty(), "{again}");
    }
}

/// The timer's start was never answered on its link, or went out with none:
/// the next link's reading, still at 0, restarts nothing.
#[test]
fn a_timer_start_lost_with_its_link_restarts_nothing_on_the_next() {
    for lost_before_start in [true, false] {
        let mut core = bookoo_core(403, None);
        core.set_auto_tare(false);
        core.on_notification(Source::De1State, &[2, 0], 900);
        core.on_notification(Source::De1State, &[4, 1], 1_000);
        if lost_before_start {
            core.scale_link_lost();
        }
        core.on_notification(Source::De1State, &[4, 4], 2_500);
        if !lost_before_start {
            core.scale_link_lost();
        }
        core.scale_link_ready();
        let outs: Vec<_> = feed(&mut core, 1.0, 5_000, 9_000)
            .into_iter()
            .map(|(_, o)| o)
            .collect();
        assert!(outs.iter().all(|o| timer_writes(o).is_empty()));
        assert!(timer_events(&outs).is_empty());
    }
}

/// An Ultra heard finishing its automatic brew before the drop may have left
/// it meanwhile: the next link's tare is the plain one, on either scale.
#[test]
fn a_finished_brew_heard_before_the_drop_is_forgotten() {
    let done = {
        let mut f = [0u8; 20];
        f[..2].copy_from_slice(&[0x03, 0x0D]);
        f[19] = 0x03 ^ 0x0D;
        f
    };
    for lost in [false, true] {
        let mut core = bookoo_core(403, None);
        core.on_notification(Source::ScaleCommand, &done, 500);
        core.connect_dose_scale("BOOKOO_SC_U", &[]);
        core.on_notification(Source::DoseScaleCommand, &serial(403), 500);
        core.on_notification(Source::DoseScaleCommand, &done, 500);
        if lost {
            core.scale_link_lost();
            core.scale_link_ready();
            core.dose_scale_link_lost();
        }
        let cup = count(&core.tare_scale(), bookoo::TARE_AND_START);
        let dose = core
            .tare_dose_scale()
            .commands
            .iter()
            .filter(|c| matches!(c, Command::WriteDoseScale { data } if data[..] == bookoo::TARE_AND_START))
            .count();
        let sent = usize::from(!lost);
        assert_eq!((cup, dose), (sent, sent), "lost {lost}");
    }
}
