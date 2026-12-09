package coffee.crema.ble

import android.content.ContextWrapper
import coffee.crema.core.CremaBridge
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import java.util.UUID
import kotlin.test.Test
import kotlin.test.assertTrue

/**
 * Swap roles (#665, review-751): the other role connects a device only once
 * this role's transport let it go. [ScaleBleManager.awaitRelease] waits for
 * the last disconnect's transport release, and gives up after its bound.
 */
class ScaleReleaseTest {

    private class Handle(override val address: String) : BleTransport.DeviceHandle {
        override val name: String? = "BOOKOO_SC 1111"
    }

    /** A transport whose disconnect finishes only when [release] completes. */
    private class SlowRelease : BleTransport {
        val release = CompletableDeferred<Unit>()
        @Volatile var released = false
        override fun scan(matches: (name: String) -> Boolean): Flow<BleTransport.ScanMatch> = emptyFlow()
        override suspend fun awaitAdvertisement(device: BleTransport.DeviceHandle, timeoutMs: Long): Boolean = true
        override suspend fun connect(device: BleTransport.DeviceHandle) = awaitCancellation()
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
    )

    @Test
    fun `awaitRelease returns once the transport let the device go`() = runBlocking {
        val t = SlowRelease()
        val m = scale(t)
        m.connect(Handle("AA:AA"), "BOOKOO_SC 1111")
        m.disconnect()
        Thread { Thread.sleep(200); t.release.complete(Unit) }.start()
        assertTrue(withTimeout(5_000) { m.awaitRelease() })
        assertTrue(t.released, "released before awaitRelease returned")
        m.close()
    }

    @Test
    fun `awaitRelease gives up after its bound`() = runBlocking {
        val t = SlowRelease()
        val m = scale(t)
        m.connect(Handle("AA:AA"), "BOOKOO_SC 1111")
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
