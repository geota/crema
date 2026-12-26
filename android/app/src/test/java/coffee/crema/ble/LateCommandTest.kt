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
import kotlin.test.assertTrue
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.supervisorScope
import kotlinx.coroutines.withContext

/**
 * A command is for the link its device had as it was given (owner,
 * 2026-12-25): the managers keep the whole of it on that link ([BleLink]), its
 * wait for a turn and its retry too. What a link's end does to it in the
 * transport itself is [BackgroundLinkLossTest]'s.
 */
class LateCommandTest {
    private class Handle(override val name: String, override val address: String) : BleTransport.DeviceHandle

    /** A new [link] is up as soon as the old one is lost. */
    private class FakeTransport : BleTransport {
        @Volatile var link = TestLink()

        fun newLink() {
            link.ended = true
            link = TestLink()
        }

        val disconnects = AtomicInteger()
        val written: MutableList<List<Byte>> = Collections.synchronizedList(mutableListOf())

        /** Writes fail and then complete it. */
        @Volatile var failing: CompletableDeferred<Unit>? = null

        /** Writes complete it and then never return. */
        @Volatile var hanging: CompletableDeferred<Unit>? = null

        /** Reads wait for it, having completed [reading]. */
        @Volatile var slowRead: CompletableDeferred<Unit>? = null
        val reading = CompletableDeferred<Unit>()
        private val state = MutableStateFlow(BleTransport.ConnState.CONNECTED)

        override fun currentLink(device: BleTransport.DeviceHandle): BleLink = link

        override suspend fun write(device: BleTransport.DeviceHandle, service: UUID, characteristic: UUID, data: ByteArray, withoutResponse: Boolean) {
            linkFor(device).checkUp()
            hanging?.let {
                it.complete(Unit)
                awaitCancellation()
            }
            failing?.let {
                it.complete(Unit)
                error("write failed")
            }
            written += data.toList()
        }

        override suspend fun read(device: BleTransport.DeviceHandle, service: UUID, characteristic: UUID): ByteArray {
            slowRead?.let {
                reading.complete(Unit)
                it.await()
            }
            return byteArrayOf(2, 0)
        }

        override fun scan(matches: (name: String) -> Boolean): Flow<BleTransport.ScanMatch> = emptyFlow()
        override suspend fun awaitAdvertisement(device: BleTransport.DeviceHandle, timeoutMs: Long) = true
        override suspend fun connect(device: BleTransport.DeviceHandle) = Unit
        override suspend fun disconnect(device: BleTransport.DeviceHandle) {
            disconnects.incrementAndGet()
        }
        override fun connectionState(device: BleTransport.DeviceHandle): StateFlow<BleTransport.ConnState> = state
        override fun observe(device: BleTransport.DeviceHandle, service: UUID, characteristic: UUID): Flow<BleTransport.Notification> = emptyFlow()
    }

    private val radio = FakeTransport()
    private val outputs: MutableList<String> = Collections.synchronizedList(mutableListOf())

    private fun de1(test: suspend (De1BleManager) -> Unit) {
        val m = De1BleManager(radio, CremaBridge(), BleSessionRecorder(ContextWrapper(null)), onCoreOutput = { outputs += it }, onStatus = {})
        m.connect(Handle("DE1", "AA:BB:CC:DD:EE:10"))
        try {
            waitUntil("the DE1 is ready", 10_000) { m.state.value == De1BleManager.State.READY }
            radio.written.clear()
            runBlocking { test(m) }
        } finally {
            m.close()
        }
    }

    private fun scale(test: suspend (ScaleBleManager) -> Unit) {
        val m = ScaleBleManager(radio, CremaBridge(), BleSessionRecorder(ContextWrapper(null)), onCoreOutput = { outputs += it }, onStatus = {})
        m.connect(Handle("BOOKOO_SC 1111", "AA:AA:AA:AA:AA:01"), "BOOKOO_SC 1111")
        try {
            waitUntil("the scale is ready", 10_000) { m.state.value == ScaleBleManager.State.READY }
            radio.written.clear()
            outputs.clear()
            runBlocking { test(m) }
        } finally {
            m.close()
        }
    }

    /** [command]'s first try fails, and the link is lost before its retry. */
    private suspend fun lostBeforeTheRetry(command: suspend () -> Unit) = supervisorScope {
        val failed = CompletableDeferred<Unit>()
        radio.failing = failed
        val sent = async(Dispatchers.Default) { command() }
        failed.await()
        radio.failing = null
        radio.newLink()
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
            val read = async(Dispatchers.Default) { m.readState() }
            radio.reading.await()
            // Undispatched: it waits behind the read by the next line.
            val start = async(Dispatchers.Unconfined, CoroutineStart.UNDISPATCHED) {
                m.writeCharacteristic(WriteTarget.De1ShotSettingsWhenIdle, byteArrayOf(5), beforeWrite = { asked = true; true }, order = place)
            }
            radio.newLink()
            radio.slowRead = null
            gate.complete(Unit)
            read.await()
            assertFailsWith<LinkEndedException> { start.await() }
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
            assertTrue(e.mayHaveArrived, "the first try may have")
        }
    }

    @Test
    fun `a scale command is never retried on the next link`() = scale { m ->
        lostBeforeTheRetry { assertTrue(assertFailsWith<LinkEndedException> { m.writeCommand(byteArrayOf(3, 10, 1)) }.mayHaveArrived) }
        m.writeCommand(byteArrayOf(3, 10, 1))
        assertEquals(1, radio.written.size)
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

    /** A write that never returns times out after 5 s; by then the DE1 may be
     *  on its next link, and that one must stay up. */
    @Test
    fun `writes timing out on a lost link don't close the next one`() = de1 { m ->
        val old = radio.link
        supervisorScope {
            // Stops: each on its own, not one behind the other.
            val writes = List(3) {
                val inFlight = CompletableDeferred<Unit>()
                radio.hanging = inFlight
                async(Dispatchers.Default + old) { m.writeCharacteristic(WriteTarget.De1RequestedState, byteArrayOf(2), urgent = true) }
                    .also { inFlight.await() }
            }
            radio.newLink()
            writes.forEach { assertFails { it.await() } }
        }
        assertEquals(0, radio.disconnects.get())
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
