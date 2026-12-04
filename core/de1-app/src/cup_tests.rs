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
    BeverageType, BrewDefaults, CremaProfile, CupChanges, CupEndReason, CupField, ShotDisposition,
    YieldMode,
};

use crate::{CoreOutput, CremaCore, Event, Source};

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

fn pick(core: &mut CremaCore, p: &CremaProfile, at: u64) -> CoreOutput {
    core.set_desired_profile(Some(p), &CupChanges::default(), ms(at))
}

/// A core on profile "a" (36 g) with this cup's yield at 40 g and brew
/// temperature at 94 °C.
fn dialled() -> CremaCore {
    let mut core = CremaCore::new_app_start(1);
    pick(&mut core, &grams("a", 36.0), 0);
    core.set_cup_value(CupField::Yield, Some(40.0), ms(1));
    core.set_cup_value(CupField::BrewTemp, Some(94.0), ms(2));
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
        Event::CupEnded { reason, ended } => Some((*reason, *ended)),
        _ => None,
    })
}

fn changed(out: &CoreOutput) -> bool {
    out.events.iter().any(|e| matches!(e, Event::CupChanged))
}

#[test]
fn kept_shot_ends_one_offs() {
    let mut core = dialled();
    core.set_cup_dose_reading(18.6, ms(3));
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
    core.set_cup_dose_reading(18.6, ms(3));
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
    let out = core.cup_saved(ms(10));
    assert_eq!(ended(&out).map(|e| e.0), Some(CupEndReason::Saved));
    assert!(core.cup().changes.is_empty());
    // The shell's save wrote 40 g into the profile, then re-sends it.
    pick(&mut core, &grams("a", 40.0), 11);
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
    core.set_cup_value(CupField::BrewTemp, None, ms(12));
    let out = core.set_cup_value(CupField::Yield, None, ms(13));
    let (reason, cleared) = ended(&out).expect("↺ on the last value ends the cup");
    assert_eq!(reason, CupEndReason::Reset);
    assert_eq!(cleared.yield_g, Some(40.0));
}

#[test]
fn profile_pick_ends_one_offs_with_undo() {
    let mut core = dialled();
    core.set_cup_dose_reading(18.6, ms(3));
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
    core.set_cup_value(CupField::Yield, Some(33.0), ms(11));
    core.set_cup_value(CupField::Dose, Some(17.0), ms(12));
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
    core.set_cup_dose_reading(18.3, ms(1));
    assert_eq!(core.effective_target_weight(), Some(36.6));
    core.set_cup_value(CupField::Dose, Some(18.0), ms(2));
    assert_eq!(core.effective_target_weight(), Some(36.0));
    core.set_cup_dose_reading(18.2, ms(3));
    assert_eq!(core.effective_target_weight(), Some(36.4));
    core.on_notification(Source::De1State, &[4, 5], 1_000);
    core.set_cup_dose_reading(20.0, ms(1_100));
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
    let out = core.set_cup_value(CupField::Yield, Some(36.0), ms(1));
    assert!(!changed(&out));
    assert!(core.cup().changes.is_empty());
    // On a ratio profile a fixed yield is a change (#735).
    pick(&mut core, &ratio("r", 18.0, 2.0), 2);
    core.set_cup_value(CupField::Yield, Some(36.0), ms(3));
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
    core.set_cup_value(CupField::Ratio, Some(2.5), ms(1));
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
