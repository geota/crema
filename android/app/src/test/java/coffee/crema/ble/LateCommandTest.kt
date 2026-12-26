package coffee.crema.ble

import android.content.ContextWrapper
import coffee.crema.core.CremaBridge
import coffee.crema.core.WriteTarget
import coffee.crema.waitUntil
import java.util.Collections
import java.util.UUID
import java.util.concurrent.atomic.AtomicInteger
import kotlin.coroutines.AbstractCoroutineContextElement
import kotlin.coroutines.CoroutineContext
import kotlin.coroutines.coroutineContext
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertTrue
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.supervisorScope
import kotlinx.coroutines.withContext

/**
 * A command is for the link its device had as it was given (owner,
 * 2026-12-25): the managers bind the whole of it to that link, its wait for a
 * turn and its retry too ([BleTransport.onCurrentLink]). What a link's end does
 * to it in the transport itself is [BackgroundLinkLossTest]'s.
 */
class LateCommandTest {
    private class Handle(override val name: String, override val address: String) : BleTransport.DeviceHandle

    /** A new [link] is up as soon as the old one is lost. */
    private class FakeTransport : BleTransport {
        class On(val link: Int) : AbstractCoroutineContextElement(On) {
            companion object Key : CoroutineContext.Key<On>
        }

        val link = AtomicInteger(1)
        val disconnects = AtomicInteger()
        val written: MutableList<List<Byte>> = Collections.synchronizedList(mutableListOf())

        /** Writes fail and then complete it. */
        @Volatile var failing: CompletableDeferred<Unit>? = null

        /** Reads wait for it, having completed [reading]. */
        @Volatile var slowRead: CompletableDeferred<Unit>? = null
        val reading = CompletableDeferred<Unit>()
        private val state = MutableStateFlow(BleTransport.ConnState.CONNECTED)

        override suspend fun <T> onCurrentLink(device: BleTransport.DeviceHandle, block: suspend () -> T): T =
            withContext(On(link.get())) { block() }

        override suspend fun write(device: BleTransport.DeviceHandle, service: UUID, characteristic: UUID, data: ByteArray, withoutResponse: Boolean) {
            val on = coroutineContext[On]?.link
            if (on != null && on != link.get()) throw LinkEndedException("lost")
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
        radio.link.incrementAndGet()
        assertTrue(assertFailsWith<LinkEndedException> { sent.await() }.mayHaveArrived, "its first try may have arrived")
        assertEquals(emptyList(), radio.written)
    }

    @Test
    fun `a DE1 write waiting its turn never goes out on the next link`() = de1 { m ->
        val gate = CompletableDeferred<Unit>()
        radio.slowRead = gate
        supervisorScope {
            val read = async(Dispatchers.Default) { m.readState() }
            radio.reading.await()
            // Undispatched: it waits behind the read by the next line.
            val start = async(Dispatchers.Unconfined, CoroutineStart.UNDISPATCHED) {
                m.writeCharacteristic(WriteTarget.De1RequestedState, byteArrayOf(5), beforeWrite = { true })
            }
            radio.link.incrementAndGet()
            radio.slowRead = null
            gate.complete(Unit)
            read.await()
            assertEquals(false, assertFailsWith<LinkEndedException> { start.await() }.mayHaveArrived)
        }
        assertEquals(emptyList(), radio.written)
        m.writeCharacteristic(WriteTarget.De1RequestedState, byteArrayOf(5), beforeWrite = { true })
        assertEquals(listOf(listOf<Byte>(5)), radio.written)
    }

    @Test
    fun `a DE1 write or stop is never retried on the next link`() = de1 { m ->
        lostBeforeTheRetry { m.writeCharacteristic(WriteTarget.De1RequestedState, byteArrayOf(5)) }
        lostBeforeTheRetry { m.writeCharacteristic(WriteTarget.De1RequestedState, byteArrayOf(2), urgent = true) }
    }

    @Test
    fun `a scale command is never retried on the next link`() = scale { m ->
        lostBeforeTheRetry { m.writeCommand(byteArrayOf(3, 10, 1)) }
        assertTrue(m.writeCommand(byteArrayOf(3, 10, 1)))
        assertEquals(1, radio.written.size)
    }

    /** Three failures in a row close a link: commands of a lost one say
     *  nothing about the next, and must not cut its connect. */
    @Test
    fun `commands dropped with their link don't count against the next one`() {
        de1 { m ->
            repeat(4) { lostBeforeTheRetry { m.writeCharacteristic(WriteTarget.De1RequestedState, byteArrayOf(5)) } }
            assertEquals(0, radio.disconnects.get())
        }
        scale { m ->
            repeat(4) { lostBeforeTheRetry { m.writeCommand(byteArrayOf(3, 10, 1)) } }
            assertTrue(outputs.none { "ScaleLinkDead" in it }, "$outputs")
        }
    }
}
