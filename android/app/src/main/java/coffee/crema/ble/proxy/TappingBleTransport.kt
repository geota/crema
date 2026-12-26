package coffee.crema.ble.proxy

import coffee.crema.ble.BleTransport
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.launchIn
import kotlinx.coroutines.flow.onEach
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap

/**
 * A [BleTransport] decorator that **tees** the primary's real link into a
 * [RelayHub] so secondaries can mirror it — without changing anything above the
 * transport. The primary's `MainViewModel` wraps its real transport
 * (`NordicBleTransport`, or [ReplayBleTransport] in the no-Bluetooth demo) in one
 * of these; the `De1BleManager` / `ScaleBleManager` and the Rust core run
 * exactly as before, while every notification, connection-state change, and
 * device handle is copied to the hub on the side.
 *
 * ## Decoupled from the primary's core
 *
 * The observe tee is a non-suspending [RelayHub.onInbound] (which only
 * `trySend`s into per-client buffers), so a slow remote can never back-pressure
 * the primary's own lossless collection — the primary stays authoritative and
 * unthrottled; a lagging secondary is dropped by the hub and resyncs on
 * reconnect. The managers above see the delegate's stream unchanged.
 *
 * The hub reads through [readByAddress] (it deals in addresses; this resolves the
 * address back to the live [BleTransport.DeviceHandle] the delegate needs).
 */
class TappingBleTransport(
    private val delegate: BleTransport,
    private val hub: RelayHub,
    private val scope: CoroutineScope,
    /** Whether a device is relayed at all (false for the grinder): its
     *  traffic isn't teed and [readByAddress] refuses it. */
    private val isRelayedDevice: (address: String) -> Boolean = { true },
    /** Whether a service is relayed at all (false for the grinder's). */
    private val isRelayedService: (service: UUID) -> Boolean = { true },
) : BleTransport {

    /** Live device handles seen via scan/connect, so [readByAddress] can resolve them. */
    private val handles = ConcurrentHashMap<String, BleTransport.DeviceHandle>()

    /** Addresses whose connection-state is already being forwarded to the hub. */
    private val connTapped = ConcurrentHashMap.newKeySet<String>()

    override fun scan(matches: (name: String) -> Boolean): Flow<BleTransport.ScanMatch> =
        delegate.scan(matches).onEach { handles[it.device.address] = it.device }

    override suspend fun connect(device: BleTransport.DeviceHandle) = connect(device) {}

    override suspend fun connect(device: BleTransport.DeviceHandle, onLinkUp: () -> Unit) {
        handles[device.address] = device
        delegate.connect(device, onLinkUp)
        // Forward this device's connection-state changes to the hub once. The
        // StateFlow replays its current value, so the hub immediately learns the
        // post-connect state.
        if (connTapped.add(device.address)) {
            delegate.connectionState(device)
                .onEach { if (isRelayedDevice(device.address)) hub.onConnState(device.address, it.name) }
                .launchIn(scope)
        }
    }

    override fun currentLink(device: BleTransport.DeviceHandle): coffee.crema.ble.BleLink = delegate.currentLink(device)

    override suspend fun disconnect(device: BleTransport.DeviceHandle) = delegate.disconnect(device)

    // Its disconnect only forwards, so a late cleanup may go straight to the
    // delegate's own transport.
    override fun boundTransport(): BleTransport = delegate.boundTransport()

    override suspend fun <T> admit(
        request: coffee.crema.ble.LinkRequest,
        release: suspend () -> Unit,
        block: suspend () -> T,
    ): T = delegate.admit(request, release, block)

    override fun setAppForeground(foreground: Boolean) = delegate.setAppForeground(foreground)

    override fun setShotActive(active: Boolean) = delegate.setShotActive(active)

    // Forward the optional methods (see SwitchableBleTransport): the defaults
    // would silently disable the real radio's behaviour while hosting.
    override fun resolveByAddress(address: String, name: String?): BleTransport.DeviceHandle? =
        delegate.resolveByAddress(address, name)?.also { handles[it.address] = it }

    override suspend fun awaitAdvertisement(device: BleTransport.DeviceHandle, timeoutMs: Long): Boolean =
        delegate.awaitAdvertisement(device, timeoutMs)

    override fun isLinkHeldByStack(device: BleTransport.DeviceHandle): Boolean =
        delegate.isLinkHeldByStack(device)

    override val supportsPendingConnect: Boolean get() = delegate.supportsPendingConnect

    override suspend fun connectWhenAvailable(device: BleTransport.DeviceHandle, onLinkUp: () -> Unit) {
        handles[device.address] = device
        delegate.connectWhenAvailable(device, onLinkUp)
        if (connTapped.add(device.address)) {
            delegate.connectionState(device)
                .onEach { if (isRelayedDevice(device.address)) hub.onConnState(device.address, it.name) }
                .launchIn(scope)
        }
    }

    override fun connectionState(device: BleTransport.DeviceHandle): StateFlow<BleTransport.ConnState> =
        delegate.connectionState(device)

    override fun observe(
        device: BleTransport.DeviceHandle,
        service: UUID,
        characteristic: UUID,
    ): Flow<BleTransport.Notification> =
        delegate.observe(device, service, characteristic).onEach { n ->
            // Non-suspending tee — never blocks the manager's collection.
            if (!n.link.ended && isRelayedDevice(device.address) && isRelayedService(service)) {
                hub.onInbound(device.address, service, characteristic, n.data, n.atMs)
            }
        }

    override fun delivered(device: BleTransport.DeviceHandle, characteristic: UUID): Long =
        delegate.delivered(device, characteristic)

    override suspend fun write(
        device: BleTransport.DeviceHandle,
        service: UUID,
        characteristic: UUID,
        data: ByteArray,
        withoutResponse: Boolean,
    ) = delegate.write(device, service, characteristic, data, withoutResponse)

    override suspend fun writeStamped(device: BleTransport.DeviceHandle, service: UUID, characteristic: UUID, data: ByteArray): Long? =
        delegate.writeStamped(device, service, characteristic, data)

    override suspend fun read(
        device: BleTransport.DeviceHandle,
        service: UUID,
        characteristic: UUID,
    ): ByteArray = delegate.read(device, service, characteristic)

    override fun discoveredServices(device: BleTransport.DeviceHandle): List<String> =
        delegate.discoveredServices(device)

    override fun characteristicProperties(device: BleTransport.DeviceHandle, service: UUID, characteristic: UUID): Set<coffee.crema.ble.GattProperty>? =
        delegate.characteristicProperties(device, service, characteristic)

    override suspend fun requestConnectionPriority(device: BleTransport.DeviceHandle, high: Boolean) =
        delegate.requestConnectionPriority(device, high)

    override suspend fun requestLargeMtu(device: BleTransport.DeviceHandle): Int? =
        delegate.requestLargeMtu(device)

    override suspend fun rearmNotifications(device: BleTransport.DeviceHandle, service: UUID, characteristic: UUID) =
        delegate.rearmNotifications(device, service, characteristic)

    override suspend fun enableNotifications(device: BleTransport.DeviceHandle, service: UUID, characteristic: UUID) =
        delegate.enableNotifications(device, service, characteristic)

    /** Serve a hub read by address: resolve the handle and read through the
     *  delegate. This backs [RelayHub]'s `readSource`. */
    suspend fun readByAddress(address: String, service: UUID, char: UUID): ByteArray {
        check(isRelayedDevice(address) && isRelayedService(service)) { NOT_RELAYED }
        val handle = handles[address] ?: error("TappingBleTransport: no handle for $address")
        return delegate.read(handle, service, char)
    }
}
