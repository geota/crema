package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import coffee.crema.core.CoffeeButton
import coffee.crema.core.Command
import coffee.crema.core.CoreOutput
import coffee.crema.core.NotificationSource
import coffee.crema.core.WriteTarget
import kotlinx.coroutines.runBlocking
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

    private fun state(vm: MainViewModel, code: Int) {
        VmHarness.linkState(vm, code)
        deliver(vm, report(vm, code))
    }

    /** The core's 1 s tick. */
    private fun tick(vm: MainViewModel) = deliver(vm, VmHarness.bridge(vm).onTick(now()))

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

    /** The BLE manager notes a report before the core reads it. */
    @Test
    fun `a Wake is not written once the link knows the DE1 runs, the core still on Sleep`() {
        for (running in listOf(ESPRESSO, STEAM)) {
            val vm = build()
            ahead = { VmHarness.linkState(vm, running) }
            vm.wake()
            settle(vm)
            tick(vm)
            assertEquals(emptyList(), written.toList(), "state $running")
        }
    }

    @Test
    fun `a Wake on a link that has not reported yet goes out once it has`() {
        val vm = build()
        VmHarness.linkState(vm, null)
        vm.wake()
        settle(vm)
        assertEquals(emptyList(), written.toList())
        VmHarness.linkState(vm, SLEEP)
        tick(vm)
        assertEquals(listOf("$IDLE"), written.toList())
    }

    /** Steam tapped from Sleep during an upload waits for it: a Wake after
     *  it, here or from a remote, adds nothing and cancels nothing. */
    private fun aWakeLeavesAHeldStartAlone(wake: (MainViewModel) -> Unit) {
        val vm = build()
        val bridge = VmHarness.bridge(vm)
        // An upload starts on an awake DE1, which then goes to sleep under it.
        state(vm, IDLE)
        bridge.onNotification(NotificationSource.DE1_MMR_READ, ByteArray(20).also { it[1] = 0x80.toByte(); it[3] = 0x0C; it[4] = 1 }, now())
        bridge.connectSweep("{}", now())
        val upload = coreJson.decodeFromString(CoreOutput.serializer(), bridge.uploadWire(WIRE, now()))
        VmHarness.advance(DESIRED_SETTLE_MS.toLong())
        state(vm, SLEEP)
        written.clear()
        assertTrue(bridge.profileUploadInProgress())
        vm.steam()
        settle(vm)
        assertEquals(emptyList(), written.toList(), "held")
        wake(vm)
        settle(vm)
        val id = startedUploadId(upload.events)!!
        for (w in upload.commands.filterIsInstance<Command.WriteCharacteristic>()) {
            val source = coffee.crema.ble.profileWriteAckSource(w.content.target) ?: continue
            bridge.onProfileWriteAck(source, w.content.data.map { it.toByte() }.toByteArray(), now(), id)
        }
        VmHarness.advance(600)
        tick(vm)
        assertEquals(listOf("$IDLE", "$STEAM"), written.toList())
    }

    @Test
    fun `a Wake tapped here leaves a held start alone`() = aWakeLeavesAHeldStartAlone { it.wake() }

    @Test
    fun `a remote's Wake leaves a held start alone`() = aWakeLeavesAHeldStartAlone { vm ->
        runBlocking { VmHarness.proxyController(vm).handleRelayedControl("wake", "", "phone", "Phone") }
    }

    @Test
    fun `a Wake that runs out says so`() {
        val vm = build()
        vm.wake()
        settle(vm)
        VmHarness.advance(60_500)
        tick(vm)
        assertTrue(vm.ui.value.userMessages.any { it == "The DE1 didn’t wake. Try again." }, "${vm.ui.value.userMessages}")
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
        const val WIRE = """{"id":"","title":"Test","notes":"","steps":[
            {"name":"a","pump":"pressure","target":9.0,"temperature_c":92.0,"temp_sensor":"coffee","transition":"fast",
             "duration_seconds":20.0,"exit":null,"volume_limit_ml":0,"limiter":null,"weight":null}],
            "preinfuse_step_count":1,"minimum_pressure":0.0,"maximum_flow":6.0,"max_total_volume_ml":0,"target_weight":0.0,
            "dose":0.0,"author":"","beverage_type":"espresso","tank_temperature":0.0,"version":"2"}"""
        const val SLEEP = 0
        const val IDLE = 2
        const val ESPRESSO = 4
        const val STEAM = 5
    }
}
