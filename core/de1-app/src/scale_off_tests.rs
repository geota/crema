//! "Turn the scale off when the DE1 sleeps" (X109), per role, and the battery
//! readings of the scales that report it apart from the weight.

use de1_scale::decent_scale::POWER_OFF;
use de1_scale::{bookoo, eureka_precisa};

use crate::tests::bookoo_packet;
use crate::{Command, CoreOutput, CremaCore, Event, ScaleRole, Source};

const SLEEP: [u8; 2] = [0, 0];
const GOING_TO_SLEEP: [u8; 2] = [1, 0];
const IDLE: [u8; 2] = [2, 0];
const POURING: [u8; 2] = [4, 5];

/// The power-offs in `out`: `(cup, dose)`.
fn power_offs(out: &CoreOutput) -> (usize, usize) {
    let off = |data: &[u8]| {
        data == POWER_OFF || data == bookoo::SHUTDOWN || data == eureka_precisa::TURN_OFF
    };
    out.commands.iter().fold((0, 0), |(cup, dose), c| match c {
        Command::WriteScale { data } if off(data) => (cup + 1, dose),
        Command::WriteDoseScale { data } if off(data) => (cup, dose + 1),
        _ => (cup, dose),
    })
}

/// A Decent Scale in both roles, the setting on for both, and the DE1 idle.
fn both() -> CremaCore {
    let mut core = CremaCore::new();
    core.connect_scale("Decent Scale", &[]);
    core.connect_dose_scale("Decent Scale", &[]);
    core.set_scale_off_on_sleep(ScaleRole::Cup, true);
    core.set_scale_off_on_sleep(ScaleRole::Dose, true);
    let _ = core.on_notification(Source::De1State, &IDLE, 1_000);
    core
}

/// A Decent Scale weight frame of `decigrams` tenths of a gram.
fn decent_weight(decigrams: i16) -> [u8; 7] {
    let [hi, lo] = decigrams.to_be_bytes();
    let mut f = [0x03, 0xCE, hi, lo, 0, 0, 0];
    f[6] = f[..6].iter().fold(0, |a, &b| a ^ b);
    f
}

fn has(out: &CoreOutput, f: impl Fn(&Event) -> bool) -> bool {
    out.events.iter().any(f)
}

#[test]
fn each_role_has_its_own_setting_and_it_is_off_by_default() {
    for (cup, dose) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut core = both();
        core.set_scale_off_on_sleep(ScaleRole::Cup, cup);
        core.set_scale_off_on_sleep(ScaleRole::Dose, dose);
        let out = core.on_notification(Source::De1State, &SLEEP, 2_000);
        assert_eq!(power_offs(&out), (usize::from(cup), usize::from(dose)));
    }
    let mut core = both();
    core.apply_common_settings(&de1_domain::app_settings::CommonSettings::default());
    let out = core.on_notification(Source::De1State, &SLEEP, 2_000);
    assert_eq!(power_offs(&out), (0, 0));
}

#[test]
fn it_goes_out_once_per_move_to_sleep() {
    let mut core = both();
    let out = core.on_notification(Source::De1State, &GOING_TO_SLEEP, 2_000);
    assert_eq!(power_offs(&out), (0, 0));
    let out = core.on_notification(Source::De1State, &SLEEP, 3_000);
    assert_eq!(power_offs(&out), (1, 1));
    for t in [4_000, 5_000] {
        let out = core.on_notification(Source::De1State, &SLEEP, t);
        assert_eq!(power_offs(&out), (0, 0));
        assert_eq!(power_offs(&core.on_tick(t + 500)), (0, 0));
    }
    let _ = core.on_notification(Source::De1State, &IDLE, 10_000);
    let out = core.on_notification(Source::De1State, &SLEEP, 11_000);
    assert_eq!(power_offs(&out), (1, 1), "the next move counts again");
}

#[test]
fn a_de1_already_asleep_on_a_new_link_turns_nothing_off() {
    // The first link of the run.
    let mut core = CremaCore::new();
    core.connect_scale("Decent Scale", &[]);
    core.set_scale_off_on_sleep(ScaleRole::Cup, true);
    let out = core.on_notification(Source::De1State, &SLEEP, 1_000);
    assert_eq!(power_offs(&out), (0, 0));
    // The link drops while it is awake, and it is asleep on the next one.
    let mut core = both();
    assert_eq!(power_offs(&core.reset()), (0, 0));
    let out = core.on_notification(Source::De1State, &SLEEP, 60_000);
    assert_eq!(power_offs(&out), (0, 0));
    assert_eq!(power_offs(&core.on_tick(61_000)), (0, 0));
    // The setting outlives the drop.
    let _ = core.on_notification(Source::De1State, &IDLE, 70_000);
    let out = core.on_notification(Source::De1State, &SLEEP, 80_000);
    assert_eq!(power_offs(&out), (1, 1));
}

#[test]
fn a_shot_is_recorded_before_the_scales_go_off() {
    let mut core = both();
    let _ = core.on_notification(Source::De1State, &POURING, 2_000);
    let _ = core.on_notification(Source::ScaleWeight, &decent_weight(300), 10_000);
    let out = core.on_notification(Source::De1State, &SLEEP, 30_000);
    assert_eq!(power_offs(&out), (0, 0), "the drip still settles");
    let mut completed = has(&out, |e| matches!(e, Event::ShotCompleted { .. }));
    let mut sent = (0, 0);
    for t in (30_200..45_000).step_by(200) {
        let out = core.on_tick(t);
        completed |= has(&out, |e| matches!(e, Event::ShotCompleted { .. }));
        let (cup, dose) = power_offs(&out);
        assert!(completed || (cup, dose) == (0, 0));
        sent = (sent.0 + cup, sent.1 + dose);
    }
    assert!(completed);
    assert_eq!(sent, (1, 1));
}

#[test]
fn a_de1_that_wakes_before_the_shot_is_recorded_keeps_the_scales_on() {
    let mut core = both();
    let _ = core.on_notification(Source::De1State, &POURING, 2_000);
    let _ = core.on_notification(Source::ScaleWeight, &decent_weight(300), 10_000);
    let _ = core.on_notification(Source::De1State, &SLEEP, 30_000);
    let _ = core.on_notification(Source::De1State, &IDLE, 30_100);
    for t in (30_200..45_000).step_by(200) {
        assert_eq!(power_offs(&core.on_tick(t)), (0, 0));
    }
}

#[test]
fn a_mirror_and_a_scale_that_cannot_be_turned_off_send_nothing() {
    let mut core = both();
    core.set_read_only(true);
    let out = core.on_notification(Source::De1State, &SLEEP, 2_000);
    assert!(out.commands.is_empty(), "{out:?}");
    assert!(core.scale.turned_off.is_none(), "it did not turn it off");

    let mut core = CremaCore::new();
    core.connect_scale("Skale", &[]);
    core.set_scale_off_on_sleep(ScaleRole::Cup, true);
    let _ = core.on_notification(Source::De1State, &IDLE, 1_000);
    let _ = core.on_notification(Source::De1State, &SLEEP, 2_000);
    assert!(core.scale.turned_off.is_none());
}

#[test]
fn a_scale_turned_off_is_no_failed_scale() {
    let mut core = both();
    let _ = core.on_notification(Source::ScaleWeight, &decent_weight(0), 1_500);
    let _ = core.on_notification(Source::DoseScaleWeight, &decent_weight(0), 1_500);
    let _ = core.on_notification(Source::De1State, &SLEEP, 2_000);
    // Frames already on their way say nothing.
    let _ = core.on_notification(Source::ScaleWeight, &decent_weight(0), 2_200);
    let failed = |out: &CoreOutput| {
        has(out, |e| {
            matches!(
                e,
                Event::ScaleStale
                    | Event::DoseScaleStale
                    | Event::ScaleLinkDead { .. }
                    | Event::DoseScaleLinkDead { .. }
            )
        })
    };
    for t in (3_000..60_000).step_by(1_000) {
        assert!(!failed(&core.on_tick(t)), "at {t}");
    }
    for _ in 0..5 {
        assert!(!failed(&core.on_scale_write_result(false)));
        assert!(!failed(&core.on_dose_scale_write_result(false)));
    }
    assert!(core.scale_heartbeat().unwrap().commands.is_empty());
    assert!(core.dose_scale_heartbeat().unwrap().commands.is_empty());
    // The link goes, as asked, and the DE1's too: still no failure.
    core.scale_link_lost();
    let _ = core.reset();
    assert!(!failed(&core.on_tick(120_000)));

    // Turned on again on the same codec: a scale like any other, not turned
    // off a second time by a DE1 still asleep.
    core.scale_link_ready();
    let out = core.on_notification(Source::ScaleWeight, &decent_weight(120), 130_000);
    assert!(has(&out, |e| matches!(e, Event::ScaleReading { .. })));
    assert_eq!(power_offs(&out), (0, 0));
    assert!(!core.scale_heartbeat().unwrap().commands.is_empty());
    assert!(has(&core.on_tick(133_000), |e| matches!(
        e,
        Event::ScaleStale
    )));
    // And by a new connect.
    core.connect_dose_scale("Decent Scale", &[]);
    assert!(!core.dose_scale_heartbeat().unwrap().commands.is_empty());
}

#[test]
fn a_scale_the_de1_wakes_before_is_waited_for_again() {
    let mut core = both();
    let _ = core.on_notification(Source::ScaleWeight, &decent_weight(0), 1_500);
    let _ = core.on_notification(Source::De1State, &SLEEP, 2_000);
    let _ = core.on_notification(Source::De1State, &IDLE, 600_000);
    assert!(!has(&core.on_tick(600_500), |e| matches!(
        e,
        Event::ScaleStale
    )));
    assert!(has(&core.on_tick(610_000), |e| matches!(
        e,
        Event::ScaleLinkDead { .. }
    )));
}

// ---- Battery ---------------------------------------------------------------

/// The battery on the last reading of either scale in `out`.
fn battery(out: &CoreOutput) -> Option<u8> {
    out.events
        .iter()
        .rev()
        .find_map(|e| match e {
            Event::ScaleReading { device_battery, .. } => Some(*device_battery),
            Event::DoseScaleReading { battery, .. } => Some(*battery),
            _ => None,
        })
        .expect("a reading")
}

/// A Decent Scale status reply with `battery` in its battery byte.
fn decent_status(battery: u8) -> [u8; 7] {
    let mut f = [0x03, 0x0A, 0x01, 0x01, battery, 0xFE, 0];
    f[6] = f[..6].iter().fold(0, |a, &b| a ^ b);
    f
}

#[test]
fn a_decent_scales_battery_rides_its_readings_in_both_roles() {
    for source in [Source::ScaleWeight, Source::DoseScaleWeight] {
        let mut core = both();
        let mut read = |status: Option<u8>, t: u64| {
            if let Some(status) = status {
                let out = core.on_notification(source, &decent_status(status), t);
                assert!(out.events.is_empty(), "{out:?}");
            }
            battery(&core.on_notification(source, &decent_weight(100), t + 50))
        };
        assert_eq!(read(None, 2_000), None);
        assert_eq!(read(Some(64), 2_300), Some(64));
        assert_eq!(read(None, 2_600), Some(64), "kept between replies");
        assert_eq!(read(Some(100), 2_900), Some(100));
        // On USB power it says no charge: no percentage, rather than 255 %.
        assert_eq!(read(Some(0xFF), 3_200), None);
        assert_eq!(read(Some(0), 3_500), Some(0));
        assert_eq!(read(Some(101), 3_800), None);
    }
}

#[test]
fn a_battery_read_rides_the_readings_of_the_models_that_have_it() {
    // The Eureka's stable-weight frame: 12.5 g.
    let eureka = [0xAA, 0x09, 0x41, 0, 0, 0, 0, 125, 0, 0, 0];
    for (weight, level) in [
        (Source::ScaleWeight, Source::ScaleBattery),
        (Source::DoseScaleWeight, Source::DoseScaleBattery),
    ] {
        let mut core = CremaCore::new();
        core.connect_scale("CFS-9002", &[]);
        core.connect_dose_scale("CFS-9002", &[]);
        let mut read = |data: &[u8], t: u64| {
            let out = core.on_notification(level, data, t);
            assert_eq!(out, CoreOutput::default());
            battery(&core.on_notification(weight, &eureka, t + 50))
        };
        assert_eq!(read(&[], 1_000), None);
        assert_eq!(read(&[180], 1_300), None);
        assert_eq!(read(&[83], 1_600), Some(83));
        assert_eq!(read(&[83, 1], 1_900), Some(83), "not a battery level");
    }
    // Any other scale ignores one.
    let mut core = CremaCore::new();
    core.connect_scale("BOOKOO_SC", &[]);
    let _ = core.on_notification(Source::ScaleBattery, &[83], 1_000);
    let out = core.on_notification(Source::ScaleWeight, &bookoo_packet(100), 1_100);
    assert_eq!(battery(&out), Some(0), "its own frame's byte");
}
