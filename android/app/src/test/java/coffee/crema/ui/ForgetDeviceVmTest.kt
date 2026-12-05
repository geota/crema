package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import coffee.crema.core.ForgetKind
import coffee.crema.core.NotificationSource
import coffee.crema.core.ScaleRecovery
import coffee.crema.ui.components.forgetDeviceText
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
 * Forget asks first and then disconnects (#618), as web does; the words are
 * the core's. "Require scale to start" picks its recovery from the core (#637).
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class ForgetDeviceVmTest {
    private val store = ViewModelStore()

    @After fun tearDown() = VmHarness.end(store)

    private var clock = 1_000uL

    private fun build(): MainViewModel {
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitStartupLoaded(vm)
        return vm
    }

    private fun settle(vm: MainViewModel) {
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
    }

    private fun state(vm: MainViewModel, state: Int, substate: Int) {
        VmHarness.deliverCoreOutput(
            vm,
            VmHarness.bridge(vm).onNotification(NotificationSource.DE1_STATE, byteArrayOf(state.toByte(), substate.toByte()), clock),
        )
        clock += 100uL
        settle(vm)
    }

    @Test
    fun `Forget asks first, and Cancel keeps the DE1 connected`() {
        val vm = build()
        state(vm, IDLE, 0)
        vm.forgetDe1()
        assertEquals(ForgetKind.De1, vm.ui.value.forgetConfirm)
        vm.answerForget(false)
        settle(vm)
        assertNull(vm.ui.value.forgetConfirm)
        assertNotNull(vm.ui.value.machineStateName, "still connected")
    }

    @Test
    fun `confirming Forget disconnects the DE1`() {
        val vm = build()
        state(vm, IDLE, 0)
        vm.forgetDe1()
        vm.answerForget(true)
        settle(vm)
        assertNull(vm.ui.value.forgetConfirm)
        assertNull(vm.ui.value.machineStateName, "disconnected")
        assertNull(vm.ui.value.rememberedDe1Address)
    }

    @Test
    fun `Forget while pouring asks the pouring question too`() {
        val vm = build()
        state(vm, IDLE, 0)
        state(vm, ESPRESSO, POURING)
        vm.forgetDe1()
        vm.answerForget(true)
        settle(vm)
        assertTrue(vm.ui.value.disconnectConfirm)
        assertNotNull(vm.ui.value.machineStateName, "not yet")
        vm.answerDisconnect(true)
        settle(vm)
        assertFalse(vm.ui.value.disconnectConfirm)
        assertNull(vm.ui.value.machineStateName)
    }

    @Test
    fun `the dialog's words are the core's`() {
        val text = forgetDeviceText(ForgetKind.Scale)
        assertEquals("Forget this scale?", text.title)
        assertEquals("Forget scale", text.confirmLabel)
    }

    @Test
    fun `require scale reconnects a remembered scale, else offers Connect`() {
        assertEquals(ScaleRecovery.ReconnectRemembered, scaleRequiredNotice(true).recovery)
        assertEquals(ScaleRecovery.OfferConnect, scaleRequiredNotice(false).recovery)
        assertEquals(ScaleRecovery.OfferConnect, scaleRequiredNotice(true) { error("no core") }.recovery)
    }

    private companion object {
        const val IDLE = 2
        const val ESPRESSO = 4
        const val POURING = 5
    }
}
