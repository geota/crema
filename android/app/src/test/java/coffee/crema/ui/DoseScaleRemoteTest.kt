package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import coffee.crema.ble.ScaleBleManager
import coffee.crema.ble.ScaleSlot
import coffee.crema.ble.proxy.TestHubServer
import org.junit.After
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotEquals

/**
 * The dose scale's link and the remote role (#665, review-751): a remote
 * holds no dose link (the hub owns the scales). A remembered dose scale is
 * neither connected nor scanned for on a remote, entering the role drops
 * the link, and leaving it connects the remembered scale again. A scan for
 * it gives up on its own, so it never keeps the shared scan running (#812).
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class DoseScaleRemoteTest {

    private val store = ViewModelStore()
    private var hubEndpoint: TestHubServer? = null

    @After
    fun tearDown() {
        VmHarness.end(store)
        hubEndpoint?.kill()
    }

    private fun build(role: String): MainViewModel {
        File(VmHarness.app().filesDir, "prefs.json").writeText(
            """{"proxyRole":"$role","proxyPrimaryHost":"127.0.0.1","proxyPrimaryPort":1,""" +
                """"doseScaleAddress":"$ADDRESS","doseScaleName":"$NAME"}""",
        )
        val vm = VmHarness.build(store)
        VmHarness.idle()
        // The whole startup load: the launch's connect sweep runs after the
        // prefs mark themselves loaded, behind the cup seed (#938).
        VmHarness.awaitStartupLoaded(vm)
        return vm
    }

    private fun doseScale(vm: MainViewModel): ScaleBleManager =
        MainViewModel::class.java.declaredFields
            .filter { it.type == ScaleBleManager::class.java }
            .map { f -> f.isAccessible = true; f.get(vm) as ScaleBleManager }
            .single { it.slot == ScaleSlot.DOSE }

    private fun linkUp(state: ScaleBleManager.State) =
        state != ScaleBleManager.State.IDLE && state != ScaleBleManager.State.DISCONNECTED

    @Test
    fun `a remembered dose scale on a remote is never connected, until the role ends`() {
        val vm = build("secondary")
        val dose = doseScale(vm)
        assertEquals(ScaleBleManager.State.IDLE, dose.state.value, "no connect or scan at launch on a remote")
        assertFalse(dose.autoReconnectEnabled, "no reconnect loop on a remote")
        assertEquals(ADDRESS, vm.ui.value.doseScale.rememberedAddress, "still remembered, for when the role ends")

        vm.connectDoseScale()
        vm.forgetDoseScale()
        VmHarness.idle()
        assertEquals(ScaleBleManager.State.IDLE, dose.state.value, "the verbs do nothing on a remote")

        vm.switchToNormal()
        VmHarness.advance(MODE_SWITCH_SETTLE_MS)
        VmHarness.idleUntil("the normal role") { vm.ui.value.multiDevice.proxyRole == "normal" }
        assertNotEquals(ScaleBleManager.State.IDLE, dose.state.value, "off the remote role it connects again")
    }

    @Test
    fun `entering the remote role drops the dose link`() {
        // A hub this device paired with before, so the switch goes through.
        val (relayStore, remote) = VmHarness.relayStore()
        val (endpoint, _) = TestHubServer.relay(remote, name = "Test hub", roster = { emptyList() })
        hubEndpoint = endpoint
        VmHarness.pinHub(relayStore, endpoint.hubKeys, endpoint.port, name = "Test hub")
        val vm = build("normal")
        val dose = doseScale(vm)
        assert(linkUp(dose.state.value)) { "the remembered dose scale connects on a normal device: ${dose.state.value}" }

        vm.switchToSecondary("127.0.0.1", endpoint.port)
        VmHarness.advance(MODE_SWITCH_SETTLE_MS)
        VmHarness.idleUntil("the remote role") { vm.ui.value.multiDevice.proxyRole == "secondary" }
        assertFalse(linkUp(dose.state.value), "dropped on entering the remote role: ${dose.state.value}")
        assertFalse(dose.autoReconnectEnabled)
        assertEquals(ADDRESS, vm.ui.value.doseScale.rememberedAddress)
    }

    @Test
    fun `a dose scan keeps looking for the remembered scale`() {
        val vm = build("normal")
        val dose = doseScale(vm)
        vm.disconnectDoseScale()
        vm.connectDoseScale()
        VmHarness.idle()
        assertEquals(ScaleBleManager.State.SCANNING, dose.state.value)
        // It used to give up after 10 s and never look again; the want stays
        // registered on the shared scan until the scale shows up (or the
        // role is dropped), like the cup scale's.
        VmHarness.advance(60_000)
        assertEquals(ScaleBleManager.State.SCANNING, dose.state.value, "still looking")
        vm.disconnectDoseScale()
        VmHarness.idle()
        assertEquals(ScaleBleManager.State.DISCONNECTED, vm.ui.value.doseScale.link)
    }

    @Test
    fun `Brew's weight chip asks the core`() {
        val vm = build("normal")
        vm.refreshWeightChip()
        VmHarness.idle()
        // The remembered dose scale hasn't connected this launch: today's tile, no "gone".
        assertEquals(coffee.crema.core.WeightChipShows.Scale, vm.live.value.weightChip)
    }

    companion object {
        const val ADDRESS = "AA:BB:CC:DD:EE:42"
        const val NAME = "BOOKOO_SC 4242"
        const val MODE_SWITCH_SETTLE_MS = 200L
    }
}
