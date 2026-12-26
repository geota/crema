package coffee.crema.ble

import android.os.SystemClock
import android.util.Log
import coffee.crema.core.CremaBridge
import coffee.crema.core.NotificationSource
import coffee.crema.core.ThermometerUuids
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineExceptionHandler
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.catch
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.launchIn
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.Json
import java.util.UUID

/**
 * BLE manager for a milk thermometer (#853, alpha: Decent Temp and MEATER),
 * on top of [BleTransport] — the grinder manager's sibling, with the same
 * session, reconnect and flash-hold model. One thermometer at a time. The
 * protocol is the core's (`de1-thermometer`): this manager only moves bytes,
 * and never writes to the thermometer.
 *
 * One connect:
 *  1. connect and discover; the core identifies the thermometer from its
 *     services ([CremaBridge.connectThermometer]) and names its UUIDs. One
 *     without a known service is refused, as decaid's `DecentTemp.onConnect`
 *     does;
 *  2. subscribe to the temperature, awaiting the CCCD write;
 *  3. [CremaBridge.thermometerSubscribed] starts the first-reading deadline;
 *  4. the battery, when the model has one (MEATER), is read once and
 *     subscribed to: best effort, after the link is up.
 *
 * Each notification goes to the core with its arrival time; the core alone
 * decides whether a reading is fresh. Its tick runs the first-reading and
 * silence deadlines and says `ThermometerLinkDead`; the owner answers with
 * [presumeDead], and the reconnect supervisor builds a new link (the core a
 * new driver). The core hears of a dropped link at once
 * ([CremaBridge.disconnectThermometer]), not after the silence deadline, so
 * a running probe stop disarms and the steam stops on its timer.
 *
 * No status line names the device: an advertised name may hold a hardware id.
 */
class ThermometerBleManager(
    private val transport: BleTransport,
    private val bridge: CremaBridge,
    /** The session-wide BLE recorder, shared with the other managers. */
    private val recorder: BleSessionRecorder? = null,
    /** Called with each raw JSON `CoreOutput` string the core returns. */
    private val onCoreOutput: (String) -> Unit,
    /** Human-readable status transitions for the UI log. */
    private val onStatus: (String) -> Unit,
    /** Monotonic clock, the one the notifications are stamped with. */
    private val nowMs: () -> Long = SystemClock::elapsedRealtime,
    /** Where the manager's coroutines run (a test passes a test dispatcher, #709). */
    dispatcher: kotlin.coroutines.CoroutineContext = kotlinx.coroutines.Dispatchers.Default,
) {
    enum class State { IDLE, SCANNING, CONNECTING, DISCOVERING, SUBSCRIBING, READY, DISCONNECTED }

    private val _state = MutableStateFlow(State.IDLE)
    val state: StateFlow<State> = _state.asStateFlow()

    private val scope = CoroutineScope(
        SupervisorJob() + dispatcher +
            CoroutineExceptionHandler { _, e -> Log.e(TAG, "Uncaught in thermometer BLE scope", e) },
    )

    @Volatile
    private var device: BleTransport.DeviceHandle? = null

    @Volatile
    private var advertisedName: String? = null

    /** The connected thermometer's Bluetooth address, or null. */
    val connectedAddress: String? get() = device?.address

    /** The address and advertised name of the thermometer that has sent a
     *  reading on this session; null before one, and once the user drops it or
     *  another takes over. What a late event of an old one may not remember. */
    @Volatile
    var answering: Pair<String, String>? = null
        private set

    /** Orders a session's calls into the core, its [streams] and [answering]
     *  against the end of that session on another thread: none may land after it. */
    private val linkLock = Any()

    /** This link's notification streams (temperature, battery). */
    @Volatile
    private var streams: Job? = null

    /** Whether this manager holds a slot in the shared [recorder]: joined once
     *  per session, left by its teardown or [disconnect]. */
    @Volatile
    private var recording = false

    private val json = Json { ignoreUnknownKeys = true }

    /** Reconnect after an unexpected drop. */
    @Volatile
    var autoReconnectEnabled: Boolean = true

    /** A DE1 firmware flash runs: connects are refused (see [coffee.crema.ui.ScaleFlashPause]). */
    @Volatile
    var heldForFirmwareFlash: Boolean = false

    @Volatile
    private var userInitiated = false

    private var sessionJob: Job? = null

    @Volatile
    private var sessionGen = 0

    private val kicker = ReconnectKicker(nowMs = SystemClock::elapsedRealtime)

    /** Where the reconnect supervisor is (IDLE = no session). */
    val reconnectPhase: ReconnectKicker.Phase get() = kicker.phase

    /** True after a user [disconnect] (or [giveUp]) until the next [connect]. */
    val isUserDisconnected: Boolean get() = userInitiated

    /** Why [giveUp] ended the last session; null once another starts or the user disconnects. */
    @Volatile
    var gaveUp: String? = null
        private set

    /** The owner handed the hunt to the shared scanner. */
    fun markScanning() {
        _state.value = State.SCANNING
    }

    /** The scan gave up: back to idle without a link. */
    fun markNotFound() {
        if (_state.value == State.SCANNING) _state.value = State.DISCONNECTED
    }

    /** Connect to a thermometer the shared [BleScanner] matched (or the
     *  remembered one). It replaces the one connected before. */
    fun connect(device: BleTransport.DeviceHandle, advertisedName: String) {
        if (heldForFirmwareFlash) {
            onStatus("Thermometer waits for the firmware update")
            return
        }
        val replaced = this.device?.takeIf { !it.address.equals(device.address, ignoreCase = true) }
        val gen = synchronized(linkLock) {
            sessionJob?.cancel()
            streams?.cancel()
            if (replaced != null) dropCoreThermometer()
            ++sessionGen
        }
        if (replaced != null) {
            scope.launch { runCatching { transport.disconnect(replaced) } }
        }
        answering = null
        this.device = device
        this.advertisedName = advertisedName
        userInitiated = false
        gaveUp = null
        _state.value = State.CONNECTING
        sessionJob = scope.launch { session(device, gen) }
    }

    /** Attempt a reconnect now (foreground, Bluetooth back on, "Retry now"). */
    fun kickReconnect(trigger: ReconnectTrigger): ReconnectKicker.Result {
        if (userInitiated || !autoReconnectEnabled || heldForFirmwareFlash) return ReconnectKicker.Result.IGNORED_IDLE
        val r = kicker.kick(trigger)
        // The attempt a kick asks for goes first in the radio's queue.
        if (r == ReconnectKicker.Result.KICKED || r == ReconnectKicker.Result.RESET_PENDING) urgentNext = true
        return r
    }

    /** The next attempt was asked for (a kick): first in the radio's queue. */
    @Volatile
    private var urgentNext = false

    private suspend fun session(device: BleTransport.DeviceHandle, gen: Int) {
        reconnectingSession(
            label = "Thermometer",
            logTag = TAG,
            status = onStatus,
            isUserInitiated = { userInitiated },
            isAutoReconnectEnabled = { autoReconnectEnabled },
            kicker = kicker,
            lurkPolicy = { if (transport.supportsPendingConnect) LurkPolicy.PENDING_CONNECT else LurkPolicy.SCAN_INTERVAL },
            establishPending = if (transport.supportsPendingConnect) {
                { establish(device, gen, firstConnect = false, pending = true) }
            } else {
                null
            },
            establish = { firstConnect -> establish(device, gen, firstConnect) },
            awaitDrop = {
                transport.connectionState(device).first {
                    it == BleTransport.ConnState.FAILED || it == BleTransport.ConnState.DISCONNECTED
                }
                if (gen == sessionGen) {
                    streams?.cancel()
                    dropCoreThermometer()
                }
            },
            onConnected = {
                _state.value = State.READY
                onStatus("Thermometer connected — waiting for its first reading")
            },
            onConnecting = { _state.value = State.CONNECTING },
            teardown = {
                if (gen != sessionGen) return@reconnectingSession
                leaveRecording()
                streams?.cancel()
                this@ThermometerBleManager.device = null
                dropCoreThermometer()
                _state.value = State.DISCONNECTED
            },
        )
    }

    /** One connect attempt; throws so the supervisor backs off and retries. */
    private suspend fun establish(
        device: BleTransport.DeviceHandle,
        gen: Int,
        firstConnect: Boolean,
        pending: Boolean = false,
    ) {
        _state.value = State.CONNECTING
        onStatus(if (firstConnect) "Connecting to thermometer…" else "Reconnecting to thermometer…")
        val urgent = urgentNext.also { urgentNext = false }
        val admission = when {
            pending -> Admission.Pending
            transport.isLinkHeldByStack(device) -> Admission.Direct(LinkScheduler.ATTEMPT_MS)
            // Only once it advertises: a connect to an absent thermometer
            // holds the radio the DE1 and the scales need.
            else -> Admission.Sighted(LinkScheduler.SIGHTING_WAIT_MS)
        }
        // Last in line for the radio ([BleTransport.admit]). A failed or
        // withdrawn attempt (a shot started) closes its link before the radio
        // is handed on; a newer session's is left alone.
        val release: suspend () -> Unit = {
            if (gen == sessionGen) runCatching { transport.disconnect(device) }
        }
        transport.admit(LinkRequest(LinkRole.THERMOMETER, device, admission, urgent), release) {
            linkAndSubscribe(device, pending)
        }
    }

    private suspend fun linkAndSubscribe(device: BleTransport.DeviceHandle, pending: Boolean) {
        val onLinkUp: () -> Unit = { _state.value = State.DISCOVERING }
        if (pending) transport.connectWhenAvailable(device, onLinkUp) else transport.connect(device, onLinkUp)
        transport.currentLink(device).carry { subscribe(device) }
    }

    /** Linked and discovered: identify the thermometer with the core and subscribe. */
    private suspend fun subscribe(device: BleTransport.DeviceHandle) {
        _state.value = State.DISCOVERING

        // The old link's streams end before the core gets a new driver, so a
        // late reading never reaches it.
        streams?.cancelAndJoin()
        val services = runCatching { transport.discoveredServices(device) }.getOrDefault(emptyList())
        val session = currentCoroutineContext()
        val model = synchronized(linkLock) {
            session.ensureActive()
            bridge.connectThermometer(device.address, services)
        }
        if (model == null) {
            check(services.isNotEmpty()) { "no services discovered" }
            // Retrying can't help: stop the session (off this coroutine, which
            // the stop cancels).
            scope.launch { giveUp(MISMATCH_MESSAGE) }
            error(MISMATCH_MESSAGE)
        }
        val u = json.decodeFromString(
            ThermometerUuids.serializer(),
            bridge.thermometerUuids() ?: error("Core reported no thermometer UUIDs"),
        )
        // Join the shared session recording once per session (not per reconnect).
        if (!recording && recorder != null) {
            recording = true
            recorder.open()?.let { onStatus("Recording session to $it") }
        }

        _state.value = State.SUBSCRIBING
        val service = UUID.fromString(u.service)
        val notify = UUID.fromString(u.notify)
        val link = Job(scope.coroutineContext[Job])
        synchronized(linkLock) {
            session.ensureActive()
            streams = link
        }
        val linkScope = CoroutineScope(scope.coroutineContext + link)
        stream(linkScope, device, service, notify, NotificationSource.THERMOMETER_NOTIFY)
        transport.enableNotifications(device, service, notify)
        bridge.thermometerSubscribed(nowMs().toULong())
        u.battery?.let { char ->
            linkScope.launch(transport.currentLink(device)) { followBattery(linkScope, device, service, UUID.fromString(char)) }
        }
    }

    /** Feed one characteristic's notifications to the core while the link lasts. */
    private fun stream(link: CoroutineScope, device: BleTransport.DeviceHandle, service: UUID, char: UUID, source: NotificationSource) {
        transport.observe(device, service, char)
            .onEach {
                if (it.link.ended) return@onEach // it waited here while its link went
                if (source == NotificationSource.THERMOMETER_NOTIFY) {
                    val answer = advertisedName?.let { name -> device.address to name }
                    // With the end of the session under one lock: a reading
                    // already here when the user forgets it sets nothing.
                    synchronized(linkLock) {
                        if (link.isActive && this.device === device) answering = answer
                    }
                }
                feedCore(source, it.data, it.atMs)
            }
            .catch { Log.w(TAG, "Thermometer ${source.name} stream ended", it) }
            .launchIn(link)
    }

    /** Read the battery once, then follow it. A failure costs the battery
     *  reading only. */
    private suspend fun followBattery(link: CoroutineScope, device: BleTransport.DeviceHandle, service: UUID, char: UUID) {
        try {
            withTimeoutOrNull(BATTERY_READ_TIMEOUT_MS) { transport.read(device, service, char) }
                ?.let { feedCore(NotificationSource.THERMOMETER_BATTERY, it, nowMs()) }
            stream(link, device, service, char, NotificationSource.THERMOMETER_BATTERY)
            transport.enableNotifications(device, service, char)
        } catch (c: CancellationException) {
            throw c
        } catch (e: Exception) {
            Log.w(TAG, "Thermometer battery unavailable", e)
        }
    }

    /** Leave the shared recording: its file closes once the last device has gone. */
    private fun leaveRecording() {
        if (!recording) return
        recording = false
        recorder?.close()
    }

    private fun dropCoreThermometer() {
        runCatching { onCoreOutput(bridge.disconnectThermometer()) }
            .onFailure { Log.w(TAG, "disconnectThermometer failed", it) }
    }

    /** The user disconnected: no reconnect. */
    fun disconnect() = end(null)

    private fun end(reason: String?) {
        userInitiated = true
        gaveUp = reason
        val d = device
        synchronized(linkLock) {
            sessionJob?.cancel()
            sessionJob = null
            streams?.cancel()
            device = null
            answering = null
            dropCoreThermometer()
        }
        leaveRecording()
        // Told even when [close] ends the scope right after.
        if (d != null) {
            scope.launch(transport.currentLink(d), CoroutineStart.ATOMIC) {
                withContext(NonCancellable) { withTimeoutOrNull(DISCONNECT_TIMEOUT_MS) { transport.disconnect(d) } }
            }
        }
        _state.value = State.DISCONNECTED
    }

    /** The thermometer can't be used: drop it and don't retry. */
    fun giveUp(reason: String) {
        onStatus("Thermometer disconnected: $reason")
        end(reason)
    }

    /** End this manager for good (VM teardown, after [disconnect]). */
    fun close() {
        scope.cancel()
    }

    /** The core's `ThermometerLinkDead`: drop the link at the transport so the
     *  supervisor reconnects. No-op when not connected. */
    suspend fun presumeDead(reason: String) {
        val d = device ?: return
        val link = transport.linkFor(d)
        Log.w(TAG, "Thermometer link presumed dead ($reason) — forcing teardown")
        onStatus("Thermometer stopped answering — reconnecting…")
        runCatching { withContext(link) { transport.disconnect(d) } }
    }

    private fun feedCore(source: NotificationSource, data: ByteArray, atMs: Long) {
        runCatching {
            recorder?.recordInbound(captureSrc(source), data, atMs)
            onCoreOutput(bridge.onNotification(source, data, atMs.toULong()))
        }.onFailure {
            Log.e(TAG, "Thermometer ${source.name} failed — skipped (${data.size} bytes)", it)
        }
    }

    companion object {
        private const val TAG = "ThermometerBleManager"

        /** A device with a thermometer's name but none of its services. */
        const val MISMATCH_MESSAGE = "This doesn't look like a milk thermometer"

        private const val BATTERY_READ_TIMEOUT_MS = 3_000L

        /** A transport closed meanwhile may never answer the disconnect. */
        private const val DISCONNECT_TIMEOUT_MS = 10_000L

        /** The capture `src` labels, as the core's own capture names them. */
        private fun captureSrc(source: NotificationSource): String =
            if (source == NotificationSource.THERMOMETER_NOTIFY) "THERMOMETER" else source.name
    }
}
