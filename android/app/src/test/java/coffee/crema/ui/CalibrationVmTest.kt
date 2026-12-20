package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import coffee.crema.core.CalTarget
import coffee.crema.core.NotificationSource
import coffee.crema.ui.components.calUnit
import coffee.crema.ui.components.displayBand
import org.junit.After
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertNull

/**
 * Temperature and pressure calibration on Android (#631) through the core's
 * guard and words, and the mains pin kept across a relaunch (#651).
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class CalibrationVmTest {
    private var store = ViewModelStore()

    @After fun tearDown() = VmHarness.end(store)

    private fun build(): MainViewModel {
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitPrefsLoaded(vm)
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.idle()
        return vm
    }

    /** What a load would see, through the same lock as a save. */
    private fun savedPrefs(): String =
        (coffee.crema.persist.SafeFile.load(java.io.File(VmHarness.app().filesDir, "prefs.json"), open = false) { it } as? coffee.crema.persist.SafeLoad.Loaded)
            ?.value.orEmpty()

    private fun settle(vm: MainViewModel) {
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
    }

    private fun state(vm: MainViewModel, state: Int, substate: Int, t: ULong) {
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onNotification(NotificationSource.DE1_STATE, byteArrayOf(state.toByte(), substate.toByte()), t))
        settle(vm)
    }

    @Test
    fun `Apply is refused in the core's words until the machine is idle, then goes out`() {
        val vm = build()
        assertEquals("Wait for the DE1 to report its state, then try again.", vm.writeCalibration(CalTarget.Pressure, 9.0f, 9.1f))
        state(vm, ESPRESSO, POURING, 1_000uL)
        assertEquals(
            "Calibrate only while the DE1 is idle or asleep (it is in Espresso).",
            vm.writeCalibration(CalTarget.Pressure, 9.0f, 9.1f),
        )
        state(vm, IDLE, 0, 2_000uL)
        assertEquals("105 is outside the allowed range 80–100. Check the units.", vm.writeCalibration(CalTarget.Temperature, 105f, 92f))
        assertNull(vm.writeCalibration(CalTarget.Temperature, 92f, 93f), "sent")
    }

    @Test
    fun `a read reply fills the row, in use and factory`() {
        val vm = build()
        fun reply(command: String, measured: Float) = VmHarness.deliverCoreOutput(
            vm,
            """{"events":[{"type":"Calibration","content":{"target":"Pressure","command":"$command","de1_reported":0.0,"measured":$measured}}],"commands":[]}""",
        )
        reply("ReadCurrent", 9.1f)
        reply("ReadFactory", 9.0f)
        settle(vm)
        assertEquals(CalibrationValues(current = 9.1f, factory = 9.0f), vm.ui.value.de1Calibration[CalTarget.Pressure])
    }

    @Test
    fun `a firmware refusal after the dialog closed says so in the core's words`() {
        val vm = build()
        VmHarness.deliverCoreOutput(
            vm,
            """{"events":[{"type":"CalibrationRefused","content":{"target":null,"reason":{"kind":"FirmwareRejected"}}}],"commands":[]}""",
        )
        settle(vm)
        kotlin.test.assertTrue("The DE1 rejected the calibration request." in vm.ui.value.userMessages)
    }

    @Test
    fun `the stepper's band in display units stays inside the core's`() {
        val vm = build()
        val f = calUnit(CalTarget.Temperature, vm.ui.value.let { it.copy(deviceSettings = it.deviceSettings.copy(tempUnit = "F")) })
        assertEquals(176.0 to 212.0, displayBand(80f, 100f, f))
        val psi = calUnit(CalTarget.Pressure, vm.ui.value.let { it.copy(deviceSettings = it.deviceSettings.copy(pressureUnit = "psi")) })
        val (lo, hi) = displayBand(2f, 10f, psi)
        assertEquals(30.0 to 145.0, lo to hi)
        // Converted back, both ends pass the core's band.
        assert(psi.toCanonical(lo.toFloat()) >= 2f && psi.toCanonical(hi.toFloat()) <= 10f)
    }

    @Test
    fun `a pinned mains frequency survives a relaunch`() {
        val vm = build()
        vm.setLineFrequency(50f)
        VmHarness.idle()
        assertEquals(50f, vm.ui.value.lineFreqOverride, "set")
        VmHarness.idleUntil("the pin saved") { Regex("\"lineFrequencyOverride\"\\s*:\\s*50").containsMatchIn(savedPrefs()) }
        store.clear()
        VmHarness.idle()
        store = ViewModelStore()
        val again = build()
        assertEquals(50f, again.ui.value.lineFreqOverride)
        assertEquals(50f, VmHarness.bridge(again).lineFrequencyHz(), "the core has the pin before any detector lock")
    }

    private companion object {
        const val IDLE = 2
        const val ESPRESSO = 4
        const val POURING = 5
    }
}
