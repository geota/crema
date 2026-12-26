package coffee.crema.ble

import android.content.ContextWrapper
import coffee.crema.core.Command
import coffee.crema.core.CommandWriteCharacteristicInner
import coffee.crema.core.CoreOutput
import coffee.crema.core.CremaBridge
import coffee.crema.core.Event
import coffee.crema.core.EventMachineStateChangedInner
import coffee.crema.core.MachineState
import coffee.crema.core.SubState
import coffee.crema.core.WriteTarget
import coffee.crema.ui.CoreLane
import coffee.crema.ui.coreJson
import coffee.crema.waitUntil
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.async
import kotlinx.coroutines.cancel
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
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.CountDownLatch
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.ThreadPoolExecutor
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
        /** Every write, whatever its characteristic. */
        val allWrites = Collections.synchronizedList(mutableListOf<List<Byte>>())
        /** The next write of these bytes fails, once; [failed] then completes. */
        @Volatile var failOnce: List<Byte>? = null
        val failed = kotlinx.coroutines.CompletableDeferred<Unit>()
        /** Reads and writes in the order they reached the link. */
        val linkOrder = CopyOnWriteArrayList<String>()
        /** The next write of these bytes never answers, once; [failed] then completes. */
        @Volatile var hangOnce: List<Byte>? = null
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
            allWrites += data.toList()
            linkOrder += "write"
            if (characteristic == De1Uuids.forWriteTarget(WriteTarget.De1RequestedState)) {
                radio.withLock { requestedWrites += data.toList() }
                if (failRequested) error("state write failed")
            }
            if (characteristic == De1Uuids.forWriteTarget(WriteTarget.De1ShotSettingsWhenIdle)) {
                settingsWrites += data.toList()
            }
            if (characteristic == De1Uuids.forWriteTarget(WriteTarget.De1MmrWrite)) mmrWrites += data.toList()
            if (data.toList() == hangOnce) {
                hangOnce = null
                failed.complete(Unit)
                kotlinx.coroutines.awaitCancellation()
            }
            if (data.toList() == failOnce) {
                failOnce = null
                failed.complete(Unit)
                error("write failed")
            }
        }
        // StateInfo: Idle, Ready — the required seed read answers.
        override suspend fun read(device: BleTransport.DeviceHandle, service: UUID, characteristic: UUID): ByteArray {
            linkOrder += "read"
            readGate?.let { readStarted.complete(Unit); it.await() }
            return byteArrayOf(stateByte, 0)
        }
    }

    private fun manager(
        transport: BleTransport,
        status: MutableList<String>,
        dispatcher: CoroutineDispatcher = Dispatchers.Default,
    ) = De1BleManager(
        transport = transport,
        bridge = CremaBridge(), // the host build of the core (cargoBuildHostCore)
        recorder = BleSessionRecorder(ContextWrapper(null)),
        onCoreOutput = {},
        onStatus = { status += it },
        dispatcher = dispatcher,
    )

    private fun awaitState(m: De1BleManager, want: De1BleManager.State, timeoutMs: Long): Boolean =
        runCatching { waitUntil("the state $want", timeoutMs) { m.state.value == want } }.isSuccess

    /**
     * The manager's jobs on one thread of their own, so a test can wait until
     * every job that can run has run ([settle]): what a test waits for before
     * it asserts that something did not happen.
     */
    private class OneThread : AutoCloseable {
        private val pool = ThreadPoolExecutor(1, 1, 0L, TimeUnit.MILLISECONDS, LinkedBlockingQueue())
        val dispatcher = pool.asCoroutineDispatcher()

        /** Nothing is queued behind a task that ran last: every job is parked or done. */
        fun settle() = waitUntil("the manager's jobs to settle") { pool.submit<Boolean> { pool.queue.isEmpty() }.get() }

        /** A closed manager's jobs finish first: one dropped from the queue would
         *  leave its write in [UrgentWriteGate], which every later test shares. */
        override fun close() {
            settle()
            pool.shutdownNow()
        }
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

    /** #1095: the manager holds such a write without asking the lane's guard.
     *  Nothing was sent, so the core hears "not delivered", not "unknown":
     *  only then does a pour started at the group head get its dose. */
    @Test
    fun `an idle-only write the manager held is reported as not delivered`() {
        val t = FakeTransport(failing = emptySet())
        val m = manager(t, Collections.synchronizedList(mutableListOf()))
        m.connect(Handle())
        val scope = kotlinx.coroutines.CoroutineScope(kotlinx.coroutines.Dispatchers.Default)
        try {
            assertTrue(awaitState(m, De1BleManager.State.READY, 5_000))
            val reported = kotlinx.coroutines.channels.Channel<Boolean?>(kotlinx.coroutines.channels.Channel.UNLIMITED)
            val lane = CoreLane(
                scope = scope,
                json = coreJson,
                log = {},
                writeDe1 = { target, bytes, urgent, ack, guard, place ->
                    m.writeCharacteristic(target, bytes, urgent = urgent, ackUploadId = ack, beforeWrite = guard, order = place)
                },
                writeScale = {},
                profileWriteFailed = { emptyOutput },
                shotSettingsWriteResult = { _, delivered -> reported.trySend(delivered); emptyOutput },
            )
            val idle = Event.MachineStateChanged(EventMachineStateChangedInner(MachineState.Idle, SubState.Ready))
            val packet = Command.WriteCharacteristic(
                CommandWriteCharacteristicInner(WriteTarget.De1ShotSettingsWhenIdle, List(9) { 32.toUByte() }, "packet-1"),
            )
            runBlocking {
                for ((state, delivered) in listOf<Pair<Byte, Boolean>>(6.toByte() to false, 2.toByte() to true)) {
                    // Hot Water at the group head, then Idle: only the manager
                    // has heard it.
                    t.stateByte = state
                    m.readState()
                    lane.applyOutput(CoreOutput(listOf(idle), listOf(packet)))
                    assertEquals(delivered, kotlinx.coroutines.withTimeout(5_000) { reported.receive() }, "state $state")
                }
            }
            assertEquals(1, t.settingsWrites.size)
        } finally {
            scope.cancel()
            m.close()
        }
    }

    /** #864's review: the Stop is on the link before anything else can take the
     *  place of the write it dropped, however busy the manager's threads are. */
    @Test
    fun `nothing gets on the link between a Stop's preemption and the Stop`() {
        val t = FakeTransport(failing = emptySet())
        OneThread().use { one ->
            val m = manager(t, Collections.synchronizedList(mutableListOf()), one.dispatcher)
            m.connect(Handle())
            assertTrue(awaitState(m, De1BleManager.State.READY, 5_000))
            one.settle()
            val busy = CountDownLatch(1)
            t.hangOnce = old.toList()
            try {
                runBlocking {
                    val write = launch { runCatching { m.writeCharacteristic(WriteTarget.De1ShotSettings, old) } }
                    t.failed.await()
                    one.dispatcher.executor.execute { busy.await() }
                    // The report a repeated Stop asks for, waiting for the link.
                    val read = launch { runCatching { m.readState() } }
                    kotlinx.coroutines.yield()
                    t.linkOrder.clear()
                    val stop = launch { m.writeCharacteristic(WriteTarget.De1RequestedState, byteArrayOf(2), urgent = true) }
                    // Before the manager's own threads are free again.
                    val sent = kotlinx.coroutines.withTimeoutOrNull(3_000) { stop.join() }
                    busy.countDown()
                    listOf(write, read, stop).forEach { it.join() }
                    assertEquals(listOf("write", "read"), t.linkOrder.toList(), "the Stop goes first")
                    assertTrue(sent != null, "the Stop waits for no other thread")
                }
            } finally {
                busy.countDown()
                m.close()
            }
        }
    }

    private val emptyOutput = """{"events":[],"commands":[]}"""
    private val old = ByteArray(9) { 60 }
    private val new = ByteArray(9) { 32 }
    private val order = SettingWriteOrder()

    /** A write of [bytes] as the core lane issues it: numbered now, sent when called. */
    private fun De1BleManager.issue(target: WriteTarget, bytes: ByteArray, guard: (() -> Boolean)? = null): suspend () -> Boolean {
        val place = order.place(target, bytes.map { it.toUByte() })
        return { writeCharacteristic(target, bytes, beforeWrite = guard, order = place) }
    }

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
                val send = m.issue(target, old)
                val write = async(kotlinx.coroutines.Dispatchers.Default) { send() }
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
            val status = CopyOnWriteArrayList<String>()
            val (written, t) = failedWrite(WriteTarget.De1ShotSettings, status) { m, _ ->
                val guard = if (newer == WriteTarget.De1ShotSettingsWhenIdle) ({ true }) else null
                assertTrue(m.issue(newer, new, guard)())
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
            launch(kotlinx.coroutines.Dispatchers.Default) { m.issue(WriteTarget.De1ShotSettings, new)() }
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
            assertFalse(m.issue(WriteTarget.De1ShotSettingsWhenIdle, new) { false }())
        }
        assertTrue(behindHeld)
        assertEquals(listOf(old.toList(), old.toList()), u.settingsWrites.toList())
    }

    @Test
    fun `any other failed write is still retried after a newer one`() {
        val (written, t) = failedWrite(WriteTarget.De1MmrWrite) { m, _ ->
            assertTrue(m.issue(WriteTarget.De1MmrWrite, new)())
            assertTrue(m.issue(WriteTarget.De1ShotSettings, new)())
        }
        assertTrue(written)
        assertEquals(listOf(old.toList(), new.toList(), old.toList()), t.mmrWrites.toList())
    }

    /** #1143: the newer packet reaches the link first and fails, the older one
     *  lands, and the newer one's retry still goes out. Numbered as they
     *  reached the link, that retry was dropped and the old settings stayed. */
    @Test
    fun `a newer packet's retry goes out after an older packet landed`() {
        val t = FakeTransport(failing = emptySet())
        val m = manager(t, Collections.synchronizedList(mutableListOf()))
        m.connect(Handle())
        try {
            assertTrue(awaitState(m, De1BleManager.State.READY, 5_000))
            val older = m.issue(WriteTarget.De1ShotSettings, old)
            val newer = m.issue(WriteTarget.De1ShotSettings, new)
            t.failOnce = new.toList()
            runBlocking {
                val write = async(kotlinx.coroutines.Dispatchers.Default) { newer() }
                t.failed.await()
                assertTrue(older(), "the newer one isn't on the DE1 yet")
                assertTrue(write.await())
            }
            assertEquals(listOf(new.toList(), old.toList(), new.toList()), t.settingsWrites.toList())
        } finally { m.close() }
    }

    /** The addresses kept out of the ordering are the core's own registers,
     *  as its frames carry them. */
    @Test
    fun `the wake table's addresses match the core's registers`() {
        val bridge = CremaBridge()
        val addresses = listOf(coffee.crema.core.MmrReg.SCHEDULE_ENTRY, coffee.crema.core.MmrReg.SCHEDULE_CONTROL).map { register ->
            val out = coffee.crema.ui.coreJson.decodeFromString(coffee.crema.core.CoreOutput.serializer(), bridge.readMmr(register))
            val frame = out.commands.filterIsInstance<coffee.crema.core.Command.WriteCharacteristic>().single().content.data
            frame.drop(1).take(3)
        }
        assertEquals(addresses.toSet(), SettingWriteOrder.WAKE_TABLE)
        assertEquals(2, addresses.toSet().size)
    }

    /** #1148 review 2: a write that timed out may have landed, so an older one
     *  mustn't go on top of it. Its own retry still goes. */
    @Test
    fun `an older packet is skipped after a newer one timed out`() {
        val t = FakeTransport(failing = emptySet())
        val m = manager(t, Collections.synchronizedList(mutableListOf()))
        m.connect(Handle())
        try {
            assertTrue(awaitState(m, De1BleManager.State.READY, 5_000))
            val older = m.issue(WriteTarget.De1ShotSettings, old)
            val newer = m.issue(WriteTarget.De1ShotSettings, new)
            t.hangOnce = new.toList()
            runBlocking {
                val write = async(kotlinx.coroutines.Dispatchers.Default) { newer() }
                t.failed.await()
                assertFalse(older(), "asked once the newer one timed out")
                assertTrue(write.await())
            }
            assertEquals(listOf(new.toList(), new.toList()), t.settingsWrites.toList())
        } finally { m.close() }
    }

    /** #1148 review 2: the transport's handle lives on over a reconnect, so a
     *  retry would reach the next link. */
    @Test
    fun `a setting write's retry is dropped once its link has gone`() {
        val status = CopyOnWriteArrayList<String>()
        val (written, t) = failedWrite(WriteTarget.De1ShotSettings, status) { _, _ -> order.linkLost() }
        assertFalse(written)
        assertEquals(listOf(old.toList()), t.settingsWrites.toList())
        assertTrue(status.any { "retry dropped — its connection ended" in it }, "$status")
    }

    /** #1143: both wait for the link, the newer one first. The older one is
     *  asked at its turn, right after the newer one landed. */
    @Test
    fun `an older setting write is skipped at its turn once a newer one landed`() {
        val status = CopyOnWriteArrayList<String>()
        for ((target, guard) in listOf<Pair<WriteTarget, (() -> Boolean)?>>(
            WriteTarget.De1ShotSettings to null,
            WriteTarget.De1ShotSettingsWhenIdle to { true },
            WriteTarget.De1MmrWrite to null,
            WriteTarget.De1WaterLevels to null,
        )) {
            val t = FakeTransport(failing = emptySet())
            val m = manager(t, status)
            m.connect(Handle())
            try {
                assertTrue(awaitState(m, De1BleManager.State.READY, 5_000))
                // The same register, another value.
                val changed = old.copyOf().also { it[8] = 1 }
                val older = m.issue(target, old, guard)
                val newer = m.issue(target, changed)
                runBlocking {
                    val gate = kotlinx.coroutines.CompletableDeferred<Unit>()
                    t.readGate = gate
                    launch(kotlinx.coroutines.Dispatchers.Default) { m.readState() }
                    t.readStarted.await()
                    val first = async(kotlinx.coroutines.Dispatchers.Default) { newer() }
                    kotlinx.coroutines.delay(100) // queued ahead of the older one
                    val second = async(kotlinx.coroutines.Dispatchers.Default) { older() }
                    kotlinx.coroutines.delay(100)
                    t.readGate = null
                    gate.complete(Unit)
                    assertTrue(first.await())
                    assertFalse(second.await(), "$target")
                }
                assertEquals(listOf(changed.toList()), t.allWrites.toList(), "$target")
            } finally { m.close() }
        }
        assertEquals(4, status.count { "write skipped — a newer one was delivered" in it }, "$status")
    }

    @Test
    fun `a failed required subscription fails the connect instead of sitting READY`() {
        val status = CopyOnWriteArrayList<String>()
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
        val status = CopyOnWriteArrayList<String>()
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

    private fun await(what: String, timeoutMs: Long = 10_000, ok: () -> Boolean) = waitUntil(what, timeoutMs, ok)

    private fun linked(
        t: FakeTransport,
        status: MutableList<String> = Collections.synchronizedList(mutableListOf()),
        dispatcher: CoroutineDispatcher = Dispatchers.Default,
    ): De1BleManager {
        val m = manager(t, status, dispatcher)
        m.connect(Handle())
        assertTrue(awaitState(m, De1BleManager.State.READY, 5_000))
        return m
    }

    @Test
    fun `a classic DE1 is never asked for the Bengle's sample`() = OneThread().use { one ->
        val t = FakeTransport(failing = emptySet())
        val m = linked(t, dispatcher = one.dispatcher)
        for (model in 0u..127u) m.onMachineModel(model)
        one.settle()
        assertEquals(table, t.enabled.toList(), "the table, and nothing more")
        assertFalse(De1Uuids.BENGLE_SAMPLE in t.observed)
        m.close()
    }

    @Test
    fun `a Bengle adds its sample once per link, beside the classic one`() = OneThread().use { one ->
        val t = FakeTransport(failing = emptySet())
        val m = linked(t, dispatcher = one.dispatcher)
        repeat(3) { m.onMachineModel(BENGLE) }
        await("the subscription") { De1Uuids.BENGLE_SAMPLE in t.observed }
        m.onMachineModel(BENGLE)
        one.settle()
        assertEquals(table + De1Uuids.BENGLE_SAMPLE, t.enabled.toList())
        assertTrue(De1Uuids.SHOT_SAMPLE in t.observed)

        // The link drops: the next one starts with the table alone, and asks
        // again only once its DE1 says it is a Bengle.
        t.enabled.clear()
        t.drop()
        await("the reconnect", 30_000) { t.enabled.size == table.size && m.state.value == De1BleManager.State.READY }
        one.settle()
        assertEquals(table, t.enabled.toList())
        m.onMachineModel(BENGLE)
        await("the second subscription") { t.bengleEnables() == 1 }
        m.close()
    }

    /** decaid and de1app both carry on without it: the probe is an extra. */
    @Test
    fun `a Bengle that refuses its sample keeps the link`() {
        val status = CopyOnWriteArrayList<String>()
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
    fun `the Bengle's subscribe waits until the DE1 is at rest`() = OneThread().use { one ->
        val t = FakeTransport(failing = emptySet())
        t.stateByte = 5 // Steam
        val m = linked(t, dispatcher = one.dispatcher)
        m.onMachineModel(BENGLE)
        one.settle()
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
