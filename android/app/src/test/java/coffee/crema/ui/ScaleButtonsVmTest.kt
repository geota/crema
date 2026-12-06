package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import coffee.crema.core.ButtonAction
import coffee.crema.core.ButtonContext
import coffee.crema.core.NotificationSource
import org.junit.After
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * Scale buttons (#672) end to end on the real core: a Skale II press goes
 * through the core's map and comes back as the pill, the activity log and
 * press-to-find; the map edited here reaches the core; the screensaver shows
 * no pill and a press doesn't take it down; a press that puts the DE1 to
 * sleep doesn't raise the saver.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class ScaleButtonsVmTest {
    private val store = ViewModelStore()

    @After fun tearDown() = VmHarness.end(store)

    /** Core time, ms: each press is past the 400 ms debounce. Set by [build]. */
    private var clock = 0uL

    /** The VM, and [clock] ahead of the device's clock, which the VM gives the core too. */
    private fun build(): MainViewModel {
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitStartupLoaded(vm)
        clock = android.os.SystemClock.elapsedRealtime().toULong() + 10_000uL
        return vm
    }

    private fun settle(vm: MainViewModel) {
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
    }

    /** A connected Skale II, its capabilities read as the BLE manager does. */
    private fun withSkale(vm: MainViewModel) {
        VmHarness.bridge(vm).connectScale("Skale", emptyList())
        VmHarness.scaleController(vm).refreshScaleCapabilities("Skale", "Skale II")
        settle(vm)
    }

    private fun press(vm: MainViewModel, button: Int) {
        clock += 1_000uL
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onNotification(NotificationSource.SCALE_BUTTON, byteArrayOf(button.toByte()), clock))
        settle(vm)
    }

    private fun state(vm: MainViewModel, code: Int) {
        clock += 1_000uL
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onNotification(NotificationSource.DE1_STATE, byteArrayOf(code.toByte(), 0), clock))
        settle(vm)
    }

    @Test
    fun `the section's capability, a done press's pill, the log and press-to-find`() {
        val vm = build()
        withSkale(vm)
        assertNotNull(vm.ui.value.scaleCapabilities?.buttons, "a Skale II's buttons reach Crema")
        assertEquals("Skale II", vm.ui.value.scaleModel)
        press(vm, 1)
        val pill = vm.ui.value.scaleButtonPill
        assertEquals("Tared", pill?.title)
        assertEquals(ScaleButtonPillTone.Done, pill?.tone)
        assertEquals(1, vm.ui.value.scaleButtonPress?.button)
        assertTrue(VmHarness.log(vm).any { it.contains("Scale button: circle button → Tare: done") }, "the outcome is logged")
        vm.dismissScaleButtonPill(pill!!.seq)
        assertNull(vm.ui.value.scaleButtonPill)
    }

    @Test
    fun `an unmapped press offers Set up once per model, and Set up opens Devices`() {
        val vm = build()
        withSkale(vm)
        press(vm, 2)
        val first = vm.ui.value.scaleButtonPill!!
        assertEquals("Square does nothing yet", first.title)
        assertEquals(ScaleButtonPillAction.SetUp, first.action)
        assertEquals(listOf("Skale II"), vm.ui.value.scaleButtonsNudged)
        press(vm, 2)
        val again = vm.ui.value.scaleButtonPill!!
        assertTrue(again.seq > first.seq, "the newest replaces the last")
        assertNull(again.action)
        vm.onScaleButtonPillAction(first)
        assertEquals("scale", vm.ui.value.navRequest)
        assertEquals("scale", vm.ui.value.devicesTab)
    }

    @Test
    fun `the map edited here reaches the core, and the switch hides the pill only`() {
        val vm = build()
        withSkale(vm)
        // A stored Nothing: done, and nothing to say.
        vm.setScaleButtonAction("Skale II", 2, false, ButtonContext.Any, ButtonAction.Nothing)
        press(vm, 2)
        assertNull(vm.ui.value.scaleButtonPill)
        assertTrue(VmHarness.log(vm).any { it.contains("square button → Nothing: done") })
        // Reset: the default again (unmapped).
        vm.resetScaleButtons("Skale II")
        assertTrue(vm.ui.value.scaleButtons.isEmpty())
        press(vm, 2)
        assertEquals("Square does nothing yet", vm.ui.value.scaleButtonPill?.title)
        // Feedback off: the log still has it, no pill.
        vm.dismissScaleButtonPill(vm.ui.value.scaleButtonPill!!.seq)
        vm.setShowButtonFeedback(false)
        press(vm, 1)
        assertNull(vm.ui.value.scaleButtonPill)
        assertTrue(VmHarness.log(vm).any { it.contains("circle button → Tare: done") })
    }

    @Test
    fun `on the screensaver a press shows no pill and doesn't wake the screen`() {
        val vm = build()
        withSkale(vm)
        state(vm, IDLE)
        state(vm, SLEEP)
        assertTrue(vm.ui.value.saverVisible)
        press(vm, 1)
        assertNull(vm.ui.value.scaleButtonPill)
        assertTrue(vm.ui.value.saverVisible, "a tare doesn't take the saver down")
        assertTrue(VmHarness.log(vm).any { it.contains("refused (Asleep)") })
    }

    @Test
    fun `asleep, a refused press offers Wake`() {
        val vm = build()
        withSkale(vm)
        state(vm, IDLE)
        state(vm, SLEEP)
        vm.dismissSaver()
        settle(vm)
        press(vm, 1)
        val pill = vm.ui.value.scaleButtonPill
        assertEquals("The DE1 is asleep", pill?.title)
        assertEquals(ScaleButtonPillAction.Wake, pill?.action)
    }

    @Test
    fun `a press that puts the DE1 to sleep doesn't raise the saver`() {
        val vm = build()
        withSkale(vm)
        vm.setScaleButtonAction("Skale II", 2, false, ButtonContext.Any, ButtonAction.WakeSleep)
        state(vm, IDLE)
        press(vm, 2)
        assertEquals(ScaleButtonPillTone.Done, vm.ui.value.scaleButtonPill?.tone)
        state(vm, SLEEP)
        assertFalse(vm.ui.value.saverVisible, "a sleep the user asked for, like the power button")
    }

    private companion object {
        const val SLEEP = 0
        const val IDLE = 2
    }
}
