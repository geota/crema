//! This cup through the core (#659, settings-layering §2.4): every end and
//! stay row, checked on the next shot's stop target as well as the cup.
//!
//! The mutation check named in #659 maps onto these: ending on any
//! `ShotCompleted` fails `aborted_shot_keeps_one_offs`; skipping the end on a
//! profile change fails `profile_pick_ends_one_offs_with_undo`; treating a
//! maintenance profile as a profile change fails
//! `cleaning_profile_sets_cup_aside`; ending on DE1 sleep fails
//! `de1_sleep_keeps_one_offs`.

use std::time::Duration;

use de1_domain::{
    BeverageType, BrewDefaults, ButtonAction, ButtonContext, ButtonMapEntry, ConnectSweepSettings,
    CremaProfile, CupChanges, CupEndReason, CupField, ScaleRole, ShotDisposition, YieldMode,
};
use de1_protocol::{MachineState, requested_state};

use crate::scale_buttons::{ButtonOutcome, ButtonRefusal};
use crate::scale_estimate_tests::honoured_stop_into_settle;
use crate::scale_trust_tests::bookoo;
use crate::{Command, CoreOutput, CremaCore, Event, Source, WriteTarget};

fn grams(id: &str, yield_g: f32) -> CremaProfile {
    CremaProfile {
        id: id.to_owned(),
        yield_out: yield_g,
        ..de1_domain::blank_profile(&BrewDefaults::default())
    }
}

fn ratio(id: &str, dose: f32, x: f32) -> CremaProfile {
    CremaProfile {
        id: id.to_owned(),
        dose,
        yield_mode: YieldMode::Ratio,
        target_ratio: x,
        ..de1_domain::blank_profile(&BrewDefaults::default())
    }
    .with_ratio_yield()
}

fn cleaning() -> CremaProfile {
    CremaProfile {
        beverage_type: BeverageType::Cleaning,
        ..grams("clean", 0.0)
    }
}

fn ms(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

/// The wall clock (Unix ms) a shell passes with a cup change, `ms` after a
/// fixed day.
fn wall(ms: u64) -> u64 {
    1_796_000_000_000 + ms
}

fn pick(core: &mut CremaCore, p: &CremaProfile, at: u64) -> CoreOutput {
    core.set_desired_profile(Some(p), &CupChanges::default(), ms(at))
}

/// A core on profile "a" (36 g) with this cup's yield at 40 g and brew
/// temperature at 94 °C.
fn dialled() -> CremaCore {
    let mut core = CremaCore::new_app_start(1);
    pick(&mut core, &grams("a", 36.0), 0);
    core.set_cup_value(CupField::Yield, Some(40.0), ms(1), wall(1));
    core.set_cup_value(CupField::BrewTemp, Some(94.0), ms(2), wall(2));
    assert_eq!(core.effective_target_weight(), Some(40.0));
    core
}

/// A scale-less shot: Espresso at `start`, Idle at `end`. 11 s records; 4 s
/// dry is discarded as aborted. Returns the end's output.
fn shot(core: &mut CremaCore, start: u64, end: u64) -> CoreOutput {
    core.on_notification(Source::De1State, &[4, 5], start);
    core.on_notification(Source::De1State, &[2, 0], end)
}

fn disposition(out: &CoreOutput) -> Option<ShotDisposition> {
    out.events.iter().find_map(|e| match e {
        Event::ShotCompleted { disposition, .. } => Some(*disposition),
        _ => None,
    })
}

fn ended(out: &CoreOutput) -> Option<(CupEndReason, CupChanges)> {
    out.events.iter().find_map(|e| match e {
        Event::CupEnded { reason, ended, .. } => Some((*reason, *ended)),
        _ => None,
    })
}

fn changed(out: &CoreOutput) -> bool {
    out.events.iter().any(|e| matches!(e, Event::CupChanged))
}

#[test]
fn kept_shot_ends_one_offs() {
    let mut core = dialled();
    core.set_cup_dose_reading(18.6, ms(3), wall(3));
    let out = shot(&mut core, 1_000, 12_000);
    assert_eq!(disposition(&out), Some(ShotDisposition::Record));
    let (reason, cleared) = ended(&out).expect("the kept shot ends the cup");
    assert_eq!(reason, CupEndReason::Done);
    assert_eq!(cleared.yield_g, Some(40.0));
    assert_eq!(cleared.brew_temp, Some(94.0));
    assert!(changed(&out));
    assert!(core.cup().changes.is_empty());
    // The reading is spent, and the next shot stops at the profile's 36 g.
    assert!(core.cup().dose_reading.unwrap().spent);
    assert_eq!(core.effective_target_weight(), Some(36.0));
    // Undo brings the cup back until the next shot starts.
    core.undo_cup_end(ms(12_100));
    assert_eq!(core.effective_target_weight(), Some(40.0));
}

#[test]
fn aborted_shot_keeps_one_offs() {
    let mut core = dialled();
    core.set_cup_dose_reading(18.6, ms(3), wall(3));
    let out = shot(&mut core, 1_000, 5_000);
    assert_eq!(disposition(&out), Some(ShotDisposition::DiscardAborted));
    assert_eq!(ended(&out), None);
    assert_eq!(core.cup().changes.yield_g, Some(40.0));
    assert!(!core.cup().dose_reading.unwrap().spent);
    assert_eq!(core.effective_target_weight(), Some(40.0));
}

#[test]
fn save_ends_one_offs() {
    let mut core = dialled();
    // The Save wrote 40 g into the profile; the core applies both in one step.
    let out = core.cup_saved(Some(&grams("a", 40.0)), ms(10));
    assert_eq!(ended(&out).map(|e| e.0), Some(CupEndReason::Saved));
    assert!(core.cup().changes.is_empty());
    assert_eq!(core.effective_target_weight(), Some(40.0));
}

/// MF5: a shell that re-sends the saved profile before `cup_saved` still gets
/// the `CupEnded`, and no target moves in either order.
#[test]
fn save_after_the_profile_was_re_sent_still_reports_the_saved_set() {
    let mut core = dialled();
    let out = pick(&mut core, &grams("a", 40.0), 10);
    assert_eq!(ended(&out), None);
    assert_eq!(core.effective_target_weight(), Some(40.0));
    let out = core.cup_saved(Some(&grams("a", 40.0)), ms(11));
    let (reason, saved) = ended(&out).expect("the Save reports what it saved");
    assert_eq!(reason, CupEndReason::Saved);
    assert_eq!(saved.yield_g, Some(40.0));
    assert_eq!(core.effective_target_weight(), Some(40.0));
}

/// MF5: a Save mid-shot never drops the running target to the old profile's.
#[test]
fn save_mid_shot_keeps_the_running_target() {
    let mut core = dialled();
    core.on_notification(Source::De1State, &[4, 5], 1_000);
    assert_eq!(core.effective_target_weight(), Some(40.0));
    let out = core.cup_saved(Some(&grams("a", 40.0)), ms(1_500));
    assert_eq!(ended(&out).map(|e| e.0), Some(CupEndReason::Saved));
    assert_eq!(core.effective_target_weight(), Some(40.0));
}

#[test]
fn reset_ends_one_offs() {
    let mut core = dialled();
    let out = core.reset_cup(ms(10));
    assert_eq!(ended(&out).map(|e| e.0), Some(CupEndReason::Reset));
    assert_eq!(core.effective_target_weight(), Some(36.0));
    // ↺ on the last value is a Reset too.
    core.undo_cup_end(ms(11));
    core.set_cup_value(CupField::BrewTemp, None, ms(12), wall(12));
    let out = core.set_cup_value(CupField::Yield, None, ms(13), wall(13));
    let (reason, cleared) = ended(&out).expect("↺ on the last value ends the cup");
    assert_eq!(reason, CupEndReason::Reset);
    assert_eq!(cleared.yield_g, Some(40.0));
}

#[test]
fn profile_pick_ends_one_offs_with_undo() {
    let mut core = dialled();
    core.set_cup_dose_reading(18.6, ms(3), wall(3));
    let out = pick(&mut core, &grams("b", 30.0), 10);
    let (reason, cleared) = ended(&out).expect("a profile change ends the cup");
    assert_eq!(reason, CupEndReason::ProfileChanged);
    assert_eq!(cleared.yield_g, Some(40.0));
    assert_eq!(core.effective_target_weight(), Some(30.0));
    // The weighed dose stays.
    assert_eq!(core.cup().dose_reading.map(|r| r.g), Some(18.6));
    // Back on "a": its own 36 g, until Undo restores the 40 g.
    pick(&mut core, &grams("a", 36.0), 11);
    assert_eq!(core.effective_target_weight(), Some(36.0));
    core.undo_cup_end(ms(12));
    assert_eq!(core.effective_target_weight(), Some(40.0));
}

#[test]
fn bag_pick_keeping_profile_keeps_one_offs() {
    let mut core = dialled();
    // A bag pick that keeps the profile: the shell re-sends the same one.
    let out = pick(&mut core, &grams("a", 36.0), 10);
    assert_eq!(ended(&out), None);
    assert_eq!(core.effective_target_weight(), Some(40.0));
}

#[test]
fn de1_sleep_keeps_one_offs() {
    let mut core = dialled();
    core.on_notification(Source::De1State, &[2, 0], 5);
    let out = core.on_notification(Source::De1State, &[0, 0], 10);
    assert_eq!(ended(&out), None);
    core.on_notification(Source::De1State, &[2, 0], 60_000);
    assert_eq!(core.cup().changes.yield_g, Some(40.0));
    assert_eq!(core.effective_target_weight(), Some(40.0));
}

#[test]
fn reload_keeps_one_offs() {
    let core = dialled();
    let saved = core.cup_json();
    let mut fresh = CremaCore::new_app_start(1);
    fresh.load_cup_json(Some(&saved), ms(0));
    pick(&mut fresh, &grams("a", 36.0), 1);
    assert_eq!(fresh.cup().changes.yield_g, Some(40.0));
    assert_eq!(fresh.effective_target_weight(), Some(40.0));
    // A corrupt blob starts an empty cup.
    let mut corrupt = CremaCore::new_app_start(1);
    corrupt.load_cup_json(Some("{"), ms(0));
    assert!(corrupt.cup().changes.is_empty());
}

#[test]
fn cleaning_profile_sets_cup_aside() {
    let mut core = dialled();
    let out = pick(&mut core, &cleaning(), 10);
    assert_eq!(ended(&out), None);
    // The cleaning run applies none of the changes and clears none.
    let desired = core.profile_sync.desired_profile().map(|(_, qc)| *qc);
    assert_eq!(desired, Some(CupChanges::default()));
    let out = shot(&mut core, 1_000, 12_000);
    assert_eq!(ended(&out), None);
    assert_eq!(core.cup().changes.yield_g, Some(40.0));
    // Back on the drink profile, the cup is there.
    let out = pick(&mut core, &grams("a", 36.0), 13_000);
    assert_eq!(ended(&out), None);
    assert_eq!(core.effective_target_weight(), Some(40.0));
}

#[test]
fn other_drink_profile_after_cleaning_ends_cup() {
    let mut core = dialled();
    pick(&mut core, &cleaning(), 10);
    let out = pick(&mut core, &grams("b", 30.0), 11);
    assert_eq!(ended(&out).map(|e| e.0), Some(CupEndReason::ProfileChanged));
    assert_eq!(core.effective_target_weight(), Some(30.0));
}

#[test]
fn dial_in_survives_its_own_pick() {
    let mut core = dialled();
    // A dial-in plan: pick the shot's profile, then set this cup from it.
    pick(&mut core, &grams("b", 30.0), 10);
    core.set_cup_value(CupField::Yield, Some(33.0), ms(11), wall(11));
    core.set_cup_value(CupField::Dose, Some(17.0), ms(12), wall(12));
    assert_eq!(core.cup().profile_id.as_deref(), Some("b"));
    assert_eq!(core.effective_target_weight(), Some(33.0));
    // The plan's pick re-sent (the shell's activation) keeps them.
    pick(&mut core, &grams("b", 30.0), 13);
    assert_eq!(core.effective_target_weight(), Some(33.0));
}

/// The cup's dose: the newer of the typed dose and the reading wins, and the
/// shot locks it at its start (#735's rule, under the new names).
#[test]
fn ratio_cup_follows_the_newest_dose_and_locks_at_start() {
    let mut core = CremaCore::new_app_start(1);
    pick(&mut core, &ratio("house", 18.0, 2.0), 0);
    core.set_cup_dose_reading(18.3, ms(1), wall(1));
    assert_eq!(core.effective_target_weight(), Some(36.6));
    core.set_cup_value(CupField::Dose, Some(18.0), ms(2), wall(2));
    assert_eq!(core.effective_target_weight(), Some(36.0));
    core.set_cup_dose_reading(18.2, ms(3), wall(3));
    assert_eq!(core.effective_target_weight(), Some(36.4));
    core.on_notification(Source::De1State, &[4, 5], 1_000);
    core.set_cup_dose_reading(20.0, ms(1_100), wall(1_100));
    assert_eq!(
        core.effective_target_weight(),
        Some(36.4),
        "the dose is the shot's own"
    );
}

/// A value equal to the profile's own is no change.
#[test]
fn a_cup_value_equal_to_the_profile_is_no_change() {
    let mut core = CremaCore::new_app_start(1);
    pick(&mut core, &grams("a", 36.0), 0);
    let out = core.set_cup_value(CupField::Yield, Some(36.0), ms(1), wall(1));
    assert!(!changed(&out));
    assert!(core.cup().changes.is_empty());
    // On a ratio profile a fixed yield is a change (#735).
    pick(&mut core, &ratio("r", 18.0, 2.0), 2);
    core.set_cup_value(CupField::Yield, Some(36.0), ms(3), wall(3));
    assert_eq!(core.cup().changes.yield_g, Some(36.0));
}

/// The cup goes over the shell's Quick Controls, per value.
#[test]
fn the_cup_goes_over_the_shells_quick_controls() {
    let mut core = CremaCore::new_app_start(1);
    let p = grams("a", 36.0);
    let shell = CupChanges {
        yield_g: Some(38.0),
        brew_temp: Some(91.0),
        ..CupChanges::default()
    };
    core.set_desired_profile(Some(&p), &shell, ms(0));
    assert_eq!(core.effective_target_weight(), Some(38.0));
    core.set_cup_value(CupField::Ratio, Some(2.5), ms(1), wall(1));
    // 18 g × 2.5: the cup's ratio replaces the shell's yield.
    assert_eq!(core.effective_target_weight(), Some(45.0));
    let qc = core
        .profile_sync
        .desired_profile()
        .map(|(_, qc)| *qc)
        .unwrap();
    assert_eq!(qc.brew_temp, Some(91.0));
    assert_eq!(qc.yield_g, None);
}

/// MF1: a DE1 disconnect (the shells' `reset`) keeps this cup.
#[test]
fn a_de1_reset_keeps_the_cup() {
    let mut core = dialled();
    let _ = core.reset();
    pick(&mut core, &grams("a", 36.0), 10);
    assert_eq!(core.cup().changes.yield_g, Some(40.0));
    assert_eq!(core.effective_target_weight(), Some(40.0));
    assert!(core.cup_json().contains("\"yield\":40"));
}

/// MF2: the typed dose and the reading compare on the wall clock, across a
/// relaunch whose core clock starts over.
#[test]
fn the_newest_dose_is_judged_on_the_wall_clock_across_a_relaunch() {
    let mut core = CremaCore::new_app_start(1);
    pick(&mut core, &ratio("house", 18.0, 2.0), 0);
    core.set_cup_value(CupField::Dose, Some(17.0), ms(5_000_000), wall(5_000_000));
    assert_eq!(core.effective_target_weight(), Some(34.0));
    let saved = core.cup_json();
    let mut fresh = CremaCore::new_app_start(1);
    fresh.load_cup_json(Some(&saved), ms(0));
    pick(&mut fresh, &ratio("house", 18.0, 2.0), 1);
    // The weigh is later on the wall clock, though earlier on the new core's.
    fresh.set_cup_dose_reading(18.6, ms(10_000), wall(6_000_000));
    assert_eq!(fresh.effective_target_weight(), Some(37.2));
}

/// MF3: a change made in the drip settle is the next cup's; a kept shot ends
/// only what it ran.
#[test]
fn a_change_in_the_drip_settle_survives_the_kept_shot() {
    let mut core = CremaCore::new();
    core.connect_scale("BOOKOO_SC", &[]);
    core.set_auto_tare(false);
    pick(&mut core, &grams("a", 36.0), 0);
    core.set_cup_value(CupField::Yield, Some(40.0), ms(1), wall(1));
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 2);
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 50);
    core.on_notification(Source::De1State, &[4, 5], 100);
    let (t, cup) = honoured_stop_into_settle(&mut core);
    // In the settle: the yield for the next cup.
    core.set_cup_value(CupField::Yield, Some(42.0), ms(t + 50), wall(t + 50));
    let mut done = None;
    for at in (t + 100..t + 4_000).step_by(100) {
        let mut out = core.on_notification(Source::ScaleWeight, &bookoo(cup + 1.0), at);
        out.events.extend(core.on_tick(at).events);
        if disposition(&out).is_some() {
            done = Some(out);
            break;
        }
    }
    let out = done.expect("the settle completes the shot");
    assert_eq!(disposition(&out), Some(ShotDisposition::Record));
    // The 40 g the shot ran was replaced in the settle: nothing is left as
    // it ran, so nothing ends, and the 42 g stays for the next cup.
    assert_eq!(ended(&out), None);
    assert_eq!(core.cup().changes.yield_g, Some(42.0));
    assert_eq!(core.effective_target_weight(), Some(42.0));
}

/// MF3: a weigh during the shot is the next cup's: the kept shot doesn't
/// spend it.
#[test]
fn a_weigh_during_the_shot_is_not_spent_by_it() {
    let mut core = dialled();
    core.on_notification(Source::De1State, &[4, 5], 1_000);
    core.set_cup_dose_reading(18.6, ms(5_000), wall(5_000));
    let out = core.on_notification(Source::De1State, &[2, 0], 12_000);
    assert_eq!(disposition(&out), Some(ShotDisposition::Record));
    assert!(!core.cup().dose_reading.unwrap().spent);
}

/// MF4: a set on a maintenance profile is refused and never ends the drink
/// cup set aside.
#[test]
fn a_set_on_a_cleaning_profile_is_refused() {
    let mut core = dialled();
    pick(&mut core, &cleaning(), 10);
    let out = core.set_cup_value(CupField::Yield, Some(30.0), ms(11), wall(11));
    assert!(out.events.is_empty());
    assert_eq!(core.cup().changes.yield_g, Some(40.0));
    pick(&mut core, &grams("a", 36.0), 12);
    assert_eq!(core.effective_target_weight(), Some(40.0));
    // With no cup at all, a Cleaning run doesn't start one either.
    let mut empty = CremaCore::new_app_start(1);
    pick(&mut empty, &cleaning(), 0);
    let out = empty.set_cup_value(CupField::Yield, Some(30.0), ms(1), wall(1));
    assert!(out.events.is_empty());
    assert!(empty.cup().changes.is_empty());
}

/// Undo never overwrites a newer change.
#[test]
fn undo_after_a_new_change_restores_nothing() {
    let mut core = dialled();
    core.reset_cup(ms(10));
    core.set_cup_value(CupField::BrewTemp, Some(95.0), ms(11), wall(11));
    core.undo_cup_end(ms(12));
    assert_eq!(core.cup().changes.brew_temp, Some(95.0));
    assert_eq!(core.cup().changes.yield_g, None);
}

/// The settle with the scale's honoured stop, on profile "a" (36 g) with this
/// cup's yield at 40 g and 94 °C: the clock in the settle, and the cup.
fn into_settle() -> (CremaCore, u64, f32) {
    let mut core = CremaCore::new();
    core.connect_scale("BOOKOO_SC", &[]);
    core.set_auto_tare(false);
    pick(&mut core, &grams("a", 36.0), 0);
    core.set_cup_value(CupField::Yield, Some(40.0), ms(1), wall(1));
    core.set_cup_value(CupField::BrewTemp, Some(94.0), ms(1), wall(1));
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 2);
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 50);
    core.on_notification(Source::De1State, &[4, 5], 100);
    let (t, cup) = honoured_stop_into_settle(&mut core);
    (core, t, cup)
}

/// Run the settle out; the completion's output.
fn settle_out(core: &mut CremaCore, t: u64, cup: f32) -> CoreOutput {
    for at in (t + 100..t + 4_000).step_by(100) {
        let mut out = core.on_notification(Source::ScaleWeight, &bookoo(cup + 1.0), at);
        out.events.extend(core.on_tick(at).events);
        if disposition(&out).is_some() {
            return out;
        }
    }
    panic!("the settle completes the shot");
}

/// Round 2 MF1: a Reset or Save in the drip settle leaves the kept shot
/// nothing to end, and Undo still brings the cup back on its profile.
#[test]
fn a_reset_or_save_in_the_settle_then_undo_restores_the_cup() {
    for save in [false, true] {
        let (mut core, t, cup) = into_settle();
        let out = if save {
            core.cup_saved(None, ms(t + 50))
        } else {
            core.reset_cup(ms(t + 50))
        };
        assert!(ended(&out).is_some(), "save {save}");
        let out = settle_out(&mut core, t, cup);
        assert_eq!(disposition(&out), Some(ShotDisposition::Record));
        assert_eq!(ended(&out), None, "save {save}: a second end");
        core.undo_cup_end(ms(t + 5_000));
        assert_eq!(core.cup().profile_id.as_deref(), Some("a"), "save {save}");
        assert_eq!(core.effective_target_weight(), Some(40.0), "save {save}");
    }
}

/// Round 2 MF2: the clock steps back 2 min, then a weigh over a typed dose:
/// the weigh is newer.
#[test]
fn a_weigh_after_the_clock_stepped_back_still_wins() {
    let mut core = CremaCore::new_app_start(1);
    pick(&mut core, &ratio("house", 18.0, 2.0), 0);
    core.set_cup_value(CupField::Dose, Some(17.0), ms(1), wall(10_000_000));
    core.set_cup_dose_reading(18.6, ms(2), wall(10_000_000 - 120_000));
    assert_eq!(core.effective_target_weight(), Some(37.2));
}

/// Round 2 MF2: a weigh with the clock an hour fast, the clock corrected,
/// then a typed dose: the typed one is newer.
#[test]
fn a_typed_dose_after_a_fast_clock_weigh_still_wins() {
    let mut core = CremaCore::new_app_start(1);
    pick(&mut core, &ratio("house", 18.0, 2.0), 0);
    core.set_cup_dose_reading(18.0, ms(1), wall(10_000_000 + 3_600_000));
    core.set_cup_value(CupField::Dose, Some(19.0), ms(2), wall(10_000_000));
    assert_eq!(core.effective_target_weight(), Some(38.0));
}

/// With no profile desired, a set is not dropped: the cup on the old
/// profile ends (with Undo) and this one starts.
#[test]
fn a_set_with_no_profile_desired_ends_the_old_cup_and_keeps_the_value() {
    let mut core = dialled();
    core.set_desired_profile(None, &CupChanges::default(), ms(10));
    let out = core.set_cup_value(CupField::Dose, Some(17.0), ms(11), wall(11));
    assert_eq!(ended(&out).map(|e| e.0), Some(CupEndReason::ProfileChanged));
    assert_eq!(core.cup().changes.dose, Some(17.0));
}

/// An Undo of a profile change, before or after the shell picks the old
/// profile back: either order gets the cup back, never an early stop.
#[test]
fn undo_of_a_profile_change_works_before_or_after_the_re_pick() {
    for undo_first in [true, false] {
        let mut core = dialled();
        pick(&mut core, &grams("b", 30.0), 10);
        assert!(core.cup().changes.is_empty());
        if undo_first {
            core.undo_cup_end(ms(11));
            // Restored, set aside while "b" is still desired.
            assert_eq!(core.cup().changes.yield_g, Some(40.0));
            assert_eq!(core.effective_target_weight(), Some(30.0));
            pick(&mut core, &grams("a", 36.0), 12);
        } else {
            pick(&mut core, &grams("a", 36.0), 11);
            core.undo_cup_end(ms(12));
        }
        assert_eq!(
            core.cup().changes.yield_g,
            Some(40.0),
            "undo first {undo_first}"
        );
        assert_eq!(
            core.cup().profile_id.as_deref(),
            Some("a"),
            "undo first {undo_first}"
        );
        assert_eq!(
            core.effective_target_weight(),
            Some(40.0),
            "undo first {undo_first}"
        );
    }
}

/// #662: the next cup as the shells show it, from the core.
#[test]
fn the_resolved_cup_follows_the_cup_and_the_defaults() {
    let mut core = CremaCore::new_app_start(1);
    let defaults = BrewDefaults::default();
    // No profile: the app defaults.
    let cup = core.resolved_cup(&defaults);
    assert_eq!(cup.dose.value, 18.0);
    assert_eq!(cup.yield_g.value, 36.0);
    pick(&mut core, &ratio("house", 18.0, 2.0), 0);
    core.set_cup_value(CupField::Dose, Some(20.0), ms(1), wall(1));
    let cup = core.resolved_cup(&defaults);
    assert_eq!(cup.dose.value, 20.0);
    assert_eq!(cup.dose.from, de1_domain::Level::Cup);
    assert_eq!(cup.yield_g.value, 40.0);
    // Set aside on a cleaning profile: none of the cup's.
    pick(&mut core, &cleaning(), 2);
    assert_eq!(
        core.resolved_cup(&defaults).dose.from,
        de1_domain::Level::Profile
    );
}

/// #663 (and #735 blocker 1): a remote's `AdjustCup` carries only what its
/// user changed, set as the hub's own Brew screen sets it. On a 1:2 profile
/// at 18 g, a dose of 20 stops at 40, not 36; a temperature alone pins no
/// yield; a ratio sets the ratio.
#[test]
fn a_relayed_cup_change_sets_only_what_it_carries() {
    let mut core = CremaCore::new_app_start(1);
    let p = ratio("house", 18.0, 2.0);
    pick(&mut core, &p, 0);
    let anchor = de1_domain::brew_temp_anchor(&p);
    let dose = CupChanges {
        dose: Some(20.0),
        ..CupChanges::default()
    };
    core.adjust_cup(&dose, ms(1), wall(1));
    assert_eq!(core.cup().changes.yield_g, None, "the yield wasn't touched");
    assert_eq!(core.effective_target_weight(), Some(40.0));
    // A temperature alone: the yield stays the ratio's.
    let mut core = CremaCore::new_app_start(1);
    pick(&mut core, &p, 0);
    let temp = CupChanges {
        brew_temp: Some(anchor + 1.0),
        ..CupChanges::default()
    };
    core.adjust_cup(&temp, ms(1), wall(1));
    assert_eq!(core.cup().changes.yield_g, None);
    assert_eq!(core.cup().changes.brew_temp, Some(anchor + 1.0));
    core.set_cup_value(CupField::Dose, Some(20.0), ms(2), wall(2));
    assert_eq!(core.effective_target_weight(), Some(40.0));
    // A ratio from the remote's `1:x` stepper.
    let r = CupChanges {
        ratio: Some(2.5),
        ..CupChanges::default()
    };
    core.adjust_cup(&r, ms(3), wall(3));
    assert_eq!(core.effective_target_weight(), Some(50.0), "1:2.5 at 20 g");
    // A malformed change sets nothing.
    let out = core.adjust_cup_json("{", 4, wall(4));
    assert!(
        out.events
            .iter()
            .any(|e| matches!(e, Event::DecodeError { .. }))
    );
    assert_eq!(core.effective_target_weight(), Some(50.0));
}

/// #751 review: a Save ends only a cup that applies to the saved or the
/// desired profile. A grind-only Save on Cleaning keeps the drink cup set
/// aside; a Save with no profile ends nothing.
#[test]
fn a_save_ends_only_a_cup_that_applies() {
    let mut core = dialled();
    pick(&mut core, &cleaning(), 10);
    let out = core.cup_saved(None, ms(20));
    assert_eq!(ended(&out), None, "the drink cup stays set aside");
    assert_eq!(core.cup().changes.yield_g, Some(40.0));
    let out = core.cup_saved(Some(&cleaning()), ms(21));
    assert_eq!(ended(&out), None);
    pick(&mut core, &grams("a", 36.0), 30);
    assert_eq!(core.effective_target_weight(), Some(40.0));
    // Saved to its own profile, it ends.
    let out = core.cup_saved(Some(&grams("a", 40.0)), ms(40));
    assert_eq!(ended(&out).map(|(r, _)| r), Some(CupEndReason::Saved));

    let mut none = CremaCore::new_app_start(1);
    none.set_cup_value(CupField::Dose, Some(20.0), ms(1), wall(1));
    let out = none.cup_saved(None, ms(2));
    assert_eq!(ended(&out), None, "no profile: nothing was saved");
    assert_eq!(none.cup().changes.dose, Some(20.0));
}

/// #662 `ratio_toggle_writes_ratio_and_keeps_the_number`: the `g | 1:x`
/// toggle sets this cup's mode, and the yield reads the same either way.
#[test]
fn ratio_toggle_writes_ratio_and_keeps_the_number() {
    let defaults = BrewDefaults::default();
    let mut core = CremaCore::new_app_start(1);
    pick(&mut core, &grams("a", 36.0), 0);
    core.set_cup_value(CupField::Dose, Some(18.0), ms(1), wall(1));
    core.set_cup_value(CupField::Yield, Some(37.0), ms(2), wall(2));
    // Grams → ratio: yield ÷ dose, the same 37 g.
    core.set_cup_yield_mode(YieldMode::Ratio, &defaults, ms(3), wall(3));
    let c = core.cup().changes;
    assert_eq!(c.yield_g, None);
    assert!((c.ratio.unwrap() - 37.0 / 18.0).abs() < 1e-4, "{c:?}");
    assert_eq!(core.effective_target_weight(), Some(37.0));
    // Now the ratio follows the dose.
    core.set_cup_value(CupField::Dose, Some(20.0), ms(4), wall(4));
    assert_eq!(
        core.effective_target_weight(),
        Some(41.2),
        "37/18 × 20, up to the tenth"
    );
    // Ratio → grams: the resolved grams, which then stay put.
    core.set_cup_yield_mode(YieldMode::Grams, &defaults, ms(5), wall(5));
    assert_eq!(core.cup().changes.yield_g, Some(41.2));
    assert_eq!(core.cup().changes.ratio, None);
    core.set_cup_value(CupField::Dose, Some(18.0), ms(6), wall(6));
    assert_eq!(core.effective_target_weight(), Some(41.2));
    // Already in grams: nothing changes.
    let out = core.set_cup_yield_mode(YieldMode::Grams, &defaults, ms(7), wall(7));
    assert!(!changed(&out));
}

/// On a ratio profile, switching to grams keeps the grams as this cup's
/// (#735 keeps a grams change on a ratio profile), and back to ratio at the
/// profile's own ratio is no change.
#[test]
fn the_toggle_on_a_ratio_profile_round_trips() {
    let defaults = BrewDefaults::default();
    let mut core = CremaCore::new_app_start(1);
    pick(&mut core, &ratio("r", 18.0, 2.0), 0);
    core.set_cup_yield_mode(YieldMode::Grams, &defaults, ms(1), wall(1));
    assert_eq!(core.cup().changes.yield_g, Some(36.0));
    core.set_cup_value(CupField::Dose, Some(20.0), ms(2), wall(2));
    assert_eq!(core.effective_target_weight(), Some(36.0), "grams stay put");
    core.set_cup_value(CupField::Dose, None, ms(3), wall(3));
    core.set_cup_yield_mode(YieldMode::Ratio, &defaults, ms(4), wall(4));
    assert!(core.cup().changes.is_empty(), "{:?}", core.cup().changes);
    assert_eq!(core.effective_target_weight(), Some(36.0));
}

fn view_request() -> de1_domain::CupViewRequest {
    de1_domain::CupViewRequest {
        defaults: BrewDefaults::default(),
        grind: None,
        now_ms: wall(20_000),
        tz_offset_min: 0,
        temp_unit: "C".into(),
        weight_unit: "g".into(),
    }
}

/// #662 `kept_shot_shows_reset_line_and_clears_italics`: after a kept shot
/// the chip goes (no italics) and the ready card says what the next cup is
/// back to, with Save.
#[test]
fn kept_shot_shows_reset_line_and_clears_italics() {
    let mut core = dialled();
    let before = core.cup_view(&view_request());
    assert_eq!(
        before.chip.as_deref(),
        Some("This cup \u{b7} 40 g \u{b7} 94 \u{b0}C")
    );
    assert!(before.lines.is_empty());
    shot(&mut core, 1_000, 12_000);
    let after = core.cup_view(&view_request());
    assert_eq!(after.chip, None, "the italics clear");
    assert_eq!(after.lines.len(), 1);
    assert!(
        after.lines[0].text.starts_with("Back to 36 g \u{b7} "),
        "{}",
        after.lines[0].text
    );
    assert_eq!(after.lines[0].action, de1_domain::CupLineAction::Save);
    // A new change closes the Undo window, and the line goes with it.
    core.set_cup_value(CupField::Dose, Some(19.0), ms(13_000), wall(13_000));
    assert!(core.cup_view(&view_request()).lines.is_empty());
}

/// The line is about the profile the cup was set on: another profile
/// picked has its own values, so no "back to".
#[test]
fn the_reset_line_stays_with_its_profile() {
    let mut core = dialled();
    shot(&mut core, 1_000, 12_000);
    pick(&mut core, &grams("b", 30.0), 12_100);
    assert!(core.cup_view(&view_request()).lines.is_empty());
}

/// X20: a cup end's Undo lasts 30 s at most. Up to the 30th second it brings
/// the cup back; after it, it does nothing, for a Reset and for a kept shot.
#[test]
fn this_cup_undo_expires_after_30_s() {
    let mut core = dialled();
    assert!(ended(&core.reset_cup(ms(1_000))).is_some());
    core.undo_cup_end(ms(31_000));
    assert_eq!(
        core.effective_target_weight(),
        Some(40.0),
        "at 30 s it still undoes"
    );

    let mut core = dialled();
    core.reset_cup(ms(1_000));
    let out = core.undo_cup_end(ms(31_001));
    assert!(!changed(&out), "past 30 s nothing comes back");
    assert!(core.cup().changes.is_empty());
    assert_eq!(core.effective_target_weight(), Some(36.0));

    let mut core = dialled();
    assert!(ended(&shot(&mut core, 1_000, 12_000)).is_some());
    core.undo_cup_end(ms(42_001));
    assert_eq!(
        core.effective_target_weight(),
        Some(36.0),
        "a kept shot's too"
    );
}

/// #806 review (X15): on a filter profile, the `g | 1:x` toggle, one step of
/// either stepper and a dose change never shorten the shot. 1:17 at 15 g is
/// 255 g: to grams keeps 255 g, one ratio step down is 1:16.9 (253.5 g), and
/// a 250 g grams profile switches to 1:16.7 and back to 250 g.
#[test]
fn a_filter_cup_never_drops_to_the_grams_top() {
    let defaults = BrewDefaults::default();
    for x in [16.0_f32, 17.0] {
        let mut core = CremaCore::new_app_start(1);
        pick(&mut core, &ratio("filter", 15.0, x), 0);
        let want = (15.0 * x * 10.0).ceil() / 10.0;
        assert_eq!(core.effective_target_weight(), Some(want));
        core.set_cup_yield_mode(YieldMode::Grams, &defaults, ms(1), wall(1));
        assert_eq!(
            core.effective_target_weight(),
            Some(want),
            "1:{x} to g keeps {want} g"
        );
        core.set_cup_yield_mode(YieldMode::Ratio, &defaults, ms(2), wall(2));
        assert_eq!(core.effective_target_weight(), Some(want));
        core.set_cup_value(CupField::Ratio, Some(x - 0.1), ms(3), wall(3));
        let step = (15.0 * (x - 0.1) * 10.0).ceil() / 10.0;
        assert_eq!(
            core.effective_target_weight(),
            Some(step),
            "one step down from 1:{x}"
        );
    }
    // A grams filter profile: to 1:x and back keeps 250 g; a grams step
    // down keeps 249.5 g.
    let mut core = CremaCore::new_app_start(1);
    let mut p = grams("pour-over", 250.0);
    p.dose = 15.0;
    pick(&mut core, &p, 0);
    core.set_cup_yield_mode(YieldMode::Ratio, &defaults, ms(1), wall(1));
    assert_eq!(core.effective_target_weight(), Some(250.0));
    core.set_cup_yield_mode(YieldMode::Grams, &defaults, ms(2), wall(2));
    assert_eq!(
        core.effective_target_weight(),
        Some(250.0),
        "back to g keeps 250 g"
    );
    core.set_cup_value(CupField::Yield, Some(249.5), ms(3), wall(3));
    assert_eq!(core.effective_target_weight(), Some(249.5));
    // A cup's own 1:17 on an espresso profile: to g keeps 255 g.
    let mut core = CremaCore::new_app_start(1);
    pick(&mut core, &grams("a", 36.0), 0);
    core.set_cup_value(CupField::Dose, Some(15.0), ms(1), wall(1));
    core.set_cup_value(CupField::Ratio, Some(17.0), ms(2), wall(2));
    assert_eq!(core.effective_target_weight(), Some(255.0));
    core.set_cup_yield_mode(YieldMode::Grams, &defaults, ms(3), wall(3));
    assert_eq!(
        core.effective_target_weight(),
        Some(255.0),
        "the cup's 1:17 to g"
    );
    assert_eq!(core.cup().changes.yield_g, Some(255.0));
    // The grams the user has are the target, whatever the dose (#806
    // review round 2): 1:17 at 15 g to g is 255 g, and a typed or weighed
    // dose of 14 g keeps 255 g.
    for weighed in [false, true] {
        let mut core = CremaCore::new_app_start(1);
        pick(&mut core, &ratio("filter", 15.0, 17.0), 0);
        core.set_cup_yield_mode(YieldMode::Grams, &defaults, ms(1), wall(1));
        assert_eq!(core.cup().changes.yield_g, Some(255.0));
        if weighed {
            core.set_cup_dose_reading(14.0, ms(2), wall(2));
        } else {
            core.set_cup_value(CupField::Dose, Some(14.0), ms(2), wall(2));
        }
        assert_eq!(
            core.effective_target_weight(),
            Some(255.0),
            "a dose of 14 g (weighed {weighed}) keeps 255 g"
        );
    }
    // The stepper's 150 g never rewrites a target: only the editor's top
    // bounds a grams yield.
    let mut core = CremaCore::new_app_start(1);
    pick(&mut core, &grams("a", 36.0), 0);
    core.set_cup_value(CupField::Yield, Some(400.0), ms(1), wall(1));
    assert_eq!(core.effective_target_weight(), Some(400.0));
    core.set_cup_value(CupField::Yield, Some(5_000.0), ms(2), wall(2));
    assert_eq!(core.effective_target_weight(), Some(2_000.0));
}

/// #806 review: the ready card's "Back to … · Save" line is what Undo brings
/// back, so it goes when the Undo window does (X20): shown at 30 s after a
/// kept shot, gone after, and Undo then restores nothing.
#[test]
fn the_back_to_line_goes_with_the_undo_window() {
    let mut core = dialled();
    shot(&mut core, 1_000, 12_000);
    let at = |ms: u64| de1_domain::CupViewRequest {
        now_ms: wall(ms),
        ..view_request()
    };
    assert_eq!(core.cup_view(&at(42_000)).lines.len(), 1, "open at 30 s");
    assert!(core.cup_view(&at(42_001)).lines.is_empty(), "gone after");
    let out = core.undo_cup_end(ms(42_001));
    assert!(!changed(&out), "and nothing comes back");
}

/// A recipe run armed on this cup, with actual attribution on (R6).
fn armed(core: &mut CremaCore, steps: serde_json::Value) {
    let doc = de1_domain::RecipeDoc::from_value(serde_json::json!({
        "v": 1, "id": "recipe:example", "name": "Example drink", "steps": steps,
        "createdAt": 1, "updatedAt": 1
    }))
    .unwrap();
    *core.user_session.recipe_run.for_test() = Some(de1_domain::RecipeRun::arm(
        doc,
        de1_domain::RunArm::default(),
        "run:example".into(),
        core.recipe_now(ms(10)),
    ));
    core.user_session.recipe_attribution = true;
}

/// #940 (M8, the kept-shot half): while a recipe is armed the run owns the
/// cup, so a kept shot no step claims (here a hand-only recipe) does not
/// end it; only the run's Done does. Mutation check: "a kept shot ends the
/// cup while armed" fails this test.
#[test]
fn a_kept_shot_while_a_recipe_is_armed_keeps_the_cup() {
    let mut core = dialled();
    core.set_cup_dose_reading(18.6, ms(3), wall(3));
    armed(
        &mut core,
        serde_json::json!([{"id": "s_pour0001", "kind": "pour", "targetWaterG": 250, "advance": "auto"}]),
    );
    let out = shot(&mut core, 1_000, 12_000);
    assert_eq!(disposition(&out), Some(ShotDisposition::Record));
    assert_eq!(ended(&out), None, "the armed run owns the cup");
    assert_eq!(core.cup().changes.yield_g, Some(40.0));
    assert!(!core.cup().dose_reading.unwrap().spent);
    assert_eq!(core.effective_target_weight(), Some(40.0));
}

/// The other side: a parked recipe (the DE1 slept, §3.12) owns nothing, so
/// a kept shot then is a plain shot and ends the cup as usual.
#[test]
fn a_kept_shot_while_a_recipe_is_parked_ends_the_cup() {
    let mut core = dialled();
    armed(
        &mut core,
        serde_json::json!([{"id": "s_shot0001", "kind": "shot",
            "profile": {"type": "profile", "id": "a", "name": "A"},
            "doseG": 18, "yieldTarget": {"mode": "grams", "value": 36}}]),
    );
    core.user_session
        .recipe_run
        .for_test()
        .as_mut()
        .unwrap()
        .de1_slept();
    let out = shot(&mut core, 1_000, 12_000);
    assert_eq!(disposition(&out), Some(ShotDisposition::Record));
    let (reason, cleared) = ended(&out).expect("a plain shot ends the cup");
    assert_eq!(reason, CupEndReason::Done);
    assert_eq!(cleared.yield_g, Some(40.0));
    assert!(core.cup().changes.is_empty());
}

/// Who starts the shot, for the tests that both ways do the same (#700).
#[derive(Debug, Clone, Copy, PartialEq)]
enum StartedBy {
    Coffee,
    ScaleButton,
}

/// A [`dialled`] cup on a ready DE1 that holds it, a Skale whose square
/// button is Start / stop shot, started by `by`: Espresso requested at 5 s.
fn started(by: StartedBy) -> CremaCore {
    let mut core = CremaCore::new_app_start(1);
    core.on_notification(Source::De1State, &[2, 0], 100);
    let _ = core.connect_sweep(&ConnectSweepSettings::default(), 100);
    core.connect_scale("Skale", &[]);
    core.set_scale_buttons(vec![ButtonMapEntry {
        model: "Skale II".to_owned(),
        role: ScaleRole::Cup,
        button: 2,
        long: false,
        context: ButtonContext::Any,
        action: ButtonAction::StartStopShot,
    }]);
    pick(&mut core, &grams("a", 36.0), 200);
    core.set_cup_value(CupField::Yield, Some(40.0), ms(300), wall(300));
    core.set_cup_value(CupField::BrewTemp, Some(94.0), ms(400), wall(400));
    let upload = core.on_tick(1_000);
    land(&mut core, &upload, 1_100);
    let _ = core.on_tick(4_900);
    let out = match by {
        StartedBy::Coffee => {
            core.start_shot(&grams("a", 36.0), &CupChanges::default(), ms(5_000))
                .output
        }
        StartedBy::ScaleButton => press(&mut core, 5_000),
    };
    assert_eq!(
        out.state_requests(),
        vec![requested_state(MachineState::Espresso)],
        "{by:?}"
    );
    // The shot itself runs this cup.
    assert_eq!(core.effective_target_weight(), Some(40.0), "{by:?}");
    assert_eq!(desired_qc(&core).brew_temp, Some(94.0), "{by:?}");
    core
}

fn press(core: &mut CremaCore, at: u64) -> CoreOutput {
    core.on_notification(Source::ScaleButton, &[2], at)
}

fn desired_qc(core: &CremaCore) -> CupChanges {
    core.profile_sync
        .desired_profile()
        .map(|(_, qc)| *qc)
        .expect("a desired profile")
}

/// Ack every profile write in `writes`; there must be some.
fn land(core: &mut CremaCore, writes: &CoreOutput, at: u64) {
    let mut acked = 0;
    for c in &writes.commands {
        if let Command::WriteCharacteristic { target, data, .. } = c {
            let source = match target {
                WriteTarget::De1ProfileHeader => Source::De1HeaderAck,
                WriteTarget::De1ProfileFrame => Source::De1FrameAck,
                _ => continue,
            };
            core.on_notification(source, data, at);
            acked += 1;
        }
    }
    assert!(acked > 0, "an upload");
}

/// Nothing of the cup is left: Brew, the next stop and the profile the DE1
/// gets are all the profile's own.
fn assert_cup_gone(core: &mut CremaCore, at: u64, what: &str) {
    assert!(core.cup().changes.is_empty(), "{what}");
    let shown = core.resolved_cup(&BrewDefaults::default());
    assert_eq!(shown.yield_g.value, 36.0, "{what}: Brew");
    assert_eq!(core.effective_target_weight(), Some(36.0), "{what}: stop");
    assert_eq!(desired_qc(core), CupChanges::default(), "{what}");
    let upload = core.on_tick(at);
    land(core, &upload, at + 100);
    let own =
        de1_domain::effective_profile_fingerprint(&grams("a", 36.0), &CupChanges::default()).ok();
    assert_eq!(core.profile_sync_status().last_pushed, own, "{what}: DE1");
}

/// #700: a kept shot ends this cup, whoever started it. A button start used
/// to leave the cup's yield and temperature on for the next shots.
#[test]
fn a_kept_shot_leaves_nothing_of_the_cup_whoever_started_it() {
    for by in [StartedBy::Coffee, StartedBy::ScaleButton] {
        let mut core = started(by);
        let out = shot(&mut core, 5_500, 17_000);
        assert_eq!(
            disposition(&out),
            Some(ShotDisposition::Record),
            "{by:?}: recorded"
        );
        assert_cup_gone(&mut core, 20_000, &format!("{by:?}"));
        // And the next button start runs the profile's own yield.
        let out = press(&mut core, 25_000);
        assert_eq!(
            out.state_requests(),
            vec![requested_state(MachineState::Espresso)],
            "{by:?}"
        );
        assert_eq!(core.effective_target_weight(), Some(36.0), "{by:?}");
    }
}

/// #700: the same shot, stopped with the button.
#[test]
fn a_shot_stopped_with_the_button_leaves_nothing_of_the_cup() {
    for by in [StartedBy::Coffee, StartedBy::ScaleButton] {
        let mut core = started(by);
        core.on_notification(Source::De1State, &[4, 5], 5_500);
        let stop = press(&mut core, 16_000);
        assert!(
            stop.commands.iter().any(|c| matches!(c, Command::Stop)),
            "{by:?}"
        );
        let out = core.on_notification(Source::De1State, &[2, 0], 17_000);
        assert_eq!(disposition(&out), Some(ShotDisposition::Record), "{by:?}");
        assert_cup_gone(&mut core, 20_000, &format!("{by:?}"));
    }
}

/// #700: a start cancelled before the shot keeps the cup, and Reset then
/// clears all of it.
#[test]
fn reset_after_a_cancelled_start_leaves_nothing_of_the_cup() {
    for by in [StartedBy::Coffee, StartedBy::ScaleButton] {
        let mut core = started(by);
        let _ = core.request_machine_state(MachineState::Idle);
        assert!(!core.shot_starting(), "{by:?}");
        assert_eq!(core.effective_target_weight(), Some(40.0), "{by:?}: kept");
        core.reset_cup(ms(20_000));
        assert_cup_gone(&mut core, 21_000, &format!("{by:?}"));
    }
}

/// Overrides the shell itself sent stay the shell's through a button start:
/// they are under the cup before it and after it.
#[test]
fn a_button_start_keeps_the_shells_own_overrides() {
    let shell = CupChanges {
        preinf: Some(9.0),
        ..CupChanges::default()
    };
    let mut core = started(StartedBy::ScaleButton);
    let _ = core.request_machine_state(MachineState::Idle);
    core.set_desired_profile(Some(&grams("a", 36.0)), &shell, ms(6_000));
    let upload = core.on_tick(7_000);
    land(&mut core, &upload, 7_100);
    let _ = core.on_tick(8_000);
    let before = desired_qc(&core);
    let _ = press(&mut core, 9_000);
    assert!(core.shot_starting());
    assert_eq!(desired_qc(&core), before);
    assert_eq!(core.user_session.shell_qc, shell);
}

/// #700: "Require scale to start" goes by the yield the shot will stop at,
/// this cup's included, whoever starts it: a yield dialled on a profile with
/// none is refused with no scale reading, and one set to 0 for the cup, or
/// turned off with the yield dot, stops on nothing and starts.
#[test]
fn the_scale_check_reads_this_cups_yield_whoever_starts() {
    #[derive(Debug, Clone, Copy)]
    enum Yield {
        Own,
        Cup(f32),
        DotOff,
    }
    let refused = [
        (36.0, Yield::Own, true),
        (0.0, Yield::Own, false),
        (0.0, Yield::Cup(40.0), true),
        (36.0, Yield::Cup(0.0), false),
        (36.0, Yield::DotOff, false),
    ];
    for by in [StartedBy::Coffee, StartedBy::ScaleButton] {
        for (own, set, refused) in refused {
            let what = format!("{by:?}, {own} g, {set:?}");
            let mut core = started(by);
            let _ = core.request_machine_state(MachineState::Idle);
            core.reset_cup(ms(6_000));
            core.set_start_settings(false, true, false);
            pick(&mut core, &grams("b", own), 7_000);
            match set {
                Yield::Own => {}
                Yield::Cup(g) => {
                    core.set_cup_value(CupField::Yield, Some(g), ms(7_100), wall(7_100));
                }
                Yield::DotOff => core.set_weight_target_disabled(true),
            }
            let upload = core.on_tick(8_000);
            land(&mut core, &upload, 8_100);
            let _ = core.on_tick(9_000);
            let out = match by {
                StartedBy::Coffee => {
                    let r = core.start_shot(&grams("b", own), &CupChanges::default(), ms(9_500));
                    assert_eq!(
                        r.refusal,
                        refused.then_some(crate::StartRefusal::ScaleRequired),
                        "{what}"
                    );
                    r.output
                }
                StartedBy::ScaleButton => {
                    let out = press(&mut core, 9_500);
                    let by_scale = out.events.iter().any(|e| {
                        matches!(
                            e,
                            Event::ScaleButtonAction {
                                outcome: ButtonOutcome::Refused {
                                    reason: ButtonRefusal::Start {
                                        refusal: crate::StartRefusal::ScaleRequired
                                    }
                                },
                                ..
                            }
                        )
                    });
                    assert_eq!(by_scale, refused, "{what}");
                    out
                }
            };
            assert_eq!(core.shot_starting(), !refused, "{what}");
            assert_eq!(out.state_requests().is_empty(), refused, "{what}");
            // The check says what the stop will do.
            assert_eq!(core.weight_intent().is_some(), refused, "{what}");
        }
    }
}
