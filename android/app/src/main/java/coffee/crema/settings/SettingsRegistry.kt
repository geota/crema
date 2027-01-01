package coffee.crema.settings

import coffee.crema.machine.MachineCommand
import coffee.crema.machine.QcField

/*
 * Settings ownership (spec `.scratch/settings-ownership/SPEC.md` §5, §7.1):
 * one registry tags every setting Crema stores or edits as machine (A),
 * session (B) or personal (C), and says what a remote does with it. Tests
 * fail when a stored field, a public setter or a config-snapshot field is
 * left untagged (SettingsRegistryTest).
 */

/** Whose setting it is. */
enum class SettingGroup {
    /** Machine: written to the DE1 (or the scale) by the device that holds it. */
    A_MACHINE,

    /** Session: drives the hub's shot, records and timers. */
    B_SESSION,

    /** Personal: this device's own look, habits and bindings. */
    C_PERSONAL,
}

/** What a remote does with a setting. */
enum class OnRemote {
    /** Shows the hub's value; an edit goes to the hub as its #203 command. */
    RELAYED,

    /** Shows the hub's value, labelled "Change on <hub>". */
    READ_ONLY,

    /** The device's own value. */
    LOCAL,
}

/** How a remote learns the hub's value. */
enum class MirrorSource {
    /** A field of the hub's config snapshot ([ConfigSnapshot]). */
    SNAPSHOT,

    /** The mirrored scale stream echoes it (Bookoo only): known once reported. */
    SCALE_ECHO,

    /** No scale echoes it: always unknown on a remote. */
    NONE_AVAILABLE,

    /** Never mirrored (personal settings). */
    NONE,
}

/** Where a setting lives on the device that owns it. */
enum class SettingStore { APP_PREFS, LIBRARY, MEMORY, MACHINE, SCALE, MAINTENANCE, VISUALIZER, DECENT, DRIVE }

private const val VM = "MainViewModel"

/**
 * Every setting, with its §5 row. [storeField] is the property in its store's
 * serializer (null for the library, memory, machine and scale); [snapshotField]
 * is set exactly when [mirroredVia] is [MirrorSource.SNAPSHOT], and
 * [snapshotExtras] names the snapshot fields that travel with it. [uiField] is
 * the [coffee.crema.ui.MainUiState] property that shows it. [setters] are the
 * public functions that change it, as `Owner.name(ParamTypes)`.
 */
enum class Setting(
    val group: SettingGroup,
    val onRemote: OnRemote,
    val store: SettingStore,
    val storeField: String?,
    val mirroredVia: MirrorSource,
    val snapshotField: String?,
    val adoptable: Boolean,
    val setters: List<String>,
    val uiField: String? = storeField,
    val snapshotExtras: List<String> = emptyList(),
) {
    // ── A: machine (29) ──────────────────────────────────────────────────────
    QC_STEAM_TEMP(A, RO, AP, "qcSteamTempC", SNAP, "qcSteamTempC", true, listOf("$VM.setQcSteamTemp(Float)")),
    QC_STEAM_TIME(A, RO, AP, "qcSteamTimeS", SNAP, "qcSteamTimeS", true, listOf("$VM.setQcSteamTime(Float)")),
    QC_STEAM_FLOW(A, RO, AP, "qcSteamFlowMlS", SNAP, "qcSteamFlowMlS", true, listOf("$VM.setQcSteamFlow(Float)")),
    QC_HOT_WATER_TEMP(A, RO, AP, "qcHotWaterTempC", SNAP, "qcHotWaterTempC", true, listOf("$VM.setQcHotWaterTemp(Float)")),
    QC_HOT_WATER_VOLUME(
        A, RO, AP, "qcHotWaterVolumeMl", SNAP, "qcHotWaterVolumeMl", true,
        listOf("$VM.setQcHotWaterVolume(Float)", "$VM.setHotWaterDose(HotWaterDose)"),
    ),
    // The hot-water dose (hot-water modes spec §2.6, A22–A25): one LocalOnly
    // edit sets them, so a remote shows the hub's and refuses an edit.
    QC_HOT_WATER_MODE(A, RO, AP, "qcHotWaterMode", SNAP, "qcHotWaterMode", true, listOf("$VM.setHotWaterDose(HotWaterDose)")),
    QC_HOT_WATER_TIME(A, RO, AP, "qcHotWaterTimeS", SNAP, "qcHotWaterTimeS", true, listOf("$VM.setHotWaterDose(HotWaterDose)")),
    QC_HOT_WATER_TIME_NO_LIMIT(A, RO, AP, "qcHotWaterTimeNoLimit", SNAP, "qcHotWaterTimeNoLimit", true, listOf("$VM.setHotWaterDose(HotWaterDose)")),
    QC_HOT_WATER_RATIO(A, RO, AP, "qcHotWaterRatio", SNAP, "qcHotWaterRatio", true, listOf("$VM.setHotWaterDose(HotWaterDose)")),
    QC_FLUSH_TIME(A, RO, AP, "qcFlushTimeS", SNAP, "qcFlushTimeS", true, listOf("$VM.setQcFlushTime(Float)")),
    QC_FLUSH_TEMP(A, RO, AP, "qcFlushTempC", SNAP, "qcFlushTempC", true, listOf("$VM.setQcFlushTemp(Float)")),
    STEAM_ECO(A, RO, AP, "steamEco", SNAP, "steamEco", true, listOf("$VM.setSteamEco(Boolean)")),
    STEAM_TWO_TAP(A, RO, AP, "steamTwoTap", SNAP, "steamTwoTap", true, listOf("$VM.setSteamTwoTap(Boolean)")),
    FAN_THRESHOLD(A, RO, AP, "fanThresholdC", SNAP, "fanThresholdC", true, listOf("$VM.setFanThreshold(Float)")),
    WATER_REFILL_POINT(A, RO, AP, "waterRefillPointMm", SNAP, "waterRefillPointMm", true, listOf("$VM.setWaterRefillPointMm(Float)")),
    HEATER_VOLTAGE(A, RO, SettingStore.MACHINE, null, SNAP, "heaterVoltage", false, listOf("$VM.setHeaterVoltage(Int)"), uiField = "de1MachineInfo"),
    FLOW_MULTIPLIER(A, RO, SettingStore.MACHINE, null, SNAP, "flowMultiplier", false, listOf("$VM.setFlowMultiplier(Float)"), uiField = "de1MachineInfo"),
    /** Temperature and pressure calibration (#631): on the DE1; a remote shows
     *  "Change on <hub>" (nothing relays it). */
    TEMP_CALIBRATION(A, RO, SettingStore.MACHINE, null, MirrorSource.NONE_AVAILABLE, null, false, listOf("$VM.writeCalibration(CalTarget, Float, Float)"), uiField = "de1Calibration"),
    PRESSURE_CALIBRATION(A, RO, SettingStore.MACHINE, null, MirrorSource.NONE_AVAILABLE, null, false, listOf("$VM.writeCalibration(CalTarget, Float, Float)"), uiField = "de1Calibration"),
    LINE_FREQUENCY(
        A, RO, SettingStore.APP_PREFS, "lineFrequencyOverride", SNAP, "lineFrequencyOverride", false, listOf("$VM.setLineFrequency(Float)"),
        uiField = "lineFreqOverride", snapshotExtras = listOf("lineFrequencyHz"),
    ),
    CUP_WARMER_TEMP(A, RO, SettingStore.MACHINE, null, SNAP, "cupWarmerTempC", false, listOf("$VM.setCupWarmerTemp(Int)"), uiField = "de1MachineInfo"),
    SCALE_VOLUME(A, RO, SettingStore.SCALE, null, MirrorSource.SCALE_ECHO, null, false, listOf("$VM.setScaleVolume(Int, ScaleRole)"), uiField = "scaleVolume"),
    SCALE_STANDBY(A, RO, SettingStore.SCALE, null, MirrorSource.SCALE_ECHO, null, false, listOf("$VM.setScaleStandbyMinutes(Int, ScaleRole)"), uiField = "scaleStandbyMinutes"),
    SCALE_FLOW_SMOOTHING(A, RO, SettingStore.SCALE, null, MirrorSource.SCALE_ECHO, null, false, listOf("$VM.setScaleFlowSmoothing(Boolean)"), uiField = "scaleFlowSmoothing"),
    SCALE_ANTI_MISTOUCH(A, RO, SettingStore.SCALE, null, MirrorSource.NONE_AVAILABLE, null, false, listOf("$VM.setScaleAntiMistouch(Boolean, ScaleRole)"), uiField = "scaleAntiMistouch"),
    SCALE_MODE(A, RO, SettingStore.SCALE, null, MirrorSource.NONE_AVAILABLE, null, false, listOf("$VM.setScaleMode(Int, ScaleRole)"), uiField = "scaleActiveMode"),
    SCALE_AUTO_STOP(A, RO, SettingStore.SCALE, null, MirrorSource.SCALE_ECHO, null, false, listOf("$VM.setScaleAutoStop(Int)", "$VM.setScaleAutoStopFor(Int, Int)"), uiField = "scaleAutoStop"),
    SCALE_POWER_ON(A, RO, SettingStore.SCALE, null, MirrorSource.NONE_AVAILABLE, null, false, listOf("$VM.setScalePowerOn(Int, ScaleRole)"), uiField = "scalePowerOn"),
    SCALE_MODES_OFFERED(A, RO, SettingStore.SCALE, null, MirrorSource.NONE_AVAILABLE, null, false, listOf("$VM.setScaleModeOffered(Int, Boolean, ScaleRole)"), uiField = "scaleOfferedModes"),

    // ── B: session (22) ──────────────────────────────────────────────────────
    STOP_ON_WEIGHT(B, REL, AP, "stopOnWeight", SNAP, "stopOnWeight", true, listOf("$VM.setStopOnWeight(Boolean)")),
    AUTO_TARE(B, REL, AP, "autoTare", SNAP, "autoTare", true, listOf("$VM.setAutoTare(Boolean)")),
    MAX_SHOT_DURATION(B, RO, AP, "maxShotDurationS", SNAP, "maxShotDurationS", true, listOf("$VM.setMaxShotDuration(Float?)")),
    VOLUME_STOP_WITH_SCALE(B, RO, AP, "volumeStopWithScale", SNAP, "volumeStopWithScale", true, listOf("$VM.setVolumeStopWithScale(Boolean)")),
    REQUIRE_SCALE(B, RO, AP, "requireScale", SNAP, "requireScale", true, listOf("$VM.setRequireScale(Boolean)")),
    /** The hub stops the shot, so its value is the one that counts; the
     *  snapshot doesn't carry it, so a remote can't show it. */
    FLOW_ESTIMATE_STOP(B, RO, AP, "flowEstimateStop", UNKNOWN, null, false, listOf("$VM.setFlowEstimateStop(Boolean)")),
    /** The hub's shot switches the scale (#1513), and the snapshot doesn't
     *  carry the choice, so a remote can't show it. */
    SCALE_TIMER_MODES(B, RO, AP, "scaleTimerModes", UNKNOWN, null, false, listOf("$VM.setScaleTimerMode(String, Int)")),
    /** The device holding the scales turns them off with the DE1 (X109); the
     *  snapshot doesn't carry the choice, so a remote can't show it. */
    SCALE_OFF_ON_SLEEP(B, RO, AP, "scaleOffOnSleep", UNKNOWN, null, false, listOf("$VM.setScaleOffOnSleep(Boolean)")),
    DOSE_SCALE_OFF_ON_SLEEP(B, RO, AP, "doseScaleOffOnSleep", UNKNOWN, null, false, listOf("$VM.setDoseScaleOffOnSleep(Boolean)")),
    /** Hot water after the shot (#864): the device holding the DE1 sets it. */
    WATER_AFTER_SHOT(B, RO, AP, "waterAfterShot", UNKNOWN, null, false, listOf("$VM.setWaterAfterShot(Boolean)")),
    PRE_FLUSH(B, RO, AP, "preFlush", SNAP, "preFlush", true, listOf("$VM.setPreFlush(Boolean)")),
    STEAM_PURGE(B, RO, AP, "steamPurge", SNAP, "steamPurge", true, listOf("$VM.setSteamPurge(Boolean)")),
    /** Steam time from milk weight (#848): the device holding the DE1 sets
     *  it; the snapshot doesn't carry these. */
    STEAM_FROM_MILK(B, RO, AP, "steamFromMilk", UNKNOWN, null, false, listOf("$VM.setSteamFromMilk(Boolean)")),
    STEAM_LEARN_FROM_STOPS(B, RO, AP, "steamLearnFromStops", UNKNOWN, null, false, listOf("$VM.setSteamLearnFromStops(Boolean)")),
    IDLE_SLEEP(B, RO, AP, "idleSleepMin", SNAP, "idleSleepMin", true, listOf("$VM.setIdleSleepMin(Int)")),
    /** The hub wakes and sleeps the machine, so its schedule is the one that
     *  counts; the snapshot doesn't carry it, so a remote can't show it. */
    /** A remote shows the hub's, read-only (#678 item 5). */
    MACHINE_SCHEDULE(B, RO, AP, "machineSchedule", SNAP, "machineSchedule", false, listOf("$VM.setMachineSchedule(MachineSchedule)")),
    /** Webhooks (#661, X19): shared and backed up; only the device holding
     *  the DE1 sends, so its values are the ones that count. The snapshot
     *  doesn't carry them: a remote shows "Set on <hub>". */
    WEBHOOK_ENABLED(B, RO, AP, "webhookEnabled", UNKNOWN, null, false, listOf("$VM.setWebhookEnabled(Boolean)"), uiField = "webhooks"),
    WEBHOOK_URL(B, RO, AP, "webhookUrl", UNKNOWN, null, false, listOf("$VM.setWebhookUrl(String)"), uiField = "webhooks"),
    WEBHOOK_EVENTS(B, RO, AP, "webhookEvents", UNKNOWN, null, false, listOf("$VM.setWebhookEvent(String, Boolean)"), uiField = "webhooks"),
    QC_GRIND(B, REL, AP, "qcGrind", SNAP, "qcGrind", true, listOf("$VM.setQcGrind(Float)", "$VM.setQcGrindText(String)")),
    ACTIVE_PROFILE(B, REL, AP, "activeProfileId", SNAP, "activeProfileId", true, listOf("$VM.setActiveProfile(String)")),
    ACTIVE_BEAN(B, REL, SettingStore.LIBRARY, null, SNAP, "activeBeanId", true, listOf("$VM.setActiveBean(String?)"), uiField = "activeBeanId"),
    /** The active grinder (#488): a pointer into the hub's library, so a remote
     *  never adopts it (its own grinders are its own, review F3). */
    ACTIVE_GRINDER(
        B, REL, SettingStore.LIBRARY, null, SNAP, "activeGrinderId", false, listOf("$VM.setActiveGrinder(String?)"),
        uiField = "activeGrinderId", snapshotExtras = listOf("activeGrinderName", "activeGrinderScale"),
    ),
    /** This cup (#663): the hub's changes and resolved cup in the snapshot's
     *  `cup`; a remote's edits relay as `AdjustCup` / `ResetCup`. */
    BREW_PARAMS(
        B, REL, SettingStore.MEMORY, null, SNAP, "cup", true,
        listOf("$VM.setCupValue(CupField, Double?)", "$VM.setCupYieldMode(YieldMode)", "$VM.resetCup()"),
        uiField = "brewParams",
    ),

    // ── C: personal (61) ─────────────────────────────────────────────────────
    /** The pre-#488 Settings grinder: read once, by the grinder library's
     *  migration. No shot, upload or export falls back to it, and a remote
     *  neither shows nor adopts the hub's (REVIEW-FINAL S3, N8). */
    GRINDER_MODEL(C, LOC, AP, "grinderModel", NONE, null, false, emptyList()),
    THEME_MODE(C, LOC, AP, "themeMode", NONE, null, false, listOf("$VM.setThemeMode(String)")),
    WEIGHT_UNIT(C, LOC, AP, "weightUnit", NONE, null, false, listOf("$VM.setWeightUnit(String)")),
    TEMP_UNIT(C, LOC, AP, "tempUnit", NONE, null, false, listOf("$VM.setTempUnit(String)")),
    PRESSURE_UNIT(C, LOC, AP, "pressureUnit", NONE, null, false, listOf("$VM.setPressureUnit(String)")),
    VOLUME_UNIT(C, LOC, AP, "volumeUnit", NONE, null, false, listOf("$VM.setVolumeUnit(String)")),
    WATER_LEVEL_UNIT(C, LOC, AP, "waterLevelUnit", NONE, null, false, listOf("$VM.setWaterLevelUnit(String)")),
    WATER_WARN(C, LOC, AP, "waterWarnMl", NONE, null, false, listOf("$VM.setWaterWarnMl(Float)")),
    CHART_CHANNELS(C, LOC, AP, "chartChannels", NONE, null, false, listOf("$VM.toggleChartChannel(String, Boolean)")),
    KEEP_SCREEN_ON_BREW(C, LOC, AP, "keepScreenOnBrew", NONE, null, false, listOf("$VM.setKeepScreenOnBrew(Boolean)")),
    BREW_CUE_SOUND(C, LOC, AP, "brewCueSound", NONE, null, false, listOf("$VM.setBrewCueSound(Boolean)")),
    BREW_CUE_HAPTICS(C, LOC, AP, "brewCueHaptics", NONE, null, false, listOf("$VM.setBrewCueHaptics(Boolean)")),
    GRIND_AUTO_SAVE(C, LOC, AP, "grindAutoSave", NONE, null, false, listOf("$VM.setGrindAutoSave(Boolean)")),
    GRINDER_IN_DEVICES(C, LOC, AP, "grinderInDevices", NONE, null, false, listOf("$VM.setGrinderInDevices(Boolean)")),
    GRINDER_APPLY_SETTINGS(C, LOC, AP, "grinderApplySettings", NONE, null, false, listOf("$VM.setGrinderApplySettings(Boolean)")),
    /** What the scale's own buttons do (#672). Only the hub's core dispatches
     *  presses; a remote keeps its own map for when it stands alone. */
    SCALE_BUTTONS(C, LOC, AP, "scaleButtons", NONE, null, false, listOf(
        "$VM.setScaleButtonAction(String, Int, Boolean, ButtonContext, ButtonAction?, ScaleRole)",
        "$VM.resetScaleButtons(String, ScaleRole)",
    )),
    SHOW_BUTTON_FEEDBACK(C, LOC, AP, "showButtonFeedback", NONE, null, false, listOf("$VM.setShowButtonFeedback(Boolean)")),
    /** "Behind the graph": the earlier shot behind Brew's live graph. */
    GRAPH_BEHIND(C, LOC, AP, "graphBehind", NONE, null, false, listOf("$VM.setGraphBehind(GraphBehind)")),
    /** "Smooth pressure curve" (X8, #630): how this device draws its chart. */
    SMOOTH_PRESSURE(C, LOC, AP, "smoothPressure", NONE, null, false, listOf("$VM.setSmoothPressure(Boolean)")),
    /** The models whose first unmapped press offered "Set up"; no setter. */
    SCALE_BUTTONS_NUDGED(C, LOC, AP, "scaleButtonsNudged", NONE, null, false, emptyList()),
    SCREENSAVER_AFTER(C, LOC, AP, "screensaverAfterMin", NONE, null, false, listOf("$VM.setScreensaverAfterMin(Int)")),
    KEEP_SCREEN_AWAKE(C, LOC, AP, "keepScreenAwake", NONE, null, false, listOf("$VM.setKeepScreenAwake(KeepScreenAwake)")),
    WAKE_MACHINE_WITH_SAVER(C, LOC, AP, "wakeMachineWithSaver", NONE, null, false, listOf("$VM.setWakeMachineWithSaver(Boolean)")),
    SLEEP_ON_QUIT(C, LOC, AP, "sleepOnQuit", NONE, null, false, listOf("$VM.setSleepOnQuit(Boolean)")),
    /** Legacy, read only to migrate into [IDLE_SLEEP]; no setter. */
    SLEEP_MACHINE_WITH_SAVER(C, LOC, AP, "sleepMachineWithSaver", NONE, null, false, emptyList()),
    KEEP_CONNECTED_SCREEN_OFF(C, LOC, AP, "keepConnectedScreenOff", NONE, null, false, listOf("$VM.setKeepConnectedScreenOff(Boolean)")),
    USB_CHARGING_MODE(C, LOC, AP, "usbChargingMode", NONE, null, false, listOf("$VM.setUsbChargingMode(String)")),
    SHOW_DEBUG_PANEL(C, LOC, AP, "showDebugPanel", NONE, null, false, listOf("$VM.setShowDebugPanel(Boolean)")),
    AUTO_DRIVE_BACKUP(C, LOC, AP, "autoDriveBackup", NONE, null, false, listOf("$VM.setAutoDriveBackup(Boolean)")),
    DRIVE_BACKUP_WEEKLY(C, LOC, AP, "driveBackupWeekly", NONE, null, false, listOf("$VM.setDriveBackupWeekly(Boolean)")),
    DRIVE_BACKUP_WIFI_ONLY(C, LOC, AP, "driveBackupWifiOnly", NONE, null, false, listOf("$VM.setDriveBackupWifiOnly(Boolean)")),
    /** Kept in DriveSync's own state, so it survives a relaunch. */
    DRIVE_COPIES_KEEP(C, LOC, SettingStore.DRIVE, null, NONE, null, false, listOf("$VM.setDriveCopiesKeep(Int)"), uiField = "drive"),
    BLE_SESSIONS_KEEP(C, LOC, AP, "bleSessionsKeep", NONE, null, false, listOf("$VM.setBleSessionsKeep(Int)")),
    AUTO_UPDATE_CHECK(C, LOC, AP, "autoUpdateCheck", NONE, null, false, listOf("$VM.setAutoUpdateCheck(Boolean)")),
    LAST_UPDATE_CHECK_AT(C, LOC, AP, "lastUpdateCheckAtMs", NONE, null, false, emptyList()),
    LAST_SEEN_LATEST_VERSION(C, LOC, AP, "lastSeenLatestVersion", NONE, null, false, emptyList()),
    LAST_BREW_LOG_METHOD(C, LOC, AP, "lastBrewLogMethod", NONE, null, false, emptyList()),
    DEFAULT_DOSE(C, LOC, AP, "defaultDoseG", NONE, null, false, listOf(BREW_DEFAULTS_SETTER)),
    DEFAULT_RATIO(C, LOC, AP, "defaultRatio", NONE, null, false, listOf(BREW_DEFAULTS_SETTER)),
    DEFAULT_BREW_TEMP(C, LOC, AP, "defaultBrewTempC", NONE, null, false, listOf(BREW_DEFAULTS_SETTER)),
    DEFAULT_PREINFUSE(C, LOC, AP, "defaultPreinfuseS", NONE, null, false, listOf(BREW_DEFAULTS_SETTER)),
    BARISTA_NAME(C, LOC, AP, "baristaName", NONE, null, false, listOf("$VM.setBaristaName(String)")),
    DE1_ADDRESS(C, LOC, AP, "de1Address", NONE, null, false, listOf("ConnectionController.setDe1AutoConnect(Boolean)"), uiField = "rememberedDe1Address"),
    SCALE_ADDRESS(C, LOC, AP, "scaleAddress", NONE, null, false, listOf("ConnectionController.setScaleAutoConnect(Boolean)"), uiField = "rememberedScaleAddress"),
    SCALE_NAME(C, LOC, AP, "scaleName", NONE, null, false, emptyList(), uiField = "rememberedScaleName"),
    /** The dose scale beside the grinder (#665): its remembered device, and
     *  whether its steady weight fills Brew's dose. */
    DOSE_SCALE_ADDRESS(C, LOC, AP, "doseScaleAddress", NONE, null, false, listOf("$VM.connectDoseScale()", "$VM.disconnectDoseScale()", "$VM.forgetDoseScale()"), uiField = "doseScale"),
    DOSE_SCALE_NAME(C, LOC, AP, "doseScaleName", NONE, null, false, emptyList(), uiField = "doseScale"),
    DOSE_SCALE_FILL_BREW(C, LOC, AP, "doseScaleFillBrew", NONE, null, false, listOf("$VM.setDoseScaleFillBrew(Boolean)"), uiField = "doseScale"),
    /** "Tare a dosing cup" (#1526). */
    DOSE_SCALE_TARE_CUP(C, LOC, AP, "doseScaleTareCup", NONE, null, false, listOf("$VM.setDoseScaleTareCup(Boolean)"), uiField = "doseScale"),
    /** "Avoid Auto when dosing". */
    DOSE_SCALE_AVOID_AUTO(C, LOC, AP, "doseScaleAvoidAuto", NONE, null, false, listOf("$VM.setDoseScaleAvoidAuto(Boolean)"), uiField = "doseScale"),
    GRINDER_ADDRESS(C, LOC, AP, "grinderAddress", NONE, null, false, listOf("GrinderController.forget()"), uiField = "rememberedGrinderAddress"),
    GRINDER_NAME(C, LOC, AP, "grinderName", NONE, null, false, emptyList(), uiField = "rememberedGrinderName"),
    /** The remembered milk thermometer (#853). */
    THERMOMETER_ADDRESS(C, LOC, AP, "thermometerAddress", NONE, null, false, listOf("ThermometerController.forget()"), uiField = "rememberedThermometerAddress"),
    THERMOMETER_NAME(C, LOC, AP, "thermometerName", NONE, null, false, emptyList(), uiField = "rememberedThermometerName"),
    GRINDER_LINKED_ADDRESS(C, LOC, AP, "grinderLinkedAddress", NONE, null, false, emptyList()),
    GRINDER_LINKED_ID(C, LOC, AP, "grinderLinkedId", NONE, null, false, listOf("$VM.linkConnectedGrinder(String?)")),
    DE1_COMPANION_ID(C, LOC, AP, "de1CompanionId", NONE, null, false, emptyList(), uiField = null),
    SCALE_COMPANION_ID(C, LOC, AP, "scaleCompanionId", NONE, null, false, emptyList(), uiField = null),
    COMPANION_DECLINED(C, LOC, AP, "companionDeclined", NONE, null, false, emptyList()),
    PROXY_ROLE(C, LOC, AP, "proxyRole", NONE, null, false, listOf("$VM.setHubMode(Boolean, Boolean)", "ProxyController.setHubMode(Boolean)")),
    PROXY_HOST(C, LOC, AP, "proxyPrimaryHost", NONE, null, false, listOf("$VM.setProxyPrimaryHost(String)")),
    PROXY_PORT(C, LOC, AP, "proxyPrimaryPort", NONE, null, false, listOf("$VM.setProxyPrimaryPort(Int)")),
    REPLAY_PRIMARY(C, LOC, AP, "replayPrimary", NONE, null, false, listOf("$VM.setReplayPrimary(Boolean)")),
    FILTER_CAPACITY(C, LOC, SettingStore.MAINTENANCE, "filterCapacityLitres", NONE, null, false, listOf("$VM.setFilterCapacity(Double)"), uiField = "maintenance"),
    DESCALE_INTERVAL(C, LOC, SettingStore.MAINTENANCE, "descaleIntervalLitres", NONE, null, false, listOf("$VM.setDescaleInterval(Double)"), uiField = "maintenance"),
    CLEAN_INTERVAL(C, LOC, SettingStore.MAINTENANCE, "cleanIntervalHours", NONE, null, false, listOf("$VM.setCleanInterval(Double)"), uiField = "maintenance"),
    FILTER_REMINDER(C, LOC, SettingStore.MAINTENANCE, "filterEnabled", NONE, null, false, listOf("$VM.setFilterReminderEnabled(Boolean)"), uiField = "maintenance"),
    DESCALE_REMINDER(C, LOC, SettingStore.MAINTENANCE, "descaleEnabled", NONE, null, false, listOf("$VM.setDescaleReminderEnabled(Boolean)"), uiField = "maintenance"),
    CLEAN_REMINDER(C, LOC, SettingStore.MAINTENANCE, "cleanEnabled", NONE, null, false, listOf("$VM.setCleanReminderEnabled(Boolean)"), uiField = "maintenance"),
    SCREEN_INTERVAL_SHOTS(C, LOC, SettingStore.MAINTENANCE, "screenIntervalShots", NONE, null, false, listOf("$VM.setScreenInterval(Int, Int)"), uiField = "maintenance"),
    SCREEN_INTERVAL_DAYS(C, LOC, SettingStore.MAINTENANCE, "screenIntervalDays", NONE, null, false, emptyList(), uiField = "maintenance"),
    SCREEN_REMINDER(C, LOC, SettingStore.MAINTENANCE, "screenEnabled", NONE, null, false, listOf("$VM.setScreenReminderEnabled(Boolean)"), uiField = "maintenance"),
    /** Each grinder's burr life and reminder switch, in its burr counter. */
    BURR_INTERVALS(
        C, LOC, SettingStore.MAINTENANCE, "burrs", NONE, null, false,
        listOf("$VM.setBurrInterval(String, Double)", "$VM.setBurrReminderEnabled(String, Boolean)"), uiField = "maintenance",
    ),
    VISUALIZER_AUTO_UPLOAD(
        C, LOC, SettingStore.VISUALIZER, "autoUpload", NONE, null, false,
        listOf(
            "$VM.setVisualizerAutoUpload(Boolean)", "VisualizerSync.setAutoUpload(Boolean)", "VisualizerSync.setAutoUploadNow(Boolean)",
            "SharingController.setAutoUpload(UploadTargetId, Boolean)",
        ),
        uiField = "visualizer",
    ),
    VISUALIZER_PRIVACY(C, LOC, SettingStore.VISUALIZER, "privacy", NONE, null, false, listOf("VisualizerSync.setPrivacy(String)"), uiField = "visualizer"),
    VISUALIZER_INCLUDE_PROFILE(C, LOC, SettingStore.VISUALIZER, "includeProfile", NONE, null, false, listOf("VisualizerSync.setIncludeProfile(Boolean)"), uiField = "visualizer"),
    VISUALIZER_INCLUDE_NOTES(C, LOC, SettingStore.VISUALIZER, "includeNotes", NONE, null, false, listOf("VisualizerSync.setIncludeNotes(Boolean)"), uiField = "visualizer"),
    VISUALIZER_SHOTS_DIRECTION(C, LOC, SettingStore.VISUALIZER, "shotsDirection", NONE, null, false, listOf("VisualizerSync.setShotsDirection(String)"), uiField = "visualizer"),
    VISUALIZER_BEANS_DIRECTION(C, LOC, SettingStore.VISUALIZER, "beansDirection", NONE, null, false, listOf("VisualizerSync.setBeansDirection(String)"), uiField = "visualizer"),
    VISUALIZER_ROASTERS_DIRECTION(C, LOC, SettingStore.VISUALIZER, "roastersDirection", NONE, null, false, listOf("VisualizerSync.setRoastersDirection(String)"), uiField = "visualizer"),
    DECENT_AUTO_UPLOAD(
        C, LOC, SettingStore.DECENT, "autoUpload", NONE, null, false,
        listOf(
            "$VM.setDecentAutoUpload(Boolean)", "DecentSync.setAutoUpload(Boolean)", "DecentSync.setAutoUploadNow(Boolean)",
            "SharingController.setAutoUpload(UploadTargetId, Boolean)",
        ),
        uiField = "decent",
    ),
    ;

    /** Every snapshot field this setting travels in. */
    val snapshotFields: List<String> get() = listOfNotNull(snapshotField) + snapshotExtras
}

private const val BREW_DEFAULTS_SETTER = "$VM.setBrewDefaults(Float, Float, Float, Float)"

private val A = SettingGroup.A_MACHINE
private val B = SettingGroup.B_SESSION
private val C = SettingGroup.C_PERSONAL
private val REL = OnRemote.RELAYED
private val RO = OnRemote.READ_ONLY
private val LOC = OnRemote.LOCAL
private val AP = SettingStore.APP_PREFS
private val SNAP = MirrorSource.SNAPSHOT
private val NONE = MirrorSource.NONE
private val UNKNOWN = MirrorSource.NONE_AVAILABLE

/**
 * Stored fields and public setters that are not settings, each with why.
 * Keys are `Store.field` (`AppPrefs`, `MaintenanceState`,
 * `VisualizerSyncPrefs`, `DecentState`) or `Owner.name(ParamTypes)`.
 */
val NOT_SETTINGS: Map<String, String> = mapOf(
    // Maintenance counters and timestamps: measured, not chosen.
    "MaintenanceState.totalLitres" to "a counter",
    "MaintenanceState.filterBaselineLitres" to "a counter baseline",
    "MaintenanceState.descaleBaselineLitres" to "a counter baseline",
    "MaintenanceState.cleanAtMs" to "a timestamp",
    "MaintenanceState.filterAtMs" to "a timestamp",
    "MaintenanceState.descaleAtMs" to "a timestamp",
    "MaintenanceState.shotCount" to "a counter",
    "MaintenanceState.screenBaselineShots" to "a counter baseline",
    "MaintenanceState.screenAtMs" to "a timestamp",
    // Decent account credentials and logs.
    "DecentState.email" to "account credential",
    "DecentState.token" to "account credential",
    "DecentState.serials" to "account data",
    "DecentState.needsReauth" to "account status",
    "DecentState.lastUpload" to "upload log",
    "DecentState.rejectedShotIds" to "upload log",
    "DecentState.log" to "upload log",
    // The active profile's cleared state (PLAN follow-up 5): part of the
    // ACTIVE_PROFILE selection (its "none", told from a fresh install), not a setting.
    "AppPrefs.profileCleared" to "selection state (the active profile's none)",
    // Brew's recipe selection (brew-modes §2): per device, never relayed or
    // backed up; with ACTIVE_PROFILE it decides the Brew mode.
    "AppPrefs.activeRecipeId" to "selection state (Brew's recipe, per device)",
    // Setters of library data, drafts and screen state.
    "$VM.setBuiltinRecipeHidden(String, Boolean)" to "library data (recipe organisation)",
    "$VM.setDefaultBrewRecipe(BrewRecipe)" to "library pointer (lastRecipeByMethod)",
    "$VM.setDoseFollowPaused(Boolean)" to "the core's dose follow for today (#665), not persisted",
    "$VM.setYieldTarget(Boolean)" to "the core's yield dot, on again with another profile (#601), not persisted",
    "$VM.setMethodEditStyle(BrewMethodStyle)" to "screen-local draft",
    "$VM.togglePinProfile(String)" to "library data",
    "$VM.setBeanImageFromUri(String, Uri)" to "library data",
    "$VM.toggleBeanFavourite(String)" to "library data",
    "$VM.toggleRecipeFavorite(String)" to "library data",
    "$VM.setSteamStep(CupSteam, RelaySteamStepSet?)" to "this cup's Steam step (#1207), in the core's run",
    "$VM.setBrewDose(BrewDose, Double?, Boolean?)" to "this cup's hand brew dose (#1215), in the core's cup",
    "$VM.setRecipeShot(CupShot, RelayShotStepSet)" to "this cup's dose and yield of a recipe's shot (#1494), in the core's cup",
    "$VM.setRecipeShotMode(CupShot, YieldMode)" to "that yield as g or 1:x (#1494), in the core's cup",
    "$VM.setShotPrivacy(String, String?)" to "library data (a shot)",
    "$VM.setShotGrind(String, Double?, GrindScale)" to "library data (a shot)",
    "$VM.setShotBean(String, String?)" to "library data (a shot)",
    "$VM.setShotGrinder(String, String?)" to "library data (a shot)",
    "$VM.setShotGrindRpm(String, Int?)" to "library data (a shot)",
    "$VM.setShotNextPlan(String, String)" to "library data (a shot)",
    "$VM.setShotTags(String, List)" to "library data (a shot)",
    // #665: today's dose-follow pause, held in the core for the day, never a stored setting.
    "$VM.setDoseFollowPaused(Boolean)" to "session state (today's dose follow, in the core)",
    "$VM.setShotPinned(String, Boolean)" to "library data (a shot)",
    "$VM.setShotPerson(String, String, String?)" to "library data (a shot)",
    "$VM.setAppForeground(Boolean)" to "app lifecycle",
    // This device's notification switches (#919): Android's own
    // notification settings mirror, kept in SharedPreferences, never synced,
    // mirrored or backed up.
    "$VM.setNotificationsOn(Boolean)" to "device notification switch",
    "$VM.setBackgroundWakeUpdates(Boolean)" to "device notification switch",
    "$VM.setWaterTrialDelay(Int?)" to "a nightly's trial, in memory only (#864)",
    "$VM.setShotDoneNotices(Boolean)" to "device notification switch",
    "$VM.setDescaleDueNotices(Boolean)" to "device notification switch",
    "LibraryController.togglePinProfile(String)" to "library data",
    "LibraryController.setBeanImageFromUri(String, Uri)" to "library data",
    "LibraryController.toggleBeanFavourite(String)" to "library data",
    "LibraryController.setShotPrivacy(String, String?)" to "library data (a shot)",
    "LibraryController.setShotGrind(String, String?)" to "library data (a shot)",
    "LibraryController.setShotBean(String, String?)" to "library data (a shot)",
    "LibraryController.setShotGrinder(String, String?)" to "library data (a shot)",
    "LibraryController.setShotGrindRpm(String, Int?)" to "library data (a shot)",
    "LibraryController.setShotNextPlan(String, String)" to "library data (a shot)",
    "LibraryController.setShotTags(String, List)" to "library data (a shot)",
    "LibraryController.setShotPinned(String, Boolean)" to "library data (a shot)",
    "LibraryController.setShotPerson(String, String, String?)" to "library data (a shot)",
    "FirmwareUpdateController.setAcknowledged(Boolean)" to "screen-local flash dialog state",
    "CatalogueSearchController.setQuery(String)" to "screen-local search text",
    "BackgroundConnectionController.setEnabled(Boolean)" to "service gate input",
    "BackgroundConnectionController.setDe1Active(Boolean)" to "service gate input",
    "BackgroundConnectionController.setBrewSessionActive(Boolean)" to "service gate input",
    "BackgroundConnectionController.setFirmwareFlashActive(Boolean)" to "service gate input",
    "ConnectionController.setFirmwareFlashActive(Boolean)" to "scale pause input (a firmware flash runs)",
    "BackgroundConnectionController.setForeground(Boolean)" to "service gate input",
    "BackgroundConnectionController.setBackgroundStartAllowed(Boolean)" to "service gate input",
    "BackgroundConnectionController.setKeepAliveLockUntil(Long?)" to "runtime wake-lock deadline (not persisted)",
    "BackgroundConnectionController.setBrewSessionLockUntil(Long?)" to "runtime wake-lock deadline (not persisted)",
)

/** Snapshot fields that are not settings: identity and bookkeeping. */
val SNAPSHOT_META: Set<String> = setOf(
    "activeProfileJson", "activeBeanSummary", "activeBagEmpty", "primaryName", "authority", "rev",
    // The hub's active bag's name and its saved grind for the hub's grinder
    // (#488 S8): what a remote's unsaved-grind marker and Save compare with.
    // Library data on the hub, never adopted.
    "activeBagName", "activeBagRoaster", "activeBagGrind",
    // The hub's resolved hot-water target: a readout of A5 and A22–A25, not a setting.
    "hotWaterTarget",
    // The hub's time to ready (#671): a readout of its warm-up, never adopted.
    "timeToReady",
    // The first-step guard of the hub's DE1 (X102): a remote's core numbers
    // the mirrored steps by it, never adopted.
    "firstStepGuard",
    // The hub's connected grinder (grinder-ble §6.2): a readout, never adopted.
    "grinder",
    // The hub's dose follow (#667) and scale role identities are device
    // readouts, never adopted as settings.
    "doseFollow", "doseScale", "brewScale",
    // The hub's milk probe (#853): a readout, never adopted.
    "milkProbe",
    // The containers on the hub's scales (#677): a readout, never stored.
    "vessels",
    // The hub's steam from milk weight (#848): a readout, never adopted.
    "steamMilk",
    // The hub's learned weight estimate (#747): a readout of its model,
    // not a setting, never adopted.
    "retention",
    // The hub's recipes, run, last run and pick lock (#859): readouts of the
    // hub, never adopted. A pick is a command, not a setting.
    "recipeMenu", "recipeRun", "lastRun", "pickLock", "recipeSave", "waterPour",
    // Whether the hub's DE1 starts from the app (#860): a readout of it.
    "startPolicy",
    // The hub takes a remote's taps on its run (#860).
    "recipeTaps",
    // The hub takes a remote's edit of its Steam step (#1207).
    "steamStepTaps",
    // The hub's containers, for a remote's picker (#677): never stored here.
    "containers",
)

/** The setting a #203 [MachineCommand.Config] edits. Exhaustive, so a new
 *  Config subtype has to answer it. */
fun MachineCommand.Config.setting(): Setting = when (this) {
    is MachineCommand.SetActiveProfile -> Setting.ACTIVE_PROFILE
    is MachineCommand.SetActiveBean -> Setting.ACTIVE_BEAN
    is MachineCommand.SetActiveGrinder -> Setting.ACTIVE_GRINDER
    is MachineCommand.SetStopOnWeight -> Setting.STOP_ON_WEIGHT
    is MachineCommand.SetAutoTare -> Setting.AUTO_TARE
    is MachineCommand.SetQc -> field.setting()
    is MachineCommand.SetGrind -> Setting.QC_GRIND
    is MachineCommand.AdjustCup, is MachineCommand.ResetCup -> Setting.BREW_PARAMS
}

/** The setting a Quick-Controls field edits. */
fun QcField.setting(): Setting = when (this) {
    QcField.STEAM_TIME -> Setting.QC_STEAM_TIME
    QcField.STEAM_FLOW -> Setting.QC_STEAM_FLOW
    QcField.STEAM_TEMP -> Setting.QC_STEAM_TEMP
    QcField.HOT_WATER_TEMP -> Setting.QC_HOT_WATER_TEMP
    QcField.HOT_WATER_VOLUME -> Setting.QC_HOT_WATER_VOLUME
    QcField.FLUSH_TIME -> Setting.QC_FLUSH_TIME
    QcField.FLUSH_TEMP -> Setting.QC_FLUSH_TEMP
}
