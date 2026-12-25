package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import coffee.crema.core.NotificationSource
import coffee.crema.core.WriteTarget
import org.junit.After
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertFalse
import kotlin.test.assertTrue

/**
 * The screensaver's coupling to machine sleep, through the view model
 * (MainViewModel breakup step 5): an external sleep raises the saver, the
 * first report after connect and a sleep the app asked for don't, and the
 * machine waking on its own dismisses it.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class PresenceVmTest {
    private val store = ViewModelStore()

    @After fun tearDown() = VmHarness.end(store)

    private var clock = 1_000uL

    /** One DE1 state report (state, substate) through the VM's core lane. */
    private fun state(vm: MainViewModel, code: Int) {
        val raw = VmHarness.bridge(vm).onNotification(NotificationSource.DE1_STATE, byteArrayOf(code.toByte(), 0), clock)
        clock += 1_000uL
        VmHarness.deliverCoreOutput(vm, raw)
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
    }

    private fun build(): MainViewModel {
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitStartupLoaded(vm)
        return vm
    }

    @Test
    fun `an external sleep raises the saver and an external wake dismisses it`() {
        val vm = build()
        state(vm, SLEEP)
        assertFalse(vm.ui.value.saverVisible, "the first report after connect never raises it")
        state(vm, IDLE)
        state(vm, SLEEP)
        assertTrue(vm.ui.value.saverVisible, "an external sleep raises it")
        state(vm, IDLE)
        assertFalse(vm.ui.value.saverVisible, "the machine waking on its own dismisses it")
    }

    @Test
    fun `a sleep the app asked for does not raise the saver`() {
        val vm = build()
        state(vm, IDLE)
        vm.sleep()
        VmHarness.idle()
        state(vm, SLEEP)
        assertFalse(vm.ui.value.saverVisible)
    }

    @Test
    fun `only a sleep the idle timer sent is the idle timer's, for the saver tap`() {
        val vm = build()
        state(vm, IDLE)
        // The app's own idle sleep: the timer's Sleep, then the machine sleeping.
        VmHarness.deliverCoreOutput(vm, """{"events":[{"type":"IdleSleepRequested"}],"commands":[]}""")
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
        state(vm, SLEEP)
        assertTrue(vm.ui.value.saverVisible)
        assertTrue(vm.sleepIsIdleTimersForTest, "the idle timer's sleep")
        state(vm, IDLE)
        assertFalse(vm.sleepIsIdleTimersForTest, "waking clears it")

        // A GHC tap (an external sleep): the saver comes up, but the sleep isn't the timer's.
        state(vm, SLEEP)
        assertTrue(vm.ui.value.saverVisible)
        assertFalse(vm.sleepIsIdleTimersForTest, "a GHC sleep isn't the timer's")
        vm.dismissSaver()
        VmHarness.idle()
        assertFalse(vm.ui.value.saverVisible, "the tap still clears the screen")
    }

    @Test
    fun `a machine already asleep at connect is not the idle timer's`() {
        val vm = build()
        state(vm, SLEEP)
        assertFalse(vm.sleepIsIdleTimersForTest)
    }

    @Test
    fun `dismissing the saver clears it`() {
        val vm = build()
        state(vm, IDLE)
        state(vm, SLEEP)
        assertTrue(vm.ui.value.saverVisible)
        vm.dismissSaver()
        VmHarness.idle()
        assertFalse(vm.ui.value.saverVisible)
    }

    /** [code] begins at the DE1 while the saver the idle clock raised shows. */
    private fun dismissedBy(code: Int) {
        val vm = build()
        state(vm, IDLE)
        vm.setScreensaverAfterMin(1)
        VmHarness.idle()
        VmHarness.advance(60_000)
        assertTrue(vm.ui.value.saverVisible, "the idle clock raised it")
        val asked = mutableListOf<String>()
        vm.de1WritesForTest = { target, bytes, _ -> if (target == WriteTarget.De1RequestedState) asked += bytes.toList().toString() }
        state(vm, code)
        assertFalse(vm.ui.value.saverVisible, "it goes as the flow begins")
        state(vm, IDLE)
        assertFalse(vm.ui.value.saverVisible, "and stays away as it ends")
        assertTrue(asked.isEmpty(), "no state is asked of the DE1: $asked")
        // The idle clock counts from the flow, as it did.
        VmHarness.advance(60_000)
        assertTrue(vm.ui.value.saverVisible)
    }

    @Test fun `a shot begun at the DE1 dismisses the saver`() = dismissedBy(ESPRESSO)

    @Test fun `steam begun at the DE1 dismisses the saver`() = dismissedBy(STEAM)

    @Test fun `hot water begun at the DE1 dismisses the saver`() = dismissedBy(HOT_WATER)

    @Test fun `a flush begun at the DE1 dismisses the saver`() = dismissedBy(FLUSH)

    @Test
    fun `the active display deadline follows new activity and shortened settings`() {
        val vm = build()
        vm.setScreensaverAfterMin(1)
        vm.setKeepScreenAwake(coffee.crema.core.KeepScreenAwake(coffee.crema.core.KeepAwakeMode.Minutes, 2u))
        vm.noteDisplayActivity()
        VmHarness.idle()
        VmHarness.advance(45_000)
        vm.noteDisplayActivity()
        VmHarness.idle()
        VmHarness.advance(59_999)
        assertFalse(vm.ui.value.saverVisible)
        VmHarness.advance(1)
        assertTrue(vm.ui.value.saverVisible)

        vm.dismissSaver()
        vm.setScreensaverAfterMin(2)
        vm.setKeepScreenAwake(coffee.crema.core.KeepScreenAwake(coffee.crema.core.KeepAwakeMode.Device, 2u))
        VmHarness.idle()
        VmHarness.advance(60_000)
        assertFalse(vm.ui.value.saverVisible)
        vm.setScreensaverAfterMin(1)
        VmHarness.idle()
        assertTrue(vm.ui.value.saverVisible, "shortening the deadline counts from the same activity")
    }

    private companion object {
        const val SLEEP = 0
        const val IDLE = 2
        const val ESPRESSO = 4
        const val STEAM = 5
        const val HOT_WATER = 6
        const val FLUSH = 15
    }
}
