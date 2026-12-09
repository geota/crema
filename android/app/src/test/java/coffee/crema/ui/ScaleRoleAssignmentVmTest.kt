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
}
