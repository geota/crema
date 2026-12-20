package coffee.crema.ble

import android.content.ContextWrapper
import coffee.crema.core.CremaBridge
import coffee.crema.core.NotificationSource
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.emptyFlow
import java.util.UUID
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

/**
 * The BLE managers' scopes end with the ViewModel (cohort review 2026-10-25,
 * Android P3-3). Before close() existed nothing cancelled them, so session,
 * liveness and observation children outlived the VM. A closed manager must
 * not start any more transport work.
 */
class BleManagerCloseTest {

    private class Handle(override val address: String) : BleTransport.DeviceHandle {
        override val name: String? = "DE1"
    }

    /** Counts down on the first connect attempt a session makes. */
    private class RecordingTransport : BleTransport {
        val connectAttempted = CountDownLatch(1)
        override fun scan(matches: (name: String) -> Boolean): Flow<BleTransport.ScanMatch> = emptyFlow()
        override suspend fun awaitAdvertisement(device: BleTransport.DeviceHandle, timeoutMs: Long): Boolean {
            connectAttempted.countDown()
            return true
        }
        override suspend fun connect(device: BleTransport.DeviceHandle) {
            connectAttempted.countDown()
            awaitCancellation()
        }
        override suspend fun connect(device: BleTransport.DeviceHandle, onLinkUp: () -> Unit) = connect(device)
        override suspend fun connectWhenAvailable(device: BleTransport.DeviceHandle, onLinkUp: () -> Unit) = connect(device)
        override suspend fun disconnect(device: BleTransport.DeviceHandle) {}
        override fun connectionState(device: BleTransport.DeviceHandle): StateFlow<BleTransport.ConnState> =
            MutableStateFlow(BleTransport.ConnState.DISCONNECTED)
        override fun observe(device: BleTransport.DeviceHandle, service: UUID, characteristic: UUID): Flow<BleTransport.Notification> = emptyFlow()
        override suspend fun write(device: BleTransport.DeviceHandle, service: UUID, characteristic: UUID, data: ByteArray, withoutResponse: Boolean) {}
        override suspend fun read(device: BleTransport.DeviceHandle, service: UUID, characteristic: UUID): ByteArray = ByteArray(0)
    }

    private fun de1(transport: BleTransport, bridge: CremaBridge = CremaBridge()) = De1BleManager(
        transport = transport,
        bridge = bridge, // the host build of the core (cargoBuildHostCore)
        recorder = BleSessionRecorder(ContextWrapper(null)),
        onCoreOutput = {},
        onStatus = {},
    )

    private fun scale(transport: BleTransport) = ScaleBleManager(
        transport = transport,
        bridge = CremaBridge(),
        recorder = BleSessionRecorder(ContextWrapper(null)),
        onCoreOutput = {},
        onStatus = {},
    )

    @Test
    fun anOpenDe1ManagerStartsASession() {
        val t = RecordingTransport()
        de1(t).connect(Handle("AA:BB:CC:DD:EE:01"))
        assertTrue(t.connectAttempted.await(5, TimeUnit.SECONDS), "control: connect reaches the transport")
    }

    /** #1095: a steam survives a drop, for the DE1 it runs on. Connecting
     *  another DE1 ends it, so that one's steam is its own. */
    @Test
    fun connectingAnotherDe1EndsTheLastOnesSession() {
        val bridge = CremaBridge()
        val m = de1(RecordingTransport(), bridge)
        fun steaming(atMs: ULong) =
            "SteamSessionStarted" in bridge.onNotification(NotificationSource.DE1_STATE, byteArrayOf(5, 7), atMs)
        m.connect(Handle("AA:BB:CC:DD:EE:01"))
        assertTrue(steaming(1_000u), "control: a steam starts")
        bridge.de1LinkLost()
        m.connect(Handle("aa:bb:cc:dd:ee:01"))
        assertFalse(steaming(2_000u), "the same DE1's goes on")
        bridge.de1LinkLost()
        m.connect(Handle("AA:BB:CC:DD:EE:02"))
        assertTrue(steaming(3_000u), "another's is its own")
        m.close()
    }

    @Test
    fun aClosedDe1ManagerStartsNothing() {
        val t = RecordingTransport()
        val m = de1(t)
        m.close()
        m.connect(Handle("AA:BB:CC:DD:EE:02"))
        assertFalse(t.connectAttempted.await(500, TimeUnit.MILLISECONDS))
    }

    @Test
    fun aScaleManagerHeldForAFirmwareFlashConnectsNothingUntilReleased() {
        // Decenza 270b89df: no scale link competes with a DE1 flash.
        val t = RecordingTransport()
        val m = scale(t)
        m.heldForFirmwareFlash = true
        m.connect(Handle("AA:BB:CC:DD:EE:04"), "BOOKOO_SC")
        assertEquals(ReconnectKicker.Result.IGNORED_IDLE, m.kickReconnect(ReconnectTrigger.FOREGROUND))
        assertFalse(t.connectAttempted.await(500, TimeUnit.MILLISECONDS))
        m.heldForFirmwareFlash = false
        m.connect(Handle("AA:BB:CC:DD:EE:04"), "BOOKOO_SC")
        assertTrue(t.connectAttempted.await(5, TimeUnit.SECONDS), "released: the reconnect reaches the transport")
        m.close()
    }

    @Test
    fun aClosedScaleManagerStartsNothing() {
        val t = RecordingTransport()
        val m = scale(t)
        m.close()
        m.connect(Handle("AA:BB:CC:DD:EE:03"), "BOOKOO_SC")
        assertFalse(t.connectAttempted.await(500, TimeUnit.MILLISECONDS))
    }
}
