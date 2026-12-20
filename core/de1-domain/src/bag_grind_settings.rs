//! The bag editor's grinder settings on a saved grind (grind-by-weight
//! GW3): what its Preset, Grind rpm and Feed rpm fields show, and what an
//! edit makes of the row's settings. Both shells call these; they keep no
//! rule of their own.
//!
//! A row's `settings` is plain JSON. The fields show what
//! [`coerce_grinder_settings`] reads (a part it can't read shows empty), and
//! an edit changes one part and keeps every other key as stored, a newer
//! Crema's included.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use typeshare::typeshare;

use crate::grinder_settings::{
    GrinderSettable, GrinderSyncSettings, MANUAL_PRESET, PresetRef, SettableRange,
    coerce_grinder_settings, settings_to_keep,
};

/// A preset in the connected grinder's export, as the editor lists it (the
/// shells pass the `GrinderPreset`s their `GrinderPresets` event carried;
/// the other fields are ignored).
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedPreset {
    /// The preset's id on the grinder.
    pub uid: String,
    /// Its name.
    pub name: String,
    /// Its slot, 0-based.
    pub index: u8,
}

/// One choice in the Preset field.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PresetChoice {
    /// The choice's key: `""` no preset, `"manual"`, a preset's uid, or
    /// `"slot:N"` for a stored preset without one.
    pub value: String,
    /// What the field shows ("Espresso", "Preset 3", "Filter (saved)").
    pub label: String,
}

/// What the bag editor shows for a row's grinder settings.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BagGrindSettingsView {
    /// The Preset field's choices, in order.
    pub choices: Vec<PresetChoice>,
    /// The choice the row holds.
    pub selected: String,
    /// The Grind rpm field, empty when unset or unreadable.
    pub grind_rpm: Option<u32>,
    /// The Feed rpm field, likewise.
    pub feed_rpm: Option<u32>,
}

/// An edit in the bag editor's grinder settings.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "content")]
pub enum BagGrindSettingsEdit {
    /// A Preset choice, by its [`PresetChoice::value`].
    Preset {
        /// The choice picked.
        value: String,
    },
    /// The Grind rpm field as typed.
    GrindRpm {
        /// The text.
        text: String,
    },
    /// The Feed rpm field as typed.
    FeedRpm {
        /// The text.
        text: String,
    },
    /// "Use the grinder's current settings": its parts over the row's.
    Live {
        /// What the grinder is set to now.
        settings: GrinderSyncSettings,
    },
}

/// What an edit made of the row's settings.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BagGrindSettingsEdited {
    /// The row's settings now; `None` when nothing is left (the row
    /// stores none).
    #[typeshare(serialized_as = "Option<Json>")]
    pub settings: Option<Value>,
    /// The edit changed them. `false` for text that isn't a speed (the
    /// field goes back to what the row holds) or a value already held.
    pub changed: bool,
}

const MANUAL: &str = "manual";

fn preset_label(name: Option<&str>, index: i8) -> String {
    match name.map(str::trim).filter(|n| !n.is_empty()) {
        Some(n) => n.to_owned(),
        None => format!("Preset {}", i16::from(index) + 1),
    }
}

fn stored_value(p: &PresetRef) -> String {
    if p.index == MANUAL_PRESET {
        MANUAL.to_owned()
    } else {
        p.uid.clone().unwrap_or_else(|| format!("slot:{}", p.index))
    }
}

/// Each choice with the preset it stores: none, manual mode, the export's
/// presets (stored with their uid, so the apply selects a slot only when
/// the export confirms it), and the stored preset when the export doesn't
/// list it (marked saved).
fn choices(
    stored: Option<&PresetRef>,
    exported: &[ExportedPreset],
) -> Vec<(PresetChoice, Option<PresetRef>)> {
    let choice = |value: String, label: String| PresetChoice { value, label };
    let mut out = vec![
        (choice(String::new(), "No preset".into()), None),
        (
            choice(MANUAL.into(), "Manual mode".into()),
            Some(PresetRef {
                index: MANUAL_PRESET,
                uid: None,
                name: None,
            }),
        ),
    ];
    for p in exported {
        let Ok(index) = i8::try_from(p.index) else {
            continue;
        };
        out.push((
            choice(p.uid.clone(), preset_label(Some(&p.name), index)),
            Some(PresetRef {
                index,
                uid: Some(p.uid.clone()),
                name: Some(p.name.clone()),
            }),
        ));
    }
    // Manual mode's value is "manual", already listed.
    if let Some(s) = stored {
        let value = stored_value(s);
        if !out.iter().any(|(c, _)| c.value == value) {
            let label = format!("{} (saved)", preset_label(s.name.as_deref(), s.index));
            out.push((choice(value, label), Some(s.clone())));
        }
    }
    out
}

/// What the bag editor shows for a row's stored `settings` (`None` when
/// the row has none), with the connected grinder's `exported` presets when
/// it is this row's grinder.
#[must_use]
pub fn bag_grind_settings_view(
    settings: Option<&Value>,
    exported: &[ExportedPreset],
) -> BagGrindSettingsView {
    let read = settings
        .and_then(coerce_grinder_settings)
        .unwrap_or_default();
    BagGrindSettingsView {
        choices: choices(read.preset.as_ref(), exported)
            .into_iter()
            .map(|(c, _)| c)
            .collect(),
        selected: read.preset.as_ref().map(stored_value).unwrap_or_default(),
        grind_rpm: read.grind_rpm,
        feed_rpm: read.feed_rpm,
    }
}

/// A typed speed: `Some(Some(n))` a whole number clamped to `range` (as the
/// grinder would take it), `Some(None)` empty (unset), `None` not a speed.
fn rpm_from_text(text: &str, range: SettableRange) -> Option<Option<u32>> {
    let t = text.trim();
    if t.is_empty() {
        return Some(None);
    }
    if !t.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    // Digits only: too long for a u32 is above the range.
    let n = t.parse::<u32>().unwrap_or(u32::MAX);
    Some(Some(n.clamp(range.min, range.max)))
}

fn set_part(obj: &mut Map<String, Value>, key: &str, value: Option<Value>) {
    match value {
        Some(v) => {
            obj.insert(key.to_owned(), v);
        }
        None => {
            obj.remove(key);
        }
    }
}

fn to_value<T: Serialize>(v: &T) -> Option<Value> {
    serde_json::to_value(v).ok()
}

/// What `edit` makes of a row's stored `settings`, for a grinder that can
/// set `settable` (a part it can't set is never written), with the
/// connected grinder's `exported` presets as the Preset field listed them.
#[must_use]
pub fn edit_bag_grind_settings(
    settings: Option<&Value>,
    edit: &BagGrindSettingsEdit,
    settable: &GrinderSettable,
    exported: &[ExportedPreset],
) -> BagGrindSettingsEdited {
    let unchanged = || BagGrindSettingsEdited {
        settings: settings.cloned(),
        changed: false,
    };
    let mut obj = settings
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let rpm = |text: &str, range: Option<SettableRange>| range.and_then(|r| rpm_from_text(text, r));
    match edit {
        BagGrindSettingsEdit::Preset { value } => {
            if settable.presets.is_none() {
                return unchanged();
            }
            let read = settings
                .and_then(coerce_grinder_settings)
                .unwrap_or_default();
            let Some((_, preset)) = choices(read.preset.as_ref(), exported)
                .into_iter()
                .find(|(c, _)| &c.value == value)
            else {
                return unchanged();
            };
            set_part(&mut obj, "preset", preset.as_ref().and_then(to_value));
        }
        BagGrindSettingsEdit::GrindRpm { text } => {
            let Some(v) = rpm(text, settable.grind_rpm) else {
                return unchanged();
            };
            set_part(&mut obj, "grindRpm", v.map(Value::from));
        }
        BagGrindSettingsEdit::FeedRpm { text } => {
            let Some(v) = rpm(text, settable.feed_rpm) else {
                return unchanged();
            };
            set_part(&mut obj, "feedRpm", v.map(Value::from));
        }
        BagGrindSettingsEdit::Live { settings: live } => {
            if live.preset.is_some() && settable.presets.is_some() {
                let stored = settings.and_then(coerce_grinder_settings);
                let keep = settings_to_keep(live, stored.as_ref()).preset;
                set_part(&mut obj, "preset", keep.as_ref().and_then(to_value));
            }
            if let Some(n) = live.grind_rpm.filter(|_| settable.grind_rpm.is_some()) {
                set_part(&mut obj, "grindRpm", Some(Value::from(n)));
            }
            if let Some(n) = live.feed_rpm.filter(|_| settable.feed_rpm.is_some()) {
                set_part(&mut obj, "feedRpm", Some(Value::from(n)));
            }
        }
    }
    let next = (!obj.is_empty()).then_some(Value::Object(obj));
    let changed = next.as_ref() != settings;
    BagGrindSettingsEdited {
        settings: next,
        changed,
    }
}

fn parse<T: serde::de::DeserializeOwned>(json: &str) -> Result<T, String> {
    serde_json::from_str(json).map_err(|e| e.to_string())
}

fn to_json<T: Serialize>(value: &T) -> Result<String, String> {
    serde_json::to_string(value).map_err(|e| e.to_string())
}

/// JSON-bridged [`bag_grind_settings_view`]: the row's settings JSON (or
/// `null`) and an `ExportedPreset[]` JSON (or `null`) in, a
/// `BagGrindSettingsView` JSON out.
///
/// # Errors
/// The JSON parse error string on malformed input.
pub fn bag_grind_settings_view_json(
    settings_json: &str,
    presets_json: &str,
) -> Result<String, String> {
    let settings: Option<Value> = parse(settings_json)?;
    let presets: Option<Vec<ExportedPreset>> = parse(presets_json)?;
    to_json(&bag_grind_settings_view(
        settings.as_ref(),
        presets.as_deref().unwrap_or_default(),
    ))
}

/// JSON-bridged [`edit_bag_grind_settings`]: the row's settings JSON (or
/// `null`), a `BagGrindSettingsEdit` JSON, the row grinder's catalogue id
/// (what it can set, [`crate::grinder_settable_for`]) and an
/// `ExportedPreset[]` JSON (or `null`) in, a `BagGrindSettingsEdited` JSON
/// out. A grinder Crema can't set changes nothing.
///
/// # Errors
/// The JSON parse error string on malformed input.
pub fn edit_bag_grind_settings_json(
    settings_json: &str,
    edit_json: &str,
    preset_id: Option<&str>,
    presets_json: &str,
) -> Result<String, String> {
    let settings: Option<Value> = parse(settings_json)?;
    let edit: BagGrindSettingsEdit = parse(edit_json)?;
    let presets: Option<Vec<ExportedPreset>> = parse(presets_json)?;
    let settable = crate::grinder_settings::grinder_settable_for(preset_id).unwrap_or_default();
    to_json(&edit_bag_grind_settings(
        settings.as_ref(),
        &edit,
        &settable,
        presets.as_deref().unwrap_or_default(),
    ))
}

#[cfg(test)]
#[path = "bag_grind_settings_tests.rs"]
mod tests;
