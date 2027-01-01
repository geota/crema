package coffee.crema.ui

import coffee.crema.ble.ScaleBleManager
import coffee.crema.ble.companion.CompanionDevice
import coffee.crema.core.BrewRecipe
import coffee.crema.core.ButtonAction
import coffee.crema.core.ButtonContext
import coffee.crema.core.ButtonMapEntry
import coffee.crema.core.ScaleTimerMode
import coffee.crema.core.CalTarget
import coffee.crema.core.ConfirmLevel
import coffee.crema.core.CustomBrewMethod
import coffee.crema.core.EventShotSettingsReadInner
import coffee.crema.core.FollowStatus
import coffee.crema.core.GrinderApplyStatus
import coffee.crema.core.GrinderApplyView
import coffee.crema.core.GrinderFollowView
import coffee.crema.core.GrinderSyncSettings
import coffee.crema.core.HotWaterMode
import coffee.crema.core.MachineSchedule
import coffee.crema.core.MmrRegister
import coffee.crema.history.HistoryHealth
import coffee.crema.history.LostChoices
import coffee.crema.history.StorageLevel
import coffee.crema.persist.RefusedStore
import coffee.crema.settings.Setting
import coffee.crema.ui.brewlog.SaveMethodPrompt
import java.io.File
import kotlin.reflect.KClass
import kotlin.reflect.full.memberProperties
import kotlin.reflect.full.primaryConstructor
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotEquals
import kotlin.test.assertTrue

/**
 * #880: MainUiState's fields move into groups, one PR per group. A moved
 * field reads as before through its same-named getter, so every screen sees
 * the same value; and the constructor stays clear of the JVM's argument
 * limit that #879 hit.
 */
class MainUiStateGroupsTest {

    @Test
    fun `the cup scale's getters read its group`() {
        val g = CupScaleUi(
            state = ScaleBleManager.State.READY,
            buttonPill = null,
            buttonPress = ScaleButtonPress(1, 7),
            reconnecting = true,
            companion = true,
            capabilities = null,
            batteryPercent = 64,
            name = "BOOKOO_SC 502158",
            model = "Bookoo",
            firmware = "1.4.1",
            serial = "502158",
        )
        val ui = MainUiState(scales = ScalesUi(cupScale = g))
        assertEquals(g.state, ui.scaleState)
        assertEquals(g.buttonPill, ui.scaleButtonPill)
        assertEquals(g.buttonPress, ui.scaleButtonPress)
        assertEquals(g.reconnecting, ui.scaleReconnecting)
        assertEquals(g.companion, ui.scaleCompanion)
        assertEquals(g.capabilities, ui.scaleCapabilities)
        assertEquals(g.batteryPercent, ui.scaleBatteryPercent)
        assertEquals(g.name, ui.scaleName)
        assertEquals(g.model, ui.scaleModel)
        assertEquals(g.firmware, ui.scaleFirmware)
        assertEquals(g.serial, ui.scaleSerial)
        // The defaults are the old fields' defaults.
        val d = MainUiState()
        assertEquals(ScaleBleManager.State.IDLE, d.scaleState)
        assertEquals(false, d.scaleReconnecting)
        assertEquals(null, d.scaleName)
    }

    /** A group read through [MainUiState]'s getters, one of the same name for
     *  each of its fields: the old fields' [defaults], then [values]. */
    private fun <G : Any> checkGroup(group: KClass<G>, defaults: Map<String, Any?>, values: Map<String, Any?>, put: (MainUiState, G) -> MainUiState) {
        val make = group.primaryConstructor!!
        val getters = MainUiState::class.memberProperties.associateBy { it.name }
        fun read(ui: MainUiState) = make.parameters.associate { it.name!! to getters.getValue(it.name!!).get(ui) }
        fun of(v: Map<String, Any?>) = make.callBy(make.parameters.associateWith { v.getValue(it.name!!) })
        assertEquals(defaults, read(MainUiState()))

        val ui = put(MainUiState(activeProfileId = "profile:example"), of(values))
        assertEquals(values, read(ui))
        assertEquals(ui, put(ui, of(values)))
        // Each field on its own: only it changes, and the state is a new one.
        for ((field, default) in defaults) {
            val next = put(ui, of(values + (field to default)))
            assertEquals(values + (field to default), read(next), field)
            assertNotEquals(ui, next, field)
            assertEquals("profile:example", next.activeProfileId)
        }
    }

    @Test
    fun `the scales getters keep the old flat values and defaults`() {
        // The old fields' defaults.
        val defaults = mapOf(
            "rememberedScaleAddress" to null, "rememberedScaleName" to null,
            "scaleButtons" to emptyList<ButtonMapEntry>(), "scaleTimerModes" to emptyList<ScaleTimerMode>(), "showButtonFeedback" to null,
            "scaleOffOnSleep" to false, "doseScaleOffOnSleep" to false,
            "scaleButtonsNudged" to emptyList<String>(), "scaleEchoed" to emptySet<Setting>(),
            "scaleVolume" to DEFAULT_SCALE_VOLUME, "scaleStandbyMinutes" to DEFAULT_SCALE_STANDBY_MINUTES,
            "cupScale" to CupScaleUi(), "doseScale" to DoseScaleUi(),
            "scaleFlowSmoothing" to false, "scaleAutoStop" to null,
            "scaleAutoStopFor" to emptyMap<Int, Int>(), "scaleAntiMistouch" to false, "scaleActiveMode" to null,
            "scalePowerOn" to null, "scaleOfferedModes" to null,
        )
        val values = mapOf(
            "rememberedScaleAddress" to "AA:BB:CC:DD:EE:01", "rememberedScaleName" to "Example scale",
            "scaleButtons" to listOf(ButtonMapEntry(model = "Example", button = 1u, long = false, context = ButtonContext.Any, action = ButtonAction.Tare)),
            "scaleTimerModes" to listOf(ScaleTimerMode("Example", 1u)),
            "scaleOffOnSleep" to true, "doseScaleOffOnSleep" to true,
            "showButtonFeedback" to false,
            "scaleButtonsNudged" to listOf("Example"), "scaleEchoed" to setOf(Setting.SCALE_VOLUME),
            "scaleVolume" to DEFAULT_SCALE_VOLUME + 1, "scaleStandbyMinutes" to DEFAULT_SCALE_STANDBY_MINUTES + 2,
            "cupScale" to CupScaleUi(name = "Example cup"), "doseScale" to DoseScaleUi(rememberedName = "Example dose"),
            "scaleFlowSmoothing" to true, "scaleAutoStop" to 1,
            "scaleAutoStopFor" to mapOf(2 to 1), "scaleAntiMistouch" to true, "scaleActiveMode" to 2,
            "scalePowerOn" to 1, "scaleOfferedModes" to setOf(0, 3),
        )
        checkGroup(ScalesUi::class, defaults, values) { ui, g -> ui.copy(scales = g) }
    }

    @Test
    fun `the connected grinder's getters keep the old flat values and defaults`() {
        // The old fields' defaults.
        val defaults = mapOf(
            "rememberedGrinderAddress" to null, "rememberedGrinderName" to null,
            "grinderLinkedAddress" to null, "grinderLinkedId" to null,
            "connectedGrinderAddress" to null, "connectedGrinder" to ConnectedGrinderUi(),
            "grinderInDevices" to false, "grinderApplySettings" to true,
            "grinderApply" to null, "grinderApplySeq" to 0L, "grinderApplyFor" to null, "grinderLiveSettings" to null,
            "grinderFollow" to GrinderFollowView(status = FollowStatus.Off), "grinderFollowStaleSince" to null,
        )
        val settings = GrinderSyncSettings(grindRpm = 1200u)
        val values = mapOf(
            "rememberedGrinderAddress" to "AA:BB:CC:DD:EE:01", "rememberedGrinderName" to "Example grinder",
            "grinderLinkedAddress" to "AA:BB:CC:DD:EE:02", "grinderLinkedId" to "grinder:example",
            "connectedGrinderAddress" to "AA:BB:CC:DD:EE:03", "connectedGrinder" to ConnectedGrinderUi(status = GrinderLinkStatus.LIVE),
            "grinderInDevices" to true, "grinderApplySettings" to false,
            "grinderApply" to GrinderApplyView(GrinderApplyStatus.Applied, "Example set", undo = false, canUndo = true),
            "grinderApplySeq" to 3L, "grinderApplyFor" to GrinderApplyOwner("bean:example", "grinder:example"),
            "grinderLiveSettings" to LinkedGrinderSettings("grinder:example", settings),
            "grinderFollow" to GrinderFollowView(status = FollowStatus.Following, grind = "480"), "grinderFollowStaleSince" to 7L,
        )
        checkGroup(GrinderDeviceUi::class, defaults, values) { ui, g -> ui.copy(grinderDevice = g) }
    }

    @Test
    fun `the stored data's getters keep the old flat values and defaults`() {
        // The old fields' defaults.
        val defaults = mapOf(
            "restoreReport" to null, "interruptedRestore" to null, "keptAsideNotice" to null,
            "refusedStores" to emptyList<RefusedStore>(),
            "historyLoaded" to false, "historyHealth" to HistoryHealth.LOADING, "historyLost" to null,
            "historyError" to null, "historyFlipError" to null, "historyTooNew" to false, "historyUnsaved" to emptySet<String>(),
            "storageLevel" to StorageLevel.OK, "storageNoticeDismissed" to false,
            "fileBackupAtMs" to null, "backupReminderDismissedAtMs" to null,
            "freeUpSave" to null, "restoreSave" to null, "freeUpRunning" to false,
            "backupProgress" to emptyMap<BackupKind, BackupProgress>(),
        )
        val values = mapOf(
            "restoreReport" to RestoreReportUi("Example title", "Example message", ConfirmLevel.Undo, offerBackUpFirst = true),
            "interruptedRestore" to "example-backup.jsonl", "keptAsideNotice" to "Example notice",
            "refusedStores" to listOf(RefusedStore("example store", File("example.json"))),
            "historyLoaded" to true, "historyHealth" to HistoryHealth.LOST, "historyLost" to LostChoices(1L, 2, 3L, 4),
            "historyError" to "Example error", "historyFlipError" to "Example flip error", "historyTooNew" to true, "historyUnsaved" to setOf("shot:example"),
            "storageLevel" to StorageLevel.NEARLY_FULL, "storageNoticeDismissed" to true,
            "fileBackupAtMs" to 5L, "backupReminderDismissedAtMs" to 6L,
            "freeUpSave" to "example-free-up.jsonl", "restoreSave" to "example-restore.jsonl", "freeUpRunning" to true,
            "backupProgress" to mapOf(BackupKind.FILE to BackupProgress(7, 8)),
        )
        checkGroup(StoredDataUi::class, defaults, values) { ui, g -> ui.copy(storedData = g) }
    }

    @Test
    fun `this device's settings getters keep the old flat values and defaults`() {
        // The old fields' defaults.
        val defaults = mapOf(
            "themeMode" to DefaultPrefs.themeMode, "weightUnit" to DefaultPrefs.weightUnit, "tempUnit" to DefaultPrefs.tempUnit,
            "pressureUnit" to DefaultPrefs.pressureUnit, "volumeUnit" to DefaultPrefs.volumeUnit,
            "waterLevelUnit" to DefaultPrefs.waterLevelUnit, "chartChannels" to DefaultPrefs.chartChannels,
            "smoothPressure" to null, "graphBehind" to null, "keepScreenOnBrew" to DefaultPrefs.keepScreenOnBrew,
            "brewCueSound" to null, "brewCueHaptics" to null, "grindAutoSave" to null,
            "baristaName" to DefaultPrefs.baristaName, "showDebugPanel" to DefaultPrefs.showDebugPanel,
            "sleepOnQuit" to true, "keepConnectedScreenOff" to false,
            "autoDriveBackup" to true, "driveBackupWeekly" to false, "driveBackupWifiOnly" to true,
            "bleSessionsKeep" to coffee.crema.ble.BleSessionRecorder.NEW_INSTALL_SESSIONS_KEEP,
            "autoUpdateCheck" to false, "lastUpdateCheckAtMs" to null, "lastSeenLatestVersion" to null,
        )
        val values = mapOf(
            "themeMode" to "light", "weightUnit" to "oz", "tempUnit" to "F", "pressureUnit" to "psi", "volumeUnit" to "floz",
            "waterLevelUnit" to "percent", "chartChannels" to setOf("resistance"),
            "smoothPressure" to false, "graphBehind" to coffee.crema.core.GraphBehind.Last, "keepScreenOnBrew" to !DefaultPrefs.keepScreenOnBrew,
            "brewCueSound" to true, "brewCueHaptics" to false, "grindAutoSave" to true,
            "baristaName" to "Example barista", "showDebugPanel" to !DefaultPrefs.showDebugPanel,
            "sleepOnQuit" to false, "keepConnectedScreenOff" to true,
            "autoDriveBackup" to false, "driveBackupWeekly" to true, "driveBackupWifiOnly" to false, "bleSessionsKeep" to 7,
            "autoUpdateCheck" to true, "lastUpdateCheckAtMs" to 5L, "lastSeenLatestVersion" to "example",
        )
        checkGroup(DeviceSettingsUi::class, defaults, values) { ui, g -> ui.copy(deviceSettings = g) }
    }

    @Test
    fun `the machine and shot settings' getters keep the old flat values and defaults`() {
        // The old fields' defaults.
        val defaults = mapOf(
            "autoTare" to DefaultPrefs.autoTare, "stopOnWeight" to DefaultPrefs.stopOnWeight, "volumeStopWithScale" to DefaultPrefs.volumeStopWithScale,
            "flowEstimateStop" to DefaultPrefs.flowEstimateStop, "waterAfterShot" to DefaultPrefs.waterAfterShot, "steamFromMilk" to DefaultPrefs.steamFromMilk, "steamLearnFromStops" to DefaultPrefs.steamLearnFromStops,
            "requireScale" to DefaultPrefs.requireScale, "steamEco" to DefaultPrefs.steamEco, "steamTwoTap" to DefaultPrefs.steamTwoTap,
            "preFlush" to DefaultPrefs.preFlush, "steamPurge" to DefaultPrefs.steamPurge, "fanThresholdC" to DefaultPrefs.fanThresholdC,
            "defaultDoseG" to DefaultPrefs.defaultDoseG, "defaultRatio" to DefaultPrefs.defaultRatio, "defaultBrewTempC" to DefaultPrefs.defaultBrewTempC,
            "defaultPreinfuseS" to DefaultPrefs.defaultPreinfuseS, "qcSteamTimeS" to DefaultPrefs.qcSteamTimeS, "qcSteamFlowMlS" to DefaultPrefs.qcSteamFlowMlS,
            "qcSteamTempC" to DefaultPrefs.qcSteamTempC, "qcHotWaterTempC" to DefaultPrefs.qcHotWaterTempC, "qcHotWaterVolumeMl" to DefaultPrefs.qcHotWaterVolumeMl,
            "qcFlushTimeS" to DefaultPrefs.qcFlushTimeS, "qcFlushTempC" to DefaultPrefs.qcFlushTempC, "maxShotDurationS" to DefaultPrefs.maxShotDurationS,
            "usbChargingMode" to DefaultPrefs.usbChargingMode,
            "idleSleepMin" to DEFAULT_IDLE_SLEEP_MIN, "machineSchedule" to null, "waterRefillPointMm" to null, "waterWarnMl" to null,
            "qcHotWaterMode" to HotWaterUi.defaults.mode, "qcHotWaterTimeS" to HotWaterUi.defaults.timeS,
            "qcHotWaterTimeNoLimit" to HotWaterUi.defaults.timeNoLimit, "qcHotWaterRatio" to HotWaterUi.defaults.ratio,
        )
        val values = mapOf(
            "autoTare" to !DefaultPrefs.autoTare, "stopOnWeight" to !DefaultPrefs.stopOnWeight, "volumeStopWithScale" to !DefaultPrefs.volumeStopWithScale,
            "flowEstimateStop" to !DefaultPrefs.flowEstimateStop, "waterAfterShot" to !DefaultPrefs.waterAfterShot, "steamFromMilk" to !DefaultPrefs.steamFromMilk, "steamLearnFromStops" to !DefaultPrefs.steamLearnFromStops,
            "requireScale" to !DefaultPrefs.requireScale, "steamEco" to !DefaultPrefs.steamEco, "steamTwoTap" to !DefaultPrefs.steamTwoTap,
            "preFlush" to !DefaultPrefs.preFlush, "steamPurge" to !DefaultPrefs.steamPurge,
            "fanThresholdC" to DefaultPrefs.fanThresholdC + 1f, "defaultDoseG" to DefaultPrefs.defaultDoseG + 2f, "defaultRatio" to DefaultPrefs.defaultRatio + 3f,
            "defaultBrewTempC" to DefaultPrefs.defaultBrewTempC + 4f, "defaultPreinfuseS" to DefaultPrefs.defaultPreinfuseS + 5f, "qcSteamTimeS" to DefaultPrefs.qcSteamTimeS + 6f,
            "qcSteamFlowMlS" to DefaultPrefs.qcSteamFlowMlS + 7f, "qcSteamTempC" to DefaultPrefs.qcSteamTempC + 8f, "qcHotWaterTempC" to DefaultPrefs.qcHotWaterTempC + 9f,
            "qcHotWaterVolumeMl" to DefaultPrefs.qcHotWaterVolumeMl + 10f, "qcFlushTimeS" to DefaultPrefs.qcFlushTimeS + 11f, "qcFlushTempC" to DefaultPrefs.qcFlushTempC + 12f,
            "maxShotDurationS" to DefaultPrefs.maxShotDurationS + 13f,
            "usbChargingMode" to "smartHigh", "idleSleepMin" to DEFAULT_IDLE_SLEEP_MIN + 5,
            "machineSchedule" to MachineSchedule(enabled = true), "waterRefillPointMm" to 11f, "waterWarnMl" to 222f,
            "qcHotWaterMode" to HotWaterMode.entries.first { it != HotWaterUi.defaults.mode }, "qcHotWaterTimeS" to HotWaterUi.defaults.timeS + 21f,
            "qcHotWaterTimeNoLimit" to !HotWaterUi.defaults.timeNoLimit, "qcHotWaterRatio" to HotWaterUi.defaults.ratio + 22f,
        )
        checkGroup(MachineSettingsUi::class, defaults, values) { ui, g -> ui.copy(machineSettings = g) }
    }

    private fun brewLibraryValues(ui: MainUiState): List<Any?> = listOf(
        ui.activeRecipeId, ui.lastBrewLogMethod, ui.brewRecipes, ui.lastRecipeByMethod,
        ui.builtinRecipes, ui.hiddenBuiltinRecipes, ui.customMethods, ui.saveMethodPrompt,
    )

    @Test
    fun `the brew library getters keep the old flat values and defaults`() {
        val recipe = BrewRecipe(
            id = "recipe:example", name = "Example brew", method = "pourover",
            doseG = 15f, waterG = 250f, createdAt = 1L, updatedAt = 2L,
        )
        val builtin = recipe.copy(id = "builtin:example", name = "Bundled example")
        val method = CustomBrewMethod(id = "custom:example", label = "Example", createdAt = 3L, updatedAt = 4L)
        val prompt = SaveMethodPrompt("shot:example", "Example", "example")
        val defaults = listOf(null, null, emptyList<BrewRecipe>(), emptyMap<String, String>(),
            emptyList<BrewRecipe>(), emptySet<String>(), emptyList<CustomBrewMethod>(), null)
        assertEquals(defaults, brewLibraryValues(MainUiState()))

        val g = BrewLibraryUi(
            activeRecipeId = recipe.id,
            lastBrewLogMethod = method.id,
            brewRecipes = listOf(recipe),
            lastRecipeByMethod = mapOf(recipe.method to recipe.id),
            builtinRecipes = listOf(builtin),
            hiddenBuiltinRecipes = setOf(builtin.id),
            customMethods = listOf(method),
            saveMethodPrompt = prompt,
        )
        val ui = MainUiState(brewLibrary = g, activeProfileId = "profile:example")
        val values = listOf<Any?>(recipe.id, method.id, listOf(recipe), mapOf(recipe.method to recipe.id),
            listOf(builtin), setOf(builtin.id), listOf(method), prompt)
        assertEquals(values, brewLibraryValues(ui))
        assertEquals(ui, ui.copy(brewLibrary = g.copy()))
        assertEquals(ui.hashCode(), ui.copy(brewLibrary = g.copy()).hashCode())

        // A field update is still just that field; both unrelated outer
        // fields and all the other library fields survive. Rebuild the old
        // flat list at each position to check both the getter and equality.
        val edits = listOf(
            g.copy(activeRecipeId = null) to null,
            g.copy(lastBrewLogMethod = null) to null,
            g.copy(brewRecipes = emptyList()) to emptyList<BrewRecipe>(),
            g.copy(lastRecipeByMethod = emptyMap()) to emptyMap<String, String>(),
            g.copy(builtinRecipes = emptyList()) to emptyList<BrewRecipe>(),
            g.copy(hiddenBuiltinRecipes = emptySet()) to emptySet<String>(),
            g.copy(customMethods = emptyList()) to emptyList<CustomBrewMethod>(),
            g.copy(saveMethodPrompt = null) to null,
        )
        for ((i, edit) in edits.withIndex()) {
            val (changed, value) = edit
            val next = ui.copy(brewLibrary = changed)
            assertEquals(values.toMutableList().apply { this[i] = value }, brewLibraryValues(next))
            assertNotEquals(ui, next)
            assertEquals("profile:example", next.activeProfileId)
            assertEquals(ui, next.copy(brewLibrary = g))
        }
        assertEquals(values, brewLibraryValues(ui.copy(activeProfileId = null)))
    }

    @Test
    fun `the DE1's device getters keep the old flat values and defaults`() {
        // The old fields' defaults.
        val defaults = mapOf(
            "de1Firmware" to null, "de1BluetoothAddress" to null, "rememberedDe1Address" to null,
            "de1Reconnecting" to false, "companionSupported" to false, "de1Companion" to false,
            "companionRequest" to null, "companionDeclined" to emptyList<String>(),
            "de1MachineInfo" to emptyMap<MmrRegister, UInt>(), "serialStolen" to false, "lineFreqHz" to null,
            "de1Calibration" to emptyMap<CalTarget, CalibrationValues>(), "de1ShotSettings" to null, "waterRefillThresholdMm" to null,
        )
        val values = mapOf(
            "de1Firmware" to "v1.0 (API 4)", "de1BluetoothAddress" to "AA:BB:CC:DD:EE:01", "rememberedDe1Address" to "AA:BB:CC:DD:EE:02",
            "de1Reconnecting" to true, "companionSupported" to true, "de1Companion" to true,
            "companionRequest" to CompanionDevice.DE1, "companionDeclined" to listOf("AA:BB:CC:DD:EE:03"),
            "de1MachineInfo" to mapOf(MmrRegister.HeaterVoltage to 230u), "serialStolen" to true, "lineFreqHz" to 50f,
            "de1Calibration" to mapOf(CalTarget.Pressure to CalibrationValues(current = 1f)),
            "de1ShotSettings" to EventShotSettingsReadInner(150f, 60f, 80f, 100f, 40f, 36f, 92f), "waterRefillThresholdMm" to 5f,
        )
        checkGroup(De1DeviceUi::class, defaults, values) { ui, g -> ui.copy(de1Device = g) }
    }

    @Test
    fun `display idle settings read their group without changing defaults`() {
        val defaults = MainUiState()
        assertEquals(30, defaults.screensaverAfterMin)
        assertEquals(coffee.crema.core.KeepScreenAwake(coffee.crema.core.KeepAwakeMode.UntilSaver, 30u), defaults.keepScreenAwake)
        assertEquals(true, defaults.wakeMachineWithSaver)
        val ui = MainUiState(displayIdle = DisplayIdleUi(137, coffee.crema.core.KeepScreenAwake(coffee.crema.core.KeepAwakeMode.Minutes, 203u), false))
        assertEquals(137, ui.screensaverAfterMin)
        assertEquals(coffee.crema.core.KeepScreenAwake(coffee.crema.core.KeepAwakeMode.Minutes, 203u), ui.keepScreenAwake)
        assertEquals(false, ui.wakeMachineWithSaver)
    }

    @Test
    fun `the constructor stays clear of the JVM's argument limit`() {
        val n = MainUiState::class.primaryConstructor!!.parameters.size
        // The generated copy and constructor take each parameter plus default
        // masks; #879 failed at 243. Group fields (#880) instead of adding.
        assertTrue(n <= 235, "MainUiState has $n constructor parameters: add a group (#880), not a field")
    }
}
