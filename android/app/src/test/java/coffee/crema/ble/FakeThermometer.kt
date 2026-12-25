package coffee.crema.ble

import java.util.UUID
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.atomic.AtomicLong
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.flow.map

/**
 * Scripted milk thermometers behind a [BleTransport] (#853). It streams the
 * notifications a test sends, encoded as each model does (the core's
 * `decent_temp.rs`, `meater.rs`), and records the subscriptions. Any write
 * fails the test: the app never writes to a thermometer.
 */
class FakeThermometer(
    /** The services discovery reports, by device address. */
    private val services: Map<String, List<String>> = mapOf(DECENT.address to listOf(DECENT_SERVICE), DECENT_2.address to listOf(DECENT_SERVICE), MEATER.address to listOf(MEATER_SERVICE)),
) : BleTransport {
    class Handle(address: String, override val name: String) : BleTransport.DeviceHandle {
        /** Runs once, when the address is next read. */
        @Volatile var onNextAddressRead: (() -> Unit)? = null
        override val address: String = address
            get() {
                onNextAddressRead?.also { onNextAddressRead = null }?.invoke()
                return field
            }
    }

    val clock = AtomicLong(1_000)
    /** Connects made, in order, by address. */
    val connects = CopyOnWriteArrayList<String>()
    val disconnects = CopyOnWriteArrayList<String>()
    /** CCCD enables, in order. */
    val enabled = CopyOnWriteArrayList<UUID>()
    val writes = CopyOnWriteArrayList<UUID>()
    /** MEATER's battery read: a raw value, or null to fail it. */
    @Volatile var battery: ByteArray? = byteArrayOf(8, 0)
    /** The battery read never answers. */
    @Volatile var batteryHangs = false
    @Volatile var resolvesByAddress = true
    /** While set, a connect waits on it: a thermometer that is slow to answer. */
    @Volatile var connectGate: kotlinx.coroutines.CompletableDeferred<Unit>? = null
    /** Runs as a notification is handed to its collector. */
    @Volatile var onDelivered: () -> Unit = {}
    /** Who advertises, in order. */
    val advertising = CopyOnWriteArrayList<Handle>()

    private val states = ConcurrentHashMap<String, MutableStateFlow<BleTransport.ConnState>>()
    private val sent = MutableSharedFlow<Pair<String, BleTransport.Notification>>(extraBufferCapacity = 1024)

    private fun state(address: String) = states.getOrPut(address) { MutableStateFlow(BleTransport.ConnState.DISCONNECTED) }

    override fun scan(matches: (name: String) -> Boolean): Flow<BleTransport.ScanMatch> = kotlinx.coroutines.flow.flow {
        while (true) {
            for (h in advertising) if (matches(h.name)) emit(BleTransport.ScanMatch(h, h.name))
            delay(100)
        }
    }
    override fun resolveByAddress(address: String, name: String?): BleTransport.DeviceHandle? =
        if (resolvesByAddress) listOf(DECENT, DECENT_2, MEATER).firstOrNull { it.address == address } else null
    override suspend fun connect(device: BleTransport.DeviceHandle) {
        connects += device.address
        connectGate?.await()
        state(device.address).value = BleTransport.ConnState.CONNECTED
    }
    override suspend fun disconnect(device: BleTransport.DeviceHandle) {
        disconnects += device.address
        state(device.address).value = BleTransport.ConnState.DISCONNECTED
    }
    override fun connectionState(device: BleTransport.DeviceHandle): StateFlow<BleTransport.ConnState> = state(device.address)
    override fun observe(device: BleTransport.DeviceHandle, service: UUID, characteristic: UUID): Flow<BleTransport.Notification> =
        sent.filter { (address, n) -> address == device.address && n.characteristic == characteristic }.map { it.second.also { onDelivered() } }
    override suspend fun enableNotifications(device: BleTransport.DeviceHandle, service: UUID, characteristic: UUID) {
        enabled += characteristic
    }
    override suspend fun write(device: BleTransport.DeviceHandle, service: UUID, characteristic: UUID, data: ByteArray, withoutResponse: Boolean) {
        writes += characteristic
    }
    override suspend fun read(device: BleTransport.DeviceHandle, service: UUID, characteristic: UUID): ByteArray {
        check(characteristic == UUID.fromString(MEATER_BATTERY)) { "read of $characteristic" }
        if (batteryHangs) awaitCancellation()
        return battery ?: error("battery read failed")
    }
    override fun discoveredServices(device: BleTransport.DeviceHandle): List<String> = services[device.address].orEmpty()

    /** The thermometer at [from] reads [tempC] now. */
    fun reads(tempC: Double, from: Handle = DECENT) {
        val (char, bytes) = if (from !== MEATER) {
            val raw = kotlin.math.round(tempC * 100).toInt()
            DECENT_NOTIFY to byteArrayOf(raw.toByte(), (raw shr 8).toByte())
        } else {
            val raw = kotlin.math.round(tempC * 16 - 8).toInt()
            MEATER_NOTIFY to byteArrayOf(raw.toByte(), (raw shr 8).toByte(), 0, 0, 0, 0)
        }
        check(sent.tryEmit(from.address to BleTransport.Notification(UUID.fromString(char), bytes, clock.get())))
    }

    /** The link drops (out of range, power off). */
    fun drop(h: Handle = DECENT) {
        state(h.address).value = BleTransport.ConnState.FAILED
    }

    companion object {
        val DECENT = Handle("AA:BB:CC:DD:EE:31", "Decent Temp 01")
        val DECENT_2 = Handle("AA:BB:CC:DD:EE:33", "Decent Temp 02")
        val MEATER = Handle("AA:BB:CC:DD:EE:32", "MEATER")
        const val DECENT_SERVICE = "0001c155-5f7c-ce0b-3342-a58cf0def2d9"
        const val DECENT_NOTIFY = "0002c155-5f7c-ce0b-3342-a58cf0def2d9"
        const val MEATER_SERVICE = "a75cc7fc-c956-488f-ac2a-2dbc08b63a04"
        const val MEATER_NOTIFY = "7edda774-045e-4bbf-909b-45d1991a2876"
        const val MEATER_BATTERY = "2adb4877-68d8-4884-bd3c-d83853bf27b8"
    }
}
