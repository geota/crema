//! Bookoo tare fallback and scale-timer check (#654).
//!
//! A Mini in Auto gets `01` alone; `07` follows once, only when the `01` did
//! not zero the scale (Auto *done*) and only on V1.4.2 and later. An Ultra
//! gets `07` then `01` only on a fresh Done, and never a fallback. Every tare
//! path watches for the landing. The scale timer is stopped before its reset,
//! and checked after the shot's reset and start. A Bookoo is asked its mode at
//! the shot's start, and gets no timer commands in weight mode.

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

/// A `03 0e` settings reply with `mode` active (0 Flow-Rate, 1 Timer, 2 Auto on
/// a Mini; 0 weight, 1 timing, 2 ratio on an Ultra).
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

/// A tare that goes out says so in the diagnostics, and nothing else.
fn assert_only_the_trail(out: &CoreOutput) {
    assert!(
        matches!(out.events[..], [Event::ScaleTrail { .. }]),
        "{:?}",
        out.events
    );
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
            assert_only_the_trail(&out);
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
    assert_only_the_trail(&out);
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
    // A Mini in Timer mode, and an Ultra whose mode is unknown.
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

// ── A Bookoo's mode at a shot's start ───────────────────────────────

/// The modes as the `03 0e` reply numbers them: 0 and 1 on both models, 2 is
/// ratio on an Ultra and automatic on a Mini.
const WEIGHT: u8 = 0;
const TIMING: u8 = 1;
const RATIO: u8 = 2;
const AUTO: u8 = 2;
/// Single weight mode, on a Mini from V1.5.1.
const SINGLE_WEIGHT: u8 = 5;

/// A simulated Bookoo: its timer follows the commands except in weight
/// mode, and it answers `0F` with its mode `answers_after` ms later.
struct Sim {
    mode: u8,
    ignores_timer: bool,
    answers_after: Option<u64>,
    reply_at: Option<u64>,
    running_since: Option<u64>,
    timer: u64,
    /// The timer doesn't move, whatever it is sent.
    stuck: bool,
}

impl Sim {
    fn new(mode: u8, answers_after: Option<u64>) -> Self {
        Self {
            mode,
            ignores_timer: mode == WEIGHT,
            answers_after,
            reply_at: None,
            running_since: None,
            timer: 0,
            stuck: false,
        }
    }

    fn timer_at(&self, t: u64) -> u32 {
        ms(self.timer + self.running_since.map_or(0, |since| t - since))
    }

    fn take(&mut self, frame: &[u8], t: u64) {
        if frame == bookoo::QUERY_SETTINGS {
            self.reply_at = self.answers_after.map(|after| t + after);
        }
        if self.ignores_timer || self.stuck {
            return;
        }
        if frame == bookoo::TIMER_START {
            self.running_since.get_or_insert(t);
        } else if frame == bookoo::TIMER_STOP {
            self.timer = u64::from(self.timer_at(t));
            self.running_since = None;
        } else if frame == bookoo::TIMER_RESET && self.running_since.is_none() {
            self.timer = 0;
        }
    }
}

fn frame_name(frame: &[u8]) -> &'static str {
    match frame {
        f if f == bookoo::TARE => "tare",
        f if f == bookoo::TARE_AND_START => "tare+start",
        f if f == bookoo::TIMER_START => "start",
        f if f == bookoo::TIMER_STOP => "stop",
        f if f == bookoo::TIMER_RESET => "reset",
        f if f == bookoo::QUERY_SETTINGS => "query",
        _ => "other",
    }
}

type Sent = Vec<(u64, &'static str)>;

/// Preheat, first flow and the end of [`whole_shot`]'s shot.
const PREHEAT: u64 = 1_000;
const FLOW: u64 = 5_000;
const END: u64 = 12_000;

/// A whole shot on `core` with auto-tare on and a 200 g cup, against `sim`,
/// in 20 ms steps with a reading every 100 ms: every frame the scale was sent
/// and when, and the timer events. `at` runs before each step.
fn whole_shot_with(
    core: &mut CremaCore,
    sim: &mut Sim,
    mut at: impl FnMut(&mut CremaCore, &mut Sim, u64),
) -> (Sent, Vec<ScaleTimerStage>) {
    // The connect queries ride on the first reading.
    core.on_notification(Source::ScaleWeight, &grams(200.0), 700);
    core.on_notification(Source::De1State, &[2, 0], 900);
    let mut sent = Sent::new();
    let mut all = Vec::new();
    let mut zero = 0.0;
    for t in (PREHEAT..END + 3_000).step_by(20) {
        at(core, sim, t);
        let mut outs = Vec::new();
        for (when, state) in [(PREHEAT, [4, 1]), (FLOW, [4, 4]), (END, [2, 0])] {
            if t == when {
                outs.push(core.on_notification(Source::De1State, &state, t));
            }
        }
        if sim.reply_at.is_some_and(|reply| reply <= t) {
            sim.reply_at = None;
            outs.push(core.on_notification(Source::ScaleCommand, &settings(sim.mode), t));
        }
        if t % 100 == 0 {
            let reading = frame(200.0 - zero, sim.timer_at(t));
            outs.push(core.on_notification(Source::ScaleWeight, &reading, t));
        }
        for out in outs {
            for data in writes(&out) {
                sim.take(&data, t);
                if data == bookoo::TARE {
                    zero = 200.0;
                }
                sent.push((t, frame_name(&data)));
            }
            all.push(out);
        }
    }
    (sent, timer_events(&all))
}

fn whole_shot(core: &mut CremaCore, sim: &mut Sim) -> (Sent, Vec<ScaleTimerStage>) {
    whole_shot_with(core, sim, |_, _, _| {})
}

/// `sent` without the query: what the scale was told to do.
fn commands(sent: &Sent) -> Sent {
    sent.iter()
        .copied()
        .filter(|(_, f)| *f != "query")
        .collect()
}

fn queries(sent: &Sent) -> Vec<u64> {
    let asked = sent.iter().filter(|(_, f)| *f == "query");
    asked.map(|(t, _)| *t).collect()
}

/// When the shot-start tare goes out in [`whole_shot`].
const TARED: u64 = 1_300;

/// The frames a shot sent before Crema asked the mode, on a timer that runs.
fn plain_shot() -> Sent {
    vec![
        (PREHEAT, "stop"),
        (PREHEAT, "reset"),
        (TARED, "tare"),
        (FLOW, "start"),
        (END, "stop"),
    ]
}

/// The same on a timer that stays at 0: the retry a second after the start.
fn retried_shot() -> Sent {
    let mut sent = plain_shot();
    let retry = ["stop", "reset", "start"].map(|f| (FLOW + 1_000, f));
    sent.splice(4..4, retry);
    sent
}

/// Weight mode: the tare alone, asked once, whether the mode was known before
/// the shot or only from the answer.
#[test]
fn an_ultra_in_weight_mode_gets_no_timer_commands() {
    for fw in [310, 403] {
        let mut core = bookoo_core(fw, Some(WEIGHT));
        let (sent, events) = whole_shot(&mut core, &mut Sim::new(WEIGHT, Some(60)));
        assert_eq!(sent, vec![(PREHEAT, "query"), (TARED, "tare")], "fw {fw}");
        assert!(events.is_empty(), "fw {fw}");

        // Last known in timing mode, or not known: the reset goes out with
        // the question, and nothing after the answer.
        for last in [Some(TIMING), None] {
            let mut core = bookoo_core(fw, last);
            let (sent, events) = whole_shot(&mut core, &mut Sim::new(WEIGHT, Some(60)));
            assert_eq!(
                sent,
                vec![
                    (PREHEAT, "stop"),
                    (PREHEAT, "reset"),
                    (PREHEAT, "query"),
                    (TARED, "tare"),
                ],
                "fw {fw}, last {last:?}"
            );
            assert!(events.is_empty(), "fw {fw}, last {last:?}");
        }
    }
}

/// Timing and ratio mode: every frame as before, and the retry.
#[test]
fn an_ultra_in_timing_or_ratio_mode_gets_the_same_commands() {
    for fw in [310, 403] {
        for mode in [TIMING, RATIO] {
            for stuck in [false, true] {
                let case = format!("fw {fw}, mode {mode}, stuck {stuck}");
                let mut core = bookoo_core(fw, Some(mode));
                let mut sim = Sim::new(mode, Some(60));
                sim.stuck = stuck;
                let (sent, events) = whole_shot(&mut core, &mut sim);
                assert_eq!(queries(&sent), vec![PREHEAT], "{case}");
                let expected = if stuck { retried_shot() } else { plain_shot() };
                assert_eq!(commands(&sent), expected, "{case}");
                let reported = if stuck {
                    vec![ScaleTimerStage::AfterStart]
                } else {
                    vec![]
                };
                assert_eq!(events, reported, "{case}");
            }
        }
    }
}

/// Last known in weight mode, then switched on the scale, which says nothing:
/// the held reset goes out with the answer, the rest as before.
#[test]
fn a_reset_held_on_an_old_weight_mode_goes_out_with_the_answer() {
    for mode in [TIMING, RATIO] {
        let mut core = bookoo_core(310, Some(WEIGHT));
        let (sent, events) = whole_shot(&mut core, &mut Sim::new(mode, Some(60)));
        let mut expected = plain_shot();
        expected[0].0 = PREHEAT + 60;
        expected[1].0 = PREHEAT + 60;
        assert_eq!(commands(&sent), expected, "mode {mode}");
        assert!(events.is_empty(), "mode {mode}");
    }
}

/// No answer, one that isn't understood, or a corrupt one: as before.
#[test]
fn an_ultra_whose_mode_stays_unknown_gets_the_same_commands() {
    for last in [None, Some(TIMING)] {
        // No answer, on a scale that takes timer commands and one that
        // ignores them (and so gets the retry).
        let mut core = bookoo_core(310, last);
        let (sent, _) = whole_shot(&mut core, &mut Sim::new(TIMING, None));
        assert_eq!(commands(&sent), plain_shot(), "last {last:?}");
        let mut core = bookoo_core(310, last);
        let (sent, events) = whole_shot(&mut core, &mut Sim::new(WEIGHT, None));
        assert_eq!(commands(&sent), retried_shot(), "last {last:?}");
        assert_eq!(events, vec![ScaleTimerStage::AfterStart]);
        // An index with no known meaning (3 is automatic ready in `0C`).
        let mut core = bookoo_core(310, last);
        let (sent, _) = whole_shot(&mut core, &mut Sim::new(3, Some(60)));
        assert_eq!(commands(&sent), plain_shot(), "last {last:?}");
        // A corrupt weight-mode reply.
        let mut core = bookoo_core(310, last);
        let (sent, _) = whole_shot_with(&mut core, &mut Sim::new(TIMING, None), |core, _, t| {
            if t == PREHEAT + 60 {
                let mut bad = settings(WEIGHT);
                bad[19] ^= 0xFF;
                core.on_notification(Source::ScaleCommand, &bad, t);
            }
        });
        assert_eq!(commands(&sent), plain_shot(), "last {last:?}");
    }
    // Last known in weight mode and no answer: the same frames in the same
    // order, the held reset at first flow.
    let mut core = bookoo_core(310, Some(WEIGHT));
    let (sent, _) = whole_shot(&mut core, &mut Sim::new(TIMING, None));
    assert_eq!(
        commands(&sent),
        vec![
            (TARED, "tare"),
            (FLOW, "stop"),
            (FLOW, "reset"),
            (FLOW, "start"),
            (END, "stop"),
        ]
    );
}

/// A shot that ends before first flow with no answer still sends the held
/// reset and the stop; with weight mode answered, nothing.
#[test]
fn a_shot_with_no_flow_ends_as_the_answer_says() {
    for (answers, expected) in [(false, &["stop", "reset", "stop"][..]), (true, &[][..])] {
        let mut core = bookoo_core(310, Some(WEIGHT));
        core.set_auto_tare(false);
        core.on_notification(Source::ScaleWeight, &grams(0.0), 700);
        core.on_notification(Source::De1State, &[2, 0], 900);
        let mut outs = vec![core.on_notification(Source::De1State, &[4, 1], 1_000)];
        if answers {
            outs.push(core.on_notification(Source::ScaleCommand, &settings(WEIGHT), 1_060));
        }
        outs.push(core.on_notification(Source::De1State, &[2, 0], 3_000));
        let sent: Vec<_> = outs
            .iter()
            .flat_map(timer_writes)
            .map(|f| frame_name(&f))
            .collect();
        assert_eq!(sent, expected, "answers {answers}");
    }
}

/// The answer comes after the start went out: no retry and no report, and the
/// start gets its stop.
#[test]
fn a_weight_mode_answer_after_the_start_ends_the_retry_and_keeps_the_stop() {
    let late = FLOW - PREHEAT + 500;
    let mut core = bookoo_core(310, None);
    let (sent, events) = whole_shot(&mut core, &mut Sim::new(WEIGHT, Some(late)));
    assert_eq!(commands(&sent), plain_shot());
    assert!(events.is_empty());
    // In timing mode it changes nothing.
    let mut core = bookoo_core(310, None);
    let (sent, events) = whole_shot(&mut core, &mut Sim::new(TIMING, Some(late)));
    assert_eq!(commands(&sent), plain_shot());
    assert!(events.is_empty());
    // Late, but before first flow: the start isn't sent.
    let mut core = bookoo_core(310, Some(WEIGHT));
    let (sent, _) = whole_shot(&mut core, &mut Sim::new(WEIGHT, Some(3_000)));
    assert_eq!(commands(&sent), vec![(TARED, "tare")]);
}

/// The user switches the Ultra to weight mode during the shot and a settings
/// change reads it: the start went out, so the stop does too.
#[test]
fn a_mode_switched_during_the_shot_keeps_the_stop() {
    let mut core = bookoo_core(310, Some(TIMING));
    let mut sim = Sim::new(TIMING, Some(60));
    let (sent, events) = whole_shot_with(&mut core, &mut sim, |core, sim, t| {
        if t == FLOW + 3_000 {
            sim.mode = WEIGHT;
            sim.ignores_timer = true;
            core.on_notification(Source::ScaleCommand, &settings(WEIGHT), t);
        }
    });
    assert_eq!(commands(&sent), plain_shot());
    assert!(events.is_empty());
}

/// The link drops between the question and the answer. The mode is unknown on
/// the next link, whose frames are the ones it always got: the start and the
/// stop, and no reset meant for the link that went.
#[test]
fn a_link_lost_before_the_answer_leaves_the_mode_unknown() {
    for again in SHELLS {
        for last in [WEIGHT, TIMING] {
            let mut core = bookoo_core(310, Some(last));
            core.set_auto_tare(false);
            core.on_notification(Source::ScaleWeight, &grams(0.0), 700);
            core.on_notification(Source::De1State, &[2, 0], 900);
            core.on_notification(Source::De1State, &[4, 1], 1_000);
            lose_link(&mut core, again);
            if again {
                core.connect_scale("BOOKOO_SC_U", &[]);
                core.on_notification(Source::ScaleCommand, &serial(310), 2_000);
            } else {
                core.scale_link_ready();
            }
            let flow = core.on_notification(Source::De1State, &[4, 4], 2_500);
            let end = core.on_notification(Source::De1State, &[2, 0], 9_000);
            let case = format!("again {again}, last {last}");
            assert_eq!(timer_writes(&flow), [bookoo::TIMER_START], "{case}");
            assert_eq!(timer_writes(&end), [bookoo::TIMER_STOP], "{case}");
        }
    }
}

/// The next link's own settings reply says weight mode before first flow: no
/// start and no stop there.
#[test]
fn a_mode_read_on_the_next_link_counts_at_first_flow() {
    let mut core = bookoo_core(310, Some(TIMING));
    core.on_notification(Source::De1State, &[2, 0], 900);
    core.on_notification(Source::De1State, &[4, 1], 1_000);
    core.scale_link_lost();
    core.scale_link_ready();
    core.on_notification(Source::ScaleCommand, &settings(WEIGHT), 2_000);
    let flow = core.on_notification(Source::De1State, &[4, 4], 2_500);
    let end = core.on_notification(Source::De1State, &[2, 0], 9_000);
    assert!(timer_writes(&flow).is_empty());
    assert!(timer_writes(&end).is_empty());
}

/// The DE1 drops mid-pour: its stop follows the same rule.
#[test]
fn a_dropped_de1_stops_no_timer_in_weight_mode() {
    for (mode, stops) in [(WEIGHT, 0), (TIMING, 1)] {
        let mut core = bookoo_core(310, Some(mode));
        core.on_notification(Source::De1State, &[2, 0], 900);
        core.on_notification(Source::De1State, &[4, 1], 1_000);
        core.on_notification(Source::ScaleCommand, &settings(mode), 1_060);
        core.on_notification(Source::De1State, &[4, 4], 2_500);
        assert_eq!(timer_writes(&core.de1_link_lost()).len(), stops);
    }
}

/// Minis from before and after `05` ended an automatic run (V1.0.2) and `07`
/// tared a done one (V1.4.2).
const MINIS: [u16; 3] = [101, 141, 143];

/// A Mini in weight mode: the tare alone, whatever mode was read before.
#[test]
fn a_mini_in_weight_mode_gets_no_timer_commands() {
    for fw in MINIS {
        let mut core = bookoo_core(fw, Some(WEIGHT));
        let (sent, events) = whole_shot(&mut core, &mut Sim::new(WEIGHT, Some(60)));
        assert_eq!(sent, vec![(PREHEAT, "query"), (TARED, "tare")], "fw {fw}");
        assert!(events.is_empty(), "fw {fw}");
        for last in [Some(TIMING), Some(AUTO), None] {
            let mut core = bookoo_core(fw, last);
            let (sent, events) = whole_shot(&mut core, &mut Sim::new(WEIGHT, Some(60)));
            assert_eq!(
                sent,
                vec![
                    (PREHEAT, "stop"),
                    (PREHEAT, "reset"),
                    (PREHEAT, "query"),
                    (TARED, "tare"),
                ],
                "fw {fw}, last {last:?}"
            );
            assert!(events.is_empty(), "fw {fw}, last {last:?}");
        }
    }
}

/// A Mini in timing or automatic mode, or whose mode stays unknown: every
/// frame as before. Only a mode read as timing before the shot gets the retry
/// on a timer that doesn't move, whatever the answer.
#[test]
fn a_mini_in_any_other_mode_gets_the_same_commands() {
    for fw in MINIS {
        for last in [Some(TIMING), Some(AUTO), None] {
            // Timing, automatic, an index with no known meaning, no answer.
            for (mode, answers) in [
                (TIMING, Some(60)),
                (AUTO, Some(60)),
                (3, Some(60)),
                (TIMING, None),
                (AUTO, None),
            ] {
                for stuck in [false, true] {
                    let case = format!("fw {fw}, {last:?}, {mode}, {answers:?}, {stuck}");
                    let mut core = bookoo_core(fw, last);
                    let mut sim = Sim::new(mode, answers);
                    sim.stuck = stuck;
                    let (sent, events) = whole_shot(&mut core, &mut sim);
                    assert_eq!(queries(&sent), vec![PREHEAT], "{case}");
                    let retried = stuck && last == Some(TIMING);
                    let expected = if retried {
                        retried_shot()
                    } else {
                        plain_shot()
                    };
                    assert_eq!(commands(&sent), expected, "{case}");
                    assert_eq!(events.len(), usize::from(retried), "{case}");
                }
            }
        }
    }
}

/// Single weight mode (V1.5.1) changes no timer or tare command: the frames
/// are the ones a Mini in an unknown mode always got, stuck timer or not.
#[test]
fn a_mini_in_single_weight_mode_gets_the_same_commands() {
    for last in [Some(SINGLE_WEIGHT), None] {
        for stuck in [false, true] {
            let case = format!("last {last:?}, stuck {stuck}");
            let mut core = bookoo_core(151, last);
            let mut sim = Sim::new(SINGLE_WEIGHT, Some(60));
            sim.stuck = stuck;
            let (sent, events) = whole_shot(&mut core, &mut sim);
            assert_eq!(queries(&sent), vec![PREHEAT], "{case}");
            assert_eq!(commands(&sent), plain_shot(), "{case}");
            assert!(events.is_empty(), "{case}");
        }
    }
    // A tare that doesn't land gets no fallback, as in every mode but Auto.
    let mut core = bookoo_core(151, Some(SINGLE_WEIGHT));
    core.on_notification(Source::ScaleWeight, &grams(250.0), 300);
    assert_eq!(writes(&core.tare_scale()), vec![bookoo::TARE.to_vec()]);
    let outs = feed(&mut core, 250.0, 400, 4_000);
    assert!(sent_at(&outs, bookoo::TARE_AND_START).is_empty());
    assert!(sent_at(&outs, bookoo::TARE).is_empty());
}

/// A Mini last read in weight mode, then switched: the held stop and reset go
/// out with the answer, or at first flow without one, the rest as before. No
/// retry, as before: that goes by the mode read before the shot.
#[test]
fn a_mini_switched_from_weight_mode_gets_the_same_commands() {
    for mode in [TIMING, AUTO] {
        for stuck in [false, true] {
            for (answers, held_until) in [(Some(60), PREHEAT + 60), (None, FLOW)] {
                let mut core = bookoo_core(143, Some(WEIGHT));
                let mut sim = Sim::new(mode, answers);
                sim.stuck = stuck;
                let (sent, events) = whole_shot(&mut core, &mut sim);
                let mut expected = plain_shot();
                expected[0].0 = held_until;
                expected[1].0 = held_until;
                expected.sort_by_key(|(t, _)| *t);
                assert_eq!(commands(&sent), expected, "{mode}, {answers:?}, {stuck}");
                assert!(events.is_empty(), "{mode}, {answers:?}, {stuck}");
            }
        }
    }
}

/// A Mini's answer after the start: weight mode ends the retry and the start
/// keeps its stop; any other changes nothing.
#[test]
fn a_minis_late_answer_ends_the_retry_only_in_weight_mode() {
    let late = Some(FLOW - PREHEAT + 500);
    for mode in [WEIGHT, TIMING, AUTO] {
        let mut core = bookoo_core(143, Some(TIMING));
        let mut sim = Sim::new(mode, late);
        sim.stuck = true;
        let (sent, events) = whole_shot(&mut core, &mut sim);
        let retried = mode != WEIGHT;
        let expected = if retried {
            retried_shot()
        } else {
            plain_shot()
        };
        assert_eq!(commands(&sent), expected, "mode {mode}");
        assert_eq!(events.len(), usize::from(retried), "mode {mode}");
    }
}

/// The link drops between a Mini's question and its answer: the next link
/// gets the start and the stop it always got.
#[test]
fn a_minis_link_lost_before_the_answer_leaves_the_mode_unknown() {
    for again in SHELLS {
        for last in [WEIGHT, TIMING, AUTO] {
            let mut core = bookoo_core(143, Some(last));
            core.on_notification(Source::De1State, &[2, 0], 900);
            core.on_notification(Source::De1State, &[4, 1], 1_000);
            lose_link(&mut core, again);
            link_back(&mut core, again, 2_000);
            let flow = core.on_notification(Source::De1State, &[4, 4], 2_500);
            let end = core.on_notification(Source::De1State, &[2, 0], 9_000);
            let case = format!("again {again}, last {last}");
            assert_eq!(timer_writes(&flow), [bookoo::TIMER_START], "{case}");
            assert_eq!(timer_writes(&end), [bookoo::TIMER_STOP], "{case}");
        }
    }
}

/// A shot-start tare that doesn't land on a Mini gets its fallback by the mode
/// read before the shot, as before, whatever the shot's answer says.
#[test]
fn a_minis_answer_changes_no_tare_fallback() {
    for last in [WEIGHT, TIMING, AUTO] {
        for answer in [WEIGHT, TIMING, AUTO] {
            let mut core = bookoo_core(143, Some(last));
            core.on_notification(Source::ScaleWeight, &grams(250.0), 700);
            preheat(&mut core);
            core.on_notification(Source::ScaleCommand, &settings(answer), 1_060);
            let at = settle_until_tare(&mut core, 250.0, 1_100);
            let outs = feed(&mut core, 250.0, at + 100, at + 3_100);
            let expected = if last == AUTO {
                vec![at + 1_500]
            } else {
                vec![]
            };
            let fallback = sent_at(&outs, bookoo::TARE_AND_START);
            assert_eq!(fallback, expected, "last {last}, answer {answer}");
        }
    }
}

/// A question lost in one shot takes no reply after it: a mode the user sets
/// then decides the tare fallback, as before.
#[test]
fn a_question_with_no_answer_ends_with_the_shot() {
    let mut core = bookoo_core(143, Some(TIMING));
    whole_shot(&mut core, &mut Sim::new(TIMING, None));
    core.on_notification(Source::ScaleCommand, &settings(AUTO), 20_000);
    core.on_notification(Source::ScaleWeight, &grams(250.0), 20_100);
    let _ = core.tare_scale();
    let outs = feed(&mut core, 250.0, 20_200, 23_000);
    assert_eq!(sent_at(&outs, bookoo::TARE_AND_START).len(), 1);
}

/// A Bookoo whose firmware is unknown and another make are never asked, and
/// get what they always got, index 0 and all.
#[test]
fn only_a_known_bookoo_is_asked_its_mode() {
    let mut core = CremaCore::new();
    core.connect_scale("BOOKOO_SC", &[]);
    core.on_notification(Source::ScaleCommand, &settings(0), 200);
    let (sent, _) = whole_shot(&mut core, &mut Sim::new(1, Some(60)));
    assert_eq!(sent, plain_shot(), "firmware unknown");
    let mut core = CremaCore::new();
    core.connect_scale("FELICITA", &[]);
    let start = {
        core.on_notification(Source::De1State, &[2, 0], 900);
        core.on_notification(Source::De1State, &[4, 1], 1_000)
    };
    assert_eq!(writes(&start).len(), 1, "a Felicita's reset alone");
}

/// The user's own timer buttons send what they always did, in weight mode too.
#[test]
fn the_timer_buttons_still_send_in_weight_mode() {
    for fw in [310, 143] {
        let mut core = bookoo_core(fw, Some(WEIGHT));
        let start = bookoo::TIMER_START.to_vec();
        let stop = bookoo::TIMER_STOP.to_vec();
        let reset = bookoo::TIMER_RESET.to_vec();
        assert_eq!(writes(&core.start_timer()), vec![start]);
        assert_eq!(writes(&core.stop_timer()), vec![stop.clone()]);
        assert_eq!(writes(&core.reset_timer()), vec![stop, reset]);
    }
}

/// The answer changes no tare: an Ultra V4 heard finishing its automatic brew
/// tares with `07` then `01` at the shot's start whatever mode it answers.
#[test]
fn the_answer_changes_no_shot_start_tare() {
    for answer in [WEIGHT, TIMING, RATIO] {
        let mut core = bookoo_core(403, Some(TIMING));
        core.on_notification(Source::ScaleCommand, &ultra_event(0), 400);
        let (sent, _) = whole_shot(&mut core, &mut Sim::new(answer, Some(60)));
        let tares: Sent = commands(&sent)
            .into_iter()
            .filter(|(_, f)| f.starts_with("tare"))
            .collect();
        assert_eq!(
            tares,
            vec![(TARED, "tare+start"), (TARED, "tare")],
            "answer {answer}"
        );
    }
}

/// A shot first seen mid-pour sends the timer nothing, so it asks nothing.
#[test]
fn an_unseen_shot_asks_no_mode() {
    let mut core = bookoo_core(310, None);
    core.on_notification(Source::ScaleWeight, &grams(20.0), 300);
    let out = core.on_notification(Source::De1State, &[4, 5], 1_000);
    assert_eq!(count(&out, bookoo::QUERY_SETTINGS), 0);
}
