//! The settings registry (#663, the guardrail of #606): one row per setting
//! Crema stores or shows, so both shells are checked against one table.
//!
//! A row says whose setting it is (machine, session, personal), where it
//! lives, what a remote does with it and how the remote learns the hub's
//! value, whether it travels in a backup's shared `CommonSettings`, and how
//! each shell exposes it: a real control, a "Soon" placeholder, absent, or
//! forced by the platform. The Android `Setting` enum and the web settings
//! store are checked against [`SETTINGS`] by their own tests, over
//! [`settings_registry_json`].

use serde::Serialize;

/// Whose setting it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SettingGroup {
    /// Written to the DE1 (or the scale) by the device that holds it.
    Machine,
    /// Drives the hub's shot, records and timers.
    Session,
    /// This device's own look, habits and bindings.
    Personal,
}

/// What a remote does with a setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum OnRemote {
    /// Shows the hub's value; an edit goes to the hub as a relayed command.
    Relayed,
    /// Shows the hub's value, labelled "Change on <hub>".
    ReadOnly,
    /// The device's own value.
    Local,
}

/// Where a setting lives on the device that owns it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SettingStore {
    /// The app's settings file.
    AppPrefs,
    /// The bean, grinder and profile library.
    Library,
    /// Held in memory for the session.
    Memory,
    /// The DE1 itself.
    Machine,
    /// The scale itself.
    Scale,
    /// The maintenance counters.
    Maintenance,
    /// The Visualizer sync settings.
    Visualizer,
    /// The Decent sync settings.
    Decent,
    /// The Google Drive backup state.
    Drive,
    /// Nowhere yet: a "Soon" row.
    Unstored,
}

/// How a remote learns the hub's value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MirrorSource {
    /// A field of the hub's config snapshot.
    Snapshot,
    /// The mirrored scale stream echoes it: known once reported.
    ScaleEcho,
    /// Nothing carries it: always unknown on a remote.
    NoneAvailable,
    /// Never mirrored (personal settings).
    NotMirrored,
}

/// How one shell exposes a setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind", content = "reason")]
pub enum Exposure {
    /// A working control (or a stored value with no control).
    Real,
    /// A row with a "Soon" pill.
    Placeholder,
    /// Not in this shell.
    Absent,
    /// The platform decides it; the reason says why.
    PlatformForced(&'static str),
}

/// A browser tab can't hold the DE1 for other devices.
const HUB_ONLY: &str = "a browser tab can't hold the DE1 for other devices";
/// No user-facing web remote is built.
const NO_WEB_REMOTE: &str = "the web is never a remote";

/// One setting's row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingSpec {
    /// The key: Android's `Setting` name.
    pub key: &'static str,
    /// Whose setting it is.
    pub group: SettingGroup,
    /// Where it lives.
    pub store: SettingStore,
    /// What a remote does with it.
    pub on_remote: OnRemote,
    /// How a remote learns the hub's value.
    pub mirrored_via: MirrorSource,
    /// Its config-snapshot field, exactly when mirrored by snapshot.
    pub snapshot_field: Option<&'static str>,
    /// The snapshot fields that travel with it.
    pub snapshot_extras: &'static [&'static str],
    /// A remote leaving its hub may adopt the hub's value.
    pub adoptable: bool,
    /// Its `CommonSettings` field: shared by both shells and backed up.
    pub common_field: Option<&'static str>,
    /// It travels in a backup.
    pub backed_up: bool,
    /// Held for the session on purpose, never stored (this cup): the one
    /// kind of in-memory setting a user may set.
    pub per_session: bool,
    /// How Android exposes it.
    pub android: Exposure,
    /// How the web exposes it.
    pub web: Exposure,
    /// The web settings store's key, for a web setting outside
    /// `CommonSettings`.
    pub web_key: Option<&'static str>,
}

impl SettingSpec {
    const fn adoptable(self) -> Self {
        Self {
            adoptable: true,
            ..self
        }
    }

    const fn common(self, field: &'static str) -> Self {
        Self {
            common_field: Some(field),
            backed_up: true,
            ..self
        }
    }

    const fn per_session(self) -> Self {
        Self {
            per_session: true,
            ..self
        }
    }

    const fn backed_up(self) -> Self {
        Self {
            backed_up: true,
            ..self
        }
    }

    const fn android(self, exposure: Exposure) -> Self {
        Self {
            android: exposure,
            ..self
        }
    }

    const fn web(self, exposure: Exposure) -> Self {
        Self {
            web: exposure,
            ..self
        }
    }

    const fn web_key(self, key: &'static str) -> Self {
        Self {
            web_key: Some(key),
            ..self
        }
    }
}

/// A row with Android's control and nothing on the web, not backed up.
const fn row(
    key: &'static str,
    group: SettingGroup,
    on_remote: OnRemote,
    store: SettingStore,
    mirrored_via: MirrorSource,
    snapshot_field: Option<&'static str>,
    snapshot_extras: &'static [&'static str],
) -> SettingSpec {
    SettingSpec {
        key,
        group,
        store,
        on_remote,
        mirrored_via,
        snapshot_field,
        snapshot_extras,
        adoptable: false,
        common_field: None,
        backed_up: false,
        per_session: false,
        android: Exposure::Real,
        web: Exposure::Absent,
        web_key: None,
    }
}

use Exposure::{Placeholder, PlatformForced, Real};
use MirrorSource::{NoneAvailable, NotMirrored, ScaleEcho, Snapshot};
use OnRemote::{Local, ReadOnly, Relayed};
use SettingGroup::{Machine, Personal, Session};
use SettingStore::{AppPrefs, Decent, Library, Maintenance, Memory, Unstored, Visualizer};

/// Every setting.
pub const SETTINGS: &[SettingSpec] = &[
    row(
        "QC_STEAM_TEMP",
        Machine,
        ReadOnly,
        AppPrefs,
        Snapshot,
        Some("qcSteamTempC"),
        &[],
    )
    .adoptable()
    .common("qcSteamTempC")
    .web(Real),
    row(
        "QC_STEAM_TIME",
        Machine,
        ReadOnly,
        AppPrefs,
        Snapshot,
        Some("qcSteamTimeS"),
        &[],
    )
    .adoptable()
    .common("qcSteamTimeS")
    .web(Real),
    row(
        "QC_STEAM_FLOW",
        Machine,
        ReadOnly,
        AppPrefs,
        Snapshot,
        Some("qcSteamFlowMlS"),
        &[],
    )
    .adoptable()
    .common("qcSteamFlowMlS")
    .web(Real),
    row(
        "QC_HOT_WATER_TEMP",
        Machine,
        ReadOnly,
        AppPrefs,
        Snapshot,
        Some("qcHotWaterTempC"),
        &[],
    )
    .adoptable()
    .common("qcHotWaterTempC")
    .web(Real),
    row(
        "QC_HOT_WATER_VOLUME",
        Machine,
        ReadOnly,
        AppPrefs,
        Snapshot,
        Some("qcHotWaterVolumeMl"),
        &[],
    )
    .adoptable()
    .common("qcHotWaterVolumeMl")
    .web(Real),
    row(
        "QC_HOT_WATER_MODE",
        Machine,
        ReadOnly,
        AppPrefs,
        Snapshot,
        Some("qcHotWaterMode"),
        &[],
    )
    .adoptable()
    .common("qcHotWaterMode")
    .web(Real),
    row(
        "QC_HOT_WATER_TIME",
        Machine,
        ReadOnly,
        AppPrefs,
        Snapshot,
        Some("qcHotWaterTimeS"),
        &[],
    )
    .adoptable()
    .common("qcHotWaterTimeS")
    .web(Real),
    row(
        "QC_HOT_WATER_TIME_NO_LIMIT",
        Machine,
        ReadOnly,
        AppPrefs,
        Snapshot,
        Some("qcHotWaterTimeNoLimit"),
        &[],
    )
    .adoptable()
    .common("qcHotWaterTimeNoLimit")
    .web(Real),
    row(
        "QC_HOT_WATER_RATIO",
        Machine,
        ReadOnly,
        AppPrefs,
        Snapshot,
        Some("qcHotWaterRatio"),
        &[],
    )
    .adoptable()
    .common("qcHotWaterRatio")
    .web(Real),
    row(
        "QC_FLUSH_TIME",
        Machine,
        ReadOnly,
        AppPrefs,
        Snapshot,
        Some("qcFlushTimeS"),
        &[],
    )
    .adoptable()
    .common("qcFlushTimeS")
    .web(Real),
    row(
        "QC_FLUSH_TEMP",
        Machine,
        ReadOnly,
        AppPrefs,
        Snapshot,
        Some("qcFlushTempC"),
        &[],
    )
    .adoptable()
    .common("qcFlushTempC")
    .web(Real),
    row(
        "STEAM_ECO",
        Machine,
        ReadOnly,
        AppPrefs,
        Snapshot,
        Some("steamEco"),
        &[],
    )
    .adoptable()
    .common("steamEco")
    .web(Real),
    row(
        "STEAM_TWO_TAP",
        Machine,
        ReadOnly,
        AppPrefs,
        Snapshot,
        Some("steamTwoTap"),
        &[],
    )
    .adoptable()
    .common("steamTwoTap")
    .web(Real),
    row(
        "FAN_THRESHOLD",
        Machine,
        ReadOnly,
        AppPrefs,
        Snapshot,
        Some("fanThresholdC"),
        &[],
    )
    .adoptable()
    .common("fanThresholdC")
    .web(Real),
    row(
        "WATER_REFILL_POINT",
        Machine,
        ReadOnly,
        AppPrefs,
        Snapshot,
        Some("waterRefillPointMm"),
        &[],
    )
    .adoptable()
    .common("waterRefillPointMm")
    .web(Real),
    row(
        "HEATER_VOLTAGE",
        Machine,
        ReadOnly,
        SettingStore::Machine,
        Snapshot,
        Some("heaterVoltage"),
        &[],
    )
    .web(Real),
    row(
        "FLOW_MULTIPLIER",
        Machine,
        ReadOnly,
        SettingStore::Machine,
        Snapshot,
        Some("flowMultiplier"),
        &[],
    )
    .web(Real),
    // Temperature and pressure calibration (#631): written to the DE1 on
    // both shells, read from it; a remote shows "Change on <hub>".
    row(
        "TEMP_CALIBRATION",
        Machine,
        ReadOnly,
        SettingStore::Machine,
        NoneAvailable,
        None,
        &[],
    )
    .web(Real),
    row(
        "PRESSURE_CALIBRATION",
        Machine,
        ReadOnly,
        SettingStore::Machine,
        NoneAvailable,
        None,
        &[],
    )
    .web(Real),
    // A per-device platform setting on both shells (#651), kept by Restore
    // defaults, carried in each shell's own backup blob.
    row(
        "LINE_FREQUENCY",
        Machine,
        ReadOnly,
        AppPrefs,
        Snapshot,
        Some("lineFrequencyOverride"),
        &["lineFrequencyHz"],
    )
    .web(Real)
    .web_key("lineFrequencyHz"),
    row(
        "CUP_WARMER_TEMP",
        Machine,
        ReadOnly,
        SettingStore::Machine,
        Snapshot,
        Some("cupWarmerTempC"),
        &[],
    )
    .web(Real),
    row(
        "SCALE_VOLUME",
        Machine,
        ReadOnly,
        SettingStore::Scale,
        ScaleEcho,
        None,
        &[],
    )
    .web(Real),
    row(
        "SCALE_STANDBY",
        Machine,
        ReadOnly,
        SettingStore::Scale,
        ScaleEcho,
        None,
        &[],
    )
    .web(Real),
    row(
        "SCALE_FLOW_SMOOTHING",
        Machine,
        ReadOnly,
        SettingStore::Scale,
        ScaleEcho,
        None,
        &[],
    ),
    row(
        "SCALE_ANTI_MISTOUCH",
        Machine,
        ReadOnly,
        SettingStore::Scale,
        NoneAvailable,
        None,
        &[],
    ),
    row(
        "SCALE_MODE",
        Machine,
        ReadOnly,
        SettingStore::Scale,
        NoneAvailable,
        None,
        &[],
    ),
    row(
        "SCALE_AUTO_STOP",
        Machine,
        ReadOnly,
        SettingStore::Scale,
        ScaleEcho,
        None,
        &[],
    )
    .web(Real),
    row(
        "SCALE_POWER_ON",
        Machine,
        ReadOnly,
        SettingStore::Scale,
        NoneAvailable,
        None,
        &[],
    ),
    row(
        "SCALE_MODES_OFFERED",
        Machine,
        ReadOnly,
        SettingStore::Scale,
        NoneAvailable,
        None,
        &[],
    ),
    row(
        "STOP_ON_WEIGHT",
        Session,
        Relayed,
        AppPrefs,
        Snapshot,
        Some("stopOnWeight"),
        &[],
    )
    .adoptable()
    .common("stopOnWeight")
    .web(Real),
    row(
        "AUTO_TARE",
        Session,
        Relayed,
        AppPrefs,
        Snapshot,
        Some("autoTare"),
        &[],
    )
    .adoptable()
    .common("autoTare")
    .web(Real),
    row(
        "MAX_SHOT_DURATION",
        Session,
        ReadOnly,
        AppPrefs,
        Snapshot,
        Some("maxShotDurationS"),
        &[],
    )
    .adoptable()
    .common("maxShotDurationS")
    .web(Real),
    row(
        "VOLUME_STOP_WITH_SCALE",
        Session,
        ReadOnly,
        AppPrefs,
        Snapshot,
        Some("volumeStopWithScale"),
        &[],
    )
    .adoptable()
    .common("volumeStopWithScale")
    .web(Real),
    row(
        "REQUIRE_SCALE",
        Session,
        ReadOnly,
        AppPrefs,
        Snapshot,
        Some("requireScale"),
        &[],
    )
    .adoptable()
    .common("requireScale")
    .web(Real),
    row(
        "FLOW_ESTIMATE_STOP",
        Session,
        ReadOnly,
        AppPrefs,
        NoneAvailable,
        None,
        &[],
    )
    .common("flowEstimateStop")
    .web(Real),
    // Kept per kind of scale (#1513). The hub's shot switches the scale, and
    // the snapshot doesn't carry it, so a remote can't show it.
    row(
        "SCALE_TIMER_MODES",
        Session,
        ReadOnly,
        AppPrefs,
        NoneAvailable,
        None,
        &[],
    )
    .common("scaleTimerModes")
    .web(Real),
    // The device holding the scales turns them off (X109), and the snapshot
    // doesn't carry the choice, so a remote can't show it.
    row(
        "SCALE_OFF_ON_SLEEP",
        Session,
        ReadOnly,
        AppPrefs,
        NoneAvailable,
        None,
        &[],
    )
    .common("scaleOffOnSleep")
    .web(Real),
    row(
        "DOSE_SCALE_OFF_ON_SLEEP",
        Session,
        ReadOnly,
        AppPrefs,
        NoneAvailable,
        None,
        &[],
    )
    .common("doseScaleOffOnSleep")
    .web(Real),
    row(
        "WATER_AFTER_SHOT",
        Session,
        ReadOnly,
        AppPrefs,
        NoneAvailable,
        None,
        &[],
    )
    .common("waterAfterShot")
    .web(Real),
    row(
        "PRE_FLUSH",
        Session,
        ReadOnly,
        AppPrefs,
        Snapshot,
        Some("preFlush"),
        &[],
    )
    .adoptable()
    .common("preFlush")
    .web(Real),
    row(
        "STEAM_PURGE",
        Session,
        ReadOnly,
        AppPrefs,
        Snapshot,
        Some("steamPurge"),
        &[],
    )
    .adoptable()
    .common("steamPurge")
    .web(Real),
    row(
        "STEAM_FROM_MILK",
        Session,
        ReadOnly,
        AppPrefs,
        NoneAvailable,
        None,
        &[],
    )
    .common("steamFromMilk")
    .web(Real),
    row(
        "STEAM_LEARN_FROM_STOPS",
        Session,
        ReadOnly,
        AppPrefs,
        NoneAvailable,
        None,
        &[],
    )
    .common("steamLearnFromStops")
    .web(Real),
    row(
        "IDLE_SLEEP",
        Session,
        ReadOnly,
        AppPrefs,
        Snapshot,
        Some("idleSleepMin"),
        &[],
    )
    .adoptable()
    .common("idleSleepMin")
    .web(Real),
    row(
        "MACHINE_SCHEDULE",
        Session,
        ReadOnly,
        AppPrefs,
        Snapshot,
        Some("machineSchedule"),
        &[],
    )
    .common("machineSchedule")
    .web(Real),
    row(
        "QC_GRIND",
        Session,
        Relayed,
        AppPrefs,
        Snapshot,
        Some("qcGrind"),
        &[],
    )
    .adoptable()
    .backed_up()
    .web(Real),
    row(
        "ACTIVE_PROFILE",
        Session,
        Relayed,
        AppPrefs,
        Snapshot,
        Some("activeProfileId"),
        &[],
    )
    .adoptable()
    .web(Real),
    row(
        "ACTIVE_BEAN",
        Session,
        Relayed,
        Library,
        Snapshot,
        Some("activeBeanId"),
        &[],
    )
    .adoptable()
    .web(Real),
    row(
        "ACTIVE_GRINDER",
        Session,
        Relayed,
        Library,
        Snapshot,
        Some("activeGrinderId"),
        &["activeGrinderName", "activeGrinderScale"],
    )
    .web(Real),
    row(
        "BREW_PARAMS",
        Session,
        Relayed,
        Memory,
        Snapshot,
        Some("cup"),
        &[],
    )
    .adoptable()
    .per_session()
    .web(Real),
    row(
        "GRINDER_MODEL",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    )
    .common("grinderModel")
    .web(Real),
    row(
        "THEME_MODE",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    )
    .common("themeMode")
    .web(Real),
    row(
        "WEIGHT_UNIT",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    )
    .common("weightUnit")
    .web(Real),
    row(
        "TEMP_UNIT",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    )
    .common("tempUnit")
    .web(Real),
    row(
        "PRESSURE_UNIT",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    )
    .common("pressureUnit")
    .web(Real),
    row(
        "VOLUME_UNIT",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    )
    .common("volumeUnit")
    .web(Real),
    row(
        "WATER_LEVEL_UNIT",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    )
    .common("waterLevelUnit")
    .web(Real),
    row(
        "WATER_WARN",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    )
    .common("waterWarnMl")
    .web(Real),
    row(
        "CHART_CHANNELS",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    )
    .common("chartChannels")
    .web(Real),
    row(
        "GRAPH_BEHIND",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    )
    .common("graphBehind")
    .web(Real),
    row(
        "KEEP_SCREEN_ON_BREW",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    )
    .common("keepScreenOnBrew")
    .web(Real),
    row(
        "BREW_CUE_SOUND",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    )
    .common("brewCueSound")
    .web(Real),
    row(
        "BREW_CUE_HAPTICS",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    )
    .common("brewCueHaptics")
    .web(Real),
    row(
        "GRIND_AUTO_SAVE",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    )
    .common("grindAutoSave")
    .web(Real),
    row(
        "GRINDER_IN_DEVICES",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    )
    .common("grinderInDevices")
    .web(Real),
    row(
        "GRINDER_APPLY_SETTINGS",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    )
    .common("grinderApplySettings")
    .web(Real),
    row(
        "SCALE_BUTTONS",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    )
    .common("scaleButtons")
    .web(Real),
    row(
        "SHOW_BUTTON_FEEDBACK",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    )
    .common("showButtonFeedback")
    .web(Real),
    // "Smooth pressure curve" (X8, #630): shared and real on both shells.
    // "Telemetry rate" was removed from both then.
    row(
        "SMOOTH_PRESSURE",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    )
    .common("smoothPressure")
    .web(Real),
    row(
        "SCALE_BUTTONS_NUDGED",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    ),
    row(
        "SCREENSAVER_AFTER",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    )
    .web(Real)
    .web_key("screensaverAfterMin"),
    row(
        "KEEP_SCREEN_AWAKE",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    )
    .web(Real)
    .web_key("keepScreenAwake"),
    row(
        "WAKE_MACHINE_WITH_SAVER",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    )
    .web(Real)
    .web_key("wakeMachineWithSaver"),
    row(
        "SLEEP_ON_QUIT",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    ),
    row(
        "SLEEP_MACHINE_WITH_SAVER",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    ),
    row(
        "KEEP_CONNECTED_SCREEN_OFF",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    ),
    row(
        "USB_CHARGING_MODE",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    )
    .common("usbChargingMode")
    .web(Real),
    row(
        "SHOW_DEBUG_PANEL",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    )
    .common("showDebugPanel")
    .web(Real),
    row(
        "AUTO_DRIVE_BACKUP",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    ),
    row(
        "DRIVE_BACKUP_WEEKLY",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    ),
    row(
        "DRIVE_BACKUP_WIFI_ONLY",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    ),
    row(
        "DRIVE_COPIES_KEEP",
        Personal,
        Local,
        SettingStore::Drive,
        NotMirrored,
        None,
        &[],
    ),
    row(
        "BLE_SESSIONS_KEEP",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    ),
    row(
        "AUTO_UPDATE_CHECK",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    ),
    row(
        "LAST_UPDATE_CHECK_AT",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    ),
    row(
        "LAST_SEEN_LATEST_VERSION",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    ),
    row(
        "LAST_BREW_LOG_METHOD",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    ),
    row(
        "DEFAULT_DOSE",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    )
    .common("defaultDoseG")
    .web(Real),
    row(
        "DEFAULT_RATIO",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    )
    .common("defaultRatio")
    .web(Real),
    row(
        "DEFAULT_BREW_TEMP",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    )
    .common("defaultBrewTempC")
    .web(Real),
    row(
        "DEFAULT_PREINFUSE",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    )
    .common("defaultPreinfuseS")
    .web(Real),
    row(
        "BARISTA_NAME",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    )
    .common("baristaName")
    .web(Real),
    row(
        "DE1_ADDRESS",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    ),
    row(
        "SCALE_ADDRESS",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    ),
    row(
        "SCALE_NAME",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    ),
    row(
        "DOSE_SCALE_ADDRESS",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    ),
    row(
        "DOSE_SCALE_NAME",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    ),
    row(
        "DOSE_SCALE_FILL_BREW",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    ),
    row(
        "DOSE_SCALE_TARE_CUP",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    ),
    row(
        "DOSE_SCALE_AVOID_AUTO",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    ),
    row(
        "GRINDER_ADDRESS",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    )
    .web(Placeholder),
    row(
        "GRINDER_NAME",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    ),
    row(
        "THERMOMETER_ADDRESS",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    ),
    row(
        "THERMOMETER_NAME",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    ),
    row(
        "GRINDER_LINKED_ADDRESS",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    ),
    row(
        "GRINDER_LINKED_ID",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    ),
    row(
        "DE1_COMPANION_ID",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    ),
    row(
        "SCALE_COMPANION_ID",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    ),
    row(
        "COMPANION_DECLINED",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    ),
    row(
        "PROXY_ROLE",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    )
    .web(PlatformForced(HUB_ONLY)),
    row(
        "PROXY_HOST",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    )
    .web(PlatformForced(NO_WEB_REMOTE)),
    row(
        "PROXY_PORT",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    )
    .web(PlatformForced(NO_WEB_REMOTE)),
    row(
        "REPLAY_PRIMARY",
        Personal,
        Local,
        AppPrefs,
        NotMirrored,
        None,
        &[],
    )
    .web(PlatformForced(NO_WEB_REMOTE)),
    row(
        "FILTER_CAPACITY",
        Personal,
        Local,
        Maintenance,
        NotMirrored,
        None,
        &[],
    )
    .backed_up()
    .web(Real),
    row(
        "DESCALE_INTERVAL",
        Personal,
        Local,
        Maintenance,
        NotMirrored,
        None,
        &[],
    )
    .backed_up()
    .web(Real),
    row(
        "CLEAN_INTERVAL",
        Personal,
        Local,
        Maintenance,
        NotMirrored,
        None,
        &[],
    )
    .backed_up()
    .web(Real),
    row(
        "FILTER_REMINDER",
        Personal,
        Local,
        Maintenance,
        NotMirrored,
        None,
        &[],
    )
    .backed_up()
    .web(Real),
    row(
        "DESCALE_REMINDER",
        Personal,
        Local,
        Maintenance,
        NotMirrored,
        None,
        &[],
    )
    .backed_up()
    .web(Real),
    row(
        "CLEAN_REMINDER",
        Personal,
        Local,
        Maintenance,
        NotMirrored,
        None,
        &[],
    )
    .backed_up()
    .web(Real),
    row(
        "SCREEN_INTERVAL_SHOTS",
        Personal,
        Local,
        Maintenance,
        NotMirrored,
        None,
        &[],
    )
    .backed_up()
    .web(Real),
    row(
        "SCREEN_INTERVAL_DAYS",
        Personal,
        Local,
        Maintenance,
        NotMirrored,
        None,
        &[],
    )
    .backed_up()
    .web(Real),
    row(
        "SCREEN_REMINDER",
        Personal,
        Local,
        Maintenance,
        NotMirrored,
        None,
        &[],
    )
    .backed_up()
    .web(Real),
    row(
        "BURR_INTERVALS",
        Personal,
        Local,
        Maintenance,
        NotMirrored,
        None,
        &[],
    )
    .backed_up()
    .web(Real),
    row(
        "VISUALIZER_AUTO_UPLOAD",
        Personal,
        Local,
        Visualizer,
        NotMirrored,
        None,
        &[],
    )
    .backed_up()
    .web(Real),
    row(
        "VISUALIZER_PRIVACY",
        Personal,
        Local,
        Visualizer,
        NotMirrored,
        None,
        &[],
    )
    .backed_up()
    .web(Real),
    row(
        "VISUALIZER_INCLUDE_PROFILE",
        Personal,
        Local,
        Visualizer,
        NotMirrored,
        None,
        &[],
    )
    .backed_up()
    .web(Real),
    row(
        "VISUALIZER_INCLUDE_NOTES",
        Personal,
        Local,
        Visualizer,
        NotMirrored,
        None,
        &[],
    )
    .backed_up()
    .web(Real),
    row(
        "VISUALIZER_SHOTS_DIRECTION",
        Personal,
        Local,
        Visualizer,
        NotMirrored,
        None,
        &[],
    )
    .backed_up()
    .web(Real),
    row(
        "VISUALIZER_BEANS_DIRECTION",
        Personal,
        Local,
        Visualizer,
        NotMirrored,
        None,
        &[],
    )
    .backed_up()
    .web(Real),
    row(
        "VISUALIZER_ROASTERS_DIRECTION",
        Personal,
        Local,
        Visualizer,
        NotMirrored,
        None,
        &[],
    )
    .backed_up()
    .web(Real),
    row(
        "DECENT_AUTO_UPLOAD",
        Personal,
        Local,
        Decent,
        NotMirrored,
        None,
        &[],
    )
    .web(Real),
    // Rows a shell shows as "Soon", or stores on the web only.
    row("DENSITY", Personal, Local, AppPrefs, NotMirrored, None, &[])
        .android(Placeholder)
        .web(Placeholder)
        .web_key("density"),
    row(
        "WATER_SOURCE",
        Personal,
        Local,
        Unstored,
        NotMirrored,
        None,
        &[],
    )
    .android(Placeholder)
    .web(Placeholder),
    row(
        "WATER_HARDNESS",
        Personal,
        Local,
        Unstored,
        NotMirrored,
        None,
        &[],
    )
    .android(Placeholder)
    .web(Placeholder),
    row(
        "WATER_TDS",
        Personal,
        Local,
        Unstored,
        NotMirrored,
        None,
        &[],
    )
    .android(Placeholder)
    .web(Placeholder),
    // Webhooks (#661, X19): shared and backed up; only the device holding the
    // DE1 sends, so a remote shows the hub's choice as "Set on <hub>". A
    // restore holds them for the user's OK (`webhook::webhook_restore_hold`).
    row(
        "WEBHOOK_ENABLED",
        Session,
        ReadOnly,
        AppPrefs,
        NoneAvailable,
        None,
        &[],
    )
    .common("webhookEnabled")
    .web(Real),
    row(
        "WEBHOOK_URL",
        Session,
        ReadOnly,
        AppPrefs,
        NoneAvailable,
        None,
        &[],
    )
    .common("webhookUrl")
    .web(Real),
    row(
        "WEBHOOK_EVENTS",
        Session,
        ReadOnly,
        AppPrefs,
        NoneAvailable,
        None,
        &[],
    )
    .common("webhookEvents")
    .web(Real),
];

/// [`SETTINGS`] as JSON, for the shells' registry tests.
#[must_use]
pub fn settings_registry_json() -> String {
    serde_json::to_string(SETTINGS).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use serde::Deserialize;
    use serde::de::{self, Deserializer, Visitor};

    use super::*;
    use crate::app_settings::CommonSettings;

    /// A deserializer that only records the struct's field names.
    struct Fields(Vec<&'static str>);

    impl<'de> Deserializer<'de> for &mut Fields {
        type Error = de::value::Error;

        fn deserialize_any<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Self::Error> {
            Err(de::Error::custom("fields only"))
        }

        fn deserialize_struct<V: Visitor<'de>>(
            self,
            _: &'static str,
            fields: &'static [&'static str],
            _: V,
        ) -> Result<V::Value, Self::Error> {
            self.0.extend(fields);
            Err(de::Error::custom("fields only"))
        }

        serde::forward_to_deserialize_any! {
            bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
            bytes byte_buf option unit unit_struct newtype_struct seq tuple
            tuple_struct map enum identifier ignored_any
        }
    }

    #[test]
    fn every_common_settings_field_is_in_the_registry() {
        let mut fields = Fields(Vec::new());
        let _ = CommonSettings::deserialize(&mut fields);
        let fields: BTreeSet<&str> = fields.0.into_iter().collect();
        assert!(fields.len() > 40, "{fields:?}");
        let listed: BTreeSet<&str> = SETTINGS.iter().filter_map(|s| s.common_field).collect();
        assert_eq!(listed, fields, "CommonSettings and the registry disagree");
        for s in SETTINGS.iter().filter(|s| s.common_field.is_some()) {
            assert!(s.backed_up && s.web == Exposure::Real, "{}", s.key);
            assert_eq!(s.android, Exposure::Real, "{}", s.key);
        }
    }

    #[test]
    fn keys_are_unique_and_rows_are_consistent() {
        let mut keys = BTreeSet::new();
        for s in SETTINGS {
            assert!(keys.insert(s.key), "{} twice", s.key);
            // A snapshot field exactly when mirrored by snapshot.
            assert_eq!(
                s.snapshot_field.is_some(),
                s.mirrored_via == MirrorSource::Snapshot,
                "{}",
                s.key
            );
            assert!(s.snapshot_extras.is_empty() || s.snapshot_field.is_some());
            // Personal settings stay on the device; the others never do.
            assert_eq!(
                s.group == SettingGroup::Personal,
                s.on_remote == OnRemote::Local,
                "{}",
                s.key
            );
            // A "Soon" row stores nothing that a shell reads.
            if s.store == SettingStore::Unstored {
                assert!(!s.backed_up && s.android != Exposure::Real && s.web != Exposure::Real);
            }
        }
        let web_keys: Vec<_> = SETTINGS.iter().filter_map(|s| s.web_key).collect();
        assert_eq!(
            web_keys.len(),
            web_keys.iter().collect::<BTreeSet<_>>().len()
        );
    }

    #[test]
    fn the_registry_round_trips_as_json() {
        let v: serde_json::Value = serde_json::from_str(&settings_registry_json()).unwrap();
        let rows = v.as_array().unwrap();
        assert_eq!(rows.len(), SETTINGS.len());
        let proxy = rows.iter().find(|r| r["key"] == "PROXY_ROLE").unwrap();
        assert_eq!(proxy["web"]["kind"], "platformForced");
        assert_eq!(proxy["web"]["reason"], HUB_ONLY);
        assert_eq!(proxy["android"]["kind"], "real");
        assert_eq!(proxy["group"], "personal");
    }
}
