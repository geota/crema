package coffee.crema.ble

import android.content.ContextWrapper
import coffee.crema.core.CremaBridge
import coffee.crema.waitUntil
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.flow.receiveAsFlow
import java.util.Collections
import java.util.UUID
import kotlin.test.Test
import kotlin.test.assertEquals

/** The battery of a scale that serves it apart from its weight: read once the
 *  weight streams, best effort. Nothing it does touches the connect or the
 *  weight. */
class ScaleBatteryTest {

    private class Handle(override val name: String) : BleTransport.DeviceHandle {
        override val address = "AA:AA:AA:AA:AA:11"
    }

    private class FakeTransport(
        private val services: List<String> = listOf(BATTERY),
        private val battery: suspend (TestLink) -> ByteArray = { byteArrayOf(83) },
    ) : BleTransport {
        val reads: MutableList<String> = Collections.synchronizedList(mutableListOf())
        private val state = MutableStateFlow(BleTransport.ConnState.DISCONNECTED)
        @Volatile private var link = TestLink()
        @Volatile private var weights = Channel<BleTransport.Notification>(Channel.UNLIMITED)
        @Volatile var connects = 0

        fun weight() {
            // The Eureka's frame: 12.5 g.
            weights.trySend(BleTransport.Notification(WEIGHT, byteArrayOf(0xAA.toByte(), 9, 0x41, 0, 0, 0, 0, 125, 0, 0, 0), 1, link))
        }
        fun drop() {
            link.end()
            state.value = BleTransport.ConnState.FAILED
        }

        override fun currentLink(device: BleTransport.DeviceHandle): BleLink = link
        override fun discoveredServices(device: BleTransport.DeviceHandle) = services
        override fun scan(matches: (name: String) -> Boolean): Flow<BleTransport.ScanMatch> = emptyFlow()
        override suspend fun awaitAdvertisement(device: BleTransport.DeviceHandle, timeoutMs: Long) = true
        override suspend fun connect(device: BleTransport.DeviceHandle) {
            link = TestLink()
            weights = Channel(Channel.UNLIMITED)
            state.value = BleTransport.ConnState.CONNECTED
            connects++
        }
        override suspend fun disconnect(device: BleTransport.DeviceHandle) {
            link.end()
            state.value = BleTransport.ConnState.DISCONNECTED
        }
        override fun connectionState(device: BleTransport.DeviceHandle): StateFlow<BleTransport.ConnState> = state
        override fun observe(device: BleTransport.DeviceHandle, service: UUID, characteristic: UUID): Flow<BleTransport.Notification> =
            if (characteristic == WEIGHT) weights.receiveAsFlow() else emptyFlow()
        override suspend fun write(device: BleTransport.DeviceHandle, service: UUID, characteristic: UUID, data: ByteArray, withoutResponse: Boolean) {}
        override suspend fun read(device: BleTransport.DeviceHandle, service: UUID, characteristic: UUID): ByteArray {
            reads += "$service/$characteristic"
            return battery(link)
        }
    }

    private class Run(val t: FakeTransport, val m: ScaleBleManager, private val outputs: List<String>) {
        fun ready(connects: Int = 1) = waitUntil("the scale is ready", 20_000) { t.connects == connects && m.state.value == ScaleBleManager.State.READY }

        /** Deliver a weight; the battery on its reading. */
        fun weigh(): String? {
            val before = outputs.count { READING in it }
            t.weight()
            waitUntil("the weight", 10_000) { outputs.count { READING in it } > before }
            return outputs.last { READING in it }.let { Regex("\"(?:device_)?battery\":(\\d+)").find(it)?.groupValues?.get(1) }
        }
    }

    private fun with(t: FakeTransport, name: String = "CFS-9002", slot: ScaleSlot = ScaleSlot.CUP, block: Run.() -> Unit) {
        val outputs = Collections.synchronizedList(mutableListOf<String>())
        val m = ScaleBleManager(
            transport = t,
            bridge = CremaBridge(),
            recorder = BleSessionRecorder(ContextWrapper(null)),
            onCoreOutput = { outputs += it },
            onStatus = {},
            slot = slot,
            releases = AddressReleases(),
        )
        try {
            m.connect(Handle(name), name)
            Run(t, m, outputs).block()
        } finally {
            m.close()
        }
    }

    @Test
    fun `it is read once the weight streams, and shows with the next weight`() {
        val t = FakeTransport()
        with(t) {
            ready()
            assertEquals(0, t.reads.size, "no weight yet")
            assertEquals(null, weigh())
            waitUntil("the battery", 10_000) { weigh() == "83" }
            assertEquals(listOf("$BATTERY/$LEVEL"), t.reads.toList(), "once a link")
        }
    }

    @Test
    fun `another model, or a scale without the service, is not read`() {
        for ((t, name) in listOf(FakeTransport() to "Solo Barista", FakeTransport(services = emptyList()) to "CFS-9002")) {
            with(t, name) {
                ready()
                repeat(3) { assertEquals(null, weigh()) }
                assertEquals(0, t.reads.size, name)
            }
        }
    }

    @Test
    fun `a refusal or no answer leaves the weight alone`() {
        for (battery in listOf<suspend (TestLink) -> ByteArray>({ throw BleLinkException("refused") }, { awaitCancellation() })) {
            val t = FakeTransport(battery = battery)
            with(t) {
                ready()
                weigh()
                waitUntil("the read", 10_000) { t.reads.size == 1 }
                repeat(3) { assertEquals(null, weigh()) }
                assertEquals(ScaleBleManager.State.READY, m.state.value)
                assertEquals(1, t.connects)
            }
        }
    }

    @Test
    fun `a scale whose link ends on the read is not read again`() {
        lateinit var t: FakeTransport
        t = FakeTransport(battery = {
            t.drop()
            throw LinkEndedException("its connection ended")
        })
        with(t) {
            ready()
            t.weight()
            waitUntil("the reconnect", 20_000) { t.connects == 2 }
            ready(connects = 2)
            repeat(3) { weigh() }
            assertEquals(1, t.reads.size)
            assertEquals(2, t.connects)
        }
    }

    private companion object {
        const val BATTERY = "0000180f-0000-1000-8000-00805f9b34fb"
        const val LEVEL = "00002a19-0000-1000-8000-00805f9b34fb"
        val WEIGHT: UUID = UUID.fromString("0000fff1-0000-1000-8000-00805f9b34fb")
        const val READING = "ScaleReading"
    }
}
