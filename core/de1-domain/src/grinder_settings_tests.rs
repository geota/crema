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
            uid: None,
            name: Some("Espresso".into()),
        }),
        grind_rpm: Some(1_200),
        feed_rpm: Some(30),
        ..GrinderSyncSettings::default()
    };
    // The reading already shows the speeds, but selecting the preset moves
    // them: both go after it.
    let got = grinder_settings_writes(
        &target,
        &live(Some(-1), Some(1_200), Some(30)),
        &MOTTO,
        None,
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
    let got = grinder_settings_writes(&target, &live(Some(3), Some(1_100), Some(30)), &MOTTO, None);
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
    // Presets unknown (the export failed): the stored slot.
    let got = grinder_settings_writes(&gone, &live(Some(0), Some(1_200), None), &MOTTO, None);
    assert_eq!(
        got,
        Ok(vec![
            W::Preset {
                index: 1,
                name: Some("Turkish".into())
            },
            W::GrindRpm { rpm: 1_200 }
        ])
    );
}

#[test]
fn a_target_the_grinder_cant_take_refuses_before_anything_is_written() {
    let none = GrinderSettable::default();
    assert_eq!(
        grinder_settings_writes(
            &rpm(Some(1_200), None),
            &live(None, None, None),
            &none,
            None
        ),
        Err(SettingsRefusal::Unsupported {
            part: "grind rpm".into()
        })
    );
    assert_eq!(
        grinder_settings_writes(&rpm(None, Some(30)), &live(None, None, None), &none, None),
        Err(SettingsRefusal::Unsupported {
            part: "feed rpm".into()
        })
    );
    let p = GrinderSyncSettings {
        preset: Some(preset(1)),
        ..GrinderSyncSettings::default()
    };
    assert_eq!(
        grinder_settings_writes(&p, &live(None, None, None), &none, None),
        Err(SettingsRefusal::Unsupported {
            part: "preset".into()
        })
    );
    // Range edges are inclusive.
    for ok in [500, 1_500] {
        assert!(
            grinder_settings_writes(&rpm(Some(ok), None), &live(None, None, None), &MOTTO, None)
                .is_ok()
        );
    }
    for ok in [10, 65] {
        assert!(
            grinder_settings_writes(&rpm(None, Some(ok)), &live(None, None, None), &MOTTO, None)
                .is_ok()
        );
    }
    let out = grinder_settings_writes(
        &rpm(Some(1_200), Some(66)),
        &live(None, None, None),
        &MOTTO,
        None,
    );
    assert_eq!(
        out,
        Err(SettingsRefusal::OutOfRange {
            part: "feed rpm".into(),
            value: 66,
            range: SettableRange { min: 10, max: 65 }
        }),
        "the speed in range isn't written either"
    );
    assert_eq!(
        out.unwrap_err().to_string(),
        "66 is outside its feed rpm range (10\u{2013}65)"
    );
    for bad in [499, 1_501] {
        assert!(matches!(
            grinder_settings_writes(&rpm(Some(bad), None), &live(None, None, None), &MOTTO, None),
            Err(SettingsRefusal::OutOfRange { .. })
        ));
    }
    assert!(matches!(
        grinder_settings_writes(&rpm(None, Some(9)), &live(None, None, None), &MOTTO, None),
        Err(SettingsRefusal::OutOfRange { .. })
    ));
    // Slots past the grinder's last, and negative ones other than manual.
    for bad in [10, 11, -2] {
        let p = GrinderSyncSettings {
            preset: Some(preset(bad)),
            ..GrinderSyncSettings::default()
        };
        assert!(
            matches!(
                grinder_settings_writes(&p, &live(None, None, None), &MOTTO, None),
                Err(SettingsRefusal::PresetMissing { .. })
            ),
            "{bad}"
        );
    }
    let last = GrinderSyncSettings {
        preset: Some(preset(9)),
        ..GrinderSyncSettings::default()
    };
    assert!(grinder_settings_writes(&last, &live(None, None, None), &MOTTO, None).is_ok());
    // A known preset on a slot past the count.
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
        grinder_settings_writes(&by_uid, &live(None, None, None), &MOTTO, Some(&known)),
        Err(SettingsRefusal::PresetMissing { .. })
    ));
}

#[test]
fn undo_puts_back_only_what_still_holds_what_the_apply_set() {
    let before = live(Some(-1), Some(900), Some(40));
    let wrote = [W::GrindRpm { rpm: 1_200 }, W::FeedRpm { rpm: 30 }];
    assert_eq!(
        grinder_settings_undo(&before, &wrote, &live(Some(-1), Some(1_200), Some(30))),
        rpm(Some(900), Some(40))
    );
    // The speed was turned on the grinder since: it stands.
    assert_eq!(
        grinder_settings_undo(&before, &wrote, &live(Some(-1), Some(1_000), Some(30))),
        rpm(None, Some(40))
    );
    // A part that wasn't written isn't touched.
    assert_eq!(
        grinder_settings_undo(&before, &wrote[..1], &live(Some(-1), Some(1_200), Some(30))),
        rpm(Some(900), None)
    );
    // An old value that wasn't reported can't be put back.
    assert_eq!(
        grinder_settings_undo(
            &live(Some(-1), None, Some(40)),
            &wrote,
            &live(Some(-1), Some(1_200), Some(30))
        ),
        rpm(None, Some(40))
    );
    assert!(grinder_settings_undo(&before, &[], &before).is_empty());
}

#[test]
fn a_preset_apply_is_undone_whole_while_its_preset_holds() {
    let before = live(Some(2), Some(900), Some(40));
    let wrote = [
        W::Preset {
            index: 5,
            name: None,
        },
        W::GrindRpm { rpm: 1_200 },
    ];
    let undo = grinder_settings_undo(&before, &wrote, &live(Some(5), Some(1_000), Some(55)));
    assert_eq!(undo.preset, Some(preset(2)));
    assert_eq!(undo.grind_rpm, Some(900));
    assert_eq!(undo.feed_rpm, Some(40));
    // Written back through the same list: the preset, then both speeds.
    let writes =
        grinder_settings_writes(&undo, &live(Some(5), Some(1_000), Some(55)), &MOTTO, None);
    assert_eq!(
        writes,
        Ok(vec![
            W::Preset {
                index: 2,
                name: None
            },
            W::GrindRpm { rpm: 900 },
            W::FeedRpm { rpm: 40 }
        ])
    );
    // Another preset picked on the grinder since: nothing.
    assert!(
        grinder_settings_undo(&before, &wrote, &live(Some(3), Some(1_200), Some(55))).is_empty()
    );
    // The old preset wasn't reported: nothing (the speeds alone would land
    // on the new preset).
    assert!(
        grinder_settings_undo(
            &live(None, Some(900), Some(40)),
            &wrote,
            &live(Some(5), Some(1_200), Some(55))
        )
        .is_empty()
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
    assert!(resolve_bag_selection(&hand).grinder_apply.is_some());
    // Re-picking the selected bag changes nothing, the grinder included.
    let mut again = pick_input(bag(vec![row(Some(s))]), Some("grinder:motto"));
    again.active_bean_id = Some("bean:placeholder".into());
    assert!(resolve_bag_selection(&again).grinder_apply.is_none());
}
