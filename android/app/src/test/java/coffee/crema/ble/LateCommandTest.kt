package coffee.crema.ble

import android.content.ContextWrapper
import coffee.crema.core.CremaBridge
import coffee.crema.core.WriteTarget
import coffee.crema.waitUntil
import java.util.Collections
import java.util.UUID
import java.util.concurrent.atomic.AtomicInteger
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFails
import kotlin.test.assertFailsWith
import kotlin.test.assertFalse
import kotlin.test.assertIs
import kotlin.test.assertTrue
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.supervisorScope
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.withContext

/**
 * A command is for the link its device had as it was given (owner,
 * 2026-12-25): the managers keep the whole of it on that link ([BleLink]), its
 * wait for a turn and its retry too. What a link's end does to it in the
 * transport itself is [BackgroundLinkLossTest]'s.
 */
@OptIn(ExperimentalCoroutinesApi::class)
class LateCommandTest {
    private class Handle(override val name: String, override val address: String) : BleTransport.DeviceHandle

    /** A new [link] is up as soon as the old one is lost. */
    private class FakeTransport : BleTransport {
        @Volatile var link = TestLink()

        fun newLink() {
            val old = link
            link = TestLink()
            old.end()
        }

        val disconnects = AtomicInteger()
        val written: MutableList<List<Byte>> = Collections.synchronizedList(mutableListOf())

        /** Writes fail and then complete it. */
        @Volatile var failing: CompletableDeferred<Unit>? = null

        /** Writes are never answered. */
        @Volatile var hung = false

        /** Writes complete [atTheRadio] and wait for it: a native call under way. */
        @Volatile var holding: CompletableDeferred<Unit>? = null
        @Volatile var atTheRadio = CompletableDeferred<Unit>()

        /** Reads wait for it, having completed [reading]. */
        @Volatile var slowRead: CompletableDeferred<Unit>? = null
        val reading = CompletableDeferred<Unit>()
        val state = MutableStateFlow(BleTransport.ConnState.CONNECTED)

        /** What the devices notify. */
        /** The links priority was asked for on; each request then hangs. */
        val priorities: MutableList<BleLink> = Collections.synchronizedList(mutableListOf())

        override suspend fun requestConnectionPriority(device: BleTransport.DeviceHandle, high: Boolean) {
            val asked = linkFor(device)
            if (asked.ended) return
            priorities += asked
            asked.over.join()
        }

        val notified = MutableSharedFlow<BleTransport.Notification>(extraBufferCapacity = 16)

        override fun currentLink(device: BleTransport.DeviceHandle): BleLink = link

        override suspend fun write(device: BleTransport.DeviceHandle, service: UUID, characteristic: UUID, data: ByteArray, withoutResponse: Boolean) {
            linkFor(device).whileUp(mayHaveArrived = true) {
                if (hung) awaitCancellation()
                holding?.let {
                    atTheRadio.complete(Unit)
                    // Android's own call can't be cut short.
                    withContext(NonCancellable) { it.await() }
                }
                failing?.let {
                    it.complete(Unit)
                    error("write failed")
                }
                written += data.toList()
            }
        }

        /** The DE1 answers no read. */
        @Volatile var hollow = false

        override suspend fun read(device: BleTransport.DeviceHandle, service: UUID, characteristic: UUID): ByteArray {
            if (hollow) {
                away = CompletableDeferred()
                error("no answer")
            }
            slowRead?.let {
                reading.complete(Unit)
                it.await()
            }
            return byteArrayOf(2, 0)
        }

        override fun scan(matches: (name: String) -> Boolean): Flow<BleTransport.ScanMatch> = emptyFlow()
        override suspend fun awaitAdvertisement(device: BleTransport.DeviceHandle, timeoutMs: Long) = true
        /** Connects from now on wait for it. */
        @Volatile var away: CompletableDeferred<Unit>? = null
        override suspend fun connect(device: BleTransport.DeviceHandle) {
            away?.await()
        }
        override suspend fun disconnect(device: BleTransport.DeviceHandle) {
            disconnects.incrementAndGet()
            newLink()
        }
        override fun connectionState(device: BleTransport.DeviceHandle): StateFlow<BleTransport.ConnState> = state
        override fun observe(device: BleTransport.DeviceHandle, service: UUID, characteristic: UUID): Flow<BleTransport.Notification> =
            notified.filter { it.characteristic == characteristic }
    }

    private val radio = FakeTransport()
    private val outputs: MutableList<String> = Collections.synchronizedList(mutableListOf())

    private val lines: MutableList<String> = Collections.synchronizedList(mutableListOf())

    private fun de1(test: suspend TestScope.(De1BleManager) -> Unit) {
        val m = De1BleManager(radio, CremaBridge(), BleSessionRecorder(ContextWrapper(null)), onCoreOutput = { outputs += it }, onStatus = { lines += it })
        m.connect(Handle("DE1", "AA:BB:CC:DD:EE:10"))
        try {
            waitUntil("the DE1 is ready", 10_000) { m.state.value == De1BleManager.State.READY }
            radio.written.clear()
            runTest { test(m) }
        } finally {
            m.close()
        }
    }

    private fun scale(test: suspend TestScope.(ScaleBleManager) -> Unit) {
        val m = ScaleBleManager(radio, CremaBridge(), BleSessionRecorder(ContextWrapper(null)), onCoreOutput = { outputs += it }, onStatus = {})
        m.connect(Handle("BOOKOO_SC 1111", "AA:AA:AA:AA:AA:01"), "BOOKOO_SC 1111")
        try {
            waitUntil("the scale is ready", 10_000) { m.state.value == ScaleBleManager.State.READY }
            radio.written.clear()
            outputs.clear()
            runTest { test(m) }
        } finally {
            m.close()
        }
    }

    /** [command]'s first try fails, and the link is lost while it waits for
     *  its retry: it ends there and then. */
    private suspend fun TestScope.lostBeforeTheRetry(command: suspend () -> Unit) = supervisorScope {
        val failed = CompletableDeferred<Unit>()
        radio.failing = failed
        val sent = async { command() }
        runCurrent()
        assertTrue(failed.isCompleted)
        advanceTimeBy(200)
        assertFalse(sent.isCompleted, "it waits for its retry")
        radio.failing = null
        radio.newLink()
        runCurrent()
        assertTrue(sent.isCompleted, "it waits on after its link's end")
        sent.await()
        assertEquals(emptyList(), radio.written)
    }

    @Test
    fun `a DE1 write waiting its turn never goes out on the next link`() = de1 { m ->
        val gate = CompletableDeferred<Unit>()
        val place = SettingWriteOrder().place(WriteTarget.De1ShotSettingsWhenIdle, listOf(5u), m.currentLink())
        var asked = false
        radio.slowRead = gate
        supervisorScope {
            val read = async { m.readState() }
            runCurrent()
            assertTrue(radio.reading.isCompleted)
            val start = async {
                m.writeCharacteristic(WriteTarget.De1ShotSettingsWhenIdle, byteArrayOf(5), beforeWrite = { asked = true; true }, order = place)
            }
            runCurrent()
            radio.newLink()
            runCurrent()
            radio.slowRead = null
            assertFailsWith<LinkEndedException> { read.await() }
            assertFalse(assertFailsWith<LinkEndedException> { start.await() }.mayHaveArrived)
        }
        assertEquals(emptyList(), radio.written)
        assertFalse(asked, "a power request's token is spent only on a link that is there")
        assertEquals(SettingWriteOrder.Drop.REFUSED, place?.dropped, "the core hears that it surely wasn't written")
        m.writeCharacteristic(WriteTarget.De1RequestedState, byteArrayOf(5), beforeWrite = { true })
        assertEquals(listOf(listOf<Byte>(5)), radio.written)
    }

    @Test
    fun `a DE1 write or stop is never retried on the next link`() = de1 { m ->
        for (urgent in listOf(false, true)) lostBeforeTheRetry {
            val e = assertFailsWith<LinkEndedException> { m.writeCharacteristic(WriteTarget.De1RequestedState, byteArrayOf(5), urgent = urgent) }
            assertTrue(e.mayHaveArrived, "its first try may have")
        }
    }

    @Test
    fun `a scale command is never retried on the next link`() = scale { m ->
        lostBeforeTheRetry { assertTrue(assertFailsWith<LinkEndedException> { m.writeCommand(byteArrayOf(3, 10, 1)) }.mayHaveArrived) }
        m.writeCommand(byteArrayOf(3, 10, 1))
        assertEquals(1, radio.written.size)
    }

    @Test
    fun `a third timeout in a row, which ends the link, may still have arrived`() = de1 { m ->
        supervisorScope {
            for (n in 1..3) {
                radio.hung = true
                val sent = async { m.writeCharacteristic(WriteTarget.De1ProfileHeader, ByteArray(5)) }
                val e = assertFails { sent.await() }
                if (n < 3) assertIs<De1WriteFailedException>(e) else assertTrue(assertIs<LinkEndedException>(e).mayHaveArrived)
            }
        }
        assertEquals(1, radio.disconnects.get())
    }

    /** Android may take seconds to answer one, and holds the DE1 meanwhile. */
    @Test
    fun `a connection priority request gives way to a stop, and is only for the link it was asked on`() = de1 { m ->
        val link = m.currentLink()
        m.setConnectionPriority(high = true)
        waitUntil("the request", 5_000) { radio.priorities.isNotEmpty() }
        m.writeCharacteristic(WriteTarget.De1RequestedState, byteArrayOf(2), urgent = true)
        assertTrue(lines.any { "preempted: DE1 connection priority" in it }, "$lines")
        assertEquals(listOf(listOf<Byte>(2)), radio.written)
        assertEquals(listOf(link), radio.priorities)
        repeat(200) {
            val asked = m.currentLink()
            m.setConnectionPriority(high = true)
            radio.newLink()
            assertTrue(radio.priorities.none { p -> p === m.currentLink() }, "asked of the next link")
            radio.priorities.removeAll { p -> p === asked }
        }
    }

    /** Three failures in a row close a link: commands of a lost one say
     *  nothing about the next, and must not cut its connect. */
    @Test
    fun `commands dropped with their link don't count against the next one`() {
        de1 { m ->
            repeat(4) { lostBeforeTheRetry { runCatching { m.writeCharacteristic(WriteTarget.De1RequestedState, byteArrayOf(5)) } } }
            assertEquals(0, radio.disconnects.get())
        }
        scale { m ->
            repeat(4) { lostBeforeTheRetry { runCatching { m.writeCommand(byteArrayOf(3, 10, 1)) } } }
            assertTrue(outputs.none { "ScaleLinkDead" in it }, "$outputs")
        }
    }

    /** Android's call was under way as the link was lost, and says "written"
     *  or "failed" once the next link is up. */
    @Test
    fun `a write that ends after its link changes nothing`() {
        for (fails in listOf(false, true)) {
            de1 { m ->
                outputs.clear()
                repeat(3) {
                    val e = lostAtTheRadio(fails) { m.writeCharacteristic(WriteTarget.De1ProfileHeader, ByteArray(5), ackUploadId = { error("acked") }) }
                    assertTrue(assertIs<LinkEndedException>(e).mayHaveArrived)
                }
                assertEquals(emptyList(), outputs)
                assertEquals(0, radio.disconnects.get(), "the next link stays up")
            }
            scale { m ->
                repeat(3) {
                    val e = lostAtTheRadio(fails) { m.writeCommand(byteArrayOf(3, 10, 1)) }
                    assertTrue(assertIs<LinkEndedException>(e).mayHaveArrived)
                }
                assertEquals(emptyList(), outputs)
            }
        }
    }

    private suspend fun TestScope.lostAtTheRadio(fails: Boolean, command: suspend () -> Unit): Throwable? = supervisorScope {
        val answer = CompletableDeferred<Unit>()
        radio.holding = answer
        radio.atTheRadio = CompletableDeferred()
        val sent = async { command() }
        runCurrent()
        assertTrue(radio.atTheRadio.isCompleted)
        radio.newLink()
        radio.holding = null
        radio.failing = if (fails) CompletableDeferred() else null
        answer.complete(Unit)
        runCatching { sent.await() }.exceptionOrNull().also { radio.failing = null }
    }

    /** Values wait in the stream's buffer while a collector is busy. */
    @Test
    fun `a value from a lost link reaches nobody`() {
        de1 { m ->
            fun state(value: Int, link: BleLink) = BleTransport.Notification(De1Uuids.STATE_INFO, byteArrayOf(value.toByte(), 0), 1, link)
            assertEquals(2, m.latestStateByte)
            outputs.clear()
            val old = m.currentLink()
            radio.newLink()
            radio.notified.emit(state(4, old))
            radio.notified.emit(state(5, m.currentLink()))
            waitUntil("the new link's value", 5_000) { m.latestStateByte == 5 }
            assertTrue(outputs.none { "Espresso" in it }, "$outputs")
        }
        scale { m ->
            fun weight(grams: Int, link: BleLink): BleTransport.Notification {
                val p = ByteArray(20)
                val c = grams * 100
                intArrayOf(0x03, 0x0B, 0, 0, 0, 0, '+'.code, c shr 16, c shr 8, c).forEachIndexed { i, b -> p[i] = b.toByte() }
                p[19] = p.take(19).fold(0) { x, b -> x xor b.toInt() }.toByte()
                return BleTransport.Notification(SimulatedDevice.uuid16("ff11"), p, 1, link)
            }
            val old = m.currentLink()
            radio.newLink()
            radio.notified.emit(weight(77, old))
            radio.notified.emit(weight(33, m.currentLink()))
            waitUntil("the new link's weight", 5_000) { outputs.any { "33.0" in it } }
            assertTrue(outputs.none { "77.0" in it }, "$outputs")
        }
    }

    @Test
    fun `a flash step from a lost link leaves the next one's subscription there`() = de1 { m ->
        val frames = Collections.synchronizedList(mutableListOf<Byte>())
        val old = m.currentLink()
        radio.newLink()
        m.firmwareSubscribeFwMap { frames += it[0] }
        withContext(old) { assertFailsWith<LinkEndedException> { m.firmwareSubscribeFwMap { error("old") } } }
        waitUntil("the frame", 5_000) {
            radio.notified.tryEmit(BleTransport.Notification(De1Uuids.FW_MAP_REQUEST, byteArrayOf(7), 1, m.currentLink()))
            frames.isNotEmpty()
        }
    }

    /** What the core does as it hears of a loss: it withdraws a waiting stop. */
    private fun losses() = outputs.count { "CancelStop" in it }

    @Test
    fun `each link that fed the core is lost once, its setup finished or not`() {
        radio.hollow = true // subscribed, then no state on a read: the setup fails
        val m = De1BleManager(radio, CremaBridge(), BleSessionRecorder(ContextWrapper(null)), onCoreOutput = { outputs += it }, onStatus = {})
        m.connect(Handle("DE1", "AA:BB:CC:DD:EE:10"))
        try {
            // Told as it fails, not when the DE1 is next there.
            waitUntil("the failed setup is told", 10_000) { losses() > 0 }
            radio.hollow = false
            radio.away!!.complete(Unit)
            waitUntil("the DE1 is ready", 20_000) { m.state.value == De1BleManager.State.READY }
            val before = losses()
            assertEquals(radio.disconnects.get(), before, "one for each failed setup")
            radio.state.value = BleTransport.ConnState.FAILED
            waitUntil("the drop is told", 10_000) { losses() > before }
            radio.state.value = BleTransport.ConnState.CONNECTED
            waitUntil("the DE1 is ready again", 20_000) { m.state.value == De1BleManager.State.READY }
            assertEquals(before + 1, losses())
        } finally {
            m.close()
        }
    }

    /** Submitted on one link, handed to the manager only when the next is up. */
    @Test
    fun `work from an ended link is refused at once`() {
        de1 { m ->
            val old = m.currentLink()
            radio.newLink()
            withContext(old) {
                for (urgent in listOf(false, true)) {
                    assertFailsWith<LinkEndedException> { m.writeCharacteristic(WriteTarget.De1RequestedState, byteArrayOf(5), urgent = urgent) }
                }
                assertFailsWith<LinkEndedException> { m.readState() }
                assertFailsWith<LinkEndedException> { m.firmwareWrite(WriteTarget.De1MmrWrite, byteArrayOf(1)) }
            }
            assertEquals(emptyList(), radio.written)
        }
        scale { m ->
            val old = m.currentLink()
            radio.newLink()
            assertFalse(assertFailsWith<LinkEndedException> { withContext(old) { m.writeCommand(byteArrayOf(3, 10, 1)) } }.mayHaveArrived)
            assertEquals(emptyList(), radio.written)
        }
    }
}
