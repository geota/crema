package coffee.crema.ble

import android.content.ContextWrapper
import coffee.crema.core.CremaBridge
import coffee.crema.waitUntil
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.flow.receiveAsFlow
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Semaphore
import java.util.concurrent.atomic.AtomicLong
import kotlin.test.Test
import kotlin.test.assertFalse
import kotlin.test.assertTrue

/**
 * What the radio delivered and the core hasn't handled yet (#864): the water
 * after a shot doesn't go out ahead of a state report, a cup reading or a
 * scale button press still in a stream's buffer.
 */
class InputBehindTest {

    private class Handle(override val name: String?, override val address: String) : BleTransport.DeviceHandle

    /** Counts what [deliver] hands over, as the radio's transport does, and
     *  buffers it for the collector. */
    private class CountingTransport : BleTransport {
        private val state = MutableStateFlow(BleTransport.ConnState.DISCONNECTED)
        private val counts = ConcurrentHashMap<UUID, AtomicLong>()
        private val streams = ConcurrentHashMap<UUID, Channel<BleTransport.Notification>>()
        private fun count(c: UUID) = counts.computeIfAbsent(c) { AtomicLong() }

        fun deliver(c: UUID, vararg data: Byte) {
            count(c).incrementAndGet()
            streams.getValue(c).trySend(BleTransport.Notification(c, data, 1))
        }

        val link = TestLink()
        override fun currentLink(device: BleTransport.DeviceHandle): BleLink = link
        fun drop() { state.value = BleTransport.ConnState.FAILED }

        /** Delivered, and dropped with its stream's buffer. */
        fun lose(c: UUID) { count(c).incrementAndGet() }

        override fun delivered(device: BleTransport.DeviceHandle, characteristic: UUID): Long = count(characteristic).get()
        override fun observe(device: BleTransport.DeviceHandle, service: UUID, characteristic: UUID): Flow<BleTransport.Notification> =
            Channel<BleTransport.Notification>(Channel.UNLIMITED).also { streams[characteristic] = it }.receiveAsFlow()
        override fun scan(matches: (name: String) -> Boolean): Flow<BleTransport.ScanMatch> = emptyFlow()
        override suspend fun awaitAdvertisement(device: BleTransport.DeviceHandle, timeoutMs: Long) = true
        override suspend fun connect(device: BleTransport.DeviceHandle) { state.value = BleTransport.ConnState.CONNECTED }
        override suspend fun disconnect(device: BleTransport.DeviceHandle) { state.value = BleTransport.ConnState.DISCONNECTED }
        override fun connectionState(device: BleTransport.DeviceHandle): StateFlow<BleTransport.ConnState> = state
        override suspend fun enableNotifications(device: BleTransport.DeviceHandle, service: UUID, characteristic: UUID) = Unit
        override suspend fun write(device: BleTransport.DeviceHandle, service: UUID, characteristic: UUID, data: ByteArray, withoutResponse: Boolean) = Unit

        /** What a write answers: when the DE1 took it, null if it never says. */
        @Volatile var takenAt: Long? = null
        override suspend fun writeStamped(device: BleTransport.DeviceHandle, service: UUID, characteristic: UUID, data: ByteArray) = takenAt
        override suspend fun read(device: BleTransport.DeviceHandle, service: UUID, characteristic: UUID): ByteArray = byteArrayOf(2, 0)
    }

    /** While [hold], the core's answer to each input waits for a permit. */
    private class Gate {
        @Volatile var hold = false
        val permits = Semaphore(0)
        fun pass() { if (hold) permits.acquire() }
    }

    private fun ready(what: String, ok: () -> Boolean) = waitUntil(what, 10_000, ok)

    @Test
    fun `a state report is behind until the core has handled it`() {
        val t = CountingTransport()
        val gate = Gate()
        val m = De1BleManager(
            transport = t,
            bridge = CremaBridge(),
            recorder = BleSessionRecorder(ContextWrapper(null)),
            onCoreOutput = { gate.pass() },
            onStatus = {},
        )
        val de1 = Handle("DE1", "AA:BB:CC:DD:EE:10")
        m.connect(de1)
        ready("the DE1") { m.state.value == De1BleManager.State.READY }
        assertFalse(m.stateBehind)
        gate.hold = true
        t.deliver(De1Uuids.STATE_INFO, 2, 0)
        t.deliver(De1Uuids.STATE_INFO, 5, 0)
        assertTrue(m.stateBehind)
        gate.permits.release()
        ready("the second report") { m.latestStateByte == 5 }
        assertTrue(m.stateBehind, "the second is still being handled")
        gate.hold = false
        gate.permits.release(100)
        ready("both handled") { !m.stateBehind }
        t.deliver(De1Uuids.SHOT_SAMPLE, 0)
        assertFalse(m.stateBehind, "a sample is not a state report")

        // The DE1's settings may say that the water's limit is another's.
        gate.hold = true
        gate.permits.drainPermits()
        t.deliver(De1Uuids.SHOT_SETTINGS, 0, 0, 0, 0, 0, 0, 0, 0, 0)
        assertTrue(m.stateBehind, "settings the core hasn't read")
        gate.hold = false
        gate.permits.release(100)
        ready("the settings handled") { !m.stateBehind }

        // One that went with an old link's buffer is no longer waited for.
        t.lose(De1Uuids.STATE_INFO)
        assertTrue(m.stateBehind)
        m.disconnect()
        ready("the disconnect") { m.state.value != De1BleManager.State.READY }
        m.connect(de1)
        ready("the DE1 again") { m.state.value == De1BleManager.State.READY }
        assertFalse(m.stateBehind)
        m.disconnect()
    }

    /** #864: the core hears when the DE1 took a Stop, in one stream with its
     *  reports, so one that came before is handled first. */
    @Test
    fun `the DE1's acknowledgement of a Stop reaches the core behind its earlier reports`() {
        val t = CountingTransport()
        val gate = Gate()
        val heard = java.util.concurrent.CopyOnWriteArrayList<String>()
        val bridge = object : CremaBridge() {
            override fun onNotification(source: coffee.crema.core.NotificationSource, data: ByteArray, nowMs: ULong): String {
                if (gate.hold) heard += "report"
                return super.onNotification(source, data, nowMs)
            }
            override fun stopWritten(atMs: ULong): String = super.stopWritten(atMs).also { heard += "stop $atMs" }
        }
        val m = De1BleManager(
            transport = t,
            bridge = bridge,
            recorder = BleSessionRecorder(ContextWrapper(null)),
            onCoreOutput = { gate.pass() },
            onStatus = {},
        )
        m.connect(Handle("DE1", "AA:BB:CC:DD:EE:10"))
        ready("the DE1") { m.state.value == De1BleManager.State.READY }
        val stop = suspend { m.writeCharacteristic(coffee.crema.core.WriteTarget.De1RequestedState, byteArrayOf(2), urgent = true) }
        kotlinx.coroutines.runBlocking { stop() }
        t.takenAt = 1_234
        // Only a Stop is reported.
        kotlinx.coroutines.runBlocking { m.writeCharacteristic(coffee.crema.core.WriteTarget.De1RequestedState, byteArrayOf(6)) }
        gate.hold = true
        t.deliver(De1Uuids.STATE_INFO, 4, 5)
        ready("the report") { heard.isNotEmpty() }
        kotlinx.coroutines.runBlocking { stop() }
        gate.hold = false
        gate.permits.release(100)
        ready("the stop") { heard.size == 2 }
        assertTrue(heard.toList() == listOf("report", "stop 1234"), heard.toString())
        m.disconnect()
    }

    @Test
    fun `a cup reading is behind until the core has handled it`() {
        val t = CountingTransport()
        val gate = Gate()
        val m = ScaleBleManager(
            transport = t,
            bridge = CremaBridge(),
            recorder = BleSessionRecorder(ContextWrapper(null)),
            onCoreOutput = { gate.pass() },
            onStatus = {},
        )
        m.connect(Handle("BOOKOO_SC 1111", "AA:AA:AA:AA:AA:01"), "BOOKOO_SC 1111")
        ready("the scale") { m.state.value == ScaleBleManager.State.READY }
        assertFalse(m.inputBehind)
        gate.hold = true
        t.deliver(m.weightNotifyChar!!, 3, 11)
        assertTrue(m.inputBehind)
        gate.hold = false
        gate.permits.release(100)
        ready("it is handled") { !m.inputBehind }
        m.disconnect()
    }

    /** #864: the core may hear of the loss after the water's write has its
     *  turn, and a quick reconnect would hide it. */
    @Test
    fun `a cup scale's lost link holds the water at once, and the core hears of it`() {
        val t = CountingTransport()
        var lost = 0
        val bridge = object : CremaBridge() {
            override fun scaleLinkLostForWater(): String = super.scaleLinkLostForWater().also { lost += 1 }
        }
        val m = ScaleBleManager(
            transport = t,
            bridge = bridge,
            recorder = BleSessionRecorder(ContextWrapper(null)),
            onCoreOutput = {},
            onStatus = {},
        )
        m.connect(Handle("BOOKOO_SC 1111", "AA:AA:AA:AA:AA:01"), "BOOKOO_SC 1111")
        ready("the scale") { m.state.value == ScaleBleManager.State.READY }
        assertFalse(m.inputBehind)
        assertTrue(lost == 0)
        t.link.end()
        assertTrue(m.inputBehind, "before the core knows")
        t.drop()
        ready("the core hears of it") { lost == 1 }
        m.disconnect()
    }
}
