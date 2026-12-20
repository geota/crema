//! `grinder_settings`: resolution, the write list, the Undo.

use super::*;

const MOTTO: GrinderSettable = GrinderSettable {
    grind_rpm: Some(SettableRange {
        min: 500,
        max: 1_500,
    }),
    feed_rpm: Some(SettableRange { min: 10, max: 65 }),
    presets: Some(10),
};

fn rpm(grind: Option<u32>, feed: Option<u32>) -> GrinderSyncSettings {
    GrinderSyncSettings {
        grind_rpm: grind,
        feed_rpm: feed,
        ..GrinderSyncSettings::default()
    }
}

fn preset(index: i8) -> PresetRef {
    PresetRef {
        index,
        uid: None,
        name: None,
    }
}

fn live(preset: Option<i8>, grind: Option<u32>, feed: Option<u32>) -> LiveGrinderSettings {
    LiveGrinderSettings {
        preset,
        grind_rpm: grind,
        feed_rpm: feed,
    }
}

use GrinderSettingWrite as W;

#[test]
fn the_recipe_wins_part_by_part_and_unset_parts_fall_through() {
    let bag = GrinderSyncSettings {
        preset: Some(preset(2)),
        grind_rpm: Some(900),
        feed_rpm: Some(30),
        ..GrinderSyncSettings::default()
    };
    let recipe = rpm(Some(1_200), None);
    let got = resolve_grinder_settings(Some(&recipe), Some(&bag));
    assert_eq!(got.preset, Some(preset(2)));
    assert_eq!(got.grind_rpm, Some(1_200));
    assert_eq!(got.feed_rpm, Some(30));
    assert_eq!(resolve_grinder_settings(None, Some(&bag)), bag);
    assert_eq!(resolve_grinder_settings(Some(&recipe), None), recipe);
    assert!(resolve_grinder_settings(None, None).is_empty());
    let recipe_preset = GrinderSyncSettings {
        preset: Some(preset(MANUAL_PRESET)),
        ..GrinderSyncSettings::default()
    };
    assert_eq!(
        resolve_grinder_settings(Some(&recipe_preset), Some(&bag)).preset,
        Some(preset(MANUAL_PRESET))
    );
}

#[test]
fn extras_are_kept_through_json_but_never_part_of_a_target() {
    let json = r#"{"grindRpm":1200,"burrTemp":31}"#;
    let s: GrinderSyncSettings = serde_json::from_str(json).unwrap();
    assert_eq!(s.grind_rpm, Some(1_200));
    assert_eq!(s.extra.get("burrTemp"), Some(&Value::from(31)));
    let back = serde_json::to_string(&s).unwrap();
    assert!(back.contains("\"burrTemp\":31"), "{back}");
    assert!(
        !back.contains("preset"),
        "unset parts aren't written: {back}"
    );
    assert!(resolve_grinder_settings(None, Some(&s)).extra.is_empty());
    let only_extra: GrinderSyncSettings = serde_json::from_str(r#"{"burrTemp":31}"#).unwrap();
    assert!(only_extra.is_empty());
}

#[test]
fn only_what_differs_is_written() {
    let target = rpm(Some(1_200), Some(30));
    let got = grinder_settings_writes(&target, &live(Some(-1), Some(900), Some(30)), &MOTTO, None);
    assert_eq!(got, Ok(vec![W::GrindRpm { rpm: 1_200 }]));
    let got = grinder_settings_writes(
        &target,
        &live(Some(-1), Some(1_200), Some(30)),
        &MOTTO,
        None,
    );
    assert_eq!(got, Ok(vec![]), "already set");
    let got = grinder_settings_writes(&target, &live(None, None, None), &MOTTO, None);
    assert_eq!(
        got,
        Ok(vec![W::GrindRpm { rpm: 1_200 }, W::FeedRpm { rpm: 30 }]),
        "unreported counts as different"
    );
    assert_eq!(
        grinder_settings_writes(
            &GrinderSyncSettings::default(),
            &live(None, None, None),
            &MOTTO,
            None
        ),
        Ok(vec![])
    );
}

#[test]
fn the_preset_goes_first_and_then_every_speed_it_overrides() {
    let target = GrinderSyncSettings {
        preset: Some(PresetRef {
            index: 3,
            uid: Some("uid-esp".into()),
            name: Some("Espresso".into()),
        }),
        grind_rpm: Some(1_200),
        feed_rpm: Some(30),
        ..GrinderSyncSettings::default()
    };
    let known = [KnownPreset {
        uid: "uid-esp".into(),
        index: 3,
        name: "Espresso".into(),
    }];
    let known = Some(&known[..]);
    // The reading already shows the speeds, but selecting the preset moves
    // them: both go after it.
    let got = grinder_settings_writes(
        &target,
        &live(Some(-1), Some(1_200), Some(30)),
        &MOTTO,
        known,
    );
    assert_eq!(
        got,
        Ok(vec![
            W::Preset {
                index: 3,
                name: Some("Espresso".into())
            },
            W::GrindRpm { rpm: 1_200 },
            W::FeedRpm { rpm: 30 },
        ])
    );
    // On the preset already: only the speeds that differ.
    let got = grinder_settings_writes(
        &target,
        &live(Some(3), Some(1_100), Some(30)),
        &MOTTO,
        known,
    );
    assert_eq!(got, Ok(vec![W::GrindRpm { rpm: 1_200 }]));
    // A preset alone writes no speed.
    let only = GrinderSyncSettings {
        preset: Some(preset(MANUAL_PRESET)),
        ..GrinderSyncSettings::default()
    };
    let got = grinder_settings_writes(&only, &live(Some(4), Some(1_100), Some(30)), &MOTTO, None);
    assert_eq!(
        got,
        Ok(vec![W::Preset {
            index: -1,
            name: None
        }])
    );
}

#[test]
fn a_preset_is_found_by_its_id_first() {
    let known = [
        KnownPreset {
            uid: "uid-a".into(),
            index: 0,
            name: "Filter".into(),
        },
        KnownPreset {
            uid: "uid-b".into(),
            index: 5,
            name: "Espresso".into(),
        },
    ];
    let target = GrinderSyncSettings {
        preset: Some(PresetRef {
            index: 1,
            uid: Some("uid-b".into()),
            name: Some("Old name".into()),
        }),
        ..GrinderSyncSettings::default()
    };
    let got = grinder_settings_writes(&target, &live(Some(1), None, None), &MOTTO, Some(&known));
    assert_eq!(
        got,
        Ok(vec![W::Preset {
            index: 5,
            name: Some("Espresso".into())
        }]),
        "moved to slot 5: slot 1 is another preset now"
    );
    let gone = GrinderSyncSettings {
        preset: Some(PresetRef {
            index: 1,
            uid: Some("uid-gone".into()),
            name: Some("Turkish".into()),
        }),
        grind_rpm: Some(1_200),
        ..GrinderSyncSettings::default()
    };
    assert_eq!(
        grinder_settings_writes(&gone, &live(Some(1), None, None), &MOTTO, Some(&known)),
        Err(SettingsRefusal::PresetMissing {
            preset: "preset \u{2018}Turkish\u{2019}".into()
        }),
        "a deleted preset refuses everything, the speeds too"
    );
}

#[test]
fn a_slot_is_selected_only_when_the_export_confirms_the_preset_in_it() {
    let espresso = GrinderSyncSettings {
        preset: Some(PresetRef {
            index: 1,
            uid: Some("uid-esp".into()),
            name: Some("Espresso".into()),
        }),
        grind_rpm: Some(1_200),
        ..GrinderSyncSettings::default()
    };
    let refusal = SettingsRefusal::PresetUnconfirmed {
        preset: "preset \u{2018}Espresso\u{2019}".into(),
    };
    let unconfirmed = Err(refusal.clone());
    // No export on this connection (failed, unanswered or not yet): slot 1
    // may hold another preset now, so nothing goes, the speed included.
    let at = live(Some(0), Some(900), None);
    assert_eq!(
        grinder_settings_writes(&espresso, &at, &MOTTO, None),
        unconfirmed
    );
    // A stored preset with no id can't be confirmed either.
    let mut no_uid = espresso.clone();
    no_uid.preset.as_mut().unwrap().uid = None;
    let known = [KnownPreset {
        uid: "uid-esp".into(),
        index: 1,
        name: "Espresso".into(),
    }];
    assert_eq!(
        grinder_settings_writes(&no_uid, &at, &MOTTO, Some(&known)),
        unconfirmed
    );
    assert_eq!(
        refusal.to_string(),
        "its presets couldn't be read to find preset \u{2018}Espresso\u{2019}"
    );
    // Confirmed: it goes.
    assert_eq!(
        grinder_settings_writes(&espresso, &at, &MOTTO, Some(&known)),
        Ok(vec![
            W::Preset {
                index: 1,
                name: Some("Espresso".into())
            },
            W::GrindRpm { rpm: 1_200 }
        ])
    );
    // Manual mode needs no export.
    let manual = GrinderSyncSettings {
        preset: Some(preset(MANUAL_PRESET)),
        ..GrinderSyncSettings::default()
    };
    assert!(grinder_settings_writes(&manual, &at, &MOTTO, None).is_ok());
}

#[test]
fn speeds_are_clamped_to_the_grinders_range_and_the_valid_parts_still_go() {
    let none = live(None, None, None);
    // 1600 grind rpm on a Motto 80 (500–1500): clamped; the feed still goes.
    assert_eq!(
        grinder_settings_writes(&rpm(Some(1_600), Some(30)), &none, &MOTTO, None),
        Ok(vec![W::GrindRpm { rpm: 1_500 }, W::FeedRpm { rpm: 30 }])
    );
    assert_eq!(
        grinder_settings_writes(&rpm(Some(100), Some(9)), &none, &MOTTO, None),
        Ok(vec![W::GrindRpm { rpm: 500 }, W::FeedRpm { rpm: 10 }])
    );
    assert_eq!(
        grinder_settings_writes(&rpm(Some(1_200), Some(66)), &none, &MOTTO, None),
        Ok(vec![W::GrindRpm { rpm: 1_200 }, W::FeedRpm { rpm: 65 }])
    );
    // Range edges are inclusive: kept as they are.
    for (grind, feed) in [(500, 10), (1_500, 65)] {
        assert_eq!(
            grinder_settings_writes(&rpm(Some(grind), Some(feed)), &none, &MOTTO, None),
            Ok(vec![W::GrindRpm { rpm: grind }, W::FeedRpm { rpm: feed }])
        );
    }
    // Clamped onto what the grinder shows already: nothing to write.
    assert_eq!(
        grinder_settings_writes(
            &rpm(Some(1_600), None),
            &live(None, Some(1_500), None),
            &MOTTO,
            None
        ),
        Ok(vec![])
    );
    // A part the grinder can't set is left out, the rest goes.
    let feed_only = GrinderSettable {
        grind_rpm: None,
        ..MOTTO
    };
    assert_eq!(
        grinder_settings_writes(&rpm(Some(1_200), Some(30)), &none, &feed_only, None),
        Ok(vec![W::FeedRpm { rpm: 30 }])
    );
    let p = GrinderSyncSettings {
        preset: Some(preset(1)),
        grind_rpm: Some(1_200),
        ..GrinderSyncSettings::default()
    };
    let no_presets = GrinderSettable {
        presets: None,
        ..MOTTO
    };
    assert_eq!(
        grinder_settings_writes(&p, &none, &no_presets, None),
        Ok(vec![W::GrindRpm { rpm: 1_200 }])
    );
    assert_eq!(
        grinder_settings_writes(&p, &none, &GrinderSettable::default(), None),
        Ok(vec![])
    );
    // A known preset on a slot past the grinder's last isn't on it.
    let known = [KnownPreset {
        uid: "u".into(),
        index: 10,
        name: "x".into(),
    }];
    let by_uid = GrinderSyncSettings {
        preset: Some(PresetRef {
            index: 0,
            uid: Some("u".into()),
            name: None,
        }),
        ..GrinderSyncSettings::default()
    };
    assert!(matches!(
        grinder_settings_writes(&by_uid, &none, &MOTTO, Some(&known)),
        Err(SettingsRefusal::PresetMissing { .. })
    ));
}

#[test]
fn each_step_is_checked_against_what_the_steps_before_it_left() {
    let before = live(Some(-1), Some(900), Some(40));
    let after_grind = grinder_expected_after(before, &W::GrindRpm { rpm: 1_200 });
    assert_eq!(after_grind, live(Some(-1), Some(1_200), Some(40)));
    assert!(grinder_reading_holds(&after_grind, &after_grind));
    // The feed turned on the grinder meanwhile: it doesn't hold.
    assert!(!grinder_reading_holds(
        &after_grind,
        &live(Some(-1), Some(1_200), Some(45))
    ));
    // After a preset write the speeds are the preset's: anything holds but
    // another preset.
    let after_preset = grinder_expected_after(
        before,
        &W::Preset {
            index: 3,
            name: None,
        },
    );
    assert_eq!(after_preset, live(Some(3), None, None));
    assert!(grinder_reading_holds(
        &after_preset,
        &live(Some(3), Some(1_100), Some(55))
    ));
    assert!(!grinder_reading_holds(
        &after_preset,
        &live(Some(4), Some(1_100), Some(55))
    ));
    assert!(!grinder_reading_holds(
        &after_preset,
        &live(None, Some(1_100), Some(55))
    ));
    let after_feed = grinder_expected_after(after_preset, &W::FeedRpm { rpm: 30 });
    assert_eq!(after_feed, live(Some(3), None, Some(30)));
    assert!(!grinder_reading_holds(
        &after_feed,
        &live(Some(3), Some(1_100), Some(31))
    ));
}

#[test]
fn undo_puts_back_only_what_still_holds_what_the_apply_set() {
    let before = live(Some(-1), Some(900), Some(40));
    let set = live(Some(-1), Some(1_200), Some(30));
    let undo = |after: &LiveGrinderSettings, now: &LiveGrinderSettings| {
        grinder_settings_undo(&before, Some(&preset(MANUAL_PRESET)), after, now)
    };
    assert_eq!(undo(&set, &set), rpm(Some(900), Some(40)));
    // Set to 1300 on the grinder since (even before any reading came back):
    // it stands.
    assert_eq!(
        undo(&set, &live(Some(-1), Some(1_300), Some(30))),
        rpm(None, Some(40))
    );
    // A part the apply didn't change isn't touched.
    let grind_only = live(Some(-1), Some(1_200), Some(40));
    assert_eq!(undo(&grind_only, &grind_only), rpm(Some(900), None));
    // An old value that wasn't reported can't be put back.
    assert_eq!(
        grinder_settings_undo(&live(Some(-1), None, Some(40)), None, &set, &set),
        rpm(None, Some(40))
    );
    assert!(undo(&before, &before).is_empty());
    // Another preset picked on the grinder since: its speeds are its own,
    // nothing goes back.
    assert!(undo(&set, &live(Some(2), Some(1_200), Some(30))).is_empty());
}

#[test]
fn a_preset_apply_is_undone_while_its_preset_holds_keeping_turned_speeds() {
    let before = live(Some(2), Some(900), Some(40));
    let old = PresetRef {
        index: 2,
        uid: Some("uid-old".into()),
        name: Some("Filter".into()),
    };
    // Preset 5 selected, 1200 written, the feed as preset 5 brought it.
    let after = live(Some(5), Some(1_200), Some(55));
    let undo = grinder_settings_undo(&before, Some(&old), &after, &after);
    assert_eq!(undo.preset, Some(old.clone()));
    assert_eq!(undo.grind_rpm, Some(900));
    assert_eq!(undo.feed_rpm, Some(40));
    // Written back through the same list: the preset, then both speeds.
    let known = [KnownPreset {
        uid: "uid-old".into(),
        index: 2,
        name: "Filter".into(),
    }];
    assert_eq!(
        grinder_settings_writes(&undo, &after, &MOTTO, Some(&known)),
        Ok(vec![
            W::Preset {
                index: 2,
                name: Some("Filter".into())
            },
            W::GrindRpm { rpm: 900 },
            W::FeedRpm { rpm: 40 }
        ])
    );
    // The grind turned to 1000 on preset 5 since: the old preset comes back
    // with its own feed; the grind is left to it, never 1000 carried over.
    let turned = live(Some(5), Some(1_000), Some(55));
    let undo = grinder_settings_undo(&before, Some(&old), &after, &turned);
    assert_eq!(undo.preset, Some(old.clone()));
    assert_eq!(undo.grind_rpm, None, "preset 5's grind isn't carried to 2");
    assert_eq!(undo.feed_rpm, Some(40));
    // A speed the apply left unknown counts as changed: left to the old
    // preset.
    let unknown = live(Some(5), Some(1_200), None);
    let undo = grinder_settings_undo(&before, Some(&old), &unknown, &after);
    assert_eq!((undo.grind_rpm, undo.feed_rpm), (Some(900), None));
    // Another preset picked on the grinder since: nothing.
    assert!(
        grinder_settings_undo(
            &before,
            Some(&old),
            &after,
            &live(Some(3), Some(1_200), Some(55))
        )
        .is_empty()
    );
    // The old preset wasn't reported: nothing (the speeds alone would land
    // on the new preset).
    assert!(
        grinder_settings_undo(&live(None, Some(900), Some(40)), None, &after, &after).is_empty()
    );
}

#[test]
fn the_summary_reads_in_write_order() {
    let writes = [
        W::Preset {
            index: 0,
            name: Some("French Press".into()),
        },
        W::GrindRpm { rpm: 1_200 },
        W::FeedRpm { rpm: 40 },
    ];
    assert_eq!(
        grinder_writes_summary(&writes),
        "preset \u{2018}French Press\u{2019}, 1200 rpm, feed 40 rpm"
    );
    assert_eq!(
        grinder_writes_summary(&[W::Preset {
            index: -1,
            name: None
        }]),
        "manual mode"
    );
    assert_eq!(
        grinder_writes_summary(&[W::Preset {
            index: 2,
            name: Some("  ".into())
        }]),
        "preset 3"
    );
}

// ── On the bag: saving, the editor's merge, the stored row, the pick ──

use crate::bag_grind::{
    AutoSaveInput, BagGrind, BagSelectInput, auto_save_shot_grind, merge_bag_grinds,
    resolve_bag_selection, save_bag_grind, save_bag_grind_with_settings,
};
use crate::bean::Bean;
use crate::grinder::Grinder;

const NOW: i64 = 1_700_000_000_000;

fn motto() -> Grinder {
    Grinder {
        id: "grinder:motto".into(),
        name: "Motto 80".into(),
        ..Grinder::default()
    }
}

fn row(settings: Option<GrinderSyncSettings>) -> BagGrind {
    BagGrind {
        grinder_id: "grinder:motto".into(),
        grinder_name: "Motto 80".into(),
        grind: "480".into(),
        starred: true,
        family: None,
        settings,
    }
}

fn bag(rows: Vec<BagGrind>) -> Bean {
    let mut b = Bean::new("bean:placeholder".into(), "Placeholder Blend".into(), 100);
    b.grinds = Some(rows);
    b
}

#[test]
fn brews_save_stores_the_settings_with_the_grind() {
    let s = rpm(Some(1_200), Some(30));
    let b = bag(vec![row(None)]);
    // Same grind, new settings: a change.
    let out = save_bag_grind_with_settings(&b, Some(&motto()), None, "480", Some(&s), NOW);
    assert!(out.changed);
    let saved = &out.bean.grinds.as_ref().unwrap()[0];
    assert_eq!(saved.settings.as_ref(), Some(&s));
    assert_eq!(saved.grind, "480");
    assert_eq!(out.bean.updated_at, NOW);
    // Saved again unchanged: nothing.
    let again =
        save_bag_grind_with_settings(&out.bean, Some(&motto()), None, "480.0", Some(&s), NOW + 1);
    assert!(!again.changed);
    // No settings, or none set: the stored ones stay.
    let kept = save_bag_grind(&out.bean, Some(&motto()), None, "500", NOW + 2).bean;
    assert_eq!(kept.grinds.as_ref().unwrap()[0].settings.as_ref(), Some(&s));
    let empty = GrinderSyncSettings::default();
    let kept = save_bag_grind_with_settings(
        &out.bean,
        Some(&motto()),
        None,
        "500",
        Some(&empty),
        NOW + 2,
    )
    .bean;
    assert_eq!(kept.grinds.as_ref().unwrap()[0].settings.as_ref(), Some(&s));
    // A blank grind still saves nothing, settings or not.
    assert!(!save_bag_grind_with_settings(&b, Some(&motto()), None, " ", Some(&s), NOW).changed);
    // A new row takes them.
    let fresh = bag(vec![]);
    let out = save_bag_grind_with_settings(&fresh, Some(&motto()), None, "480", Some(&s), NOW);
    assert_eq!(out.bean.grinds.unwrap()[0].settings, Some(s));
}

#[test]
fn a_save_keeps_a_newer_cremas_extras() {
    let stored: GrinderSyncSettings =
        serde_json::from_str(r#"{"grindRpm":900,"burrTemp":31}"#).unwrap();
    let b = bag(vec![row(Some(stored))]);
    let out = save_bag_grind_with_settings(
        &b,
        Some(&motto()),
        None,
        "480",
        Some(&rpm(Some(1_200), None)),
        NOW,
    );
    let saved = out.bean.grinds.unwrap()[0].settings.clone().unwrap();
    assert_eq!(saved.grind_rpm, Some(1_200));
    assert_eq!(saved.extra.get("burrTemp"), Some(&Value::from(31)));
}

#[test]
fn auto_save_saves_what_the_shot_ran_at() {
    let b = bag(vec![row(None)]);
    let input = AutoSaveInput {
        enabled: true,
        recorded_here: true,
        shot_bean_id: Some(b.id.clone()),
        shot_grinder_id: Some("grinder:motto".into()),
        shot_grinder_name: Some("Motto 80".into()),
        shot_grind: Some("480".into()),
        bag: Some(b),
        shot_brew_method: None,
        shot_grinder_settings: Some(rpm(Some(1_100), None)),
    };
    let out = auto_save_shot_grind(&input, NOW).expect("applies");
    assert!(out.changed);
    assert_eq!(
        out.bean.grinds.unwrap()[0].settings,
        Some(rpm(Some(1_100), None))
    );
}

#[test]
fn the_editor_merges_settings_and_grind_apart() {
    let base = vec![row(Some(rpm(Some(900), None)))];
    // Saved on Brew meanwhile: a new grind.
    let mut current = base.clone();
    current[0].grind = "500".into();
    // The editor changed only the settings.
    let mut edited = base.clone();
    edited[0].settings = Some(rpm(Some(1_200), Some(30)));
    let out = merge_bag_grinds(Some(&base), Some(&edited), Some(&current)).unwrap();
    assert_eq!(out[0].grind, "500", "Brew's grind stands");
    assert_eq!(out[0].settings, Some(rpm(Some(1_200), Some(30))));
    // And the other way: a grind edit leaves settings saved meanwhile.
    let mut current = base.clone();
    current[0].settings = Some(rpm(Some(1_000), None));
    let mut edited = base.clone();
    edited[0].grind = "470".into();
    let out = merge_bag_grinds(Some(&base), Some(&edited), Some(&current)).unwrap();
    assert_eq!(out[0].grind, "470");
    assert_eq!(out[0].settings, Some(rpm(Some(1_000), None)));
    // Cleared in the editor: cleared.
    let mut edited = base.clone();
    edited[0].settings = None;
    let out = merge_bag_grinds(Some(&base), Some(&edited), Some(&base)).unwrap();
    assert_eq!(out[0].settings, None);
}

/// #1100: a part changed elsewhere while the editor was open stays, unless
/// the editor changed that part, or the preset the speeds belong to.
#[test]
fn the_editor_merges_settings_a_part_at_a_time() {
    let merge = |base: Value, edited: Value, current: Value| {
        let rows = |v: Value| vec![row(coerce_grinder_settings(&v))];
        let out = merge_bag_grinds(Some(&rows(base)), Some(&rows(edited)), Some(&rows(current)));
        serde_json::to_value(&out.unwrap()[0].settings).unwrap()
    };
    let j = |s: &str| serde_json::from_str::<Value>(s).unwrap();
    assert_eq!(
        merge(
            j(r#"{"grindRpm":900,"feedRpm":30}"#),
            j(r#"{"grindRpm":1200,"feedRpm":30}"#),
            j(r#"{"grindRpm":900,"feedRpm":45,"burrTemp":31}"#),
        ),
        j(r#"{"grindRpm":1200,"feedRpm":45,"burrTemp":31}"#),
        "the feed saved meanwhile stays"
    );
    assert_eq!(
        merge(
            j(r#"{"grindRpm":900,"feedRpm":30}"#),
            j(r#"{"feedRpm":30}"#),
            j(r#"{"grindRpm":1000,"feedRpm":45}"#),
        ),
        j(r#"{"feedRpm":45}"#),
        "a part cleared in the editor goes"
    );
    assert_eq!(
        merge(
            j(r#"{"feedRpm":30}"#),
            j(r#"{"preset":{"index":3,"uid":"u-3"},"feedRpm":30}"#),
            j(r#"{"grindRpm":1000,"feedRpm":45}"#),
        ),
        j(r#"{"preset":{"index":3,"uid":"u-3"},"feedRpm":30}"#),
        "a changed preset comes with the editor's speeds"
    );
    assert_eq!(
        merge(
            j(r#"{"preset":{"index":1,"uid":"u-1"},"grindRpm":900,"feedRpm":30}"#),
            j(r#"{"preset":{"index":1,"uid":"u-1"},"grindRpm":1200,"feedRpm":30}"#),
            j(r#"{"preset":{"index":3,"uid":"u-3"},"grindRpm":700,"feedRpm":45}"#),
        ),
        j(r#"{"preset":{"index":1,"uid":"u-1"},"grindRpm":1200,"feedRpm":30}"#),
        "a speed typed for one preset never lands on one saved meanwhile"
    );
    assert_eq!(
        merge(
            j(r#"{"grindRpm":900,"feedRpm":"fast"}"#),
            j(r#"{"grindRpm":1200,"feedRpm":"fast"}"#),
            j(r#"{"grindRpm":900,"feedRpm":"fast"}"#),
        ),
        j(r#"{"grindRpm":1200,"feedRpm":"fast"}"#),
        "an unreadable part is kept"
    );
}

/// #1100: with the presets unread, Brew's Save leaves the settings of a bag
/// that has a preset whole, and never stores a slot alone, which would
/// refuse every later pick.
#[test]
fn brews_save_never_stores_a_slot_with_no_id() {
    let slot = |index, uid: Option<&str>| PresetRef {
        index,
        uid: uid.map(str::to_owned),
        name: None,
    };
    let with = |preset, grind| GrinderSyncSettings {
        preset: Some(preset),
        ..rpm(grind, None)
    };
    let save = |rows, live: &GrinderSyncSettings| {
        save_bag_grind_with_settings(&bag(rows), Some(&motto()), None, "480", Some(live), NOW)
    };
    let live = with(slot(2, None), Some(1_200));
    let settings = |out: crate::bag_grind::GrindSave| out.bean.grinds.unwrap()[0].settings.clone();

    let other_slot = row(Some(with(slot(3, Some("u-3")), Some(900))));
    // Any preset stored, the selected slot's included (it may have moved),
    // manual mode, or one this build can't read: the row's settings stay
    // whole, and a new grind is still saved.
    let unreadable = serde_json::from_str(r#"{"preset":"Espresso","grindRpm":900}"#).unwrap();
    for stored in [
        with(slot(3, Some("u-3")), Some(900)),
        with(slot(2, Some("u-2")), Some(900)),
        with(slot(MANUAL_PRESET, None), Some(900)),
        unreadable,
    ] {
        let rows = vec![row(Some(stored.clone()))];
        assert!(!save(rows.clone(), &live).changed, "{stored:?}");
        let out =
            save_bag_grind_with_settings(&bag(rows), Some(&motto()), None, "500", Some(&live), NOW);
        assert!(out.changed);
        assert_eq!(out.bean.grinds.as_ref().unwrap()[0].grind, "500");
        assert_eq!(settings(out), Some(stored));
    }
    // Once the slot has its id, or in manual mode, the new preset is saved.
    for known in [
        with(slot(2, Some("u-2")), Some(1_200)),
        with(slot(MANUAL_PRESET, None), Some(1_200)),
    ] {
        let out = settings(save(vec![other_slot.clone()], &known));
        assert_eq!(out, Some(known));
    }
    // No preset stored: the speeds only.
    let speeds = row(Some(rpm(Some(900), None)));
    let out = settings(save(vec![speeds], &live));
    assert_eq!(out, Some(rpm(Some(1_200), None)));
    assert_eq!(settings(save(vec![], &live)), Some(rpm(Some(1_200), None)));
    // Nothing but the unnamed slot: nothing to save.
    let bare = with(slot(2, None), None);
    assert!(!save(vec![other_slot], &bare).changed);
    assert_eq!(settings(save(vec![], &bare)), None);
    // Manual mode has no id and is stored.
    let manual = with(slot(MANUAL_PRESET, None), Some(1_200));
    assert_eq!(settings(save(vec![row(None)], &manual)), Some(manual));
}

#[test]
fn a_stored_row_is_read_leniently() {
    let raw = serde_json::json!({
        "preset": {"index": 3, "uid": "u-1", "name": "Espresso"},
        "grindRpm": 1200,
        "feedRpm": "fast",
        "burrTemp": 31
    });
    let s = coerce_grinder_settings(&raw).unwrap();
    assert_eq!(
        s.preset,
        Some(PresetRef {
            index: 3,
            uid: Some("u-1".into()),
            name: Some("Espresso".into())
        })
    );
    assert_eq!(s.grind_rpm, Some(1_200));
    assert_eq!(s.feed_rpm, None, "wrong type: left out");
    assert_eq!(s.extra.get("burrTemp"), Some(&Value::from(31)));
    let bad = serde_json::json!({"preset": {"index": 300}, "grindRpm": -5});
    let s = coerce_grinder_settings(&bad).unwrap();
    assert!(s.is_empty());
    // A preset with no index is no preset, never slot 0; and its speeds are
    // withheld, else they'd land on whatever preset is selected. All of it
    // is kept as stored.
    let no_index = serde_json::json!({
        "preset": {"name": "French Press", "uid": "u-1"},
        "grindRpm": 1200,
        "feedRpm": 30
    });
    let s = coerce_grinder_settings(&no_index).unwrap();
    assert!(s.is_empty(), "{s:?}");
    assert_eq!(serde_json::to_value(&s).unwrap(), no_index, "round-trips");
    let typed: GrinderSyncSettings =
        serde_json::from_str(r#"{"preset":{"name":"French Press"},"feedRpm":30}"#).unwrap();
    assert_eq!(typed.preset, None, "serde reads it the same way");
    assert_eq!(typed.feed_rpm, None);
    // A speed of the wrong type is unset and kept as stored; null is unset.
    let text = serde_json::json!({"grindRpm": "1200", "feedRpm": null});
    let s = coerce_grinder_settings(&text).unwrap();
    assert!(s.is_empty());
    assert_eq!(
        serde_json::to_value(&s).unwrap(),
        serde_json::json!({"grindRpm": "1200"})
    );
    // A save replaces what it sets, an unreadable stored part included,
    // and keeps the unknown keys.
    let stored = coerce_grinder_settings(&serde_json::json!({"grindRpm": "1200", "burrTemp": 31}));
    let saved = crate::bag_grind::save_bag_grind_with_settings(
        &bag(vec![BagGrind {
            settings: stored,
            ..row(None)
        }]),
        Some(&motto()),
        None,
        "480",
        Some(&rpm(Some(1_100), None)),
        NOW,
    );
    let json = serde_json::to_value(saved.bean.grinds.unwrap()[0].settings.clone()).unwrap();
    assert_eq!(json, serde_json::json!({"grindRpm": 1100, "burrTemp": 31}));
    let row: BagGrind = serde_json::from_str(
        r#"{"grinderId":"g","grind":"4","settings":{"preset":{"name":"French Press"}}}"#,
    )
    .unwrap();
    assert_eq!(row.settings.unwrap().preset, None);
    assert!(serde_json::from_str::<PresetRef>(r#"{"name":"French Press"}"#).is_err());
    assert!(coerce_grinder_settings(&serde_json::json!("1200")).is_none());
    // Through the bag's coerce.
    let bean = serde_json::json!({
        "id": "bean:x", "name": "X",
        "grinds": [{"grinderId": "grinder:motto", "grind": "480", "settings": {"grindRpm": 1100}}]
    });
    let b = crate::bean_coerce::coerce_bean(&bean, NOW).unwrap();
    assert_eq!(b.grinds.unwrap()[0].settings, Some(rpm(Some(1_100), None)));
}

#[test]
fn a_row_without_settings_is_stored_as_before() {
    let json = serde_json::to_string(&row(None)).unwrap();
    assert!(!json.contains("settings"), "{json}");
    let back: BagGrind =
        serde_json::from_str(r#"{"grinderId":"g","grinderName":"G","grind":"4","starred":false}"#)
            .unwrap();
    assert_eq!(back.settings, None);
}

fn pick_input(b: Bean, active_grinder: Option<&str>) -> BagSelectInput {
    BagSelectInput {
        bag: Some(b),
        active_grinder_id: active_grinder.map(str::to_owned),
        grinders: vec![
            motto(),
            Grinder {
                id: "grinder:other".into(),
                name: "Other Grinder".into(),
                ..Grinder::default()
            },
        ],
        ..BagSelectInput::default()
    }
}

#[test]
fn a_bag_pick_names_the_settings_for_the_grinder_active_after_it() {
    let s = GrinderSyncSettings {
        preset: Some(preset(2)),
        grind_rpm: Some(1_200),
        ..GrinderSyncSettings::default()
    };
    // The starred Motto becomes active: its settings go with the pick.
    let sel = resolve_bag_selection(&pick_input(
        bag(vec![row(Some(s.clone()))]),
        Some("grinder:other"),
    ));
    assert_eq!(
        sel.grinder_apply,
        Some(GrinderApplyTarget {
            bean_id: "bean:placeholder".into(),
            grinder_id: "grinder:motto".into(),
            grinder_name: "Motto 80".into(),
            family: None,
            recipe_id: None,
            model: None,
            settings: s.clone(),
        })
    );
    // Even when nothing else changes (the grind and grinder already match).
    let mut input = pick_input(bag(vec![row(Some(s.clone()))]), Some("grinder:motto"));
    input.grind = Some("480".into());
    let sel = resolve_bag_selection(&input);
    assert!(!sel.changed);
    assert!(sel.grinder_apply.is_some());
    // No settings, settings with nothing set, or no grinder: nothing.
    assert!(
        resolve_bag_selection(&pick_input(bag(vec![row(None)]), None))
            .grinder_apply
            .is_none()
    );
    let empty = row(Some(GrinderSyncSettings::default()));
    assert!(
        resolve_bag_selection(&pick_input(bag(vec![empty]), None))
            .grinder_apply
            .is_none()
    );
    let mut unstarred = row(Some(s.clone()));
    unstarred.starred = false;
    assert!(
        resolve_bag_selection(&pick_input(bag(vec![unstarred.clone()]), None))
            .grinder_apply
            .is_none(),
        "no grinder active"
    );
    assert!(
        resolve_bag_selection(&pick_input(bag(vec![unstarred]), Some("grinder:other")))
            .grinder_apply
            .is_none(),
        "another grinder active: the Motto's settings aren't its"
    );
    // Another family's row isn't this pick's.
    let mut v60 = row(Some(s.clone()));
    v60.family = Some("pourover".into());
    assert!(
        resolve_bag_selection(&pick_input(bag(vec![v60.clone()]), Some("grinder:motto")))
            .grinder_apply
            .is_none()
    );
    let mut hand = pick_input(bag(vec![v60]), Some("grinder:motto"));
    hand.family = Some("Pourover".into());
    assert_eq!(
        resolve_bag_selection(&hand)
            .grinder_apply
            .and_then(|t| t.family),
        Some("pourover".into()),
        "the target names the family its settings are for"
    );
    // Re-picking the selected bag changes nothing, the grinder included.
    let mut again = pick_input(bag(vec![row(Some(s))]), Some("grinder:motto"));
    again.active_bean_id = Some("bean:placeholder".into());
    assert!(resolve_bag_selection(&again).grinder_apply.is_none());
}

#[test]
fn a_backups_settings_must_be_well_formed() {
    use serde_json::json;
    for ok in [
        json!(null),
        json!({}),
        json!({"grindRpm": 1200, "feedRpm": null, "burrTemp": "x"}),
        json!({"preset": {"index": -1}}),
        json!({"preset": {"index": 2, "uid": "u", "name": null}}),
        json!({"preset": null}),
    ] {
        assert!(grinder_settings_well_formed(&ok), "{ok}");
    }
    for bad in [
        json!("1200"),
        json!({"grindRpm": "1200"}),
        json!({"feedRpm": -5}),
        json!({"grindRpm": 1.5}),
        json!({"preset": {"name": "French Press", "uid": "u-1"}}),
        json!({"preset": {"index": 300}}),
        json!({"preset": {"index": 2, "uid": 7}}),
        json!({"preset": 2}),
    ] {
        assert!(!grinder_settings_well_formed(&bad), "{bad}");
    }
    let row = |settings: Value| {
        json!({"id": "bean:x", "grinds": [
            {"grinderId": "a", "grind": "4"},
            {"grinderId": "b", "grind": "5", "settings": settings}
        ]})
    };
    assert!(bean_row_settings_well_formed(&row(
        json!({"grindRpm": 1200})
    )));
    assert!(!bean_row_settings_well_formed(&row(
        json!({"grindRpm": "1200"})
    )));
    assert!(bean_row_settings_well_formed(&json!({"id": "bean:x"})));
}
