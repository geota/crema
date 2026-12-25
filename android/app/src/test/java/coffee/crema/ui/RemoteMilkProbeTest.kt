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
import kotlin.test.assertTrue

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

    /** The hub asked; nothing here changes its answer, or this device's own (#857). */
    @Test
    fun `a remote asks nothing, changes nothing and gives no cue`() {
        val vm = fixture.start()
        fixture.push(RemoteFixture.S.copy(milkProbe = warming))
        assertEquals(false to true, vm.ui.value.run { probeAsks to probeAllowed })
        val cues = java.util.concurrent.CopyOnWriteArrayList<String>()
        VmHarness.guidedBrew(vm).onCueForTest = { cues += it }
        vm.milkStop.allow(true)
        vm.milkStop.stopAt(50f)
        VmHarness.deliverCoreOutput(vm, """{"events":[{"type":"MilkProbe","content":{"view":{"status":"StopNow","path":"ObserveOnly","firmwarePending":false}}}],"commands":[]}""")
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
        assertEquals(coffee.crema.settings.MilkStopAnswer(), VmHarness.ownState(vm).milkStop.answer)
        assertTrue(cues.isEmpty())
    }

    /** Both frames share the hub's counter: an older snapshot never undoes a newer update. */
    @Test
    fun `an older reading never replaces a newer one`() {
        val m = coffee.crema.settings.MirroredSettings().milkProbeApplied(coffee.crema.settings.MilkProbeUpdate(9, warming.copy(milkC = 50f)))
        assertEquals(50f, m.milkProbeApplied(coffee.crema.settings.MilkProbeUpdate(8, warming)).milkProbe?.milkC)
        assertEquals(42f, m.milkProbeApplied(coffee.crema.settings.MilkProbeUpdate(10, warming)).milkProbe?.milkC)
    }

    // ── No probe stops a steam until the Alpha opt-in (#857) ──────────────

    private fun out(raw: String) = coreJson.decodeFromString(coffee.crema.core.CoreOutput.serializer(), raw)

    /** A register's reply: 4 bytes, the address, the value (LE). */
    private fun register(address: Int, value: Int) = ByteArray(20).also {
        it[0] = 4
        for (i in 0..2) it[1 + i] = (address shr (16 - 8 * i)).toByte()
        for (i in 0..3) it[4 + i] = (value shr (8 * i)).toByte()
    }

    /**
     * Steam with the milk going from 5 to 75 °C: on a DE1 with a Decent Temp,
     * or a Bengle with its wired probe; with [recipe], for the Steam step of
     * an armed recipe, by milk, that finishes at 60 °C. Returns the stops sent, and the
     * Bengle's milk targets written.
     */
    private fun steam(bridge: coffee.crema.core.CremaBridge, bengle: Boolean, recipe: Boolean, route: Boolean = false): Pair<Int, List<Int>> {
        val commands = mutableListOf<coffee.crema.core.Command>()
        fun feed(source: coffee.crema.core.NotificationSource, data: ByteArray, atMs: Int) {
            commands += out(bridge.onNotification(source, data, atMs.toULong())).commands
        }
        fun milk(c: Double, atMs: Int) {
            val raw = kotlin.math.round(c * 100).toInt()
            if (bengle) {
                val sample = ByteArray(28).also { it[25] = (raw shr 8).toByte(); it[26] = raw.toByte() }
                feed(coffee.crema.core.NotificationSource.DE1_BENGLE_SAMPLE, sample, atMs)
            } else {
                feed(coffee.crema.core.NotificationSource.THERMOMETER_NOTIFY, byteArrayOf(raw.toByte(), (raw shr 8).toByte()), atMs)
            }
        }
        feed(coffee.crema.core.NotificationSource.DE1_STATE, byteArrayOf(2, 0), 0)
        feed(coffee.crema.core.NotificationSource.DE1_MMR_READ, register(0x80381C, 0), 0) // no group head controller
        feed(coffee.crema.core.NotificationSource.DE1_MMR_READ, register(0x80000C, if (bengle) 128 else 1), 0)
        commands += out(bridge.connectSweep("{}", 0uL)).commands
        if (!bengle) {
            bridge.connectThermometer("AA:BB:CC:DD:EE:31", listOf("0001c155-5f7c-ce0b-3342-a58cf0def2d9"))
            bridge.thermometerSubscribed(0uL)
        }
        if (recipe) {
            bridge.setWallClock(0uL, 100_000uL)
            // The app's core has the history's facts from its route.
            val facts = if (route) "" else """"facts":{"authority":{"generation":1,"epoch":"epoch:example"},"expected":null,"marker":null,"bags":[],"fallbackDoseG":18},"""
            bridge.recipeArmLocalJson(
                """{$facts"at":{"monoMs":0,"wallMs":100000},"recipe":{"v":1,"id":"recipe:example","name":"Example drink","steps":[
                {"id":"s_milk0001","kind":"steam","milkG":200,"steamS":50,"finishC":60},{"id":"s_pour0001","kind":"pour","targetWaterG":50}],
                "createdAt":1,"updatedAt":1},"arm":{},"validation":{}}""",
            )
        }
        for (t in 100..900 step 200) milk(5.0, t)
        // The Bengle reads back what it was last told.
        feed(coffee.crema.core.NotificationSource.DE1_MMR_READ, register(0x8038A8, 0), 950)
        feed(coffee.crema.core.NotificationSource.DE1_STATE, byteArrayOf(5, 7), 1_000)
        for (t in 1_500..36_500 step 500) milk(5.0 + 2 * (t - 1_500) / 1_000.0, t)
        val targets = commands.filterIsInstance<coffee.crema.core.Command.WriteCharacteristic>().map { it.content }
            .filter { it.target == coffee.crema.core.WriteTarget.De1MmrWrite && it.data.subList(1, 4) == listOf<UByte>(0x80u, 0x38u, 0xA8u) }
            .map { it.data[4].toInt() or (it.data[5].toInt() shl 8) }
        return commands.count { it is coffee.crema.core.Command.Stop } to targets
    }

    @Test
    fun `no probe reading stops a steam or sets a Bengle's target`() {
        // Control: with a target the core stops, both ways.
        fun on() = coffee.crema.core.CremaBridge().also { it.setMilkStopTarget(55f) }
        for (recipe in listOf(false, true)) {
            assertEquals(1, steam(on(), bengle = false, recipe).first, "recipe=$recipe")
            assertEquals(if (recipe) 600 else 550, steam(on(), bengle = true, recipe).second.max())
        }
        // The app's, from its launch.
        for ((bengle, recipe) in listOf(false to false, true to false, false to true, true to true)) {
            val own = ViewModelStore()
            try {
                val vm = VmHarness.build(own)
                VmHarness.awaitStartupLoaded(vm)
                VmHarness.drainCoreLane(vm)
                val (stops, targets) = steam(vm.bridgeForTest, bengle, recipe, route = true)
                assertEquals(0, stops, "bengle=$bengle recipe=$recipe")
                assertEquals(if (bengle) setOf(0) else emptySet(), targets.toSet(), "bengle=$bengle recipe=$recipe")
                val view = vm.bridgeForTest.milkProbeViewJson()
                kotlin.test.assertTrue("\"path\":\"Off\"" in view, view)
            } finally {
                VmHarness.end(own)
            }
        }
    }

    /** The hub's wiring (as [RemoteDoseFollowTest] reads the roster): neither
     *  the remembered thermometer nor the thermometers' services are relayed. */
    @Test
    fun `the hub never relays a thermometer`() {
        RemoteFixture.writePrefs(coffee.crema.settings.AppPrefs(thermometerAddress = "AA:BB:CC:DD:EE:31", thermometerName = "Decent Temp 01"))
        val vm = VmHarness.build(store)
        VmHarness.awaitStartupLoaded(vm)
        val proxy = VmHarness.proxyController(vm)
        fun field(name: String) = ProxyController::class.java.declaredFields.single { it.name == name }.apply { isAccessible = true }.get(proxy)
        @Suppress("UNCHECKED_CAST") val device = field("isRelayedDevice") as (String) -> Boolean
        @Suppress("UNCHECKED_CAST") val service = field("isRelayedService") as (java.util.UUID) -> Boolean
        assertEquals(listOf(false, true), listOf(device("aa:bb:cc:dd:ee:31"), device("AA:BB:CC:DD:EE:FF")))
        for (s in listOf("0001c155-5f7c-ce0b-3342-a58cf0def2d9", "a75cc7fc-c956-488f-ac2a-2dbc08b63a04")) {
            assertEquals(false, service(java.util.UUID.fromString(s)), s)
        }
        assertEquals(true, service(coffee.crema.ble.De1Uuids.SERVICE))
    }

    /** Remembered like the grinder: an unrelated save keeps it, and no backup carries it. */
    @Test
    fun `the remembered thermometer is kept on this device only`() {
        RemoteFixture.writePrefs(coffee.crema.settings.AppPrefs(thermometerAddress = "AA:BB:CC:DD:EE:31", thermometerName = "Decent Temp 01"))
        val vm = VmHarness.build(store)
        VmHarness.awaitStartupLoaded(vm)
        assertEquals("AA:BB:CC:DD:EE:31", vm.ui.value.rememberedThermometerAddress)
        vm.setThemeMode("dark")
        vm.setMaxShotDuration(37f) // Something to back up.
        VmHarness.idleUntil("the save") { RemoteFixture.savedPrefs().themeMode == "dark" }
        val saved = RemoteFixture.savedPrefs()
        assertEquals("AA:BB:CC:DD:EE:31" to "Decent Temp 01", saved.thermometerAddress to saved.thermometerName)
        val zip = java.util.zip.ZipInputStream(kotlin.test.assertNotNull(VmHarness.backupBytes(vm)).inputStream())
        generateSequence { zip.nextEntry }.forEach { entry ->
            val text = zip.readBytes().toString(Charsets.UTF_8)
            kotlin.test.assertFalse("AA:BB:CC:DD:EE:31" in text || "Decent Temp 01" in text, entry.name)
        }
        vm.forgetThermometer()
        VmHarness.idleUntil("forgotten") { RemoteFixture.savedPrefs().thermometerAddress == null }
    }
}
