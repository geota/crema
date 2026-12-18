//! What importing a de1app `settings.tdb` would change, so both shells apply
//! the same fields the same way (#656).
//!
//! [`plan_settings_tdb_import`] parses the file ([`import_settings_tdb`]),
//! lays each field Crema has a setting for over the user's current
//! [`CommonSettings`], and runs the result through
//! [`CommonSettings::sanitized`], the clamps Settings itself applies. The
//! shell shows the [`SettingsImportPlan`] in a confirm dialog and, on
//! confirm, saves its `common` through its usual common-settings mapping and
//! pushes it as it would a manual edit. Nothing is saved before that.
//!
//! Each key keeps de1app's meaning:
//!
//! | de1app key | Crema setting |
//! |---|---|
//! | `scheduler_enable`, `scheduler_wake`, `scheduler_sleep` | `machineSchedule` ([`schedule_from_de1app`]: a daily wake, the window a Bengle's firmware window, no sleep time; a classic DE1 sleeps by `idleSleepMin`, X36, and the window is listed as skipped for it) |
//! | `screen_saver_delay` (minutes, `0` never; `gui.tcl:882-888`) | `idleSleepMin`, snapped to a choice |
//! | `smart_battery_charging` `0` / `1` / `2` (`utils.tcl:258-275`: always on, 55–65 %, 90–95 %) | `usbChargingMode` `alwaysOn` / `smart` / `smartHigh` |
//! | `grinder_dose_weight` | `defaultDoseG` |
//! | `steam_temperature`, `steam_max_time` | `qcSteamTempC`, `qcSteamTimeS` |
//! | `water_temperature`, `water_volume` | `qcHotWaterTempC`, `qcHotWaterVolumeMl`, and `qcHotWaterMode` volume (de1app pours a volume) |
//! | `flush_seconds` | `qcFlushTimeS` |
//!
//! The yield, grinder model and setting, flush flow, keep-scale-on and the
//! Bluetooth addresses have no Crema setting: they are listed as skipped.
//!
//! [`schedule_from_de1app`]: crate::wake_schedule::schedule_from_de1app

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::app_settings::{CommonSettings, sanitize_common_settings};
use crate::hot_water::HotWaterMode;
use crate::idle_sleep::DEFAULT_IDLE_SLEEP_MIN;
use crate::settings_import::{ImportedDe1AppSettings, import_settings_tdb};
use crate::wake_schedule::MachineSchedule;

/// The skipped line for de1app's awake window on a classic DE1 (X36).
pub const CLASSIC_WINDOW_SKIPPED: &str = "Awake window on a classic DE1 (it sleeps by Sleep after)";

/// What the shells say when the file doesn't parse.
pub const NOT_A_SETTINGS_TDB: &str = "This isn't a de1app settings.tdb file.";

/// One setting the import changes.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsImportChange {
    /// The `CommonSettings` field, camelCase (`qcSteamTempC`).
    pub key: String,
    /// The Settings label (`Steam temperature`).
    pub label: String,
    /// The current value, in the user's units (`148 °C`).
    pub from: String,
    /// The imported value, in the user's units.
    pub to: String,
}

/// What importing a `settings.tdb` would do.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsImportPlan {
    /// The settings after the import: the current ones with the changed
    /// fields applied, sanitized. Saved only when the user confirms.
    pub common: CommonSettings,
    /// The settings that change, in Settings order.
    pub changes: Vec<SettingsImportChange>,
    /// Labels of settings in the file that Crema already has at the same
    /// value.
    pub unchanged: Vec<String>,
    /// Labels of settings in the file that no Crema setting takes.
    pub skipped: Vec<String>,
}

/// The user's display units, read from their settings.
struct Units {
    fahrenheit: bool,
    ounces: bool,
    fl_oz: bool,
}

impl Units {
    fn of(c: &CommonSettings) -> Self {
        Self {
            fahrenheit: c.temp_unit == "F",
            ounces: c.weight_unit == "oz",
            fl_oz: c.volume_unit == "floz",
        }
    }

    fn temp(&self, c: f32) -> String {
        if self.fahrenheit {
            format!("{} °F", num(crate::units::celsius_to_fahrenheit(c), 0))
        } else {
            format!("{} °C", num(c, 1))
        }
    }

    fn weight(&self, g: f32) -> String {
        if self.ounces {
            format!("{} oz", num(crate::units::grams_to_oz(g), 2))
        } else {
            format!("{} g", num(g, 1))
        }
    }

    fn volume(&self, ml: f32) -> String {
        if self.fl_oz {
            format!("{} fl oz", num(crate::units::ml_to_fl_oz(ml), 1))
        } else {
            format!("{} ml", num(ml, 0))
        }
    }
}

/// `v` to at most `decimals` places, trailing zeros dropped.
fn num(v: f32, decimals: usize) -> String {
    let s = format!("{v:.decimals$}");
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        s
    }
}

fn seconds(s: f32) -> String {
    format!("{} s", num(s, 1))
}

fn idle_sleep(min: Option<u32>) -> String {
    match min.unwrap_or(DEFAULT_IDLE_SLEEP_MIN) {
        0 => "Never".to_owned(),
        m => format!("{m} min"),
    }
}

fn charging(mode: Option<&str>) -> String {
    match mode.unwrap_or("alwaysOn") {
        "smart" => "Smart (55–65 %)",
        "smartHigh" => "High (90–95 %)",
        _ => "Always",
    }
    .to_owned()
}

fn hot_water_mode(mode: Option<HotWaterMode>) -> String {
    match mode {
        Some(HotWaterMode::Volume) => "Volume",
        Some(HotWaterMode::Time) => "Time",
        Some(HotWaterMode::Ratio) => "Ratio",
        None => "—",
    }
    .to_owned()
}

fn duration(min: u32) -> String {
    match (min / 60, min % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

fn days(days: &[u8]) -> String {
    const NAMES: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    if days.is_empty() {
        return "every day".to_owned();
    }
    let mut ds: Vec<u8> = days
        .iter()
        .copied()
        .filter(|d| (1..=7).contains(d))
        .collect();
    ds.sort_unstable();
    ds.dedup();
    if ds.len() == 7 {
        return "every day".to_owned();
    }
    ds.iter()
        .map(|d| NAMES[usize::from(d - 1)])
        .collect::<Vec<_>>()
        .join(", ")
}

/// A schedule in one line: `On: wake 07:05 every day, Bengle awake 12 h`.
/// The keep-awake is a Bengle's firmware window only: a classic DE1 sleeps
/// by "Sleep after" after any wake (X36).
fn schedule(s: Option<&MachineSchedule>) -> String {
    let Some(s) = s else {
        return "Off".to_owned();
    };
    let mut parts: Vec<String> = Vec::new();
    for w in &s.wakes {
        let mut p = format!("wake {:02}:{:02} {}", w.hour, w.minute, days(&w.days));
        if let Some(m) = w.keep_awake_min.filter(|m| *m > 0) {
            p.push_str(&format!(", Bengle awake {}", duration(m)));
        }
        if !w.enabled {
            p.push_str(" (off)");
        }
        parts.push(p);
    }
    for sl in &s.sleeps {
        let mut p = format!("sleep {:02}:{:02} {}", sl.hour, sl.minute, days(&sl.days));
        if !sl.enabled {
            p.push_str(" (off)");
        }
        parts.push(p);
    }
    let state = if s.enabled { "On" } else { "Off" };
    if parts.is_empty() {
        state.to_owned()
    } else {
        format!("{state}: {}", parts.join("; "))
    }
}

/// The import laid over `current` (already sanitized), before sanitizing.
fn apply(i: &ImportedDe1AppSettings, current: &CommonSettings) -> CommonSettings {
    let mut c = current.clone();
    if let Some(s) = &i.machine_schedule {
        c.machine_schedule = Some(s.clone());
    }
    if let Some(m) = i.sleep_timeout_minutes {
        c.idle_sleep_min = Some(m);
    }
    if let Some(mode) = i.charging_mode {
        c.usb_charging_mode = Some(
            match mode {
                1 => "smart",
                2 => "smartHigh",
                _ => "alwaysOn",
            }
            .to_owned(),
        );
    }
    if let Some(g) = i.dose_g {
        c.default_dose_g = g;
    }
    if let Some(t) = i.steam_temperature_c {
        c.qc_steam_temp_c = f32::from(t);
    }
    if let Some(s) = i.steam_max_time_s {
        c.qc_steam_time_s = u32_f32(s);
    }
    if let Some(t) = i.hot_water_temperature_c {
        c.qc_hot_water_temp_c = f32::from(t);
    }
    if let Some(ml) = i.hot_water_volume_ml {
        c.qc_hot_water_volume_ml = u32_f32(ml);
    }
    if let Some(mode) = i.hot_water_mode {
        c.qc_hot_water_mode = Some(mode);
    }
    if let Some(s) = i.flush_seconds {
        c.qc_flush_time_s = u32_f32(s);
    }
    c
}

/// The parser caps these at 2^24, so the cast is exact.
#[allow(clippy::cast_precision_loss)]
fn u32_f32(v: u32) -> f32 {
    v as f32
}

/// The plan for `imported` over `current` (any settings blob, read as the
/// shells read a stored one).
#[must_use]
pub fn plan_import(
    imported: &ImportedDe1AppSettings,
    current: &serde_json::Value,
) -> SettingsImportPlan {
    let before = sanitize_common_settings(current);
    let after = apply(imported, &before).sanitized();
    let u = Units::of(&before);
    let mut changes = Vec::new();
    let mut unchanged = Vec::new();
    let mut field =
        |present: bool, key: &str, label: &str, from: String, to: String, same: bool| {
            if !present {
                return;
            }
            if same {
                unchanged.push(label.to_owned());
            } else {
                changes.push(SettingsImportChange {
                    key: key.to_owned(),
                    label: label.to_owned(),
                    from,
                    to,
                });
            }
        };
    let i = imported;
    field(
        i.machine_schedule.is_some(),
        "machineSchedule",
        "Wake and sleep on a schedule",
        schedule(before.machine_schedule.as_ref()),
        schedule(after.machine_schedule.as_ref()),
        before.machine_schedule == after.machine_schedule,
    );
    field(
        i.sleep_timeout_minutes.is_some(),
        "idleSleepMin",
        "Sleep after",
        idle_sleep(before.idle_sleep_min),
        idle_sleep(after.idle_sleep_min),
        before.idle_sleep_min.unwrap_or(DEFAULT_IDLE_SLEEP_MIN)
            == after.idle_sleep_min.unwrap_or(DEFAULT_IDLE_SLEEP_MIN),
    );
    field(
        i.charging_mode.is_some(),
        "usbChargingMode",
        "Tablet charging",
        charging(before.usb_charging_mode.as_deref()),
        charging(after.usb_charging_mode.as_deref()),
        before.usb_charging_mode == after.usb_charging_mode,
    );
    field(
        i.dose_g.is_some(),
        "defaultDoseG",
        "Default dose",
        u.weight(before.default_dose_g),
        u.weight(after.default_dose_g),
        before.default_dose_g.to_bits() == after.default_dose_g.to_bits(),
    );
    field(
        i.steam_temperature_c.is_some(),
        "qcSteamTempC",
        "Steam temperature",
        steam_temp(&u, before.qc_steam_temp_c),
        steam_temp(&u, after.qc_steam_temp_c),
        before.qc_steam_temp_c.to_bits() == after.qc_steam_temp_c.to_bits(),
    );
    field(
        i.steam_max_time_s.is_some(),
        "qcSteamTimeS",
        "Steam time",
        seconds(before.qc_steam_time_s),
        seconds(after.qc_steam_time_s),
        before.qc_steam_time_s.to_bits() == after.qc_steam_time_s.to_bits(),
    );
    field(
        i.hot_water_temperature_c.is_some(),
        "qcHotWaterTempC",
        "Hot water temperature",
        u.temp(before.qc_hot_water_temp_c),
        u.temp(after.qc_hot_water_temp_c),
        before.qc_hot_water_temp_c.to_bits() == after.qc_hot_water_temp_c.to_bits(),
    );
    field(
        i.hot_water_mode.is_some(),
        "qcHotWaterMode",
        "Hot water mode",
        hot_water_mode(before.qc_hot_water_mode),
        hot_water_mode(after.qc_hot_water_mode),
        before.qc_hot_water_mode == after.qc_hot_water_mode,
    );
    field(
        i.hot_water_volume_ml.is_some(),
        "qcHotWaterVolumeMl",
        "Hot water volume",
        u.volume(before.qc_hot_water_volume_ml),
        u.volume(after.qc_hot_water_volume_ml),
        before.qc_hot_water_volume_ml.to_bits() == after.qc_hot_water_volume_ml.to_bits(),
    );
    field(
        i.flush_seconds.is_some(),
        "qcFlushTimeS",
        "Flush time",
        seconds(before.qc_flush_time_s),
        seconds(after.qc_flush_time_s),
        before.qc_flush_time_s.to_bits() == after.qc_flush_time_s.to_bits(),
    );
    // de1app holds a classic DE1 awake for the window too; Crema doesn't
    // (X36): it sleeps by "Sleep after". The window stays a Bengle's.
    let classic_window = i
        .machine_schedule
        .as_ref()
        .is_some_and(|s| s.wakes.iter().any(|w| w.keep_awake_min.is_some()));
    let skipped = [
        (classic_window, CLASSIC_WINDOW_SKIPPED),
        (i.target_yield_g.is_some(), "Yield"),
        (i.grinder_model.is_some(), "Grinder model"),
        (i.grinder_setting.is_some(), "Grinder setting"),
        (i.flush_flow_ml_per_s.is_some(), "Flush flow"),
        (i.keep_scale_on.is_some(), "Keep scale on"),
        (
            i.machine_bluetooth_address.is_some() || i.scale_bluetooth_address.is_some(),
            "Bluetooth addresses",
        ),
    ]
    .into_iter()
    .filter(|(present, _)| *present)
    .map(|(_, label)| label.to_owned())
    .collect();
    // Only the changed fields move: an unchanged one keeps the user's
    // value as it was stored (an unset idle sleep stays unset).
    let mut common = before;
    for c in &changes {
        match c.key.as_str() {
            "machineSchedule" => common.machine_schedule.clone_from(&after.machine_schedule),
            "idleSleepMin" => common.idle_sleep_min = after.idle_sleep_min,
            "usbChargingMode" => common
                .usb_charging_mode
                .clone_from(&after.usb_charging_mode),
            "defaultDoseG" => common.default_dose_g = after.default_dose_g,
            "qcSteamTempC" => common.qc_steam_temp_c = after.qc_steam_temp_c,
            "qcSteamTimeS" => common.qc_steam_time_s = after.qc_steam_time_s,
            "qcHotWaterTempC" => common.qc_hot_water_temp_c = after.qc_hot_water_temp_c,
            "qcHotWaterMode" => common.qc_hot_water_mode = after.qc_hot_water_mode,
            "qcHotWaterVolumeMl" => common.qc_hot_water_volume_ml = after.qc_hot_water_volume_ml,
            "qcFlushTimeS" => common.qc_flush_time_s = after.qc_flush_time_s,
            _ => {}
        }
    }
    SettingsImportPlan {
        common,
        changes,
        unchanged,
        skipped,
    }
}

/// Steam `0` is off, in Settings as on the machine.
fn steam_temp(u: &Units, c: f32) -> String {
    if c <= 0.0 {
        "Off".to_owned()
    } else {
        u.temp(c)
    }
}

/// [`plan_import`] from the file's text and the current `CommonSettings`
/// JSON, as a [`SettingsImportPlan`] JSON.
///
/// # Errors
///
/// [`NOT_A_SETTINGS_TDB`] when the file doesn't parse.
pub fn plan_settings_tdb_import(
    content: &str,
    current_common_json: &str,
) -> Result<String, String> {
    let imported = import_settings_tdb(content).map_err(|_| NOT_A_SETTINGS_TDB.to_owned())?;
    let current = serde_json::from_str(current_common_json).unwrap_or(serde_json::Value::Null);
    serde_json::to_string(&plan_import(&imported, &current)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_settings::default_common_settings;

    fn plan(content: &str, current: &CommonSettings) -> SettingsImportPlan {
        let json = plan_settings_tdb_import(content, &serde_json::to_string(current).unwrap())
            .expect("parses");
        serde_json::from_str(&json).unwrap()
    }

    fn keys(p: &SettingsImportPlan) -> Vec<&str> {
        p.changes.iter().map(|c| c.key.as_str()).collect()
    }

    /// A de1app `settings.tdb` excerpt with every key the plan reads.
    const FILE: &str = "scheduler_enable 1\n\
        scheduler_wake 25500\n\
        scheduler_sleep 68700\n\
        screen_saver_delay 60\n\
        smart_battery_charging 1\n\
        grinder_dose_weight 18.5\n\
        steam_temperature 160\n\
        steam_max_time 45\n\
        water_temperature 85\n\
        water_volume 200\n\
        flush_seconds 6\n\
        final_desired_shot_weight_advanced 36\n\
        grinder_model {Niche Zero}\n\
        grinder_setting 12\n\
        flush_flow 6.0\n\
        keep_scale_on 1\n\
        bluetooth_address {AA:BB:CC:DD:EE:FF}\n";

    #[test]
    fn plan_applies_every_matched_field() {
        let p = plan(FILE, &default_common_settings());
        assert_eq!(
            keys(&p),
            vec![
                "machineSchedule",
                "idleSleepMin",
                "usbChargingMode",
                "defaultDoseG",
                "qcSteamTempC",
                "qcSteamTimeS",
                "qcHotWaterTempC",
                "qcHotWaterMode",
                "qcHotWaterVolumeMl",
                "qcFlushTimeS",
            ]
        );
        let c = &p.common;
        let s = c.machine_schedule.as_ref().unwrap();
        assert!(s.enabled && s.sleeps.is_empty());
        assert_eq!(s.wakes[0].keep_awake_min, Some(720));
        assert_eq!(c.idle_sleep_min, Some(60));
        assert_eq!(c.usb_charging_mode.as_deref(), Some("smart"));
        assert!((c.default_dose_g - 18.5).abs() < f32::EPSILON);
        assert_eq!(c.qc_steam_temp_c.to_bits(), 160f32.to_bits());
        assert_eq!(c.qc_steam_time_s.to_bits(), 45f32.to_bits());
        assert_eq!(c.qc_hot_water_temp_c.to_bits(), 85f32.to_bits());
        assert_eq!(c.qc_hot_water_mode, Some(HotWaterMode::Volume));
        assert_eq!(c.qc_hot_water_volume_ml.to_bits(), 200f32.to_bits());
        assert_eq!(c.qc_flush_time_s.to_bits(), 6f32.to_bits());
        let steam = &p.changes[4];
        assert_eq!(
            (steam.label.as_str(), steam.from.as_str(), steam.to.as_str()),
            ("Steam temperature", "148 °C", "160 °C")
        );
        assert_eq!(p.changes[0].from, "Off");
        assert_eq!(
            p.changes[0].to,
            "On: wake 07:05 every day, Bengle awake 12 h"
        );
        assert_eq!(p.changes[2].to, "Smart (55–65 %)");
    }

    #[test]
    fn plan_lists_only_changed_fields() {
        let mut current = default_common_settings();
        current.qc_steam_temp_c = 160.0;
        current.default_dose_g = 18.5;
        current.idle_sleep_min = Some(60);
        let p = plan(FILE, &current);
        let k = keys(&p);
        assert!(
            !k.contains(&"qcSteamTempC")
                && !k.contains(&"defaultDoseG")
                && !k.contains(&"idleSleepMin")
        );
        assert_eq!(
            p.unchanged,
            vec!["Sleep after", "Default dose", "Steam temperature"]
        );
        // A field the file doesn't carry is neither changed nor unchanged.
        let p = plan("steam_temperature 160\n", &current);
        assert!(p.changes.is_empty());
        assert_eq!(p.unchanged, vec!["Steam temperature"]);
        assert_eq!(p.common, current);
    }

    #[test]
    fn plan_skips_fields_with_no_setting() {
        let p = plan(FILE, &default_common_settings());
        assert_eq!(
            p.skipped,
            vec![
                CLASSIC_WINDOW_SKIPPED,
                "Yield",
                "Grinder model",
                "Grinder setting",
                "Flush flow",
                "Keep scale on",
                "Bluetooth addresses"
            ]
        );
        // The skipped ones leave Crema's settings alone.
        let p = plan(
            "final_desired_shot_weight_advanced 36\ngrinder_model {Niche Zero}\n",
            &default_common_settings(),
        );
        assert!(p.changes.is_empty());
        assert_eq!(p.common, default_common_settings());
        assert_eq!(p.skipped, vec!["Yield", "Grinder model"]);
    }

    #[test]
    fn charging_modes_map_to_usb_charging_modes() {
        let mut current = default_common_settings();
        current.usb_charging_mode = Some("smart".to_owned());
        for (n, mode) in [(0, "alwaysOn"), (1, "smart"), (2, "smartHigh")] {
            let p = plan(&format!("smart_battery_charging {n}\n"), &current);
            assert_eq!(p.common.usb_charging_mode.as_deref(), Some(mode), "{n}");
        }
        // An unknown value is not imported.
        let p = plan("smart_battery_charging 7\n", &current);
        assert!(p.changes.is_empty() && p.unchanged.is_empty());
    }

    /// The fixture both shells' import tests read.
    #[test]
    fn the_shared_fixture_plans_ten_changes() {
        let p = plan(
            include_str!("../tests/fixtures/de1app/settings.tdb"),
            &default_common_settings(),
        );
        assert_eq!(p.changes.len(), 10);
        assert_eq!(p.skipped.len(), 7);
        assert_eq!(p.skipped[0], CLASSIC_WINDOW_SKIPPED);
        assert_eq!(p.common.usb_charging_mode.as_deref(), Some("smartHigh"));
        let w = &p.common.machine_schedule.unwrap().wakes[0];
        assert_eq!(w.keep_awake_min, Some(720), "07:05:30 → 19:05:00");
    }

    #[test]
    fn an_empty_file_plans_nothing() {
        let current = default_common_settings();
        let p = plan("", &current);
        assert!(p.changes.is_empty() && p.unchanged.is_empty() && p.skipped.is_empty());
        assert_eq!(p.common, current);
    }

    #[test]
    fn a_file_that_does_not_parse_is_refused() {
        assert_eq!(
            plan_settings_tdb_import("one {two", "{}"),
            Err(NOT_A_SETTINGS_TDB.to_owned())
        );
    }

    /// Values pass through the Settings clamps: a 200 s de1app steam timeout
    /// lands on the 120 s Settings maximum (A13), and a 2-minute screen saver
    /// on the nearest choice rather than Never.
    #[test]
    fn values_go_through_the_settings_clamps() {
        let p = plan(
            "steam_max_time 200\nscreen_saver_delay 2\n",
            &default_common_settings(),
        );
        assert_eq!(p.common.qc_steam_time_s.to_bits(), 120f32.to_bits());
        assert_eq!(p.common.idle_sleep_min, Some(15));
        let p = plan("screen_saver_delay 0\n", &default_common_settings());
        assert_eq!(p.common.idle_sleep_min, Some(0));
        assert_eq!(p.changes[0].to, "Never");
    }

    #[test]
    fn values_show_in_the_users_units() {
        let mut current = default_common_settings();
        current.temp_unit = "F".to_owned();
        current.weight_unit = "oz".to_owned();
        current.volume_unit = "floz".to_owned();
        let p = plan(
            "water_temperature 85\ngrinder_dose_weight 20\nwater_volume 200\n",
            &current,
        );
        let to: Vec<&str> = p.changes.iter().map(|c| c.to.as_str()).collect();
        assert_eq!(to, vec!["0.71 oz", "185 °F", "Volume", "6.8 fl oz"]);
    }

    #[test]
    fn an_unset_idle_sleep_stays_unset_when_the_file_matches_the_default() {
        let mut current = default_common_settings();
        current.idle_sleep_min = None;
        let p = plan("screen_saver_delay 30\n", &current);
        assert!(p.changes.is_empty());
        assert_eq!(p.common.idle_sleep_min, None);
    }

    #[test]
    fn a_schedule_line_names_its_days_and_sleeps() {
        let s = MachineSchedule {
            enabled: false,
            wakes: vec![crate::wake_schedule::WakeTime {
                hour: 6,
                minute: 0,
                days: vec![1, 2, 3, 4, 5],
                enabled: true,
                keep_awake_min: Some(90),
            }],
            sleeps: vec![crate::wake_schedule::SleepTime {
                hour: 22,
                minute: 30,
                days: vec![],
                enabled: true,
            }],
        };
        assert_eq!(
            schedule(Some(&s)),
            "Off: wake 06:00 Mon, Tue, Wed, Thu, Fri, Bengle awake 1 h 30 min; sleep 22:30 every day"
        );
    }
}
