package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import coffee.crema.core.Command
import coffee.crema.core.ContainerDraft
import coffee.crema.core.ContainerShape
import coffee.crema.core.CoreOutput
import coffee.crema.core.NotificationSource
import coffee.crema.core.ScaleRole
import org.junit.After
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.math.abs
import kotlin.math.roundToInt
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * Containers through the real ViewModel and the real core (#670), as web's
 * `vessel-app.vitest.ts`: the stored library reaches the core, a vessel set on
 * the scale is recognised, a tap to tare keeps it and what's in it, and what
 * ends it clears it.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class VesselVmTest {
    private var store = ViewModelStore()
    private var clock = 0uL

    @After fun tearDown() = VmHarness.end(store)

    private fun build(): MainViewModel {
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitStartupLoaded(vm)
        return vm
    }

    private fun settle(vm: MainViewModel) = VmHarness.settleCup(vm)

    /** [build], with [glass] (350 g) stored and a Bookoo on the core. */
    private fun withGlass(): MainViewModel {
        val vm = build()
        assertNull(vm.saveContainer(null, glass))
        settle(vm)
        assertNotNull(VmHarness.bridge(vm).connectScale("BOOKOO_SC", emptyList()))
        return vm
    }

    private val glass = ContainerDraft(name = "Example glass", emptyG = 350f, shape = ContainerShape.Glass)
    private val jug = ContainerDraft(name = "Example jug", emptyG = 226f, shape = ContainerShape.Jug)

    private fun bookoo(g: Double): ByteArray {
        val c = (abs(g) * 100).roundToInt()
        val p = ByteArray(20)
        intArrayOf(0x03, 0x0B, 0, 0, 0, 0, if (g < 0) 0x2D else 0x2B, c shr 16 and 0xFF, c shr 8 and 0xFF, c and 0xFF)
            .forEachIndexed { i, b -> p[i] = b.toByte() }
        p[19] = p.take(19).fold(0) { a, b -> a xor b.toInt() }.toByte()
        return p
    }

    /** [g] on the cup scale for 1.5 s at 10 Hz. A container never sends the scale anything. */
    private fun hold(vm: MainViewModel, g: Double) {
        repeat(15) {
            clock += 100uL
            val out = VmHarness.bridge(vm).onNotification(NotificationSource.SCALE_WEIGHT, bookoo(g), clock)
            // A Bookoo's tare is opcode 1 (and 7, tare and start); its settings queries may go out.
            val tares = coreJson.decodeFromString(CoreOutput.serializer(), out).commands.filterIsInstance<Command.WriteScale>()
                .map { w -> w.content.data.map { it.toInt() } }.filter { it[2] == 1 || it[2] == 7 }
            assertEquals(emptyList(), tares, "a container never tares")
            VmHarness.deliverCoreOutput(vm, out)
        }
        settle(vm)
    }

    private fun shown(vm: MainViewModel) = vm.ui.value.vesselReadout(vm.live.value, ScaleRole.Cup)

    private fun tareRefusals(vm: MainViewModel) = vm.ui.value.userMessages.count { it.startsWith("Tare ignored") }

    @Test
    fun `a vessel is recognised, and a tap to tare keeps it and what's in it`() {
        val vm = withGlass()
        hold(vm, 0.0)
        assertNull(shown(vm), "the plain readout with nothing on")
        hold(vm, 350.0)
        shown(vm).let {
            assertEquals("Example glass", it?.chip)
            assertEquals("0.0", it?.number)
            assertEquals("gross 350.0 g · tap to tare", it?.line)
        }
        hold(vm, 350.0)
        assertEquals(350f, assertNotNull(vm.steadyWeightG(ScaleRole.Cup)), 0.1f)

        hold(vm, 452.0)
        assertEquals("102.0", shown(vm)?.number)
        vm.tapToTare()
        settle(vm)
        hold(vm, 0.0)
        assertEquals("Example glass", shown(vm)?.chip)
        assertEquals("0.0", shown(vm)?.number)
        assertEquals("Tared · 102 g in Example glass", shown(vm)?.line)

        // Lifted, then put back: the same vessel with the same contents.
        hold(vm, -452.0)
        assertEquals("Example glass · off the scale", shown(vm)?.chip)
        hold(vm, 0.0)
        assertEquals("Tared · 102 g in Example glass", shown(vm)?.line)
    }

    @Test
    fun `a tap to tare during a shot says why and sends nothing`() {
        val vm = withGlass()
        hold(vm, 0.0)
        hold(vm, 452.0)
        // Only the shell hears the shot, so the refusal is its own and not the core's.
        VmHarness.deliverCoreOutput(
            vm, """{"events":[{"type":"MachineStateChanged","content":{"state":"Espresso","substate":"Pouring"}}],"commands":[]}""",
        )
        settle(vm)
        assertTrue(vm.ui.value.cupScaleBusy)
        vm.tapToTare()
        settle(vm)
        assertEquals(1, tareRefusals(vm))
    }

    @Test
    fun `a container added later is recognised, and deleting it clears it`() {
        val vm = withGlass()
        assertNull(vm.saveContainer(null, jug))
        settle(vm)
        hold(vm, 0.0)
        hold(vm, 226.0)
        assertEquals("Example jug", shown(vm)?.chip)
        vm.deleteContainer(vm.ui.value.containers.single { it.name == "Example jug" }.id)
        settle(vm)
        assertNull(vm.live.value.cupVessel.containerId)
        assertNull(shown(vm))
        assertEquals(listOf("Example glass"), vm.ui.value.containers.map { it.name })
    }

    @Test
    fun `two that match offer the other, and none that match asks`() {
        val vm = withGlass()
        assertNull(vm.saveContainer(null, jug.copy(name = "Example mug", emptyG = 351f)))
        settle(vm)
        hold(vm, 0.0)
        hold(vm, 350.2)
        assertEquals("Example glass · or Example mug?", shown(vm)?.chip)
        val mug = vm.ui.value.containers.single { it.name == "Example mug" }.id
        assertEquals(listOf(mug), vm.live.value.cupVessel.others)
        vm.pickContainer(ScaleRole.Cup, mug)
        settle(vm)
        assertEquals("Example mug", shown(vm)?.chip)
    }

    @Test
    fun `a pick by hand, and no container`() {
        val vm = withGlass()
        hold(vm, 0.0)
        hold(vm, 500.0)
        assertEquals("Which container?", shown(vm)?.chip)
        vm.pickContainer(ScaleRole.Cup, vm.ui.value.containers.single().id)
        settle(vm)
        hold(vm, 500.0)
        assertEquals("Example glass", shown(vm)?.chip)
        assertEquals("150.0", shown(vm)?.number)
        vm.pickContainer(ScaleRole.Cup, null)
        settle(vm)
        assertNull(shown(vm))
    }

    @Test
    fun `a link that drops keeps the vessel, and a disconnect drops it`() {
        val vm = withGlass()
        hold(vm, 0.0)
        hold(vm, 350.0)
        VmHarness.scaleController(vm).syncVessels()
        settle(vm)
        assertEquals("Example glass", shown(vm)?.chip, "the core still has it")
        VmHarness.bridge(vm).disconnectScale()
        VmHarness.scaleController(vm).syncVessels()
        settle(vm)
        assertEquals(VesselView.NONE, vm.live.value.cupVessel)
        assertNull(shown(vm))
    }

    @Test
    fun `what can't be saved says why, and an edit keeps the container's id`() {
        val vm = withGlass()
        val id = vm.ui.value.containers.single().id
        assertNotNull(vm.saveContainer(null, glass.copy(name = " ")), "no name")
        assertNotNull(vm.saveContainer(id, glass.copy(emptyG = 0f)), "no weight")
        assertEquals(listOf("Example glass"), vm.ui.value.containers.map { it.name })
        assertNull(vm.saveContainer(id, glass.copy(name = "Example tall glass", capacityG = 300f)))
        val edited = vm.ui.value.containers.single()
        assertEquals(id, edited.id)
        assertEquals("Example tall glass", edited.name)
        assertEquals(300f, edited.capacityG)
    }

    @Test
    fun `containers survive a restart, a backup and a restore, and a deleted one stays deleted`() {
        val first = withGlass()
        assertNull(first.saveContainer(null, jug))
        VmHarness.idleUntil("the rows") { VmHarness.library(first).rowsReady }
        val withBoth = assertNotNull(VmHarness.backupBytes(first), "said ${first.ui.value.userMessages}")
        val jugId = first.ui.value.containers.single { it.name == "Example jug" }.id
        first.deleteContainer(jugId)
        settle(first)
        VmHarness.end(store)
        VmHarness.settleEnded()

        store = ViewModelStore()
        val second = build()
        assertEquals(listOf("Example glass"), second.ui.value.containers.map { it.name }, "reloaded")
        VmHarness.restore(second, withBoth)
        assertEquals(listOf("Example glass"), second.ui.value.containers.map { it.name }, "the older backup doesn't bring it back")

        VmHarness.onMain("the erase") { second.eraseAll().join() }
        assertEquals(emptyList(), second.ui.value.containers.map { it.name })
        VmHarness.end(store)
        VmHarness.settleEnded()

        // An erased device has no tombstones either: the backup brings both.
        store = ViewModelStore()
        val third = build()
        assertEquals(emptyList(), third.ui.value.containers.map { it.name }, "erased from disk too")
        VmHarness.restore(third, withBoth)
        assertEquals(setOf("Example glass", "Example jug"), third.ui.value.containers.map { it.name }.toSet())
    }
}
