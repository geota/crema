//! What the display reads must never change: every command these pours and
//! this recipe send, and every stop, against a recording made by the core as
//! it was before `water_pour`, `lead` and the shot preview existed (main at
//! `f81bb0a07`). Here every display read is asked at every step.
//!
//! A recording changes only with a change of machine or scale control:
//! `CREMA_UPDATE_GOLDEN=1` rewrites it, and its diff is that change.
use std::fmt::Write as _;

use de1_domain::{HotWaterDose, HotWaterMode};
use de1_protocol::MachineState;

use crate::bookoo_tare_tests::{serial, settings};
use crate::scale_trust_tests::{bookoo, hot_water_core, sample};
use crate::{Command, CoreOutput, CremaCore, Event, Source, SteamHotWaterTargets};

const HOT_WATER: u8 = MachineState::HotWater as u8;
const IDLE: u8 = MachineState::Idle as u8;

/// Every read the display makes.
pub(crate) fn read_all(core: &mut CremaCore) {
    let _ = core.water_pour_view_json().unwrap();
    let _ = core.relayed_water_pour();
    let doc = core
        .recipe_run_view()
        .and(core.user_session.recipe_run.as_ref());
    if let Some(doc) = doc.map(|run| run.doc().clone()) {
        let request = serde_json::json!({
            "doc": doc, "defaults": de1_domain::BrewDefaults::default()
        });
        let _ = core.recipe_shot_preview_json(&request.to_string()).unwrap();
    }
    let _ = core.recipe_relay_fields(&[]);
}

/// `log` is what the recording `name` holds.
#[track_caller]
pub(crate) fn assert_recorded(name: &str, log: &str) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    if std::env::var("CREMA_UPDATE_GOLDEN").as_deref() == Ok("1") {
        std::fs::write(&path, log).unwrap();
    }
    let recorded = std::fs::read_to_string(&path).unwrap();
    for (n, (now, then)) in log.lines().zip(recorded.lines()).enumerate() {
        assert_eq!(now, then, "{name}:{}", n + 1);
    }
    assert_eq!(log.lines().count(), recorded.lines().count(), "{name}");
}

/// What went wrong with the scale in a pour.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Scale {
    Good,
    AutoTareOff,
    /// A Mini in Auto, which takes only the fallback tare.
    TaresLate,
    NeverTares,
    /// Quiet from 10 s to 14 s.
    Stalls,
    /// The cup is off it from 10 s to 12 s.
    Lifted,
    Gone,
}

/// 60 s of hot water, 120 g asked for, stopped when Crema says so.
fn pour(scale: Scale, dose: Option<HotWaterDose>, log: &mut String) {
    let mut core = hot_water_core();
    core.set_auto_tare(scale != Scale::AutoTareOff);
    let mut seen = |core: &mut CremaCore, t: u64, out: &CoreOutput| -> (bool, bool) {
        let (mut tared, mut stopped) = (false, false);
        for c in &out.commands {
            let _ = writeln!(log, "{t} {c:?}");
            if let Command::WriteScale { data } = c {
                tared |= match scale {
                    Scale::NeverTares => false,
                    Scale::TaresLate => data[..3] == [3, 10, 7],
                    _ => matches!(data[..3], [3, 10, 1 | 7]),
                };
            }
        }
        for e in &out.events {
            if matches!(e, Event::StopTriggered { .. }) {
                let _ = writeln!(log, "{t} {e:?}");
                stopped = true;
            }
        }
        read_all(core);
        (tared, stopped)
    };
    if let Some(hot_water) = dose {
        let out = core.set_steam_hotwater_targets(&SteamHotWaterTargets {
            steam_temp_c: 150.0,
            steam_timeout_s: 60.0,
            hot_water_temp_c: 85.0,
            hot_water,
        });
        seen(&mut core, 5, &out);
    }
    if scale == Scale::TaresLate {
        for reply in [serial(143), settings(2)] {
            let out = core.on_notification(Source::ScaleCommand, &reply, 5);
            seen(&mut core, 5, &out);
        }
    }
    let out = core.on_notification(Source::De1State, &[IDLE, 0], 10);
    seen(&mut core, 10, &out);
    let mut cup_g = 210.0_f32;
    // The cup's own weight is on the scale until a tare takes it off.
    let mut zero_g = match scale {
        Scale::TaresLate | Scale::NeverTares => 0.0,
        _ => cup_g,
    };
    let mut over = None;
    for step in 1..650_u64 {
        let t = step * 100;
        let mut outs = Vec::new();
        if step == 10 {
            outs.push(core.on_notification(Source::De1State, &[HOT_WATER, 5], t));
        }
        if over.is_some_and(|at| step == at + 5) {
            outs.push(core.on_notification(Source::De1State, &[IDLE, 0], t));
        }
        if step > 10 && over.is_none() {
            #[allow(clippy::cast_possible_truncation)]
            let at = sample((t / 10) as u16);
            outs.push(core.on_notification(Source::De1ShotSample, &at, t));
            cup_g += 0.2;
        }
        let on = match scale {
            Scale::Stalls if (100..140).contains(&step) => None,
            Scale::Gone if step > 100 => None,
            Scale::Lifted if (100..120).contains(&step) => Some(0.0),
            _ => Some(cup_g),
        };
        if scale == Scale::Gone && step == 100 {
            core.disconnect_scale();
        }
        for out in &outs {
            let (tared, stopped) = seen(&mut core, t, out);
            zero_g = if tared { cup_g } else { zero_g };
            over = over.or(stopped.then_some(step));
        }
        for tick in [false, true] {
            let out = match (tick, on) {
                (true, _) => core.on_tick(t + 2),
                (false, None) => continue,
                (false, Some(g)) => {
                    core.on_notification(Source::ScaleWeight, &bookoo(g - zero_g), t + 1)
                }
            };
            let (tared, stopped) = seen(&mut core, t, &out);
            zero_g = if tared { cup_g } else { zero_g };
            over = over.or(stopped.then_some(step));
        }
    }
}

#[test]
fn a_pours_commands_are_as_recorded() {
    let mut log = String::new();
    for scale in [
        Scale::Good,
        Scale::AutoTareOff,
        Scale::TaresLate,
        Scale::NeverTares,
        Scale::Stalls,
        Scale::Lifted,
        Scale::Gone,
    ] {
        let _ = writeln!(log, "# {scale:?}");
        pour(scale, None, &mut log);
    }
    let _ = writeln!(log, "# time");
    let time = HotWaterDose {
        mode: HotWaterMode::Time,
        time_s: 30.0,
        ..HotWaterDose::default()
    };
    pour(Scale::Good, Some(time), &mut log);
    assert_recorded("water-commands.txt", &log);
}
