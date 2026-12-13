package coffee.crema.ble

import android.content.ContextWrapper
import coffee.crema.core.CremaBridge
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.emptyFlow
import java.util.Collections
import java.util.UUID
import java.util.concurrent.atomic.AtomicInteger
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue

/**
 * A connect that times out is a failed attempt, never the end of the session
 * (owner report 2026-12-11: two Bookoo scales "rarely re-connect").
 *
 * Nordic's `ConnectionOptions.Direct(timeout)` throws a
 * `TimeoutCancellationException` when an absent or asleep device never
 * answers. The shared reconnect supervisor used to rethrow every
 * `CancellationException`, so that one timeout ended the session silently —
 * for the DE1 and both scales. Here each manager's first connect throws one,
 * and the session goes on to connect.
 */
class ConnectTimeoutRetryTest {

    private class Handle(override val name: String?, override val address: String) : BleTransport.DeviceHandle

    /**
     * A link that comes up at once, except that the connects in [timeoutOn]
     * throw a real TimeoutCancellationException and those in [hangOn] never
     * return. Counts connects, advertisement waits and teardowns.
     */
    private open class FakeTransport(
        private val timeoutOn: Set<Int> = emptySet(),
        private val hangOn: Set<Int> = emptySet(),
    ) : BleTransport {
        val connects = AtomicInteger()
        val advertWaits = AtomicInteger()
        val disconnects = AtomicInteger()
        private val state = MutableStateFlow(BleTransport.ConnState.DISCONNECTED)
        override fun scan(matches: (name: String) -> Boolean): Flow<BleTransport.ScanMatch> = emptyFlow()
        override suspend fun awaitAdvertisement(device: BleTransport.DeviceHandle, timeoutMs: Long): Boolean {
            advertWaits.incrementAndGet()
            return true
        }
        override suspend fun connect(device: BleTransport.DeviceHandle) {
            val n = connects.incrementAndGet()
            if (n in timeoutOn) throw strayTimeout()
            if (n in hangOn) awaitCancellation()
            state.value = BleTransport.ConnState.CONNECTED
        }
        override suspend fun disconnect(device: BleTransport.DeviceHandle) {
            disconnects.incrementAndGet()
        }
        override fun connectionState(device: BleTransport.DeviceHandle): StateFlow<BleTransport.ConnState> = state
        override fun observe(device: BleTransport.DeviceHandle, service: UUID, characteristic: UUID): Flow<BleTransport.Notification> =
            emptyFlow()
        override suspend fun write(device: BleTransport.DeviceHandle, service: UUID, characteristic: UUID, data: ByteArray, withoutResponse: Boolean) {}
        // StateInfo: Idle, Ready — the DE1's required seed read answers.
        override suspend fun read(device: BleTransport.DeviceHandle, service: UUID, characteristic: UUID): ByteArray =
            byteArrayOf(2, 0)
    }

    private fun <S> await(state: StateFlow<S>, want: S, timeoutMs: Long = 10_000): Boolean {
        val deadline = System.currentTimeMillis() + timeoutMs
        while (System.currentTimeMillis() < deadline) {
            if (state.value == want) return true
            Thread.sleep(10)
        }
        return false
    }

    private fun scale(t: BleTransport, status: MutableList<String>, slot: ScaleSlot = ScaleSlot.CUP, attemptMs: Long = 20_000) =
        ScaleBleManager(
            transport = t,
            bridge = CremaBridge(), // the host build of the core
            recorder = BleSessionRecorder(ContextWrapper(null)),
            onCoreOutput = {},
            onStatus = { status += it },
            slot = slot,
            connectAttemptTimeoutMs = attemptMs,
        )

    @Test
    fun `the DE1 reconnects after its first connect times out`() {
        val status = Collections.synchronizedList(mutableListOf<String>())
        val t = FakeTransport(timeoutOn = setOf(1))
        val m = De1BleManager(
            transport = t,
            bridge = CremaBridge(),
            recorder = BleSessionRecorder(ContextWrapper(null)),
            onCoreOutput = {},
            onStatus = { status += it },
        )
        try {
            m.connect(Handle("DE1", "AA:BB:CC:DD:EE:10"))
            assertTrue(await(m.state, De1BleManager.State.READY), status.joinToString("\n"))
            assertEquals(2, t.connects.get())
            assertTrue(status.any { "connection failed" in it }, "the timeout is said, not swallowed")
        } finally {
            m.close()
        }
    }

    @Test
    fun `a scale reconnects after its first connect times out, and waits for its advert every time`() {
        val status = Collections.synchronizedList(mutableListOf<String>())
        val t = FakeTransport(timeoutOn = setOf(1))
        val m = scale(t, status)
        try {
            m.connect(Handle("BOOKOO_SC 1111", "AA:AA:AA:AA:AA:01"), "BOOKOO_SC 1111")
            assertTrue(await(m.state, ScaleBleManager.State.READY), status.joinToString("\n"))
            assertEquals(2, t.connects.get())
            // Every attempt looks for the scale first, the first one too: a
            // connect to an absent scale holds the radio (Decenza #1303).
            assertEquals(2, t.advertWaits.get())
            assertTrue(t.disconnects.get() >= 1, "the failed attempt's GATT was closed")
        } finally {
            m.close()
        }
    }

    @Test
    fun `both scales recover from a timed-out connect on their own`() {
        val status = Collections.synchronizedList(mutableListOf<String>())
        val cupT = FakeTransport(timeoutOn = setOf(1))
        val doseT = FakeTransport(timeoutOn = setOf(1))
        val cup = scale(cupT, status, ScaleSlot.CUP)
        val dose = scale(doseT, status, ScaleSlot.DOSE)
        try {
            cup.connect(Handle("BOOKOO_SC 1111", "AA:AA:AA:AA:AA:01"), "BOOKOO_SC 1111")
            dose.connect(Handle("BOOKOO_SC 2222", "AA:AA:AA:AA:AA:02"), "BOOKOO_SC 2222")
            assertTrue(await(cup.state, ScaleBleManager.State.READY), status.joinToString("\n"))
            assertTrue(await(dose.state, ScaleBleManager.State.READY), status.joinToString("\n"))
        } finally {
            cup.close()
            dose.close()
        }
    }

    @Test
    fun `a connect that never returns is bounded and retried`() {
        val status = Collections.synchronizedList(mutableListOf<String>())
        val t = FakeTransport(hangOn = setOf(1))
        val m = scale(t, status, attemptMs = 300)
        try {
            m.connect(Handle("BOOKOO_SC 1111", "AA:AA:AA:AA:AA:01"), "BOOKOO_SC 1111")
            assertTrue(await(m.state, ScaleBleManager.State.READY), status.joinToString("\n"))
            assertEquals(2, t.connects.get())
            assertTrue(status.any { "did not connect within" in it }, status.joinToString("\n"))
        } finally {
            m.close()
        }
    }

    @Test
    fun `a user retry abandons a stuck scale connect and connects directly`() {
        val status = Collections.synchronizedList(mutableListOf<String>())
        // Attempt 1 times out; attempt 2 (a re-connect) hangs until the retry.
        val t = FakeTransport(timeoutOn = setOf(1), hangOn = setOf(2))
        val m = scale(t, status)
        try {
            m.autoReconnectEnabled = true
            m.connect(Handle("BOOKOO_SC 1111", "AA:AA:AA:AA:AA:01"), "BOOKOO_SC 1111")
            val deadline = System.currentTimeMillis() + 10_000
            while (t.connects.get() < 2 && System.currentTimeMillis() < deadline) Thread.sleep(10)
            assertEquals(2, t.connects.get())
            Thread.sleep(50)
            assertEquals(ReconnectKicker.Result.KICKED, m.kickReconnect(ReconnectTrigger.USER_RETRY))
            assertTrue(await(m.state, ScaleBleManager.State.READY), status.joinToString("\n"))
            assertEquals(3, t.connects.get())
            // The user's Retry connected directly: only attempts 1 and 2 looked first.
            assertEquals(2, t.advertWaits.get())
        } finally {
            m.close()
        }
    }
}
