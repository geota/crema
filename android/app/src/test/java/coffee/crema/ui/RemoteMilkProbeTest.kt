package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import coffee.crema.core.MilkProbeStatus
import coffee.crema.core.MilkProbeView
import coffee.crema.core.MilkStopPath
import coffee.crema.core.ProbeSource
import org.junit.After
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertNull

/**
 * The hub's milk probe (#853; spec §3.1: the hub owns the probe and the
 * stop): a remote shows the hub core's view, from its snapshot and the
 * `Frame.MilkProbe` updates between them, never its own core's.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class RemoteMilkProbeTest {
    private val store = ViewModelStore()
    private val fixture = RemoteFixture(store)

    @After fun tearDown() {
        VmHarness.end(store)
        fixture.kill()
    }

    private val warming = MilkProbeView(
        status = MilkProbeStatus.Armed, source = ProbeSource.DecentTemp, milkC = 42f, targetC = 60f,
        path = MilkStopPath.App, firmwarePending = false,
    )

    @Test
    fun `a remote shows the hub's probe, not its own core's`() {
        val vm = fixture.start()
        fixture.push(RemoteFixture.S.copy(milkProbe = warming))
        assertEquals(warming, vm.ui.value.milkProbe)
        val warmer = warming.copy(milkC = 47.5f)
        fixture.pushMilkProbe(warmer)
        assertEquals(warmer, vm.ui.value.milkProbe)
        // Its own core says something: the hub's stays, and nothing is kept for later.
        val own = """{"status":"NoProbe","path":"Off","firmwarePending":false}"""
        VmHarness.deliverCoreOutput(vm, """{"events":[{"type":"MilkProbe","content":{"view":$own}}],"commands":[]}""")
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
        assertEquals(warmer, vm.ui.value.milkProbe)
        assertNull(VmHarness.ownState(vm).milkProbe)
        // The hub's probe went.
        fixture.pushMilkProbe(null)
        assertNull(vm.ui.value.milkProbe)
    }

    /** Both frames share the hub's counter: an older snapshot never undoes a newer update. */
    @Test
    fun `an older reading never replaces a newer one`() {
        val m = coffee.crema.settings.MirroredSettings().milkProbeApplied(coffee.crema.settings.MilkProbeUpdate(9, warming.copy(milkC = 50f)))
        assertEquals(50f, m.milkProbeApplied(coffee.crema.settings.MilkProbeUpdate(8, warming)).milkProbe?.milkC)
        assertEquals(42f, m.milkProbeApplied(coffee.crema.settings.MilkProbeUpdate(10, warming)).milkProbe?.milkC)
    }

    /** No approved screen shows the stop yet, so no probe stops a steam:
     *  the core's own default would (60 °C). */
    @Test
    fun `the probe stop is off at launch`() {
        val vm = VmHarness.build(store)
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.drainCoreLane(vm)
        val bridge = vm.bridgeForTest
        bridge.connectThermometer("AA:BB:CC:DD:EE:31", listOf("0001c155-5f7c-ce0b-3342-a58cf0def2d9"))
        bridge.thermometerSubscribed(0uL)
        // 42.00 °C.
        VmHarness.deliverCoreOutput(
            vm,
            bridge.onNotification(coffee.crema.core.NotificationSource.THERMOMETER_NOTIFY, byteArrayOf(0x68, 0x10), 0uL),
        )
        VmHarness.drainCoreLane(vm)
        VmHarness.idleUntil("the view") { vm.ui.value.milkProbe?.milkC == 42f }
        val view = vm.ui.value.milkProbe!!
        assertNull(view.targetC)
        assertEquals(MilkStopPath.Off, view.path)
    }
}
