//! Flow calibration writes (#674): when the core writes the DE1's flow
//! multiplier, what it writes, and what it never does.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]

use std::time::Duration;

use de1_domain::flow_cal_control::{FlowCalMode, FlowCalSource, MachineControl};
use de1_domain::flow_calibration::{LedgerRow, RULE_VERSION, RowOutcome};
use de1_domain::saw_learning::SawModelLoad;
use de1_domain::{BeverageType, BrewDefaults, CremaProfile, CupChanges, blank_profile};
use de1_protocol::{MachineState, MmrRegister};

use crate::*;

const SERIAL: u32 = 1790;

/// Feed one MMR read reply.
fn mmr(core: &mut CremaCore, register: MmrRegister, value: u32, t: u64) -> CoreOutput {
    let addr = register.address().to_be_bytes();
    let mut data = vec![4, addr[1], addr[2], addr[3]];
    data.extend_from_slice(&value.to_le_bytes());
    data.resize(20, 0);
    core.on_notification(Source::De1MmrRead, &data, t)
}

/// The multiplier register's read-back.
fn read(core: &mut CremaCore, raw: u32) -> CoreOutput {
    mmr(core, MmrRegister::CalibrationFlowMultiplier, raw, 50)
}

/// The raw values `out` writes to `0x80383C`, each checked to be one
/// 4-byte word followed by its read-back.
fn writes(out: &CoreOutput) -> Vec<u32> {
    let mut found = Vec::new();
    for (i, c) in out.commands.iter().enumerate() {
        let Command::WriteCharacteristic {
            target: WriteTarget::De1MmrWrite,
            data,
            ..
        } = c
        else {
            continue;
        };
        if data[1..4] != [0x80, 0x38, 0x3C] {
            continue;
        }
        assert_eq!(data[0], 4, "one 4-byte word");
        let next = out.commands.get(i + 1);
        assert!(
            matches!(
                next,
                Some(Command::WriteCharacteristic {
                    target: WriteTarget::De1MmrRequest,
                    data: r,
                    ..
                }) if r[1..4] == [0x80, 0x38, 0x3C]
            ),
            "a write is followed by its read-back: {out:?}"
        );
        found.push(u32::from_le_bytes([data[4], data[5], data[6], data[7]]));
    }
    found
}

/// Reads of `0x80383C` in `out` with no write before them.
fn register_reads(out: &CoreOutput) -> usize {
    let reads = out
        .commands
        .iter()
        .filter(|c| {
            matches!(c, Command::WriteCharacteristic {
                target: WriteTarget::De1MmrRequest,
                data,
                ..
            } if data[1..4] == [0x80, 0x38, 0x3C])
        })
        .count();
    reads - writes(out).len()
}

fn changed(out: &CoreOutput) -> bool {
    out.events
        .iter()
        .any(|e| matches!(e, Event::FlowCalibrationChanged))
}

fn profile(id: &str, beverage: BeverageType) -> CremaProfile {
    CremaProfile {
        id: id.to_owned(),
        name: id.to_owned(),
        beverage_type: beverage,
        ..blank_profile(&BrewDefaults::default())
    }
}

fn activate(core: &mut CremaCore, id: &str) -> CoreOutput {
    activate_as(core, id, BeverageType::Espresso)
}

fn activate_as(core: &mut CremaCore, id: &str, beverage: BeverageType) -> CoreOutput {
    core.set_desired_profile(
        Some(&profile(id, beverage)),
        &CupChanges::default(),
        Duration::from_millis(10),
    )
}

/// Identify the DE1 on a fresh link: its first state, then build, model,
/// serial and the register (the connect check), in
/// `connect_identity_registers` order.
fn connect(core: &mut CremaCore, build: u32, register: u32) -> CoreOutput {
    let mut out = core.on_notification(Source::De1State, &[2, 0], 1);
    for (reg, value) in [
        (MmrRegister::FirmwareVersion, build),
        (MmrRegister::MachineModel, 2),
        (MmrRegister::SerialNumber, SERIAL),
        (MmrRegister::CalibrationFlowMultiplier, register),
    ] {
        let o = mmr(core, reg, value, 2);
        out.commands.extend(o.commands);
        out.events.extend(o.events);
    }
    out
}

/// A hub with a seeded, empty ledger, profile `a` active, connected to an
/// Idle DE1 on `build` whose register reads `register`.
fn hub(build: u32, register: u32) -> CremaCore {
    let mut core = CremaCore::new();
    assert_eq!(core.load_flow_calibration_json(None), SawModelLoad::Absent);
    activate(&mut core, "a");
    let out = connect(&mut core, build, register);
    assert!(
        writes(&out).is_empty(),
        "a hands-off connect writes nothing"
    );
    core
}

/// [`hub`] with Auto flow calibration turned on (first arming).
fn auto_hub(build: u32, register: u32) -> CremaCore {
    let mut core = hub(build, register);
    let out = core.flow_cal_set_switch(true, 1_000);
    assert!(writes(&out).is_empty(), "first arming writes nothing");
    core
}

fn control(core: &CremaCore) -> &MachineControl {
    core.flow_calibration()
        .control(SERIAL)
        .expect("the machine's write state")
}

/// Pour a shot to its start (Idle → Espresso pouring).
fn start_shot(core: &mut CremaCore, t: u64) {
    core.on_notification(Source::De1State, &[2, 0], t);
    core.on_notification(Source::De1State, &[4, 5], t + 100);
    assert!(core.flow_cal_shot_running(), "the shot started");
}

/// An accepted ledger row for `profile_id` at `c_shot` with `ideal`.
fn row(shot: &str, profile_id: &str, c_shot: f32, ideal: f32, fw: u32) -> LedgerRow {
    LedgerRow {
        shot_id: shot.to_owned(),
        seq: 0,
        profile_id: Some(profile_id.to_owned()),
        profile_fingerprint: Some("fp".to_owned()),
        beverage_type: BeverageType::Espresso,
        fw_build: Some(fw),
        scale_model: Some("Bookoo".to_owned()),
        c_shot: Some(c_shot),
        rule_version: RULE_VERSION,
        outcome: RowOutcome::Ideal(ideal),
        window: None,
        v_cup_ml: 40.0,
        settled_g: Some(38.0),
        dose_g: Some(18.0),
        scale_trusted_whole_shot: true,
    }
}

/// Five accepted shots for `profile_id`, appended as `take_stored_shot`
/// appends them: the batch's change and write go out with the next output.
fn batch(core: &mut CremaCore, profile_id: &str, c: f32, ideal: f32, fw: u32, tag: &str) {
    for i in 0..5 {
        let r = row(&format!("{tag}{i}"), profile_id, c, ideal, fw);
        let shot_id = r.shot_id.clone();
        if let Some(update) = core.flow_cal.state.append(SERIAL, r) {
            let mut out = CoreOutput::default();
            core.flow_cal_batch(
                SERIAL,
                profile_id,
                BeverageType::Espresso,
                &update,
                (&shot_id, 1_700_000_000_000),
                &mut out,
            );
            core.flow_cal.dirty |= !out.events.is_empty();
        }
    }
}

// ---- Clamp and encoding ---------------------------------------------------

#[test]
fn writes_clamp_to_2_0_below_1337_and_3_0_from_1337() {
    for (build, want) in [(1336, 2000), (1337, 2700), (1352, 2700)] {
        let mut core = auto_hub(build, 1000);
        // A Fixed value takes 0.5 to min(2.7, cap).
        let out = core.flow_cal_set_fixed("a", Some(2.9), 2_000);
        assert_eq!(writes(&out), vec![want], "build {build}");
    }
    // The machine default takes 0.35 to the cap.
    for (build, want) in [(1336, 2000), (1337, 3000)] {
        let mut core = auto_hub(build, 1000);
        core.flow_cal_set_fixed("z", Some(1.5), 1);
        core.flow_cal_set_switch(false, 1);
        let out = core.flow_cal_set_machine_default(3.4, 2_000);
        assert_eq!(writes(&out), vec![want], "build {build}");
    }
}

#[test]
fn a_stored_2_3_is_written_as_2000_with_no_pause() {
    let mut core = auto_hub(1352, 1000);
    let out = core.flow_cal_set_fixed("a", Some(2.3), 2_000);
    assert_eq!(writes(&out), vec![2300]);
    read(&mut core, 2300);
    // The firmware goes back to 1336 (a new link): its cap is 2.0.
    core.reset();
    let out = connect(&mut core, 1336, 2300);
    assert_eq!(writes(&out), vec![2000], "min(stored, cap)");
    assert_eq!(
        control(&core).profile("a").unwrap().fixed,
        Some(2300),
        "kept"
    );
    let out = read(&mut core, 2000);
    assert!(control(&core).attention.is_none(), "no pause");
    assert!(writes(&out).is_empty());
    assert_eq!(core.flow_cal_view().read_back, Some(2000));
    let view = core.flow_cal_view();
    let a = view.profiles.iter().find(|p| p.profile_id == "a").unwrap();
    assert!(a.above_cap && a.unusually_high);
    assert_eq!(a.write, Some(2000));
}

#[test]
fn every_write_is_the_exact_thousandths() {
    let mut core = auto_hub(1352, 1000);
    for (m, raw) in [(1.12_f32, 1120), (0.29, 500), (1.005, 1005), (2.0, 2000)] {
        let out = core.flow_cal_set_fixed("a", Some(m), 2_000);
        assert_eq!(writes(&out), vec![raw], "{m}");
        read(&mut core, raw);
    }
    let out = core.flow_cal_set_fixed("a", Some(f32::NAN), 2_000);
    assert!(writes(&out).is_empty());
}

// ---- Hands-off, ledger, remote, machine -------------------------------------

#[test]
fn auto_off_and_no_fixed_value_writes_nothing_on_its_own() {
    let mut core = hub(1352, 1000);
    for id in ["b", "a", "c"] {
        let out = activate(&mut core, id);
        assert!(writes(&out).is_empty(), "activation of {id}");
    }
    // A foreign value on the register is no concern of a hands-off machine.
    let out = read(&mut core, 1730);
    assert!(writes(&out).is_empty());
    core.reset();
    let out = connect(&mut core, 1352, 1400);
    assert!(writes(&out).is_empty(), "connect");
    assert!(
        core.flow_calibration()
            .control(SERIAL)
            .is_none_or(|c| c.attention.is_none() && !c.managed())
    );
    // Turning Auto off again leaves it hands-off; the DE1 holds the
    // machine default already, so nothing goes out.
    let mut core = auto_hub(1352, 1000);
    let out = core.flow_cal_set_switch(false, 3_000);
    assert!(writes(&out).is_empty(), "{out:?}");
    for id in ["b", "a"] {
        assert!(writes(&activate(&mut core, id)).is_empty());
    }
}

#[test]
fn turning_auto_off_writes_the_machine_default_once() {
    let mut core = auto_hub(1352, 1000);
    core.flow_cal_set_fixed("a", Some(1.5), 2_000);
    read(&mut core, 1500);
    // Off with a Fixed profile active: still managed; the Fixed value stays.
    assert!(writes(&core.flow_cal_set_switch(false, 3_000)).is_empty());
    // Clearing the last Fixed value leaves the machine hands-off: its
    // default goes back once.
    let out = core.flow_cal_set_fixed("a", None, 4_000);
    assert_eq!(writes(&out), vec![1000]);
    assert!(!control(&core).managed());
    assert!(writes(&activate(&mut core, "b")).is_empty());
}

#[test]
fn a_missing_or_corrupt_ledger_never_writes() {
    // Never seeded.
    let mut core = CremaCore::new();
    activate(&mut core, "a");
    let out = connect(&mut core, 1352, 1000);
    assert!(writes(&out).is_empty());
    for out in [
        core.flow_cal_set_switch(true, 1),
        core.flow_cal_set_fixed("a", Some(1.5), 1),
        core.flow_cal_relearn("a", 1),
        core.flow_cal_undo(Some("a"), 1),
        core.flow_cal_resolve_attention(false, 1),
    ] {
        assert!(writes(&out).is_empty() && !changed(&out), "{out:?}");
    }
    assert_eq!(core.flow_cal_view().machine, FlowCalMachine::NoLedger);
    assert!(writes(&activate(&mut core, "b")).is_empty());
    // A blob that doesn't parse: the same, even after it was managed.
    let mut managed = auto_hub(1352, 1000);
    managed.flow_cal_set_fixed("a", Some(1.5), 2);
    let blob = managed.flow_calibration_json();
    let mut corrupt = CremaCore::new();
    let truncated = &blob[..blob.len() / 2];
    assert!(matches!(
        corrupt.load_flow_calibration_json(Some(truncated)),
        SawModelLoad::Corrupt { .. }
    ));
    activate(&mut corrupt, "a");
    assert!(writes(&connect(&mut corrupt, 1352, 1000)).is_empty());
    assert!(writes(&corrupt.flow_cal_set_fixed("a", Some(1.7), 3)).is_empty());
    assert!(writes(&activate(&mut corrupt, "b")).is_empty());
    // A good blob restores the managed machine.
    let mut restored = CremaCore::new();
    assert_eq!(
        restored.load_flow_calibration_json(Some(&blob)),
        SawModelLoad::Loaded
    );
    activate(&mut restored, "a");
    let out = connect(&mut restored, 1352, 1500);
    assert!(writes(&out).is_empty(), "the DE1 holds a's value");
    assert!(control(&restored).attention.is_none());
}

#[test]
fn a_remote_never_writes() {
    let mut core = auto_hub(1352, 1000);
    core.read_only = true;
    for out in [
        core.flow_cal_set_switch(false, 1),
        core.flow_cal_set_fixed("a", Some(1.5), 1),
        core.set_calibration_flow_multiplier(1.2),
        core.write_mmr(MmrRegister::CalibrationFlowMultiplier, 1200, 4),
        activate(&mut core, "b"),
    ] {
        assert!(writes(&out).is_empty(), "{out:?}");
    }
    assert!(core.flow_cal_view().remote);
}

#[test]
fn bengle_and_no_serial_are_never_calibrated() {
    let bengle = (0..=u32::MAX >> 16)
        .find(|m| de1_protocol::is_bengle_model(*m))
        .expect("a Bengle model");
    for (model, serial, want) in [
        (bengle, SERIAL, FlowCalMachine::Bengle),
        (2, 0, FlowCalMachine::NoSerial),
    ] {
        let mut core = CremaCore::new();
        core.load_flow_calibration_json(None);
        activate(&mut core, "a");
        core.on_notification(Source::De1State, &[2, 0], 1);
        mmr(&mut core, MmrRegister::FirmwareVersion, 1352, 2);
        mmr(&mut core, MmrRegister::MachineModel, model, 2);
        mmr(&mut core, MmrRegister::SerialNumber, serial, 2);
        mmr(&mut core, MmrRegister::CalibrationFlowMultiplier, 1000, 2);
        assert_eq!(core.flow_cal_view().machine, want);
        let out = core.flow_cal_set_switch(true, 1);
        assert!(writes(&out).is_empty() && !changed(&out));
        assert!(writes(&core.flow_cal_set_fixed("a", Some(1.5), 1)).is_empty());
    }
}

// ---- When it writes ----------------------------------------------------------

#[test]
fn first_arming_adopts_and_writes_nothing() {
    let mut core = hub(1352, 1280);
    let out = core.flow_cal_set_switch(true, 1_000);
    assert!(writes(&out).is_empty());
    assert!(changed(&out));
    let c = control(&core);
    assert_eq!(c.machine_default, Some(1280), "a hand-set ×1.28 stays");
    assert_eq!(c.history.last().unwrap().source, FlowCalSource::Adopted);
    assert_eq!(c.profile("a").unwrap().auto_value, Some(1280));
    // Armed before the DE1 is identified: the connect adopts and writes
    // nothing.
    let mut core = CremaCore::new();
    core.load_flow_calibration_json(None);
    activate(&mut core, "a");
    core.on_notification(Source::De1State, &[2, 0], 1);
    mmr(&mut core, MmrRegister::FirmwareVersion, 1352, 2);
    mmr(&mut core, MmrRegister::MachineModel, 2, 2);
    mmr(&mut core, MmrRegister::SerialNumber, SERIAL, 2);
    let out = core.flow_cal_set_switch(true, 1_000);
    assert!(writes(&out).is_empty());
    let out = read(&mut core, 1310);
    assert!(writes(&out).is_empty());
    assert_eq!(control(&core).machine_default, Some(1310));
}

#[test]
fn a_profile_activation_writes_its_value() {
    let mut core = auto_hub(1352, 1000);
    core.flow_cal_set_fixed("b", Some(1.4), 1_000);
    let out = activate(&mut core, "b");
    assert_eq!(writes(&out), vec![1400]);
    assert!(changed(&out));
    read(&mut core, 1400);
    assert_eq!(control(&core).last_verified_raw, Some(1400));
    // Back to a: its Auto value (the machine default it started at).
    assert_eq!(writes(&activate(&mut core, "a")), vec![1000]);
    read(&mut core, 1000);
    // The same profile again: nothing.
    assert!(writes(&activate(&mut core, "a")).is_empty());
    // A cleaning profile pours at the machine default: nothing to write.
    assert!(writes(&activate_as(&mut core, "clean", BeverageType::Cleaning)).is_empty());
}

#[test]
fn no_write_while_a_shot_or_flow_runs_or_a_flash_holds_the_link() {
    let mut core = auto_hub(1352, 1000);
    core.flow_cal_set_fixed("b", Some(1.4), 1_000);
    core.flow_cal_set_fixed("c", Some(1.6), 1_000);
    // Each busy state holds an activation's write until Idle.
    let busy: [[u8; 2]; 7] = [[4, 5], [5, 7], [6, 5], [4, 3], [3, 0], [0x0E, 0], [0x10, 0]];
    for (i, state) in busy.iter().enumerate() {
        core.on_notification(Source::De1State, state, 100);
        let id = ["b", "c"][i % 2];
        assert!(writes(&activate(&mut core, id)).is_empty(), "{state:?}");
        assert!(writes(&core.on_tick(200)).is_empty(), "tick in {state:?}");
        assert!(writes(&core.flow_cal_set_fixed("d", Some(1.7), 1)).is_empty());
        assert!(writes(&core.set_calibration_flow_multiplier(1.1)).is_empty());
        let mut out = core.on_notification(Source::De1State, &[2, 0], 300);
        // A shot's settle holds it a little longer.
        for t in (400..6_000).step_by(500) {
            if !writes(&out).is_empty() {
                break;
            }
            out = core.on_tick(t);
            let _ = core.take_stored_shot(ShotCaptureContext::default());
        }
        let expected = core.flow_cal_desired_raw(SERIAL);
        assert_eq!(writes(&out).first().copied(), expected, "{state:?}");
        read(&mut core, expected.unwrap());
    }
    // Sleep is quiet.
    core.on_notification(Source::De1State, &[0, 0], 400);
    let out = activate(&mut core, "d");
    assert_eq!(writes(&out), vec![1700]);
    read(&mut core, 1700);
    // A running firmware flash holds every write.
    let (flash, _) = crate::firmware_flash::tests::synthetic_flash(8, 100);
    core.firmware_flash = Some(flash);
    core.on_notification(Source::De1State, &[2, 0], 500);
    assert!(writes(&activate(&mut core, "b")).is_empty());
    assert!(writes(&core.flow_cal_set_fixed("b", Some(1.9), 1)).is_empty());
    assert!(writes(&core.on_tick(600)).is_empty());
}

// ---- Races --------------------------------------------------------------------

#[test]
fn a_to_b_switch_with_a_unconfirmed() {
    let mut core = auto_hub(1352, 1000);
    core.flow_cal_set_fixed("b", Some(1.4), 1);
    core.flow_cal_set_fixed("c", Some(1.6), 1);
    assert_eq!(writes(&activate(&mut core, "b")), vec![1400]);
    // C before B's read-back: C supersedes.
    assert_eq!(writes(&activate(&mut core, "c")), vec![1600]);
    // B's read-back is stale: not credited, no attention.
    let out = read(&mut core, 1400);
    assert!(writes(&out).is_empty());
    assert!(control(&core).attention.is_none());
    assert_eq!(core.flow_cal_view().read_back, None, "unconfirmed");
    assert_eq!(control(&core).last_verified_raw, Some(1000));
    // C's confirms it.
    read(&mut core, 1600);
    assert_eq!(control(&core).last_verified_raw, Some(1600));
    assert_eq!(core.flow_cal_view().read_back, Some(1600));
    assert!(control(&core).in_flight.is_empty());
    // Five rapid switches end on the last profile's value.
    let mut sent = Vec::new();
    for id in ["a", "b", "c", "a", "b"] {
        sent.extend(writes(&activate(&mut core, id)));
    }
    assert_eq!(sent, vec![1000, 1400, 1600, 1000, 1400]);
    for raw in [1000, 1400, 1600, 1000] {
        read(&mut core, raw);
        assert!(control(&core).attention.is_none());
        assert_eq!(core.flow_cal_view().read_back, None);
    }
    read(&mut core, 1400);
    assert_eq!(control(&core).last_verified_raw, Some(1400));
    assert_eq!(core.flow_cal_view().read_back, Some(1400));
}

#[test]
fn ghc_start_between_write_and_read_back_nulls_c_shot() {
    let mut core = auto_hub(1352, 1000);
    core.flow_cal_set_fixed("b", Some(1.4), 1);
    assert_eq!(writes(&activate(&mut core, "b")), vec![1400]);
    start_shot(&mut core, 1_000);
    assert_eq!(
        core.flow_cal_shot_multiplier(),
        None,
        "unconfirmed at start"
    );
    // The read-back lands mid-shot: the shot stays unknown.
    read(&mut core, 1400);
    assert_eq!(core.flow_cal_shot_multiplier(), None);
    assert_eq!(core.flow_cal_view().shot_multiplier, None);
    // Confirmed before the next start: known.
    core.on_notification(Source::De1State, &[2, 0], 40_000);
    for t in (40_100..50_000).step_by(500) {
        core.on_tick(t);
    }
    let _ = core.take_stored_shot(ShotCaptureContext::default());
    start_shot(&mut core, 60_000);
    assert_eq!(core.flow_cal_shot_multiplier(), Some(1400));
}

#[test]
fn a_wanted_write_held_at_shot_start_nulls_c_shot() {
    let mut core = auto_hub(1352, 1000);
    core.flow_cal_set_fixed("b", Some(1.4), 1);
    // The profile changes while steam runs; the shot starts right after.
    core.on_notification(Source::De1State, &[5, 7], 100);
    assert!(writes(&activate(&mut core, "b")).is_empty());
    core.on_notification(Source::De1State, &[4, 5], 200);
    assert!(core.flow_cal_shot_running());
    assert_eq!(core.flow_cal_shot_multiplier(), None);
}

#[test]
fn write_landing_mid_shot() {
    // Crema never sends one during a shot; one that lands anyway still
    // nulls the shot's multiplier.
    let mut core = auto_hub(1352, 1000);
    start_shot(&mut core, 1_000);
    assert_eq!(core.flow_cal_shot_multiplier(), Some(1000));
    core.flow_cal_written();
    assert_eq!(core.flow_cal_shot_multiplier(), None);
    // A user's write asked for mid-shot waits, and the shot keeps its value.
    let mut core = auto_hub(1352, 1000);
    start_shot(&mut core, 1_000);
    assert!(writes(&core.flow_cal_set_fixed("a", Some(1.3), 1)).is_empty());
    assert!(writes(&core.set_calibration_flow_multiplier(1.2)).is_empty());
    assert_eq!(core.flow_cal_shot_multiplier(), Some(1000));
}

#[test]
fn disconnect_mid_write_resolves_on_connect() {
    // The write landed but its read-back didn't: the connect reads it.
    let mut core = auto_hub(1352, 1000);
    core.flow_cal_set_fixed("b", Some(1.4), 1);
    assert_eq!(writes(&activate(&mut core, "b")), vec![1400]);
    let blob = core.flow_calibration_json();
    core.reset();
    let out = connect(&mut core, 1352, 1400);
    assert!(writes(&out).is_empty(), "it holds b's value");
    assert!(control(&core).attention.is_none());
    assert_eq!(control(&core).last_verified_raw, Some(1400));
    // The app was killed mid-write: a fresh core from the persisted blob
    // resolves it the same way.
    let mut fresh = CremaCore::new();
    fresh.load_flow_calibration_json(Some(&blob));
    activate(&mut fresh, "b");
    assert!(writes(&connect(&mut fresh, 1352, 1400)).is_empty());
    assert!(control(&fresh).attention.is_none());
    // It didn't land: the old value is Crema's own; b's goes out again.
    let mut fresh = CremaCore::new();
    fresh.load_flow_calibration_json(Some(&blob));
    activate(&mut fresh, "b");
    assert_eq!(writes(&connect(&mut fresh, 1352, 1000)), vec![1400]);
}

#[test]
fn outside_change_on_connect_is_not_overwritten() {
    let mut core = auto_hub(1352, 1000);
    core.reset();
    let out = connect(&mut core, 1352, 2000);
    assert!(writes(&out).is_empty());
    assert!(changed(&out));
    let view = core.flow_cal_view();
    let att = view.attention.clone().expect("attention");
    assert_eq!((att.reads, att.expects), (2000, Some(1000)));
    assert_eq!(att.profile_id.as_deref(), Some("a"));
    let a = view.profiles.iter().find(|p| p.profile_id == "a").unwrap();
    assert_eq!(
        a.status,
        FlowCalStatus::Attention {
            reads: 2000,
            expects: Some(1000)
        }
    );
    // Nothing is written on its own while it waits.
    core.flow_cal_set_fixed("b", Some(1.4), 1);
    assert!(writes(&activate(&mut core, "b")).is_empty());
    assert!(writes(&activate(&mut core, "a")).is_empty());
    // Use ×1.00: Crema's value goes back.
    let out = core.flow_cal_resolve_attention(false, 2);
    assert_eq!(writes(&out), vec![1000]);
    read(&mut core, 1000);
    // Keep: the DE1's value becomes a's Auto value, nothing written.
    core.reset();
    connect(&mut core, 1352, 1730);
    let out = core.flow_cal_resolve_attention(true, 3);
    assert!(writes(&out).is_empty());
    let a = control(&core).profile("a").unwrap();
    assert_eq!(a.auto_value, Some(1730));
    assert_eq!(a.history.last().unwrap().source, FlowCalSource::Kept);
}

#[test]
fn a_foreign_read_back_in_a_session_pauses_writes() {
    let mut core = auto_hub(1352, 1000);
    core.flow_cal_set_fixed("b", Some(1.4), 1);
    let out = read(&mut core, 1230);
    assert!(changed(&out));
    assert!(control(&core).attention.is_some());
    assert!(writes(&activate(&mut core, "b")).is_empty());
}

#[test]
fn firmware_change_clears_batches_keeps_values() {
    let mut core = auto_hub(1352, 1000);
    batch(&mut core, "a", 1.0, 1.12, 1352, "s");
    let out = core.on_tick(100);
    assert_eq!(writes(&out), vec![1120], "a's new value goes out at once");
    assert!(changed(&out));
    read(&mut core, 1120);
    // Three more rows, then new firmware.
    for i in 0..3 {
        core.flow_cal
            .state
            .append(SERIAL, row(&format!("t{i}"), "a", 1.12, 1.3, 1352));
    }
    assert_eq!(core.flow_calibration().pending_batch(SERIAL, "a").rows, 3);
    core.reset();
    connect(&mut core, 1360, 1120);
    core.flow_cal
        .state
        .append(SERIAL, row("u0", "a", 1.12, 1.3, 1360));
    assert_eq!(
        core.flow_calibration().pending_batch(SERIAL, "a").rows,
        1,
        "the old build's rows left the batch"
    );
    assert_eq!(control(&core).profile("a").unwrap().auto_value, Some(1120));
    assert!(writes(&core.on_tick(200)).is_empty());
}

#[test]
fn a_batch_for_an_inactive_profile_waits_for_its_activation() {
    let mut core = auto_hub(1352, 1000);
    activate(&mut core, "b");
    batch(&mut core, "a", 1.0, 1.2, 1352, "s");
    assert!(writes(&core.on_tick(100)).is_empty());
    assert_eq!(control(&core).profile("a").unwrap().auto_value, Some(1200));
    assert_eq!(writes(&activate(&mut core, "a")), vec![1200]);
}

#[test]
fn switch_off_suggests_and_turn_on_applies_the_waiting_batch() {
    let mut core = hub(1352, 1000);
    batch(&mut core, "a", 1.0, 1.12, 1352, "s");
    let out = core.on_tick(100);
    assert!(writes(&out).is_empty(), "observe only");
    assert!(changed(&out), "the card is new state to persist");
    let view = core.flow_cal_view();
    let a = view.profiles.iter().find(|p| p.profile_id == "a").unwrap();
    assert_eq!(a.status, FlowCalStatus::Suggests { value: 1120 });
    assert_eq!(a.card_shot_id.as_deref(), Some("s4"));
    // Turn on: first arming adopts, then the waiting batch applies.
    let out = core.flow_cal_set_switch(true, 1_000);
    assert_eq!(writes(&out), vec![1120]);
    assert_eq!(control(&core).machine_default, Some(1000));
}

/// #865: a suggestion a recipe's own shot makes waits for the run to end;
/// one that was there before stays.
#[test]
fn a_suggestion_waits_for_the_recipe_to_end() {
    let mut core = hub(1352, 1000);
    batch(&mut core, "a", 1.0, 1.12, 1352, "s");
    let suggested = |core: &CremaCore, id: &str| {
        let view = core.flow_cal_view();
        let p = view.profiles.iter().find(|p| p.profile_id == id);
        p.is_some_and(|p| {
            p.suggestion.is_some() && matches!(p.status, FlowCalStatus::Suggests { .. })
        })
    };
    let recipe = r#"{
        "id": "recipe:test", "name": "Test V60", "method": "pourover",
        "doseG": 15.0, "waterG": 250.0,
        "steps": [{"kind": "wait", "durationS": 30, "advance": "manual"}],
        "favourite": false, "createdAt": 0, "updatedAt": 0
    }"#;
    core.arm_hand_brew(recipe);
    core.tap_hand_brew(de1_domain::RunActionKind::Start, 3_000);
    batch(&mut core, "b", 1.0, 1.12, 1352, "t");
    activate(&mut core, "b");
    assert!(suggested(&core, "a"), "it was there before the run");
    assert!(!suggested(&core, "b"));
    let _ = core.on_tick(4_000);
    core.tap_hand_brew(de1_domain::RunActionKind::End, 5_000);
    assert!(suggested(&core, "b"));
    assert!(
        changed(&core.on_tick(6_000)),
        "the shells read the view again"
    );
    assert!(!changed(&core.on_tick(7_000)));
}

#[test]
fn seed_is_the_median_of_two_learned_espresso_profiles() {
    let mut core = auto_hub(1352, 1000);
    activate(&mut core, "x");
    batch(&mut core, "x", 1.0, 1.1, 1352, "x");
    activate(&mut core, "y");
    batch(&mut core, "y", 1.0, 1.3, 1352, "y");
    let out = activate(&mut core, "new");
    assert_eq!(writes(&out), vec![1200]);
    assert_eq!(
        control(&core).profile("new").unwrap().auto_value,
        Some(1200)
    );
}

#[test]
fn relearn_and_undo_write_at_once_when_idle() {
    let mut core = auto_hub(1352, 1000);
    batch(&mut core, "a", 1.0, 1.25, 1352, "s");
    assert_eq!(writes(&core.on_tick(100)), vec![1250]);
    read(&mut core, 1250);
    let out = core.flow_cal_relearn("a", 2);
    assert_eq!(writes(&out), vec![1000]);
    read(&mut core, 1000);
    assert_eq!(core.flow_calibration().pending_batch(SERIAL, "a").rows, 0);
    let out = core.flow_cal_undo(Some("a"), 3);
    assert_eq!(writes(&out), vec![1250]);
    read(&mut core, 1250);
    // Busy: the next undo waits for Idle.
    core.on_notification(Source::De1State, &[5, 7], 400);
    assert!(writes(&core.flow_cal_undo(Some("a"), 4)).is_empty());
    assert_eq!(
        writes(&core.on_notification(Source::De1State, &[2, 0], 500)),
        vec![1000]
    );
}

#[test]
fn the_view_reports_modes_and_rows() {
    let mut core = auto_hub(1337, 1000);
    core.flow_cal_set_fixed("b", Some(2.0), 1);
    let view = core.flow_cal_view();
    assert_eq!(view.machine, FlowCalMachine::Ready);
    assert!(view.switch_on && view.managed);
    assert_eq!(
        (view.cap, view.fixed_min, view.fixed_max),
        (3000, 500, 2700)
    );
    assert_eq!(view.default_min, 350);
    let a = view.profiles.iter().find(|p| p.profile_id == "a").unwrap();
    assert_eq!(a.mode, FlowCalMode::Auto);
    assert_eq!(a.status, FlowCalStatus::Learning { shots: 0 });
    let b = view.profiles.iter().find(|p| p.profile_id == "b").unwrap();
    assert_eq!(
        (b.mode, b.value, b.unusually_high),
        (FlowCalMode::Fixed, Some(2000), true)
    );
    let json = core.flow_cal_view_json();
    assert!(json.contains("\"switchOn\":true"), "{json}");
    // Applying while the write waits.
    core.on_notification(Source::De1State, &[5, 7], 100);
    activate(&mut core, "b");
    let view = core.flow_cal_view();
    let b = view.profiles.iter().find(|p| p.profile_id == "b").unwrap();
    assert_eq!(
        b.status,
        FlowCalStatus::Applying {
            from: Some(1000),
            to: 2000
        }
    );
}

#[test]
fn profile_exports_carry_no_calibration() {
    let mut core = auto_hub(1352, 1000);
    core.flow_cal_set_fixed("a", Some(1.5), 1);
    let exported = serde_json::to_string(&profile("a", BeverageType::Espresso)).unwrap();
    assert!(!exported.to_lowercase().contains("flowcal"));
    assert!(!exported.contains("1500"));
}

// ---- Properties -------------------------------------------------------------

/// A small deterministic generator (this crate has no `proptest`).
struct Lcg(u64);

impl Lcg {
    fn next(&mut self, n: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % n
    }
}

/// Random runs of states, activations, read-backs, reconnects, firmware
/// builds and user actions. After every step:
/// - every write is within the firmware's cap and 0.35 (or a value the
///   register read: adopted or kept), and only while the link is up, its
///   state heard, Idle or Sleep, no shot or flow running and no state
///   request outstanding;
/// - a step that isn't a user action writes nothing on a machine that was
///   hands-off before it (but a user's write that waited for it);
/// - every write is followed by its read-back ([`writes`]).
#[test]
fn writes_hold_their_invariants_over_random_runs() {
    const STATES: [[u8; 2]; 8] = [
        [2, 0],
        [0, 0],
        [4, 5],
        [5, 7],
        [6, 5],
        [4, 3],
        [0x0F, 0],
        [3, 0],
    ];
    let mut total = 0;
    for seed in 0..300_u64 {
        let mut g = Lcg(seed);
        let mut build = [1336, 1337, 1352][g.next(3) as usize];
        let mut core = hub(build, 1000);
        core.set_ghc_info_for_test(Some(0));
        let mut last_written: Option<u32> = None;
        // Values the register read: an adopted or kept value below 0.35 is
        // the user's own and may be written back (§2.2).
        let mut seen: Vec<u32> = vec![1000];
        // A flow request the core wrote that no report has answered yet.
        let mut requested = false;
        for step in 0..120 {
            let hands_off_before = core
                .flow_calibration()
                .control(SERIAL)
                .is_none_or(|c| !c.managed());
            // A user's write that waited for the machine to go quiet.
            let user_waiting = core.flow_cal.manual.is_some();
            let op = g.next(17);
            let (out, user) = match op {
                14 => {
                    requested = false;
                    (core.de1_link_lost(), false)
                }
                15 => {
                    let state = [
                        MachineState::Steam,
                        MachineState::HotWater,
                        MachineState::Espresso,
                        MachineState::HotWaterRinse,
                    ][g.next(4) as usize];
                    let out = core.request_machine_state(state);
                    requested |= out.commands.iter().any(|c| {
                        matches!(
                            c,
                            Command::WriteCharacteristic {
                                target: WriteTarget::De1RequestedState,
                                data,
                                ..
                            } if !matches!(data.first(), Some(0 | 2))
                        )
                    });
                    (out, true)
                }
                16 => {
                    let reg = last_written.unwrap_or(1000);
                    seen.push(reg);
                    (connect(&mut core, build, reg), false)
                }
                0..=2 => {
                    let state = STATES[g.next(8) as usize];
                    requested &= matches!(state[0], 0 | 2);
                    (core.on_notification(Source::De1State, &state, 100), false)
                }
                3 | 4 => {
                    let id = ["a", "b", "c", "f"][g.next(4) as usize];
                    let bev = if id == "f" {
                        BeverageType::Pourover
                    } else {
                        BeverageType::Espresso
                    };
                    (activate_as(&mut core, id, bev), false)
                }
                5 => {
                    // The DE1 answers the newest write, or something else.
                    let raw = if g.next(4) == 0 {
                        100 + g.next(2900) as u32
                    } else {
                        last_written.unwrap_or(1000)
                    };
                    seen.push(raw);
                    (read(&mut core, raw), false)
                }
                6 => (core.on_tick(1_000 + step), false),
                7 => {
                    if g.next(3) == 0 {
                        build = [1336, 1337, 1352][g.next(3) as usize];
                    }
                    core.reset();
                    requested = false;
                    let reg = last_written.unwrap_or(1000);
                    seen.push(reg);
                    (connect(&mut core, build, reg), false)
                }
                8 => (core.flow_cal_set_switch(g.next(2) == 0, 1), true),
                9 => {
                    let id = ["a", "b", "c"][g.next(3) as usize];
                    let v = (g.next(4000) as f32) / 1000.0;
                    let v = (g.next(4) != 0).then_some(v);
                    (core.flow_cal_set_fixed(id, v, 1), true)
                }
                10 => (
                    core.flow_cal_set_machine_default(g.next(4000) as f32 / 1000.0, 1),
                    true,
                ),
                11 => {
                    let id = ["a", "b", "c"][g.next(3) as usize];
                    let out = if g.next(2) == 0 {
                        core.flow_cal_undo(Some(id), 1)
                    } else {
                        core.flow_cal_relearn(id, 1)
                    };
                    (out, true)
                }
                12 => (core.flow_cal_resolve_attention(g.next(2) == 0, 1), true),
                _ => (
                    core.set_calibration_flow_multiplier(g.next(4000) as f32 / 1000.0),
                    true,
                ),
            };
            let written = writes(&out);
            if written.is_empty() {
                continue;
            }
            total += written.len();
            // A request step's own output holds only the request.
            assert!(
                !user
                    || !out.commands.iter().any(|c| matches!(
                        c,
                        Command::WriteCharacteristic {
                            target: WriteTarget::De1RequestedState,
                            ..
                        }
                    )),
                "seed {seed} step {step}: a write beside a state request"
            );
            assert!(
                core.link.state_seen,
                "seed {seed} step {step}: wrote {written:?} with no link state heard"
            );
            assert!(
                !requested,
                "seed {seed} step {step} (op {op}): wrote with a state request outstanding"
            );
            let state = core.last_state.map(|s| s.state);
            assert!(
                matches!(state, Some(MachineState::Idle | MachineState::Sleep)),
                "seed {seed} step {step}: wrote {written:?} in {state:?}"
            );
            assert!(
                core.session.is_none()
                    && !core.monitor.is_shot_in_progress()
                    && core.post_shot_settle.is_none(),
                "seed {seed} step {step}: wrote during a flow"
            );
            let cap = de1_domain::flow_cal_control::fw_cap_milli(Some(build));
            for w in &written {
                assert!(
                    *w <= cap && (*w >= 350 || seen.contains(w)),
                    "seed {seed} step {step}: {w} outside 350..={cap} and never read"
                );
            }
            assert!(
                user || user_waiting || !hands_off_before,
                "seed {seed} step {step}: a hands-off machine wrote {written:?} on its own"
            );
            last_written = written.last().copied();
        }
    }
    assert!(total > 1_000, "the runs wrote ({total})");
}

#[test]
fn a_ledger_seeded_after_the_connect_checks_before_writing() {
    let mut managed = auto_hub(1352, 1000);
    managed.flow_cal_set_fixed("b", Some(1.4), 1);
    let blob = managed.flow_calibration_json();
    // Connected first, seeded later (a restore): the next input runs the
    // connect check on the read it has, and only then writes.
    let mut core = CremaCore::new();
    activate(&mut core, "b");
    assert!(writes(&connect(&mut core, 1352, 1000)).is_empty());
    core.load_flow_calibration_json(Some(&blob));
    // A fresh read of the register first, once.
    let out = core.on_tick(100);
    assert!(writes(&out).is_empty());
    assert_eq!(register_reads(&out), 1);
    assert_eq!(register_reads(&core.on_tick(200)), 0);
    let out = read(&mut core, 1000);
    assert_eq!(writes(&out), vec![1400]);
    // The same with a register Crema never wrote: attention, no write.
    let mut core = CremaCore::new();
    activate(&mut core, "b");
    connect(&mut core, 1352, 1900);
    core.load_flow_calibration_json(Some(&blob));
    core.on_tick(100);
    assert!(writes(&read(&mut core, 1900)).is_empty());
    assert!(control(&core).attention.is_some());
}

/// Ack every profile write in `out`, then tick past the settle.
fn ack_uploads(core: &mut CremaCore, out: &CoreOutput, t: u64) -> CoreOutput {
    let mut all = CoreOutput::default();
    for c in &out.commands {
        if let Command::WriteCharacteristic { target, data, .. } = c {
            let source = match target {
                WriteTarget::De1ProfileHeader => Source::De1HeaderAck,
                WriteTarget::De1ProfileFrame => Source::De1FrameAck,
                _ => continue,
            };
            let o = core.on_notification(source, data, t);
            all.commands.extend(o.commands);
            all.events.extend(o.events);
        }
    }
    all
}

fn uploads(out: &CoreOutput) -> bool {
    out.commands.iter().any(|c| {
        matches!(
            c,
            Command::WriteCharacteristic {
                target: WriteTarget::De1ProfileHeader | WriteTarget::De1ProfileFrame,
                ..
            }
        )
    })
}

#[test]
fn a_profile_activation_writes_after_its_upload() {
    let mut core = auto_hub(1352, 1000);
    core.flow_cal_set_fixed("b", Some(1.4), 1);
    // The link settles and uploads a.
    let out = core.connect_sweep(&de1_domain::ConnectSweepSettings::default(), 1_000);
    assert!(uploads(&out), "{out:?}");
    ack_uploads(&mut core, &out, 1_100);
    assert!(core.profile_sync_status().holds_desired());
    // b: nothing during the settle or the upload, the write right after.
    let out = activate(&mut core, "b");
    assert!(writes(&out).is_empty(), "waits for the upload");
    let out = core.on_tick(2_000);
    assert!(uploads(&out));
    assert!(writes(&out).is_empty(), "not alongside the frames");
    let acked = ack_uploads(&mut core, &out, 2_100);
    assert_eq!(writes(&acked), vec![1400], "after the last ack");
}

#[test]
fn an_older_read_never_confirms_a_write() {
    let mut core = auto_hub(1352, 1000);
    core.flow_cal_set_fixed("b", Some(1.4), 1);
    assert_eq!(writes(&activate(&mut core, "b")), vec![1400]);
    // The answer to a read sent before the write (a connect pass).
    read(&mut core, 1000);
    assert_eq!(core.flow_cal_view().read_back, None);
    assert!(core.flow_cal.issued.is_some(), "still waiting");
    assert_eq!(control(&core).last_verified_raw, Some(1000));
    start_shot(&mut core, 1_000);
    assert_eq!(core.flow_cal_shot_multiplier(), None);
    // A zero read is no multiplier.
    let mut core = hub(1352, 1000);
    read(&mut core, 0);
    assert_eq!(core.flow_cal_view().read_back, None);
}

#[test]
fn a_shot_start_running_holds_a_write() {
    let mut core = auto_hub(1352, 1000);
    core.set_ghc_info_for_test(Some(0));
    let p = profile("a", BeverageType::Espresso);
    let _ = core.start_shot(&p, &CupChanges::default(), Duration::from_millis(500));
    assert!(core.start_running());
    assert!(writes(&core.flow_cal_set_fixed("a", Some(1.3), 1)).is_empty());
    assert!(writes(&core.on_tick(600)).is_empty());
}

#[test]
fn a_remote_drops_a_write_that_was_waiting() {
    let mut core = hub(1352, 1000);
    core.on_notification(Source::De1State, &[5, 7], 100);
    assert!(writes(&core.set_calibration_flow_multiplier(1.2)).is_empty());
    core.read_only = true;
    core.on_tick(200);
    core.read_only = false;
    let out = core.on_notification(Source::De1State, &[2, 0], 300);
    assert!(writes(&out).is_empty(), "{out:?}");
}

#[test]
fn any_profile_upload_holds_a_write() {
    // An upload outside the sync (the cold-maintenance profile, a start's).
    let mut core = auto_hub(1352, 1000);
    let p = profile("x", BeverageType::Espresso);
    core.upload_crema_profile(&p, &CupChanges::default(), Duration::from_millis(100))
        .expect("an upload");
    assert!(core.profile_upload.is_some() || core.parked_upload.is_some());
    assert!(writes(&core.flow_cal_set_fixed("a", Some(1.3), 1)).is_empty());
    assert!(writes(&core.on_tick(200)).is_empty());
}

#[test]
fn an_unexpected_drop_writes_nothing_until_the_next_link_reports() {
    let mut core = auto_hub(1352, 1000);
    core.flow_cal_set_fixed("b", Some(1.5), 1);
    core.de1_link_lost();
    // No link: an activation and ticks send nothing.
    assert!(writes(&activate(&mut core, "b")).is_empty());
    assert!(writes(&core.on_tick(100)).is_empty());
    assert!(core.flow_cal_view().applying.is_none() || core.flow_cal.issued.is_none());
    // The next link's identity, before its first state report: nothing.
    let mut sent = Vec::new();
    for (reg, value) in [
        (MmrRegister::FirmwareVersion, 1352),
        (MmrRegister::MachineModel, 2),
        (MmrRegister::SerialNumber, SERIAL),
        (MmrRegister::CalibrationFlowMultiplier, 1000),
    ] {
        sent.extend(writes(&mmr(&mut core, reg, value, 200)));
    }
    sent.extend(writes(&core.on_tick(300)));
    assert!(sent.is_empty(), "{sent:?}");
    // Its first report: exactly one write.
    sent.extend(writes(&core.on_notification(
        Source::De1State,
        &[2, 0],
        400,
    )));
    sent.extend(writes(&core.on_tick(500)));
    assert_eq!(sent, vec![1500]);
}

#[test]
fn a_write_in_flight_at_a_drop_is_written_again_on_the_next_link() {
    let mut core = auto_hub(1352, 1000);
    core.flow_cal_set_fixed("b", Some(1.5), 1);
    assert_eq!(writes(&activate(&mut core, "b")), vec![1500]);
    core.de1_link_lost();
    assert!(core.flow_cal.issued.is_none(), "no wedge");
    // The write never landed: the register still reads Crema's 1.000.
    let out = connect(&mut core, 1352, 1000);
    assert_eq!(writes(&out), vec![1500]);
}

#[test]
fn the_cap_follows_the_build_read_on_this_link() {
    let mut core = auto_hub(1352, 1000);
    core.flow_cal_set_fixed("b", Some(2.3), 1);
    core.de1_link_lost();
    activate(&mut core, "b");
    // A reconnect whose build read hasn't landed: the narrow cap.
    core.on_notification(Source::De1State, &[2, 0], 100);
    mmr(&mut core, MmrRegister::MachineModel, 2, 100);
    mmr(&mut core, MmrRegister::SerialNumber, SERIAL, 100);
    let out = mmr(&mut core, MmrRegister::CalibrationFlowMultiplier, 1000, 100);
    assert_eq!(writes(&out), vec![2000]);
}

/// #1090: a reset keeps the core's clock, the shells' monotonic time. A
/// request made before the reset core's next input holds machine writes for
/// its whole hold from then: rebuilt at zero, the core stamped it from 0, and
/// on a clock past the hold it had lapsed by the next tick.
#[test]
fn a_request_after_a_reset_holds_from_the_shells_clock() {
    let mut core = CremaCore::new();
    let _ = core.on_tick(100_000);
    let _ = core.reset();
    let _ = core.request_machine_state(MachineState::Steam);
    let _ = core.on_tick(100_100);
    assert!(core.state_request_outstanding(), "the hold still runs");
}

#[test]
fn a_requested_flow_holds_the_write_until_the_machine_returns_to_idle() {
    for (state, report) in [
        (MachineState::Steam, [5_u8, 7_u8]),
        (MachineState::HotWater, [6, 5]),
        (MachineState::HotWaterRinse, [0x0F, 0]),
        (MachineState::Espresso, [4, 5]),
    ] {
        let mut core = auto_hub(1352, 1000);
        core.set_ghc_info_for_test(Some(0));
        batch(&mut core, "a", 1.0, 1.12, 1352, "s");
        let out = core.request_machine_state(state);
        assert!(writes(&out).is_empty(), "{state:?}");
        assert!(
            writes(&core.on_tick(100)).is_empty(),
            "{state:?}: before the report"
        );
        let out = core.on_notification(Source::De1State, &report, 200);
        assert!(writes(&out).is_empty(), "{state:?}: in the flow");
        let mut sent = writes(&core.on_notification(Source::De1State, &[2, 0], 30_000));
        for t in (30_100..40_000).step_by(500) {
            if !sent.is_empty() {
                break;
            }
            sent = writes(&core.on_tick(t));
            let _ = core.take_stored_shot(ShotCaptureContext::default());
        }
        assert_eq!(sent, vec![1120], "{state:?}: back at Idle");
    }
    // A request the machine ignores lapses, 10 s on.
    let mut core = auto_hub(1352, 1000);
    core.set_ghc_info_for_test(Some(0));
    batch(&mut core, "a", 1.0, 1.12, 1352, "s");
    core.request_machine_state(MachineState::Steam);
    let at = u64::try_from(core.clock.as_millis()).unwrap();
    assert!(writes(&core.on_tick(at + 9_999)).is_empty());
    assert_eq!(writes(&core.on_tick(at + 10_000)), vec![1120]);
    // review-739: on a machine that may be waiting for its group-head press
    // (group-head only, or the word unread) the hold lasts the whole press
    // wait, 60 s, so no write lands as the user presses. The same rule as the
    // wait (`request_hold`).
    for ghc in [Some(3), None] {
        let mut core = auto_hub(1352, 1000);
        core.set_ghc_info_for_test(ghc);
        batch(&mut core, "a", 1.0, 1.12, 1352, "s");
        core.request_machine_state(MachineState::Steam);
        let at = u64::try_from(core.clock.as_millis()).unwrap();
        for t in (at + 1_000..at + 60_000).step_by(1_000) {
            assert!(writes(&core.on_tick(t)).is_empty(), "{ghc:?} @ {}", t - at);
        }
        assert_eq!(writes(&core.on_tick(at + 60_000)), vec![1120], "{ghc:?}");
    }
    // The hold's length is the policy at the request: a read landing as
    // AppStart mid-wait doesn't cut it to 10 s (review-739).
    let mut core = auto_hub(1352, 1000);
    core.set_ghc_info_for_test(None);
    batch(&mut core, "a", 1.0, 1.12, 1352, "s");
    core.request_machine_state(MachineState::Steam);
    let at = u64::try_from(core.clock.as_millis()).unwrap();
    core.set_ghc_info_for_test(Some(0));
    for t in (at + 1_000..at + 60_000).step_by(1_000) {
        assert!(writes(&core.on_tick(t)).is_empty(), "@ {}", t - at);
    }
    assert_eq!(writes(&core.on_tick(at + 60_000)), vec![1120]);
    // Answered at once: the write goes at the next Idle, well inside 10 s.
    let mut core = auto_hub(1352, 1000);
    core.set_ghc_info_for_test(Some(0));
    batch(&mut core, "a", 1.0, 1.12, 1352, "s");
    core.request_machine_state(MachineState::Steam);
    assert!(writes(&core.on_notification(Source::De1State, &[5, 7], 300)).is_empty());
    assert_eq!(
        writes(&core.on_notification(Source::De1State, &[2, 0], 600)),
        vec![1120]
    );
    // Another flow than the one asked for (a group-head press) answers it
    // too: the machine left Idle.
    let mut core = auto_hub(1352, 1000);
    core.set_ghc_info_for_test(Some(0));
    batch(&mut core, "a", 1.0, 1.12, 1352, "s");
    core.request_machine_state(MachineState::Steam);
    assert!(writes(&core.on_notification(Source::De1State, &[6, 5], 300)).is_empty());
    assert_eq!(
        writes(&core.on_notification(Source::De1State, &[2, 0], 600)),
        vec![1120]
    );
    // A bounce: hot water asked for during steam. The Idle on the way and a
    // repeat of the steam answer nothing; the hot water does.
    let mut core = auto_hub(1352, 1000);
    core.set_ghc_info_for_test(Some(0));
    core.on_notification(Source::De1State, &[5, 7], 100);
    batch(&mut core, "a", 1.0, 1.12, 1352, "s");
    core.request_machine_state(MachineState::HotWater);
    assert!(writes(&core.on_notification(Source::De1State, &[5, 6], 200)).is_empty());
    assert!(writes(&core.on_notification(Source::De1State, &[2, 0], 300)).is_empty());
    assert!(writes(&core.on_notification(Source::De1State, &[6, 5], 400)).is_empty());
    assert_eq!(
        writes(&core.on_notification(Source::De1State, &[2, 0], 500)),
        vec![1120]
    );
}

#[test]
fn a_lost_read_back_is_read_again_and_a_failed_write_retried_once() {
    // A read sent before the write answers first: it reads again at once
    // (the machine is quiet) and confirms on that read.
    let mut core = auto_hub(1352, 1000);
    core.flow_cal_set_fixed("b", Some(1.4), 1);
    assert_eq!(writes(&activate(&mut core, "b")), vec![1400]);
    let out = read(&mut core, 1000);
    assert_eq!(register_reads(&out), 1, "read again");
    assert_eq!(core.flow_cal_view().read_back, None);
    read(&mut core, 1400);
    assert_eq!(core.flow_cal_view().read_back, Some(1400));
    assert!(core.flow_cal.issued.is_none());
    // Busy when the read-back goes missing: the second read waits for Idle.
    let mut core = auto_hub(1352, 1000);
    core.flow_cal_set_fixed("b", Some(1.4), 1);
    assert_eq!(writes(&activate(&mut core, "b")), vec![1400]);
    core.on_notification(Source::De1State, &[5, 7], 100);
    assert_eq!(register_reads(&read(&mut core, 1000)), 0);
    let out = core.on_notification(Source::De1State, &[2, 0], 200);
    assert_eq!(register_reads(&out), 1);
    // A write that fails: read again, then written once more.
    let mut core = auto_hub(1352, 1000);
    core.flow_cal_set_fixed("b", Some(1.4), 1);
    assert_eq!(writes(&activate(&mut core, "b")), vec![1400]);
    assert_eq!(register_reads(&read(&mut core, 1000)), 1);
    let out = read(&mut core, 1000);
    assert_eq!(writes(&out), vec![1400], "retried once");
    assert!(control(&core).attention.is_none());
    // It fails again: no more writes; the DE1's value is what it reads.
    assert_eq!(register_reads(&read(&mut core, 1000)), 1);
    let out = read(&mut core, 1000);
    assert!(writes(&out).is_empty());
    assert!(writes(&core.on_tick(300)).is_empty());
    assert_eq!(core.flow_cal_view().read_back, Some(1000));
    assert!(!core.flow_cal_unconfirmed());
    // A new trigger tries again.
    assert_eq!(writes(&activate(&mut core, "a")), Vec::<u32>::new());
    assert_eq!(writes(&activate(&mut core, "b")), vec![1400]);
}

/// A write and its retry both fail: b reads as not applied, with what the
/// DE1 holds. Fails the write twice from a fresh hub at 1.000.
fn not_applied_hub() -> CremaCore {
    let mut core = auto_hub(1352, 1000);
    core.flow_cal_set_fixed("b", Some(1.4), 1);
    assert_eq!(writes(&activate(&mut core, "b")), vec![1400]);
    read(&mut core, 1000);
    assert_eq!(writes(&read(&mut core, 1000)), vec![1400], "the retry");
    read(&mut core, 1000);
    let out = read(&mut core, 1000);
    assert!(writes(&out).is_empty());
    assert!(changed(&out));
    core
}

#[test]
fn a_write_whose_retry_fails_shows_not_applied_until_try_again() {
    let mut core = not_applied_hub();
    let view = core.flow_cal_view();
    let n = view.not_applied.clone().expect("not applied");
    assert_eq!(
        (n.profile_id.as_deref(), n.wanted, n.reads),
        (Some("b"), 1400, 1000)
    );
    let b = view.profiles.iter().find(|p| p.profile_id == "b").unwrap();
    assert_eq!(
        b.status,
        FlowCalStatus::NotApplied {
            wanted: 1400,
            reads: 1000
        }
    );
    // Nothing more on its own.
    assert!(writes(&core.on_tick(5_000)).is_empty());
    // Try again: the same write, once more, and it clears on success.
    let out = core.flow_cal_try_again();
    assert_eq!(writes(&out), vec![1400]);
    assert!(core.flow_cal_view().not_applied.is_none());
    read(&mut core, 1400);
    let b = core.flow_cal_view();
    let b = b.profiles.iter().find(|p| p.profile_id == "b").unwrap();
    assert_eq!(b.status, FlowCalStatus::Fixed);
    // Nothing to try again now.
    assert!(core.flow_cal_try_again().commands.is_empty());
}

#[test]
fn try_again_goes_through_the_same_gate() {
    // Busy: it waits for Idle.
    let mut core = not_applied_hub();
    core.on_notification(Source::De1State, &[5, 7], 6_000);
    assert!(writes(&core.flow_cal_try_again()).is_empty());
    assert_eq!(
        writes(&core.on_notification(Source::De1State, &[2, 0], 7_000)),
        vec![1400]
    );
    // A flow request outstanding: held until the machine answers it.
    let mut core = not_applied_hub();
    core.set_ghc_info_for_test(Some(0));
    core.request_machine_state(MachineState::Steam);
    assert!(writes(&core.flow_cal_try_again()).is_empty());
    assert!(writes(&core.on_tick(6_000)).is_empty());
    core.on_notification(Source::De1State, &[5, 7], 6_100);
    assert_eq!(
        writes(&core.on_notification(Source::De1State, &[2, 0], 6_200)),
        vec![1400]
    );
    // After a drop, nothing until the next link is heard; the drop also
    // forgets the failure (the next connect checks the register).
    let mut core = not_applied_hub();
    core.de1_link_lost();
    assert!(core.flow_cal_view().not_applied.is_none());
    assert!(writes(&core.flow_cal_try_again()).is_empty());
    // A remote never writes.
    let mut core = not_applied_hub();
    core.read_only = true;
    assert!(writes(&core.flow_cal_try_again()).is_empty());
    // An outside change waiting for the user holds it too.
    let mut core = not_applied_hub();
    read(&mut core, 1777);
    assert!(control(&core).attention.is_some());
    assert!(writes(&core.flow_cal_try_again()).is_empty());
}

#[test]
fn the_shot_note_is_read_only_and_works_with_no_machine() {
    let mut core = auto_hub(1352, 1000);
    batch(&mut core, "a", 1.0, 1.12, 1352, "s");
    let blob = core.flow_calibration_json();
    let note = core.flow_cal_shot_note("s2").expect("a note");
    assert_eq!((note.counted, note.position), (true, Some(3)));
    assert_eq!(core.flow_calibration_json(), blob, "nothing changed");
    let fresh = {
        let mut c = CremaCore::new();
        c.load_flow_calibration_json(Some(&blob));
        c
    };
    assert_eq!(
        fresh.flow_cal_shot_note("s4").and_then(|n| n.position),
        Some(5)
    );
    assert_eq!(fresh.flow_cal_shot_note_json("nope"), "null");
    assert!(
        fresh
            .flow_cal_shot_note_json("s0")
            .contains("\"position\":1")
    );
}

#[test]
fn the_view_carries_the_words_and_the_shot_line_reads_the_mode_now() {
    let mut core = auto_hub(1352, 1000);
    batch(&mut core, "a", 1.0, 1.12, 1352, "s");
    core.on_tick(100);
    // The line, in the profile's mode now: Auto on a connected machine.
    let last = core.flow_cal_shot_line("s4", Some("a")).suffix;
    assert_eq!(last, " auto · 5th of 5. Set {name:a} to ×1.12");
    assert_eq!(
        core.flow_cal_shot_line("s2", Some("a")).suffix,
        " auto · Counted toward calibration (3 of 5)"
    );
    assert_eq!(core.flow_cal_shot_line("s2", None).suffix, "");
    assert!(
        core.flow_cal_shot_line_json("nope", Some("a"))
            .contains("\"suffix\"")
    );
    core.flow_cal_set_fixed("a", Some(1.5), 1);
    read(&mut core, 1120);
    read(&mut core, 1500);
    assert_eq!(core.flow_cal_shot_line("s2", Some("a")).suffix, " fixed");
    // The view carries the words, filled for the active profile.
    let view = core.flow_cal_view();
    let copy = view.copy.as_ref().expect("machine words");
    assert_eq!(copy.left_choice, "Auto");
    assert_eq!(
        copy.footnote,
        "Belongs to this DE1. Not part of the profile."
    );
    let chip = copy.chip.as_ref().expect("a chip for a Fixed profile");
    assert!(chip.full.ends_with(" fixed"), "{chip:?}");
    let a = view.profiles.iter().find(|p| p.profile_id == "a").unwrap();
    let words = a.copy.as_ref().expect("profile words");
    assert_eq!(words.row, "Fixed");
    assert_eq!(
        words.fixed_toast.as_deref(),
        Some("{name:a} fixed at ×1.50")
    );
}

#[test]
fn a_new_fixed_value_the_machine_holds_clears_not_applied() {
    // (a) b's Fixed set to the value the DE1 reads: nothing to write, and the
    // failed 1.40 no longer describes anything.
    let mut core = not_applied_hub();
    let out = core.flow_cal_set_fixed("b", Some(1.0), 10);
    assert!(writes(&out).is_empty());
    let view = core.flow_cal_view();
    assert!(view.not_applied.is_none());
    let b = view.profiles.iter().find(|p| p.profile_id == "b").unwrap();
    assert_eq!(b.status, FlowCalStatus::Fixed);
    assert!(view.copy.unwrap().not_applied.is_none());
}

#[test]
fn an_outside_change_kept_clears_not_applied() {
    // (b) The DE1 moves to 1.777 on its own; the user keeps it.
    let mut core = not_applied_hub();
    let out = read(&mut core, 1777);
    assert!(changed(&out));
    assert!(
        core.flow_cal_view().not_applied.is_none(),
        "a read that differs clears it"
    );
    assert!(control(&core).attention.is_some());
    core.flow_cal_resolve_attention(true, 10);
    let view = core.flow_cal_view();
    assert!(view.not_applied.is_none());
    let b = view.profiles.iter().find(|p| p.profile_id == "b").unwrap();
    assert!(
        !matches!(b.status, FlowCalStatus::NotApplied { .. }),
        "{:?}",
        b.status
    );
}

#[test]
fn activating_another_profile_clears_not_applied() {
    // (c) a's value is what the DE1 holds: no write, and b's failure must not
    // show on a's screen.
    let mut core = not_applied_hub();
    let out = activate(&mut core, "a");
    assert!(writes(&out).is_empty());
    assert!(changed(&out));
    let view = core.flow_cal_view();
    assert!(view.not_applied.is_none());
    let copy = view.copy.as_ref().unwrap();
    assert!(copy.not_applied.is_none() && copy.status_card.is_none());
    let a = view.profiles.iter().find(|p| p.profile_id == "a").unwrap();
    assert!(!matches!(a.status, FlowCalStatus::NotApplied { .. }));
    // The view shows only the active profile's record, whatever is stored.
    core.flow_cal.not_applied = Some(NotApplied {
        profile_id: Some("b".into()),
        wanted: 1400,
        reads: 1000,
    });
    assert!(core.flow_cal_view().not_applied.is_none());
    core.flow_cal.not_applied = Some(NotApplied {
        profile_id: None,
        wanted: 1400,
        reads: 1000,
    });
    assert!(
        core.flow_cal_view().not_applied.is_some(),
        "the machine default's shows"
    );
}

#[test]
fn a_dropped_write_owes_no_retry_and_a_remote_hides_flow_calibration() {
    let mut core = not_applied_hub();
    core.flow_cal.retrying = true;
    // Activating a: the DE1 holds its value, so the wish ends with no retry.
    activate(&mut core, "a");
    assert!(!core.flow_cal.retrying);
    core.flow_cal.retrying = true;
    core.load_flow_calibration_json(Some(&core.flow_calibration_json()));
    assert!(!core.flow_cal.retrying);
    // A remote's own state isn't the hub's.
    let mut remote = auto_hub(1352, 1000);
    remote.read_only = true;
    let view = remote.flow_cal_view();
    assert_eq!(view.machine, FlowCalMachine::Remote);
    let copy = view.copy.unwrap();
    assert!(copy.chip.is_none() && copy.status_card.is_none());
    assert_eq!(copy.machine_line, "Change on the hub.");
}

#[test]
fn the_machine_line_follows_a_ready_scale() {
    let mut core = auto_hub(1352, 1000);
    let line = |c: &CremaCore| c.flow_cal_view().copy.unwrap().machine_line;
    assert_eq!(
        line(&core),
        "Connect a scale to keep learning. Learned values stay in use."
    );
    core.connect_scale("BOOKOO_SC", &[]);
    assert_eq!(
        line(&core),
        "Learning from your scale. Profiles with a fixed value keep it."
    );
    core.disconnect_scale();
    assert_eq!(
        line(&core),
        "Connect a scale to keep learning. Learned values stay in use."
    );
}

/// #697: a read sent before a write (the connect sweep's) that arrives after
/// it never sets the read-back to the old value: a shot starting then runs
/// with no multiplier, and the write is read again before it's confirmed.
#[test]
fn a_read_sent_before_a_write_never_reads_back_the_old_value() {
    let mut core = auto_hub(1352, 1000);
    core.flow_cal_set_fixed("b", Some(1.4), 1);
    assert_eq!(writes(&activate(&mut core, "b")), vec![1400]);
    let _ = read(&mut core, 1000);
    assert!(control(&core).attention.is_none(), "not an outside change");
    start_shot(&mut core, 1_000);
    assert_eq!(core.flow_cal_shot_multiplier(), None);
}
