package coffee.crema.ble

import android.content.ContextWrapper
import coffee.crema.core.CremaBridge
import coffee.crema.waitUntil
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.withTimeoutOrNull
import java.util.Collections
import java.util.UUID
import java.util.concurrent.atomic.AtomicInteger
import kotlin.test.Test
import kotlin.test.assertEquals

/** An Acaia can stay silent until the MTU has been exchanged, before the
 *  subscription (Acaia protocol §2.3). No other scale is asked. */
class ScaleMtuTest {

    private class Handle(override val name: String) : BleTransport.DeviceHandle {
        override val address = "AA:AA:AA:AA:AA:10"
    }

    /** Records what the manager does with the link, in order. Every attempt
     *  is capped at [capMs], as the radio's scheduler does. */
    private class FakeTransport(
        private val capMs: Long = 10_000,
        private val mtu: suspend () -> Int? = { 247 },
    ) : BleTransport {
        val events: MutableList<String> = Collections.synchronizedList(mutableListOf())
        private val state = MutableStateFlow(BleTransport.ConnState.DISCONNECTED)
        /** Subscribing throws this many times. */
        @Volatile var failSubscribes = 0
        fun drop() { state.value = BleTransport.ConnState.FAILED }

        override suspend fun <T> admit(request: LinkRequest, release: suspend () -> Unit, block: suspend () -> T): T {
            var done: Result<T>? = null
            withTimeoutOrNull(capMs) { done = Result.success(block()) }
            return done?.getOrThrow() ?: run {
                release()
                throw BleLinkException("over the cap")
            }
        }
        override fun scan(matches: (name: String) -> Boolean): Flow<BleTransport.ScanMatch> = emptyFlow()
        override suspend fun awaitAdvertisement(device: BleTransport.DeviceHandle, timeoutMs: Long) = true
        override suspend fun connect(device: BleTransport.DeviceHandle) {
            events += "connect"
            state.value = BleTransport.ConnState.CONNECTED
        }
        override suspend fun disconnect(device: BleTransport.DeviceHandle) {
            events += "close"
            state.value = BleTransport.ConnState.DISCONNECTED
        }
        override fun connectionState(device: BleTransport.DeviceHandle): StateFlow<BleTransport.ConnState> = state
        override suspend fun requestLargeMtu(device: BleTransport.DeviceHandle): Int? {
            events += "mtu"
            // Any failure is null, a cancel too, as in NordicBleTransport.
            return runCatching { mtu() }.getOrNull()
        }
        override fun observe(device: BleTransport.DeviceHandle, service: UUID, characteristic: UUID): Flow<BleTransport.Notification> {
            if (failSubscribes > 0) {
                failSubscribes--
                error("no such characteristic")
            }
            events += "subscribe"
            return emptyFlow()
        }
        override suspend fun write(device: BleTransport.DeviceHandle, service: UUID, characteristic: UUID, data: ByteArray, withoutResponse: Boolean) {}
        override suspend fun read(device: BleTransport.DeviceHandle, service: UUID, characteristic: UUID): ByteArray = ByteArray(0)
    }

    private fun connected(t: FakeTransport, name: String, slot: ScaleSlot = ScaleSlot.CUP, during: (ScaleBleManager) -> Unit = {}, then: () -> Unit = {}): List<String> {
        val m = ScaleBleManager(
            transport = t,
            bridge = CremaBridge(),
            recorder = BleSessionRecorder(ContextWrapper(null)),
            onCoreOutput = {},
            onStatus = {},
            slot = slot,
            releases = AddressReleases(),
        )
        try {
            m.connect(Handle(name), name)
            during(m)
            waitUntil("$name connected", 10_000) { m.state.value == ScaleBleManager.State.READY }
            then()
            return t.events.toList()
        } finally {
            m.close()
        }
    }

    @Test
    fun `an Acaia is asked before the subscription, on either scale`() {
        for (slot in ScaleSlot.entries) {
            for (name in listOf("ACAIA-TEST", "LUNAR-TEST", "PYXIS-TEST")) {
                assertEquals(listOf("connect", "mtu", "subscribe"), connected(FakeTransport(), name, slot), "$name as $slot")
            }
        }
    }

    @Test
    fun `another scale isn't asked, and connects as before`() {
        // The Bookoo subscribes to its commands and its weight.
        assertEquals(listOf("connect", "subscribe", "subscribe"), connected(FakeTransport(), "BOOKOO_SC 1111"))
        assertEquals(listOf("connect", "subscribe"), connected(FakeTransport(), "FELICITA-TEST"))
    }

    @Test
    fun `a refusal still connects`() {
        assertEquals(listOf("connect", "mtu", "subscribe"), connected(FakeTransport { null }, "LUNAR-TEST"))
    }

    @Test
    fun `an answer that never comes doesn't use up the attempt's cap`() {
        // The transport gives up on its own, after the attempt's cap.
        val t = FakeTransport(capMs = 300) { withTimeoutOrNull(900) { CompletableDeferred<Int>().await() } }
        assertEquals(listOf("connect", "mtu", "subscribe"), connected(t, "LUNAR-TEST"))
    }

    @Test
    fun `a reconnect asks again`() {
        val t = FakeTransport()
        connected(t, "LUNAR-TEST", then = {
            t.drop()
            waitUntil("the second subscription", 20_000) { t.events.size >= 6 }
        })
        assertEquals(listOf("connect", "mtu", "subscribe", "connect", "mtu", "subscribe"), t.events.take(6))
    }

    @Test
    fun `Retry during an unanswered request subscribes once, on a new link`() {
        val asked = AtomicInteger()
        val t = FakeTransport { if (asked.incrementAndGet() == 1) awaitCancellation() else 247 }
        val events = connected(t, "LUNAR-TEST", during = { m ->
            waitUntil("the first request", 10_000) { asked.get() == 1 }
            m.kickReconnect(ReconnectTrigger.USER_RETRY)
        })
        assertEquals(listOf("connect", "mtu", "close", "connect", "mtu", "subscribe"), events)
    }

    @Test
    fun `a failure after the scale is identified closes the link`() {
        val t = FakeTransport().apply { failSubscribes = 1 }
        assertEquals(listOf("connect", "mtu", "close", "connect", "mtu", "subscribe"), connected(t, "LUNAR-TEST"))
    }
}
