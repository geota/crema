package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import coffee.crema.core.CoffeeButton
import coffee.crema.core.NotificationSource
import coffee.crema.core.WriteTarget
import org.junit.After
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File
import java.util.concurrent.CopyOnWriteArrayList
import kotlin.test.assertEquals
import kotlin.test.assertTrue

/**
 * A Wake may only ever wake (#1301): every Wake control asks the core's
 * one-way wake, through the view model, down to the DE1 write the BLE layer
 * would make. The transport here admits each write as the BLE queue does,
 * when the test lets it go.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class OneWayWakeVmTest {
    private val store = ViewModelStore()

    @After fun tearDown() = VmHarness.end(store)

    /** What reached the DE1: a requested state, or "Stop" on the urgent lane. */
    private val written = CopyOnWriteArrayList<String>()

    /** Runs as a write leaves the queue, before its admission. */
    private var ahead: () -> Unit = {}

    private fun build(): MainViewModel {
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitStartupLoaded(vm)
        var next: String? = null
        vm.de1WritesForTest = { target, bytes, urgent ->
            next = if (target == WriteTarget.De1RequestedState) (if (urgent) "Stop" else "${bytes[0]}") else null
        }
        vm.de1TransportForTest = { admit ->
            val what = next
            if (what != null) ahead().also { ahead = {} }
            (admit?.invoke() ?: true).also { went -> if (went && what != null) written += what }
        }
        deliver(vm, VmHarness.bridge(vm).idleSleep(idleSleepInputJson(linkInput(true)), now()))
        state(vm, IDLE)
        state(vm, SLEEP)
        written.clear()
        return vm
    }

    private fun now() = android.os.SystemClock.elapsedRealtime().toULong()

    private fun deliver(vm: MainViewModel, raw: String) {
        VmHarness.deliverCoreOutput(vm, raw)
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
    }

    private fun report(vm: MainViewModel, code: Int) =
        VmHarness.bridge(vm).onNotification(NotificationSource.DE1_STATE, byteArrayOf(code.toByte(), 0), now())

    private fun state(vm: MainViewModel, code: Int) = deliver(vm, report(vm, code))

    private fun settle(vm: MainViewModel) {
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
    }

    /** Every Wake in the view model; the power buttons call `wake()` itself. */
    private val controls: Map<String, (MainViewModel) -> Unit> = mapOf(
        "power button" to { it.wake() },
        "Coffee button" to { it.coffeeTap(CoffeeButton.Wake) },
        "scale button's pill" to {
            it.onScaleButtonPillAction(ScaleButtonPill(seq = 1, tone = ScaleButtonPillTone.Refused, title = "The DE1 is asleep", detail = "square button", action = ScaleButtonPillAction.Wake))
        },
    )

    @Test
    fun `every Wake control wakes a sleeping DE1`() {
        for ((name, tap) in controls) {
            val vm = build()
            tap(vm)
            settle(vm)
            assertEquals(listOf("$IDLE"), written.toList(), name)
        }
    }

    @Test
    fun `a Wake is not written once a shot runs, whichever control it came from`() {
        for ((name, tap) in controls) {
            val vm = build()
            // It waited in the BLE queue while someone started a shot at the machine.
            ahead = { report(vm, IDLE); report(vm, ESPRESSO) }
            tap(vm)
            settle(vm)
            assertEquals(emptyList(), written.toList(), name)
        }
    }

    @Test
    fun `a Wake for a running DE1 sends nothing, and Stop still stops`() {
        val vm = build()
        state(vm, IDLE)
        state(vm, ESPRESSO)
        written.clear()
        vm.wake()
        settle(vm)
        assertEquals(emptyList(), written.toList())
        vm.stopShot()
        settle(vm)
        assertEquals("Stop", written.firstOrNull())
    }

    /** The screens' power buttons, the debug panel and the screensaver reach
     *  the DE1's wake only through `wake()`: nothing else asks for Idle. */
    @Test
    fun `only Stop requests Idle`() {
        val root = File("src/main/java/coffee/crema")
        assertTrue(root.isDirectory, root.absolutePath)
        val asks = root.walkTopDown().filter { it.extension == "kt" && it.name != "CremaCoreTypes.kt" }
            .flatMap { f -> f.readLines().filter { "MachineRequest.IDLE" in it }.map { f.name } }.toList()
        assertEquals(listOf("MachineCommand.kt"), asks, "a Wake is MachineCommand.Wake")
    }

    private companion object {
        const val SLEEP = 0
        const val IDLE = 2
        const val ESPRESSO = 4
    }
}
