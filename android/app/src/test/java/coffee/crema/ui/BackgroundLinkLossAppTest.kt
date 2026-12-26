package coffee.crema.ui

import android.Manifest
import android.app.Application
import android.bluetooth.BluetoothAdapter
import android.os.Looper
import androidx.lifecycle.ViewModelStore
import coffee.crema.ble.BleScanner
import coffee.crema.ble.De1BleManager
import coffee.crema.ble.MAX_RECONNECT_ATTEMPTS
import coffee.crema.ble.ScaleBleManager
import coffee.crema.ble.SimulatedDevice
import coffee.crema.ble.SimulatedDevice.Companion.NOTIFY
import coffee.crema.ble.SimulatedDevice.Companion.READ
import coffee.crema.ble.SimulatedDevice.Companion.WRITE
import coffee.crema.ble.SimulatedDevice.Companion.WRITE_NO_RESPONSE
import coffee.crema.ble.SimulatedDevice.Companion.uuid16
import coffee.crema.persist.SafeFile
import kotlin.test.assertFalse
import kotlinx.coroutines.Job
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestCoroutineScheduler
import org.junit.After
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.io.File
import java.time.Duration
import java.util.concurrent.CountDownLatch
import kotlin.test.assertEquals
import kotlin.test.assertTrue

/**
 * The everyday way to a silent dead link, on the whole app over Nordic's
 * simulated radio: Crema stays open, a device is off for minutes (the direct
 * tries run out and the background connect waits), it comes on again, and its
 * link later drops for a few seconds. Crema went on showing the DE1 as
 * connected with no data: a shot then wasn't stopped at its volume or saved.
 *
 * Minutes of waiting run on test time: the main looper, the transport, the
 * managers and the simulated devices share one clock ([step]).
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [34])
@OptIn(ExperimentalCoroutinesApi::class)
class BackgroundLinkLossAppTest {
    private val scheduler = TestCoroutineScheduler()
    private val dispatcher = StandardTestDispatcher(scheduler)
    private val devices = CoroutineScope(SupervisorJob() + dispatcher)
    private val store = ViewModelStore()
    private lateinit var vm: MainViewModel
    private lateinit var lane: CoroutineDispatcher

    private val state = uuid16("a00e")
    private val samples = uuid16("a00d")
    private val requests = uuid16("a002")
    private val de1 = SimulatedDevice(
        "CA:FE:00:00:00:01", "DE1", uuid16("a000"),
        listOf("a001", "a002", "a005", "a006", "a009", "a00b", "a00d", "a00e", "a00f", "a010", "a011", "a012")
            .associate { uuid16(it) to setOf(READ, WRITE, NOTIFY) },
    )
    private val weight = uuid16("ff11")
    private val scale = SimulatedDevice(
        "CA:FE:00:00:00:02", "BOOKOO_SC 000001", uuid16("0ffe"),
        mapOf(weight to setOf(NOTIFY), uuid16("ff12") to setOf(WRITE, WRITE_NO_RESPONSE, NOTIFY)),
    )

    /** The machine: ml poured so far, and whether it pours. */
    private var poured = 0.0
    private var pouring = false
    private var headTemp = 0x58
    private var frame = 3

    /** The machine states and the scale commands that reached the devices. */
    private val requested = mutableListOf<Int>()
    private val scaleCommands = mutableListOf<List<Int>>()

    @Before fun openStoreSaves() = SafeFile.openAllForTest()

    @After fun tearDown() {
        releaseLane()
        devices.cancel()
        VmHarness.end(store)
        SimulatedDevice.reset()
    }

    /** Every line the app logged so far (it keeps only the last ones), one
     *  repeated within the same second too. */
    private val logged = mutableListOf<String>()
    private var lastLog = emptyList<String>()
    private var lastStatus = ""

    /** Set while a test keeps the core lane busy. */
    private var laneTurn: CountDownLatch? = null

    private fun holdLane() {
        val turn = CountDownLatch(1)
        val busy = CountDownLatch(1)
        CoroutineScope(lane).launch {
            busy.countDown()
            turn.await()
        }
        busy.await()
        laneTurn = turn
    }

    private fun releaseLane() {
        laneTurn?.countDown()
        laneTurn = null
    }

    /**
     * Everything due now is done, on Main, the devices and the core lane, and
     * what each gave the others. The lane is a real thread: a command it had
     * not made yet when the clock moved went out a step late (CI, 2026-12-26).
     */
    private fun settle() {
        val main = shadowOf(Looper.getMainLooper())
        var rounds = 0
        do {
            check(rounds++ < 1_000) { "work due now never ends" }
            main.idle()
            scheduler.runCurrent()
            if (laneTurn == null) runBlocking(lane) {}
        } while (rounds < 2 || !main.isIdle)
    }

    private fun step(ms: Long) {
        settle() // what the test asked for since the last step
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(ms))
        settle() // before the devices' clock moves too
        scheduler.advanceTimeBy(ms)
        settle()
        val log = VmHarness.log(vm) // the newest first
        val new = log.indices.firstOrNull { n -> lastLog.isNotEmpty() && log.drop(n) == lastLog.take(log.size - n) } ?: log.size
        logged += log.take(new).asReversed()
        lastLog = log
        // The DE1's reconnect lines are its status line, not the log; a step
        // may bring two, the later one is kept.
        vm.ui.value.status.let { if (it != lastStatus) logged += it; lastStatus = it }
    }

    private fun run(ms: Long, stepMs: Long = 20) = repeat((ms / stepMs).toInt()) { step(stepMs) }

    private fun runUntil(what: String, ms: Long, stepMs: Long = 20, done: () -> Boolean) {
        var left = ms
        while (!done()) {
            check(left > 0) { "after $ms ms not yet: $what; DE1 ${vm.ui.value.bleState}, scale ${vm.ui.value.scaleState}\n${logged.toList().takeLast(40).joinToString("\n")}" }
            step(stepMs)
            left -= stepMs
        }
    }

    private fun setState(state: Int, substate: Int) {
        val bytes = byteArrayOf(state.toByte(), substate.toByte())
        de1.characteristic(this.state).setValue(bytes)
        de1.notify(this.state, bytes)
    }

    private fun sample(): ByteArray {
        val t = (scheduler.currentTime / 10).toInt()
        val flow = if (pouring) ML_PER_S * 4096 else 0
        val pressure = if (pouring) 0x90 else 0
        return intArrayOf(
            t shr 8, t, pressure, 0, flow shr 8, flow, headTemp, 0, 0x5C, headTemp, 0, 0x5A, 0, 0x5D, 0, 0x60, 0x40,
            if (pouring) frame else 0, 0x96,
        ).map { it.toByte() }.toByteArray()
    }

    private fun bookoo(): ByteArray {
        val c = (poured * 100).toInt()
        val p = ByteArray(20)
        intArrayOf(0x03, 0x0B, 0, 0, 0, 0, '+'.code, c shr 16, c shr 8, c).forEachIndexed { i, b -> p[i] = b.toByte() }
        p[19] = p.take(19).fold(0) { x, b -> x xor b.toInt() }.toByte()
        return p
    }

    /** Whether the DE1 answers which model it is: without it no profile can
     *  be uploaded, so no shot starts. */
    private var namesItsModel = false

    private fun startDevices() {
        val registers = uuid16("a005")
        devices.launch {
            de1.characteristic(registers).writes.collect { w ->
                val asked = w.value.copyOf(4)
                if (!namesItsModel || !asked.drop(1).toByteArray().contentEquals(MODEL)) return@collect
                de1.notify(registers, asked + byteArrayOf(1) + ByteArray(15))
            }
        }
        de1.characteristic(uuid16("a001")).setValue(ByteArray(18) { 1 })
        de1.characteristic(state).setValue(byteArrayOf(2, 0))
        de1.characteristic(uuid16("a00b")).setValue(byteArrayOf(0, 150.toByte(), 120, 85, 100, 60, 200.toByte(), 0x58, 0))
        devices.launch {
            de1.characteristic(requests).writes.collect {
                requested += it.value[0].toInt()
                if (it.value[0].toInt() == IDLE) {
                    pouring = false
                    setState(IDLE, 0)
                }
            }
        }
        devices.launch { scale.characteristic(uuid16("ff12")).writes.collect { w -> scaleCommands += w.value.map { it.toInt() and 0xFF } } }
        devices.launch {
            while (true) {
                delay(200)
                if (pouring) poured += ML_PER_S * 0.2
                headTemp = 0x50 + (scheduler.currentTime / 200 % 16).toInt()
                de1.notify(samples, sample())
            }
        }
        devices.launch { while (true) { delay(500); de1.notify(uuid16("a011"), byteArrayOf(0x20, 0, 5, 0)) } }
        devices.launch { while (true) { delay(100); scale.notify(weight, bookoo()) } }
    }

    /** The app, with [device] remembered and in reach. */
    private fun open(device: SimulatedDevice, prefs: String) {
        val app = VmHarness.app()
        shadowOf(app).grantPermissions(Manifest.permission.BLUETOOTH_CONNECT, Manifest.permission.BLUETOOTH_SCAN)
        shadowOf(BluetoothAdapter.getDefaultAdapter()).setEnabled(true)
        File(app.filesDir, "prefs.json").writeText(prefs)
        startDevices()
        SimulatedDevice.install(dispatcher, device)
        vm = VmHarness.build(store)
        lane = (MainViewModel::class.java.declaredFields.single { it.type == CoreLane::class.java }
            .apply { isAccessible = true }.get(vm) as CoreLane).dispatcher
        // The managers' waits run on test time too; nothing connects before the
        // main looper first runs.
        for (field in MainViewModel::class.java.declaredFields) {
            if (field.type !in listOf(De1BleManager::class.java, ScaleBleManager::class.java, BleScanner::class.java)) continue
            val manager = field.apply { isAccessible = true }.get(vm)
            manager.javaClass.getDeclaredField("scope").apply { isAccessible = true }
                .run { set(manager, CoroutineScope((get(manager) as CoroutineScope).coroutineContext + dispatcher)) }
        }
        // The load reads on real threads and ends in the connect: on a slow
        // machine the test's clock ran out before it.
        VmHarness.awaitStartupLoaded(vm)
    }

    /** Off until the direct tries have run out, then on: the background
     *  connect links it. */
    private fun offAndOn(device: SimulatedDevice) {
        run(10_000)
        device.leave()
        runUntil("the background connect waits", 600_000, stepMs = 50) { logged.any { "retrying quietly" in it || "attempt $DIRECT_TRIES of" in it } }
        run(60_000, stepMs = 50)
        device.comeBack()
    }

    /** The drop is noticed as it happens, not by the core's watch for a
     *  silent scale some 5 s later. */
    private fun dropFor3Seconds(device: SimulatedDevice, ready: () -> Boolean) {
        device.leave()
        runUntil("the drop is noticed", 2_000) { !ready() }
        run(3_000)
        device.comeBack()
    }

    private fun de1Ready() = vm.ui.value.bleState == De1BleManager.State.READY

    @Test fun `a DE1 back after minutes off, then dropped for 3 s, sends data, stops at volume and saves the shot`() {
        open(de1, """{"de1Address":"${de1.address}"}""")
        runUntil("the DE1 is ready", 40_000) { de1Ready() }
        offAndOn(de1)
        runUntil("the DE1 is ready again", 30_000) { de1Ready() }
        run(5_000)
        dropFor3Seconds(de1) { de1Ready() }
        runUntil("the DE1 is ready after the drop", 30_000) { de1Ready() }
        val before = vm.live.value.headTemp
        runUntil("live data", 5_000) { vm.live.value.headTemp != before }
        run(5_000)

        setState(4, 4)
        run(2_000)
        setState(4, 5)
        pouring = true
        runUntil("the volume stop", 40_000, stepMs = 10) { !pouring }
        assertTrue(poured in 30.0..45.0, "stopped at $poured ml")
        run(20_000)
        // The store writes on IO: no clock moves while it does.
        VmHarness.idleUntil("the shot is saved") { VmHarness.rows(vm).isNotEmpty() }
        assertEquals(1, VmHarness.rows(vm).size)
    }

    @Test fun `a cup scale back after minutes off, then dropped for 3 s, weighs again`() {
        fun weighs() = vm.ui.value.scaleState == ScaleBleManager.State.READY && vm.live.value.scaleWeightG != null
        open(scale, """{"scaleAddress":"${scale.address}","scaleName":"${scale.name}"}""")
        runUntil("the scale weighs", 40_000) { weighs() }
        offAndOn(scale)
        runUntil("the scale weighs again", 30_000) { weighs() }
        run(5_000)
        dropFor3Seconds(scale) { vm.ui.value.scaleState == ScaleBleManager.State.READY }
        runUntil("the scale is ready after the drop", 30_000) { weighs() }
        poured = 12.0
        runUntil("the new weight", 5_000) { (vm.live.value.scaleWeightG ?: 0f) > 11f }
    }

    // A command and its link (owner, 2026-12-25): one the link was lost under
    // is dropped, its retry too.

    private fun openDe1() {
        open(de1, """{"de1Address":"${de1.address}"}""")
        runUntil("the DE1 is ready", 40_000) { de1Ready() }
        run(10_000)
        requested.clear()
    }

    /** This DE1 names no model, so each profile upload waits for it, then
     *  fails: just after that, nothing holds a request back. */
    private fun untilNothingHoldsRequests() {
        logged.clear()
        step(20) // the lines the app still keeps
        val failed = { logged.count { "Profile upload failed: MachineModelUnknown" in it } }
        val before = failed()
        runUntil("an upload fails", 200_000) { failed() > before }
    }

    /** What the person was told is lost. */
    private fun told() = vm.ui.value.userMessages.filter { "lost its connection" in it }

    private fun steamAsTheLinkDrops() {
        de1.leave()
        vm.steam()
        run(100)
        de1.comeBack()
        runUntil("the DE1 is ready after the drop", 30_000) { de1Ready() }
        run(20_000)
        assertTrue(STEAM !in requested, "$requested")
        assertEquals(1, vm.ui.value.userMessages.count { "Steam" in it }, "${vm.ui.value.userMessages}")
    }

    @Test fun `a steam asked for as the DE1's link drops never starts later`() {
        openDe1()
        untilNothingHoldsRequests()
        steamAsTheLinkDrops()
        runUntil("a later steam goes out", 60_000, stepMs = 500) {
            vm.steam()
            STEAM in requested
        }
    }

    @Test fun `a steam held for the profile as the DE1's link drops never starts later`() {
        openDe1()
        steamAsTheLinkDrops()
    }

    @Test fun `reading what the DE1 is ends with its link`() {
        openDe1()
        val session = MainViewModel::class.java.declaredFields.single { it.type == MachineSessionController::class.java }
            .apply { isAccessible = true }.get(vm) as MachineSessionController
        session.readMachineInfo() // the one of the connect may be done
        fun reading() = (MachineSessionController::class.java.getDeclaredField("machineInfoJob").apply { isAccessible = true }.get(session) as Job).isActive
        assertTrue(reading())
        de1.leave()
        runUntil("the drop is noticed", 2_000) { !de1Ready() }
        assertFalse(reading())
    }

    /** Coffee's output is made at the tap and waits for the core lane: the
     *  DE1 drops and is back before its turn. */
    @Test fun `a coffee tapped on a lost link never starts on the next one`() {
        namesItsModel = true
        openDe1()
        run(20_000) // the profile is on the DE1, and its guard is over
        holdLane()
        vm.startShot()
        assertEquals(null, vm.ui.value.shotStartError)
        de1.leave()
        runUntil("the drop is noticed", 2_000) { !de1Ready() }
        de1.comeBack()
        runUntil("the DE1 is ready after the drop", 30_000) { de1Ready() }
        releaseLane()
        run(25_000)
        assertTrue(ESPRESSO !in requested, "$requested")
        assertEquals(1, told().count { "the shot wasn\u2019t sent" in it }, "${vm.ui.value.userMessages}")
        vm.startShot()
        run(1_000)
        assertTrue(ESPRESSO in requested, "$requested; ${logged.takeLast(20)}")
    }

    @Test fun `a tare and a timer start as the scale's link drops never go out later`() {
        fun ready() = vm.ui.value.scaleState == ScaleBleManager.State.READY
        fun taresAndTimers() = scaleCommands.filter { it[1] == 0x0A && it[2] in 1..7 }
        open(scale, """{"scaleAddress":"${scale.address}","scaleName":"${scale.name}"}""")
        runUntil("the scale is ready", 40_000) { ready() }
        run(5_000)
        scaleCommands.clear()
        scale.leave()
        vm.tareScale()
        vm.startScaleTimer()
        run(100)
        scale.comeBack()
        runUntil("the drop is noticed", 5_000) { !ready() }
        runUntil("the scale is ready after the drop", 30_000) { ready() }
        run(20_000)
        assertEquals(emptyList(), taresAndTimers())
        assertEquals(listOf(1, 1), listOf("he tare", "he timer start").map { what -> told().count { what in it } }, "${vm.ui.value.userMessages}")
        vm.tareScale()
        run(1_000)
        assertEquals(1, taresAndTimers().size, "$scaleCommands")
    }

    @Test fun `a stop pressed during a drop goes out if the same shot still runs`() {
        openDe1()
        setState(4, 4)
        run(2_000)
        setState(4, 5)
        pouring = true
        run(3_000)
        requested.clear()
        de1.leave()
        runUntil("the drop is noticed", 2_000) { !de1Ready() }
        vm.stopShot()
        run(500)
        assertEquals(1, told().count { "Stop" in it && "on the machine" in it }, "${vm.ui.value.userMessages}")
        de1.comeBack()
        runUntil("the DE1 is ready after the drop", 30_000) { de1Ready() }
        runUntil("the stop", 2_000) { !pouring }
        assertEquals(IDLE, requested.first())
    }

    /** A link that holds: the owner's rule changes nothing sent on it. */
    @Test fun `a direct and a background link carry the same commands at the same times`() {
        val sent = mutableListOf<Triple<Long, String, String>>()
        for (uuid in listOf("a002", "a006", "a00b", "a00f", "a010", "a011")) devices.launch {
            de1.characteristic(uuid16(uuid)).writes.collect { w ->
                sent += Triple(scheduler.currentTime, uuid, w.value.joinToString(" ") { "%02x".format(it) })
            }
        }
        fun use(steamTempC: Float): List<String> {
            runUntil("the DE1 is ready", 40_000) { de1Ready() }
            untilNothingHoldsRequests()
            val from = scheduler.currentTime
            sent.clear()
            vm.steam()
            run(1_000)
            setState(5, 5)
            run(1_000)
            vm.stopShot()
            vm.setQcSteamTemp(steamTempC)
            run(1_000)
            return sent.map { (at, uuid, bytes) -> "${at - from} $uuid $bytes" }
        }
        open(de1, """{"de1Address":"${de1.address}"}""")
        val direct = use(150f)
        offAndOn(de1)
        val background = use(140f)
        assertEquals(listOf("0 a002 05", "2000 a002 02", "2020 a00b 00 96 0c 50 69 3c c8 5a 00"), direct)
        assertEquals(listOf("0 a002 05", "2000 a002 02", "2020 a00b 00 8c 0c 50 69 3c c8 5a 00"), background)
    }

    private companion object {
        const val STEAM = 5
        const val ESPRESSO = 4

        /** The register that names the machine's model. */
        val MODEL = byteArrayOf(0x80.toByte(), 0, 0x0C)
        const val ML_PER_S = 3
        const val IDLE = 2

        /** The direct tries before the background connect. */
        const val DIRECT_TRIES = MAX_RECONNECT_ATTEMPTS
    }
}
