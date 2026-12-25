package coffee.crema.mqtt

import coffee.crema.core.HeadlessOutcome
import coffee.crema.core.HeadlessResult
import kotlinx.coroutines.test.runTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * The spec's "Checked again at the write" and "Dropped when commands stop"
 * for an MQTT wake or sleep (#827): the guard at the write's turn reads the
 * BLE manager's latest state and the authority, and every intent is
 * withdrawn once written, dropped or refused.
 */
class MqttPowerTest {
    private class FakeCore(
        var wakeAnswer: HeadlessOutcome = HeadlessOutcome.SENT,
        var askAnswer: HeadlessOutcome = HeadlessOutcome.SENT,
        var admitAnswer: HeadlessOutcome = HeadlessOutcome.SENT,
        var accepts: Boolean = true,
    ) : MqttPowerCore {
        val cancelled = mutableListOf<UInt>()
        val accepted = mutableListOf<String>()
        var admitted = 0

        override fun wake(nowMs: Long) = HeadlessResult(wakeAnswer, 7u, "wake")

        override fun askSleep(nowMs: Long) = HeadlessResult(askAnswer, 8u, "ask")

        override fun admitSleep(intent: UInt, token: String, nowMs: Long): HeadlessResult {
            admitted++
            return HeadlessResult(admitAnswer, intent, "sleep")
        }

        override fun acceptSleep(token: String, nowMs: Long): Boolean = accepts.also { if (it) accepted += token }

        override fun cancel(intent: UInt) {
            cancelled += intent
        }
    }

    /** The lane: asks the guard as the write's turn comes, after [before] runs. */
    private class FakeLane(var before: () -> Unit = {}) {
        val written = mutableListOf<String>()
        val applied = mutableListOf<String>()
        var delivered = 0

        fun deliver(output: String, guard: () -> Boolean, settle: (Boolean) -> Unit) {
            delivered++
            before()
            val ok = guard()
            if (ok) written += output
            settle(ok)
        }
    }

    /** How many writes had gone out at each mark of a deliberate sleep. */
    private val marked = mutableListOf<Int>()

    private fun power(core: FakeCore, lane: FakeLane, state: () -> Int?) = MqttPower(
        core = core,
        deliver = lane::deliver,
        apply = { lane.applied += it },
        latestState = state,
        now = { 1000L },
        sleepAccepted = { marked += lane.written.size },
    )

    @Test fun `a wake goes out to a DE1 still asleep, and its intent is withdrawn after`() = runTest {
        val core = FakeCore()
        val lane = FakeLane()
        assertNull(power(core, lane) { 0x00 }.run(wake = true) { true })
        assertEquals(listOf("wake"), lane.written)
        assertEquals(listOf(7u), core.cancelled)
    }

    @Test fun `a wake is dropped when the link already reports the DE1 awake`() = runTest {
        val core = FakeCore()
        val lane = FakeLane()
        // The core still thinks it sleeps; the BLE manager has heard Idle.
        assertEquals("The DE1 changed before the wake went out", power(core, lane) { 0x02 }.run(wake = true) { true })
        assertTrue(lane.written.isEmpty())
        assertEquals(listOf(7u), core.cancelled)
    }

    @Test fun `a wake is dropped when nothing was heard on the link`() = runTest {
        val lane = FakeLane()
        power(FakeCore(), lane) { null }.run(wake = true) { true }
        assertTrue(lane.written.isEmpty())
    }

    @Test fun `a sleep is dropped when a shot started at the machine since the parse`() = runTest {
        val core = FakeCore()
        val lane = FakeLane()
        assertEquals("The DE1 got busy before the sleep went out", power(core, lane) { 0x04 }.run(wake = false) { true })
        assertTrue(lane.written.isEmpty())
        // Never accepted at transport entry, and withdrawn.
        assertTrue(core.accepted.isEmpty())
        assertTrue(marked.isEmpty())
        assertEquals(listOf(8u), core.cancelled)
    }

    @Test fun `a sleep goes out to a resting DE1, accepted at the write`() = runTest {
        val core = FakeCore()
        val lane = FakeLane()
        assertNull(power(core, lane) { 0x02 }.run(wake = false) { true })
        assertEquals(listOf("sleep"), lane.written)
        assertEquals(1, core.accepted.size)
        // Marked as deliberate just before it went out.
        assertEquals(listOf(0), marked)
        assertEquals(listOf(8u), core.cancelled)
    }

    @Test fun `commands turned off while the write waits drop it`() = runTest {
        val lane = FakeLane()
        var on = true
        lane.before = { on = false }
        val core = FakeCore()
        assertEquals("The DE1 changed before the wake went out", power(core, lane) { 0x00 }.run(wake = true) { on })
        assertTrue(lane.written.isEmpty())
        assertEquals(listOf(7u), core.cancelled)
    }

    @Test fun `the link dropping while a sleep waits drops it`() = runTest {
        val lane = FakeLane()
        var session: Int? = 1
        lane.before = { session = null }
        val core = FakeCore()
        power(core, lane) { 0x02 }.run(wake = false) { session == 1 }
        assertTrue(lane.written.isEmpty())
        assertTrue(core.accepted.isEmpty())
    }

    @Test fun `an ask the core holds is withdrawn and refused, never left to go out later`() = runTest {
        for (held in listOf(HeadlessOutcome.NOT_READY, HeadlessOutcome.BUSY, HeadlessOutcome.FIRMWARE_UPDATE)) {
            val core = FakeCore(wakeAnswer = held, admitAnswer = held)
            val lane = FakeLane()
            val p = power(core, lane) { 0x00 }
            assertTrue(p.run(wake = true) { true } != null, "$held wake")
            assertTrue(p.run(wake = false) { true } != null, "$held sleep")
            assertEquals(0, lane.delivered, "$held")
            assertEquals(listOf(7u, 8u), core.cancelled, "$held")
        }
    }

    @Test fun `already so answers at once and writes nothing`() = runTest {
        val core = FakeCore(wakeAnswer = HeadlessOutcome.ALREADY_THERE, askAnswer = HeadlessOutcome.ALREADY_THERE)
        val lane = FakeLane()
        val p = power(core, lane) { 0x02 }
        assertNull(p.run(wake = true) { true })
        assertNull(p.run(wake = false) { true })
        assertEquals(0, lane.delivered)
        assertEquals(0, core.admitted)
    }

    @Test fun `nothing is asked once commands are off`() = runTest {
        val core = FakeCore()
        val lane = FakeLane()
        assertEquals(mqttLink.commandsOff, power(core, lane) { 0x00 }.run(wake = true) { false })
        assertEquals(0, lane.delivered)
        assertTrue(core.cancelled.isEmpty())
    }

    @Test fun `a write that never reaches its turn is given up and dropped when it does`() = runTest {
        val core = FakeCore()
        var held: (() -> Boolean)? = null
        val p = MqttPower(core, deliver = { _, guard, _ -> held = guard }, apply = {}, latestState = { 0x00 }, now = { 0L }, sleepAccepted = {}, writeWaitMs = 10)
        assertEquals("The DE1 changed before the wake went out", p.run(wake = true) { true })
        assertEquals(listOf(7u), core.cancelled)
        // Its turn comes after the wait ended: nothing goes.
        assertEquals(false, held?.invoke())
    }
}
