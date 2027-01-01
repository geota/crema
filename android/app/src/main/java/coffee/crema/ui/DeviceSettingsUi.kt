package coffee.crema.ui

/**
 * This device's own settings, the part of [MainUiState] (#880) that is how
 * this device looks, sounds and keeps itself: theme, units, the chart, cues,
 * staying connected, backups and the update check. A remote never takes them
 * from its hub. Saved in [coffee.crema.settings.AppPrefs] by [SettingsController].
 * Read through [MainUiState]'s same-named getters; written as
 * `it.copy(deviceSettings = it.deviceSettings.copy(...))`.
 */
data class DeviceSettingsUi(
    /** Theme mode — `"system" | "light" | "dark"` (Settings), persisted. */
    val themeMode: String = DefaultPrefs.themeMode,
    // ── Display units (issue 44) ─────────────────────────────────────────────
    // The user's chosen display unit per dimension; everything is stored
    // canonical (g / °C / bar / ml) and routed through `Format.kt` for display.
    // Persisted in AppPrefs; defaults match the web shell.
    /** Weight unit for dose/yield/scale readouts — `"g" | "oz"`. */
    val weightUnit: String = DefaultPrefs.weightUnit,
    /** Temperature unit for every temp readout — `"C" | "F"`. */
    val tempUnit: String = DefaultPrefs.tempUnit,
    /** Pressure unit for the pressure channel — `"bar" | "psi"`. */
    val pressureUnit: String = DefaultPrefs.pressureUnit,
    /** Volume unit for water/dispensed readouts — `"ml" | "floz"`. */
    val volumeUnit: String = DefaultPrefs.volumeUnit,
    /** Water-tank readout style — `"ml" | "percent"` (geota/crema#33). */
    val waterLevelUnit: String = DefaultPrefs.waterLevelUnit,
    /**
     * Which telemetry channels the live chart draws — keys: `pressure`, `flow`,
     * `headTemp`, `mixTemp`, `weight`, `weightFlow`, `dispensedVolume`,
     * `resistance`. A local display pref toggled from Quick Controls; defaults
     * match the web (pressure / flow / weight).
     */
    val chartChannels: Set<String> = DefaultPrefs.chartChannels,
    /** "Smooth pressure curve" (persisted, shared, X8); null = never set, read as on. */
    val smoothPressure: Boolean? = null,
    /** "Behind the graph" (persisted, shared); null = never set, read as nothing. */
    val graphBehind: coffee.crema.core.GraphBehind? = null,
    /** Hold the screen on while a shot is pulling (Settings → Display). */
    val keepScreenOnBrew: Boolean = DefaultPrefs.keepScreenOnBrew,
    /** Guided-brew cue sound / vibration (Settings → Display + the Brew setup
     *  bell). Null = never chosen — read through [coffee.crema.ui.brewlog.BrewCueDefaults]. */
    val brewCueSound: Boolean? = null,
    val brewCueHaptics: Boolean? = null,
    /** Devices → Grinder "Save each shot's grind to its bag" (#488): personal,
     *  per device. Null = never set → off. */
    val grindAutoSave: Boolean? = null,
    /** Default barista stamped on new shots / brew logs (Settings). Blank = unset. */
    val baristaName: String = DefaultPrefs.baristaName,
    val showDebugPanel: Boolean = DefaultPrefs.showDebugPanel,
    /** Put the DE1 to sleep when Crema is QUIT (task swiped from recents) —
     *  never on mere backgrounding. Best-effort; idle + primary only. */
    val sleepOnQuit: Boolean = true,
    /** Keep the DE1 connected + auto-reconnecting while the screen is OFF, via a
     *  foreground service (geota/crema#65). The EFFECTIVE value (the raw pref
     *  resolved against the form-factor default: tablet on / phone off); the
     *  service still only engages while charging. */
    val keepConnectedScreenOff: Boolean = false,
    /** Daily automatic Google Drive backup while Drive is linked (issue #36). */
    val autoDriveBackup: Boolean = true,
    /** Automatic Drive backup weekly rather than daily (#311). */
    val driveBackupWeekly: Boolean = false,
    /** Automatic backups only on an unmetered network (#311). */
    val driveBackupWifiOnly: Boolean = true,
    /** BLE sessions whose raw capture is kept (#311). */
    val bleSessionsKeep: Int = coffee.crema.ble.BleSessionRecorder.NEW_INSTALL_SESSIONS_KEEP,
    /** Daily automatic release check against GitHub — default OFF (opt-in
     *  phone-home; the manual About → Check button always works). */
    val autoUpdateCheck: Boolean = false,
    /** Epoch ms of the last automatic release-check attempt (24 h throttle). */
    val lastUpdateCheckAtMs: Long? = null,
    /** The newest version already notified about — notify once per build. */
    val lastSeenLatestVersion: String? = null,
)
