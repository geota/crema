package coffee.crema.ble

import android.content.ContextWrapper
import coffee.crema.core.CremaBridge
import coffee.crema.core.WriteTarget
import kotlinx.coroutines.async
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.sync.withLock
import kotlin.test.assertFailsWith
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.emptyFlow
import java.util.Collections
import java.util.UUID
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

/**
 * The DE1 manager awaits every subscription in the core's table and a
 * required one that fails fails the connect (core/shell fixes F14, review
 * §2.1-1). Before, the observe flows were merged un-awaited: one failed
 * subscribe was logged, the merge cancelled every other stream, and READY
 * stayed up over a link with dead notifications. Web's connect program
 * already failed on it.
 */
class De1SubscriptionTest {

    private class Handle : BleTransport.DeviceHandle {
        override val name: String? = "DE1"
        override val address: String = "AA:BB:CC:DD:EE:10"
    }

    /** Links up at once; [failing] characteristics refuse their CCCD enable. */
    private class FakeTransport(private val failing: Set<UUID>) : BleTransport {
        val enabled: MutableList<UUID> = Collections.synchronizedList(mutableListOf())
        val tornDown = CountDownLatch(1)
        /** Each enable of `0xA013` waits here first, holding [radio]. */
        @Volatile var bengleGate: kotlinx.coroutines.CompletableDeferred<Unit>? = null
        /** One GATT operation at a time, as the Nordic stack's global mutex has it. */
        private val radio = kotlinx.coroutines.sync.Mutex()
        /** The characteristics observed, in order. */
        val observed: MutableList<UUID> = Collections.synchronizedList(mutableListOf())
        val samples = kotlinx.coroutines.flow.MutableSharedFlow<BleTransport.Notification>(extraBufferCapacity = 16)
        fun drop() { state.value = BleTransport.ConnState.FAILED }
        val requestedWrites = Collections.synchronizedList(mutableListOf<List<Byte>>())
        var failRequested = false
        val settingsWrites = Collections.synchronizedList(mutableListOf<List<Byte>>())
        val mmrWrites = Collections.synchronizedList(mutableListOf<List<Byte>>())
        /** The next write of these bytes fails, once; [failed] then completes. */
        @Volatile var failOnce: List<Byte>? = null
        val failed = kotlinx.coroutines.CompletableDeferred<Unit>()
        /** While set, a read waits on it: a slow read on the link. */
        @Volatile var readGate: kotlinx.coroutines.CompletableDeferred<Unit>? = null
        val readStarted = kotlinx.coroutines.CompletableDeferred<Unit>()
        /** StateInfo's state byte a read returns: Idle. */
        @Volatile var stateByte: Byte = 2
        private val state = MutableStateFlow(BleTransport.ConnState.CONNECTED)
        override fun scan(matches: (name: String) -> Boolean): Flow<BleTransport.ScanMatch> = emptyFlow()
        override suspend fun connect(device: BleTransport.DeviceHandle) {
            state.value = BleTransport.ConnState.CONNECTED
        }
        override suspend fun disconnect(device: BleTransport.DeviceHandle) {
            tornDown.countDown()
        }
        override fun connectionState(device: BleTransport.DeviceHandle): StateFlow<BleTransport.ConnState> = state
        override fun observe(device: BleTransport.DeviceHandle, service: UUID, characteristic: UUID): Flow<BleTransport.Notification> {
            observed += characteristic
            return if (characteristic == De1Uuids.BENGLE_SAMPLE) samples else emptyFlow()
        }
        override suspend fun enableNotifications(device: BleTransport.DeviceHandle, service: UUID, characteristic: UUID) {
            enabled += characteristic
            if (characteristic == De1Uuids.BENGLE_SAMPLE) radio.withLock { bengleGate?.await() }
            if (characteristic in failing) error("CCCD write failed")
        }
        override suspend fun write(device: BleTransport.DeviceHandle, service: UUID, characteristic: UUID, data: ByteArray, withoutResponse: Boolean) {
            if (characteristic == De1Uuids.forWriteTarget(WriteTarget.De1RequestedState)) {
                radio.withLock { requestedWrites += data.toList() }
                if (failRequested) error("state write failed")
            }
            if (characteristic == De1Uuids.forWriteTarget(WriteTarget.De1ShotSettingsWhenIdle)) {
                settingsWrites += data.toList()
            }
            if (characteristic == De1Uuids.forWriteTarget(WriteTarget.De1MmrWrite)) mmrWrites += data.toList()
            if (data.toList() == failOnce) {
                failOnce = null
                failed.complete(Unit)
                error("write failed")
            }
        }
        // StateInfo: Idle, Ready — the required seed read answers.
        override suspend fun read(device: BleTransport.DeviceHandle, service: UUID, characteristic: UUID): ByteArray {
            readGate?.let { readStarted.complete(Unit); it.await() }
            return byteArrayOf(stateByte, 0)
        }
    }

    private fun manager(transport: BleTransport, status: MutableList<String>) = De1BleManager(
        transport = transport,
        bridge = CremaBridge(), // the host build of the core (cargoBuildHostCore)
        recorder = BleSessionRecorder(ContextWrapper(null)),
        onCoreOutput = {},
        onStatus = { status += it },
    )

    private fun awaitState(m: De1BleManager, want: De1BleManager.State, timeoutMs: Long): Boolean {
        val deadline = System.currentTimeMillis() + timeoutMs
        while (System.currentTimeMillis() < deadline) {
            if (m.state.value == want) return true
            Thread.sleep(10)
        }
        return false
    }

    @Test
    fun `both shells subscribe the core's table, required first`() {
        val t = FakeTransport(failing = emptySet())
        val m = manager(t, Collections.synchronizedList(mutableListOf()))
        m.connect(Handle())
        assertTrue(awaitState(m, De1BleManager.State.READY, 5_000), "control: a healthy link reaches READY")
        assertEquals(De1Uuids.SUBSCRIPTIONS.map { UUID.fromString(it.characteristic) }, t.enabled.toList())
        assertEquals(5, De1Uuids.SUBSCRIPTIONS.count { it.required })
        m.close()
    }

    @Test
    fun `scheduled wake guard is checked at transport entry and a failure never retries`() {
        val t = FakeTransport(failing = emptySet())
        val m = manager(t, Collections.synchronizedList(mutableListOf()))
        m.connect(Handle())
        try {
            assertTrue(awaitState(m, De1BleManager.State.READY, 5_000))
            runBlocking {
                assertFalse(m.writeCharacteristic(WriteTarget.De1RequestedState, byteArrayOf(0x13), beforeWrite = { false }))
                assertTrue(t.requestedWrites.isEmpty())
                t.failRequested = true
                assertFailsWith<IllegalStateException> {
                    m.writeCharacteristic(WriteTarget.De1RequestedState, byteArrayOf(0x13), beforeWrite = { true })
                }
                assertEquals(listOf(listOf<Byte>(0x13)), t.requestedWrites.toList())
            }
        } finally { m.close() }
    }

    /** #1095: a guarded write queued behind a slow read is asked at its turn
     *  on the link, not when it was queued: the DE1 left Idle meanwhile, so
     *  the idle-only packet never goes. */
    @Test
    fun `a guarded write behind a slow read is checked at its turn`() {
        val t = FakeTransport(failing = emptySet())
        val m = manager(t, Collections.synchronizedList(mutableListOf()))
        m.connect(Handle())
        try {
            assertTrue(awaitState(m, De1BleManager.State.READY, 5_000))
            val gate = kotlinx.coroutines.CompletableDeferred<Unit>()
            t.readGate = gate
            val idle = java.util.concurrent.atomic.AtomicBoolean(true)
            runBlocking {
                val read = launch(kotlinx.coroutines.Dispatchers.Default) { m.readState() }
                t.readStarted.await()
                val write = async(kotlinx.coroutines.Dispatchers.Default) {
                    m.writeCharacteristic(WriteTarget.De1ShotSettingsWhenIdle, ByteArray(9), beforeWrite = { idle.get() })
                }
                kotlinx.coroutines.delay(200)
                assertTrue(t.settingsWrites.isEmpty(), "waits behind the read")
                idle.set(false) // steam starts while the read is on the link
                t.readGate = null
                gate.complete(Unit)
                read.join()
                assertFalse(write.await(), "held: not Idle at its turn")
                assertTrue(t.settingsWrites.isEmpty())
            }
        } finally { m.close() }
    }

    /** #1102 review 1: a state read returns Steam, and the core lane hasn't
     *  heard it yet when an idle-only write gets its turn: the write is
     *  held on the read's own result, not the lane's stale Idle. */
    @Test
    fun `an idle-only write after a read of Steam is held`() {
        val t = FakeTransport(failing = emptySet())
        val m = manager(t, Collections.synchronizedList(mutableListOf()))
        m.connect(Handle())
        try {
            assertTrue(awaitState(m, De1BleManager.State.READY, 5_000))
            val gate = kotlinx.coroutines.CompletableDeferred<Unit>()
            t.stateByte = 5 // Steam
            t.readGate = gate
            runBlocking {
                val read = launch(kotlinx.coroutines.Dispatchers.Default) { m.readState() }
                t.readStarted.await()
                val write = async(kotlinx.coroutines.Dispatchers.Default) {
                    // The core lane still says Idle.
                    m.writeCharacteristic(WriteTarget.De1ShotSettingsWhenIdle, ByteArray(9), beforeWrite = { true })
                }
                kotlinx.coroutines.delay(200)
                t.readGate = null
                gate.complete(Unit)
                read.join()
                assertFalse(write.await(), "held: the DE1 reported Steam")
                assertTrue(t.settingsWrites.isEmpty())
                // Idle again: it goes.
                t.stateByte = 2
                m.readState()
                assertTrue(m.writeCharacteristic(WriteTarget.De1ShotSettingsWhenIdle, ByteArray(9), beforeWrite = { true }))
                assertEquals(1, t.settingsWrites.size)
            }
        } finally { m.close() }
    }

    private val old = ByteArray(9) { 60 }
    private val new = ByteArray(9) { 32 }

    /** Write [old] to [target]; its first attempt fails, and [meanwhile] runs
     *  before the retry is due. Returns the write's own result. */
    private fun failedWrite(
        target: WriteTarget,
        status: MutableList<String> = Collections.synchronizedList(mutableListOf()),
        meanwhile: suspend kotlinx.coroutines.CoroutineScope.(De1BleManager, FakeTransport) -> Unit,
    ): Pair<Boolean, FakeTransport> {
        val t = FakeTransport(failing = emptySet())
        val m = manager(t, status)
        m.connect(Handle())
        try {
            assertTrue(awaitState(m, De1BleManager.State.READY, 5_000))
            t.failOnce = old.toList()
            return runBlocking {
                val write = async(kotlinx.coroutines.Dispatchers.Default) { m.writeCharacteristic(target, old) }
                t.failed.await()
                meanwhile(m, t)
                write.await() to t
            }
        } finally { m.close() }
    }

    /** #848: the retry of an older settings packet (60 s of steam) landed
     *  after a newer one (32 s), and the core went on showing 32 s. */
    @Test
    fun `a failed settings packet isn't retried after a newer one`() {
        for (newer in listOf(WriteTarget.De1ShotSettingsWhenIdle, WriteTarget.De1ShotSettings)) {
            val status = Collections.synchronizedList(mutableListOf<String>())
            val (written, t) = failedWrite(WriteTarget.De1ShotSettings, status) { m, _ ->
                val guard = if (newer == WriteTarget.De1ShotSettingsWhenIdle) ({ true }) else null
                assertTrue(m.writeCharacteristic(newer, new, beforeWrite = guard))
            }
            assertFalse(written, "the older packet wasn't written")
            assertEquals(listOf(old.toList(), new.toList()), t.settingsWrites.toList(), "$newer is the DE1's last packet")
            assertTrue(status.any { "retry dropped" in it }, "$status")
        }
    }

    /** The newer packet is ahead of the retry in the queue, not yet sent, as the retry comes due. */
    @Test
    fun `a settings retry is checked at its turn on the link`() {
        val (written, t) = failedWrite(WriteTarget.De1ShotSettings) { m, t ->
            val gate = kotlinx.coroutines.CompletableDeferred<Unit>()
            t.readGate = gate
            launch(kotlinx.coroutines.Dispatchers.Default) { m.readState() }
            t.readStarted.await()
            launch(kotlinx.coroutines.Dispatchers.Default) { m.writeCharacteristic(WriteTarget.De1ShotSettings, new) }
            kotlinx.coroutines.delay(1_000) // past the retry's 500 ms
            assertEquals(1, t.settingsWrites.size, "both wait behind the read")
            t.readGate = null
            gate.complete(Unit)
        }
        assertFalse(written)
        assertEquals(listOf(old.toList(), new.toList()), t.settingsWrites.toList())
    }

    @Test
    fun `a failed settings packet is retried when no newer one reached the link`() {
        val (alone, t) = failedWrite(WriteTarget.De1ShotSettings) { _, _ -> }
        assertTrue(alone)
        assertEquals(listOf(old.toList(), old.toList()), t.settingsWrites.toList())
        // A newer idle-only packet that was held (the DE1 left Idle) replaces nothing.
        val (behindHeld, u) = failedWrite(WriteTarget.De1ShotSettings) { m, _ ->
            assertFalse(m.writeCharacteristic(WriteTarget.De1ShotSettingsWhenIdle, new, beforeWrite = { false }))
        }
        assertTrue(behindHeld)
        assertEquals(listOf(old.toList(), old.toList()), u.settingsWrites.toList())
    }

    @Test
    fun `any other failed write is still retried after a newer one`() {
        val (written, t) = failedWrite(WriteTarget.De1MmrWrite) { m, _ ->
            assertTrue(m.writeCharacteristic(WriteTarget.De1MmrWrite, new))
            assertTrue(m.writeCharacteristic(WriteTarget.De1ShotSettings, new))
        }
        assertTrue(written)
        assertEquals(listOf(old.toList(), new.toList(), old.toList()), t.mmrWrites.toList())
    }

    @Test
    fun `a failed required subscription fails the connect instead of sitting READY`() {
        val status = Collections.synchronizedList(mutableListOf<String>())
        val t = FakeTransport(failing = setOf(De1Uuids.SHOT_SAMPLE))
        val m = manager(t, status)
        m.connect(Handle())
        assertTrue(t.tornDown.await(5, TimeUnit.SECONDS), "the link is torn down")
        assertFalse(awaitState(m, De1BleManager.State.READY, 1_000), "never READY")
        assertTrue(status.any { "ShotSample A00D subscribe failed" in it }, status.joinToString("\n"))
        m.close()
    }

    @Test
    fun `a failed best-effort subscription is skipped`() {
        val status = Collections.synchronizedList(mutableListOf<String>())
        val calibration = De1Uuids.SUBSCRIPTIONS.single { !it.required }.characteristic
        val t = FakeTransport(failing = setOf(UUID.fromString(calibration)))
        val m = manager(t, status)
        m.connect(Handle())
        assertTrue(awaitState(m, De1BleManager.State.READY, 5_000))
        assertTrue(status.any { "Calibration A012 subscribe skipped" in it })
        m.close()
    }

    // ── The Bengle's own sample (#853) ────────────────────────────────────

    private val table = De1Uuids.SUBSCRIPTIONS.map { UUID.fromString(it.characteristic) }

    private fun FakeTransport.bengleEnables() = enabled.toList().count { it == De1Uuids.BENGLE_SAMPLE }

    private fun await(what: String, timeoutMs: Long = 10_000, ok: () -> Boolean) {
        val deadline = System.currentTimeMillis() + timeoutMs
        while (!ok()) {
            check(System.currentTimeMillis() < deadline) { "timed out waiting for $what" }
            Thread.sleep(10)
        }
    }

    private fun linked(t: FakeTransport, status: MutableList<String> = Collections.synchronizedList(mutableListOf())): De1BleManager {
        val m = manager(t, status)
        m.connect(Handle())
        assertTrue(awaitState(m, De1BleManager.State.READY, 5_000))
        return m
    }

    @Test
    fun `a classic DE1 is never asked for the Bengle's sample`() {
        val t = FakeTransport(failing = emptySet())
        val m = linked(t)
        for (model in 0u..127u) m.onMachineModel(model)
        Thread.sleep(200)
        assertEquals(table, t.enabled.toList(), "the table, and nothing more")
        assertFalse(De1Uuids.BENGLE_SAMPLE in t.observed)
        m.close()
    }

    @Test
    fun `a Bengle adds its sample once per link, beside the classic one`() {
        val t = FakeTransport(failing = emptySet())
        val m = linked(t)
        repeat(3) { m.onMachineModel(BENGLE) }
        await("the subscription") { De1Uuids.BENGLE_SAMPLE in t.observed }
        m.onMachineModel(BENGLE)
        Thread.sleep(200)
        assertEquals(table + De1Uuids.BENGLE_SAMPLE, t.enabled.toList())
        assertTrue(De1Uuids.SHOT_SAMPLE in t.observed)

        // The link drops: the next one starts with the table alone, and asks
        // again only once its DE1 says it is a Bengle.
        t.enabled.clear()
        t.drop()
        await("the reconnect", 30_000) { t.enabled.size == table.size && m.state.value == De1BleManager.State.READY }
        Thread.sleep(200)
        assertEquals(table, t.enabled.toList())
        m.onMachineModel(BENGLE)
        await("the second subscription") { t.bengleEnables() == 1 }
        m.close()
    }

    /** decaid and de1app both carry on without it: the probe is an extra. */
    @Test
    fun `a Bengle that refuses its sample keeps the link`() {
        val status = Collections.synchronizedList(mutableListOf<String>())
        val t = FakeTransport(failing = setOf(De1Uuids.BENGLE_SAMPLE))
        val m = linked(t, status)
        m.onMachineModel(BENGLE)
        await("the failure") { status.toList().any { "BengleShotSample" in it || "A013" in it } }
        assertEquals(De1BleManager.State.READY, m.state.value)
        assertEquals(1L, t.tornDown.count, "never torn down")
        m.close()
    }

    /** #854's review: nothing shares the link with a steam or a shot. */
    @Test
    fun `the Bengle's subscribe waits until the DE1 is at rest`() {
        val t = FakeTransport(failing = emptySet())
        t.stateByte = 5 // Steam
        val m = linked(t)
        m.onMachineModel(BENGLE)
        Thread.sleep(300)
        assertEquals(0, t.bengleEnables())
        t.stateByte = 2
        runBlocking { m.readState() }
        await("the subscription") { De1Uuids.BENGLE_SAMPLE in t.observed }
        assertEquals(1, t.bengleEnables())
        m.close()
    }

    /** One that never answers costs the link nothing: its drop reconnects as ever. */
    @Test
    fun `a Bengle's subscribe that hangs doesn't hold up a reconnect`() {
        val t = FakeTransport(failing = emptySet())
        val m = linked(t)
        t.bengleGate = kotlinx.coroutines.CompletableDeferred()
        m.onMachineModel(BENGLE)
        await("the try") { t.bengleEnables() == 1 }
        t.enabled.clear()
        t.drop()
        await("the reconnect", 30_000) { t.enabled.toList() == table && m.state.value == De1BleManager.State.READY }
        m.close()
    }

    /** A stop goes first: the waiting subscribe gives the link up and is tried again. */
    @Test
    fun `a stop preempts the Bengle's subscribe, which is retried`() {
        val t = FakeTransport(failing = emptySet())
        val m = linked(t)
        t.bengleGate = kotlinx.coroutines.CompletableDeferred()
        m.onMachineModel(BENGLE)
        await("the first try") { t.bengleEnables() == 1 }
        runBlocking {
            kotlinx.coroutines.withTimeout(3_000) {
                m.writeCharacteristic(WriteTarget.De1RequestedState, byteArrayOf(0x02), urgent = true)
            }
        }
        assertEquals(listOf(listOf<Byte>(0x02)), t.requestedWrites.toList())
        t.bengleGate = null
        await("the retry", 15_000) { t.bengleEnables() == 2 && De1Uuids.BENGLE_SAMPLE in t.observed }
        m.close()
    }

    private companion object {
        /** `MachineModel`'s Bengle value (the core's `is_bengle`). */
        const val BENGLE = 128u
    }
}
