package coffee.crema.ui

import android.app.Application
import android.content.pm.PackageManager
import androidx.lifecycle.ViewModelStore
import coffee.crema.ble.De1BleManager
import coffee.crema.ble.LurkPolicy
import coffee.crema.ble.companion.CompanionCoordinator
import coffee.crema.ble.companion.CompanionPresence
import coffee.crema.ble.proxy.DeviceInfo
import coffee.crema.ble.proxy.RelayHub
import coffee.crema.ble.proxy.TestHubServer
import coffee.crema.core.RelayKeys
import coffee.crema.settings.AppPrefs
import org.junit.After
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertNull

/**
 * The DE1 a remote reaches is its hub's (#1116): it is never remembered as
 * this device's own, and the remote follows it without remembering it.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class RemoteRememberedDe1Test {

    private val store = ViewModelStore()
    private val hubKeys = RelayKeys.generate()
    private var endpoint: TestHubServer? = null
    private lateinit var hub: RelayHub

    /** Whether the hub is connected to its DE1. */
    @Volatile private var hubHasDe1 = true

    @After
    fun tearDown() {
        VmHarness.end(store)
        CompanionPresence.forget(OWN_DE1)
        endpoint?.kill()
    }

    /** A hub holding [HUB_DE1], Idle, paired with this device. */
    private fun startHub(): Int {
        val (relayStore, remote) = VmHarness.relayStore()
        hub = RelayHub(
            primaryName = "Kitchen tablet",
            roster = { if (hubHasDe1) listOf(DeviceInfo(HUB_DE1, "DE1", "de1", hubDe1State)) else emptyList() },
            readSource = { _, _, _ -> if (hubHasDe1 && hubDe1State == "CONNECTED") byteArrayOf(2, 0) else error("no DE1") },
            isSnapshotChar = { _, _ -> false },
            configSource = { "" },
            controlHandler = { _, _, _, _ -> Result.success(null) },
        )
        val served = TestHubServer.serving(hub, remote, hubKeys = hubKeys)
        endpoint = served
        VmHarness.pinHub(relayStore, hubKeys, served.port)
        return served.port
    }

    private fun launch(prefs: AppPrefs): MainViewModel {
        RemoteFixture.writePrefs(prefs)
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitStartupLoaded(vm)
        return vm
    }

    private fun savedDe1(): String? = RemoteFixture.savedPrefs().de1Address

    private fun awaitRole(vm: MainViewModel, role: String) {
        VmHarness.advance(200)
        VmHarness.idleUntil("the $role role") { vm.ui.value.multiDevice.proxyRole == role }
    }

    private fun awaitHubDe1(vm: MainViewModel) =
        VmHarness.idleUntilLinked("the hub's DE1") { vm.ui.value.bleState == De1BleManager.State.READY }

    @Test
    fun `a remote and back keeps this device's own DE1`() {
        val port = startHub()
        val vm = launch(AppPrefs(de1Address = OWN_DE1))
        assertEquals(OWN_DE1, vm.ui.value.rememberedDe1Address)

        vm.switchToSecondary("127.0.0.1", port)
        awaitRole(vm, "secondary")
        awaitHubDe1(vm)
        assertEquals(OWN_DE1, vm.ui.value.rememberedDe1Address, "the hub's DE1 isn't this device's")

        vm.switchToNormal()
        awaitRole(vm, "normal")
        VmHarness.idleUntil("the role saved") { RemoteFixture.savedPrefs().proxyRole == "normal" }
        assertEquals(OWN_DE1, vm.ui.value.rememberedDe1Address)
        assertEquals(OWN_DE1, savedDe1(), "and not the saved one after a relaunch either")
    }

    /** It used to reconnect only because the hub's DE1 was saved as its own. */
    @Test
    fun `a remote with no DE1 of its own follows its hub's without remembering it`() {
        val port = startHub()
        val vm = launch(AppPrefs(proxyRole = "secondary", proxyPrimaryHost = "127.0.0.1", proxyPrimaryPort = port))
        awaitHubDe1(vm)
        assertNull(vm.ui.value.rememberedDe1Address)
        assertNull(savedDe1())

        // The hub loses its DE1: the link shows as reconnecting, and "Retry now" acts.
        hubHasDe1 = false
        hub.onConnState(HUB_DE1, "DISCONNECTED")
        VmHarness.idleUntil("the drop") { vm.ui.value.bleState != De1BleManager.State.READY }
        VmHarness.idleUntil("reconnecting") { vm.ui.value.de1Reconnecting }
        VmHarness.idleUntil("Retry now") {
            vm.retryReconnectNow(de1 = true)
            VmHarness.log(vm).any { "DE1: reconnecting now" in it || "DE1: connecting now" in it }
        }
    }

    /** What the hub's roster says of its DE1 while it looks for it: listed, not connected. */
    @Volatile private var hubDe1State = "CONNECTED"

    /** An offline DE1: the hub keeps looking for it, so its roster still lists it. The
     *  remote's lines then agree that the machine is gone, and agree again once it is back. */
    @Test
    fun `a hub looking for its DE1 isn't called connected`() {
        val port = startHub()
        val vm = launch(AppPrefs(proxyRole = "secondary", proxyPrimaryHost = "127.0.0.1", proxyPrimaryPort = port))
        awaitHubDe1(vm)
        assertEquals("Connected through Kitchen tablet", vm.ui.value.remoteStatus())

        hubDe1State = hubDe1(HUB_DE1, De1BleManager.State.SCANNING).state
        hub.onConnState(HUB_DE1, "FAILED")
        hub.pushRoster()
        VmHarness.idleUntil("the drop") { vm.ui.value.bleState != De1BleManager.State.READY }
        VmHarness.idleUntil("the hub without its machine") { vm.ui.value.remoteStatus() == "Kitchen tablet isn't connected to the machine" }

        hubDe1State = hubDe1(HUB_DE1, De1BleManager.State.READY).state
        hub.onConnState(HUB_DE1, "CONNECTED")
        hub.pushRoster()
        VmHarness.idleUntil("the machine back") { vm.ui.value.remoteStatus() == "Connected through Kitchen tablet" }
    }

    /** The roster's DE1 follows the hub's own link, never "connected" while it looks for it. */
    @Test
    fun `the roster says whether the hub's DE1 link is up`() {
        val up = De1BleManager.State.entries.filter { hubDe1(HUB_DE1, it).state == "CONNECTED" }
        assertEquals(listOf(De1BleManager.State.DISCOVERING, De1BleManager.State.SUBSCRIBING, De1BleManager.State.READY), up)
    }

    /** A remembered DE1 reported away pauses its own reconnect until it is back, not the hub's. */
    @Test
    fun `this device's own DE1 being away doesn't pause a remote's reconnect`() {
        shadowOf(VmHarness.app().packageManager).setSystemFeature(PackageManager.FEATURE_COMPANION_DEVICE_SETUP, true)
        val port = startHub()
        val vm = launch(AppPrefs(de1Address = OWN_DE1))
        field<CompanionCoordinator>(vm).onAssociated(OWN_DE1, 1)
        CompanionPresence.report(OWN_DE1, present = false)
        assertEquals(LurkPolicy.IDLE_UNTIL_KICK, field<De1BleManager>(vm).lurkPolicy(), "control: its own link waits")

        vm.switchToSecondary("127.0.0.1", port)
        awaitRole(vm, "secondary")
        assertEquals(LurkPolicy.SCAN_INTERVAL, field<De1BleManager>(vm).lurkPolicy())
    }

    private inline fun <reified T> field(vm: MainViewModel): T =
        MainViewModel::class.java.declaredFields.single { it.type == T::class.java }.apply { isAccessible = true }.get(vm) as T

    private companion object {
        const val OWN_DE1 = "AA:BB:CC:DD:EE:0A"
        const val HUB_DE1 = "AA:BB:CC:DD:EE:0B"
    }
}
