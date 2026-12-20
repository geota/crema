package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import coffee.crema.core.MachineState
import coffee.crema.core.SteamCalibrating
import coffee.crema.core.SteamMilkNote
import coffee.crema.core.SteamMilkStatus
import coffee.crema.core.SteamMilkView
import coffee.crema.core.SteamRunView
import coffee.crema.core.SteamTopUp
import coffee.crema.settings.SteamMilkSnapshot
import org.junit.After
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull

/** Steam from milk weight on a remote (#848): the hub sets the time, and a remote shows it. */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class RemoteSteamMilkTest {
    private val store = ViewModelStore()
    private val fixture = RemoteFixture(store)

    @After fun tearDown() {
        VmHarness.end(store)
        fixture.kill()
    }

    private val set = SteamMilkView(
        status = SteamMilkStatus.Set, milkG = 142f, containerId = "container:hub", seconds = 34f, flowMlS = 1.2f, appliedS = 34f, appliedMilkG = 142f,
        note = SteamMilkNote(milkG = 142f, containerId = "container:hub", seconds = 34f),
    )

    @Test
    fun `a remote shows the hub's note and time, never its own core's, and calibrates nothing`() {
        val vm = fixture.start()
        fixture.push(RemoteFixture.S.copy(steamMilk = SteamMilkSnapshot(set, jug = "Small jug", appliedAtWallMs = 5L)))
        val note = vm.ui.value.steamNote()
        assertEquals("Steam set · 34 s" to "Small jug", note?.title to note?.jug)
        assertEquals(34f, vm.ui.value.steamTimeShownS())
        assertEquals(5L, vm.ui.value.steamMilk.appliedAtWallMs)

        val own = coreJson.encodeToString(SteamMilkView.serializer(), SteamMilkView(status = SteamMilkStatus.Off))
        VmHarness.deliverCoreOutput(vm, """{"events":[{"type":"SteamFromMilk","content":{"view":$own}}],"commands":[]}""")
        vm.steamMilk.openCalibration()
        vm.setSteamFromMilk(false)
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
        assertEquals(set, vm.ui.value.steamMilk.view)
        assertNull(VmHarness.ownState(vm).steamMilk.view)
        assertFalse(vm.ui.value.steamMilk.sheetOpen)
        assertEquals(true, VmHarness.ownState(vm).steamFromMilk, "this device's own switch is kept")

        // An older hub sends none.
        fixture.push(RemoteFixture.S)
        assertNull(vm.ui.value.steamNote())
    }

    /** A remote opens no sheet, but the tap must read what is on screen: the hub's steam, as Brew's Stop does. */
    @Test
    fun `the sheet's Stop goes by the hub's steam`() {
        val vm = fixture.start()
        val ui = MainViewModel::class.java.getDeclaredField("_ui").apply { isAccessible = true }.get(vm) as UiStore
        ui.update { it.copy(machineStateName = MachineState.Steam) }
        fun tap(run: SteamRunView): List<Pair<String, String>> {
            fixture.push(RemoteFixture.S.copy(steamMilk = SteamMilkSnapshot(set.copy(running = run))))
            fixture.handled.clear()
            vm.tapSheetSteam(SheetSteam.Stop)
            VmHarness.advance(500)
            return fixture.handled.toList()
        }
        val run = SteamRunView(stopsAtS = 34f, milkG = 142f, appStop = true, canStopSooner = false, puffing = false)
        assertEquals(emptyList(), tap(run.copy(puffing = true)), "it is Purge now")
        assertEquals(emptyList(), tap(run.copy(appStop = false)), "the group head's")
        tap(run)
        VmHarness.idleUntil("the hub got the stop") { fixture.handled.isNotEmpty() }
        assertEquals(listOf("machineState" to "IDLE"), fixture.handled.toList())
    }

    @Test
    fun `the snapshot leaves out what only the hub can do, and the weight while it changes`() {
        fun sent(view: SteamMilkView) = MainUiState(steamMilk = SteamMilkUi(view = view, appliedAtWallMs = 5L)).steamMilkSnapshot()!!
        val running = SteamRunView(stopsAtS = 34f, milkG = 142f, appStop = true, canStopSooner = true, puffing = false)
        val snapshot = sent(set.copy(milkG = 142.4f, appliedAtMs = 9, running = running, topUp = SteamTopUp.Offered, calibrating = SteamCalibrating.Set))
        assertEquals(SteamMilkSnapshot(set.copy(running = running.copy(canStopSooner = false)), jug = null, appliedAtWallMs = 5L), snapshot)
        val weighing = SteamMilkView(status = SteamMilkStatus.Weighing, flowMlS = 1.2f)
        assertEquals(sent(weighing.copy(milkG = 80f)), sent(weighing.copy(milkG = 95f)), "no snapshot per gram")
        assertNull(MainUiState().steamMilkSnapshot())
    }
}
