//! # grinder_settings
//!
//! The grinder's machine settings saved on a bag (grind-by-weight "v1:
//! settings sync", GW2): the preset, the grinding speed and the feeder speed,
//! how a bag's and a recipe's settings resolve into one target, what a target
//! takes to write against the grinder's live reading, and what an Undo
//! writes back.
//!
//! Pure: the apply queue that sends the writes lives on the core's grinder
//! slot (`de1-app`), behind the one write gate.
//!
//! **The order** is the preset first, then the speed overrides: a preset
//! holds its own speeds (Motto 80 official §10.1), so "a preset and 1200 rpm"
//! means "select the preset, then override the speed".
//!
//! **Nothing is guessed.** A setting the grinder can't take, a speed out of
//! its range or a preset that isn't on it refuses the whole target before
//! anything is written, so no apply is left half done by a value it was
//! never going to take.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use typeshare::typeshare;

/// The manual mode's preset index (the Motto's "N mode").
pub const MANUAL_PRESET: i8 = -1;

/// A grinder preset as a bag stores it.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PresetRef {
    /// The preset's slot on the grinder, 0-based; [`MANUAL_PRESET`] (`-1`)
    /// is the manual mode.
    pub index: i8,
    /// The preset's id on the grinder, when it was known at save. A preset
    /// is found by this id first, so a reordered preset is still the one
    /// picked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uid: Option<String>,
    /// The preset's name when saved, for display.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// The grinder settings a bag (or a recipe, per grinder model) holds. Each
/// part is optional: an unset part leaves the grinder as it is.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GrinderSyncSettings {
    /// The preset to select, first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preset: Option<PresetRef>,
    /// The grinding speed, rpm.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grind_rpm: Option<u32>,
    /// The bean-feeder speed, rpm.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feed_rpm: Option<u32>,
    /// Fields from a newer Crema, kept on save.
    #[serde(flatten)]
    #[typeshare(skip)]
    pub extra: Map<String, Value>,
}

impl GrinderSyncSettings {
    /// No part is set (kept extras don't count): nothing to send.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.preset.is_none() && self.grind_rpm.is_none() && self.feed_rpm.is_none()
    }
}

/// A stored row's settings, read leniently (`bean_coerce`): a part with the
/// wrong type or out of range is left out, unknown keys are kept as extras,
/// and anything but an object is `None`.
#[must_use]
pub fn coerce_grinder_settings(raw: &Value) -> Option<GrinderSyncSettings> {
    let obj = raw.as_object()?;
    let rpm = |key: &str| {
        obj.get(key)
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
    };
    let text =
        |o: &Map<String, Value>, key: &str| o.get(key).and_then(Value::as_str).map(str::to_owned);
    let preset = obj.get("preset").and_then(Value::as_object).and_then(|p| {
        let index = p.get("index").and_then(Value::as_i64)?;
        Some(PresetRef {
            index: i8::try_from(index).ok()?,
            uid: text(p, "uid"),
            name: text(p, "name"),
        })
    });
    let extra = obj
        .iter()
        .filter(|(k, _)| !matches!(k.as_str(), "preset" | "grindRpm" | "feedRpm"))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    Some(GrinderSyncSettings {
        preset,
        grind_rpm: rpm("grindRpm"),
        feed_rpm: rpm("feedRpm"),
        extra,
    })
}

/// The settings to send: each part from the recipe when it sets it, else
/// from the bag (precedence recipe > bag, field by field). The recipe's
/// settings are the ones for the connected grinder's model; with none
/// (`None`) the bag's apply alone. Kept extras are not part of a target.
#[must_use]
pub fn resolve_grinder_settings(
    recipe: Option<&GrinderSyncSettings>,
    bag: Option<&GrinderSyncSettings>,
) -> GrinderSyncSettings {
    let pick =
        |f: fn(&GrinderSyncSettings) -> Option<u32>| recipe.and_then(f).or_else(|| bag.and_then(f));
    GrinderSyncSettings {
        preset: recipe
            .and_then(|r| r.preset.clone())
            .or_else(|| bag.and_then(|b| b.preset.clone())),
        grind_rpm: pick(|s| s.grind_rpm),
        feed_rpm: pick(|s| s.feed_rpm),
        extra: Map::new(),
    }
}

/// What a pick asks the grinder to be set to (grind-by-weight GW2): the
/// resolved settings and the selection they belong to. The core's apply
/// queue sends them only to the grinder linked to `grinder_id`, while Brew
/// still has this bag and grinder selected.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GrinderApplyTarget {
    /// The bag picked.
    pub bean_id: String,
    /// The grinder record the settings are for (the active grinder after the
    /// pick).
    pub grinder_id: String,
    /// Its name, for the message ("Motto 80 set to 1200 rpm").
    pub grinder_name: String,
    /// What to set.
    pub settings: GrinderSyncSettings,
}

/// What the grinder reports now, as far as settings go: the selected preset
/// ([`MANUAL_PRESET`] for manual mode) and the two speeds. `None` = not
/// reported.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LiveGrinderSettings {
    /// The selected preset, or [`MANUAL_PRESET`].
    pub preset: Option<i8>,
    /// The grinding speed, rpm.
    pub grind_rpm: Option<u32>,
    /// The bean-feeder speed, rpm.
    pub feed_rpm: Option<u32>,
}

/// A settable range, inclusive.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettableRange {
    /// Smallest value.
    pub min: u32,
    /// Largest value.
    pub max: u32,
}

/// What the connected grinder accepts (its `GrinderCommands`, as far as
/// settings go). `None` = it can't set that part.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GrinderSettable {
    /// The grinding speed's range.
    pub grind_rpm: Option<SettableRange>,
    /// The feeder speed's range.
    pub feed_rpm: Option<SettableRange>,
    /// How many presets it holds; selecting one needs this.
    pub presets: Option<u8>,
}

/// One preset on the grinder, by its id (from the grinder's preset export).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownPreset {
    /// The preset's id.
    pub uid: String,
    /// Its slot now, 0-based.
    pub index: u8,
    /// Its name now.
    pub name: String,
}

/// One write to the grinder, in the order it goes out.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "content")]
pub enum GrinderSettingWrite {
    /// Select a preset ([`MANUAL_PRESET`] = manual mode).
    Preset {
        /// The slot.
        index: i8,
        /// Its name, for the message, when known.
        name: Option<String>,
    },
    /// Set the grinding speed.
    GrindRpm {
        /// rpm.
        rpm: u32,
    },
    /// Set the bean-feeder speed.
    FeedRpm {
        /// rpm.
        rpm: u32,
    },
}

/// Why a target can't go to this grinder at all. Nothing is written.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "content")]
pub enum SettingsRefusal {
    /// The grinder can't set this part ("grind rpm", "feed rpm", "preset").
    Unsupported {
        /// Which part.
        part: String,
    },
    /// A speed is outside the grinder's range.
    OutOfRange {
        /// Which part ("grind rpm", "feed rpm").
        part: String,
        /// The value asked for.
        value: u32,
        /// The grinder's range.
        range: SettableRange,
    },
    /// The preset isn't on the grinder (its id is gone, or its slot is past
    /// the grinder's last).
    PresetMissing {
        /// The preset's name when saved, or its slot.
        preset: String,
    },
}

impl std::fmt::Display for SettingsRefusal {
    /// Why, as a person reads it.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SettingsRefusal::Unsupported { part } => write!(f, "it can't set the {part}"),
            SettingsRefusal::OutOfRange { part, value, range } => write!(
                f,
                "{value} is outside its {part} range ({}\u{2013}{})",
                range.min, range.max
            ),
            SettingsRefusal::PresetMissing { preset } => {
                write!(f, "{preset} isn't on the grinder")
            }
        }
    }
}

fn preset_label(p: &PresetRef) -> String {
    match p.name.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
        Some(name) => format!("preset \u{2018}{name}\u{2019}"),
        None if p.index == MANUAL_PRESET => "manual mode".to_owned(),
        None => format!("preset {}", i16::from(p.index) + 1),
    }
}

/// The slot a stored preset is on this grinder: by its id when the grinder's
/// presets are known (`known` is `Some`) and the preset has one, else by its
/// stored slot. Manual mode is always there.
fn resolve_preset(
    p: &PresetRef,
    count: u8,
    known: Option<&[KnownPreset]>,
) -> Result<(i8, Option<String>), SettingsRefusal> {
    if p.index == MANUAL_PRESET {
        return Ok((MANUAL_PRESET, None));
    }
    let missing = || SettingsRefusal::PresetMissing {
        preset: preset_label(p),
    };
    if let (Some(uid), Some(known)) = (p.uid.as_deref(), known) {
        let found = known.iter().find(|k| k.uid == uid).ok_or_else(missing)?;
        let index = i8::try_from(found.index).map_err(|_| missing())?;
        if found.index >= count {
            return Err(missing());
        }
        let name = Some(found.name.clone()).filter(|n| !n.trim().is_empty());
        return Ok((index, name.or_else(|| p.name.clone())));
    }
    match u8::try_from(p.index) {
        Ok(i) if i < count => Ok((p.index, p.name.clone())),
        _ => Err(missing()),
    }
}

fn check_rpm(part: &str, value: u32, range: Option<SettableRange>) -> Result<(), SettingsRefusal> {
    let range = range.ok_or_else(|| SettingsRefusal::Unsupported {
        part: part.to_owned(),
    })?;
    if value < range.min || value > range.max {
        return Err(SettingsRefusal::OutOfRange {
            part: part.to_owned(),
            value,
            range,
        });
    }
    Ok(())
}

/// The writes that bring the grinder from `live` to `target`, in order:
///
/// 1. The preset, when the target sets one and the grinder isn't on it (an
///    unreported preset counts as different).
/// 2. The speeds the target sets: after a preset write every one of them
///    (selecting a preset moves the speeds, and the reading before it can't
///    say where to), else only those that differ from the reading.
///
/// Empty when the grinder already matches. Every part of the target is
/// checked first ([`SettingsRefusal`]): one the grinder can't set, a speed
/// out of its range or a missing preset refuses the whole target.
///
/// # Errors
///
/// [`SettingsRefusal`] for the first part that can't go to this grinder.
pub fn grinder_settings_writes(
    target: &GrinderSyncSettings,
    live: &LiveGrinderSettings,
    settable: &GrinderSettable,
    known_presets: Option<&[KnownPreset]>,
) -> Result<Vec<GrinderSettingWrite>, SettingsRefusal> {
    let preset = match &target.preset {
        Some(p) => {
            let count = settable
                .presets
                .ok_or_else(|| SettingsRefusal::Unsupported {
                    part: "preset".to_owned(),
                })?;
            Some(resolve_preset(p, count, known_presets)?)
        }
        None => None,
    };
    if let Some(rpm) = target.grind_rpm {
        check_rpm("grind rpm", rpm, settable.grind_rpm)?;
    }
    if let Some(rpm) = target.feed_rpm {
        check_rpm("feed rpm", rpm, settable.feed_rpm)?;
    }
    let mut writes = Vec::new();
    let mut preset_written = false;
    if let Some((index, name)) = preset
        && live.preset != Some(index)
    {
        writes.push(GrinderSettingWrite::Preset { index, name });
        preset_written = true;
    }
    if let Some(rpm) = target.grind_rpm
        && (preset_written || live.grind_rpm != Some(rpm))
    {
        writes.push(GrinderSettingWrite::GrindRpm { rpm });
    }
    if let Some(rpm) = target.feed_rpm
        && (preset_written || live.feed_rpm != Some(rpm))
    {
        writes.push(GrinderSettingWrite::FeedRpm { rpm });
    }
    Ok(writes)
}

/// What an Undo sends back, as a target for the same queue: the settings the
/// grinder had (`before`) for the parts an apply wrote (`wrote`), each only
/// while the grinder still holds what the apply set (`live`), so a change
/// made on the grinder since stands. An apply that selected a preset is
/// undone as a whole (the old preset, then the old speeds) while that preset
/// is still selected, and not at all once another is. A part whose old value
/// wasn't reported can't be put back and is left out. Empty: nothing to undo.
#[must_use]
pub fn grinder_settings_undo(
    before: &LiveGrinderSettings,
    wrote: &[GrinderSettingWrite],
    live: &LiveGrinderSettings,
) -> GrinderSyncSettings {
    let mut undo = GrinderSyncSettings::default();
    let preset = wrote.iter().find_map(|w| match w {
        GrinderSettingWrite::Preset { index, .. } => Some(*index),
        _ => None,
    });
    if let Some(index) = preset {
        // The old preset can't be told: the speeds alone would land on the
        // new one.
        let Some(old) = before.preset else {
            return undo;
        };
        if live.preset != Some(index) {
            return undo;
        }
        undo.preset = Some(PresetRef {
            index: old,
            uid: None,
            name: None,
        });
        undo.grind_rpm = before.grind_rpm;
        undo.feed_rpm = before.feed_rpm;
        return undo;
    }
    for w in wrote {
        match w {
            GrinderSettingWrite::GrindRpm { rpm } if live.grind_rpm == Some(*rpm) => {
                undo.grind_rpm = before.grind_rpm;
            }
            GrinderSettingWrite::FeedRpm { rpm } if live.feed_rpm == Some(*rpm) => {
                undo.feed_rpm = before.feed_rpm;
            }
            _ => {}
        }
    }
    undo
}

/// The parts of a write list as a person reads them, in order: "preset
/// ‘French Press’, 1200 rpm, feed 40 rpm".
#[must_use]
pub fn grinder_writes_summary(writes: &[GrinderSettingWrite]) -> String {
    writes
        .iter()
        .map(|w| match w {
            GrinderSettingWrite::Preset { index, name } => preset_label(&PresetRef {
                index: *index,
                uid: None,
                name: name.clone(),
            }),
            GrinderSettingWrite::GrindRpm { rpm } => format!("{rpm} rpm"),
            GrinderSettingWrite::FeedRpm { rpm } => format!("feed {rpm} rpm"),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
#[path = "grinder_settings_tests.rs"]
mod tests;
