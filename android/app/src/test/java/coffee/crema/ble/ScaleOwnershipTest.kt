package coffee.crema.ble

import android.content.ContextWrapper
import coffee.crema.core.CremaBridge
import coffee.crema.waitUntil
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.flow.launchIn
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import java.util.Collections
import java.util.UUID
import java.util.concurrent.atomic.AtomicInteger
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

/**
 * One owner per scale link (#1055 review, R2): each session's attempt carries
 * an ownership token. Cancel, Forget or a newer connect retires it, so a late
 * attempt can't publish READY or start a subscription, and a new connect to an
 * address waits for the previous owner's release, so that release can't tear
 * the new link down.
 */
class ScaleOwnershipTest {

    private class Handle(override val name: String?, override val address: String) : BleTransport.DeviceHandle

    /** Records connects and releases in order. Connect [lateOn] answers only
     *  when [late] completes, whatever happened meanwhile (a stack that
     *  returns late); every disconnect takes [releaseMs]. */
    private class FakeTransport(
        private val lateOn: Int = 0,
        private val releaseMs: Long = 0,
        private val releaseFails: Boolean = false,
    ) : BleTransport {
        val late = CompletableDeferred<Unit>()
        val connects = AtomicInteger()
        val observes = AtomicInteger()
        val events: MutableList<String> = Collections.synchronizedList(mutableListOf())
        private val state = MutableStateFlow(BleTransport.ConnState.DISCONNECTED)
        override fun scan(matches: (name: String) -> Boolean): Flow<BleTransport.ScanMatch> = emptyFlow()
        override suspend fun awaitAdvertisement(device: BleTransport.DeviceHandle, timeoutMs: Long) = true
        override suspend fun connect(device: BleTransport.DeviceHandle) {
            val n = connects.incrementAndGet()
            events += "connect $n"
            if (n == lateOn) withContext(NonCancellable) { late.await() }
            state.value = BleTransport.ConnState.CONNECTED
        }
        override suspend fun disconnect(device: BleTransport.DeviceHandle) {
            withContext(NonCancellable) { delay(releaseMs) }
            if (releaseFails) error("not this transport's handle")
            state.value = BleTransport.ConnState.DISCONNECTED
            events += "released"
        }
        override fun connectionState(device: BleTransport.DeviceHandle): StateFlow<BleTransport.ConnState> = state
        override fun observe(device: BleTransport.DeviceHandle, service: UUID, characteristic: UUID): Flow<BleTransport.Notification> {
            observes.incrementAndGet()
            return emptyFlow()
        }
        override suspend fun write(device: BleTransport.DeviceHandle, service: UUID, characteristic: UUID, data: ByteArray, withoutResponse: Boolean) {}
        override suspend fun read(device: BleTransport.DeviceHandle, service: UUID, characteristic: UUID): ByteArray = ByteArray(0)
    }

    private fun scale(t: BleTransport, releases: AddressReleases, slot: ScaleSlot = ScaleSlot.CUP) = ScaleBleManager(
        transport = t,
        bridge = CremaBridge(),
        recorder = BleSessionRecorder(ContextWrapper(null)),
        onCoreOutput = {},
        onStatus = {},
        slot = slot,
        releases = releases,
    )

    private fun <S> await(state: StateFlow<S>, want: S, timeoutMs: Long = 10_000): Boolean =
        runCatching { waitUntil("the state $want", timeoutMs) { state.value == want } }.isSuccess

    /** [m]'s last Disconnect has run to its end: the cancelled session
     *  (whatever its late attempt did) and the transport release after it. */
    private fun awaitReleased(m: ScaleBleManager) =
        assertTrue(runBlocking { m.awaitRelease() }, "the release ran to its end")

    private val bookoo = Handle("BOOKOO_SC 1111", "AA:AA:AA:AA:AA:01")

    @Test
    fun `an attempt that answers after Cancel never shows the scale connected`() {
        val t = FakeTransport(lateOn = 1)
        val m = scale(t, AddressReleases())
        val seen = Collections.synchronizedList(mutableListOf<ScaleBleManager.State>())
        val watcher = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        m.state.onEach { seen += it }.launchIn(watcher)
        try {
            m.connect(bookoo, "BOOKOO_SC 1111")
            waitUntil("the first connect", 5_000) { t.connects.get() >= 1 }
            m.disconnect()
            val cancelledAt = seen.size
            t.late.complete(Unit) // the stack answers the abandoned connect now
            awaitReleased(m) // the abandoned attempt has ended
            assertEquals(ScaleBleManager.State.DISCONNECTED, m.state.value)
            val after = seen.drop(cancelledAt)
            assertFalse(ScaleBleManager.State.READY in after, "states after Cancel: $after")
            assertEquals(0, t.observes.get(), "no weight subscription for the abandoned attempt")
        } finally {
            watcher.cancel()
            m.close()
        }
    }

    @Test
    fun `Reconnect right after Cancel waits for the old link's release`() {
        val t = FakeTransport(releaseMs = 300)
        val m = scale(t, AddressReleases())
        try {
            m.connect(bookoo, "BOOKOO_SC 1111")
            assertTrue(await(m.state, ScaleBleManager.State.READY))
            m.disconnect()
            m.connect(bookoo, "BOOKOO_SC 1111")
            assertTrue(await(m.state, ScaleBleManager.State.READY))
            awaitReleased(m) // past any release still to come
            assertEquals(ScaleBleManager.State.READY, m.state.value, t.events.toString())
            val events = t.events.toList()
            assertTrue(events.indexOf("released") < events.indexOf("connect 2"), "release first: $events")
        } finally {
            m.close()
        }
    }

    @Test
    fun `the other role takes over a scale only after this role has released it`() {
        // Swap roles: the cup manager lets go of the scale, the dose manager
        // connects it. Both share the process-wide releases.
        val t = FakeTransport(releaseMs = 300)
        val releases = AddressReleases()
        val cup = scale(t, releases, ScaleSlot.CUP)
        val dose = scale(t, releases, ScaleSlot.DOSE)
        try {
            cup.connect(bookoo, "BOOKOO_SC 1111")
            assertTrue(await(cup.state, ScaleBleManager.State.READY))
            cup.disconnect()
            dose.connect(bookoo, "BOOKOO_SC 1111")
            assertTrue(await(dose.state, ScaleBleManager.State.READY))
            awaitReleased(cup) // past any release still to come
            assertEquals(ScaleBleManager.State.READY, dose.state.value, t.events.toString())
            val events = t.events.toList()
            assertTrue(events.indexOf("released") < events.indexOf("connect 2"), "release first: $events")
        } finally {
            cup.close()
            dose.close()
        }
    }

    @Test
    fun `a release that fails doesn't hold up the next pairing`() {
        val t = FakeTransport(releaseFails = true)
        val m = scale(t, AddressReleases())
        try {
            m.connect(bookoo, "BOOKOO_SC 1111")
            assertTrue(await(m.state, ScaleBleManager.State.READY))
            m.disconnect()
            assertTrue(kotlinx.coroutines.runBlocking { m.awaitRelease() }, "released, if not cleanly")
            assertTrue(kotlinx.coroutines.runBlocking { m.awaitRelease() }, "and again for the next choice")
        } finally {
            m.close()
        }
    }

    @Test
    fun `a cleanup that comes after the wait cap leaves the new owner's link alone`() {
        // The abandoned attempt answers only after the replacement has waited
        // its 200 ms and connected: its cleanup and the release must not drop
        // the new link.
        val t = FakeTransport(lateOn = 1)
        val m = scale(t, AddressReleases(waitMs = 200))
        try {
            m.connect(bookoo, "BOOKOO_SC 1111")
            waitUntil("the first connect", 5_000) { t.connects.get() >= 1 }
            m.disconnect()
            m.connect(bookoo, "BOOKOO_SC 1111")
            assertTrue(await(m.state, ScaleBleManager.State.READY), t.events.toString())
            t.late.complete(Unit)
            awaitReleased(m) // the abandoned attempt's cleanup and the release have run
            assertEquals(ScaleBleManager.State.READY, m.state.value, t.events.toString())
            val events = t.events.toList()
            assertFalse("released" in events.drop(events.indexOf("connect 2")), "no release after the new connect: $events")
        } finally {
            m.close()
        }
    }

    @Test
    fun `a release goes to the transport the link was started on`() {
        val radio = FakeTransport()
        val other = FakeTransport()
        val switchable = coffee.crema.ble.proxy.SwitchableBleTransport(radio)
        val m = scale(switchable, AddressReleases())
        try {
            m.connect(bookoo, "BOOKOO_SC 1111")
            assertTrue(await(m.state, ScaleBleManager.State.READY))
            switchable.setDelegate(other) // e.g. the device became a remote meanwhile
            m.disconnect()
            assertTrue(kotlinx.coroutines.runBlocking { m.awaitRelease() })
            assertEquals(listOf("connect 1", "released"), radio.events.toList())
            assertEquals(emptyList(), other.events.toList())
        } finally {
            m.close()
        }
    }
}
