package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import coffee.crema.ble.BleTransport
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
        assertEquals(coffee.crema.core.ForgetKind.Scale, vm.ui.value.forgetConfirm)
        assertEquals(doseAddress, dose.state.value.rememberedAddress)
        vm.answerForget(false)
        assertEquals(doseAddress, dose.state.value.rememberedAddress)
        assertNull(vm.ui.value.forgetConfirm)
        vm.forgetDoseScale()
        vm.answerForget(true)
        assertEquals(cupAddress, cup.state.value.rememberedScaleAddress)
        assertNull(dose.state.value.rememberedAddress)
    }

    @Test
    fun `forgetting brew asks first and leaves dose assignment intact`() {
        val vm = build()
        val cup = field<ConnectionController>(vm)
        val dose = field<DoseScaleConnection>(vm)
        cup.seedRememberedScale(cupAddress, "Test cup scale")
        dose.seedRemembered(doseAddress, "Test dose scale")
        vm.forgetScale()
        assertEquals(coffee.crema.core.ForgetKind.Scale, vm.ui.value.forgetConfirm)
        assertEquals(cupAddress, cup.state.value.rememberedScaleAddress)
        vm.answerForget(false)
        assertEquals(cupAddress, cup.state.value.rememberedScaleAddress)
        assertNull(vm.ui.value.forgetConfirm)
        vm.forgetScale()
        vm.answerForget(true)
        assertNull(cup.state.value.rememberedScaleAddress)
        assertEquals(doseAddress, dose.state.value.rememberedAddress)
    }

    @Test
    fun `confirming Forget keeps a replacement paired while the question was open`() {
        val vm = build()
        val cup = field<ConnectionController>(vm)
        val dose = field<DoseScaleConnection>(vm)
        cup.seedRememberedScale(cupAddress, "Test cup scale")
        dose.seedRemembered(doseAddress, "Test dose scale")
        vm.forgetDoseScale()
        val replacement = "AA:BB:CC:DD:EE:03"
        dose.seedRemembered(replacement, "Test spare scale")
        vm.answerForget(true)
        assertNull(vm.ui.value.forgetConfirm)
        assertEquals(replacement, dose.state.value.rememberedAddress)
        assertEquals(cupAddress, cup.state.value.rememberedScaleAddress)
    }

    @Test
    fun `confirming Forget leaves a pairing started while the question was open`() {
        val vm = build()
        val cup = field<ConnectionController>(vm)
        cup.seedRememberedScale(cupAddress, "Test cup scale")
        vm.forgetScale()
        vm.scalePairing.begin(ScaleRole.Cup, listOf("BOOKOO"))
        vm.answerForget(true)
        assertTrue(vm.scalePairing.state.value != null)
        assertEquals(cupAddress, cup.state.value.rememberedScaleAddress)
    }

    @Test
    fun `Forget is not asked while a pairing is open`() {
        val vm = build()
        vm.scalePairing.begin(ScaleRole.Dose, listOf("BOOKOO"))
        vm.forgetDoseScale()
        assertNull(vm.ui.value.forgetConfirm)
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
    fun `cancelling a replacement leaves both remembered assignments intact`() {
        val vm = build()
        val cup = field<ConnectionController>(vm)
        val dose = field<DoseScaleConnection>(vm)
        cup.seedRememberedScale(cupAddress, "BOOKOO_SC 0001")
        dose.seedRemembered(doseAddress, "BOOKOO_SC 0002")
        vm.scalePairing.begin(ScaleRole.Dose, listOf("BOOKOO"))
        vm.cancelScalePairing(vm.scalePairing.state.value!!.session)
        assertEquals(cupAddress, cup.state.value.rememberedScaleAddress)
        assertEquals(doseAddress, dose.state.value.rememberedAddress)
    }

    @Test
    fun `both controllers refuse attachment of the other remembered identity`() {
        val vm = build()
        val cup = field<ConnectionController>(vm)
        val dose = field<DoseScaleConnection>(vm)
        cup.seedRememberedScale(cupAddress, "BOOKOO_SC 0001")
        dose.seedRemembered(doseAddress, "BOOKOO_SC 0002")
        fun match(addr: String) = BleTransport.ScanMatch(object : BleTransport.DeviceHandle {
            override val address = addr.lowercase()
            override val name = "BOOKOO_SC"
        }, "BOOKOO_SC")
        assertFalse(cup.connectSelectedScale(match(doseAddress)))
        assertFalse(dose.connectSelected(match(cupAddress)))
        assertEquals(cupAddress, cup.state.value.rememberedScaleAddress)
        assertEquals(doseAddress, dose.state.value.rememberedAddress)
    }

    @Test
    fun `machine side shot dismisses dose scale Forget confirmation`() {
        val vm = build()
        vm.forgetDoseScale()
        assertEquals(coffee.crema.core.ForgetKind.Scale, VmHarness.ownState(vm).forgetConfirm)
        machineStarts(vm)
        assertNull(VmHarness.ownState(vm).forgetConfirm)
    }

    @Test
    fun `machine side shot dismisses brew scale Forget confirmation`() {
        val vm = build()
        vm.forgetScale()
        assertEquals(coffee.crema.core.ForgetKind.Scale, VmHarness.ownState(vm).forgetConfirm)
        machineStarts(vm)
        assertNull(VmHarness.ownState(vm).forgetConfirm)
    }

    @Test
    fun `a dead dose scale link is answered, as the cup scale's is`() {
        val vm = build()
        val lane = field<CoreLane>(vm)
        val out = coffee.crema.core.CoreOutput(
            events = listOf(
                coffee.crema.core.Event.DoseScaleLinkDead(
                    coffee.crema.core.EventDoseScaleLinkDeadInner(coffee.crema.core.ScaleLinkDeadReason.Silent),
                ),
            ),
            commands = emptyList(),
        )
        lane.deliver(coreJson.encodeToString(coffee.crema.core.CoreOutput.serializer(), out))
        VmHarness.idleUntil("the dead link is logged") { vm.live.value.eventLog.any { "Dose scale link dead" in it } }
    }

    @Test
    fun `Choose another is offered while a role is still connecting`() {
        val adapter = androidx.test.core.app.ApplicationProvider.getApplicationContext<Application>()
            .getSystemService(android.bluetooth.BluetoothManager::class.java).adapter
        org.robolectric.Shadows.shadowOf(adapter).setEnabled(true)
        val vm = build()
        val dose = field<DoseScaleConnection>(vm)
        dose.hydrate(doseAddress, null) // no name: a scan, so the role reads busy
        VmHarness.idle()
        assertTrue(vm.ui.value.doseScale.link != coffee.crema.ble.ScaleBleManager.State.IDLE, "${vm.ui.value.doseScale.link}")
        vm.pairScale(ScaleRole.Dose)
        VmHarness.idle()
        assertEquals(ScaleRole.Dose, vm.scalePairing.state.value?.role, "the picker opens instead of refusing: ${vm.ui.value.userMessages}")
        vm.scalePairing.cancel()
    }
}
