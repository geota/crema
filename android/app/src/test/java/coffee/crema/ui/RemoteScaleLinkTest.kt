package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import coffee.crema.ble.ScaleBleManager
import coffee.crema.ble.proxy.RelayHub
import coffee.crema.ble.proxy.TestHubServer
import coffee.crema.core.RelayKeys
import coffee.crema.settings.AppPrefs
import org.junit.After
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.util.UUID
import kotlin.test.assertEquals
import kotlin.test.assertNotEquals

/** A remote's cup scale while its hub reconnects to it. */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class RemoteScaleLinkTest {

    private val store = ViewModelStore()
    private val hubKeys = RelayKeys.generate()
    private var endpoint: TestHubServer? = null
    private lateinit var hub: RelayHub

    /** The hub's own link to its scale: its roster follows it. */
    @Volatile private var hubLink = ScaleBleManager.State.CONNECTING

    @After
    fun tearDown() {
        VmHarness.end(store)
        endpoint?.kill()
    }

    private fun launchRemote(prefs: AppPrefs): MainViewModel {
        val (relayStore, remote) = VmHarness.relayStore()
        hub = RelayHub(
            primaryName = "Kitchen tablet",
            roster = { listOf(hubScale(SCALE, "BOOKOO_SC 000001", hubLink)) },
            readSource = { _, _, _ -> error("nothing to read") },
            isSnapshotChar = { _, _ -> false },
            configSource = { "" },
            controlHandler = { _, _, _, _ -> Result.success(null) },
        )
        val served = TestHubServer.serving(hub, remote, hubKeys = hubKeys)
        endpoint = served
        VmHarness.pinHub(relayStore, hubKeys, served.port)
        RemoteFixture.writePrefs(prefs.copy(proxyRole = "secondary", proxyPrimaryHost = "127.0.0.1", proxyPrimaryPort = served.port))
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitStartupLoaded(vm)
        return vm
    }

    /** The hub's link moves, and it tells its remotes as it does. */
    private fun hubScaleLink(link: ScaleBleManager.State, conn: String) {
        hub.onConnState(SCALE, conn)
        hubLink = link
        hub.pushRoster()
    }

    private fun readies(vm: MainViewModel) = VmHarness.log(vm).count { "Ready — receiving scale weight" in it }

    private fun awaitWeight(vm: MainViewModel, grams: Int) = VmHarness.idleUntil("$grams g") {
        hub.onInbound(SCALE, SERVICE, WEIGHT, packet(grams), System.currentTimeMillis())
        vm.live.value.scaleWeightG == grams.toFloat()
    }

    private fun dropAndReturn(vm: MainViewModel) {
        VmHarness.idleUntilLinked("the hub") { hub.remotes().isNotEmpty() && vm.ui.value.multiDevice.proxyRole == "secondary" }
        VmHarness.advance(500)
        assertNotEquals(ScaleBleManager.State.READY, vm.ui.value.scaleState, "the hub's scale is off")
        assertEquals(0, readies(vm), "nor was it for a moment")
        hubScaleLink(ScaleBleManager.State.READY, "CONNECTED")
        VmHarness.idleUntil("the hub's scale") { vm.ui.value.scaleState == ScaleBleManager.State.READY }
        awaitWeight(vm, 36)

        hubScaleLink(ScaleBleManager.State.CONNECTING, "FAILED")
        VmHarness.idleUntil("the drop") { vm.ui.value.scaleState != ScaleBleManager.State.READY }
        VmHarness.idleUntil("the old weight gone") { VmHarness.advance(50); vm.live.value.scaleWeightG == null }
        // The hub keeps trying, and says so each time.
        val before = readies(vm)
        repeat(20) {
            hub.pushRoster()
            VmHarness.advance(500)
            Thread.sleep(10) // sleep-ok: the relay answers in real time, and nothing should change
            assertNotEquals(ScaleBleManager.State.READY, vm.ui.value.scaleState, "round $it: the hub has no scale")
        }
        assertEquals(before, readies(vm), "nor was it for a moment")

        hubScaleLink(ScaleBleManager.State.READY, "CONNECTED")
        VmHarness.idleUntil("the scale back") { vm.ui.value.scaleState == ScaleBleManager.State.READY }
        awaitWeight(vm, 18)
    }

    @Test
    fun `a scale the hub lost isn't connected and shows no old weight, and comes back`() = dropAndReturn(launchRemote(AppPrefs()))

    /** This device's own scale, from before it was a remote, keeps its reconnect armed. */
    @Test
    fun `the same on a remote with a scale of its own`() =
        dropAndReturn(launchRemote(AppPrefs(scaleAddress = "AA:BB:CC:DD:EE:01", scaleName = "BOOKOO_SC 000002")))

    @Test
    fun `the roster says whether the hub's scale link is up`() {
        val up = ScaleBleManager.State.entries.filter { hubScale(SCALE, null, it).state == "CONNECTED" }
        assertEquals(listOf(ScaleBleManager.State.DISCOVERING, ScaleBleManager.State.SUBSCRIBING, ScaleBleManager.State.READY), up)
    }

    private companion object {
        const val SCALE = "AA:BB:CC:DD:EE:0C"
        val SERVICE: UUID = UUID.fromString("00000ffe-0000-1000-8000-00805f9b34fb")
        val WEIGHT: UUID = UUID.fromString("0000ff11-0000-1000-8000-00805f9b34fb")

        /** A Bookoo's weight packet. */
        fun packet(grams: Int): ByteArray {
            val c = grams * 100
            val p = ByteArray(20)
            intArrayOf(0x03, 0x0B, 0, 0, 0, 0, 0x2B, c shr 16 and 0xFF, c shr 8 and 0xFF, c and 0xFF).forEachIndexed { i, b -> p[i] = b.toByte() }
            p[19] = p.take(19).fold(0) { a, b -> a xor b.toInt() }.toByte()
            return p
        }
    }
}
