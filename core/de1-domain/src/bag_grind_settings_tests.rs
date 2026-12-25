//! The bag editor's grinder settings fields: what they show, and what an
//! edit makes of the row (one part changed, every other key kept, speeds
//! whole and clamped, only what the grinder can set).

use serde_json::{Value, json};

use super::*;
use crate::grinder_settings::grinder_settable_for;

const U: &str = "0123456789abcdef0123456789abcdef";

fn motto() -> GrinderSettable {
    grinder_settable_for(Some("bookoo-motto-80")).expect("the Motto is settable")
}

fn espresso() -> Vec<ExportedPreset> {
    vec![ExportedPreset {
        uid: U.into(),
        name: "Espresso".into(),
        index: 2,
    }]
}

fn edit(settings: Option<Value>, e: BagGrindSettingsEdit) -> BagGrindSettingsEdited {
    edit_bag_grind_settings(settings.as_ref(), &e, &motto(), &espresso())
}

fn text(t: &str) -> String {
    t.to_owned()
}

#[test]
fn the_fields_show_what_the_core_reads_and_nothing_else() {
    let v = bag_grind_settings_view(Some(&json!({"grindRpm": 1200, "feedRpm": "40"})), &[]);
    assert_eq!((v.grind_rpm, v.feed_rpm), (Some(1200), None));
    assert_eq!(v.selected, "");
    // A preset it can't read withholds the speeds (as an apply would).
    let v = bag_grind_settings_view(Some(&json!({"grindRpm": 1200, "preset": {"uid": U}})), &[]);
    assert_eq!((v.grind_rpm, v.selected.as_str()), (None, ""));
    let none = bag_grind_settings_view(None, &[]);
    assert_eq!((none.grind_rpm, none.feed_rpm), (None, None));
}

#[test]
fn the_preset_field_lists_none_manual_the_export_and_a_stored_one_it_does_not_list() {
    let other = "x".repeat(32);
    let stored = json!({"preset": {"index": 4, "uid": other, "name": "Filter"}});
    let v = bag_grind_settings_view(Some(&stored), &espresso());
    let labels: Vec<_> = v.choices.iter().map(|c| c.label.as_str()).collect();
    assert_eq!(
        labels,
        ["No preset", "Manual mode", "Espresso", "Filter (saved)"]
    );
    assert_eq!(v.selected, other);
    // A listed one isn't repeated; manual is its own choice.
    let listed = bag_grind_settings_view(
        Some(&json!({"preset": {"index": 2, "uid": U}})),
        &espresso(),
    );
    assert_eq!((listed.choices.len(), listed.selected.as_str()), (3, U));
    let manual = bag_grind_settings_view(Some(&json!({"preset": {"index": -1}})), &[]);
    assert_eq!(manual.selected, "manual");
    // No uid and no name: by slot.
    let slot = bag_grind_settings_view(Some(&json!({"preset": {"index": 0}})), &[]);
    assert_eq!(slot.selected, "slot:0");
    assert_eq!(
        slot.choices.last().map(|c| c.label.as_str()),
        Some("Preset 1 (saved)")
    );
}

#[test]
fn picking_a_preset_stores_it_with_its_uid_and_keeps_every_other_key() {
    let out = edit(
        Some(json!({"burrTemp": 1, "grindRpm": 900})),
        BagGrindSettingsEdit::Preset { value: U.into() },
    );
    assert!(out.changed);
    assert_eq!(
        out.settings,
        Some(
            json!({"burrTemp": 1, "grindRpm": 900, "preset": {"index": 2, "uid": U, "name": "Espresso"}})
        )
    );
    let manual = edit(
        None,
        BagGrindSettingsEdit::Preset {
            value: "manual".into(),
        },
    );
    assert_eq!(manual.settings, Some(json!({"preset": {"index": -1}})));
    // "No preset" removes it; the last part gone leaves no settings.
    let cleared = edit(
        Some(json!({"preset": {"index": -1}})),
        BagGrindSettingsEdit::Preset {
            value: String::new(),
        },
    );
    assert_eq!((cleared.settings, cleared.changed), (None, true));
    // A choice that isn't listed changes nothing.
    let unknown = edit(
        None,
        BagGrindSettingsEdit::Preset {
            value: "nope".into(),
        },
    );
    assert_eq!((unknown.settings, unknown.changed), (None, false));
}

#[test]
fn a_typed_speed_is_whole_and_clamped_empty_unsets_and_anything_else_is_ignored() {
    let at = |t: &str| {
        edit(
            Some(json!({"x": 1})),
            BagGrindSettingsEdit::GrindRpm { text: text(t) },
        )
    };
    assert_eq!(
        at(" 1200 ").settings,
        Some(json!({"x": 1, "grindRpm": 1200}))
    );
    assert_eq!(at("100").settings, Some(json!({"x": 1, "grindRpm": 500})));
    assert_eq!(
        at("99999999999999999999").settings,
        Some(json!({"x": 1, "grindRpm": 1500}))
    );
    for bad in ["12.5", "fast", "-3"] {
        let out = at(bad);
        assert_eq!(
            (out.settings, out.changed),
            (Some(json!({"x": 1})), false),
            "{bad}"
        );
    }
    let feed = edit(
        Some(json!({"feedRpm": 30})),
        BagGrindSettingsEdit::FeedRpm {
            text: String::new(),
        },
    );
    assert_eq!((feed.settings, feed.changed), (None, true));
    let feed = edit(None, BagGrindSettingsEdit::FeedRpm { text: text("90") });
    assert_eq!(feed.settings, Some(json!({"feedRpm": 65})));
    let same = edit(
        Some(json!({"grindRpm": 1200})),
        BagGrindSettingsEdit::GrindRpm { text: text("1200") },
    );
    assert!(!same.changed);
}

#[test]
fn the_grinders_current_settings_go_over_the_rows() {
    let live = GrinderSyncSettings {
        preset: Some(PresetRef {
            index: MANUAL_PRESET,
            uid: None,
            name: None,
        }),
        grind_rpm: Some(1100),
        ..GrinderSyncSettings::default()
    };
    let out = edit(
        Some(json!({"burrTemp": 1, "feedRpm": 20})),
        BagGrindSettingsEdit::Live { settings: live },
    );
    assert_eq!(
        out.settings,
        Some(json!({"burrTemp": 1, "feedRpm": 20, "grindRpm": 1100, "preset": {"index": -1}}))
    );
}

/// #1100: a slot the grinder's presets didn't name is never stored; the
/// row's own preset stays when it is that slot's.
#[test]
fn a_slot_with_no_id_is_not_taken_from_the_grinder() {
    let live = GrinderSyncSettings {
        preset: Some(PresetRef {
            index: 2,
            uid: None,
            name: None,
        }),
        grind_rpm: Some(1100),
        ..GrinderSyncSettings::default()
    };
    let take = |row| {
        edit(
            row,
            BagGrindSettingsEdit::Live {
                settings: live.clone(),
            },
        )
        .settings
    };
    assert_eq!(take(None), Some(json!({"grindRpm": 1100})));
    assert_eq!(
        take(Some(json!({"preset": {"index": 2, "uid": U}}))),
        Some(json!({"preset": {"index": 2, "uid": U}, "grindRpm": 1100}))
    );
    assert_eq!(
        take(Some(json!({"preset": {"index": 3, "uid": U}}))),
        Some(json!({"grindRpm": 1100}))
    );
}

#[test]
fn a_grinder_crema_cannot_set_gets_nothing_written() {
    let none = GrinderSettable::default();
    for e in [
        BagGrindSettingsEdit::Preset {
            value: "manual".into(),
        },
        BagGrindSettingsEdit::GrindRpm { text: text("1200") },
        BagGrindSettingsEdit::FeedRpm { text: text("40") },
        BagGrindSettingsEdit::Live {
            settings: GrinderSyncSettings {
                grind_rpm: Some(1200),
                ..GrinderSyncSettings::default()
            },
        },
    ] {
        let out = edit_bag_grind_settings(None, &e, &none, &[]);
        assert_eq!((out.settings, out.changed), (None, false), "{e:?}");
    }
    let json = edit_bag_grind_settings_json(
        "null",
        r#"{"type":"GrindRpm","content":{"text":"1200"}}"#,
        Some("niche-zero"),
        "null",
    )
    .expect("valid input");
    assert_eq!(json, r#"{"settings":null,"changed":false}"#);
}

#[test]
fn the_json_bridges_take_the_shells_shapes() {
    // The shells pass the GrinderPresets event's presets as they are.
    let presets = format!(
        r#"[{{"uid":"{U}","name":"Espresso","index":2,"blade_gap":300,"grind_rpm":1200,"feed_rpm":30,"total_grinds":3}}]"#
    );
    let view = bag_grind_settings_view_json(
        r#"{"preset":{"index":2,"uid":"0123456789abcdef0123456789abcdef"}}"#,
        &presets,
    )
    .expect("valid input");
    assert!(
        view.contains(r#""selected":"0123456789abcdef0123456789abcdef""#),
        "{view}"
    );
    let out = edit_bag_grind_settings_json(
        r#"{"burrTemp":1}"#,
        r#"{"type":"FeedRpm","content":{"text":"40"}}"#,
        Some("bookoo-motto-80"),
        "null",
    )
    .expect("valid input");
    assert_eq!(
        out,
        r#"{"settings":{"burrTemp":1,"feedRpm":40},"changed":true}"#
    );
}

#[test]
fn only_the_parts_the_grinder_can_set_are_taken_from_it() {
    // A grinder that sets speeds but holds no presets.
    let speeds_only = GrinderSettable {
        presets: None,
        ..motto()
    };
    let live = GrinderSyncSettings {
        preset: Some(PresetRef {
            index: 3,
            uid: Some(U.into()),
            name: None,
        }),
        grind_rpm: Some(1000),
        ..GrinderSyncSettings::default()
    };
    let out = edit_bag_grind_settings(
        None,
        &BagGrindSettingsEdit::Live { settings: live },
        &speeds_only,
        &[],
    );
    assert_eq!(out.settings, Some(json!({"grindRpm": 1000})));
}

#[test]
fn manual_mode_is_one_choice_never_a_saved_one_too() {
    let v = bag_grind_settings_view(Some(&json!({"preset": {"index": -1}})), &[]);
    let labels: Vec<_> = v.choices.iter().map(|c| c.label.as_str()).collect();
    assert_eq!(labels, ["No preset", "Manual mode"]);
}
