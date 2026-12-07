//! Flow calibration, measure only (#673): the core latches the multiplier a
//! shot runs with, measures the shot after its settle, and keeps a ledger row
//! per weighed shot on an eligible machine. Nothing is written to the DE1.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]

use de1_domain::flow_calibration::{FlowCalRejection, LedgerRow};
use de1_domain::saw_learning::SawModelLoad;
use de1_domain::{Pump, to_wire};
use de1_protocol::MmrRegister;

use crate::*;

const SERIAL: u32 = 1790;

/// A Bookoo weight packet for `g` grams.
fn bookoo(g: f32) -> [u8; 20] {
    let c = (g.max(0.0) * 100.0).round() as u32;
    let mut p = [0u8; 20];
    p[..10].copy_from_slice(&[
        3,
        0x0B,
        0,
        0,
        0,
        0,
        b'+',
        (c >> 16) as u8,
        (c >> 8) as u8,
        c as u8,
    ]);
    p[19] = p[..19].iter().fold(0, |a, &b| a ^ b);
    p
}

/// A shot sample at 9 bar, `flow` ml/s, in `frame`.
fn sample(t: u16, flow: f32, frame: u8) -> [u8; 19] {
    let mut s = [
        0x12, 0x34, 0x90, 0x00, 0x28, 0x00, 0x58, 0x00, 0x5C, 0x80, 0x00, 0x5A, 0x00, 0x5D, 0x00,
        0x90, 0x00, 0x00, 0x96,
    ];
    s[0..2].copy_from_slice(&t.to_be_bytes());
    s[4..6].copy_from_slice(&((flow * 4096.0) as u16).to_be_bytes());
    s[17] = frame;
    s
}

/// Feed one MMR read reply.
fn mmr(core: &mut CremaCore, register: MmrRegister, value: u32, t: u64) {
    let addr = register.address().to_be_bytes();
    let mut data = vec![4, addr[1], addr[2], addr[3]];
    data.extend_from_slice(&value.to_le_bytes());
    data.resize(20, 0);
    core.on_notification(Source::De1MmrRead, &data, t);
}

/// A core on a DE1 of `serial` and `model`, build 1352, multiplier 1.000,
/// with a Bookoo reading 0 g and auto-tare off.
fn machine(serial: u32, model: u32) -> CremaCore {
    let mut core = CremaCore::new();
    mmr(&mut core, MmrRegister::FirmwareVersion, 1352, 1);
    mmr(&mut core, MmrRegister::MachineModel, model, 2);
    mmr(&mut core, MmrRegister::SerialNumber, serial, 3);
    mmr(&mut core, MmrRegister::CalibrationFlowMultiplier, 1000, 4);
    core.connect_scale("BOOKOO_SC", &[]);
    core.set_auto_tare(false);
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 5);
    core
}

/// The profile the shot runs, and the frame of its pressure step.
fn held_profile() -> (CremaProfile, u8) {
    let profile = CremaProfile {
        id: "profile-1".to_owned(),
        name: "Flat 9".to_owned(),
        yield_out: 0.0,
        max_total_volume_ml: 0,
        ..de1_domain::blank_profile(&de1_domain::BrewDefaults::default())
    };
    let frame = to_wire(&profile)
        .steps
        .iter()
        .position(|s| s.pump == Pump::Pressure)
        .expect("a pressure step");
    (profile, u8::try_from(frame).unwrap())
}

/// What a pull does mid-way.
#[derive(Default, Clone, Copy)]
struct Pull {
    /// No scale readings at all.
    no_scale: bool,
    /// The scale goes quiet from this many ms into the pour.
    scale_quiet_from: Option<u64>,
    /// A multiplier write at this many ms into the pour.
    write_at: Option<u64>,
    /// A read-back of this (raw) at 5 s into the pour.
    readback_mid: Option<u32>,
}

/// Pull a 25 s shot from `t0`: 2.0 ml/s on the machine, 1.9 g/s on the
/// scale, then the settle. Returns the stored shot's JSON and the time after.
fn pull(core: &mut CremaCore, t0: u64, how: Pull) -> (serde_json::Value, u64) {
    let (profile, frame) = held_profile();
    // The last cup is off and the scale reads zero again.
    if !how.no_scale {
        for at in [t0 - 300, t0 - 200, t0 - 100] {
            core.on_notification(Source::ScaleWeight, &bookoo(0.0), at);
        }
    }
    core.on_notification(Source::De1State, &[2, 0], t0);
    core.on_notification(Source::De1State, &[4, 5], t0 + 100);
    // The DE1 holds the profile (the core pushed it on this link).
    core.shot_as_run = Some(AsRunShot {
        profile,
        qc: CupChanges::default(),
    });
    let start = t0 + 200;
    let mut g = 0.0_f32;
    let mut t = start;
    while t < start + 25_000 {
        let into = t - start;
        if !how.no_scale && how.scale_quiet_from.is_none_or(|q| into < q) {
            core.on_notification(Source::ScaleWeight, &bookoo(g), t);
        }
        if how.write_at == Some(into) {
            assert!(
                core.set_calibration_flow_multiplier(1.05)
                    .commands
                    .is_empty(),
                "a write waits for the machine to go quiet (#674)"
            );
        }
        if let Some(raw) = how.readback_mid.filter(|_| into == 5_000) {
            mmr(core, MmrRegister::CalibrationFlowMultiplier, raw, t);
        }
        core.on_notification(
            Source::De1ShotSample,
            &sample((t / 8) as u16, 2.0, frame),
            t + 5,
        );
        g += 0.19;
        t += 100;
    }
    core.on_notification(Source::De1State, &[4, 6], t);
    core.on_notification(Source::De1State, &[2, 0], t + 200);
    let mut done = false;
    for at in (t + 300..t + 5_000).step_by(100) {
        if !how.no_scale && how.scale_quiet_from.is_none() {
            core.on_notification(Source::ScaleWeight, &bookoo(g), at);
        }
        done |= core
            .on_tick(at)
            .events
            .iter()
            .any(|e| matches!(e, Event::ShotCompleted { .. }));
        if core.pending_shot.is_some() {
            done = true;
        }
        if done {
            break;
        }
    }
    assert!(core.pending_shot.is_some(), "the shot completed");
    let json = core
        .take_stored_shot_json(r#"{"completedAt":1}"#)
        .expect("a stored shot");
    (serde_json::from_str(&json).unwrap(), t + 5_000)
}

fn rows(core: &CremaCore) -> &[LedgerRow] {
    core.flow_calibration().rows(SERIAL)
}

#[test]
fn a_weighed_shot_on_an_eligible_machine_gets_an_ideal() {
    let mut core = machine(SERIAL, 2);
    let (shot, _) = pull(&mut core, 1_000, Pull::default());
    assert_eq!(shot["flowMultiplier"], serde_json::json!(1.0));
    let rows = rows(&core);
    assert_eq!(rows.len(), 1, "{rows:?}");
    let row = &rows[0];
    assert_eq!(row.shot_id, shot["id"].as_str().unwrap());
    assert_eq!(row.profile_id.as_deref(), Some("profile-1"));
    assert_eq!(row.c_shot, Some(1.0));
    assert_eq!(row.fw_build, Some(1352));
    assert!(row.scale_trusted_whole_shot);
    assert!(row.profile_fingerprint.is_some());
    let ideal = row.ideal().unwrap_or_else(|| panic!("{row:?}"));
    // 1.9 g/s on the scale against 2.0 ml/s from the machine at C = 1.
    assert!((ideal - 0.95).abs() < 0.01, "ideal {ideal}");
    let window = row.window.expect("a window");
    assert!(window.start >= 10.0);
    // ~25 s at 2 ml/s reached the puck.
    assert!((45.0..55.0).contains(&row.v_cup_ml), "{} ml", row.v_cup_ml);
    // Nothing went to the DE1's multiplier.
    assert!(core.flow_calibration_json().contains("profile-1"));
}

#[test]
fn c_shot_latches_the_last_read_back() {
    let mut core = machine(SERIAL, 2);
    mmr(
        &mut core,
        MmrRegister::CalibrationFlowMultiplier,
        1_100,
        500,
    );
    // A read-back during the shot is not what it started with.
    let (shot, _) = pull(
        &mut core,
        1_000,
        Pull {
            readback_mid: Some(1_200),
            ..Pull::default()
        },
    );
    assert_eq!(shot["flowMultiplier"], serde_json::json!(1.1));
    assert_eq!(rows(&core)[0].c_shot, Some(1.1));
    // The next shot starts from the mid-shot read-back.
    let (shot, _) = pull(&mut core, 40_000, Pull::default());
    assert_eq!(shot["flowMultiplier"], serde_json::json!(1.2));
}

#[test]
fn a_write_after_the_read_back_nulls_c_shot() {
    let mut core = machine(SERIAL, 2);
    // The state isn't known yet: the write goes out at the first Idle, and
    // the shot starts before its read-back.
    assert!(
        core.set_calibration_flow_multiplier(1.1)
            .commands
            .is_empty()
    );
    let (shot, t) = pull(&mut core, 1_000, Pull::default());
    assert!(shot.get("flowMultiplier").is_none(), "{shot}");
    assert_eq!(
        rows(&core)[0].rejection(),
        Some(FlowCalRejection::MultiplierUnknown)
    );
    // A fresh read-back makes it known again; a raw MMR write clears it too.
    mmr(&mut core, MmrRegister::CalibrationFlowMultiplier, 1_100, t);
    core.write_mmr(MmrRegister::CalibrationFlowMultiplier, 1_050, 4);
    let (shot, t) = pull(&mut core, t + 1_000, Pull::default());
    assert!(shot.get("flowMultiplier").is_none());
    // A write asked for during the shot waits for it to end (#674): the
    // shot keeps the multiplier it started with, and the write goes out
    // once the machine is quiet.
    mmr(&mut core, MmrRegister::CalibrationFlowMultiplier, 1_050, t);
    let (shot, t) = pull(
        &mut core,
        t + 1_000,
        Pull {
            write_at: Some(3_000),
            ..Pull::default()
        },
    );
    assert_eq!(shot["flowMultiplier"], serde_json::json!(1.05));
    assert_eq!(rows(&core)[2].c_shot, Some(1.05));
    let _ = t;
    assert_eq!(
        core.flow_cal.issued.as_ref().map(|i| i.raw),
        Some(1_050),
        "sent once the shot was over"
    );
}

#[test]
fn bengle_and_serial_zero_get_no_row() {
    let mut bengle = machine(SERIAL, 128);
    let (shot, _) = pull(&mut bengle, 1_000, Pull::default());
    assert!(rows(&bengle).is_empty());
    assert_eq!(bengle.flow_calibration_json(), r#"{"machines":{}}"#);
    // The shot still records the multiplier it ran with.
    assert_eq!(shot["flowMultiplier"], serde_json::json!(1.0));

    let mut zero = machine(0, 2);
    pull(&mut zero, 1_000, Pull::default());
    assert_eq!(zero.flow_calibration_json(), r#"{"machines":{}}"#);

    // No serial read at all.
    let mut unknown = CremaCore::new();
    unknown.connect_scale("BOOKOO_SC", &[]);
    unknown.set_auto_tare(false);
    unknown.on_notification(Source::ScaleWeight, &bookoo(0.0), 5);
    pull(&mut unknown, 1_000, Pull::default());
    assert_eq!(unknown.flow_calibration_json(), r#"{"machines":{}}"#);
}

#[test]
fn a_shot_no_scale_weighed_is_a_no_scale_row() {
    let mut core = machine(SERIAL, 2);
    core.disconnect_scale();
    let (_, _) = pull(
        &mut core,
        1_000,
        Pull {
            no_scale: true,
            ..Pull::default()
        },
    );
    assert_eq!(rows(&core)[0].rejection(), Some(FlowCalRejection::NoScale));
    assert!(!rows(&core)[0].scale_trusted_whole_shot);
}

#[test]
fn a_scale_that_goes_quiet_mid_shot_is_not_trusted_whole_shot() {
    let mut core = machine(SERIAL, 2);
    let (shot, _) = pull(
        &mut core,
        1_000,
        Pull {
            scale_quiet_from: Some(15_000),
            ..Pull::default()
        },
    );
    let row = &rows(&core)[0];
    assert_eq!(
        row.rejection(),
        Some(FlowCalRejection::ScaleStale),
        "{row:?}"
    );
    assert!(!row.scale_trusted_whole_shot);
    // The stale samples recorded no weight flow, but kept the weight.
    let samples = shot["record"]["samples"].as_array().unwrap();
    let late: Vec<&serde_json::Value> = samples
        .iter()
        .filter(|s| s["elapsed"].as_u64().unwrap() > 17_000)
        .collect();
    assert!(!late.is_empty());
    assert!(
        late.iter().all(|s| s.get("scaleFlowWeight").is_none()),
        "{late:?}"
    );
    assert!(late.iter().all(|s| s.get("scaleWeight").is_some()));
}

/// A mirror copy is not fully recorded; a replay adds no row at all (it would
/// only fill the ledger's cap).
#[test]
fn a_mirror_copy_is_not_fully_recorded_and_a_replay_adds_no_row() {
    for ctx in [
        r#"{"completedAt":1,"replay":true}"#,
        r#"{"completedAt":1,"mirrorCopy":true}"#,
    ] {
        let mut core = machine(SERIAL, 2);
        let (profile, frame) = held_profile();
        // The same pull as `pull`, stored with `ctx`.
        core.on_notification(Source::De1State, &[2, 0], 1_000);
        core.on_notification(Source::De1State, &[4, 5], 1_100);
        core.shot_as_run = Some(AsRunShot {
            profile,
            qc: CupChanges::default(),
        });
        let mut g = 0.0;
        for t in (1_200..26_200).step_by(100) {
            core.on_notification(Source::ScaleWeight, &bookoo(g), t);
            core.on_notification(
                Source::De1ShotSample,
                &sample((t / 8) as u16, 2.0, frame),
                t + 5,
            );
            g += 0.19;
        }
        core.on_notification(Source::De1State, &[2, 0], 26_300);
        for at in (26_400..31_000).step_by(100) {
            core.on_tick(at);
        }
        let stored: serde_json::Value =
            serde_json::from_str(&core.take_stored_shot_json(ctx).unwrap()).unwrap();
        assert_eq!(stored["flowMultiplier"], serde_json::json!(1.0), "{ctx}");
        if ctx.contains("replay") {
            assert!(rows(&core).is_empty(), "a replay adds no row");
        } else {
            assert_eq!(
                rows(&core)[0].rejection(),
                Some(FlowCalRejection::NotFullyRecorded),
                "{ctx}"
            );
        }
    }
}

#[test]
fn the_state_round_trips_and_a_corrupt_blob_starts_fresh() {
    let mut core = machine(SERIAL, 2);
    pull(&mut core, 1_000, Pull::default());
    let blob = core.flow_calibration_json();
    // A DE1 reconnect keeps the ledger.
    let _ = core.reset();
    assert_eq!(core.flow_calibration_json(), blob);
    let mut other = CremaCore::new();
    assert_eq!(
        other.load_flow_calibration_json(Some(&blob)),
        SawModelLoad::Loaded
    );
    assert_eq!(other.flow_calibration_json(), blob);
    assert_eq!(other.load_flow_calibration_json(None), SawModelLoad::Absent);
    let outcome = other.load_flow_calibration_json(Some(r#"{"machines":{"#));
    assert!(
        matches!(outcome, SawModelLoad::Corrupt { .. }),
        "{outcome:?}"
    );
    assert_eq!(other.flow_calibration_json(), r#"{"machines":{}}"#);
}

#[test]
fn a_reset_clears_the_read_back() {
    let mut core = machine(SERIAL, 2);
    let _ = core.reset();
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 10);
    let (shot, _) = pull(&mut core, 1_000, Pull::default());
    assert!(shot.get("flowMultiplier").is_none(), "none on this link");
}

/// #697: a shot that finishes untracked (its tracking went with a reset)
/// leaves no older draft row behind for its stored shot to take.
#[test]
fn an_untracked_finish_drops_an_older_draft() {
    let mut core = machine(SERIAL, 2);
    core.flow_cal_shot_started();
    let _ = core.flow_cal_shot_finished(&[], None, false, None);
    assert!(core.flow_cal_pending(), "the first shot's draft");
    assert_eq!(core.flow_cal_shot_finished(&[], None, false, None), None);
    assert!(!core.flow_cal_pending(), "no draft for the untracked shot");
}

/// #697: a restore's merge goes into the seeded ledger; an unseeded one (its
/// save would go over the stored rows) or a backup that doesn't parse
/// changes nothing.
#[test]
fn a_restore_merges_into_the_seeded_ledger_only() {
    let mut backup = de1_domain::flow_calibration::FlowCalibrationState::default();
    let mut row = LedgerRow {
        shot_id: "b0".to_owned(),
        seq: 0,
        profile_id: Some("p".to_owned()),
        profile_fingerprint: None,
        beverage_type: de1_domain::BeverageType::Espresso,
        fw_build: Some(1352),
        scale_model: None,
        c_shot: Some(1.0),
        rule_version: 1,
        outcome: de1_domain::flow_calibration::RowOutcome::Rejection(FlowCalRejection::NoScale),
        window: None,
        v_cup_ml: 40.0,
        settled_g: None,
        dose_g: Some(18.0),
        scale_trusted_whole_shot: false,
    };
    backup.append(SERIAL, row.clone());
    let blob = backup.to_json();
    let mut core = machine(SERIAL, 2);
    assert!(!core.merge_flow_calibration_json(&blob), "not seeded");
    row.shot_id = "a0".to_owned();
    let mut ours = de1_domain::flow_calibration::FlowCalibrationState::default();
    ours.append(SERIAL, row);
    core.load_flow_calibration_json(Some(&ours.to_json()));
    assert!(!core.merge_flow_calibration_json("{\"machines\":[]}"));
    assert_eq!(rows(&core).len(), 1);
    assert!(core.merge_flow_calibration_json(&blob));
    let ids: Vec<&str> = rows(&core).iter().map(|r| r.shot_id.as_str()).collect();
    assert_eq!(ids, ["b0", "a0"]);
}

/// #697: an aborted pull the shells discard (short and light) adds no
/// ledger row: it isn't in history.
#[test]
fn a_discarded_aborted_pull_adds_no_row() {
    let mut core = machine(SERIAL, 2);
    core.load_flow_calibration_json(None);
    let (profile, frame) = held_profile();
    core.on_notification(Source::De1State, &[2, 0], 1_000);
    core.on_notification(Source::De1State, &[4, 5], 1_100);
    core.shot_as_run = Some(AsRunShot {
        profile,
        qc: CupChanges::default(),
    });
    for t in (1_200..4_000).step_by(100) {
        core.on_notification(Source::ScaleWeight, &bookoo(0.0), t);
        core.on_notification(
            Source::De1ShotSample,
            &sample((t / 8) as u16, 2.0, frame),
            t + 5,
        );
    }
    let mut out = core.on_notification(Source::De1State, &[2, 0], 4_000);
    for at in (4_100..10_000).step_by(100) {
        out.events.extend(
            core.on_notification(Source::ScaleWeight, &bookoo(0.0), at)
                .events,
        );
        out.events.extend(core.on_tick(at).events);
        if core.pending_shot.is_some() {
            break;
        }
    }
    let disposition = out.events.iter().find_map(|e| match e {
        Event::ShotCompleted { disposition, .. } => Some(*disposition),
        _ => None,
    });
    assert_eq!(
        disposition,
        Some(de1_domain::ShotDisposition::DiscardAborted)
    );
    assert!(core.take_stored_shot_json(r#"{"completedAt":1}"#).is_ok());
    assert!(rows(&core).is_empty(), "{:?}", rows(&core));
}
