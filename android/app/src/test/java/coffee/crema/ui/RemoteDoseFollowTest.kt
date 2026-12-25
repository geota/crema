package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import coffee.crema.ble.proxy.DeviceInfo
import coffee.crema.core.DoseFollowStatus
import coffee.crema.core.DoseFollowView
import coffee.crema.settings.DoseScaleSnapshot
import org.junit.After
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertTrue

/**
 * The hub's dose follow on a paired remote (#667): the remote shows the hub
 * core's `DoseFollowView` from its snapshot and the `Frame.DoseFollow` updates
 * between them, goes `Stale` with the hub, never runs dose follow itself, and
 * tares the hub's dose scale through the relay.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class RemoteDoseFollowTest {
    private val store = ViewModelStore()
    private val fixture = RemoteFixture(store)

    @After fun tearDown() {
        VmHarness.end(store)
        fixture.kill()
    }

    private val captured = DoseFollowView(
        status = DoseFollowStatus.Captured, doseG = 18.2f, liveG = 18.2f, scaleName = "Lunar",
        capturedAtMs = 1_796_000_000_000L, aboveRange = false,
    )
    private val lunar = DoseScaleSnapshot(connected = true, name = "Lunar")

    @Test
    fun `remote_shows_hub_dose_capture`() {
        val vm = fixture.start()
        fixture.push(RemoteFixture.S.copy(doseFollow = captured, doseScale = lunar))
        assertEquals(captured, vm.ui.value.doseFollow)
        assertEquals(lunar, VmHarness.ownState(vm).mirror?.doseScale)
        // A live weight between snapshots comes on its own.
        val weighing = captured.copy(status = DoseFollowStatus.Weighing, liveG = 19.4f)
        fixture.pushDoseFollow(weighing, lunar)
        assertEquals(weighing, vm.ui.value.doseFollow)
    }

    @Test
    fun `remote_dose_follow_goes_stale_on_hub_drop`() {
        val vm = fixture.start()
        fixture.push(RemoteFixture.S.copy(doseFollow = captured, doseScale = lunar))
        // The hub's dose scale drops: its core's view goes Stale, the capture stays.
        val stale = captured.copy(status = DoseFollowStatus.Stale, liveG = null)
        fixture.pushDoseFollow(stale, DoseScaleSnapshot(connected = false, name = "Lunar"))
        assertEquals(DoseFollowStatus.Stale, vm.ui.value.doseFollow?.status)
        assertEquals(18.2f, vm.ui.value.doseFollow?.doseG, "the last capture, marked stale")
        assertEquals(false, VmHarness.ownState(vm).mirror?.doseScale?.connected)
    }

    @Test
    fun `remote_tare_dose_scale_reaches_hub_core`() {
        val vm = fixture.start()
        fixture.push()
        vm.tareDoseScale()
        VmHarness.idleUntil("the tare at the hub") { fixture.handled.any { it.first == "tareDoseScale" } }
        assertEquals(listOf("tareDoseScale" to ""), fixture.handled.filter { it.first == "tareDoseScale" })
    }

    @Test
    fun `disconnected remembered scales remain in the hub summary without full addresses`() {
        val ui = MainUiState(scales = ScalesUi(rememberedScaleAddress = "AA:BB:CC:DD:EE:01", rememberedScaleName = "Scale one",
            doseScale = DoseScaleUi(rememberedAddress = "AA:BB:CC:DD:EE:02", rememberedName = "Scale two")))
        assertEquals(DoseScaleSnapshot(false, "Scale one", "…EE01"), brewScaleSnapshot(ui))
        assertEquals(DoseScaleSnapshot(false, "Scale two", "…EE02"), doseScaleSnapshot(ui))
    }

    /** The hub's roster lists only the DE1 and the cup scale, so a remote
     *  never attaches the dose scale as its own cup scale. */
    @Test
    fun `roster_never_lists_dose_scale`() {
        val hub = VmHarness.build(store)
        VmHarness.awaitStartupLoaded(hub)
        VmHarness.drainCoreLane(hub)
        bridgeOf(hub).connectDoseScale("BOOKOO_SC", emptyList())
        val proxy = VmHarness.proxyController(hub)
        val field = ProxyController::class.java.declaredFields.single { it.name == "roster" }.apply { isAccessible = true }
        @Suppress("UNCHECKED_CAST")
        val roster = (field.get(proxy) as () -> List<DeviceInfo>)()
        assertTrue(roster.none { it.kind != "de1" && it.kind != "scale" }, "$roster")
    }

    private fun bridgeOf(vm: MainViewModel): coffee.crema.core.CremaBridge {
        val field = MainViewModel::class.java.declaredFields.single { it.type == coffee.crema.core.CremaBridge::class.java }
        field.isAccessible = true
        return field.get(vm) as coffee.crema.core.CremaBridge
    }
}

