package coffee.crema.ui

import coffee.crema.ble.BleLink
import coffee.crema.ble.LinkEndedException
import coffee.crema.ble.TestLink
import coffee.crema.ble.checkUp
import coffee.crema.ble.whileUp
import coffee.crema.core.Command
import coffee.crema.core.CommandWriteCharacteristicInner
import coffee.crema.core.CommandWriteScaleInner
import coffee.crema.core.CoreOutput
import coffee.crema.core.Event
import coffee.crema.core.EventDecodeErrorInner
import coffee.crema.core.WriteTarget
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertTrue

/**
 * The core lane (MainViewModel breakup step 1): events reach the handlers
 * registered for them in order, everything sent to the lane runs FIFO on it,
 * a bad payload never kills it, and an output's writes keep the DE1 rules
 * (one ordered batch; `Command.Stop` urgent, one at a time, and dropped by
 * `Command.CancelStop`).
 */
@OptIn(ExperimentalCoroutinesApi::class)
class CoreLaneTest {

    private val log = mutableListOf<String>()
    private val de1 = mutableListOf<Pair<WriteTarget, Boolean>>()
    private val de1Bytes = mutableListOf<List<Byte>>()
    private val scaleWrites = mutableListOf<List<Byte>>()

    /** The DE1's link, as the BLE layer has it: [newDe1Link] ends it and brings up another. */
    private var de1Link = TestLink()
    private val links = { testLinks(de1Link) }

    /** Applied at once: on the links there are. */
    private fun CoreLane.applyOutput(output: CoreOutput, beforeDe1Write: (() -> Boolean)? = null, settle: CoreLane.PowerSettle? = null) =
        applyOutput(output, currentLinks(), beforeDe1Write, settle)

    private fun CoreLane.applyJson(raw: String, settle: CoreLane.PowerSettle? = null) = applyJson(raw, currentLinks(), settle = settle)

    private fun newDe1Link() {
        de1Link.end()
        de1Link = TestLink()
    }

    /** What the BLE layer asks at a write's turn. */
    private suspend fun checkLink(place: coffee.crema.ble.SettingWriteOrder.Place?) = try {
        currentCoroutineContext()[BleLink]!!.checkUp()
    } catch (e: LinkEndedException) {
        place?.refused()
        throw e
    }

    private fun TestScope.lane(
        writeDe1: suspend (WriteTarget, Boolean) -> Boolean = { target, urgent -> de1 += target to urgent; true },
        acceptRequest: ((String) -> Boolean)? = null,
    ) = CoreLane(
        scope = this,
        currentLinks = links,
        json = coreJson,
        log = { log += it },
        writeDe1 = { target, bytes, urgent, _, guard, _ ->
            if (guard?.invoke() == false) false else writeDe1(target, urgent).also { de1Bytes += bytes.toList() }
        },
        writeScale = { scaleWrites += it.toList() },
        profileWriteFailed = { EMPTY },
        acceptRequest = acceptRequest,
        dispatcher = StandardTestDispatcher(testScheduler),
    )

    private fun write(target: WriteTarget, vararg bytes: Int, token: String? = if (target == WriteTarget.De1ShotSettingsWhenIdle) "packet-1" else null) =
        Command.WriteCharacteristic(CommandWriteCharacteristicInner(target, bytes.map { it.toUByte() }, token))

    @Test
    fun `handlers run in registration order, each only for its own event`() = runTest {
        val lane = lane()
        val seen = mutableListOf<String>()
        lane.on<Event.ShotStarted> { seen += "first" }
        lane.on<Event.ScaleStale> { seen += "stale" }
        lane.on<Event.ShotStarted> { seen += "second" }
        lane.applyOutput(
            CoreOutput(listOf(Event.ShotStarted, Event.DecodeError(EventDecodeErrorInner("x")), Event.ScaleStale), emptyList()),
        )
        assertEquals(listOf("first", "second", "stale"), seen, "an unregistered event is ignored")
    }

    @Test
    fun `posted work and delivered output run FIFO on the lane`() = runTest {
        val lane = lane()
        val order = mutableListOf<String>()
        lane.on<Event.ShotStarted> { order += "event" }
        lane.post { order += "before" }
        lane.deliver("""{"events":[{"type":"ShotStarted"}],"commands":[]}""")
        lane.post { order += "after" }
        assertEquals(emptyList(), order, "nothing runs on the caller")
        advanceUntilIdle()
        assertEquals(listOf("before", "event", "after"), order)
    }

    /** #1256: a routed call waits its turn, so outputs apply in the order the
     *  core made them. The lane is busy (a slow handler, or work queued) when
     *  an edit is routed, and a lane block already waiting calls the core and
     *  applies at once, as a tick does. Made on the caller, the edit's output
     *  was the older one but applied last. */
    @Test
    fun `routed outputs apply in the order the core made them`() = runTest {
        val lane = lane()
        var made = 0
        fun core() = coreJson.encodeToString(
            CoreOutput.serializer(),
            CoreOutput(listOf(Event.DecodeError(EventDecodeErrorInner("output ${++made}"))), emptyList()),
        )
        val applied = mutableListOf<String>()
        lane.on<Event.DecodeError> { applied += it.content.message }
        lane.post { lane.applyJson(core()) } // a tick, waiting behind the busy lane
        var after = ""
        lane.route("an edit", then = { after = applied.last() }) { core() }
        advanceUntilIdle()
        assertEquals(listOf("output 1", "output 2"), applied)
        assertEquals("output 2", after, "then runs once the routed output applied")
    }

    @Test
    fun `a routed call that fails is logged, and then still runs`() = runTest {
        val lane = lane()
        var then = 0
        lane.route("A write", then = { then++ }) { error("unplugged") }
        advanceUntilIdle()
        assertEquals(listOf("A write failed: unplugged"), log)
        assertEquals(1, then)
    }

    @Test
    fun `a bad payload or a failing handler is logged and the lane goes on`() = runTest {
        val lane = lane()
        var applied = 0
        lane.on<Event.ShotStarted> { if (applied++ == 0) error("boom") }
        lane.deliver("not json")
        lane.deliver("""{"events":[{"type":"ShotStarted"}],"commands":[]}""")
        lane.deliver("""{"events":[{"type":"ShotStarted"}],"commands":[]}""")
        advanceUntilIdle()
        assertTrue(log.any { it.startsWith("JSON parse error") })
        assertTrue("Core output application failed: IllegalStateException" in log, "$log")
        assertEquals(2, applied)
    }

    /** REVIEW-565: a decode failure names the class and the path, never the
     *  JSON kotlinx echoes (a grinder event carries the serial). */
    @Test
    fun `a decode failure logs no JSON input`() = runTest {
        val lane = lane()
        lane.deliver("""{"events":[{"type":"GrinderReady","content":{"info":{"model":7,"serial":"SN0000000MT12355"}}}],"commands":[]}""")
        lane.deliver("""{"events":[{"type":"ShotStarted"}],"commands":[] trailing SN0000000MT12355""")
        advanceUntilIdle()
        val lines = log.filter { it.startsWith("JSON parse error") }
        assertEquals(2, lines.size, "$log")
        assertTrue(lines.none { "SN0000000MT12355" in it || "JSON input" in it }, "$lines")
        assertTrue(lines.all { "Exception" in it }, "$lines")
    }

    @Test
    fun `a handler registered after output began to apply fails fast`() = runTest {
        val lane = lane()
        lane.applyOutput(CoreOutput(emptyList(), emptyList()))
        assertFailsWith<IllegalStateException> { lane.on<Event.ShotStarted> {} }
    }

    @Test
    fun `scheduled output rechecks authority at the actual queued write`() = runTest {
        val lane = lane()
        val output = CoreOutput(emptyList(), listOf(write(WriteTarget.De1RequestedState, 0x13)))
        var valid = true
        lane.applyOutput(output, beforeDe1Write = { valid })
        // The output was prepared, but its owner/target/expiry changed before
        // the write coroutine actually ran.
        valid = false
        advanceUntilIdle()
        assertEquals(emptyList(), de1)
        valid = true
        lane.applyOutput(output, beforeDe1Write = { valid })
        advanceUntilIdle()
        assertEquals(listOf(WriteTarget.De1RequestedState to false), de1)
    }

    /** #847: a steam-timeout change waits in the BLE queue; it reaches the
     *  DE1 only if it is still Idle on the same link when it leaves, and the
     *  core hears each outcome. */
    @Test
    fun `an idle-only settings packet is held once the DE1 leaves Idle or the link`() = runTest {
        val gate = mutableListOf<CompletableDeferred<Unit>>()
        val landed = mutableListOf<Boolean>()
        val reported = mutableListOf<Boolean?>()
        val lane = CoreLane(
            scope = this,
            json = coreJson,
            log = { log += it },
            writeDe1 = { _, _, _, _, guard, _ ->
                // The transport checks the guard at the head of its queue.
                val wait = CompletableDeferred<Unit>().also { gate += it }
                wait.await()
                (guard?.invoke() != false).also { landed += it }
            },
            writeScale = {},
            profileWriteFailed = { EMPTY },
            shotSettingsWriteResult = { _, delivered -> reported += delivered; EMPTY },
            currentLinks = links,
            dispatcher = StandardTestDispatcher(testScheduler),
        )
        fun state(state: coffee.crema.core.MachineState) = CoreOutput(
            listOf(Event.MachineStateChanged(coffee.crema.core.EventMachineStateChangedInner(state, coffee.crema.core.SubState.Ready))),
            emptyList(),
        )
        val packet = CoreOutput(emptyList(), listOf(write(WriteTarget.De1ShotSettingsWhenIdle, 0, 148, 32)))
        lane.applyOutput(state(coffee.crema.core.MachineState.Idle))
        lane.applyOutput(packet)
        runCurrent()
        // Steam starts while it waits.
        lane.applyOutput(state(coffee.crema.core.MachineState.Steam))
        gate.removeAt(0).complete(Unit)
        advanceUntilIdle()
        lane.applyOutput(state(coffee.crema.core.MachineState.Idle))
        lane.applyOutput(packet)
        runCurrent()
        // The link drops and comes back Idle: still not this link's DE1.
        newDe1Link()
        lane.applyOutput(state(coffee.crema.core.MachineState.Idle))
        gate.removeAt(0).complete(Unit)
        advanceUntilIdle()
        lane.applyOutput(packet)
        runCurrent()
        gate.removeAt(0).complete(Unit)
        advanceUntilIdle()
        assertEquals(listOf(false, false, true), landed)
        assertEquals(listOf<Boolean?>(false, true), reported, "none for the lost link's: the core forgot it with the link")
    }

    /** #1095: an idle-only packet that passed its guard and then failed may
     *  be on the DE1: the core hears "unknown" (null), not "held". */
    @Test
    fun `a failed idle-only write is reported as unknown`() = runTest {
        val reported = mutableListOf<Boolean?>()
        val lane = CoreLane(
            scope = this,
            currentLinks = links,
            json = coreJson,
            log = { log += it },
            writeDe1 = { _, _, _, _, guard, _ -> if (guard?.invoke() == false) false else false },
            writeScale = {},
            profileWriteFailed = { EMPTY },
            shotSettingsWriteResult = { _, delivered -> reported += delivered; EMPTY },
            dispatcher = StandardTestDispatcher(testScheduler),
        )
        val packet = CoreOutput(emptyList(), listOf(write(WriteTarget.De1ShotSettingsWhenIdle, 0, 148, 32)))
        lane.applyOutput(
            CoreOutput(
                listOf(Event.MachineStateChanged(coffee.crema.core.EventMachineStateChangedInner(coffee.crema.core.MachineState.Idle, coffee.crema.core.SubState.Ready))),
                emptyList(),
            ),
        )
        lane.applyOutput(packet)
        advanceUntilIdle()
        lane.applyOutput(
            CoreOutput(
                listOf(Event.MachineStateChanged(coffee.crema.core.EventMachineStateChangedInner(coffee.crema.core.MachineState.Steam, coffee.crema.core.SubState.Ready))),
                emptyList(),
            ),
        )
        lane.applyOutput(packet)
        advanceUntilIdle()
        assertEquals(listOf<Boolean?>(null, false), reported)
    }

    /** #1095: a batch prepared on one link stalls behind a slow write; the
     *  link drops and another DE1 connects. Nothing left of that batch is
     *  written to it: an ordinary settings packet carries the first DE1's
     *  timeout. */
    @Test
    fun `a batch prepared for one link never reaches the next DE1`() = runTest {
        val gate = CompletableDeferred<Unit>()
        val reported = mutableListOf<Boolean?>()
        val lane = CoreLane(
            scope = this,
            json = coreJson,
            log = { log += it },
            writeDe1 = { target, _, urgent, _, guard, place ->
                checkLink(place)
                if (target == WriteTarget.De1MmrWrite) gate.await()
                if (guard?.invoke() == false) {
                    false
                } else {
                    de1 += target to urgent
                    true
                }
            },
            writeScale = {},
            profileWriteFailed = { EMPTY },
            shotSettingsWriteResult = { _, delivered -> reported += delivered; EMPTY },
            currentLinks = links,
            dispatcher = StandardTestDispatcher(testScheduler),
        )
        lane.applyOutput(
            CoreOutput(
                emptyList(),
                listOf(
                    write(WriteTarget.De1MmrWrite, 1),
                    write(WriteTarget.De1ShotSettings, 0, 148, 32),
                    write(WriteTarget.De1ShotSettingsWhenIdle, 0, 148, 40),
                ),
            ),
        )
        runCurrent()
        newDe1Link()
        gate.complete(Unit)
        advanceUntilIdle()
        assertEquals(listOf(WriteTarget.De1MmrWrite to false), de1, "the stalled write was already on its way")
        assertEquals(emptyList(), reported, "the core forgot it with the link")
        de1.clear()
        // A batch for the new link goes out.
        lane.applyOutput(CoreOutput(emptyList(), listOf(write(WriteTarget.De1ShotSettings, 0, 148, 60))))
        advanceUntilIdle()
        assertEquals(listOf(WriteTarget.De1ShotSettings to false), de1)
    }

    /** #1102 review 1: the core's output for DE1 A waits on the lane while
     *  the link drops and B connects. Its writes keep A's link, so none
     *  reaches B, and its Idle report says nothing of B. */
    @Test
    fun an_output_keeps_the_link_it_was_produced_on() = runTest {
        val reported = mutableListOf<Boolean?>()
        val lane = CoreLane(
            scope = this,
            json = coreJson,
            log = { log += it },
            writeDe1 = { target, _, urgent, _, guard, place ->
                checkLink(place)
                if (guard?.invoke() == false) false else { de1 += target to urgent; true }
            },
            writeScale = {},
            profileWriteFailed = { EMPTY },
            shotSettingsWriteResult = { _, delivered -> reported += delivered; EMPTY },
            currentLinks = links,
            dispatcher = StandardTestDispatcher(testScheduler),
        )
        val fromA = CoreOutput(
            listOf(Event.MachineStateChanged(coffee.crema.core.EventMachineStateChangedInner(coffee.crema.core.MachineState.Idle, coffee.crema.core.SubState.Ready))),
            listOf(write(WriteTarget.De1ShotSettings, 0, 148, 32)),
        )
        lane.deliver(coreJson.encodeToString(CoreOutput.serializer(), fromA))
        newDe1Link() // before the lane runs A's output
        advanceUntilIdle()
        assertEquals(emptyList(), de1, "A's packet never reaches B")
        // B's own idle-only packet: A's Idle report didn't make B Idle.
        lane.applyOutput(CoreOutput(emptyList(), listOf(write(WriteTarget.De1ShotSettingsWhenIdle, 0, 148, 40))))
        advanceUntilIdle()
        assertEquals(emptyList(), de1)
        assertEquals(listOf<Boolean?>(false), reported)
    }

    /** The same packet may wait for its outcome on the next link: a lost
     *  link's write has none, though its write was already out. */
    @Test
    fun `a setting written as its link is lost has no outcome`() = runTest {
        val reported = mutableListOf<Boolean?>()
        val turn = CompletableDeferred<Unit>()
        val lane = CoreLane(
            scope = this,
            json = coreJson,
            log = { log += it },
            writeDe1 = { _, _, _, _, _, _ -> currentCoroutineContext()[BleLink]!!.whileUp(mayHaveArrived = true) { turn.await(); true } },
            writeScale = {},
            profileWriteFailed = { EMPTY },
            shotSettingsWriteResult = { _, delivered -> reported += delivered; EMPTY },
            currentLinks = links,
            dispatcher = StandardTestDispatcher(testScheduler),
        )
        val packet = CoreOutput(emptyList(), listOf(write(WriteTarget.De1ShotSettingsWhenIdle, 0, 148, 40)))
        lane.applyOutput(packet)
        runCurrent()
        newDe1Link()
        lane.applyOutput(packet)
        advanceUntilIdle()
        assertEquals(emptyList(), reported)
        turn.complete(Unit)
        advanceUntilIdle()
        assertEquals(listOf<Boolean?>(true), reported)
    }

    /** The BLE queue as `De1BleManager` runs it: one write at a time, 100 ms
     *  each, a write's place and guard asked at its turn, and one retry
     *  500 ms after a failure unless the write has a guard. */
    private fun TestScope.queuedLane(
        landed: MutableList<String>,
        mmrResults: MutableList<String> = mutableListOf(),
        packetResults: MutableList<Boolean?> = mutableListOf(),
        /** Every write that reached the link, failed ones too. */
        attempts: MutableList<String> = mutableListOf(),
        fails: (String) -> Boolean = { false },
    ): CoreLane {
        val link = kotlinx.coroutines.sync.Mutex()
        return CoreLane(
            scope = this,
            json = coreJson,
            log = { log += it },
            writeDe1 = { target, bytes, _, _, guard, place ->
                val name = "$target ${bytes.joinToString(" ")}"
                suspend fun attempt(): Boolean = link.withLock {
                    checkLink(place)
                    if (place?.drop() != null || guard?.invoke() == false) return@withLock false
                    attempts += name
                    delay(100)
                    if (fails(name)) error("GATT failure")
                    place?.delivered()
                    landed += name
                    true
                }
                try {
                    attempt()
                } catch (e: IllegalStateException) {
                    if (guard != null) throw e
                    delay(500)
                    attempt()
                }
            },
            writeScale = {},
            profileWriteFailed = { EMPTY },
            mmrWriteResult = { bytes, ok -> mmrResults += "${bytes.joinToString(" ")} $ok"; EMPTY },
            shotSettingsWriteResult = { _, delivered -> packetResults += delivered; EMPTY },
            currentLinks = links,
            dispatcher = StandardTestDispatcher(testScheduler),
        )
    }

    private fun writes(vararg writes: Command) = CoreOutput(emptyList(), writes.toList())

    private val idle = CoreOutput(
        listOf(Event.MachineStateChanged(coffee.crema.core.EventMachineStateChangedInner(coffee.crema.core.MachineState.Idle, coffee.crema.core.SubState.Ready))),
        emptyList(),
    )

    /** #1143: an edit made while the connect sweep's writes go out overtakes
     *  the sweep's own write of that setting, which is then skipped. Its
     *  register is answered as settled: a failure would send the old value
     *  again. */
    @Test
    fun `the connect sweep's write of a setting is skipped once an edit of it landed`() = runTest {
        val landed = mutableListOf<String>()
        val mmr = mutableListOf<String>()
        val lane = queuedLane(landed, mmrResults = mmr)
        lane.applyOutput(
            writes(
                write(WriteTarget.De1MmrWrite, 4, 1, 1, 1, 10),
                write(WriteTarget.De1MmrWrite, 4, 1, 1, 2, 20),
                write(WriteTarget.De1ShotSettings, 0, 100),
                write(WriteTarget.De1MmrWrite, 4, 1, 1, 3, 30),
                write(WriteTarget.De1WaterLevels, 5),
            ),
        )
        runCurrent()
        lane.applyOutput(writes(write(WriteTarget.De1ShotSettings, 0, 120)))
        lane.applyOutput(writes(write(WriteTarget.De1MmrWrite, 4, 1, 1, 3, 33)))
        advanceUntilIdle()
        assertEquals(
            listOf(
                "De1MmrWrite 4 1 1 1 10",
                "De1ShotSettings 0 120",
                "De1MmrWrite 4 1 1 3 33",
                "De1MmrWrite 4 1 1 2 20",
                "De1WaterLevels 5",
            ),
            landed,
        )
        assertTrue("4 1 1 3 30 true" in mmr, "$mmr")
        // Setting it back later is a newer write, whatever its value.
        lane.applyOutput(writes(write(WriteTarget.De1ShotSettings, 0, 100)))
        advanceUntilIdle()
        assertEquals("De1ShotSettings 0 100", landed.last())
    }

    /** A Bengle's wake table is several writes to two registers: a clear, an
     *  entry per window, an enable. Two tables that overlap both go out whole:
     *  an entry skipped for the other table's would leave a window missing
     *  from a table the core then counts as set. */
    @Test
    fun `no write of a Bengle's wake table is skipped`() = runTest {
        val landed = mutableListOf<String>()
        val lane = queuedLane(landed)
        fun table(day: Int) = writes(
            write(WriteTarget.De1MmrWrite, 4, 0x80, 0x38, 0xC8, 0, day),
            write(WriteTarget.De1MmrWrite, 4, 0x80, 0x38, 0xC4, 1, day),
            write(WriteTarget.De1MmrWrite, 4, 0x80, 0x38, 0xC4, 2, day),
            write(WriteTarget.De1MmrWrite, 4, 0x80, 0x38, 0xC8, 1, day),
        )
        lane.applyOutput(writes(*(1..3).map { write(WriteTarget.De1MmrWrite, 4, 1, 1, it, it) }.toTypedArray(), *table(1).commands.toTypedArray()))
        runCurrent()
        lane.applyOutput(table(2))
        advanceUntilIdle()
        assertEquals(4, landed.count { it.startsWith("De1MmrWrite 4 -128 56") && it.endsWith(" 1") })
        assertEquals(4, landed.count { it.startsWith("De1MmrWrite 4 -128 56") && it.endsWith(" 2") })
    }

    /** The two settings-packet targets are one characteristic. A skipped
     *  idle-only packet is "unknown" to the core, which then sends the
     *  settings it wants now. */
    @Test
    fun `an idle-only settings packet is skipped for a newer plain one`() = runTest {
        val landed = mutableListOf<String>()
        val results = mutableListOf<Boolean?>()
        val lane = queuedLane(landed, packetResults = results)
        lane.applyOutput(idle)
        lane.applyOutput(writes(write(WriteTarget.De1WaterLevels, 5), write(WriteTarget.De1ShotSettingsWhenIdle, 0, 100)))
        runCurrent()
        lane.applyOutput(writes(write(WriteTarget.De1ShotSettings, 0, 120)))
        advanceUntilIdle()
        assertEquals(listOf("De1WaterLevels 5", "De1ShotSettings 0 120"), landed)
        assertEquals(listOf<Boolean?>(null), results)
    }

    /** #864's review: two outputs may be applied the other way round than the
     *  core made them. The core's number for an idle-only packet decides which
     *  of two is newer, or the older one would land last and stay. */
    @Test
    fun `an idle-only packet of an older output never lands after a newer one's`() = runTest {
        val landed = mutableListOf<String>()
        val results = mutableListOf<Boolean?>()
        val lane = queuedLane(landed, packetResults = results)
        lane.applyOutput(idle)
        // As numbers: 10 is newer than 9.
        lane.applyOutput(writes(write(WriteTarget.De1ShotSettingsWhenIdle, 0, 120, token = "packet-10")))
        lane.applyOutput(writes(write(WriteTarget.De1ShotSettingsWhenIdle, 0, 100, token = "packet-9")))
        advanceUntilIdle()
        assertEquals(listOf("De1ShotSettingsWhenIdle 0 120"), landed)
        assertEquals(listOf(true, null), results)
        // Against a packet without a number, the order they are applied in.
        lane.applyOutput(writes(write(WriteTarget.De1ShotSettings, 0, 33)))
        lane.applyOutput(writes(write(WriteTarget.De1ShotSettingsWhenIdle, 0, 44, token = "packet-11")))
        advanceUntilIdle()
        assertEquals(listOf("De1ShotSettings 0 33", "De1ShotSettingsWhenIdle 0 44"), landed.drop(1))
    }

    /** Only a delivered write replaces an older one: with the edit lost, the
     *  sweep's value is better than none. */
    @Test
    fun `a setting write still goes out when the newer one failed or was held`() = runTest {
        val landed = mutableListOf<String>()
        val lane = queuedLane(landed, fails = { it == "De1ShotSettings 0 120" })
        val sweep = writes(
            *(1..9).map { write(WriteTarget.De1MmrWrite, 4, 1, 1, it, it) }.toTypedArray(),
            write(WriteTarget.De1ShotSettings, 0, 100),
        )
        lane.applyOutput(sweep)
        runCurrent()
        lane.applyOutput(writes(write(WriteTarget.De1ShotSettings, 0, 120)))
        advanceUntilIdle()
        assertEquals("De1ShotSettings 0 100", landed.last(), "the newer one failed")
        landed.clear()
        lane.applyOutput(sweep)
        runCurrent()
        // No Idle reported: held.
        lane.applyOutput(writes(write(WriteTarget.De1ShotSettingsWhenIdle, 0, 125)))
        advanceUntilIdle()
        assertEquals("De1ShotSettings 0 100", landed.last(), "the newer one was held")
        assertEquals(10, landed.size)
    }

    /** #1148 review 1: a pour's settings packet and its request go out while
     *  an older packet waits for its retry, and that retry is then skipped.
     *  Waiting for it, the request could reach the DE1 after the core gave
     *  it up, or Steam could start before the idle-only edit. */
    @Test
    fun `a batch with a settings packet and a request waits for no older packet`() = runTest {
        for (packet in listOf(WriteTarget.De1ShotSettings, WriteTarget.De1ShotSettingsWhenIdle)) {
            val landed = mutableListOf<String>()
            val attempts = mutableListOf<String>()
            val lane = queuedLane(landed, attempts = attempts, fails = { it.endsWith(" 100") })
            lane.applyOutput(idle)
            lane.applyOutput(writes(write(WriteTarget.De1ShotSettings, 0, 100)))
            advanceTimeBy(101) // failed, its retry 500 ms away
            lane.applyOutput(writes(write(packet, 0, 120), write(WriteTarget.De1RequestedState, 6)))
            advanceTimeBy(201)
            assertEquals(listOf("$packet 0 120", "De1RequestedState 6"), landed)
            advanceUntilIdle()
            assertEquals(
                listOf("De1ShotSettings 0 100", "$packet 0 120", "De1RequestedState 6"),
                attempts,
                "the older packet's retry was skipped",
            )
        }
    }

    /** #1148 reviews: the old link's writes hold nothing up on the next one,
     *  and one waiting for its retry is never written there. The core hears
     *  "not written", not "settled". */
    @Test
    fun `a setting write for a lost link is never written to the next one`() = runTest {
        val landed = mutableListOf<String>()
        val attempts = mutableListOf<String>()
        val mmr = mutableListOf<String>()
        val packets = mutableListOf<Boolean?>()
        val lane = queuedLane(landed, mmr, packets, attempts, fails = { name -> attempts.count { it == name } == 1 && name.endsWith(" 100") })
        lane.applyOutput(idle)
        lane.applyOutput(writes(write(WriteTarget.De1ShotSettings, 0, 100)))
        lane.applyOutput(writes(write(WriteTarget.De1MmrWrite, 4, 1, 1, 1, 100)))
        advanceTimeBy(201) // both wait for their retry
        lane.applyOutput(writes(write(WriteTarget.De1WaterLevels, 5)))
        runCurrent()
        lane.applyOutput(writes(write(WriteTarget.De1ShotSettingsWhenIdle, 0, 110)))
        runCurrent() // in the queue, behind the water level
        newDe1Link()
        lane.applyOutput(writes(write(WriteTarget.De1WaterLevels, 6)))
        advanceUntilIdle()
        assertEquals(listOf("De1WaterLevels 5", "De1WaterLevels 6"), landed)
        assertEquals(listOf("4 1 1 1 100 false"), mmr)
        assertEquals(emptyList(), packets, "the core forgot it with the link")
    }

    /** Asked of the lane while it was busy, answered by the core after the
     *  reconnect: still the old link's. */
    @Test
    fun `an output asked for on one link goes out on no other`() = runTest {
        val ended = mutableListOf<Boolean>()
        val lane = CoreLane(
            scope = this,
            json = coreJson,
            log = { log += it },
            writeDe1 = { _, _, _, _, _, _ -> ended += currentCoroutineContext()[BleLink]!!.ended; true },
            writeScale = {},
            profileWriteFailed = { EMPTY },
            currentLinks = links,
            dispatcher = StandardTestDispatcher(testScheduler),
        )
        val packet = coreJson.encodeToString(CoreOutput.serializer(), writes(write(WriteTarget.De1ShotSettings, 0)))
        lane.route("edit") { packet }
        newDe1Link()
        lane.route("edit") { packet }
        advanceUntilIdle()
        assertEquals(listOf(true, false), ended)
    }

    /** The core's stop for the link the DE1 has now isn't taken for the one
     *  still hanging on the last link. */
    @Test
    fun `a stop left over from the last link doesn't swallow the next one`() = runTest {
        val stops = mutableListOf<BleLink>()
        val lane = CoreLane(
            scope = this,
            json = coreJson,
            log = { log += it },
            writeDe1 = { _, _, _, _, _, _ -> stops += currentCoroutineContext()[BleLink]!!; delay(5_000); true },
            writeScale = {},
            profileWriteFailed = { EMPTY },
            currentLinks = links,
            dispatcher = StandardTestDispatcher(testScheduler),
        )
        val stop = CoreOutput(emptyList(), listOf(Command.Stop))
        val first = de1Link
        lane.applyOutput(stop)
        lane.applyOutput(stop) // not stacked on the same link
        runCurrent()
        newDe1Link()
        lane.applyOutput(stop)
        advanceUntilIdle()
        assertEquals(listOf<BleLink>(first, de1Link), stops)
    }

    /** Each device's writes go with its own link: the DE1's loss takes
     *  nothing from the scales or the grinder. */
    @Test
    fun `each write carries its own device's link`() = runTest {
        val own = OutputLinks(TestLink(), TestLink(), TestLink(), TestLink())
        val seen = mutableMapOf<String, BleLink?>()
        suspend fun saw(device: String) { seen[device] = currentCoroutineContext()[BleLink] }
        val lane = CoreLane(
            scope = this,
            json = coreJson,
            log = { log += it },
            writeDe1 = { _, _, _, _, _, _ -> saw("de1"); true },
            writeScale = { saw("scale") },
            writeDoseScale = { saw("dose"); true },
            writeGrinder = { saw("grinder"); true },
            readState = { saw("read") },
            profileWriteFailed = { EMPTY },
            currentLinks = { own },
            dispatcher = StandardTestDispatcher(testScheduler),
        )
        lane.applyOutput(
            writes(
                write(WriteTarget.De1ShotSettings, 0), Command.ReadState,
                Command.WriteScale(coffee.crema.core.CommandWriteScaleInner(listOf(1u))),
                Command.WriteDoseScale(coffee.crema.core.CommandWriteDoseScaleInner(listOf(1u))),
                Command.WriteGrinder(coffee.crema.core.CommandWriteGrinderInner(listOf(1u))),
            ),
        )
        advanceUntilIdle()
        assertEquals(mapOf<String, BleLink?>("de1" to own.de1, "read" to own.de1, "scale" to own.scale, "dose" to own.doseScale, "grinder" to own.grinder), seen)
    }

    /** B1-4 review 2: a wake or sleep the core prepared for admission goes
     *  out only if the core accepts its token at the write itself, and only
     *  the requested-state write waits on it. */
    @Test
    fun `a power write is admitted by its token at transport entry`() = runTest {
        var accept = false
        val asked = mutableListOf<String>()
        val lane = lane(acceptRequest = { token -> asked += token; accept })
        val output = CoreOutput(
            emptyList(),
            listOf(write(WriteTarget.De1ShotSettings, 0x01), write(WriteTarget.De1RequestedState, 0x00, token = "power-1-1")),
        )
        lane.applyOutput(output)
        accept = false
        advanceUntilIdle()
        assertEquals(listOf(WriteTarget.De1ShotSettings to false), de1, "refused: the power write never went out")
        assertEquals(listOf("power-1-1"), asked)
        de1.clear()
        accept = true
        lane.applyOutput(output)
        advanceUntilIdle()
        assertEquals(listOf(WriteTarget.De1ShotSettings to false, WriteTarget.De1RequestedState to false), de1)
        // Without a token, the write is the caller's alone.
        de1.clear()
        accept = false
        lane.applyOutput(CoreOutput(emptyList(), listOf(write(WriteTarget.De1RequestedState, 0x00))))
        advanceUntilIdle()
        assertEquals(listOf(WriteTarget.De1RequestedState to false), de1)
    }

    /** Both the caller's guard and the core's token must hold. */
    @Test
    fun `a power write needs the caller's guard too`() = runTest {
        val lane = lane(acceptRequest = { true })
        val output = CoreOutput(
            emptyList(),
            listOf(write(WriteTarget.De1RequestedState, 0x00, token = "power-1-1")),
        )
        lane.applyOutput(output, beforeDe1Write = { false })
        advanceUntilIdle()
        assertEquals(emptyList(), de1)
    }

    /** The water after a shot (#864): a write that fails after the core let
     *  it out is neither sent nor asked about again. */
    @Test
    fun `a prepared water that fails is not sent again`() = runTest {
        val asked = mutableListOf<String>()
        var tried = 0
        val lane = lane(writeDe1 = { _, _ -> tried++; error("unplugged") }, acceptRequest = { token -> asked += token; true })
        lane.applyOutput(preparedWater)
        advanceUntilIdle()
        assertEquals(1, tried)
        assertEquals(listOf("water-1"), asked)
    }

    /** A Stop that comes while the water is queued: it is dropped, and the
     *  core is not asked, so nothing counts as sent. */
    @Test
    fun `a Stop drops a queued water without asking the core`() = runTest {
        val asked = mutableListOf<String>()
        val lane = lane(acceptRequest = { token -> asked += token; true })
        lane.applyOutput(preparedWater)
        lane.applyOutput(CoreOutput(emptyList(), listOf(Command.Stop)))
        advanceUntilIdle()
        assertEquals(listOf(WriteTarget.De1RequestedState to true), de1, "only the Stop")
        assertEquals(emptyList(), asked)
    }

    /** #1456: the token belongs to its write. Another machine-state write of
     *  the same output, before or after it, neither uses it up nor waits on it. */
    @Test
    fun `only the write that names the token asks with it`() = runTest {
        val steam = write(WriteTarget.De1RequestedState, 0x05)
        val water = write(WriteTarget.De1RequestedState, 0x06, token = "water-1")
        for (order in listOf(listOf(steam, water), listOf(water, steam))) {
            for (yes in listOf(true, false)) {
                val asked = mutableListOf<String>()
                de1Bytes.clear()
                val lane = lane(acceptRequest = { token -> asked += token; yes })
                lane.applyOutput(CoreOutput(emptyList(), order))
                advanceUntilIdle()
                assertEquals(listOf("water-1"), asked)
                assertEquals(order.filter { yes || it == steam }.map { w -> w.content.data.map { it.toByte() } }, de1Bytes)
            }
        }
    }

    private val preparedWater = CoreOutput(
        emptyList(),
        listOf(write(WriteTarget.De1RequestedState, 0x06, token = "water-1")),
    )

    /** #827: an MQTT wake or sleep learns once whether its write went out. */
    @Test
    fun `a power write's asker is told once whether it went out`() = runTest {
        val lane = lane(acceptRequest = { true })
        val output = CoreOutput(
            emptyList(),
            listOf(write(WriteTarget.De1RequestedState, 0x00, token = "power-1-1")),
        )
        val told = mutableListOf<Boolean>()
        lane.applyOutput(output, beforeDe1Write = { true }, settle = CoreLane.PowerSettle { told += it })
        advanceUntilIdle()
        lane.applyOutput(output, beforeDe1Write = { false }, settle = CoreLane.PowerSettle { told += it })
        advanceUntilIdle()
        // No machine-state write in the output: nothing went out.
        lane.applyOutput(CoreOutput(emptyList(), listOf(write(WriteTarget.De1ShotSettings, 0x01))), settle = CoreLane.PowerSettle { told += it })
        advanceUntilIdle()
        // An output that doesn't decode.
        lane.applyJson("{", settle = CoreLane.PowerSettle { told += it })
        advanceUntilIdle()
        assertEquals(listOf(true, false, false, false), told)
        assertEquals(listOf(WriteTarget.De1RequestedState to false, WriteTarget.De1ShotSettings to false), de1)
    }

    @Test
    fun `scale writes go out on their own, DE1 writes in order`() = runTest {
        val lane = lane()
        lane.applyOutput(
            CoreOutput(
                emptyList(),
                listOf(
                    write(WriteTarget.De1MmrRequest, 1),
                    Command.WriteScale(CommandWriteScaleInner(listOf(7u))),
                    write(WriteTarget.De1RequestedState, 2),
                ),
            ),
        )
        advanceUntilIdle()
        assertEquals(listOf(listOf<Byte>(7)), scaleWrites)
        assertEquals(listOf(WriteTarget.De1MmrRequest to false, WriteTarget.De1RequestedState to false), de1)
    }

    /** X60, #1271 review: the urgent Stop overtakes the queue, so a machine-state
     *  write queued before it is dropped as it leaves the queue; one queued after goes. */
    @Test
    fun `a Stop drops the machine-state writes queued before it`() = runTest {
        val slow = CompletableDeferred<Unit>()
        val written = mutableListOf<Byte>()
        val lane = CoreLane(
            scope = this,
            currentLinks = links,
            json = coreJson,
            log = { log += it },
            writeDe1 = { target, data, urgent, _, guard, _ ->
                // A plain write waits behind a slow GATT op (an upload); its guard runs at the head.
                if (!urgent) slow.await()
                if (guard?.invoke() == false) {
                    false
                } else {
                    if (target == WriteTarget.De1RequestedState) written += data.single()
                    true
                }
            },
            writeScale = {},
            profileWriteFailed = { EMPTY },
            dispatcher = StandardTestDispatcher(testScheduler),
        )
        lane.applyOutput(CoreOutput(emptyList(), listOf(write(WriteTarget.De1RequestedState, 5))))
        runCurrent()
        lane.applyOutput(CoreOutput(emptyList(), listOf(Command.Stop)))
        runCurrent()
        assertEquals(listOf<Byte>(2), written, "the Stop goes first, on the urgent lane")
        slow.complete(Unit)
        advanceUntilIdle()
        assertEquals(listOf<Byte>(2), written, "the queued Steam is dropped: Idle is the last state written")
        assertTrue(log.any { it == "Machine-state write 5 dropped: a Stop came after it" }, log.toString())
        lane.applyOutput(CoreOutput(emptyList(), listOf(write(WriteTarget.De1RequestedState, 5))))
        advanceUntilIdle()
        assertEquals(listOf<Byte>(2, 5), written, "a start asked after the Stop goes")
    }

    @Test
    fun `a stop command is urgent, one at a time, and cancelled by a cancel`() = runTest {
        val wedged = CompletableDeferred<Boolean>()
        val bytes = mutableListOf<List<Byte>>()
        val lane = CoreLane(
            scope = this,
            currentLinks = links,
            json = coreJson,
            log = { log += it },
            writeDe1 = { target, data, urgent, _, _, _ -> de1 += target to urgent; bytes += data.toList(); wedged.await() },
            writeScale = {},
            profileWriteFailed = { EMPTY },
            dispatcher = StandardTestDispatcher(testScheduler),
        )
        val stop = CoreOutput(emptyList(), listOf(Command.Stop))
        lane.applyOutput(stop)
        runCurrent()
        lane.applyOutput(stop)
        runCurrent()
        assertEquals(listOf(WriteTarget.De1RequestedState to true), de1, "one urgent stop, not two")
        assertEquals(listOf(listOf<Byte>(0x02)), bytes, "the Idle byte")
        assertTrue("Stop write already in flight — not stacking another" in log)
        lane.applyOutput(CoreOutput(emptyList(), listOf(Command.CancelStop)))
        assertTrue("Stale stop write cancelled — machine already stopped" in log)
        runCurrent()
        lane.applyOutput(stop)
        runCurrent()
        assertEquals(2, de1.size, "the next stop is not held back by the cancelled one")
        wedged.complete(true)
        advanceUntilIdle()
    }

    @Test
    fun `a plain machine-state write is never the stop, whatever the shell thinks is running`() = runTest {
        val lane = lane()
        lane.applyOutput(CoreOutput(emptyList(), listOf(write(WriteTarget.De1RequestedState, 2), write(WriteTarget.De1RequestedState, 14))))
        advanceUntilIdle()
        assertEquals(
            listOf(WriteTarget.De1RequestedState to false, WriteTarget.De1RequestedState to false),
            de1,
            "a skip or an Idle bounce rides the ordered batch",
        )
    }

    @Test
    fun `a read-state command reads the state back`() = runTest {
        var reads = 0
        val lane = CoreLane(
            scope = this,
            currentLinks = links,
            json = coreJson,
            log = { log += it },
            writeDe1 = { _, _, _, _, _, _ -> true },
            writeScale = {},
            readState = { reads++ },
            profileWriteFailed = { EMPTY },
            dispatcher = StandardTestDispatcher(testScheduler),
        )
        lane.applyOutput(CoreOutput(emptyList(), listOf(Command.ReadState)))
        advanceUntilIdle()
        assertEquals(1, reads)
    }

    @Test
    fun `the stop byte is the core's Idle request`() {
        val bridge = coffee.crema.core.CremaBridge()
        // To a sleeping machine the core's Idle is a wake, a plain write of its Idle byte.
        bridge.onNotification(coffee.crema.core.NotificationSource.DE1_STATE, byteArrayOf(0, 0), 1uL)
        val out = coreJson.decodeFromString(
            CoreOutput.serializer(),
            bridge.requestMachineState(coffee.crema.core.MachineRequest.IDLE),
        )
        assertEquals(listOf(write(WriteTarget.De1RequestedState, 2)), out.commands)
        // Awake, the user's Idle is the urgent lane's Stop (X60).
        bridge.onNotification(coffee.crema.core.NotificationSource.DE1_STATE, byteArrayOf(2, 0), 2uL)
        val stop = coreJson.decodeFromString(
            CoreOutput.serializer(),
            bridge.requestMachineState(coffee.crema.core.MachineRequest.IDLE),
        )
        assertEquals(listOf<Command>(Command.Stop), stop.commands)
    }

    private companion object {
        const val EMPTY = """{"events":[],"commands":[]}"""
    }
}
