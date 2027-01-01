package coffee.crema.ui

import coffee.crema.settings.AppPrefs
import coffee.crema.settings.SettingsStore
import coffee.crema.settings.defaultKeepScreenAwake
import coffee.crema.settings.defaultScreensaverAfterMin
import coffee.crema.settings.hotWaterDose
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

/**
 * App preferences (MainViewModel breakup step 6): reading and hydrating them
 * at startup, the full snapshot every save writes, the numbered saves, a
 * backup's portable values, and the personal setters that only change a
 * preference (display units, theme, cues, the screensaver, the manual hub
 * address, …). Setters that also reach the core or the machine stay with
 * their owners and call [persistPrefs].
 */
internal class SettingsController(
    private val store: SettingsStore,
    private val scope: CoroutineScope,
    private val uiState: () -> MainUiState,
    private val updateUi: ((MainUiState) -> MainUiState) -> Unit,
    /** True on tablet-class displays (≥600dp smallest width) — the form-factor
     *  default for [MainUiState.keepConnectedScreenOff] (tablet on / phone off),
     *  the screensaver and "Keep screen awake" (X41). */
    val isTablet: Boolean,
    /** The remembered addresses live on the connection controller. */
    private val connectionState: () -> ConnectionController.State,
    /** The dose scale's link and remembered device (#665). */
    private val doseScaleState: () -> ScaleRoleLink.State = { ScaleRoleLink.State() },
    private val companionIdFor: (String?) -> Int?,
    /** Push the hub's config snapshot to its remotes (a no-op elsewhere). */
    private val pushConfig: () -> Unit,
) {
    /** True once [hydratePrefs] has filled the UI from disk and [markLoaded]
     *  ran — writes before that would snapshot half-initialised state and
     *  clobber the saved prefs (e.g. erase the restored activeProfileId
     *  during boot). */
    @Volatile
    var loaded = false
        private set

    /** Completes with [loaded] (or when the startup load ends without it):
     *  the hub's relay waits for it, so it never serves before the paired
     *  devices are known. */
    val ready = CompletableDeferred<Unit>()

    /**
     * The loaded prefs while the remembered devices in them haven't reached
     * their controllers yet: those come back after [markLoaded], once the
     * core's state has. A save in between reads no devices there, so
     * [currentPrefs] keeps these (#1015). Null once [devicesRestored].
     */
    @Volatile
    private var devicesHeld: AppPrefs? = null

    /** The last [persistPrefs] snapshot's number (Main only). */
    private var prefsGeneration = 0L

    /** The persisted prefs (migrated by the store). */
    suspend fun read(): AppPrefs = store.load()

    /** Turn off schedule in the prefs as committed, loaded or not
     *  ([SettingsStore.turnOffSchedule]). */
    suspend fun turnOffScheduleCommitted(): Boolean = store.turnOffSchedule()

    /** Fill the UI state from [p] at startup. */
    fun hydratePrefs(p: AppPrefs) {
        devicesHeld = p
        // The load stored the migrated dose; read it through the core's rule.
        val hwDose = p.hotWaterDose()
        updateUi { it.copy(
            displayIdle = DisplayIdleUi(
                screensaverAfterMin = (p.screensaverAfterMin ?: defaultScreensaverAfterMin(isTablet)).coerceAtLeast(0),
                keepScreenAwake = p.keepScreenAwake ?: defaultKeepScreenAwake(isTablet),
                wakeMachineWithSaver = p.wakeMachineWithSaver,
            ),
            grinderModel = p.grinderModel,
            qcGrind = p.qcGrind,
            lineFreqOverride = p.lineFrequencyOverride.takeIf { it == 50f || it == 60f } ?: 0f,
            // Restore the last session's profile selection; refreshProfiles
            // self-heals if the id no longer resolves (e.g. deleted custom).
            // A selection the user cleared stays clear (follow-up 5); only a
            // fresh install keeps the first profile the load seeded.
            activeProfileId = if (p.profileCleared) null else p.activeProfileId ?: it.activeProfileId,
            profileCleared = p.profileCleared && p.activeProfileId == null,
            // The recipe Manual reopens on (brew-modes §2): the core's
            // brew_selection falls back to the profile while it isn't live.
            brewLibrary = it.brewLibrary.copy(
                activeRecipeId = p.activeRecipeId,
                lastBrewLogMethod = p.lastBrewLogMethod,
            ),
            multiDevice = it.multiDevice.copy(
                proxyRole = p.proxyRole,
                proxyPrimaryHost = p.proxyPrimaryHost,
                proxyPrimaryPort = p.proxyPrimaryPort,
                replayPrimary = p.replayPrimary,
            ),
            de1Device = it.de1Device.copy(companionDeclined = p.companionDeclined),
            rememberedThermometerAddress = p.thermometerAddress,
            rememberedThermometerName = p.thermometerName,
            grinderDevice = it.grinderDevice.copy(
                rememberedGrinderAddress = p.grinderAddress,
                rememberedGrinderName = p.grinderName,
                grinderLinkedAddress = p.grinderLinkedAddress,
                grinderLinkedId = p.grinderLinkedId,
                grinderInDevices = p.grinderInDevices,
                grinderApplySettings = p.grinderApplySettings,
            ),
            scales = it.scales.copy(
                scaleButtons = p.scaleButtons,
                scaleTimerModes = p.scaleTimerModes,
                scaleOffOnSleep = p.scaleOffOnSleep,
                doseScaleOffOnSleep = p.doseScaleOffOnSleep,
                showButtonFeedback = p.showButtonFeedback,
                scaleButtonsNudged = p.scaleButtonsNudged,
            ),
            webhooks = WebhookSettingsUi(p.webhookEnabled, p.webhookUrl, p.webhookEvents),
            deviceSettings = it.deviceSettings.copy(
                themeMode = p.themeMode,
                chartChannels = p.chartChannels,
                keepScreenOnBrew = p.keepScreenOnBrew,
                brewCueSound = p.brewCueSound,
                brewCueHaptics = p.brewCueHaptics,
                grindAutoSave = p.grindAutoSave,
                sleepOnQuit = p.sleepOnQuit,
                // Resolve the nullable pref against the form-factor default (#65).
                keepConnectedScreenOff = p.keepConnectedScreenOff ?: isTablet,
                autoDriveBackup = p.autoDriveBackup,
                driveBackupWeekly = p.driveBackupWeekly,
                driveBackupWifiOnly = p.driveBackupWifiOnly,
                bleSessionsKeep = p.bleSessionsKeep,
                autoUpdateCheck = p.autoUpdateCheck,
                lastUpdateCheckAtMs = p.lastUpdateCheckAtMs,
                lastSeenLatestVersion = p.lastSeenLatestVersion,
                baristaName = p.baristaName,
                showDebugPanel = p.showDebugPanel,
                weightUnit = p.weightUnit,
                tempUnit = p.tempUnit,
                pressureUnit = p.pressureUnit,
                volumeUnit = p.volumeUnit,
                waterLevelUnit = p.waterLevelUnit,
                smoothPressure = p.smoothPressure,
                graphBehind = p.graphBehind,
            ),
            machineSettings = it.machineSettings.withHotWaterDose(hwDose).copy(
                maxShotDurationS = p.maxShotDurationS,
                autoTare = p.autoTare,
                stopOnWeight = p.stopOnWeight,
                volumeStopWithScale = p.volumeStopWithScale,
                flowEstimateStop = p.flowEstimateStop,
                waterAfterShot = p.waterAfterShot,
                steamFromMilk = p.steamFromMilk,
                steamLearnFromStops = p.steamLearnFromStops,
                requireScale = p.requireScale,
                steamEco = p.steamEco,
                steamTwoTap = p.steamTwoTap,
                fanThresholdC = p.fanThresholdC,
                usbChargingMode = p.usbChargingMode,
                preFlush = p.preFlush,
                steamPurge = p.steamPurge,
                idleSleepMin = p.idleSleepMin ?: DEFAULT_IDLE_SLEEP_MIN,
                machineSchedule = p.machineSchedule,
                defaultDoseG = p.defaultDoseG,
                defaultRatio = p.defaultRatio,
                defaultBrewTempC = p.defaultBrewTempC,
                defaultPreinfuseS = p.defaultPreinfuseS,
                waterWarnMl = p.waterWarnMl,
                waterRefillPointMm = p.waterRefillPointMm,
                qcSteamTimeS = p.qcSteamTimeS,
                qcSteamFlowMlS = p.qcSteamFlowMlS,
                qcSteamTempC = p.qcSteamTempC,
                qcHotWaterTempC = p.qcHotWaterTempC,
                qcFlushTimeS = p.qcFlushTimeS,
                qcFlushTempC = p.qcFlushTempC,
            ),
        ) }
    }

    /** The remembered devices are back in their controllers: saves read them there from now on. */
    fun devicesRestored() {
        devicesHeld = null
    }

    /** The load is done: saves may go out, and [ready] completes. */
    fun markLoaded() {
        loaded = true
        ready.complete(Unit)
    }

    /** Apply a restored backup's PORTABLE values to the UI state, keeping
     *  this device's per-device bindings (BLE addresses, LAN proxy, paired
     *  devices); activeProfileId is deliberately NOT restored, so a merge
     *  never hijacks the current selection. */
    fun restoreValues(p: AppPrefs) {
        // A backup with no hot-water mode goes through the core's rule — its
        // own fields, never this device's marker.
        val hwDose = p.hotWaterDose()
        updateUi { it.copy(
            grinderDevice = it.grinderDevice.copy(
                grinderInDevices = p.grinderInDevices,
                grinderApplySettings = p.grinderApplySettings,
            ),
            scales = it.scales.copy(
                scaleButtons = p.scaleButtons,
                scaleTimerModes = p.scaleTimerModes,
                scaleOffOnSleep = p.scaleOffOnSleep,
                doseScaleOffOnSleep = p.doseScaleOffOnSleep,
                showButtonFeedback = p.showButtonFeedback,
            ),
            webhooks = WebhookSettingsUi(p.webhookEnabled, p.webhookUrl, p.webhookEvents),
            grinderModel = p.grinderModel,
            qcGrind = p.qcGrind,
            lineFreqOverride = p.lineFrequencyOverride.takeIf { it == 50f || it == 60f } ?: 0f,
            deviceSettings = it.deviceSettings.copy(
                themeMode = p.themeMode,
                chartChannels = p.chartChannels,
                keepScreenOnBrew = p.keepScreenOnBrew,
                brewCueSound = p.brewCueSound,
                brewCueHaptics = p.brewCueHaptics,
                grindAutoSave = p.grindAutoSave,
                smoothPressure = p.smoothPressure,
                graphBehind = p.graphBehind,
                baristaName = p.baristaName,
                showDebugPanel = p.showDebugPanel,
                weightUnit = p.weightUnit,
                tempUnit = p.tempUnit,
                pressureUnit = p.pressureUnit,
                volumeUnit = p.volumeUnit,
                waterLevelUnit = p.waterLevelUnit,
            ),
            machineSettings = it.machineSettings.withHotWaterDose(hwDose).copy(
                idleSleepMin = p.idleSleepMin ?: it.idleSleepMin,
                machineSchedule = p.machineSchedule,
                maxShotDurationS = p.maxShotDurationS,
                autoTare = p.autoTare,
                stopOnWeight = p.stopOnWeight,
                volumeStopWithScale = p.volumeStopWithScale,
                flowEstimateStop = p.flowEstimateStop,
                waterAfterShot = p.waterAfterShot,
                steamFromMilk = p.steamFromMilk,
                steamLearnFromStops = p.steamLearnFromStops,
                requireScale = p.requireScale,
                steamEco = p.steamEco,
                steamTwoTap = p.steamTwoTap,
                fanThresholdC = p.fanThresholdC,
                usbChargingMode = p.usbChargingMode,
                preFlush = p.preFlush,
                steamPurge = p.steamPurge,
                defaultDoseG = p.defaultDoseG,
                defaultRatio = p.defaultRatio,
                defaultBrewTempC = p.defaultBrewTempC,
                defaultPreinfuseS = p.defaultPreinfuseS,
                waterWarnMl = p.waterWarnMl,
                waterRefillPointMm = p.waterRefillPointMm,
                qcSteamTimeS = p.qcSteamTimeS,
                qcSteamFlowMlS = p.qcSteamFlowMlS,
                qcSteamTempC = p.qcSteamTempC,
                qcHotWaterTempC = p.qcHotWaterTempC,
                qcFlushTimeS = p.qcFlushTimeS,
                qcFlushTempC = p.qcFlushTempC,
            ),
        ) }
    }

    /** Erase all data: the prefs file and its copies. */
    suspend fun erase() = store.erase()

    /**
     * Erase's half of the per-device values [restoreValues] keeps (#1152):
     * the dose scale's "Fill Brew's dose" back to its default, the grinder's
     * link to its record gone (the record is erased too), and nothing
     * remembered as already asked. The remembered devices themselves are
     * their controllers' to forget.
     */
    fun eraseDeviceValues() {
        val fresh = AppPrefs()
        updateUi {
            it.copy(
                scales = it.scales.copy(
                    doseScale = it.doseScale.copy(fillBrew = fresh.doseScaleFillBrew, tareCup = fresh.doseScaleTareCup, avoidAuto = fresh.doseScaleAvoidAuto),
                    scaleButtonsNudged = fresh.scaleButtonsNudged,
                ),
                grinderDevice = it.grinderDevice.copy(
                    grinderLinkedAddress = fresh.grinderLinkedAddress,
                    grinderLinkedId = fresh.grinderLinkedId,
                ),
                de1Device = it.de1Device.copy(companionDeclined = fresh.companionDeclined),
            )
        }
        persistPrefs()
    }

    /** Build a full AppPrefs from the current UI state so each setter persists
     *  without clobbering the other fields. Until the remembered devices are
     *  restored, theirs are the loaded ones ([devicesHeld]). */
    fun currentPrefs() = AppPrefs(
        themeMode = uiState().themeMode,
        maxShotDurationS = uiState().maxShotDurationS,
        autoTare = uiState().autoTare,
        stopOnWeight = uiState().stopOnWeight,
        volumeStopWithScale = uiState().volumeStopWithScale,
        flowEstimateStop = uiState().flowEstimateStop,
        waterAfterShot = uiState().waterAfterShot,
        steamFromMilk = uiState().steamFromMilk,
        steamLearnFromStops = uiState().steamLearnFromStops,
        requireScale = uiState().requireScale,
        steamEco = uiState().steamEco,
        steamTwoTap = uiState().steamTwoTap,
        fanThresholdC = uiState().fanThresholdC,
        usbChargingMode = uiState().usbChargingMode,
        preFlush = uiState().preFlush,
        steamPurge = uiState().steamPurge,
        chartChannels = uiState().chartChannels,
        keepScreenOnBrew = uiState().keepScreenOnBrew,
        brewCueSound = uiState().brewCueSound,
        brewCueHaptics = uiState().brewCueHaptics,
        grindAutoSave = uiState().grindAutoSave,
        idleSleepMin = uiState().idleSleepMin,
        machineSchedule = uiState().machineSchedule,
        screensaverAfterMin = uiState().screensaverAfterMin,
        keepScreenAwake = uiState().keepScreenAwake,
        wakeMachineWithSaver = uiState().wakeMachineWithSaver,
        sleepOnQuit = uiState().sleepOnQuit,
        keepConnectedScreenOff = uiState().keepConnectedScreenOff,
        autoDriveBackup = uiState().autoDriveBackup,
        driveBackupWeekly = uiState().driveBackupWeekly,
        driveBackupWifiOnly = uiState().driveBackupWifiOnly,
        bleSessionsKeep = uiState().bleSessionsKeep,
        autoUpdateCheck = uiState().autoUpdateCheck,
        lastUpdateCheckAtMs = uiState().lastUpdateCheckAtMs,
        lastSeenLatestVersion = uiState().lastSeenLatestVersion,
        lastBrewLogMethod = uiState().lastBrewLogMethod,
        grinderModel = uiState().grinderModel,
        baristaName = uiState().baristaName,
        showDebugPanel = uiState().showDebugPanel,
        defaultDoseG = uiState().defaultDoseG,
        defaultRatio = uiState().defaultRatio,
        defaultBrewTempC = uiState().defaultBrewTempC,
        defaultPreinfuseS = uiState().defaultPreinfuseS,
        weightUnit = uiState().weightUnit,
        tempUnit = uiState().tempUnit,
        pressureUnit = uiState().pressureUnit,
        volumeUnit = uiState().volumeUnit,
        waterLevelUnit = uiState().waterLevelUnit,
        waterWarnMl = uiState().waterWarnMl,
        waterRefillPointMm = uiState().waterRefillPointMm,
        qcSteamTimeS = uiState().qcSteamTimeS,
        qcSteamFlowMlS = uiState().qcSteamFlowMlS,
        qcSteamTempC = uiState().qcSteamTempC,
        qcHotWaterTempC = uiState().qcHotWaterTempC,
        qcHotWaterVolumeMl = uiState().qcHotWaterVolumeMl,
        qcHotWaterMode = uiState().qcHotWaterMode,
        qcHotWaterTimeS = uiState().qcHotWaterTimeS,
        qcHotWaterTimeNoLimit = uiState().qcHotWaterTimeNoLimit,
        qcHotWaterRatio = uiState().qcHotWaterRatio,
        qcFlushTimeS = uiState().qcFlushTimeS,
        qcFlushTempC = uiState().qcFlushTempC,
        qcGrind = uiState().qcGrind,
        lineFrequencyOverride = uiState().lineFreqOverride,
        activeProfileId = uiState().activeProfileId,
        profileCleared = uiState().profileCleared && uiState().activeProfileId == null,
        activeRecipeId = uiState().activeRecipeId,
        // The remembered addresses live on the connection controller — its
        // setters call persistPrefs AFTER their state update, so this read is
        // always fresh (the MainUiState copies are display mirrors).
        de1Address = connectionState().rememberedDe1Address,
        scaleAddress = connectionState().rememberedScaleAddress,
        scaleName = connectionState().rememberedScaleName,
        doseScaleAddress = doseScaleState().rememberedAddress,
        doseScaleName = doseScaleState().rememberedName,
        doseScaleFillBrew = uiState().doseScale.fillBrew,
        doseScaleTareCup = uiState().doseScale.tareCup,
        doseScaleAvoidAuto = uiState().doseScale.avoidAuto,
        // The grinder's identity lives in the UI state (GrinderController).
        grinderAddress = uiState().rememberedGrinderAddress,
        grinderName = uiState().rememberedGrinderName,
        thermometerAddress = uiState().rememberedThermometerAddress,
        thermometerName = uiState().rememberedThermometerName,
        grinderLinkedAddress = uiState().grinderLinkedAddress,
        grinderLinkedId = uiState().grinderLinkedId,
        grinderInDevices = uiState().grinderInDevices,
        grinderApplySettings = uiState().grinderApplySettings,
        scaleButtons = uiState().scaleButtons,
        scaleTimerModes = uiState().scaleTimerModes,
        scaleOffOnSleep = uiState().scaleOffOnSleep,
        doseScaleOffOnSleep = uiState().doseScaleOffOnSleep,
        showButtonFeedback = uiState().showButtonFeedback,
        smoothPressure = uiState().smoothPressure,
        graphBehind = uiState().graphBehind,
        webhookEnabled = uiState().webhooks.enabled,
        webhookUrl = uiState().webhooks.url,
        webhookEvents = uiState().webhooks.events,
        scaleButtonsNudged = uiState().scaleButtonsNudged,
        de1CompanionId = companionIdFor(connectionState().rememberedDe1Address),
        scaleCompanionId = companionIdFor(connectionState().rememberedScaleAddress),
        companionDeclined = uiState().companionDeclined,
        proxyRole = uiState().multiDevice.proxyRole,
        proxyPrimaryHost = uiState().multiDevice.proxyPrimaryHost,
        proxyPrimaryPort = uiState().multiDevice.proxyPrimaryPort,
        replayPrimary = uiState().multiDevice.replayPrimary,
    ).withHeldDevices()

    /** These prefs with the remembered devices as loaded, until [devicesRestored]. */
    private fun AppPrefs.withHeldDevices(): AppPrefs {
        val held = devicesHeld ?: return this
        return copy(
            de1Address = held.de1Address,
            scaleAddress = held.scaleAddress,
            scaleName = held.scaleName,
            doseScaleAddress = held.doseScaleAddress,
            doseScaleName = held.doseScaleName,
            doseScaleFillBrew = held.doseScaleFillBrew,
            doseScaleTareCup = held.doseScaleTareCup,
            doseScaleAvoidAuto = held.doseScaleAvoidAuto,
            de1CompanionId = held.de1CompanionId,
            scaleCompanionId = held.scaleCompanionId,
        )
    }

    /** [persistPrefs], awaited: the T6 commit saves the adopted values before
     *  the role switch starts (I3). Numbered like every save, so an earlier
     *  fire-and-forget one can never land after it. */
    suspend fun persistPrefsNow(): Boolean {
        // Like persistPrefs: never save a half-default AppPrefs before the load.
        if (!loaded) return false
        val snapshot = currentPrefs()
        val generation = ++prefsGeneration
        return store.save(snapshot, generation)
    }

    /** [persistPrefsNow] for a restore: the save awaited, and a hub's mirrors told, as [persistPrefs] tells them. */
    suspend fun persistRestoredPrefs(): Boolean {
        val saved = persistPrefsNow()
        pushConfig()
        return saved
    }

    /** Persist the current prefs snapshot (best-effort, off the main thread).
     *  No-op until the initial load completes ([markLoaded]). */
    fun persistPrefs() {
        if (!loaded) return
        val snapshot = currentPrefs()
        // Numbered on Main as the snapshot is built: the store skips one that
        // lands after a newer one.
        val generation = ++prefsGeneration
        scope.launch { store.save(snapshot, generation) }
        // Multi-device: if we're hosting, push the updated session config to every
        // mirror so a secondary tracks our config mid-session (the attach-time
        // snapshot only covers a fresh join). No-op off-primary.
        pushConfig()
    }

    /** Show/hide a live-chart channel (Quick Controls). Persisted display pref. */
    fun toggleChartChannel(key: String, enabled: Boolean) {
        val next = uiState().chartChannels.toMutableSet().apply {
            if (enabled) add(key) else remove(key)
        }
        updateUi { it.copy(deviceSettings = it.deviceSettings.copy(chartChannels = next)) }
        persistPrefs()
    }

    /** Temperature readout unit (`"C" | "F"`). Persisted display pref. */
    fun setTempUnit(unit: String) {
        updateUi { it.copy(deviceSettings = it.deviceSettings.copy(tempUnit = unit)) }
        persistPrefs()
    }

    /** Pressure readout unit (`"bar" | "psi"`). Persisted display pref. */
    fun setPressureUnit(unit: String) {
        updateUi { it.copy(deviceSettings = it.deviceSettings.copy(pressureUnit = unit)) }
        persistPrefs()
    }

    /** Volume readout unit (`"ml" | "floz"`). Persisted display pref. */
    fun setVolumeUnit(unit: String) {
        updateUi { it.copy(deviceSettings = it.deviceSettings.copy(volumeUnit = unit)) }
        persistPrefs()
    }

    /** Water-tank readout style (`"ml" | "percent"`). Persisted display pref. */
    fun setWaterLevelUnit(unit: String) {
        updateUi { it.copy(deviceSettings = it.deviceSettings.copy(waterLevelUnit = unit)) }
        persistPrefs()
    }

    /** Keep the screen awake while a shot pulls (Settings → Display). Persisted. */
    fun setKeepScreenOnBrew(enabled: Boolean) {
        updateUi { it.copy(deviceSettings = it.deviceSettings.copy(keepScreenOnBrew = enabled)) }
        persistPrefs()
    }

    /** Guided-brew cue sound (Settings → Display, the Brew setup bell). Persisted as an explicit choice. */
    fun setBrewCueSound(enabled: Boolean) {
        updateUi { it.copy(deviceSettings = it.deviceSettings.copy(brewCueSound = enabled)) }
        persistPrefs()
    }

    /** Guided-brew cue vibration (Settings → Display). Persisted as an explicit choice. */
    fun setBrewCueHaptics(enabled: Boolean) {
        updateUi { it.copy(deviceSettings = it.deviceSettings.copy(brewCueHaptics = enabled)) }
        persistPrefs()
    }

    /** Devices → Grinder "Save each shot's grind to its bag" (#488). Personal, per device. */
    fun setGrindAutoSave(enabled: Boolean) {
        updateUi { it.copy(deviceSettings = it.deviceSettings.copy(grindAutoSave = enabled)) }
        persistPrefs()
    }

    /** Devices → Grinder "Show in Devices and the rail". Personal, per device. */
    fun setGrinderInDevices(enabled: Boolean) {
        updateUi { it.copy(grinderDevice = it.grinderDevice.copy(grinderInDevices = enabled)) }
        persistPrefs()
    }

    /** Devices → Grinder "Apply bag and recipe settings to the grinder" (GW3). The
     *  caller pushes it to the core. */
    fun setGrinderApplySettings(enabled: Boolean) {
        updateUi { it.copy(grinderDevice = it.grinderDevice.copy(grinderApplySettings = enabled)) }
        persistPrefs()
    }

    /** Devices → Scale → Scale buttons: the whole map (shared, backed up).
     *  The caller pushes it to the core. */
    fun setScaleButtons(entries: List<coffee.crema.core.ButtonMapEntry>) {
        updateUi { it.copy(scales = it.scales.copy(scaleButtons = entries)) }
        persistPrefs()
    }

    /** Devices → Scale → Scale buttons: what [button] (long press: [long])
     *  of a [model] scale does in [context]; null removes the entry. */
    fun setScaleButtonAction(
        model: String,
        button: Int,
        long: Boolean,
        context: coffee.crema.core.ButtonContext,
        action: coffee.crema.core.ButtonAction?,
        role: coffee.crema.core.ScaleRole = coffee.crema.core.ScaleRole.Cup,
    ) = setScaleButtons(uiState().scaleButtons.withAction(model, button, long, context, action, role))

    /** Scale buttons "Reset to defaults": every entry for [model] in [role] cleared. */
    fun resetScaleButtons(model: String, role: coffee.crema.core.ScaleRole = coffee.crema.core.ScaleRole.Cup) =
        setScaleButtons(uiState().scaleButtons.resetModel(model, role))

    /** Devices → Scale "Shot timer on the scale": one entry per kind of
     *  scale (shared, backed up). The caller pushes them to the core. */
    fun setScaleTimerMode(scale: String, modeId: Int) {
        val entry = coffee.crema.core.ScaleTimerMode(scale, modeId.toUByte())
        updateUi { ui -> ui.copy(scales = ui.scales.copy(scaleTimerModes = ui.scaleTimerModes.filterNot { it.scale == scale } + entry)) }
        persistPrefs()
    }

    /** "Show what a press did" (the scale-button pill). Shared, backed up. */
    fun setShowButtonFeedback(on: Boolean) {
        updateUi { it.copy(scales = it.scales.copy(showButtonFeedback = on)) }
        persistPrefs()
    }

    /** Change the webhook settings (#661) and save. */
    fun updateWebhooks(change: (WebhookSettingsUi) -> WebhookSettingsUi) {
        updateUi { it.copy(webhooks = change(it.webhooks)) }
        persistPrefs()
    }

    /** A restored backup's webhook settings, after the user's OK (#661): applied and saved. */
    fun applyHeldWebhook(held: coffee.crema.core.HeldWebhook) {
        updateUi { it.copy(webhooks = WebhookSettingsUi(held.enabled, held.url, held.events)) }
        persistPrefs()
    }

    /** "Behind the graph": the earlier shot behind the live graph. Shared, backed up. */
    fun setGraphBehind(value: coffee.crema.core.GraphBehind) {
        updateUi { it.copy(deviceSettings = it.deviceSettings.copy(graphBehind = value)) }
        persistPrefs()
    }

    /** "Smooth pressure curve" on the live chart (X8, #630). Shared, backed up. */
    fun setSmoothPressure(on: Boolean) {
        updateUi { it.copy(deviceSettings = it.deviceSettings.copy(smoothPressure = on)) }
        persistPrefs()
    }

    /** Settings → Brew defaults: the dose / ratio / temp / pre-infusion a NEW
     *  profile seeds from ([startNewProfile] → brewDefaultsJson). Persisted. */
    fun setBrewDefaults(doseG: Float, ratio: Float, brewTempC: Float, preinfuseS: Float) {
        updateUi { it.copy(machineSettings = it.machineSettings.copy(
            defaultDoseG = doseG,
            defaultRatio = ratio,
            defaultBrewTempC = brewTempC,
            defaultPreinfuseS = preinfuseS,
        )) }
        persistPrefs()
    }

    /** Default barista name (free text), stamped on each new shot and brew log. Persisted. */
    fun setBaristaName(name: String) {
        updateUi { it.copy(deviceSettings = it.deviceSettings.copy(baristaName = name)) }
        persistPrefs()
    }

    /** Sleep the machine when Crema is quit (swiped from recents) — the
     *  [QuitSleep] handler consumes this at fire time. */
    fun setSleepOnQuit(on: Boolean) {
        updateUi { it.copy(deviceSettings = it.deviceSettings.copy(sleepOnQuit = on)) }
        persistPrefs()
    }

    /** Set the screensaver idle timeout, minutes (0 = never). Persisted. */
    fun setScreensaverAfterMin(minutes: Int) {
        updateUi { it.copy(displayIdle = it.displayIdle.copy(screensaverAfterMin = minutes.coerceAtLeast(0))) }
        persistPrefs()
    }

    /** "Keep screen awake": a device-local display hold; never changes the
     *  DE1 sleep timer. Zero minutes read as one. */
    fun setKeepScreenAwake(choice: coffee.crema.core.KeepScreenAwake) {
        val clean = choice.copy(minutes = choice.minutes.coerceIn(1u, Int.MAX_VALUE.toUInt()))
        updateUi { it.copy(displayIdle = it.displayIdle.copy(keepScreenAwake = clean)) }
        persistPrefs()
    }

    /** Toggle the coupled machine wake on saver dismiss. Persisted. */
    fun setWakeMachineWithSaver(on: Boolean) {
        updateUi { it.copy(displayIdle = it.displayIdle.copy(wakeMachineWithSaver = on)) }
        persistPrefs()
    }

    /** Show/hide the inline debug panel (Settings → Advanced). Persisted. */
    fun setShowDebugPanel(on: Boolean) {
        updateUi { it.copy(deviceSettings = it.deviceSettings.copy(showDebugPanel = on)) }
        persistPrefs()
    }

    fun setProxyPrimaryHost(host: String) {
        updateUi { it.copy(multiDevice = it.multiDevice.copy(proxyPrimaryHost = host.trim())) }
        persistPrefs()
    }

    fun setProxyPrimaryPort(port: Int) {
        updateUi { it.copy(multiDevice = it.multiDevice.copy(proxyPrimaryPort = port)) }
        persistPrefs()
    }

    /** Debug: replay a captured shot as a fake DE1 when primary (emulator demos).
     *  Restart-to-apply (read at primary-start). Off = a real primary uses live BT. */
    fun setReplayPrimary(enabled: Boolean) {
        updateUi { it.copy(multiDevice = it.multiDevice.copy(replayPrimary = enabled)) }
        persistPrefs()
    }

    /** Set the theme mode (`"system"` / `"light"` / `"dark"`) and persist. */
    fun setThemeMode(mode: String) {
        updateUi { it.copy(deviceSettings = it.deviceSettings.copy(themeMode = mode)) }
        persistPrefs()
    }
}
