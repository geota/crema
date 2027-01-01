package coffee.crema.ui

import coffee.crema.core.CommonSettings
import coffee.crema.core.HotWaterMode
import coffee.crema.settings.CommonDefaults
import kotlinx.serialization.descriptors.elementNames
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import kotlin.reflect.full.primaryConstructor
import kotlin.test.Test
import kotlin.test.assertEquals

/**
 * F15: [commonSettings] (what `pushCoreInputs` hands the core) lists the
 * shared fields by hand. A fully non-default bundle goes into a [MainUiState]
 * through every same-named constructor parameter and must come back whole —
 * a field missing from the mapping (or from MainUiState) comes back as its
 * default and fails this. The bundle itself is checked to differ from the
 * defaults in every field, so a new CommonSettings field fails here until it
 * is set below.
 */
class CommonSettingsMappingTest {
    private val json = Json { encodeDefaults = true }

    private val nonDefault = CommonSettings(
        themeMode = "light", maxShotDurationS = 40f, autoTare = false, stopOnWeight = false,
        volumeStopWithScale = true, requireScale = true, steamEco = true, steamTwoTap = true, fanThresholdC = 40f,
        preFlush = true, steamPurge = true, weightUnit = "oz", tempUnit = "F", pressureUnit = "psi", volumeUnit = "floz",
        waterLevelUnit = "percent", waterWarnMl = 200f, waterRefillPointMm = 10f, usbChargingMode = "smart",
        chartChannels = listOf("flow", "resistance"), keepScreenOnBrew = true, brewCueSound = true, brewCueHaptics = false,
        showDebugPanel = true, defaultDoseG = 20f, defaultRatio = 2.5f, defaultBrewTempC = 94f, defaultPreinfuseS = 5f,
        grinderModel = "Niche", baristaName = "Ana", idleSleepMin = 60u,
        qcSteamTimeS = 30f, qcSteamFlowMlS = 1.6f, qcSteamTempC = 150f, qcHotWaterTempC = 85f, qcHotWaterVolumeMl = 200f,
        qcHotWaterMode = HotWaterMode.Time, qcHotWaterTimeS = 45f, qcHotWaterTimeNoLimit = true, qcHotWaterRatio = 2.5f,
        qcFlushTimeS = 6f, qcFlushTempC = 93f, grindAutoSave = true, grinderInDevices = true, grinderApplySettings = false, flowEstimateStop = true, waterAfterShot = true,
        steamFromMilk = false, steamLearnFromStops = true,
        scaleButtons = listOf(
            coffee.crema.core.ButtonMapEntry(
                model = "Skale II", role = coffee.crema.core.ScaleRole.Cup, button = 2u.toUByte(), long = false,
                context = coffee.crema.core.ButtonContext.Any, action = coffee.crema.core.ButtonAction.StartStopShot,
            ),
        ),
        scaleTimerModes = listOf(coffee.crema.core.ScaleTimerMode(scale = "Bookoo Ultra", mode = 2u.toUByte())),
        scaleOffOnSleep = true,
        doseScaleOffOnSleep = true,
        showButtonFeedback = false,
        smoothPressure = false,
        graphBehind = coffee.crema.core.GraphBehind.Marked,
        webhookEnabled = true,
        webhookUrl = "https://hooks.example/crema",
        webhookEvents = coffee.crema.core.WebhookEvents(
            shotCompleted = false, machineError = false, profileUploaded = true, scaleConnected = true, de1Connected = true,
        ),
        machineSchedule = coffee.crema.core.MachineSchedule(
            enabled = true,
            wakes = listOf(
                coffee.crema.core.WakeTime(
                    hour = 7u.toUByte(), minute = 0u.toUByte(), days = listOf(1u.toUByte()), enabled = true,
                    keepAwakeMin = 60u,
                ),
            ),
        ),
    )

    @Test
    fun `the bundle differs from the defaults in every field`() {
        val nd = json.encodeToJsonElement(CommonSettings.serializer(), nonDefault).jsonObject
        val d = json.encodeToJsonElement(CommonSettings.serializer(), CommonDefaults.common).jsonObject
        val same = CommonSettings.serializer().descriptor.elementNames
            .filter { nd[it] == d[it] }
        assertEquals(emptyList(), same, "set these to a non-default value above")
    }

    @Test
    fun `every shared field survives the MainUiState mapping`() {
        val values = json.encodeToJsonElement(CommonSettings.serializer(), nonDefault).jsonObject
        val ctor = MainUiState::class.primaryConstructor!!
        fun <T> args(of: kotlin.reflect.KFunction<T>) = of.parameters.filter { it.name in values }.associateWith { p ->
            val v: Any? = CommonSettings::class.members.first { it.name == p.name }.call(nonDefault)
            when {
                p.name == "chartChannels" -> (v as List<*>).toSet()
                v is UInt -> v.toInt()
                p.name == "baristaName" -> v ?: ""
                else -> v
            }
        }
        // The webhook settings ride in one MainUiState field (#661).
        val webhooks = ctor.parameters.first { it.name == "webhooks" } to
            WebhookSettingsUi(nonDefault.webhookEnabled!!, nonDefault.webhookUrl!!, nonDefault.webhookEvents!!)
        // The scale-button settings ride in the scales group (#880).
        val scales = ctor.parameters.first { it.name == "scales" } to
            ScalesUi(scaleButtons = nonDefault.scaleButtons, scaleTimerModes = nonDefault.scaleTimerModes!!, scaleOffOnSleep = true, doseScaleOffOnSleep = true, showButtonFeedback = nonDefault.showButtonFeedback)
        // The grinder's two settings ride in the connected grinder's group (#880).
        val grinderDevice = ctor.parameters.first { it.name == "grinderDevice" } to GrinderDeviceUi(
            grinderInDevices = nonDefault.grinderInDevices!!, grinderApplySettings = nonDefault.grinderApplySettings!!,
        )
        // This device's own settings ride in theirs (#880), under the same names.
        val device = DeviceSettingsUi::class.primaryConstructor!!
        val deviceSettings = ctor.parameters.first { it.name == "deviceSettings" } to device.callBy(args(device))
        // As do the machine's and the shot's (#880).
        val machine = MachineSettingsUi::class.primaryConstructor!!
        val machineSettings = ctor.parameters.first { it.name == "machineSettings" } to machine.callBy(args(machine))
        val ui = ctor.callBy(args(ctor) + webhooks + scales + grinderDevice + deviceSettings + machineSettings)
        assertEquals(nonDefault, ui.commonSettings())
    }
}
