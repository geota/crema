package coffee.crema.ui

import coffee.crema.core.SettingCopy
import coffee.crema.core.settingCopyJson

/**
 * Setting rows whose words state a limit of the core's rules come from the
 * core (`de1_domain::setting_copy`, #782), so web and Android say the same.
 * Decoded once on first use. Fails with a plain reason if the core's native
 * library can't load.
 */
internal object CoreCopy {
    private val json = kotlinx.serialization.json.Json { ignoreUnknownKeys = true }

    private fun load(setting: String): SettingCopy = try {
        json.decodeFromString(SettingCopy.serializer(), settingCopyJson("""{"setting":"$setting"}"""))
    } catch (e: Throwable) {
        throw IllegalStateException("The Crema core (libde1_ffi) didn't load, so the $setting setting's words are unavailable", e)
    }

    /** "Stop on estimated weight without a scale" (#588), with its limits. */
    val flowEstimateStop: SettingCopy by lazy { load("flowEstimateStop") }

    /** "Wake machine with screensaver" (#1077, #1088): a tap wakes only the idle timer's sleep. */
    val wakeMachineWithSaver: SettingCopy by lazy { load("wakeMachineWithSaver") }

    /** Brew's note for milk weighed on a DE1 with no calibration (#848). */
    val steamNotCalibrated: SettingCopy by lazy { load("steamNotCalibrated") }

    /** The calibration sheet's milk row with no jug on the scale (#848). */
    val steamCalibrationMilk: SettingCopy by lazy { load("steamCalibrationMilk") }

    /** "Add a flow" with one flow calibrated (#848): `{flow}` stands for it. */
    val steamOneFlow: SettingCopy by lazy { load("steamOneFlow") }

    /** "Turn the scale off when the DE1 sleeps", for either scale. */
    val scaleOffOnSleep: SettingCopy by lazy { load("scaleOffOnSleep") }
}
