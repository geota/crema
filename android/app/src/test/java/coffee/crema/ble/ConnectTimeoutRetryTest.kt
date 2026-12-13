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
        /** Advertisement waits that hear nothing. */
        private val unseenOn: Set<Int> = emptySet(),
    ) : BleTransport {
        val connects = AtomicInteger()
        val advertWaits = AtomicInteger()
        val disconnects = AtomicInteger()
        /** Every attempt's request for the radio, in order. */
        val requests: MutableList<LinkRequest> = Collections.synchronizedList(mutableListOf())
        private val state = MutableStateFlow(BleTransport.ConnState.DISCONNECTED)
        override suspend fun <T> admit(request: LinkRequest, release: suspend () -> Unit, block: suspend () -> T): T {
            requests += request
            return super.admit(request, release, block)
        }
        override fun scan(matches: (name: String) -> Boolean): Flow<BleTransport.ScanMatch> = emptyFlow()
        override suspend fun awaitAdvertisement(device: BleTransport.DeviceHandle, timeoutMs: Long): Boolean {
            return advertWaits.incrementAndGet() !in unseenOn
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
            assertTrue(t.requests.all { it.role == LinkRole.DE1 && it.admission is Admission.Sighted }, "${t.requests}")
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
            // Each in its own place in the radio's queue: the cup scale first.
            assertTrue(cupT.requests.all { it.role == LinkRole.CUP_SCALE }, "${cupT.requests}")
            assertTrue(doseT.requests.all { it.role == LinkRole.DOSE_SCALE }, "${doseT.requests}")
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
            // One short direct connect (Decenza's 4 s), first in the queue.
            assertEquals(LinkRequest(LinkRole.CUP_SCALE, t.requests[2].device, Admission.Direct(LinkScheduler.USER_RETRY_MS), urgent = true), t.requests[2])
        } finally {
            m.close()
        }
    }

    @Test
    fun `a kick still waits for the scale to advertise, first in the radio's queue`() {
        val status = Collections.synchronizedList(mutableListOf<String>())
        // Attempt 1 hangs until its bound; the app comes back meanwhile.
        val t = FakeTransport(hangOn = setOf(1))
        val m = scale(t, status, attemptMs = 300)
        try {
            m.autoReconnectEnabled = true
            m.connect(Handle("BOOKOO_SC 1111", "AA:AA:AA:AA:AA:01"), "BOOKOO_SC 1111")
            val deadline = System.currentTimeMillis() + 10_000
            while (t.connects.get() < 1 && System.currentTimeMillis() < deadline) Thread.sleep(10)
            assertEquals(ReconnectKicker.Result.RESET_PENDING, m.kickReconnect(ReconnectTrigger.FOREGROUND))
            assertTrue(await(m.state, ScaleBleManager.State.READY), status.joinToString("\n"))
            assertEquals(2, t.requests.size, "${t.requests}")
            val (first, kicked) = t.requests
            assertTrue(first.admission is Admission.Sighted && !first.urgent, "$first")
            assertTrue(kicked.admission is Admission.Sighted && kicked.urgent, "no direct connect on a kick: $kicked")
        } finally {
            m.close()
        }
    }

    @Test
    fun `a remembered scale not heard advertising gets one short direct connect at once`() {
        val status = Collections.synchronizedList(mutableListOf<String>())
        // Codex #1062: a Bookoo that advertises rarely (or a screen-off scan
        // that hears nothing) used to wait ~3 min for the autoConnect tier.
        val t = FakeTransport(unseenOn = setOf(1))
        val m = scale(t, status)
        try {
            m.connect(Handle("BOOKOO_SC 1111", "AA:AA:AA:AA:AA:01"), "BOOKOO_SC 1111")
            assertTrue(await(m.state, ScaleBleManager.State.READY), status.joinToString("\n"))
            assertEquals(1, t.connects.get())
            assertEquals(2, t.requests.size, "${t.requests}")
            assertEquals(Admission.Sighted(ScaleBleManager.QUICK_SIGHTING_WAIT_MS), t.requests[0].admission, "a launch looks only briefly")
            assertEquals(Admission.Direct(LinkScheduler.USER_RETRY_MS), t.requests[1].admission, "through the slot, capped short")
            assertEquals(LinkRole.CUP_SCALE, t.requests[1].role)
        } finally {
            m.close()
        }
    }

    @Test
    fun `the user's Retry with no session connects directly on its first attempt`() {
        val status = Collections.synchronizedList(mutableListOf<String>())
        val t = FakeTransport()
        val m = scale(t, status)
        try {
            m.connect(Handle("BOOKOO_SC 1111", "AA:AA:AA:AA:AA:01"), "BOOKOO_SC 1111", userRetry = true)
            assertTrue(await(m.state, ScaleBleManager.State.READY), status.joinToString("\n"))
            assertEquals(LinkRequest(LinkRole.CUP_SCALE, t.requests[0].device, Admission.Direct(LinkScheduler.USER_RETRY_MS), urgent = true), t.requests[0])
            assertEquals(0, t.advertWaits.get())
        } finally {
            m.close()
        }
    }

    @Test
    fun `the user's Retry during the backoff makes the attempt it wakes direct`() {
        val status = Collections.synchronizedList(mutableListOf<String>())
        val t = FakeTransport(timeoutOn = setOf(1))
        val m = scale(t, status)
        try {
            m.autoReconnectEnabled = true
            m.connect(Handle("BOOKOO_SC 1111", "AA:AA:AA:AA:AA:01"), "BOOKOO_SC 1111")
            val deadline = System.currentTimeMillis() + 10_000
            while (m.reconnectPhase != ReconnectKicker.Phase.WAITING && System.currentTimeMillis() < deadline) Thread.sleep(5)
            assertEquals(ReconnectKicker.Phase.WAITING, m.reconnectPhase)
            assertEquals(ReconnectKicker.Result.KICKED, m.kickReconnect(ReconnectTrigger.USER_RETRY))
            assertTrue(await(m.state, ScaleBleManager.State.READY), status.joinToString("\n"))
            assertEquals(2, t.requests.size, "${t.requests}")
            assertEquals(Admission.Direct(LinkScheduler.USER_RETRY_MS), t.requests[1].admission)
        } finally {
            m.close()
        }
    }

    @Test
    fun `a kick looks briefly and tries the address from a fresh miss count`() {
        val status = Collections.synchronizedList(mutableListOf<String>())
        // Unheard three times; the first direct try times out.
        val t = FakeTransport(unseenOn = setOf(1, 2, 3), timeoutOn = setOf(1))
        val m = scale(t, status)
        try {
            m.autoReconnectEnabled = true
            m.connect(Handle("BOOKOO_SC 1111", "AA:AA:AA:AA:AA:01"), "BOOKOO_SC 1111")
            val deadline = System.currentTimeMillis() + 15_000
            while ((t.requests.size < 3 || m.reconnectPhase != ReconnectKicker.Phase.WAITING) && System.currentTimeMillis() < deadline) Thread.sleep(5)
            assertEquals(3, t.requests.size, "${t.requests}")
            // Miss 2 waited the full look and no direct try followed.
            assertEquals(Admission.Sighted(LinkScheduler.SIGHTING_WAIT_MS), t.requests[2].admission)
            assertEquals(ReconnectKicker.Result.KICKED, m.kickReconnect(ReconnectTrigger.FOREGROUND))
            assertTrue(await(m.state, ScaleBleManager.State.READY), status.joinToString("\n"))
            // Miss 3 would have waited again; the kick's is a first miss.
            assertEquals(5, t.requests.size, "${t.requests}")
            assertEquals(Admission.Sighted(ScaleBleManager.QUICK_SIGHTING_WAIT_MS), t.requests[3].admission)
            assertEquals(Admission.Direct(LinkScheduler.USER_RETRY_MS), t.requests[4].admission)
        } finally {
            m.close()
        }
    }
}
