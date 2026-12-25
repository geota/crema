package coffee.crema.ble

import android.bluetooth.BluetoothManager
import android.bluetooth.BluetoothProfile
import android.content.Context
import android.os.SystemClock
import android.util.Log
import androidx.annotation.VisibleForTesting
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.TimeoutCancellationException
import kotlinx.coroutines.cancel
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.buffer
import kotlinx.coroutines.flow.callbackFlow
import kotlinx.coroutines.flow.catch
import kotlinx.coroutines.flow.dropWhile
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.launchIn
import kotlinx.coroutines.flow.merge
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.mapNotNull
import kotlinx.coroutines.flow.onCompletion
import kotlinx.coroutines.flow.onEach
import no.nordicsemi.kotlin.ble.client.RemoteCharacteristic
import no.nordicsemi.kotlin.ble.client.RemoteService
import no.nordicsemi.kotlin.ble.client.RemoteServices
import no.nordicsemi.kotlin.ble.client.android.CentralManager
import no.nordicsemi.kotlin.ble.client.android.ConnectionPriority
import no.nordicsemi.kotlin.ble.client.android.Peripheral
import no.nordicsemi.kotlin.ble.client.android.ScanMode
import no.nordicsemi.kotlin.ble.client.android.ScanResult
import no.nordicsemi.kotlin.ble.client.android.native
import no.nordicsemi.kotlin.ble.core.CharacteristicProperty
import no.nordicsemi.kotlin.ble.core.ConnectionState
import no.nordicsemi.kotlin.ble.core.Manager
import no.nordicsemi.kotlin.ble.core.WriteType
import no.nordicsemi.kotlin.ble.environment.android.NativeAndroidEnvironment
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.time.Duration.Companion.seconds
import kotlin.uuid.ExperimentalUuidApi
import kotlin.uuid.toKotlinUuid

/**
 * [BleTransport] implemented over the Nordic Kotlin-BLE-Library (central role).
 *
 * This is the ONLY file in the app that imports `no.nordicsemi.*`. Nordic
 * types — [Peripheral], [CentralManager], `ConnectionState`, `kotlin.uuid.Uuid`
 * — do not cross the [BleTransport] boundary; the managers above see only the
 * Crema-owned types in [BleTransport].
 *
 * ## Lifecycle
 *
 * The [NativeAndroidEnvironment] registers a Bluetooth broadcast receiver and
 * MUST be `close()`d. This class is created once (its [environment] is created
 * here) and [close]d from `MainViewModel.onCleared()`. [close] tears down the
 * Nordic [CentralManager] and the environment together.
 *
 * ## Notification losslessness
 *
 * Nordic's `characteristic.subscribe()` returns a cold `Flow<ByteArray>` — not
 * a `StateFlow` — so no notification is conflated at the source. [observe]
 * wraps that flow, stamps each value with an `elapsedRealtime()` timestamp at
 * delivery, and buffers (`SUSPEND` overflow, unbounded) so a briefly-slow
 * consumer back-pressures the producer rather than dropping samples. The Rust
 * core counts every ShotSample / weight sample, so this is load-bearing.
 *
 * @param context an application [Context]; used to build the environment.
 */
@OptIn(ExperimentalUuidApi::class)
class NordicBleTransport(context: Context) : BleTransport {

    /** The platform view of the stack's links — see [isLinkHeldByStack]. */
    private val bluetoothManager: BluetoothManager? =
        context.applicationContext.getSystemService(BluetoothManager::class.java)

    /**
     * The transport's own coroutine scope. Connections and the central manager
     * live on it; [close] cancels it. A [SupervisorJob] so one failed
     * connection does not tear the others down.
     */
    private val scope = CoroutineScope(SupervisorJob() + (TestRadio.current?.dispatcher ?: EmptyCoroutineContext))

    /**
     * Native Android BLE environment. Owns a broadcast receiver — see [close].
     * `isNeverForLocationFlagSet = true`: Crema's manifest declares
     * `BLUETOOTH_SCAN` with `usesPermissionFlags="neverForLocation"`, so the
     * scan does not derive location and no `ACCESS_FINE_LOCATION` is needed.
     */
    private val environment: NativeAndroidEnvironment =
        NativeAndroidEnvironment.getInstance(
            context.applicationContext,
            isNeverForLocationFlagSet = true,
        )

    /** The Nordic central manager — one per app, created on [environment]. */
    private val centralManager: CentralManager =
        TestRadio.current?.make?.invoke(scope) ?: CentralManager.native(environment, scope)

    /**
     * Maps a [BleTransport.DeviceHandle] back to the live Nordic [Peripheral].
     * Populated by [scan] when a device is matched; the managers only ever
     * hand back handles this transport itself produced.
     */
    private val peripherals = ConcurrentHashMap<NordicDeviceHandle, Peripheral>()

    /** Per-device mirror of the coarse [BleTransport.ConnState]. */
    private val states = ConcurrentHashMap<NordicDeviceHandle, MutableStateFlow<BleTransport.ConnState>>()

    /** Per-device discovered GATT service UUIDs (lowercased), captured once at
     *  [connect] and served by [discoveredServices] for scale identification. */
    private val serviceUuids = ConcurrentHashMap<NordicDeviceHandle, List<String>>()

    /** Per-device discovered characteristics' properties, by lowercased
     *  "service/characteristic", captured with [serviceUuids]. */
    private val characteristicProps = ConcurrentHashMap<NordicDeviceHandle, Map<String, Set<GattProperty>>>()

    /** Per-device job mirroring [Peripheral.state] into [states]; cancelled + replaced
     *  on every [connect] so repeated connects (each reconnect attempt) don't stack
     *  duplicate collectors all racing to write the same state (issue 10). */
    private val stateMirrorJobs = ConcurrentHashMap<NordicDeviceHandle, Job>()

    /**
     * One link the background connect makes ([connectWhenAvailable]), from its
     * request until it is let go or reported lost.
     *
     * When such a link drops, Android keeps the GATT client and reconnects by
     * itself, and Nordic's state goes from Connected back to Connecting, never
     * Disconnected. The managers then never heard of the drop: the
     * subscriptions had ended with it, so a DE1 stayed "ready" without data.
     * So the transport takes over here ([watchBackgroundLink]): it closes the
     * client and reports the drop as [BleTransport.ConnState.FAILED], as on a
     * direct link, and the managers reconnect.
     *
     * [backgroundLinks] holds the device's current one. Whoever takes it out
     * (the loss, our own [disconnect], a failed or withdrawn connect, a new
     * connect, [close]) is the one who says how it ended, so it ends once.
     */
    private class BackgroundLink {
        /** The link has been up: only then can it be lost. */
        @Volatile var up = false

        /** Completed as the loss is noticed: what waits on this link ends. */
        val lost = CompletableDeferred<Unit>()

        /** Null once [lost], to end a wait. */
        val loss: Flow<Nothing?> = flow {
            lost.await()
            emit(null)
        }
    }

    private val backgroundLinks = ConcurrentHashMap<NordicDeviceHandle, BackgroundLink>()

    /** Per device, the close of its last lost background link: the next
     *  connect waits for it, or it would close the new link. */
    private val lossCloses = ConcurrentHashMap<NordicDeviceHandle, Job>()

    /**
     * Per device, its lost background link, until a later link is ready
     * ([awaitServices]). Meanwhile reads, writes and subscribes throw
     * ([awaitDiscovered]) instead of waiting for that later link: they were
     * meant for the lost one, a manager's retry of a stop included.
     */
    private val lostLinks = ConcurrentHashMap<NordicDeviceHandle, BackgroundLink>()

    /** A [BleTransport.DeviceHandle] backed by a Nordic [Peripheral]. */
    private class NordicDeviceHandle(
        override val name: String?,
        override val address: String,
    ) : BleTransport.DeviceHandle {
        // Identity is the BLE address — the same physical device scanned twice
        // must map to the same handle / Peripheral entry.
        override fun equals(other: Any?): Boolean =
            other is NordicDeviceHandle && other.address == address

        override fun hashCode(): Int = address.hashCode()
    }

    // ---- Scan -------------------------------------------------------------

    /** Last notification delivery per handle (`elapsedRealtime()`), seeded at
     *  connect — the advert-while-connected probe's quiet-window input. */
    private val lastNotifyAtMs = ConcurrentHashMap<NordicDeviceHandle, Long>()

    /** Last advert-probe action per handle, for the reaprime-style throttle. */
    private val lastAdvertProbeAtMs = ConcurrentHashMap<NordicDeviceHandle, Long>()

    /**
     * reaprime's advert-while-connected detector: a peripheral we believe is
     * connected should not be advertising — its adverts showing up in the scan
     * usually mean it rebooted or dropped under us WITHOUT the OS delivering a
     * disconnect callback (reaprime observed exactly this after a peer power
     * loss). Some peripherals do legitimately advertise while connected, so
     * the advert alone is not enough: the link must ALSO have gone quiet
     * ([ADVERT_QUIET_MS] with no notification). Probes are throttled per
     * device ([ADVERT_PROBE_THROTTLE_MS], reaprime's spacing); the action is
     * a transport-level teardown, which the managers' reconnect supervisors
     * pick up as a normal drop.
     */
    private fun advertWhileConnectedProbe(address: String) {
        val entry = states.entries.firstOrNull { it.key.address == address } ?: return
        if (entry.value.value != BleTransport.ConnState.CONNECTED) return
        val handle = entry.key
        val now = SystemClock.elapsedRealtime()
        if (now - (lastNotifyAtMs[handle] ?: 0L) < ADVERT_QUIET_MS) return
        val lastProbe = lastAdvertProbeAtMs[handle] ?: 0L
        if (now - lastProbe < ADVERT_PROBE_THROTTLE_MS) return
        lastAdvertProbeAtMs[handle] = now
        Log.w(
            TAG,
            "${handle.address} is advertising while believed connected and has been " +
                "quiet ≥${ADVERT_QUIET_MS / 1000}s — presuming a dead link, forcing teardown",
        )
        scope.launch { runCatching { disconnect(handle) } }
    }

    /** What the [linkScheduler] asks of the shared scan: paused, and fast. */
    private val linkSchedulerPaused = MutableStateFlow(false)
    private val linkSchedulerSpeed = MutableStateFlow(true)

    /**
     * The ONLY scan this app runs ([SharedScan]). Every search — the DE1's and
     * each scale's by name, a reconnect waiting for a device to advertise
     * again — is a filter over it, so concurrent searches cost one radio scan
     * and one scan start. It follows the adapter (stopped while Bluetooth is
     * off, started again when it returns), restarts when silent or every
     * 4 min, retries any failure with a backoff, and every start waits for
     * Android's scan-start budget ([ScanStartBudget]).
     *
     * Unfiltered (empty Nordic filter block): neither the DE1 nor the Bookoo
     * scale reliably advertises its 128-bit service UUID, so the name is
     * matched in Kotlin instead, the same rule the legacy de1app uses.
     */
    private val sharedScan: SharedScan<ScanResult> = SharedScan(
        scope = scope,
        adapterOn = centralManager.state.map { it == Manager.State.POWERED_ON },
        budget = ScanStartBudget(
            nowMs = SystemClock::elapsedRealtime,
            onDeferred = { Log.i(TAG, "BLE scan start deferred ${it}ms to stay within Android's scan-start limit") },
        ),
        nowMs = SystemClock::elapsedRealtime,
        physicalScan = { lowLatency ->
            val mode = if (lowLatency) ScanMode.LOW_LATENCY else ScanMode.BALANCED
            centralManager.scan(options = CentralManager.ScanOptions(mode = mode)) { /* no filter — see above */ }
                // Every advertisement is a sighting for the link scheduler and
                // feeds the dead-link probe above, guarded so neither can ever
                // kill the shared scan.
                .onEach { result ->
                    runCatching {
                        // Kept only for the devices this app connects (see
                        // LinkScheduler.sighted): a connect targets the
                        // peripheral the scan just saw, not a stale handle (#65).
                        linkScheduler.sighted(result.peripheral.address, result.peripheral)
                    }
                    runCatching { advertWhileConnectedProbe(result.peripheral.address) }
                }
        },
        retryBackoffMs = { scanRetryBackoffMs(it.toLong()) },
        log = { Log.i(TAG, it) },
        paused = linkSchedulerPaused,
        lowLatency = linkSchedulerSpeed,
    )

    /**
     * Hands the radio to one link attempt at a time, after a sighting, with
     * the scan paused ([LinkScheduler]). Created after [sharedScan] reads its
     * flows, so they go through these forwarding state flows.
     */
    private val linkScheduler: LinkScheduler<Peripheral> by lazy {
        LinkScheduler<Peripheral>(
            scope = scope,
            nowMs = SystemClock::elapsedRealtime,
            keepScanning = { sharedScan.results.collect {} },
            // A device this app has a handle for (scan-matched or remembered).
            isKnown = { address -> states.keys.any { it.address.equals(address, ignoreCase = true) } },
            scanRunning = sharedScan.running,
            log = { Log.i(TAG, it) },
        ).also { s ->
            s.scanPaused.onEach { linkSchedulerPaused.value = it }.launchIn(scope)
            s.lowLatency.onEach { linkSchedulerSpeed.value = it }.launchIn(scope)
        }
    }

    override suspend fun <T> admit(request: LinkRequest, release: suspend () -> Unit, block: suspend () -> T): T =
        linkScheduler.admit(request, release, block)

    override fun setAppForeground(foreground: Boolean) = linkScheduler.setForeground(foreground)

    override fun setShotActive(active: Boolean) = linkScheduler.setShotActive(active)

    private val rawScan = sharedScan.results

    override fun scan(matches: (name: String) -> Boolean): Flow<BleTransport.ScanMatch> =
        rawScan
            .mapNotNull { result ->
                val peripheral = result.peripheral
                val name = result.advertisingData.name ?: peripheral.name
                Log.d(
                    TAG,
                    "Scan saw: name=${name ?: "(none)"} addr=${peripheral.address} " +
                        "rssi=${result.rssi}",
                )
                if (name == null || !matches(name)) return@mapNotNull null
                val handle = NordicDeviceHandle(name, peripheral.address)
                // Remember the peripheral so connect() can resolve the handle.
                peripherals[handle] = peripheral
                states.getOrPut(handle) {
                    MutableStateFlow(BleTransport.ConnState.DISCONNECTED)
                }
                // The packet that matched counts as a sighting: the raw hook
                // above heard it before this handle existed, so it was not
                // yet a device this app connects.
                runCatching { linkScheduler.sighted(peripheral.address, peripheral) }
                BleTransport.ScanMatch(handle, name)
            }

    override fun resolveByAddress(address: String, name: String?): BleTransport.DeviceHandle? =
        runCatching {
            // Mint the peripheral straight from the MAC — the OS resolves it
            // without any advertisement, so this works where the unfiltered
            // scan is throttled to silence (screen off, reaprime #107).
            val peripheral = centralManager.getPeripheralById(address)
                ?: return@runCatching null
            val handle = NordicDeviceHandle(name ?: peripheral.name, address)
            peripherals[handle] = peripheral
            states.getOrPut(handle) {
                MutableStateFlow(BleTransport.ConnState.DISCONNECTED)
            }
            handle
        }.onFailure {
            Log.w(TAG, "resolveByAddress($address) failed: ${it.message}")
        }.getOrNull()

    // ---- Connect ----------------------------------------------------------

    /**
     * Wait (up to [timeoutMs]) for the device to re-advertise, matched by
     * address, then refresh its cached [Peripheral] to the one the scan just saw.
     * On RECONNECT this primes Android's stack with the device's current
     * advertisement so the following direct [connect] succeeds against a
     * power-cycled peer instead of 133-storming a stale handle (geota/crema#65).
     *
     * It listens on the one shared [rawScan], so the DE1 and both scales
     * waiting at once cost no extra scan. (It used to start its own scan
     * "filtered on the address", one more start per wait; but Nordic never
     * hands the address to Android — `ScanFilterUtils` leaves
     * `setDeviceAddress` out, as it only matches PUBLIC addresses — so to
     * Android that scan was unfiltered too, and only used up the five starts
     * per 30 s the DE1's search needs.)
     */
    override suspend fun awaitAdvertisement(
        device: BleTransport.DeviceHandle,
        timeoutMs: Long,
    ): Boolean {
        val handle = device as NordicDeviceHandle
        // The deadline runs from when the scan is up, so a start waiting for
        // the budget or for Bluetooth doesn't use up the caller's attempt.
        val result = sharedScan.awaitResult(timeoutMs) { it.peripheral.address == handle.address } ?: return false
        // Refresh the cached peripheral so connect() targets the current GATT.
        peripherals[handle] = result.peripheral
        Log.i(TAG, "${handle.address} re-advertised — reconnecting")
        return true
    }

    // getConnectionState needs BLUETOOTH_CONNECT; a missing grant throws
    // SecurityException, which the runCatching below turns into "unknown"
    // (false). Lint can't see that handler, hence the narrow suppression.
    @android.annotation.SuppressLint("MissingPermission")
    override fun isLinkHeldByStack(device: BleTransport.DeviceHandle): Boolean {
        val handle = device as NordicDeviceHandle
        val manager = bluetoothManager ?: return false
        val adapter = manager.adapter ?: return false
        // getRemoteDevice throws on a malformed address; getConnectionState
        // throws SecurityException without BLUETOOTH_CONNECT. Either way: unknown.
        return runCatching {
            val remote = adapter.getRemoteDevice(handle.address)
            manager.getConnectionState(remote, BluetoothProfile.GATT) == BluetoothProfile.STATE_CONNECTED
        }.getOrDefault(false)
    }

    override suspend fun connect(device: BleTransport.DeviceHandle) = connect(device) {}

    override suspend fun connect(device: BleTransport.DeviceHandle, onLinkUp: () -> Unit) {
        val handle = device as NordicDeviceHandle
        // The peripheral the scan heard last, so the connect targets the GATT
        // it advertises now rather than a stale handle (#65).
        linkScheduler.lastSighting(handle.address)?.let { peripherals[handle] = it }
        val peripheral = peripherals[handle]
            ?: error("connect() for an unknown device handle ${handle.address}")
        lossCloses[handle]?.join()
        awaitReleaseGap(handle.address)
        prepareConnect(handle, peripheral)
        val role = currentCoroutineContext()[AdmittedLink]?.role
        // Direct connection; Nordic applies its own connect timeout + retries
        // (the timeout covers them all), closing the GATT client between
        // attempts. The link scheduler connects only to a device it just heard
        // advertising, so a timeout is a real failure: two quick retries for a
        // stack's first-try GATT_ERROR(133), not a long storm. decaid dropped
        // its native retry loop altogether ("raced app-level reconnects").
        try {
            centralManager.connect(
                peripheral = peripheral,
                options = CentralManager.ConnectionOptions.Direct(
                    timeout = CONNECT_TIMEOUT_S.seconds,
                    retry = CONNECT_RETRIES,
                    retryDelay = CONNECT_RETRY_DELAY_S.seconds,
                    // A scale's 20-byte frames fit the default MTU: no MTU
                    // exchange, one round trip less before discovery.
                    automaticallyRequestHighestValueLength = role?.isScale != true,
                ),
            )
        } catch (t: TimeoutCancellationException) {
            // Nordic reports its own Direct timeout (an absent or asleep device
            // never answered) as a TimeoutCancellationException. Thrown at a
            // caller that is still active, it is a failed connect, not a
            // cancellation: rethrown as one it ended the managers' reconnect
            // sessions silently (owner report 2026-12-11). The caller's own
            // cancellation still propagates.
            noteReleased(handle.address)
            currentCoroutineContext().ensureActive()
            throw BleLinkException("${handle.address} did not answer the connect (${t.message})", t)
        } catch (t: Throwable) {
            // Nordic closed the GATT client of the failed (or cancelled) connect.
            noteReleased(handle.address)
            throw t
        }
        // Linked; service discovery follows (timed separately by the caller).
        onLinkUp()
        awaitServices(handle, peripheral)
    }

    override val supportsPendingConnect: Boolean get() = true

    /**
     * The long-lived background connect (see [BleTransport.connectWhenAvailable]):
     * Android's `autoConnect = true`, which parks the address in the
     * controller's accept list and connects whenever the device advertises —
     * no app-side scanning, so neither the screen-off scan block nor the
     * scan-start budget applies, and it waits indefinitely at ~zero cost.
     *
     * Chosen over a long address-filtered scan because a scan would still need
     * a separate direct connect afterwards (and a slot in the 5-starts-per-30 s
     * scan budget), while the pending connect IS the connect. Its known weak
     * spot — autoConnect to a device the stack hasn't seen since Bluetooth last
     * restarted, or a cheap stack answering with GATT 133 — surfaces as a
     * thrown failure here, and the supervisor falls back to scan-then-connect.
     */
    override suspend fun connectWhenAvailable(device: BleTransport.DeviceHandle, onLinkUp: () -> Unit) {
        val handle = device as NordicDeviceHandle
        // A FRESH peripheral from the address each time — never a stale handle.
        val peripheral = runCatching { centralManager.getPeripheralById(handle.address) }.getOrNull()
            ?: peripherals[handle]
            ?: error("connectWhenAvailable() could not resolve ${handle.address}")
        peripherals[handle] = peripheral
        lossCloses[handle]?.join()
        val link = BackgroundLink()
        prepareConnect(handle, peripheral, link)
        try {
            centralManager.connect(
                peripheral = peripheral,
                options = CentralManager.ConnectionOptions.AutoConnect(
                    automaticallyRequestHighestValueLength = currentCoroutineContext()[AdmittedLink]?.role?.isScale != true,
                ),
            )
            // Whether connect() returns once the request is queued or once
            // linked, wait for the link itself: skip any stale state from the
            // previous drop, then take the first Connected or a failure.
            // A link lost as it came up is closed, and never gets there.
            val linked = peripheral.state
                .dropWhile { it !is ConnectionState.Connecting && it !is ConnectionState.Connected }
            val end = merge(linked, link.loss)
                .first {
                    it == null || it is ConnectionState.Connected ||
                        (it is ConnectionState.Disconnected && it.toConnState() == BleTransport.ConnState.FAILED)
                }
            if (end == null) throw BleLinkException("${handle.address} dropped as it linked")
            if (end !is ConnectionState.Connected) error("pending connect failed: ${(end as ConnectionState.Disconnected).reason}")
            link.up = true
        } catch (c: CancellationException) {
            // Withdraw the pending connect (closes the GATT client) — a kick
            // or the foreground fast path is taking over.
            val ours = endBackgroundLink(handle, link)
            withContext(NonCancellable) { runCatching { peripheral.disconnect() } }
            if (link.up) noteReleased(handle.address)
            if (ours) states[handle]?.value = BleTransport.ConnState.DISCONNECTED
            throw c
        }
        // Discovery and what follows hold the radio alone (#1067).
        currentCoroutineContext()[AdmittedLink]?.onLinkUp?.invoke()
        onLinkUp()
        awaitServices(handle, peripheral, link)
    }

    /** Mirror the peripheral's state and seed the per-connect bookkeeping.
     *  [background]: the link is the background connect's. */
    private fun prepareConnect(handle: NordicDeviceHandle, peripheral: Peripheral, background: BackgroundLink? = null) {
        val stateFlow = states.getOrPut(handle) {
            MutableStateFlow(BleTransport.ConnState.DISCONNECTED)
        }
        // Mirror the Nordic ConnectionState into the coarse ConnState flow for as
        // long as this transport lives. Cancel any prior mirror for this handle first
        // so repeated connect()s (every reconnect attempt) don't stack duplicate
        // collectors all racing to write the same state (issue 10).
        stateMirrorJobs.remove(handle)?.cancel()
        if (background != null) {
            backgroundLinks[handle] = background
            stateMirrorJobs[handle] = watchBackgroundLink(handle, peripheral, background, stateFlow)
            stateFlow.value = BleTransport.ConnState.CONNECTING
            lastNotifyAtMs[handle] = SystemClock.elapsedRealtime()
            return
        }
        backgroundLinks.remove(handle)
        var linked = false
        stateMirrorJobs[handle] = peripheral.state
            .onEach {
                stateFlow.value = it.toConnState()
                // A link that goes away starts the gap before the next connect.
                if (it is ConnectionState.Connected) linked = true
                if (it is ConnectionState.Disconnected && linked) {
                    linked = false
                    noteReleased(handle.address)
                }
            }
            .launchIn(scope)

        stateFlow.value = BleTransport.ConnState.CONNECTING
        // Seed the advert-probe's quiet-window clock: a link with no
        // notifications yet measures its silence from the connect, not from
        // epoch (which would make it instantly probe-eligible).
        lastNotifyAtMs[handle] = SystemClock.elapsedRealtime()
    }

    /**
     * [prepareConnect]'s state mirror for a background link: the same, except
     * that a drop of a link that was up is its loss ([onBackgroundLinkLost]).
     *
     * The drop comes from `Peripheral.disconnections`, which doesn't replay: it
     * is collected from before the connect. The state is watched too, for a
     * drop just as the link comes up; alone it isn't enough, as a quick
     * Connecting → Connected can be skipped.
     */
    private fun watchBackgroundLink(
        handle: NordicDeviceHandle,
        peripheral: Peripheral,
        link: BackgroundLink,
        stateFlow: MutableStateFlow<BleTransport.ConnState>,
    ): Job = scope.launch(start = CoroutineStart.UNDISPATCHED) {
        val watch = this
        fun lost() {
            if (backgroundLinks[handle] === link) onBackgroundLinkLost(handle, peripheral, link, stateFlow)
            watch.cancel()
        }
        // Our own disconnects come here too, and aren't losses.
        launch(start = CoroutineStart.UNDISPATCHED) {
            peripheral.disconnections.collect { if (link.up && !it.isUserInitiated) lost() }
        }
        // The state left by the last link is no news of this one.
        val before = peripheral.state.value as? ConnectionState.Disconnected
        peripheral.state.dropWhile { it === before }.collect {
            when {
                it is ConnectionState.Connected -> link.up = true
                link.up && it is ConnectionState.Connecting -> return@collect lost()
                link.up && it is ConnectionState.Disconnected && !it.isUserInitiated -> return@collect lost()
                link.up && it is ConnectionState.Disconnected -> noteReleased(handle.address)
            }
            stateFlow.value = it.toConnState()
        }
    }

    /** We end [link] ourselves: its watch says nothing more. False when it had
     *  ended already, and that was said. */
    private fun endBackgroundLink(handle: NordicDeviceHandle, link: BackgroundLink): Boolean =
        backgroundLinks.remove(handle, link).also { if (it) stateMirrorJobs.remove(handle)?.cancel() }

    /** Close the lost [link]'s GATT client, which would reconnect by itself,
     *  then report the loss, unless something else ended the link meanwhile. */
    private fun onBackgroundLinkLost(
        handle: NordicDeviceHandle,
        peripheral: Peripheral,
        link: BackgroundLink,
        stateFlow: MutableStateFlow<BleTransport.ConnState>,
    ) {
        lostLinks[handle] = link // before the waits end, so a retry finds it
        if (!link.lost.complete(Unit)) return // both watches saw the one drop
        Log.i(TAG, "${handle.address} lost its background link; closing it")
        // On the transport's scope: the close must outlive the mirror.
        lossCloses[handle] = scope.launch(start = CoroutineStart.UNDISPATCHED) {
            withContext(NonCancellable) { runCatching { peripheral.disconnect() } }
            noteReleased(handle.address)
            if (backgroundLinks.remove(handle, link)) stateFlow.value = BleTransport.ConnState.FAILED
        }
    }

    /**
     * The device's services once discovered. After a background link was lost
     * it throws instead ([lostLinks]), and a wait under way ends: neither
     * Android's own reconnect nor the managers' next link may get what was
     * meant for the lost one.
     */
    private suspend fun awaitDiscovered(handle: NordicDeviceHandle, peripheral: Peripheral): List<RemoteService> {
        fun lostLink() = BleLinkException("${handle.address} lost its link")
        if (lostLinks.containsKey(handle)) throw lostLink()
        val discovered = peripheral.services().mapNotNull { (it as? RemoteServices.Discovered)?.services }
        val link = backgroundLinks[handle] ?: return discovered.first()
        val services = merge(link.loss, discovered).first()
        if (services == null || link.lost.isCompleted) throw lostLink()
        return services
    }

    /**
     * Wait for service discovery to reach a terminal state, so the caller can
     * observe()/write() characteristics immediately after. services() is a
     * StateFlow that emits Unknown, then Discovering, then Discovered (or Failed).
     * [link]: the background link being made, if it is one.
     */
    private suspend fun awaitServices(handle: NordicDeviceHandle, peripheral: Peripheral, link: BackgroundLink? = null) {
        // Bounded, and ended by a drop: if the link goes during discovery,
        // Nordic puts services back to Unknown and a direct link never comes
        // back, so waiting for Discovered/Failed alone hung the connect in
        // DISCOVERING for good — "stuck connecting" (owner report 2026-12-11).
        // Decenza bounds the same step (DISCOVERY_TIMEOUT_MS, 20 s).
        val outcome: Any? = withTimeoutOrNull(DISCOVERY_TIMEOUT_MS) {
            merge(
                peripheral.services().filter { it is RemoteServices.Discovered || it is RemoteServices.Failed },
                peripheral.state.filter { it is ConnectionState.Disconnected },
            ).first()
        }
        if (outcome == null || outcome is ConnectionState.Disconnected) {
            // Close what is left so the next attempt starts from a clean GATT.
            // A background link's loss may have said it already.
            val ours = link == null || endBackgroundLink(handle, link)
            withContext(NonCancellable) { runCatching { peripheral.disconnect() } }
            if (ours) states[handle]?.value = BleTransport.ConnState.DISCONNECTED
            noteReleased(handle.address)
            throw BleLinkException(
                if (outcome == null) {
                    "Service discovery on ${handle.address} timed out after ${DISCOVERY_TIMEOUT_MS / 1000}s"
                } else {
                    "${handle.address} dropped during service discovery"
                },
            )
        }
        when (val resolved = outcome as RemoteServices) {
            is RemoteServices.Failed -> error("Service discovery failed: ${resolved.reason}")
            is RemoteServices.Discovered -> {
                // Capture the discovered service UUIDs for scale identification
                // (a distinctive service names the codec when the advertised
                // name can't — Acaia generation, rebrand, mixed-case).
                lostLinks[handle]?.let { if (it !== link) lostLinks.remove(handle, it) } // an earlier one
                serviceUuids[handle] = resolved.services.map { it.uuid.toString().lowercase() }
                characteristicProps[handle] = resolved.services.flatMap { s ->
                    s.characteristics.map { c ->
                        gattKey(s.uuid.toString(), c.uuid.toString()) to c.properties.mapNotNull { it.toGattProperty() }.toSet()
                    }
                }.toMap()
                // Dump the full GATT table to Logcat. This is how Bookoo
                // characteristics beyond the weight-notify one (e.g. a
                // battery/timer/command channel) get discovered without a
                // sniffer — see ScaleBleManager / bookoo.rs.
                logGatt(handle, resolved)
            }
            else -> Unit // Unknown/Discovering can't reach here (see first{} above)
        }
    }

    override fun discoveredServices(device: BleTransport.DeviceHandle): List<String> =
        serviceUuids[device as? NordicDeviceHandle] ?: emptyList()

    override fun characteristicProperties(device: BleTransport.DeviceHandle, service: UUID, characteristic: UUID): Set<GattProperty>? {
        val table = characteristicProps[device as? NordicDeviceHandle] ?: return null
        return table[gattKey(service.toString(), characteristic.toString())] ?: emptySet()
    }

    private fun gattKey(service: String, characteristic: String) = "${service.lowercase()}/${characteristic.lowercase()}"

    private fun CharacteristicProperty.toGattProperty(): GattProperty? = when (this) {
        CharacteristicProperty.READ -> GattProperty.READ
        CharacteristicProperty.WRITE -> GattProperty.WRITE
        CharacteristicProperty.WRITE_WITHOUT_RESPONSE -> GattProperty.WRITE_WITHOUT_RESPONSE
        CharacteristicProperty.NOTIFY -> GattProperty.NOTIFY
        CharacteristicProperty.INDICATE -> GattProperty.INDICATE
        else -> null
    }

    /**
     * Log every discovered GATT service and, under each, every characteristic
     * with its UUID and decoded properties (READ / WRITE / WRITE_NO_RESPONSE /
     * NOTIFY / INDICATE / …). Called once per connect, after discovery.
     */
    private fun logGatt(handle: NordicDeviceHandle, discovered: RemoteServices.Discovered) {
        // A grinder's name suffix may derive from its serial: logged by its prefix.
        val label = handle.name?.let { n -> coffee.crema.core.grinderShownName(n).takeIf { it != "grinder" } ?: n } ?: handle.address
        Log.i(TAG, "GATT for $label (${handle.address}): ${discovered.services.size} service(s)")
        for (service in discovered.services) {
            Log.i(TAG, "  service ${service.uuid}")
            for (characteristic in service.characteristics) {
                // CharacteristicProperty has eight values; render the set in a
                // stable, readable form. An empty set prints as "(none)".
                val props = characteristic.properties
                    .map { it.name }
                    .sorted()
                    .joinToString(", ")
                    .ifEmpty { "(none)" }
                Log.i(TAG, "    char ${characteristic.uuid}  [$props]")
            }
        }
    }

    override suspend fun requestConnectionPriority(device: BleTransport.DeviceHandle, high: Boolean) {
        val handle = device as NordicDeviceHandle
        val peripheral = peripherals[handle] ?: return
        val priority = if (high) ConnectionPriority.HIGH else ConnectionPriority.BALANCED
        // Best-effort: the request can be refused (stack policy) or the
        // parameter-change event can simply never arrive (many stacks don't
        // report it) — neither should stall or fail the caller.
        runCatching {
            withTimeout(5_000) { peripheral.requestConnectionPriority(priority) }
        }.onSuccess {
            Log.i(TAG, "Connection priority $priority accepted for ${handle.address}: $it")
        }.onFailure {
            Log.i(TAG, "Connection priority $priority not applied for ${handle.address}: ${it.message}")
        }
    }

    override suspend fun requestLargeMtu(device: BleTransport.DeviceHandle): Int? {
        val handle = device as NordicDeviceHandle
        val peripheral = peripherals[handle] ?: return null
        // Nordic's public MTU call asks for the highest (517), like decaid.
        return runCatching {
            withTimeout(5_000) { peripheral.requestHighestValueLength() }
            peripheral.mtu.value
        }.onSuccess {
            Log.i(TAG, "MTU for ${handle.address}: $it")
        }.onFailure {
            Log.i(TAG, "MTU request not applied for ${handle.address}: ${it.message}")
        }.getOrNull()
    }

    override suspend fun enableNotifications(
        device: BleTransport.DeviceHandle,
        service: UUID,
        characteristic: UUID,
    ) {
        // Awaits the CCCD write on Nordic's GATT queue; a no-op once the
        // running subscribe() collection has turned notifications on.
        remoteCharacteristic(device, service, characteristic, "enableNotifications").setNotifying(true)
    }

    /** The discovered [characteristic] of [service] on [device]; throws when absent. */
    private suspend fun remoteCharacteristic(
        device: BleTransport.DeviceHandle,
        service: UUID,
        characteristic: UUID,
        caller: String,
    ): RemoteCharacteristic {
        val handle = device as NordicDeviceHandle
        val peripheral = peripherals[handle]
            ?: error("$caller() for an unknown device handle ${handle.address}")
        val serviceUuid = service.toKotlinUuid()
        val charUuid = characteristic.toKotlinUuid()
        return awaitDiscovered(handle, peripheral)
            .firstOrNull { it.uuid == serviceUuid }
            ?.characteristics
            ?.firstOrNull { it.uuid == charUuid }
            ?: error("Characteristic $characteristic not found in service $service")
    }

    override suspend fun rearmNotifications(
        device: BleTransport.DeviceHandle,
        service: UUID,
        characteristic: UUID,
    ) {
        val remote = remoteCharacteristic(device, service, characteristic, "rearmNotifications")
        // setNotifying(true) is a no-op while Nordic believes the CCCD is on
        // (BaseRemoteCharacteristic short-circuits on isNotifying), so turn it
        // off first: two awaited CCCD writes, in order, on Nordic's GATT queue.
        // The running subscribe() collection survives (it only ends on a
        // service-invalidated event).
        remote.setNotifying(false)
        remote.setNotifying(true)
    }

    override suspend fun disconnect(device: BleTransport.DeviceHandle) {
        val handle = device as NordicDeviceHandle
        val peripheral = peripherals[handle] ?: return
        backgroundLinks[handle]?.let { endBackgroundLink(handle, it) } // no loss any more
        states[handle]?.value = BleTransport.ConnState.DISCONNECTING
        runCatching { peripheral.disconnect() }
            .onFailure { Log.w(TAG, "disconnect(${handle.address}) failed", it) }
        states[handle]?.value = BleTransport.ConnState.DISCONNECTED
        noteReleased(handle.address)
    }

    /** When each address's GATT client was last let go (`elapsedRealtime()`). */
    private val releasedAt = ConcurrentHashMap<String, Long>()

    private fun noteReleased(address: String) {
        releasedAt[address.uppercase()] = SystemClock.elapsedRealtime()
    }

    /**
     * Keep [RELEASE_GAP_MS] between letting a device's GATT client go and
     * connecting it again: a connect straight after a close is a known
     * GATT_ERROR(133) cause (decaid keeps 2 s between connect and disconnect
     * of a device; Decenza closes before it reconnects).
     */
    private suspend fun awaitReleaseGap(address: String) {
        val at = releasedAt[address.uppercase()] ?: return
        val wait = at + RELEASE_GAP_MS - SystemClock.elapsedRealtime()
        if (wait > 0) delay(wait)
    }

    override fun connectionState(device: BleTransport.DeviceHandle): StateFlow<BleTransport.ConnState> {
        val handle = device as NordicDeviceHandle
        return states.getOrPut(handle) {
            MutableStateFlow(BleTransport.ConnState.DISCONNECTED)
        }.asStateFlow()
    }

    // ---- Observe ----------------------------------------------------------

    override fun observe(
        device: BleTransport.DeviceHandle,
        service: UUID,
        characteristic: UUID,
    ): Flow<BleTransport.Notification> {
        val handle = device as NordicDeviceHandle
        // callbackFlow with an unbounded SUSPEND buffer: a lossless,
        // non-conflating, ordered stream. If the consumer is briefly slow the
        // producer back-pressures rather than dropping a sample.
        return callbackFlow {
            val peripheral = peripherals[handle]
                ?: error("observe() for an unknown device handle ${handle.address}")
            val charUuid = characteristic.toKotlinUuid()
            val serviceUuid = service.toKotlinUuid()

            // Resolve the characteristic from the discovered services. connect()
            // has already awaited discovery, so Discovered is expected here.
            val remote: RemoteCharacteristic = awaitDiscovered(handle, peripheral)
                .firstOrNull { it.uuid == serviceUuid }
                ?.characteristics
                ?.firstOrNull { it.uuid == charUuid }
                ?: error("Characteristic $characteristic not found in service $service")

            // subscribe() is cold and returns a Flow<ByteArray>; collecting it
            // enables the CCCD. Stamp at delivery — the same elapsedRealtime()
            // clock CremaBridge.onNotification expects.
            val job = remote.subscribe()
                .onEach { value ->
                    val at = SystemClock.elapsedRealtime()
                    // Liveness stamp for the advert-while-connected probe.
                    lastNotifyAtMs[handle] = at
                    trySend(
                        BleTransport.Notification(
                            characteristic = characteristic,
                            data = value,
                            atMs = at,
                        ),
                    )
                }
                .onCompletion { close(it) }
                .launchIn(this@callbackFlow)

            awaitClose { job.cancel() }
        }.buffer(
            capacity = Channel.UNLIMITED,
            onBufferOverflow = BufferOverflow.SUSPEND,
        )
    }

    // ---- Write ------------------------------------------------------------

    override suspend fun write(
        device: BleTransport.DeviceHandle,
        service: UUID,
        characteristic: UUID,
        data: ByteArray,
        withoutResponse: Boolean,
    ) {
        val handle = device as NordicDeviceHandle
        val peripheral = peripherals[handle]
            ?: error("write() for an unknown device handle ${handle.address}")
        val serviceUuid = service.toKotlinUuid()
        val charUuid = characteristic.toKotlinUuid()

        val remote = awaitDiscovered(handle, peripheral)
            .firstOrNull { it.uuid == serviceUuid }
            ?.characteristics
            ?.firstOrNull { it.uuid == charUuid }
            ?: error("Characteristic $characteristic not found in service $service")

        // A flagged write goes WITHOUT_RESPONSE: an acknowledged write the
        // scale never answers stalls every later GATT request until the link
        // drops (Skale, Decenza b0c25e3e). Otherwise keep the default write
        // type — Nordic picks it from the characteristic's declared
        // properties, matching the legacy WRITE_TYPE_DEFAULT behaviour.
        when (writeTypeFor(withoutResponse)) {
            BleWriteType.DEFAULT -> remote.write(data)
            BleWriteType.WITHOUT_RESPONSE -> remote.write(data, WriteType.WITHOUT_RESPONSE)
        }
    }

    // ---- Read -------------------------------------------------------------

    override suspend fun read(
        device: BleTransport.DeviceHandle,
        service: UUID,
        characteristic: UUID,
    ): ByteArray {
        val handle = device as NordicDeviceHandle
        val peripheral = peripherals[handle]
            ?: error("read() for an unknown device handle ${handle.address}")
        val serviceUuid = service.toKotlinUuid()
        val charUuid = characteristic.toKotlinUuid()

        val remote = awaitDiscovered(handle, peripheral)
            .firstOrNull { it.uuid == serviceUuid }
            ?.characteristics
            ?.firstOrNull { it.uuid == charUuid }
            ?: error("Characteristic $characteristic not found in service $service")

        return remote.read()
    }

    // ---- Lifecycle --------------------------------------------------------

    /**
     * Tear down the central manager and the [environment] (unregistering its
     * broadcast receiver) and cancel the transport scope. Call once, from
     * `MainViewModel.onCleared()`. Idempotent-ish: after this the transport
     * must not be reused.
     */
    fun close() {
        // Closing the radio under a background link is not its loss.
        backgroundLinks.forEach { (handle, link) -> endBackgroundLink(handle, link) }
        runCatching { centralManager.close() }
            .onFailure { Log.w(TAG, "centralManager.close() failed", it) }
        runCatching { environment.close() }
            .onFailure { Log.w(TAG, "environment.close() failed", it) }
        scope.cancel()
        // Full teardown (review #36): the state-mirror jobs must cancel and
        // EVERY per-device map must clear — serviceUuids and stateMirrorJobs
        // used to leak here.
        stateMirrorJobs.values.forEach { it.cancel() }
        stateMirrorJobs.clear()
        lossCloses.clear()
        lostLinks.clear()
        serviceUuids.clear()
        characteristicProps.clear()
        peripherals.clear()
        states.clear()
    }

    /** A test's simulated radio ([make]), and the [dispatcher] whose time it runs on. */
    @VisibleForTesting
    internal class TestRadio(val dispatcher: CoroutineDispatcher, val make: (CoroutineScope) -> CentralManager) {
        companion object {
            /** Null in the app: the phone's own Bluetooth. */
            @Volatile var current: TestRadio? = null
        }
    }

    private companion object {
        const val TAG = "NordicBleTransport"

        /** Longest service discovery may take before the connect fails. It
         *  runs alone on the radio ([LinkScheduler]); a healthy Bookoo or DE1
         *  discovers in well under a second (decaid bounds it at 10 s too). */
        const val DISCOVERY_TIMEOUT_MS = 10_000L

        /** One direct connect, all of Nordic's retries included. */
        const val CONNECT_TIMEOUT_S = 8

        /** Nordic's retries after a failed connect (GATT_ERROR 133), and the
         *  wait between them. */
        const val CONNECT_RETRIES = 2
        const val CONNECT_RETRY_DELAY_S = 1

        /** Least time between a device's release and its next connect. */
        const val RELEASE_GAP_MS = 1_000L

        /** Notification silence required before an advert from a "connected"
         *  device is treated as a dead-link signal rather than a peripheral
         *  that legitimately advertises while connected. */
        const val ADVERT_QUIET_MS = 3_000L

        /** Minimum spacing between advert-probe teardowns per device — a
         *  disconnected peripheral advertises ~1/s during a scan; one action
         *  per window is plenty (reaprime's throttle). */
        const val ADVERT_PROBE_THROTTLE_MS = 5_000L

        /** Backoff for a non-Bluetooth-off scan failure: 1 s doubling, capped at
         *  30 s (same shape as [BleReconnectSupervisor]'s device-level backoff).
         *  `attempt` counts the failures in a row from 0. */
        fun scanRetryBackoffMs(attempt: Long): Long =
            (1_000L shl attempt.coerceIn(0, 10).toInt()).coerceAtMost(30_000L)

        /** Flatten Nordic's sealed [ConnectionState] into [BleTransport.ConnState]. */
        fun ConnectionState.toConnState(): BleTransport.ConnState = when (this) {
            is ConnectionState.Connecting -> BleTransport.ConnState.CONNECTING
            is ConnectionState.Connected -> BleTransport.ConnState.CONNECTED
            is ConnectionState.Disconnecting -> BleTransport.ConnState.DISCONNECTING
            is ConnectionState.Disconnected ->
                if (reason == null || reason is ConnectionState.Disconnected.Reason.Success) {
                    BleTransport.ConnState.DISCONNECTED
                } else {
                    BleTransport.ConnState.FAILED
                }
        }
    }
}

