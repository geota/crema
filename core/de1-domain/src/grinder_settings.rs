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
//! **Speeds** are clamped to the grinder's range, and a part the grinder
//! can't set is left out: the valid parts still apply.
//!
//! **A preset slot is never guessed.** A slot is selected only when the
//! grinder's preset export on this connection shows the saved preset's id
//! in it (a reordered preset is found where it moved). No export, a failed
//! one, a preset with no id or one no longer on the grinder refuses the
//! whole target before anything is written: the speeds would otherwise land
//! on the wrong preset.
//!
//! **Each step is checked** against the grinder's latest reading
//! ([`grinder_expected_after`], [`grinder_reading_holds`]): a change made on
//! the grinder mid-apply stops the steps left.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use typeshare::typeshare;

/// The manual mode's preset index (the Motto's "N mode").
pub const MANUAL_PRESET: i8 = -1;

/// A grinder preset as a bag stores it. `index` has no default: a stored
/// preset without one reads as no preset ([`coerce_grinder_settings`]).
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PresetRef {
    /// The preset's slot on the grinder, 0-based; [`MANUAL_PRESET`] (`-1`)
    /// is the manual mode.
    pub index: i8,
    /// The preset's id on the grinder, when it was known at save. A slot is
    /// selected only when the grinder's export shows this id in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uid: Option<String>,
    /// The preset's name when saved, for display.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// The grinder settings a bag (or a recipe, per grinder model) holds. Each
/// part is optional: an unset part leaves the grinder as it is. Read
/// leniently ([`coerce_grinder_settings`]): a part with the wrong type, or a
/// preset with no index, is left out rather than failing the bag.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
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

impl<'de> Deserialize<'de> for GrinderSyncSettings {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = Value::deserialize(d)?;
        coerce_grinder_settings(&v)
            .ok_or_else(|| serde::de::Error::custom("grinder settings: not an object"))
    }
}

impl GrinderSyncSettings {
    /// No part is set (kept extras don't count): nothing to send.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.preset.is_none() && self.grind_rpm.is_none() && self.feed_rpm.is_none()
    }
}

/// The keys [`GrinderSyncSettings`] reads; anything else is an extra.
const SETTINGS_KEYS: [&str; 3] = ["preset", "grindRpm", "feedRpm"];

/// `key` is one [`GrinderSyncSettings`] reads (not an extra).
pub(crate) fn is_settings_key(key: &str) -> bool {
    SETTINGS_KEYS.contains(&key)
}

/// What the grinder is set to now (`live`), as a bag may keep it over its
/// `stored` settings. A slot with no id (the export failed, or hasn't
/// answered yet) is never stored: no later pick could select it, so the pick
/// would be refused whole, speeds included (#1100). The stored preset stays
/// when it is in that slot; else no preset is kept.
pub(crate) fn settings_to_keep(
    live: &GrinderSyncSettings,
    stored: Option<&GrinderSyncSettings>,
) -> GrinderSyncSettings {
    let mut out = live.clone();
    if let Some(p) = live
        .preset
        .as_ref()
        .filter(|p| p.uid.is_none() && p.index != MANUAL_PRESET)
    {
        out.preset = stored
            .and_then(|s| s.preset.clone())
            .filter(|s| s.uid.is_some() && s.index == p.index);
    }
    out
}

/// Brew's Save leaves a bag's `stored` grinder settings whole: the selected
/// slot has no id now (see [`settings_to_keep`]) and the bag has a preset of
/// its own, manual mode and one this build can't read included. Which preset
/// the live speeds belong to isn't known, even in the stored one's slot (it
/// may have moved), so they never replace it or go with it (#1100).
pub(crate) fn keeps_stored_settings(
    live: &GrinderSyncSettings,
    stored: Option<&GrinderSyncSettings>,
) -> bool {
    let unidentified = live
        .preset
        .as_ref()
        .is_some_and(|p| p.uid.is_none() && p.index != MANUAL_PRESET);
    unidentified && stored.is_some_and(|s| s.preset.is_some() || s.extra.contains_key("preset"))
}

/// The bag editor's settings (`edited` against `base`, what it opened on)
/// onto `current`, the row's now: each part the editor changed, so a speed
/// saved meanwhile stays (#1100). A changed preset brings the editor's
/// speeds with it: they override that preset's own. When another preset was
/// stored meanwhile, the editor's settings are taken whole: a speed typed
/// for one preset never lands on another.
pub(crate) fn merge_grinder_settings(
    base: Option<&GrinderSyncSettings>,
    edited: Option<&GrinderSyncSettings>,
    current: Option<&GrinderSyncSettings>,
) -> Option<GrinderSyncSettings> {
    // As stored, so a part this build can't read merges like the rest.
    let parts = |s: Option<&GrinderSyncSettings>| match s.map(serde_json::to_value) {
        Some(Ok(Value::Object(m))) => m,
        _ => Map::new(),
    };
    let whole = edited;
    let (base, edited, mut out) = (parts(base), parts(edited), parts(current));
    if base.get("preset") != out.get("preset") {
        return whole.cloned();
    }
    let preset_changed = base.get("preset") != edited.get("preset");
    let changed = |k: &str| base.get(k) != edited.get(k) || (preset_changed && is_settings_key(k));
    out.retain(|k, _| edited.contains_key(k) || !changed(k));
    for (k, v) in edited.iter().filter(|(k, _)| changed(k)) {
        out.insert(k.clone(), v.clone());
    }
    if out.is_empty() {
        return None;
    }
    coerce_grinder_settings(&Value::Object(out))
}

fn read_rpm(v: &Value) -> Option<u32> {
    v.as_u64().and_then(|n| u32::try_from(n).ok())
}

fn read_preset(v: &Value) -> Option<PresetRef> {
    let p = v.as_object()?;
    let text = |key: &str| match p.get(key) {
        None | Some(Value::Null) => Some(None),
        Some(Value::String(s)) => Some(Some(s.clone())),
        Some(_) => None,
    };
    let index = p.get("index").and_then(Value::as_i64)?;
    Some(PresetRef {
        index: i8::try_from(index).ok()?,
        uid: text("uid")?,
        name: text("name")?,
    })
}

/// A stored row's settings, read leniently (`bean_coerce`, and serde): it
/// never fails the bag, and never loses what it can't read.
///
/// - A part it can read is set; `null` is unset.
/// - A part it can't read (the wrong type, out of range, a preset without
///   an index) is unset and kept as stored, with the unknown keys, so the
///   row round-trips.
/// - **An unreadable preset withholds the speeds too** (kept as stored,
///   unset): without the preset they would land on whatever preset the
///   grinder has selected.
///
/// Anything but an object is `None`. A backup line is checked strictly
/// instead ([`grinder_settings_well_formed`]).
#[must_use]
pub fn coerce_grinder_settings(raw: &Value) -> Option<GrinderSyncSettings> {
    let obj = raw.as_object()?;
    let given = |key: &str| obj.get(key).filter(|v| !v.is_null());
    let preset = given("preset").map(read_preset);
    let preset_unreadable = matches!(preset, Some(None));
    let rpm = |key: &str| {
        given(key)
            .map(read_rpm)
            .filter(|_| !preset_unreadable)
            .flatten()
    };
    let mut settings = GrinderSyncSettings {
        preset: preset.flatten(),
        grind_rpm: rpm("grindRpm"),
        feed_rpm: rpm("feedRpm"),
        extra: Map::new(),
    };
    for (k, v) in obj {
        let read = match k.as_str() {
            "preset" => settings.preset.is_some(),
            "grindRpm" => settings.grind_rpm.is_some(),
            "feedRpm" => settings.feed_rpm.is_some(),
            _ => false,
        };
        if !read && !v.is_null() {
            settings.extra.insert(k.clone(), v.clone());
        }
    }
    Some(settings)
}

/// A backup's settings are well formed: an object (or `null`) whose preset
/// is `null` or has an integer `index` that fits (and string `uid` /
/// `name` when given), and whose speeds are `null` or whole rpm. A
/// malformed one makes its bean line a bad line, which a Replace refuses,
/// so a damaged copy never overwrites a good value with less.
#[must_use]
pub fn grinder_settings_well_formed(raw: &Value) -> bool {
    let Some(obj) = raw.as_object() else {
        return raw.is_null();
    };
    let ok =
        |key: &str, read: fn(&Value) -> bool| obj.get(key).is_none_or(|v| v.is_null() || read(v));
    ok("preset", |v| read_preset(v).is_some())
        && ok("grindRpm", |v| read_rpm(v).is_some())
        && ok("feedRpm", |v| read_rpm(v).is_some())
}

/// A backup bean row's grinder settings ([`grinder_settings_well_formed`])
/// on every saved grind.
#[must_use]
pub fn bean_row_settings_well_formed(row: &Value) -> bool {
    row.get("grinds")
        .and_then(Value::as_array)
        .is_none_or(|grinds| {
            grinds
                .iter()
                .filter_map(|g| g.get("settings"))
                .all(grinder_settings_well_formed)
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
/// queue sends them only to the grinder linked to `grinder_id` on this
/// connection, while Brew still has this bag, grinder and family selected
/// (a recipe pick's: this recipe, and the bag when it filled something in).
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GrinderApplyTarget {
    /// The bag picked. For a recipe pick, the bag that filled in what the
    /// recipe leaves out; empty when none did.
    pub bean_id: String,
    /// The grinder record the settings are for (the active grinder after the
    /// pick).
    pub grinder_id: String,
    /// Its name, for the message ("Motto 80 set to 1200 rpm").
    pub grinder_name: String,
    /// The grind family the settings were saved for
    /// ([`crate::bag_grind::grind_family`]; `None` is espresso): Brew must
    /// still brew in it when they go out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub family: Option<String>,
    /// The recipe picked ([`crate::recipe_grinder`]), or `None` for a bag
    /// pick.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recipe_id: Option<String>,
    /// For a recipe pick, the catalogue model the settings are for: the
    /// grinder must still be one when they go out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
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
/// settings go), or what a grinder model can be set to
/// ([`grinder_settable_for`]). `None` = it can't set that part.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GrinderSettable {
    /// The grinding speed's range.
    pub grind_rpm: Option<SettableRange>,
    /// The feeder speed's range.
    pub feed_rpm: Option<SettableRange>,
    /// How many presets it holds; selecting one needs this.
    pub presets: Option<u8>,
}

/// Catalogue entries whose settings Crema can set over Bluetooth, with
/// what each takes once its firmware is confirmed: the Motto 80's
/// `grindRpm` 500–1500, `feedingRpm` 10–65 and ten presets (BOOKOO README
/// §8.1, §10; `de1-grinder`'s `GrinderCommands`, checked by a test there).
const SETTABLE: &[(&str, GrinderSettable)] = &[(
    "bookoo-motto-80",
    GrinderSettable {
        grind_rpm: Some(SettableRange {
            min: 500,
            max: 1_500,
        }),
        feed_rpm: Some(SettableRange { min: 10, max: 65 }),
        presets: Some(10),
    },
)];

/// What a grinder record's model can be set to (its catalogue entry,
/// `Grinder::preset_id`): the bag editor's settings fields, and what Brew's
/// Save may store. `None` for a grinder Crema can't set.
#[must_use]
pub fn grinder_settable_for(preset_id: Option<&str>) -> Option<GrinderSettable> {
    let id = preset_id?;
    SETTABLE.iter().find(|(p, _)| *p == id).map(|(_, s)| *s)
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
    /// The preset isn't on the grinder: its id is in no slot of the export.
    PresetMissing {
        /// The preset's name when saved, or its slot.
        preset: String,
    },
    /// The preset's slot can't be confirmed: the grinder's preset export
    /// failed or hasn't answered on this connection, or the saved preset
    /// has no id.
    PresetUnconfirmed {
        /// The preset's name when saved, or its slot.
        preset: String,
    },
}

impl std::fmt::Display for SettingsRefusal {
    /// Why, as a person reads it.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SettingsRefusal::PresetMissing { preset } => {
                write!(f, "{preset} isn't on the grinder")
            }
            SettingsRefusal::PresetUnconfirmed { preset } => {
                write!(f, "its presets couldn't be read to find {preset}")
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

/// The slot a stored preset is on this grinder: manual mode always; a user
/// preset only by its id in the export (`known`, this connection's).
fn resolve_preset(
    p: &PresetRef,
    count: u8,
    known: Option<&[KnownPreset]>,
) -> Result<(i8, Option<String>), SettingsRefusal> {
    if p.index == MANUAL_PRESET {
        return Ok((MANUAL_PRESET, None));
    }
    let label = || preset_label(p);
    let (Some(uid), Some(known)) = (p.uid.as_deref(), known) else {
        return Err(SettingsRefusal::PresetUnconfirmed { preset: label() });
    };
    let missing = || SettingsRefusal::PresetMissing { preset: label() };
    let found = known.iter().find(|k| k.uid == uid).ok_or_else(missing)?;
    if found.index >= count {
        return Err(missing());
    }
    let index = i8::try_from(found.index).map_err(|_| missing())?;
    let name = Some(found.name.clone()).filter(|n| !n.trim().is_empty());
    Ok((index, name.or_else(|| p.name.clone())))
}

/// The writes that bring the grinder from `live` to `target`, in order:
///
/// 1. The preset, when the target sets one, the grinder can select presets
///    and isn't on it (an unreported preset counts as different).
/// 2. The speeds the target sets and the grinder can set, clamped to its
///    range: after a preset write every one of them (selecting a preset
///    moves the speeds, and the reading before it can't say where to), else
///    only those that differ from the reading.
///
/// Empty when the grinder already matches. `known_presets` is this
/// connection's preset export, `None` when it failed or hasn't answered.
///
/// # Errors
///
/// [`SettingsRefusal`] when the target's preset can't be found for sure: the
/// whole target is refused.
pub fn grinder_settings_writes(
    target: &GrinderSyncSettings,
    live: &LiveGrinderSettings,
    settable: &GrinderSettable,
    known_presets: Option<&[KnownPreset]>,
) -> Result<Vec<GrinderSettingWrite>, SettingsRefusal> {
    let preset = match (&target.preset, settable.presets) {
        (Some(p), Some(count)) => Some(resolve_preset(p, count, known_presets)?),
        _ => None,
    };
    let clamp = |v: Option<u32>, r: Option<SettableRange>| {
        let r = r?;
        v.map(|v| v.clamp(r.min, r.max))
    };
    let grind = clamp(target.grind_rpm, settable.grind_rpm);
    let feed = clamp(target.feed_rpm, settable.feed_rpm);
    let mut writes = Vec::new();
    let mut preset_written = false;
    if let Some((index, name)) = preset
        && live.preset != Some(index)
    {
        writes.push(GrinderSettingWrite::Preset { index, name });
        preset_written = true;
    }
    if let Some(rpm) = grind
        && (preset_written || live.grind_rpm != Some(rpm))
    {
        writes.push(GrinderSettingWrite::GrindRpm { rpm });
    }
    if let Some(rpm) = feed
        && (preset_written || live.feed_rpm != Some(rpm))
    {
        writes.push(GrinderSettingWrite::FeedRpm { rpm });
    }
    Ok(writes)
}

/// What the grinder should report after `write` lands on `expected`: the
/// written part takes its value; a preset write leaves both speeds unknown
/// (the preset brings its own).
#[must_use]
pub fn grinder_expected_after(
    mut expected: LiveGrinderSettings,
    write: &GrinderSettingWrite,
) -> LiveGrinderSettings {
    match write {
        GrinderSettingWrite::Preset { index, .. } => {
            expected.preset = Some(*index);
            expected.grind_rpm = None;
            expected.feed_rpm = None;
        }
        GrinderSettingWrite::GrindRpm { rpm } => expected.grind_rpm = Some(*rpm),
        GrinderSettingWrite::FeedRpm { rpm } => expected.feed_rpm = Some(*rpm),
    }
    expected
}

/// The latest reading still shows what an apply's next step assumes: every
/// part `expected` knows matches `live`. A part it doesn't know (a speed
/// after a preset write) matches anything.
#[must_use]
pub fn grinder_reading_holds(expected: &LiveGrinderSettings, live: &LiveGrinderSettings) -> bool {
    let holds = |e: Option<i64>, l: Option<i64>| e.is_none() || e == l;
    holds(expected.preset.map(i64::from), live.preset.map(i64::from))
        && holds(
            expected.grind_rpm.map(i64::from),
            live.grind_rpm.map(i64::from),
        )
        && holds(
            expected.feed_rpm.map(i64::from),
            live.feed_rpm.map(i64::from),
        )
}

/// What an Undo sends back, as a target for the same queue, judged against
/// the latest reading (`live`): each part goes back to what the grinder had
/// (`before`) only while it still shows what the apply left (`after`: the
/// values it wrote, and for a speed a preset brought, that preset's stored
/// speed from the export; unknown counts as changed), so a change made on
/// the grinder since stands, preset and speeds alike.
///
/// - **The preset** must still be the one the apply left, or nothing goes
///   back: the speeds belong to the preset selected since.
/// - **An apply that changed the preset** is undone by selecting the old
///   one again (`before_preset`, with its id from the export), and not at
///   all without it: the speeds alone would land on the wrong preset. Each
///   speed that still holds then gets the old preset's own value back; one
///   changed since is left to the old preset, never carried onto it.
/// - **Otherwise** a speed goes back while it holds and the apply changed
///   it.
///
/// A part whose old value wasn't reported can't be put back and is left
/// out. Empty: nothing to undo.
#[must_use]
pub fn grinder_settings_undo(
    before: &LiveGrinderSettings,
    before_preset: Option<&PresetRef>,
    after: &LiveGrinderSettings,
    live: &LiveGrinderSettings,
) -> GrinderSyncSettings {
    let mut undo = GrinderSyncSettings::default();
    // Another preset selected since: the speeds are that preset's now.
    if live.preset != after.preset {
        return undo;
    }
    let held = |a: Option<u32>, l: Option<u32>| a.is_some() && l == a;
    if before.preset != after.preset {
        let Some(old) = before_preset.filter(|_| after.preset.is_some()) else {
            return undo;
        };
        // The old preset's own values only, never the applied one's.
        let speed = |b: Option<u32>, a, l| if held(a, l) { b } else { None };
        undo.preset = Some(old.clone());
        undo.grind_rpm = speed(before.grind_rpm, after.grind_rpm, live.grind_rpm);
        undo.feed_rpm = speed(before.feed_rpm, after.feed_rpm, live.feed_rpm);
        return undo;
    }
    let speed = |b: Option<u32>, a: Option<u32>, l| if held(a, l) && b != a { b } else { None };
    undo.grind_rpm = speed(before.grind_rpm, after.grind_rpm, live.grind_rpm);
    undo.feed_rpm = speed(before.feed_rpm, after.feed_rpm, live.feed_rpm);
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
