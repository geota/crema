package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import coffee.crema.core.NotificationSource
import org.junit.After
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertNull

/** Seed remembered assignments without opening real device links. Exercise the
 * same guarded ViewModel action used by the phone menu for moves and swaps. */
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
    fun `one assigned brew scale can move to the dose role`() {
        val vm = build()
        val cup = field<ConnectionController>(vm)
        val dose = field<DoseScaleConnection>(vm)
        cup.takeOverScale(cupAddress, "BOOKOO_SC 0001")
        vm.swapScaleRoles()
        assertNull(cup.state.value.rememberedScaleAddress)
        assertEquals(cupAddress, dose.state.value.rememberedAddress)
        assertEquals("BOOKOO_SC 0001", dose.state.value.rememberedName)
    }

    @Test
    fun `two assigned scales trade identities and names`() {
        val vm = build()
        val cup = field<ConnectionController>(vm)
        val dose = field<DoseScaleConnection>(vm)
        cup.takeOverScale(cupAddress, "BOOKOO_SC 0001")
        dose.takeOver(doseAddress, "BOOKOO_SC 0002")
        vm.swapScaleRoles()
        assertEquals(doseAddress, cup.state.value.rememberedScaleAddress)
        assertEquals("BOOKOO_SC 0002", cup.state.value.rememberedScaleName)
        assertEquals(cupAddress, dose.state.value.rememberedAddress)
        assertEquals("BOOKOO_SC 0001", dose.state.value.rememberedName)
    }

    @Test
    fun `core shot guard prevents swapping remembered assignments`() {
        val vm = build()
        val cup = field<ConnectionController>(vm)
        val dose = field<DoseScaleConnection>(vm)
        cup.takeOverScale(cupAddress, "BOOKOO_SC 0001")
        dose.takeOver(doseAddress, "BOOKOO_SC 0002")
        // Synthetic state reports, no device traffic.
        val bridge = VmHarness.bridge(vm)
        bridge.onNotification(NotificationSource.DE1_STATE, byteArrayOf(2, 0), 100uL)
        bridge.onNotification(NotificationSource.DE1_STATE, byteArrayOf(4, 5), 1_000uL)
        vm.swapScaleRoles()
        assertEquals(cupAddress, cup.state.value.rememberedScaleAddress)
        assertEquals(doseAddress, dose.state.value.rememberedAddress)
        assertEquals("Finish the shot first", vm.ui.value.userMessages.last())
    }
}
