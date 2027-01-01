package coffee.crema.ble

import android.os.SystemClock
import android.util.Log
import coffee.crema.ble.proxy.Hex
import coffee.crema.core.CremaBridge
import coffee.crema.core.NotificationSource
import coffee.crema.core.ScaleUuids as CoreScaleUuids
import coffee.crema.core.scaleScanUuids
import kotlin.coroutines.coroutineContext
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.CoroutineExceptionHandler
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.TimeoutCancellationException
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.catch
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.launchIn
import kotlinx.coroutines.flow.merge
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.launch
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import java.util.UUID

/**
 * BLE manager for a coffee scale, on top of [BleTransport].
 *
 * A close sibling of [De1BleManager] — same scope/observation model.
 * Responsibilities:
 *  1. Connect to a Bookoo scale via [BleTransport], which discovers services,
 *     and tell the core which scale it is via [CremaBridge.connectScale] so the
 *     core selects the right codec.
 *  2. Observe the weight-notify characteristic (the weight-notify characteristic).
 *  3. On every weight notification, hand the raw bytes to
 *     [CremaBridge.onNotification] and forward the returned JSON `CoreOutput`
 *     string to [onCoreOutput].
 *  4. Write tare / timer commands to the command characteristic via [writeCommand].
 *  5. Also observe the command characteristic (the command characteristic, `ff12`),
 *     which the GATT dump shows has the NOTIFY property: the scale pushes its
 *     serial / settings responses back on it. Each such notification is
 *     recorded as a `SCALE_FF12` `dir:"in"` line AND fed to the core under the
 *     [NotificationSource.SCALE_COMMAND] source, so the core decodes it into an
 *     `Event.ScaleConfig`.
 *
 * Device discovery is not this manager's job: the shared [BleScanner] runs the
 * one app-wide scan and hands a matched scale to [connect]. Which advertised
 * names count as a scale is the core's call — every supported model's prefix,
 * see [supportedScaleNamePrefixes] (AND6) — not a hardcoded single-scale rule.
 *
 * The hand-rolled `BluetoothGatt` callback ladder and subscribe queue are gone:
 * [BleTransport] (Nordic-backed) serialises GATT operations itself.
 *
 * Like [De1BleManager], this manager records its BLE traffic into the shared
 * session [BleSessionRecorder]: each weight notification becomes a `dir:"in"`
 * `SCALE_WEIGHT` line, each `ff12` command-characteristic notification a
 * `dir:"in"` `SCALE_FF12` line, and each tare/timer write a `dir:"out"`
 * `SCALE_COMMAND` line. The recorder is owned by [coffee.crema.ui.MainViewModel] and shared
 * with the DE1 manager, so a DE1-and-scale session lands in ONE interleaved
 * capture file that replays through a single `CremaCore`.
 *
 * The scale connection is independent of the DE1: a user can connect a scale
 * with or without a DE1. Two simultaneous connections are fine, and
 * [CremaBridge] is internally `Mutex`-guarded, so both managers feeding it
 * concurrently is safe.
 *
 * Threading: weight notifications are collected on [scope] (a background
 * dispatcher); the bridge call and [onCoreOutput] dispatch happen there. UI
 * consumers must hop to the main thread themselves.
 */
class ScaleBleManager(
    private val transport: BleTransport,
    private val bridge: CremaBridge,
    /**
     * The session-wide BLE recorder, shared with [De1BleManager] and owned by
     * [coffee.crema.ui.MainViewModel]. A connection counter inside it opens one
     * capture file when the first device connects and closes it when the last
     * disconnects, so a DE1-and-scale session lands in ONE interleaved file.
     */
    private val recorder: BleSessionRecorder,
    /** Called with each raw JSON `CoreOutput` string the core returns. */
    private val onCoreOutput: (String) -> Unit,
    /** Called with human-readable status transitions for the UI log. */
    private val onStatus: (String) -> Unit,
    /**
     * Called once the core has identified the connected scale, so the owner
     * can read the scale's [CremaBridge.scaleCapabilities] and drive
     * capability-gated UI. Not called when the core did not recognise the
     * scale. Runs on [scope] (a background dispatcher).
     *
     * The argument is the scale's BLE advertised name (e.g.
     * `"BOOKOO_SC 502158"`) — the one the shared [BleScanner] resolved and
     * this manager passed to [CremaBridge.connectScale]. The owner surfaces it
     * in the scale card; it is the device's identity before the core's `0x0a`
     * connect query returns the firmware / serial.
     */
    private val onScaleIdentified: (advertisedName: String, label: String) -> Unit = { _, _ -> },
    /** Per-episode reconnect timelines (Settings → Advanced, diagnostics). */
    private val timeline: ReconnectTimelineRecorder? = null,
    /** Debug-build fault injection (DESIGN.md §7): whether to drop a weight
     *  frame. [coffee.crema.faults.NoFaults] in a shipped build. */
    private val faults: coffee.crema.faults.FaultInjector = coffee.crema.faults.NoFaults,
    /** The core slot this scale feeds: the cup scale, or the dose scale (#665). */
    val slot: ScaleSlot = ScaleSlot.CUP,
    /** One direct connect + discovery, at most (tests shorten it). */
    private val connectAttemptTimeoutMs: Long = CONNECT_ATTEMPT_TIMEOUT_MS,
    /** Releases per address, shared with the other scale role's manager. */
    private val releases: AddressReleases = AddressReleases.Shared,
) {
    enum class State { IDLE, SCANNING, CONNECTING, DISCOVERING, SUBSCRIBING, READY, DISCONNECTED }

    private val _state = MutableStateFlow(State.IDLE)
    val state: StateFlow<State> = _state.asStateFlow()

    /** The manager's coroutine scope; connection + observation jobs run here. The
     *  CoroutineExceptionHandler is a last-resort backstop: an uncaught exception
     *  in any connect/observe job — e.g. a UniFFI-rethrown Rust panic that slips
     *  past the per-notification guards — is logged, never allowed to crash the
     *  process. (The weight/command handlers below catch their own FFI calls so
     *  the stream survives; this only catches what they don't.) */
    private val scope = CoroutineScope(
        SupervisorJob() +
            CoroutineExceptionHandler { _, e -> Log.e(TAG, "Uncaught in scale BLE scope", e) },
    )

    /** The connected scale, or null when not connected. */
    // Written by connect/disconnect on Main and by the session on the
    // manager scope; read from both.
    @Volatile
    private var device: BleTransport.DeviceHandle? = null

    /** The connected scale's Bluetooth address (for remembering it), or null. */
    val connectedAddress: String? get() = device?.address

    /** The connected scale's advertised name, or null — what a mirror's roster
     *  advertises so a secondary's scale manager scan-matches it (issue 04). */
    val connectedName: String? get() = device?.let { advertisedName }

    /** The connected scale's weight-notify characteristic, or null until resolved —
     *  a **counted stream** the relay must NOT snapshot (it'd double-count in the
     *  mirror's core, same hazard as the DE1 ShotSample); issue 04. */
    val weightNotifyChar: UUID? get() = weightNotifyUuid

    /** The job collecting the weight-notify stream. */
    private var observeJob: Job? = null

    /** What one subscription's [streams] delivered and the core has handled. */
    private inner class Heard(private val device: BleTransport.DeviceHandle, private val streams: Set<UUID>) {
        val link = transport.currentLink(device)
        val handled = java.util.concurrent.atomic.AtomicLong(delivered())
        fun delivered(): Long = streams.sumOf { transport.delivered(device, it) }
    }

    @Volatile
    private var heard: Heard? = null

    /**
     * A reading or a button press has arrived and the core hasn't handled it
     * yet: it may be the cup coming off. Or the scale's link is gone, which
     * the core may not know yet. The water after a shot asks as its write
     * leaves the queue (#864).
     */
    val inputBehind: Boolean get() = heard?.let { it.link.ended || it.delivered() != it.handled.get() } ?: false

    /**
     * Whether this manager currently holds a slot in the shared [recorder]'s
     * connection counter. Set when [recorder.open] is called and cleared by the
     * matching [recorder.close], so the two stay exactly balanced no matter
     * which path — success, connect failure, or [disconnect] — releases it.
     */
    private var recording = false

    /** Guards the [recording] ref-count across the session/caller threads. */
    private val recordingLock = Any()

    /** Parses the core's `scaleUuids()` JSON into [CoreScaleUuids]. */
    private val json = Json { ignoreUnknownKeys = true }

    /** JSON shape of the core's `scaleScanUuids()` (AND6) — the generic
     *  pre-connect scan filter. `service_uuids` is for Web Bluetooth's
     *  `optionalServices`; Android's name-scan uses only `name_prefixes`. */
    @Serializable
    private data class ScaleScanFilter(
        val service_uuids: List<String> = emptyList(),
        val name_prefixes: List<String> = emptyList(),
    )

    /**
     * Every supported scale's advertised-name prefix, from the core's generic
     * scan registry (`scaleScanUuids()`) — so discovery scans for ALL supported
     * models instead of a hardcoded Bookoo rule (AND6). The connected model's
     * codec + UUIDs are then resolved from the core in [establish]. Empty if the
     * core call fails (fail-safe: match nothing rather than guess a scale).
     */
    fun supportedScaleNamePrefixes(): List<String> =
        runCatching {
            json.decodeFromString(ScaleScanFilter.serializer(), scaleScanUuids())
                .name_prefixes
        }.getOrElse {
            Log.w(TAG, "scaleScanUuids() failed; no scales will be discovered", it)
            emptyList()
        }

    /**
     * The connected scale's GATT characteristics, sourced from the core
     * (`bridge.scaleUuids()`) once it identifies the scale — NOT hardcoded, so
     * the manager subscribes / writes to whatever scale the core recognised
     * (the web shell does the same). `null` until a scale is connected.
     */
    private var serviceUuid: UUID? = null
    private var weightNotifyUuid: UUID? = null
    private var commandUuid: UUID? = null

    /** The scale's on-scale button characteristic (Skale II `EF82`), or null
     *  for scales without one — subscribed when the core reports it and
     *  forwarded as [NotificationSource.SCALE_BUTTON]. */
    private var buttonNotifyUuid: UUID? = null

    /** The core's `command_write_no_response` for the connected scale: write
     *  commands unacknowledged (Skale, gen-1 Acaia, Timemore). An
     *  acknowledged write such a scale never answers stalls the GATT queue
     *  until the link drops (Decenza b0c25e3e). */
    @Volatile
    private var commandWriteNoResponse: Boolean = false

    /** This link's battery read ([CoreScaleUuids.battery_read]), until the
     *  first weight starts it. */
    @Volatile
    private var batteryDue: BatteryRead? = null
    @Volatile
    private var batteryJob: Job? = null

    /** Scales (addresses) whose link ended on a battery read: not asked again
     *  while the app runs, so the read can't be what keeps dropping them. */
    private val batterySilent = java.util.concurrent.ConcurrentHashMap.newKeySet<String>()

    private class BatteryRead(val device: BleTransport.DeviceHandle, val service: UUID, val level: UUID, val refreshMs: Long?)

    /** The advertised name of the connected scale, kept so a reconnect can
     *  re-identify the codec via [CremaBridge.connectScale]. */
    private var advertisedName: String? = null

    /**
     * Whether to auto-reconnect after an *unexpected* link drop (M0). Kept in
     * sync with the user's "Auto-reconnect" setting by
     * [coffee.crema.ui.MainViewModel].
     */
    @Volatile
    var autoReconnectEnabled: Boolean = true

    /**
     * A DE1 firmware flash runs: [connect] refuses and [kickReconnect] is
     * ignored, so no scale link competes with the flash for the radio
     * (Decenza 270b89df). Set and cleared by
     * [coffee.crema.ui.ConnectionController.setFirmwareFlashActive], which
     * drops the link first and reconnects after.
     */
    @Volatile
    var heldForFirmwareFlash: Boolean = false

    /** Set when a user-initiated [disconnect] begins, so the reconnect [session]
     *  loop knows a drop was intentional (don't reconnect). */
    @Volatile
    private var userInitiated = false

    /** The connect-and-reconnect supervisor loop; cancelled on [disconnect]. */
    private var sessionJob: Job? = null

    /** Bumped by every [connect] and [disconnect]: the ownership token of
     *  the session that may change this manager's link state. A replaced or
     *  cancelled session's attempt can't publish a state, start a
     *  subscription or tear down its successor (see [publish]). */
    @Volatile
    private var sessionGen = 0

    /** Orders an attempt's state commits against [connect] / [disconnect]. */
    private val ownerLock = Any()

    /** The current session's claim on its address ([AddressReleases.claim]). */
    @Volatile
    private var linkClaim = 0L

    /** The transport the current session's link runs on, for its cleanup. */
    @Volatile
    private var linkTransport: BleTransport = transport

    /** Whether session [gen] still owns the link. */
    private fun owns(gen: Int): Boolean = gen == sessionGen && !userInitiated

    /** Publish [state] for session [gen] only while it owns the link. */
    private fun publish(gen: Int, state: State): Boolean = synchronized(ownerLock) {
        if (owns(gen)) _state.value = state
        owns(gen)
    }

    /** End session [gen]'s attempt if it no longer owns the link: Cancel,
     *  Forget or a newer connect took over while it ran. */
    private fun requireOwner(gen: Int) {
        if (!owns(gen)) throw CancellationException("Scale session $gen was replaced")
    }

    /** Interrupts the session's backoff / lurk wait — see [kickReconnect]. */
    private val kicker = ReconnectKicker(nowMs = SystemClock::elapsedRealtime)

    /** Where the reconnect supervisor is (IDLE = no session). */
    val reconnectPhase: ReconnectKicker.Phase get() = kicker.phase

    /** [reconnectPhase], observable. */
    val reconnectPhaseFlow: StateFlow<ReconnectKicker.Phase> get() = kicker.phaseFlow

    /** True after a user [disconnect] until the next [connect]. */
    val isUserDisconnected: Boolean get() = userInitiated

    /** The lurk tier's policy — see [De1BleManager.lurkPolicy]. */
    @Volatile
    var lurkPolicy: () -> LurkPolicy = {
        if (transport.supportsPendingConnect) LurkPolicy.PENDING_CONNECT else LurkPolicy.SCAN_INTERVAL
    }

    // ---- Connect ----------------------------------------------------------

    /**
     * Move the manager into [State.SCANNING]. Called by the owner when it hands
     * the discovery request to the shared [BleScanner], so the connection-status
     * UI shows "scanning" while the scanner hunts.
     */
    fun markScanning() {
        _state.value = State.SCANNING
        onStatus("Scanning for a scale…")
    }

    /**
     * Connect to a Bookoo scale the shared [BleScanner] has matched. This is the
     * scanner's `onFound` entry point — discovery happens upstream; this
     * manager owns the connection from here. [advertisedName] is the name the
     * scanner resolved from the advertisement; it is passed to
     * [CremaBridge.connectScale] to pick the codec.
     */
    fun connect(
        device: BleTransport.DeviceHandle,
        advertisedName: String,
        /** The user's Retry: the first attempt is one short direct connect. */
        userRetry: Boolean = false,
    ) {
        if (heldForFirmwareFlash) {
            onStatus("Scale waits for the firmware update")
            return
        }
        // A replaced session's cancelled attempt closes its GATT by address:
        // the new one waits for that, and for any Disconnect's release.
        val previous = sessionJob
        val previousAddress = this.device?.address
        previous?.cancel()
        if (previous != null && previousAddress != null) releases.track(previousAddress, previous)
        val bound = transport.boundTransport()
        val gen = synchronized(ownerLock) {
            this.device = device
            this.advertisedName = advertisedName
            linkTransport = bound
            userInitiated = false
            _state.value = State.CONNECTING
            ++sessionGen
        }
        onStatus("Connecting to scale…")
        // One supervisor coroutine owns connect → (drop → reconnect)*; a
        // user-initiated disconnect() cancels it.
        directNext = userRetry
        urgentNext = userRetry
        quickNext = true
        advertMisses = 0
        sessionJob = scope.launch {
            releases.awaitReleased(device.address)
            val claim = synchronized(ownerLock) {
                requireOwner(gen)
                releases.claim(device.address).also { linkClaim = it }
            }
            session(device, advertisedName, gen, Cleanup(claim, bound))
        }
    }

    /** Attempt a reconnect NOW — the scale twin of [De1BleManager.kickReconnect].
     *  A user's "Retry now" also abandons an attempt in flight for a fresh one
     *  ([ReconnectKicker.retryNow]), and that attempt makes one short direct
     *  connect ([LinkScheduler.USER_RETRY_MS]) without waiting for the scale
     *  to advertise. Any other kick (the app came back, Bluetooth on, the
     *  scale nearby) still waits for a sighting, but first in the radio's
     *  queue and with the scan running fast. */
    fun kickReconnect(trigger: ReconnectTrigger): ReconnectKicker.Result {
        if (userInitiated || heldForFirmwareFlash) return ReconnectKicker.Result.IGNORED_IDLE
        val userRetry = trigger == ReconnectTrigger.USER_RETRY
        if (!autoReconnectEnabled && !userRetry) return ReconnectKicker.Result.IGNORED_IDLE
        // Armed before the kick wakes the session, so the attempt it starts
        // sees them; taken back if the kick did nothing.
        // A kick also looks only briefly before trying the address, from a
        // fresh miss count.
        val was = Triple(directNext, urgentNext, quickNext)
        val wasMisses = advertMisses
        if (userRetry) directNext = true
        urgentNext = true
        quickNext = true
        advertMisses = 0
        val r = if (userRetry) kicker.retryNow(trigger) else kicker.kick(trigger)
        if (r != ReconnectKicker.Result.KICKED && r != ReconnectKicker.Result.RESET_PENDING) {
            directNext = was.first
            urgentNext = was.second
            quickNext = was.third
            advertMisses = wasMisses
        }
        return r
    }

    /** The user's Retry is pending: the next attempt that gets the radio is
     *  one short direct connect. Cleared only once that attempt starts, so
     *  an attempt cancelled while it waited (Retry abandons it) leaves it
     *  for the one that replaces it. */
    @Volatile
    private var directNext = false

    /** The next sighted attempt is a launch's or a kick's: it looks for
     *  [QUICK_SIGHTING_WAIT_MS] only, then tries the address directly. */
    @Volatile
    private var quickNext = false

    /** Sighted attempts in a row whose scale was never heard. */
    @Volatile
    private var advertMisses = 0

    /** The next attempt was asked for (a kick): first in the radio's queue. */
    @Volatile
    private var urgentNext = false

    /**
     * Establish the scale link, then watch for drops and auto-reconnect (M0) —
     * the scale-side twin of [De1BleManager.session]. A clean teardown ends the
     * session; an unexpected `FAILED` triggers a backoff reconnect on the same
     * handle (re-identifying the codec each time), up to the shared
     * [reconnectingSession] cap.
     */
    /** Where a session's late cleanup may act: its claim on the address and
     *  the transport its link was started on. */
    private class Cleanup(val claim: Long, val transport: BleTransport)

    /** Close [device]'s link for [cleanup]'s session, unless a newer session
     *  has claimed the address since. Never throws. */
    private suspend fun releaseLink(device: BleTransport.DeviceHandle, cleanup: Cleanup) {
        if (!releases.owns(device.address, cleanup.claim)) {
            Log.i(TAG, "${device.address} is owned by a newer session; leaving its link alone")
            return
        }
        runCatching { cleanup.transport.disconnect(device) }
            .onFailure { Log.w(TAG, "Scale release failed", it) }
    }

    private suspend fun session(device: BleTransport.DeviceHandle, advertisedName: String, gen: Int, cleanup: Cleanup) {
        reconnectingSession(
            // The slot's key, so the dose scale's episodes don't land in the
            // cup scale's timeline.
            label = slot.timelineDevice,
            logTag = TAG,
            status = onStatus,
            isUserInitiated = { userInitiated },
            isAutoReconnectEnabled = { autoReconnectEnabled },
            kicker = kicker,
            timeline = timeline,
            lurkPolicy = { lurkPolicy() },
            establishPending = if (transport.supportsPendingConnect) {
                { establish(device, advertisedName, gen, cleanup, firstConnect = false, pending = true) }
            } else {
                null
            },
            establish = { firstConnect ->
                establish(device, advertisedName, gen, cleanup, firstConnect = firstConnect)
            },
            awaitDrop = {
                transport.connectionState(device).first {
                    it == BleTransport.ConnState.FAILED || it == BleTransport.ConnState.DISCONNECTED
                }
                if (gen == sessionGen) {
                    runCatching { slot.linkLost(bridge)?.let(onCoreOutput) }
                        .onFailure { Log.e(TAG, "core scale link-lost failed", it) }
                }
            },
            onConnected = {
                // Cancel or Forget may have landed as the attempt returned.
                if (!publish(gen, State.READY)) throw CancellationException("Scale session $gen was replaced")
                onStatus("Ready — receiving scale weight")
            },
            onConnecting = { publish(gen, State.CONNECTING) },
            teardown = {
                // A replaced session must not tear down its successor's state.
                if (gen != sessionGen) return@reconnectingSession
                // Clear the scale slice so a vanished scale leaves no stale weight
                // (the DE1 manager resets the whole core on its own teardown).
                if (recording) {
                    recording = false
                    recorder.close()
                }
                this@ScaleBleManager.device = null
                serviceUuid = null
                weightNotifyUuid = null
                commandUuid = null
                commandWriteNoResponse = false
                buttonNotifyUuid = null
                slot.disconnect(bridge)?.let(onCoreOutput)
                _state.value = State.DISCONNECTED
            },
        )
    }

    /** One connect attempt: connect + discover + identify codec + (re)subscribe.
     *  Throws on failure so [session] can back off and retry. */
    private suspend fun establish(
        device: BleTransport.DeviceHandle,
        advertisedName: String,
        gen: Int,
        cleanup: Cleanup,
        firstConnect: Boolean,
        pending: Boolean = false,
    ) {
        val uuids = connectAndIdentify(device, advertisedName, gen, cleanup, firstConnect, pending)
        // An Acaia can stay silent until the MTU has been exchanged, and that
        // must come before the subscription (Acaia protocol §2.3). After the
        // attempt, so an answer that never comes can't use up its time cap.
        try {
            if (uuids.mtu_request) {
                val mtu = transport.requestLargeMtu(device)
                // It may have taken seconds, and it swallows a cancel (Retry).
                currentCoroutineContext().ensureActive()
                requireOwner(gen)
                onStatus(if (mtu != null) "Scale MTU $mtu" else "Scale MTU unchanged")
            }
            subscribe(device, uuids, gen)
        } catch (t: Throwable) {
            // As [BleTransport.admit] does: the next attempt starts on a new link.
            withContext(NonCancellable) {
                withTimeoutOrNull(LinkScheduler.RELEASE_CAP_MS) { releaseLink(device, cleanup) }
                    ?: Log.w(TAG, "Closing the scale's link took too long")
            }
            throw t
        }
    }

    /** The part of [establish] that holds the radio alone. */
    private suspend fun connectAndIdentify(
        device: BleTransport.DeviceHandle,
        advertisedName: String,
        /** The session's ownership token (see [publish]). */
        gen: Int,
        cleanup: Cleanup,
        firstConnect: Boolean,
        /** A long-lived pending (autoConnect) connect instead of a direct one. */
        pending: Boolean,
    ): CoreScaleUuids {
        if (!publish(gen, State.CONNECTING)) requireOwner(gen)
        onStatus(if (firstConnect) "Connecting to scale…" else "Reconnecting to scale…")
        val userRetry = directNext
        val request = linkRequest(device, pending, userRetry)
        // Connect and discovery hold the radio alone ([BleTransport.admit]),
        // after the scale was seen. An attempt that fails or is cut off after
        // it started closes what it left half-open before the radio is
        // handed on (so the next one starts from a clean GATT); one that only
        // waited leaves the link alone.
        val release: suspend () -> Unit = { releaseLink(device, cleanup) }
        val attempt: suspend () -> CoreScaleUuids = {
            // The Retry's direct connect has started: done with it.
            if (userRetry && !pending) directNext = false
            link(device, pending, gen)
            if (!publish(gen, State.DISCOVERING)) requireOwner(gen)
            identify(device, advertisedName, gen).also { advertMisses = 0 }
        }
        if (request.admission !is Admission.Sighted) {
            return transport.admit(request, release, attempt)
        }
        timeline?.mark(slot.timelineDevice, ReconnectPhase.SCAN)
        onStatus("Looking for the scale…")
        return try {
            transport.admit(request, release) {
                advertMisses = 0
                attempt()
            }
        } catch (e: DeviceNotSeenException) {
            // A Bookoo can advertise rarely, and with the screen off Android
            // may stop the unfiltered scan altogether: on the first miss and
            // every third after, try the remembered address directly, once
            // and short, through the slot (the DE1's every-Nth-miss), rather
            // than leave it to the autoConnect tier minutes later.
            val misses = ++advertMisses
            if (misses % DIRECT_FALLBACK_EVERY_N_MISSES != 1) throw e
            onStatus("Scale not seen advertising — trying a direct connect")
            timeline?.mark(slot.timelineDevice, ReconnectPhase.GATT_CONNECT)
            transport.admit(
                request.copy(admission = Admission.Direct(LinkScheduler.USER_RETRY_MS)),
                release,
                attempt,
            )
        }
    }

    /** How this attempt may have the radio ([LinkScheduler]). */
    private fun linkRequest(device: BleTransport.DeviceHandle, pending: Boolean, userRetry: Boolean): LinkRequest {
        val urgent = urgentNext.also { urgentNext = false }
        val quick = !pending && quickNext.also { quickNext = false }
        val admission = when {
            pending -> Admission.Pending
            // The user asked: one short connect, seen or not (Decenza's 4 s).
            userRetry -> Admission.Direct(LinkScheduler.USER_RETRY_MS)
            // A link the stack still holds isn't advertised: join it directly.
            transport.isLinkHeldByStack(device) -> Admission.Direct(connectAttemptTimeoutMs)
            // Otherwise only once the scale advertises: a connect to an absent
            // or sleeping scale holds the radio for nothing.
            // A launch or a kick looks only briefly: a present scale whose
            // advert was missed is then tried by address at once.
            quick -> Admission.Sighted(QUICK_SIGHTING_WAIT_MS)
            else -> Admission.Sighted(LinkScheduler.SIGHTING_WAIT_MS)
        }
        return LinkRequest(slot.linkRole, device, admission, urgent = urgent || userRetry)
    }

    /** Linked and discovered: identify the scale with the core, which knows
     *  its characteristics. */
    private fun identify(device: BleTransport.DeviceHandle, advertisedName: String, gen: Int): CoreScaleUuids {
        onStatus("Scale connected — discovering services…")

        // Join the shared session recording ONCE per session (not per reconnect),
        // so the recorder open/close ref-count stays balanced across drops.
        // Synchronised (review #36): establish() runs on the manager scope
        // while disconnect() runs on the caller — an interleaving used to
        // leak the capture file handle or wedge `recording`.
        synchronized(recordingLock) {
            if (!recording) {
                recording = true
                recorder.open()?.let { onStatus("Recording session to $it") }
            }
        }

        // Identify the scale with the core so it selects the right codec. An
        // unrecognised scale can't be decoded — bail rather than subscribe to a
        // guessed characteristic. The discovered GATT services help when the
        // advertised name is ambiguous (Acaia generation) or mixed-case — a
        // distinctive service names the codec; empty falls back to the name.
        val services = runCatching { transport.discoveredServices(device) }.getOrDefault(emptyList())
        // The core's slot is claimed only by the owning session: a replaced
        // attempt must not mark it connected after Disconnect cleared it.
        val label = synchronized(ownerLock) {
            requireOwner(gen)
            runCatching { slot.connect(bridge, advertisedName, services) }.getOrNull()
        } ?: error("Core did not recognise scale '$advertisedName'")
        onStatus("Core recognised scale: $label")

        // Source the GATT characteristics from the CONNECTED scale: the core
        // knows them per model (`scaleUuids()`), so this manager subscribes to
        // whatever scale the core identified. (The web shell does the same.)
        val coreUuids = json.decodeFromString(
            CoreScaleUuids.serializer(),
            slot.uuids(bridge) ?: error("Core reported no UUIDs for '$label'"),
        )
        // For the writes. The subscription reads [coreUuids] instead, which a
        // concurrent disconnect() can't null.
        serviceUuid = UUID.fromString(coreUuids.service)
        weightNotifyUuid = UUID.fromString(coreUuids.weight_notify)
        commandUuid = UUID.fromString(coreUuids.command_write)
        commandWriteNoResponse = coreUuids.command_write_no_response

        // The core now knows the scale's codec; let the owner read its
        // capabilities and render capability-gated config UI.
        onScaleIdentified(advertisedName, label)
        return coreUuids
    }

    /** Subscribe to the identified scale. */
    private fun subscribe(device: BleTransport.DeviceHandle, coreUuids: CoreScaleUuids, gen: Int) {
        val service = UUID.fromString(coreUuids.service)
        val weight = UUID.fromString(coreUuids.weight_notify)
        val command = UUID.fromString(coreUuids.command_write)
        if (!publish(gen, State.SUBSCRIBING)) requireOwner(gen)
        onStatus("Subscribing to scale weight…")
        timeline?.mark(slot.timelineDevice, ReconnectPhase.SUBSCRIBE)
        // Observe the weight-notify characteristic, plus the command
        // characteristic ONLY when the core says it also notifies — the Bookoo's
        // ff12 pushes serial / settings responses (→ SCALE_COMMAND, see
        // handleCommandNotification). For a WRITE-ONLY command char (e.g. the
        // Decent's 36f5) enabling notifications fails at the GATT layer and
        // crashes the connect, so subscribe to weight only there; writes still go
        // to commandUuid. The streams merge into one collected flow so per-device
        // notification ordering is preserved (see BleTransport.observe's contract).
        observeJob?.cancel() // a reconnect re-subscribes on the same handle
        var notifications = if (coreUuids.command_notifies && command != weight) {
            var commandStream = transport.observe(device, service, command)
            if (coreUuids.command_notify_optional) {
                // Best-effort (the Eclair: battery only, as decaid does) — a
                // failed subscribe costs the battery readout, not the session.
                commandStream = commandStream.catch { e ->
                    if (e is CancellationException) throw e
                    Log.w(TAG, "Optional scale command notifications unavailable", e)
                    onStatus("Scale command notifications unavailable — battery level not shown")
                }
            }
            merge(transport.observe(device, service, weight), commandStream)
        } else {
            transport.observe(device, service, weight)
        }
        // A third stream for scales with an on-scale button characteristic
        // (Skale II EF82) — de1app subscribes to it too (bluetooth.tcl:221).
        val button = coreUuids.button_notify?.let { UUID.fromString(it) }
        buttonNotifyUuid = button
        if (button != null) {
            notifications = merge(notifications, transport.observe(device, service, button))
        }
        batteryJob?.cancel()
        batteryDue = coreUuids.battery_read?.let {
            BatteryRead(device, UUID.fromString(it.service), UUID.fromString(it.characteristic), it.refresh_ms?.toLong())
        }
        val streams = setOfNotNull(weight, command.takeIf { coreUuids.command_notifies }, button)
        synchronized(ownerLock) {
            requireOwner(gen)
            // What an earlier collection left in its buffer is gone for good.
            val link = Heard(device, streams)
            heard = link
            observeJob = notifications.onEach {
                try {
                    handleNotification(it)
                } finally {
                    link.handled.incrementAndGet()
                }
            }.launchIn(scope)
        }
        // The subscription isn't awaited (owner decision on #1055): a scale
        // that reads READY but never sends weight is the silent-link
        // watchdog's to drop and reconnect.
    }

    /**
     * Bring the GATT link up for one attempt: connect + discover services.
     * Runs once the radio is ours ([linkRequest]): a pending (lurk) connect
     * waits as long as it takes for the scale to advertise, the transport
     * bounding its discovery; a direct connect + discovery is bounded as a
     * whole by [connectAttemptTimeoutMs] (Decenza's 20 s scale connection
     * timeout), for transports with no scheduler to cap it.
     */
    private suspend fun link(device: BleTransport.DeviceHandle, pending: Boolean, gen: Int) {
        // BleTransport.connect suspends until connected AND services discovered;
        // onLinkUp splits the GATT connect from discovery for the timeline.
        val onLinkUp: () -> Unit = {
            if (publish(gen, State.DISCOVERING)) timeline?.mark(slot.timelineDevice, ReconnectPhase.DISCOVER)
        }
        if (pending) {
            transport.connectWhenAvailable(device, onLinkUp)
            return
        }
        timeline?.mark(slot.timelineDevice, ReconnectPhase.GATT_CONNECT)
        withTimeoutOrNull(connectAttemptTimeoutMs) { transport.connect(device, onLinkUp) }
            ?: throw BleLinkException("Scale did not connect within ${connectAttemptTimeoutMs / 1000}s")
    }

    fun disconnect() {
        // Mark intentional BEFORE cancelling so the session loop knows not to
        // reconnect, and retire the session's ownership token so an attempt
        // finishing now can't publish READY over this (see [publish]).
        synchronized(ownerLock) {
            userInitiated = true
            sessionGen++
        }
        directNext = false
        urgentNext = false
        quickNext = false
        timeline?.end(slot.timelineDevice, ReconnectOutcome.CANCELLED)
        val session = sessionJob
        session?.cancel()
        sessionJob = null
        val d = device
        val cleanup = Cleanup(linkClaim, linkTransport)
        // Leave the shared recording; the capture file closes only once the
        // last device (DE1 or scale) has disconnected. Synchronised with the
        // session-side open (review #36).
        synchronized(recordingLock) {
            if (recording) {
                recording = false
                recorder.close()
            }
        }
        observeJob?.cancel()
        observeJob = null
        batteryDue = null
        batteryJob?.cancel()
        batteryJob = null
        device = null
        serviceUuid = null
        weightNotifyUuid = null
        commandUuid = null
        commandWriteNoResponse = false
        // Reset the core's scale slice so a vanished scale leaves no stale
        // weight and a reconnect starts clean (AND4). The De1 manager resets
        // the whole core on its disconnect; this is the scale-only equivalent.
        slot.disconnect(bridge)?.let(onCoreOutput)
        // The release covers the cancelled session too: a replacement waits
        // until its teardown has run, so the slot reads idle again.
        if (d != null || session != null) {
            val job = scope.launch {
                session?.join()
                if (d != null) releaseLink(d, cleanup)
            }
            release = job
            // A finished release is forgotten, so it can't hold up a later
            // pairing ([awaitRelease]).
            job.invokeOnCompletion { if (release === job) release = null }
            if (d != null) releases.track(d.address, job)
        }
        _state.value = State.DISCONNECTED
        onStatus("Scale disconnected")
    }

    /** The last [disconnect]'s transport release, still running or done. */
    @Volatile
    private var release: Job? = null

    /**
     * Wait for the last [disconnect]'s transport release, up to [timeoutMs]:
     * the previous explicitly chosen device has been released before the next
     * connection attempt begins.
     */
    suspend fun awaitRelease(timeoutMs: Long = RELEASE_WAIT_MS): Boolean =
        withTimeoutOrNull(timeoutMs) {
            val job = release
            job?.join()
            job?.isCancelled != true
        } == true

    /**
     * End this manager for good — from `ConnectionController.close()` on VM
     * teardown, after [disconnect]. Cancels [scope] so no session, liveness or
     * observation child outlives the VM (cohort review 2026-10-25, P3-3); a
     * transport disconnect [disconnect] launched may be cut short, which is
     * fine: the transport's own close (right after) tears the GATT link down.
     * Not reusable afterwards.
     */
    fun close() {
        scope.cancel()
    }

    // ---- Command write ----------------------------------------------------

    /** The link work submitted now belongs to ([BleLink]). */
    fun currentLink(): BleLink = device?.let(transport::currentLink) ?: BleLink.None

    /**
     * Write [data] to the Bookoo command characteristic (the command characteristic).
     *
     * Used for tare (and, later, timer) commands. The exact bytes come from the
     * Rust core via a `Command.WriteScale`; this manager owns no protocol.
     * Throws a [BleLinkException] or the transport's own if it wasn't written.
     * The write is for the link it was submitted on ([BleLink]), and ends with
     * it, a retry included ([LinkEndedException]).
     *
     * This is a `suspend fun`: it awaits the transport's suspend write on the
     * caller's coroutine instead of blocking a thread, so it must never be run
     * on the BLE binder thread (a `runBlocking` there risks an ANR).
     */
    suspend fun writeCommand(data: ByteArray) {
        val d = device
        if (d == null) {
            onStatus("Cannot write scale command — scale not connected")
            throw LinkEndedException("the scale is not connected")
        }
        val service = serviceUuid
        val command = commandUuid
        if (service == null || command == null) {
            onStatus("Cannot write scale command — scale not connected")
            throw LinkEndedException("the scale is not connected")
        }
        val link = transport.linkFor(d)
        try {
            // Registered as preemptible (issue #15): the Nordic GATT mutex is
            // process-global, so a scale op in flight would make a DE1 shot
            // stop wait behind it — an urgent stop cancels us instead.
            link.carry {
                UrgentWriteGate.preemptible(coroutineContext[Job], "scale command") {
                    writeWithOneRetry(d, link, service, command, data)
                }
            }
            // Record the write as a dir:"out" SCALE_COMMAND line so tare/timer
            // writes appear in the interleaved capture. Stamp it with the same
            // elapsedRealtime() clock the recorder and inbound lines use.
            recorder.recordOutbound("SCALE_COMMAND", data, SystemClock.elapsedRealtime())
            reportWriteResult(true)
        } catch (t: TimeoutCancellationException) {
            Log.w(TAG, "Scale command write timed out", t)
            onStatus("Scale command write timed out")
            reportWriteResult(false)
            throw BleLinkException("the scale command timed out", t)
        } catch (c: CancellationException) {
            if (c is UrgentWriteGate.WritePreempted) {
                // Dropped for a stop write, deliberately not re-queued —
                // heartbeats/tares self-heal on their own cadence.
                onStatus("Scale command dropped — ${c.message}")
            }
            throw c // the caller's scope is going away — never swallow
        } catch (e: LinkEndedException) {
            onStatus("Scale command dropped — the scale's connection ended")
            throw e
        } catch (e: Exception) {
            Log.w(TAG, "Scale command write failed", e)
            onStatus("Scale command write was rejected")
            reportWriteResult(false)
            throw e
        }
    }

    /**
     * Tell the core how a sent [writeCommand] went. The dead-link rule is the
     * core's (`CremaCore::on_scale_write_result`, shared with web): three
     * failures in a row with no reading in between emit `ScaleLinkDead`, which
     * the VM answers with [presumeDead] while the link is READY. The scale
     * keep-alives (Decent 2 s / Acaia 3 s / Timemore 30 s) write on a steady
     * cadence, so a wedged link trips it within seconds; reaprime runs the
     * same detector on GATT op timeouts.
     */
    private fun reportWriteResult(ok: Boolean) {
        runCatching { onCoreOutput(slot.writeResult(bridge, ok)) }
            .onFailure { Log.w(TAG, "Scale write result not reported", it) }
    }

    /**
     * One GATT write with a single spaced retry. de1app double-sends every
     * scale command unconditionally because "sometimes the [scale's] command
     * buffer has not finished the previous command and drops the next one"
     * (bluetooth.tcl:25), and Decenza retries writes up to 10 × 500 ms; one
     * retry covers that common transient without their full ladder — a second
     * failure falls through to the dead-link counter. Each attempt is bounded
     * (a hang counts as a failure — see [writeCommand]); retrying a scale
     * command twice is safe, the whole surface is idempotent (tare of an
     * already-zero pan, timer start when started, heartbeats…).
     */
    private suspend fun writeWithOneRetry(
        d: BleTransport.DeviceHandle,
        link: BleLink,
        service: UUID,
        characteristic: UUID,
        data: ByteArray,
    ) {
        val noResponse = commandWriteNoResponse
        val first = try {
            withTimeout(WRITE_TIMEOUT_MS) {
                transport.write(d, service, characteristic, data, withoutResponse = noResponse)
            }
            return
        } catch (t: TimeoutCancellationException) {
            t
        } catch (c: CancellationException) {
            if (c is UrgentWriteGate.WritePreempted) {
                // Dropped for a stop write, deliberately not re-queued —
                // heartbeats/tares self-heal on their own cadence.
                onStatus("Scale command dropped — ${c.message}")
            }
            throw c
        } catch (e: LinkEndedException) {
            throw e
        } catch (e: Exception) {
            e
        }
        Log.i(TAG, "Scale write failed (${first.message}) — one retry in ${WRITE_RETRY_DELAY_MS}ms")
        // However the first try failed, the scale may have it.
        link.whileUp(mayHaveArrived = true) {
            delay(WRITE_RETRY_DELAY_MS)
            withTimeout(WRITE_TIMEOUT_MS) {
                transport.write(d, service, characteristic, data, withoutResponse = noResponse)
            }
        }
    }

    /** External dead-link verdict (the core's `ScaleLinkDead` — see the VM):
     *  tear the link down at the TRANSPORT level (not [disconnect], the user
     *  path that would stop the session) so the reconnect supervisor sees a
     *  non-user drop and its ladder takes over. No-op when not connected. */
    suspend fun presumeDead(reason: String) {
        val d = device ?: return
        val link = transport.linkFor(d)
        Log.w(TAG, "Scale link presumed dead ($reason) — forcing teardown")
        onStatus("Scale unresponsive — reconnecting…")
        runCatching { withContext(link) { transport.disconnect(d) } }
            .onFailure { Log.w(TAG, "Forced scale teardown failed", it) }
    }

    // ---- Core integration -------------------------------------------------

    /**
     * The FFI/BLE seam: raw GATT bytes -> [CremaBridge] -> JSON `CoreOutput`
     * -> UI.
     *
     * Routes by source characteristic:
     *  - the weight-notify characteristic (`ff11`) — the live weight stream: record
     *    it as a `SCALE_WEIGHT` `dir:"in"` line and feed it to the core.
     *  - the command characteristic (`ff12`) — see [handleCommandNotification]:
     *    record it as a `SCALE_FF12` `dir:"in"` line and feed it to the core.
     */
    private fun handleNotification(notification: BleTransport.Notification) {
        if (notification.link.ended) return // it waited here while its link went
        when (notification.characteristic) {
            weightNotifyUuid -> handleWeightNotification(notification)
            commandUuid -> handleCommandNotification(notification)
            buttonNotifyUuid -> handleButtonNotification(notification)
            else -> Log.w(
                TAG,
                "Notification from unmapped characteristic ${notification.characteristic}",
            )
        }
    }

    /** Button-characteristic path (Skale II `EF82`): record + drive the core,
     *  which decodes the press into an `Event.ScaleButtonPressed`. */
    private fun handleButtonNotification(notification: BleTransport.Notification) {
        val tMs = notification.atMs
        recorder.recordInbound(slot.buttonSource, notification.data, tMs)
        feedCore(slot.buttonSource, notification.data, tMs, "Scale button")
    }

    /** Weight-notify (`ff11`) path: record as `SCALE_WEIGHT` and drive the core. */
    @androidx.annotation.VisibleForTesting
    internal fun handleWeightNotification(notification: BleTransport.Notification) {
        // The timestamp was stamped at delivery inside the transport; the same
        // value goes to the recorder and the core, so a replayed capture
        // decodes identically to the live session.
        val tMs = notification.atMs
        // A debug build's armed fault drops the frame as if it never came:
        // not recorded, not fed to the core (logged).
        if (faults.dropWeightFrame(tMs)) return
        recorder.recordInbound(slot.weightSource, notification.data, tMs)
        feedCore(slot.weightSource, notification.data, tMs, "Scale weight")
        val battery = batteryDue ?: return
        if (_state.value != State.READY) return
        batteryDue = null
        followBattery(battery)
    }

    /**
     * Read the battery of a scale that serves it apart from its weight, now
     * that the weight streams, and again as often as the core says. Best
     * effort, on a job of its own: a scale without the service, a refusal or
     * no answer just shows no battery.
     */
    private fun followBattery(read: BatteryRead) {
        if (read.device.address in batterySilent) return
        val services = runCatching { transport.discoveredServices(read.device) }.getOrDefault(emptyList())
        if (services.none { it.equals(read.service.toString(), ignoreCase = true) }) return
        val link = transport.currentLink(read.device)
        batteryJob = scope.launch(link) {
            while (readBattery(read, link)) delay(read.refreshMs ?: break)
        }
    }

    /** One battery read on [link]. False: don't ask again on it. */
    private suspend fun readBattery(read: BatteryRead, link: BleLink): Boolean {
        repeat(BATTERY_READ_TRIES) {
            if (link.ended) return false
            val level = try {
                withTimeoutOrNull(BATTERY_READ_TIMEOUT_MS) {
                    // A DE1 stop never waits behind it, like a scale write.
                    UrgentWriteGate.preemptible(coroutineContext[Job], "scale battery read") {
                        transport.read(read.device, read.service, read.level)
                    }
                }
            } catch (_: UrgentWriteGate.WritePreempted) {
                return true
            } catch (c: CancellationException) {
                throw c
            } catch (e: Exception) {
                Log.w(TAG, "Scale battery not read", e)
                if (link.ended) batterySilent += read.device.address
                return false
            }
            if (link.ended) return false
            if (level != null) {
                val tMs = SystemClock.elapsedRealtime()
                recorder.recordInbound(slot.batterySource, level, tMs)
                feedCore(slot.batterySource, level, tMs, "Scale battery")
                return true
            }
            // It waited its turn behind other traffic, or the scale left it
            // unanswered, which ends the link.
            if (withTimeoutOrNull(ATT_TIMEOUT_MS) { link.over.join() } != null) {
                Log.w(TAG, "The link ended on an unanswered battery read")
                batterySilent += read.device.address
                return false
            }
        }
        return false
    }

    /**
     * Command-characteristic (`ff12`) path: record AND drive the core.
     *
     * The Bookoo `ff12` characteristic also has the NOTIFY property, so the
     * scale pushes its serial / settings responses back on the channel the app
     * otherwise only writes commands to (a `03 0c` serial frame carrying the
     * live anti-mistouch state, a `03 0e` settings frame carrying the active
     * display mode). Each notification is recorded to the capture file as a
     * `dir:"in"` line with the distinct `src:"SCALE_FF12"` label, then — exactly
     * like the [handleWeightNotification] path — handed to
     * [CremaBridge.onNotification] under the [NotificationSource.SCALE_COMMAND]
     * source so the core decodes it into an `Event.ScaleConfig`. The same
     * delivery timestamp goes to the recorder and the core, so a replayed
     * capture decodes identically to the live session.
     */
    private fun handleCommandNotification(notification: BleTransport.Notification) {
        val tMs = notification.atMs
        // The cup slot keeps the `SCALE_FF12` label older captures use; the
        // dose slot records its own source, so its lines replay into its slot.
        val src = if (slot == ScaleSlot.CUP) FF12_SRC else slot.commandSource.name
        recorder.recordInbound(src, notification.data, tMs)
        Log.d(TAG, "$src notification: ${Hex.encode(notification.data)}")
        feedCore(slot.commandSource, notification.data, tMs, "Scale command")
    }

    /**
     * Hand [bytes] to the core under [source] and forward the `CoreOutput` JSON.
     * The FFI call can throw — a UniFFI-rethrown Rust panic from ANYWHERE in the
     * core (not just the length-guarded scale codec) would otherwise escape this
     * flow collector uncaught and crash the process. Catch it, log the offending
     * bytes ([what] names the stream; the Rust panic hook has already written the
     * file:line to the diagnostics log), and drop just this one notification so
     * the stream survives a single bad packet.
     */
    private fun feedCore(source: NotificationSource, bytes: ByteArray, tMs: Long, what: String) {
        // Guard decode AND the onCoreOutput forward together: a failure in either
        // skips only THIS notification — feedCore returns normally, so the onEach
        // collector continues with the NEXT packet. It is not a permanent stop.
        runCatching {
            onCoreOutput(bridge.onNotification(source, bytes, tMs.toULong()))
        }.onFailure {
            Log.e(TAG, "$what failed — skipping this notification (${Hex.encode(bytes)})", it)
            onStatus("$what error — skipped (see diagnostics)")
        }
    }

    companion object {
        /** How long [awaitRelease] waits for a transport release, ms. */
        const val RELEASE_WAIT_MS = 2_000L
        private const val TAG = "ScaleBleManager"

        /** The reconnect-timeline device key — matches the supervisor label. */
        const val TIMELINE_DEVICE = "Scale"

        /** Ceiling on one GATT write before it counts as a dead-link signal —
         *  Decenza uses the same 5 s write timeout. */
        private const val WRITE_TIMEOUT_MS = 5_000L

        /** Consecutive write failures before the link is presumed dead and
         *  torn down for the reconnect supervisor (reaprime uses 3). */

        /** Ceiling on one battery read, the wait for the radio included. */
        private const val BATTERY_READ_TIMEOUT_MS = 3_000L
        private const val BATTERY_READ_TRIES = 2

        /** Android drops a link whose request went unanswered for 30 s. */
        private const val ATT_TIMEOUT_MS = 35_000L

        /** Spacing before the single write retry (Decenza's retry delay). */
        private const val WRITE_RETRY_DELAY_MS = 500L

        /** One direct connect + service discovery, at most (Decenza's 20 s
         *  scale connection timeout). */
        internal const val CONNECT_ATTEMPT_TIMEOUT_MS = 20_000L

        /** A remembered scale not seen advertising gets one short direct
         *  connect on its first miss and every this many after. */
        internal const val DIRECT_FALLBACK_EVERY_N_MISSES = 3

        /** A launch's or a kick's look for the scale before the direct try
         *  (scanning time only). */
        internal const val QUICK_SIGHTING_WAIT_MS = 3_000L

        /**
         * Capture `src` label for inbound notifications from the Bookoo command
         * characteristic (`ff12`). Distinct from the `SCALE_WEIGHT` label so the
         * replay tool can route it to the core's [NotificationSource.SCALE_COMMAND]
         * source — the channel that carries the scale's serial / settings
         * responses.
         */
        private const val FF12_SRC = "SCALE_FF12"

    }
}
