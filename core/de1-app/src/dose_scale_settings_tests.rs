//! The dose scale's own settings: what it is asked and told, what it shows,
//! "Avoid Auto when dosing", and that the brew scale stays out of it.

use de1_domain::ScaleRole;
use de1_scale::bookoo;

use crate::bookoo_tare_tests::{frame, serial, ultra_event};
use crate::{Command, CoreOutput, CremaCore, Event, Source};

/// `0E` with its two parameters.
fn mode_cmd(p1: u8, p2: u8) -> Vec<u8> {
    vec![0x03, 0x0A, 0x0E, p1, p2, 0x07 ^ p1 ^ p2]
}

/// A settings reply: `mode` active, `set` on.
fn settings(mode: u8, set: u8) -> Vec<u8> {
    let mut f = vec![0u8; 20];
    f[..4].copy_from_slice(&[0x03, 0x0E, mode, set]);
    f[19] = f[..19].iter().fold(0, |a, &b| a ^ b);
    f
}

/// The dose scale's writes in `out`; none may be for the brew scale.
fn dose_writes(out: &CoreOutput) -> Vec<Vec<u8>> {
    out.commands
        .iter()
        .filter_map(|c| match c {
            Command::WriteDoseScale { data } => Some(data.clone()),
            Command::WriteScale { data } => panic!("to the brew scale: {data:02X?}"),
            _ => None,
        })
        .collect()
}

/// Whether `c` is one of the settings queries a dose scale gets on connect.
pub(crate) fn is_connect_query(c: &Command) -> bool {
    matches!(c, Command::WriteDoseScale { data }
        if data[..] == bookoo::QUERY_SERIAL || data[..] == bookoo::QUERY_SETTINGS)
}

/// Both scales connected, the brew scale's connect queries out.
fn both() -> CremaCore {
    let mut core = CremaCore::new();
    core.connect_scale("BOOKOO_SC", &[]);
    core.connect_dose_scale("BOOKOO_SC", &[]);
    core.on_notification(Source::ScaleWeight, &frame(0.0, 0), 50);
    core
}

fn say(core: &mut CremaCore, frame: &[u8], t: u64) -> CoreOutput {
    core.on_notification(Source::DoseScaleCommand, frame, t)
}

/// What the dose scale is sent over a second of readings from `from`.
fn sent_over(core: &mut CremaCore, from: u64) -> Vec<Vec<u8>> {
    (from..from + 1_000)
        .step_by(100)
        .flat_map(|t| {
            dose_writes(&core.on_notification(Source::DoseScaleWeight, &frame(0.0, 0), t))
        })
        .collect()
}

/// A dose scale on `fw` that said its settings, everything asked.
fn told(fw: u16, mode: u8, set: u8) -> CremaCore {
    let mut core = both();
    sent_over(&mut core, 100);
    say(&mut core, &serial(fw), 1_200);
    say(&mut core, &settings(mode, set), 1_250);
    sent_over(&mut core, 1_300);
    core
}

#[test]
fn the_dose_scale_is_asked_its_settings_once_a_link() {
    for (fw, extra) in [
        (143, None),
        (151, Some(bookoo::QUERY_POWER_ON)),
        // Its auto-stop isn't shown, so not asked for.
        (405, None),
    ] {
        let extra: Vec<_> = extra.iter().map(|q: &[u8; 6]| q.to_vec()).collect();
        let first = vec![
            bookoo::QUERY_SERIAL.to_vec(),
            bookoo::QUERY_SETTINGS.to_vec(),
        ];
        let mut core = both();
        assert_eq!(sent_over(&mut core, 100), first, "fw {fw}");
        say(&mut core, &serial(fw), 1_200);
        assert_eq!(sent_over(&mut core, 1_300), extra, "fw {fw}");
        assert!(sent_over(&mut core, 2_400).is_empty(), "fw {fw}: once");
        core.dose_scale_link_lost();
        assert!(sent_over(&mut core, 4_000).is_empty(), "fw {fw}: down");
        core.dose_scale_link_ready();
        let again: Vec<_> = first.iter().chain(&extra).cloned().collect();
        assert_eq!(sent_over(&mut core, 6_000), again, "fw {fw}: back");
        // A new connection asks anew.
        core.disconnect_dose_scale();
        core.connect_dose_scale("BOOKOO_SC", &[]);
        assert_eq!(sent_over(&mut core, 8_000), first, "fw {fw}: new");
    }
}

#[test]
fn a_mirror_asks_nothing() {
    let mut core = both();
    core.set_read_only(true);
    assert!(sent_over(&mut core, 100).is_empty());
    core.set_read_only(false);
    assert_eq!(sent_over(&mut core, 1_200).len(), 2, "not counted as asked");
}

/// A reply says whose it is, and changes only that scale's capabilities.
#[test]
fn each_scales_reply_is_its_own() {
    let role = |out: &CoreOutput| {
        out.events.iter().find_map(|e| match e {
            Event::ScaleConfig {
                role, active_mode, ..
            } => Some((*role, *active_mode)),
            _ => None,
        })
    };
    let mut core = both();
    let cup = core.scale_capabilities();
    let out = say(&mut core, &serial(151), 100);
    assert_eq!(role(&out), Some((ScaleRole::Dose, None)));
    let out = say(&mut core, &settings(2, 0b1111), 110);
    assert_eq!(role(&out), Some((ScaleRole::Dose, Some(2))));
    assert_eq!(core.scale_capabilities(), cup);
    let dose = core.dose_scale_capabilities();
    let out = core.on_notification(Source::ScaleCommand, &serial(405), 120);
    assert_eq!(role(&out), Some((ScaleRole::Cup, None)));
    assert_eq!(core.dose_scale_capabilities(), dose);
}

/// What its rows are made from, per firmware.
#[test]
fn the_dose_scale_offers_what_makes_sense_for_beans() {
    // firmware, display modes, modes on the scale, power on, hint, avoid Auto
    for (fw, modes, offered, power, hint, avoid) in [
        (None, 0, false, false, false, false),
        (Some(143), 3, false, false, true, true),
        (Some(151), 4, false, true, false, true),
        (Some(403), 0, false, false, true, false),
        (Some(405), 0, true, false, false, true),
    ] {
        let mut core = both();
        if let Some(fw) = fw {
            say(&mut core, &serial(fw), 100);
            core.on_notification(Source::ScaleCommand, &serial(fw), 100);
        }
        let caps = core.dose_scale_capabilities().unwrap();
        assert!(caps.anti_mistouch && caps.volume.is_some() && caps.standby.is_some());
        assert_eq!(caps.modes.len(), modes, "{fw:?}");
        assert_eq!(caps.offered_modes.is_some(), offered, "{fw:?}");
        assert_eq!(caps.power_on.is_some(), power, "{fw:?}");
        assert_eq!(caps.update_hint.is_some(), hint, "{fw:?}");
        assert!(!caps.update_hint.unwrap_or_default().contains("auto-stop"));
        assert_eq!(caps.avoid_auto.is_some(), avoid, "{fw:?}");
        assert!(!caps.flow_smoothing && !caps.auto_stop && caps.shot_timer.is_none());
        assert!(caps.auto_stop_targets.is_empty() && caps.auto_stop_modes.is_empty());
        let cup = core.scale_capabilities().unwrap();
        assert!(cup.flow_smoothing && cup.avoid_auto.is_none() && cup.mode_warning.is_none());
    }
}

#[test]
fn an_automatic_mode_has_a_warning_in_its_own_name() {
    for (fw, mode, name) in [(143, 2, "Auto"), (151, 2, "Auto"), (405, 3, "ESP auto")] {
        let mut core = both();
        assert!(
            core.dose_scale_capabilities()
                .unwrap()
                .mode_warning
                .is_none()
        );
        say(&mut core, &serial(fw), 100);
        let warning = core
            .dose_scale_capabilities()
            .unwrap()
            .mode_warning
            .unwrap();
        assert_eq!(warning.mode, mode);
        assert_eq!(
            warning.text,
            format!("In {name}, the scale may zero your beans. Use another mode for dosing.")
        );
    }
}

/// The live volume and auto-sleep come with the readings.
#[test]
fn a_reading_carries_the_volume_and_the_auto_sleep() {
    let mut core = both();
    let mut f = frame(18.0, 0);
    f[14..17].copy_from_slice(&[0, 100, 2]);
    f[19] = f[..19].iter().fold(0, |a, &b| a ^ b);
    let out = core.on_notification(Source::DoseScaleWeight, &f, 100);
    assert!(out.events.iter().any(|e| matches!(
        e,
        Event::DoseScaleReading {
            device_volume: Some(2),
            device_standby: Some(10),
            ..
        }
    )));
}

#[test]
fn the_users_settings_go_to_the_dose_scale() {
    let core = told(151, 0, 0b1111);
    let dose = ScaleRole::Dose;
    assert_eq!(
        dose_writes(&core.set_scale_anti_mistouch_for(dose, true)),
        // Asked back, as the cup scale is.
        [bookoo::set_anti_mistouch(true), bookoo::QUERY_SETTINGS]
    );
    assert_eq!(
        dose_writes(&core.set_scale_power_on_for(dose, 1)),
        [vec![0x03, 0x0A, 0x27, 1, 0, 0x2F]]
    );
    assert_eq!(dose_writes(&core.set_scale_mode_for(dose, 1)).len(), 5);
    let mut core = told(405, 0, 0b1111);
    assert_eq!(
        dose_writes(&core.set_scale_mode_offered_for(dose, 3, false)),
        [mode_cmd(0b0111, 0), bookoo::QUERY_SETTINGS.to_vec()]
    );
}

/// Knowing its firmware changes no tare, and sends no keep-awake or shutdown.
#[test]
fn the_dose_scales_firmware_changes_no_other_command() {
    for fw in [142, 151, 400, 405] {
        let mut core = told(fw, 2, 0b1111);
        assert!(core.dose_scale_heartbeat().is_err(), "{fw}");
        assert_eq!(
            core.dose_scale_capabilities()
                .unwrap()
                .heartbeat_interval_ms,
            None
        );
        assert!(core.power_off_dose_scale().is_err(), "{fw}");
        for event in 0..=4 {
            say(&mut core, &ultra_event(event), 3_000);
            assert_eq!(
                dose_writes(&core.tare_dose_scale()),
                [bookoo::TARE],
                "{fw}, event {event}"
            );
        }
    }
}

// ── "Avoid Auto when dosing" ────────────────────────────────────────────

/// The writes of a Mini leaving Auto for single weight, all modes on.
fn mini_leaves_auto() -> Vec<Vec<u8>> {
    vec![
        mode_cmd(5, 1),
        mode_cmd(0, 0),
        mode_cmd(1, 0),
        mode_cmd(2, 0),
    ]
}

#[test]
fn it_leaves_auto_once_firmware_and_mode_are_known() {
    let mut core = both();
    assert!(core.set_dose_avoid_auto_enabled(true).commands.is_empty());
    sent_over(&mut core, 100);
    // The mode alone says nothing: which modes there are is the firmware's.
    assert!(dose_writes(&say(&mut core, &settings(2, 0b1111), 1_200)).is_empty());
    assert_eq!(
        dose_writes(&say(&mut core, &serial(151), 1_250)),
        mini_leaves_auto()
    );
    let back = dose_writes(&say(&mut core, &settings(5, 0b1000), 1_300));
    assert_eq!(back, [mode_cmd(0, 1), mode_cmd(1, 1), mode_cmd(2, 1)]);
    assert!(dose_writes(&say(&mut core, &settings(5, 0b1111), 1_350)).is_empty());
    assert_eq!(sent_over(&mut core, 1_400), [bookoo::QUERY_POWER_ON]);
    assert!(sent_over(&mut core, 5_000).is_empty());
    // Auto picked later stays, by the scale's button or in Crema.
    assert!(dose_writes(&say(&mut core, &settings(2, 0b1111), 6_100)).is_empty());
    assert!(sent_over(&mut core, 6_200).is_empty());
    // The next link is another try.
    core.dose_scale_link_lost();
    core.dose_scale_link_ready();
    assert_eq!(
        dose_writes(&say(&mut core, &settings(2, 0b1111), 8_000)),
        mini_leaves_auto()
    );
}

/// The mode it goes to: the preferred one if it is on, else another that is,
/// and with only the automatic one on, the preferred one turned on.
#[test]
fn it_goes_to_a_mode_that_is_on_if_there_is_one() {
    for (fw, auto, set, target) in [
        (151, 2, 0b1111, 5),
        (151, 2, 0b0111, 1),
        (151, 2, 0b0101, 0),
        (151, 2, 0b0100, 5),
        (143, 2, 0b0111, 1),
        (143, 2, 0b0101, 0),
        (143, 2, 0b0100, 1),
        (405, 3, 0b1111, 0),
        (405, 3, 0b1110, 1),
        (405, 3, 0b1100, 2),
        (405, 3, 0b1000, 0),
    ] {
        let mut core = both();
        core.set_dose_avoid_auto_enabled(true);
        sent_over(&mut core, 100);
        say(&mut core, &serial(fw), 1_200);
        let sent = dose_writes(&say(&mut core, &settings(auto, set), 1_250));
        let first = if fw >= 300 {
            mode_cmd(1 << target, 0)
        } else {
            mode_cmd(target, 1)
        };
        assert_eq!(sent.first(), Some(&first), "{fw} {set:04b}");
        assert!(sent.iter().all(|w| w[2] == 0x0E), "mode commands only");
    }
}

#[test]
fn nothing_is_switched_when_off_or_in_any_other_mode() {
    for (on, fw, mode, set) in [
        (false, 143, 2, 0b0111),
        (false, 151, 2, 0b1111),
        (false, 405, 3, 0b1111),
        (true, 143, 0, 0b0111),
        (true, 143, 1, 0b0111),
        (true, 151, 0, 0b1111),
        (true, 151, 1, 0b1111),
        (true, 151, 5, 0b1111),
        (true, 405, 0, 0b1111),
        (true, 405, 1, 0b1111),
        (true, 405, 2, 0b1111),
        // Crema can't set this one's modes.
        (true, 403, 3, 0b1111),
        // A set the active mode isn't in is nothing to restore.
        (true, 151, 2, 0b1000),
    ] {
        let mut core = both();
        core.set_dose_avoid_auto_enabled(on);
        sent_over(&mut core, 100);
        let mut sent = dose_writes(&say(&mut core, &serial(fw), 1_200));
        sent.extend(dose_writes(&say(&mut core, &settings(mode, set), 1_250)));
        sent.extend(sent_over(&mut core, 1_300));
        // Auto picked after that is the user's.
        if on && set & 0b0100 != 0 && mode != 2 {
            let auto = if fw >= 300 { 3 } else { 2 };
            sent.extend(dose_writes(&say(&mut core, &settings(auto, set), 2_400)));
        }
        assert!(
            !sent.iter().any(|w| w[2] == 0x0E),
            "{on} {fw} {mode}: {sent:02X?}"
        );
    }
}

/// The firmware or the mode never said: nothing but the queries goes out.
#[test]
fn an_unknown_mode_switches_nothing() {
    let mut core = both();
    core.set_dose_avoid_auto_enabled(true);
    sent_over(&mut core, 100);
    say(&mut core, &serial(151), 1_200);
    assert_eq!(sent_over(&mut core, 1_300), [bookoo::QUERY_POWER_ON]);
    assert!(sent_over(&mut core, 5_000).is_empty());
}

#[test]
fn turned_on_it_asks_the_mode_and_switches_at_once() {
    let mut core = told(151, 0, 0b1111);
    let out = core.set_dose_avoid_auto_enabled(true);
    assert_eq!(dose_writes(&out), [bookoo::QUERY_SETTINGS]);
    assert_eq!(
        dose_writes(&say(&mut core, &settings(2, 0b1111), 3_000)),
        mini_leaves_auto(),
        "from the mode it says now"
    );
    // Set again as it is (the shell at launch): nothing.
    let out = core.set_dose_avoid_auto_enabled(true);
    assert!(dose_writes(&out).is_empty());
}

/// A scale that says no more gets its modes back, once.
#[test]
fn a_switch_left_unanswered_gives_the_modes_back() {
    let mut core = told(151, 2, 0b1111);
    core.set_dose_avoid_auto_enabled(true);
    say(&mut core, &settings(2, 0b1111), 3_000);
    assert!(sent_over(&mut core, 3_100).is_empty());
    assert_eq!(
        sent_over(&mut core, 5_900),
        [mode_cmd(0, 1), mode_cmd(1, 1), mode_cmd(2, 1)]
    );
    assert!(sent_over(&mut core, 9_500).is_empty());
}

/// A recipe run weighing on the dose scale holds the switch until it is over;
/// a mode picked meanwhile stays.
#[test]
fn a_recipe_run_on_the_dose_scale_is_not_disturbed() {
    for picked in [false, true] {
        let mut core = both();
        let doc = de1_domain::RecipeDoc::from_value(serde_json::json!({
            "v": 1, "id": "recipe:hand", "name": "Example pour", "createdAt": 1, "updatedAt": 1,
            "weighOn": "doseScale",
            "brew": {"method": "pourover", "doseG": 15, "water": {"mode": "ratio", "value": 16}},
            "steps": [{"id": "s_pour0001", "kind": "pour",
                "target": {"mode": "total", "g": 240, "on": "cupScale"}, "advance": "manual"}]
        }))
        .unwrap();
        let now = core.recipe_now(std::time::Duration::from_millis(60));
        core.set_recipe_run(Some(de1_domain::RecipeRun::arm(
            doc,
            de1_domain::RunArm::default(),
            "run:hand".into(),
            now,
        )));
        let start = de1_domain::RunAction {
            run_id: "run:hand".into(),
            step_id: None,
            action: de1_domain::RunActionKind::Start,
        };
        core.change_recipe_run(|run| run.action(&start, now))
            .unwrap();
        core.set_dose_avoid_auto_enabled(true);
        sent_over(&mut core, 100);
        say(&mut core, &serial(151), 1_200);
        assert!(dose_writes(&say(&mut core, &settings(2, 0b1111), 1_250)).is_empty());
        assert_eq!(sent_over(&mut core, 1_300), [bookoo::QUERY_POWER_ON]);
        if picked {
            say(&mut core, &settings(1, 0b1111), 2_400);
        }
        core.set_recipe_run(None);
        let expected = if picked { vec![] } else { mini_leaves_auto() };
        assert_eq!(sent_over(&mut core, 2_500), expected, "picked: {picked}");
    }
}
