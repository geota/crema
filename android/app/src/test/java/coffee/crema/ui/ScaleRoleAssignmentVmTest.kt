package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import coffee.crema.core.NotificationSource
import coffee.crema.core.ScaleRole
import kotlin.test.assertFalse
import kotlin.test.assertTrue
import org.junit.After
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertNull

/** Seed remembered assignments without opening real device links. Exercise the
 * same guarded ViewModel actions for independent assignments. */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class ScaleRoleAssignmentVmTest {
    private val store = ViewModelStore()
    private val cupAddress = "AA:BB:CC:DD:EE:01"
    private val doseAddress = "AA:BB:CC:DD:EE:02"

    @After fun tearDown() = VmHarness.end(store)

    private inline fun <reified T> field(vm: MainViewModel): T =
        MainViewModel::class.java.declaredFields.single { it.type == T::class.java }.let {
            it.isAccessible = true
            it.get(vm) as T
        }

    private fun build(): MainViewModel = VmHarness.build(store).also {
        VmHarness.idle()
        VmHarness.awaitStartupLoaded(it)
    }

    @Test
    fun `disconnecting dose preserves both assigned devices`() {
        val vm = build()
        val cup = field<ConnectionController>(vm)
        val dose = field<DoseScaleConnection>(vm)
        cup.seedRememberedScale(cupAddress, "BOOKOO_SC 0001")
        dose.seedRemembered(doseAddress, "BOOKOO_SC 0002")
        vm.disconnectDoseScale()
        assertEquals(cupAddress, cup.state.value.rememberedScaleAddress)
        assertEquals(doseAddress, dose.state.value.rememberedAddress)
    }

    @Test
    fun `forgetting dose leaves brew assignment intact`() {
        val vm = build()
        val cup = field<ConnectionController>(vm)
        val dose = field<DoseScaleConnection>(vm)
        cup.seedRememberedScale(cupAddress, "BOOKOO_SC 0001")
        dose.seedRemembered(doseAddress, "BOOKOO_SC 0002")
        vm.forgetDoseScale()
        assertEquals(cupAddress, cup.state.value.rememberedScaleAddress)
        assertNull(dose.state.value.rememberedAddress)
    }

    @Test
    fun `active shot cannot forget a scale assignment`() {
        val vm = build()
        val cup = field<ConnectionController>(vm)
        val dose = field<DoseScaleConnection>(vm)
        cup.seedRememberedScale(cupAddress, "BOOKOO_SC 0001")
        dose.seedRemembered(doseAddress, "BOOKOO_SC 0002")
        val bridge = VmHarness.bridge(vm)
        bridge.onNotification(NotificationSource.DE1_STATE, byteArrayOf(2, 0), 100uL)
        bridge.onNotification(NotificationSource.DE1_STATE, byteArrayOf(4, 5), 1_000uL)
        vm.forgetDoseScale()
        assertEquals(cupAddress, cup.state.value.rememberedScaleAddress)
        assertEquals(doseAddress, dose.state.value.rememberedAddress)
    }
    private fun machineStarts(vm: MainViewModel) {
        val bridge = VmHarness.bridge(vm)
        VmHarness.deliverCoreOutput(vm, bridge.onNotification(NotificationSource.DE1_STATE, byteArrayOf(2, 0), 100uL))
        VmHarness.deliverCoreOutput(vm, bridge.onNotification(NotificationSource.DE1_STATE, byteArrayOf(4, 5), 1_000uL))
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
        assertFalse(VmHarness.ownState(vm).scaleAssignmentIdle())
    }

    @Test
    fun `machine side shot dismisses active picker`() {
        val vm = build()
        vm.scalePairing.begin(ScaleRole.Cup, listOf("BOOKOO"))
        VmHarness.idle()
        assertTrue(vm.scalePairing.state.value != null)
        machineStarts(vm)
        assertNull(vm.scalePairing.state.value)
    }

    @Test
    fun `machine side shot dismisses isolated physical identification`() {
        val vm = build()
        val probe = IdentificationProbeFixture()
        val brewBefore = vm.live.value.scaleWeightG
        val doseBefore = vm.live.value.doseScaleWeightG
        // Synthetic isolated preview readings, not real BLE.
        vm.scaleIdentification.begin(ScaleRole.Dose, cupAddress, "BOOKOO_SC") { probe }
        probe.weight.value = 12f
        VmHarness.idle()
        assertEquals(12f, vm.scaleIdentification.weight.value)
        assertEquals(brewBefore, vm.live.value.scaleWeightG)
        assertEquals(doseBefore, vm.live.value.doseScaleWeightG)
        machineStarts(vm)
        assertNull(vm.scaleIdentification.state.value)
        assertTrue(probe.releaseStarted)
        probe.released.complete(true)
        VmHarness.idle()
        assertFalse(vm.scaleIdentification.pending)
    }
    @Test
    fun `machine side shot dismisses brew scale Forget confirmation`() {
        val vm = build()
        vm.forgetScale()
        assertEquals(coffee.crema.core.ForgetKind.Scale, VmHarness.ownState(vm).forgetConfirm)
        machineStarts(vm)
        assertNull(VmHarness.ownState(vm).forgetConfirm)
    }
}
