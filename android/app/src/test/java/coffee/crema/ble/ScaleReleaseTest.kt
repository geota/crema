package coffee.crema.ble

import android.content.ContextWrapper
import coffee.crema.core.CremaBridge
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import java.util.UUID
import kotlin.test.Test
import kotlin.test.assertFalse
import kotlin.test.assertTrue

/**
 * Replacing a selected role waits for the previous transport to let it go. [ScaleBleManager.awaitRelease] waits for
 * the last disconnect's transport release, and gives up after its bound.
 */
class ScaleReleaseTest {

    private class Handle(override val address: String) : BleTransport.DeviceHandle {
        override val name: String? = "BOOKOO_SC 1111"
    }

    /** A transport whose disconnect finishes only when [release] completes. */
    private class SlowRelease : BleTransport {
        val release = CompletableDeferred<Unit>()
        /** Completes when the manager starts a link, so there is something to release. */
        val linking = CompletableDeferred<Unit>()
        @Volatile var released = false
        override fun scan(matches: (name: String) -> Boolean): Flow<BleTransport.ScanMatch> = emptyFlow()
        override suspend fun awaitAdvertisement(device: BleTransport.DeviceHandle, timeoutMs: Long): Boolean = true
        override suspend fun connect(device: BleTransport.DeviceHandle): Nothing {
            linking.complete(Unit)
            awaitCancellation()
        }
        override suspend fun connect(device: BleTransport.DeviceHandle, onLinkUp: () -> Unit) = connect(device)
        override suspend fun connectWhenAvailable(device: BleTransport.DeviceHandle, onLinkUp: () -> Unit) = connect(device)
        override suspend fun disconnect(device: BleTransport.DeviceHandle) {
            release.await()
            released = true
        }
        override fun connectionState(device: BleTransport.DeviceHandle): StateFlow<BleTransport.ConnState> =
            MutableStateFlow(BleTransport.ConnState.DISCONNECTED)
        override fun observe(device: BleTransport.DeviceHandle, service: UUID, characteristic: UUID): Flow<BleTransport.Notification> = emptyFlow()
        override suspend fun write(device: BleTransport.DeviceHandle, service: UUID, characteristic: UUID, data: ByteArray, withoutResponse: Boolean) {}
        override suspend fun read(device: BleTransport.DeviceHandle, service: UUID, characteristic: UUID): ByteArray = ByteArray(0)
    }

    private fun scale(t: BleTransport) = ScaleBleManager(
        transport = t,
        bridge = CremaBridge(),
        recorder = BleSessionRecorder(ContextWrapper(null)),
        onCoreOutput = {},
        onStatus = {},
        slot = ScaleSlot.DOSE,
        // Its own release book: another test's hung release must not hold this one's link back.
        releases = AddressReleases(),
    )

    @Test
    fun `awaitRelease returns once the transport let the device go`() = runBlocking {
        val t = SlowRelease()
        val m = scale(t)
        m.connect(Handle("AA:AA"), "BOOKOO_SC 1111")
        withTimeout(5_000) { t.linking.await() }
        m.disconnect()
        // Waiting from here: the transport still holds the device.
        val waiting = async(start = CoroutineStart.UNDISPATCHED) { m.awaitRelease() }
        assertFalse(waiting.isCompleted, "awaitRelease waits for the transport")
        t.release.complete(Unit)
        assertTrue(withTimeout(5_000) { waiting.await() })
        assertTrue(t.released, "released before awaitRelease returned")
        m.close()
    }

    @Test
    fun `awaitRelease gives up after its bound`() = runBlocking {
        val t = SlowRelease()
        val m = scale(t)
        m.connect(Handle("AA:AA"), "BOOKOO_SC 1111")
        withTimeout(5_000) { t.linking.await() }
        m.disconnect()
        val start = System.nanoTime()
        assertTrue(!m.awaitRelease(timeoutMs = 300))
        assertTrue(!t.released && (System.nanoTime() - start) / 1_000_000 < 3_000, "bounded, never stuck on a hung release")
        m.close()
    }

    @Test
    fun `nothing to wait for without a disconnect`() = runBlocking {
        assertTrue(withTimeout(1_000) { scale(SlowRelease()).awaitRelease() })
    }
}
