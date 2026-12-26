package coffee.crema.ui

import coffee.crema.ble.BleScanner
import coffee.crema.ble.BleSessionRecorder
import coffee.crema.ble.FakeThermometer
import coffee.crema.ble.FakeThermometer.Companion.DECENT
import coffee.crema.ble.FakeThermometer.Companion.DECENT_2
import coffee.crema.ble.FakeThermometer.Companion.MEATER
import coffee.crema.ble.ReconnectTrigger
import coffee.crema.ble.ThermometerBleManager
import coffee.crema.core.CremaBridge
import coffee.crema.core.Event
import coffee.crema.core.MilkProbeView
import coffee.crema.core.ProbeSource
import java.util.UUID
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.serialization.json.Json
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * The thermometer's manager and controller (#853) over scripted thermometers
 * ([FakeThermometer]) and the real core: connect like the grinder, one at a
 * time, the core's deadlines answered with a new link, the remembered one at
 * launch, the flash pause, and no connection on a remote.
 */
class ThermometerControllerTest {
    private val dispatcher = StandardTestDispatcher()
    private val scope = CoroutineScope(SupervisorJob() + dispatcher)
    private val ui = MutableStateFlow(MainUiState())
    private val log = CopyOnWriteArrayList<String>()
    private val saves = AtomicInteger()
    private val views = CopyOnWriteArrayList<MilkProbeView>()
    private val ready = CopyOnWriteArrayList<String>()
    private val fake = FakeThermometer()
    private val bridge = CremaBridge()
    private lateinit var lane: CoreLane
    private lateinit var manager: ThermometerBleManager

    @AfterTest
    fun tearDown() {
        scope.cancel()
    }

    private fun controller(transport: FakeThermometer = fake, recorder: BleSessionRecorder? = null): ThermometerController {
        lane = CoreLane(
            scope = scope,
            currentLinks = { testLinks() },
            json = Json { ignoreUnknownKeys = true },
            log = { log += it },
            writeDe1 = { _, _, _, _, _, _ -> false },
            writeScale = {},
            writeGrinder = { false },
            profileWriteFailed = { "{}" },
            dispatcher = dispatcher,
        )
        lane.on<Event.MilkProbe> { views += it.content.view }
        manager = ThermometerBleManager(
            transport = transport,
            bridge = bridge,
            recorder = recorder,
            onCoreOutput = lane::deliver,
            onStatus = { log += it },
            nowMs = { transport.clock.get() },
            dispatcher = dispatcher,
        )
        val c = ThermometerController(
            scope = scope,
            lane = lane,
            manager = manager,
            bleScanner = BleScanner(transport, { log += it }, dispatcher),
            transport = transport,
            uiState = { ui.value },
            updateUi = { t -> ui.update(t) },
            appendLog = { log += it },
            persistPrefs = { saves.incrementAndGet() },
            nowMs = { transport.clock.get() },
            scanTimeoutMs = 10_000,
        )
        lane.on<Event.ThermometerReady> { ready += it.content.info.name }
        c.start()
        return c
    }

    private fun until(what: String, timeoutMs: Long = 60_000, ok: () -> Boolean) {
        val s = dispatcher.scheduler
        val end = s.currentTime + timeoutMs
        s.runCurrent()
        while (!ok()) {
            check(s.currentTime < end) { "timed out waiting for $what: ${ui.value.thermometer}, $log" }
            s.advanceTimeBy(10)
            s.runCurrent()
        }
    }

    private fun pass(ms: Long) {
        dispatcher.scheduler.advanceTimeBy(ms)
        dispatcher.scheduler.runCurrent()
    }

    private fun remembered(h: FakeThermometer.Handle = DECENT) =
        ui.update { it.copy(rememberedThermometerAddress = h.address, rememberedThermometerName = h.name) }

    private fun linked() = manager.state.value == ThermometerBleManager.State.READY

    /** [ms] later, the core's clock ticks. */
    private fun tickAfter(ms: Long) {
        lane.deliver(bridge.onTick(fake.clock.addAndGet(ms).toULong()))
        dispatcher.scheduler.runCurrent()
    }

    @Test
    fun `a scan connects a Decent Temp, its readings reach the core, and it is remembered`() {
        val c = controller()
        fake.advertising += DECENT
        c.connect()
        until("the link") { linked() }
        assertNull(ui.value.rememberedThermometerAddress, "not until it answers")
        fake.reads(21.5)
        until("the reading") { views.any { it.milkC == 21.5f } }
        assertEquals(ProbeSource.DecentTemp, views.last().source)
        until("remembered") { ui.value.rememberedThermometerAddress == DECENT.address }
        assertEquals(DECENT.name, ui.value.rememberedThermometerName)
        assertEquals("Decent Temp", ui.value.thermometer.name)
        assertEquals(1, saves.get())
        assertEquals(listOf(UUID.fromString(FakeThermometer.DECENT_NOTIFY)), fake.enabled.toList(), "one subscription")
        assertTrue(fake.writes.isEmpty(), "nothing is written to it")
        assertTrue(log.none { DECENT.address in it || DECENT.name in it }, "$log")
    }

    @Test
    fun `a MEATER's battery is read and followed, and a battery that fails costs only itself`() {
        val c = controller()
        fake.advertising += MEATER
        c.connect()
        until("the link") { linked() }
        fake.reads(30.0, MEATER)
        until("the battery") { views.any { it.batteryPct == 80.toUByte() && it.milkC == 30f } }
        until("both subscribed") { fake.enabled.size == 2 }
        assertEquals(UUID.fromString(FakeThermometer.MEATER_BATTERY), fake.enabled.last())
        c.disconnect()

        fake.battery = null
        fake.enabled.clear()
        views.clear()
        c.connect()
        until("the link") { linked() }
        fake.reads(31.0, MEATER)
        until("the reading") { views.any { it.milkC == 31f } }
        assertNull(views.last().batteryPct)
        assertTrue(linked())
    }

    @Test
    fun `a look-alike without the service is refused and not retried`() {
        val odd = FakeThermometer(services = mapOf(DECENT.address to listOf("0000ffff-0000-1000-8000-00805f9b34fb")))
        val c = controller(odd)
        odd.advertising += DECENT
        c.connect()
        until("the refusal") { manager.isUserDisconnected }
        pass(120_000)
        assertEquals(1, odd.connects.size)
        assertTrue(odd.enabled.isEmpty())
        assertTrue(log.any { ThermometerBleManager.MISMATCH_MESSAGE in it }, "$log")
        assertEquals(ThermometerProblem.WrongDevice, ui.value.thermometer.problem)
        assertNull(ui.value.rememberedThermometerAddress)
    }

    /** milk-probes spec §3.1: the core hears of the drop at once, not after
     *  its 5 s silence deadline, so a running stop disarms. */
    @Test
    fun `a dropped link leaves the core at once and comes back with a new driver`() {
        val c = controller()
        remembered()
        c.hydrate()
        until("the link") { linked() }
        fake.reads(40.0)
        until("the reading") { views.lastOrNull()?.milkC == 40f }
        views.clear()
        fake.drop()
        dispatcher.scheduler.runCurrent()
        assertNull(views.last().milkC, "gone with the link")
        until("the second link") { fake.connects.size == 2 && linked() }
        fake.reads(41.0)
        until("the next reading") { views.last().milkC == 41f }
        assertEquals(2, ready.size, "ready again: a new driver")
    }

    @Test
    fun `silence drops the link and it reconnects`() {
        val c = controller()
        remembered()
        c.hydrate()
        until("the link") { linked() }
        fake.reads(40.0)
        until("the reading") { ready.size == 1 }
        tickAfter(4_000)
        assertTrue(linked(), "control: not yet")
        tickAfter(1_100)
        until("the reconnect") { fake.connects.size == 2 && linked() }
        assertFalse(manager.isUserDisconnected)
    }

    /** The grinder's rule: one that never answered isn't chased. */
    @Test
    fun `one that never sends a reading is given up`() {
        val c = controller()
        fake.advertising += DECENT
        c.connect()
        until("the link") { linked() }
        tickAfter(5_100)
        until("given up") { manager.isUserDisconnected }
        pass(120_000)
        assertEquals(1, fake.connects.size)
        assertNull(ui.value.rememberedThermometerAddress)
        assertEquals(ThermometerProblem.NoAnswer, ui.value.thermometer.problem)
        // Asked again, or dropped: the old reason goes.
        c.connect()
        assertNull(ui.value.thermometer.problem)
    }

    @Test
    fun `one that answered before gets three silent links`() {
        val c = controller()
        remembered()
        c.hydrate()
        until("the link") { linked() }
        fake.reads(40.0)
        until("the reading") { ready.size == 1 }
        fake.drop()
        for (n in 2..4) {
            until("link $n") { fake.connects.size == n && linked() }
            assertFalse(manager.isUserDisconnected, "link $n")
            assertTrue(linked() || ui.value.thermometer.reconnecting, "link $n")
            tickAfter(5_100)
        }
        until("given up") { manager.isUserDisconnected }
        assertEquals(DECENT.address, ui.value.rememberedThermometerAddress, "still remembered for the next launch")
        pass(10)
        assertEquals(ThermometerUi(ThermometerBleManager.State.DISCONNECTED, "Decent Temp", problem = ThermometerProblem.NoData), ui.value.thermometer)
    }

    /** Owner decision P9, spec §3.1: one BLE thermometer at a time. A late
     *  reading of the old one never counts as the new one's. */
    @Test
    fun `connecting another replaces the first`() {
        val c = controller()
        remembered()
        c.hydrate()
        until("the link") { linked() }
        fake.reads(60.0)
        until("the reading") { views.lastOrNull()?.milkC == 60f }
        // The same model, so the core would take the old one's bytes.
        fake.advertising += DECENT_2
        c.connect()
        until("the second link") { linked() && manager.connectedAddress == DECENT_2.address }
        until("the first dropped") { DECENT.address in fake.disconnects }
        views.clear()
        fake.reads(70.0, DECENT)
        pass(100)
        assertTrue(views.none { it.milkC != null }, "$views")
        fake.reads(5.0, DECENT_2)
        until("the new one's reading") { views.lastOrNull()?.milkC == 5f }
        until("remembered") { ui.value.rememberedThermometerAddress == DECENT_2.address }
    }

    /** #1095: the core's word on the first, still queued as another replaces
     *  it, leaves the new link alone. */
    @Test
    fun `a replaced thermometer's dead link drops nothing`() {
        val c = controller()
        remembered()
        c.hydrate()
        until("the link") { linked() }
        fake.reads(40.0)
        until("the reading") { ready.size == 1 }
        val dead = bridge.onTick(fake.clock.addAndGet(5_100).toULong())
        assertTrue("ThermometerLinkDead" in dead, "control: $dead")
        fake.advertising += DECENT_2
        c.connect()
        until("the second link") { linked() && manager.connectedAddress == DECENT_2.address }
        lane.deliver(dead)
        pass(5_000)
        assertTrue(linked())
        assertFalse(DECENT_2.address in fake.disconnects)
    }

    /** #1095: the old link dropping during a scan for another moves the state
     *  on; the scan still ends at its timeout. */
    @Test
    fun `a scan for another ends at its timeout though the old link dropped`() {
        val c = controller()
        remembered()
        c.hydrate()
        until("the link") { linked() }
        c.connect()
        pass(1_000)
        fake.drop()
        pass(10_000)
        assertTrue(log.any { it == "No milk thermometer found" }, "$log")
        assertEquals(ThermometerProblem.NotFound, ui.value.thermometer.problem)
        fake.advertising += DECENT_2
        pass(60_000)
        assertFalse(DECENT_2.address in fake.connects)
    }

    @Test
    fun `a scan finds another though the old link dropped meanwhile`() {
        val c = controller()
        remembered()
        c.hydrate()
        until("the link") { linked() }
        c.connect()
        fake.drop()
        pass(1_000)
        fake.advertising += DECENT_2
        until("the other") { linked() && manager.connectedAddress == DECENT_2.address }
    }

    @Test
    fun `nothing connects at launch unless one is remembered`() {
        val c = controller()
        fake.advertising += DECENT
        c.hydrate()
        pass(60_000)
        assertTrue(fake.connects.isEmpty())
        assertEquals(ThermometerBleManager.State.IDLE, manager.state.value)
    }

    /** With no handle for the address, launch scans, and takes only its own. */
    @Test
    fun `the remembered one's scan takes no other`() {
        fake.resolvesByAddress = false
        val c = controller()
        remembered(MEATER)
        fake.advertising += DECENT
        c.hydrate()
        pass(1_000)
        assertTrue(fake.connects.isEmpty(), "${fake.connects}")
        until("the scan gives up") { manager.state.value == ThermometerBleManager.State.DISCONNECTED }
        fake.advertising += MEATER
        c.kickReconnect(ReconnectTrigger.FOREGROUND)
        until("its own") { linked() }
        assertEquals(listOf(MEATER.address), fake.connects.toList())
    }

    @Test
    fun `forget stops it connecting by itself`() {
        val c = controller()
        remembered()
        c.hydrate()
        until("the link") { linked() }
        c.forget()
        assertNull(ui.value.rememberedThermometerAddress)
        assertNull(ui.value.rememberedThermometerName)
        assertEquals(1, saves.get())
        c.kickReconnect(ReconnectTrigger.FOREGROUND)
        c.hydrate()
        pass(60_000)
        assertEquals(1, fake.connects.size)
    }

    @Test
    fun `a firmware flash pauses it and brings it back`() {
        val c = controller()
        remembered()
        c.hydrate()
        until("the link") { linked() }
        c.onFirmwareFlash(true)
        pass(60_000)
        assertEquals(1, fake.connects.size)
        assertTrue(DECENT.address in fake.disconnects)
        c.kickReconnect(ReconnectTrigger.FOREGROUND)
        c.connect()
        pass(60_000)
        assertEquals(1, fake.connects.size, "held")
        c.onFirmwareFlash(false)
        until("back") { fake.connects.size == 2 && linked() }
    }

    /** #854's review: Disconnect or Forget while the connect is still out. */
    @Test
    fun `ending it during a pending connect leaves no link and remembers nothing`() {
        for (end in listOf(ThermometerController::disconnect, ThermometerController::forget)) {
            val t = FakeThermometer()
            val c = controller(t)
            t.advertising += DECENT
            val gate = kotlinx.coroutines.CompletableDeferred<Unit>()
            t.connectGate = gate
            c.connect()
            until("the connect out") { t.connects.size == 1 }
            end(c)
            gate.complete(Unit)
            t.reads(20.0)
            pass(120_000)
            assertEquals(1, t.connects.size)
            assertEquals(ThermometerBleManager.State.DISCONNECTED, manager.state.value)
            assertTrue(t.enabled.isEmpty())
            assertTrue(DECENT.address in t.disconnects)
            assertNull(ui.value.rememberedThermometerAddress)
        }
    }

    /** A reading still on its way to the app when the user forgets it. */
    @Test
    fun `a late first reading never brings a forgotten one back`() {
        val c = controller()
        fake.advertising += DECENT
        c.connect()
        until("the link") { linked() }
        c.forget()
        // The core's answer to a reading from just before the Forget.
        val ready = """{"events":[{"type":"ThermometerReady","content":{"info":{"model":"decent-temp","name":"Decent Temp"}}}],"commands":[]}"""
        lane.deliver(ready)
        pass(60_000)
        assertTrue("Thermometer ready: Decent Temp" in log, "control: it landed")
        assertNull(ui.value.rememberedThermometerAddress)
        // Nor does it pass for the next one's, before that one has answered.
        fake.advertising.clear()
        fake.advertising += MEATER
        c.connect()
        until("the next link") { linked() }
        lane.deliver(ready)
        pass(100)
        assertNull(ui.value.rememberedThermometerAddress)
    }

    /** Forget lands while the collector already handles the next reading, with
     *  the core's answer to the first one still on its way. */
    @Test
    fun `a Forget between a reading's arrival and its bookkeeping sticks`() {
        val c = controller()
        fake.advertising += DECENT
        c.connect()
        until("the link") { linked() }
        var forgot = false
        fake.reads(20.0)
        fake.reads(20.5)
        var seen = 0
        fake.onDelivered = {
            // The collector has the second reading and looks at its device.
            if (++seen == 2) DECENT.onNextAddressRead = { c.forget(); forgot = true }
        }
        pass(60_000)
        assertTrue(forgot, "control: it ran in the collector")
        assertTrue("Thermometer ready: Decent Temp" in log, "control: the first reading counted")
        assertNull(manager.answering)
        assertNull(ui.value.rememberedThermometerAddress)
    }

    @Test
    fun `one ended during a firmware flash stays off after it`() {
        val c = controller()
        remembered()
        c.hydrate()
        until("the link") { linked() }
        c.onFirmwareFlash(true)
        c.forget()
        fake.advertising += DECENT
        c.onFirmwareFlash(false)
        pass(60_000)
        assertEquals(1, fake.connects.size)
    }

    /** A DE1 disconnect resets the core; the thermometer's link and driver live on. */
    @Test
    fun `a core reset keeps the thermometer reading`() {
        val c = controller()
        remembered()
        c.hydrate()
        until("the link") { linked() }
        fake.reads(40.0)
        until("the reading") { views.lastOrNull()?.milkC == 40f }
        lane.deliver(bridge.reset())
        fake.reads(41.0)
        until("the next reading") { views.last().milkC == 41f }
        assertEquals(1, fake.connects.size)
        // Its deadlines live on too.
        tickAfter(5_100)
        until("silence still noticed") { fake.connects.size == 2 && linked() }
    }

    @Test
    fun `closing the session ends the link, the scan and every retry`() {
        val c = controller()
        remembered()
        c.hydrate()
        until("the link") { linked() }
        fake.reads(40.0)
        until("the reading") { views.lastOrNull()?.milkC == 40f }
        c.close()
        dispatcher.scheduler.runCurrent()
        assertNull(views.last().milkC, "gone from the core")
        assertEquals(listOf(DECENT.address), fake.disconnects.toList(), "the transport is told")
        views.clear()
        fake.reads(50.0)
        fake.advertising += DECENT
        c.kickReconnect(ReconnectTrigger.FOREGROUND)
        c.connect()
        pass(120_000)
        assertEquals(1, fake.connects.size)
        assertTrue(views.isEmpty(), "$views")
    }

    /** Spec §3.1: the hub owns the probe and the stop. */
    @Test
    fun `a remote never connects one, and it comes back when the role ends`() {
        val c = controller()
        remembered()
        c.hydrate()
        until("the link") { linked() }
        c.onRoleSwitch()
        ui.update { it.copy(multiDevice = it.multiDevice.copy(proxyRole = "secondary")) }
        c.onRoleApplied()
        fake.advertising += DECENT
        c.connect()
        c.hydrate()
        c.kickReconnect(ReconnectTrigger.FOREGROUND)
        pass(60_000)
        assertEquals(1, fake.connects.size)
        assertFalse(linked())
        // Leaving the remote role.
        c.onRoleSwitch()
        ui.update { it.copy(multiDevice = it.multiDevice.copy(proxyRole = "normal")) }
        c.onRoleApplied()
        until("back") { fake.connects.size == 2 && linked() }
    }

    @Test
    fun `one the user disconnected stays off through a role switch`() {
        val c = controller()
        remembered()
        c.hydrate()
        until("the link") { linked() }
        c.disconnect()
        c.onRoleSwitch()
        c.onRoleApplied()
        c.kickReconnect(ReconnectTrigger.FOREGROUND)
        pass(60_000)
        assertEquals(1, fake.connects.size)
    }

    /** The capture names the sources as the core's does, so a capture replays. */
    @Test
    fun `a capture holds the readings under the core's names`() {
        val dir = kotlin.io.path.createTempDirectory("thermo-capture").toFile()
        try {
            val context = object : android.content.ContextWrapper(null) {
                override fun getExternalFilesDir(type: String?): java.io.File = dir
            }
            val c = controller(recorder = BleSessionRecorder(context))
            fake.advertising += MEATER
            c.connect()
            until("the link") { linked() }
            fake.reads(30.0, MEATER)
            until("the battery") { views.any { it.batteryPct != null && it.milkC == 30f } }
            c.disconnect() // the last device: the file closes
            val text = java.io.File(dir, "captures").listFiles().orEmpty().single().readText()
            val srcs = text.lines().filter { it.isNotBlank() }
                .map { (Json.parseToJsonElement(it) as kotlinx.serialization.json.JsonObject)["src"].toString().trim('"') }
            assertEquals(setOf("THERMOMETER", "THERMOMETER_BATTERY"), srcs.toSet())
            assertFalse(MEATER.address in text)
        } finally {
            dir.deleteRecursively()
        }
    }
}
