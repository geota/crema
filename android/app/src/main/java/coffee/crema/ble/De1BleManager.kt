package coffee.crema.ble

import android.os.SystemClock
import android.util.Log
import coffee.crema.core.CremaBridge
import coffee.crema.core.De1Subscription
import coffee.crema.ble.proxy.Hex
import coffee.crema.core.NotificationSource
import coffee.crema.core.WriteTarget
import java.util.UUID
import java.util.concurrent.atomic.AtomicReference
import kotlin.coroutines.coroutineContext
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.CoroutineExceptionHandler
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.TimeoutCancellationException
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.isActive
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.launchIn
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.catch
import kotlinx.coroutines.flow.merge
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.withLock

/**
 * BLE manager for a DE1 espresso machine, on top of [BleTransport].
 *
 * Responsibilities — and nothing more:
 *  1. Connect to a DE1 via [BleTransport], which discovers services.
 *  2. Observe the StateInfo and ShotSample notify characteristics.
 *  3. On every notification, hand the raw bytes to [CremaBridge.onNotification]
 *     and forward the returned JSON `CoreOutput` string to [onCoreOutput].
 *
 * Device discovery is not this manager's job: the shared [BleScanner] runs the
 * one app-wide scan and hands a matched DE1 [BleTransport.DeviceHandle] to
 * [connect]. The "is this a DE1" name rule still belongs with the device — see
 * [isDe1Name].
 *
 * The hand-rolled `BluetoothGatt` callback ladder and one-outstanding-op
 * subscribe queue this class used to carry are gone: [BleTransport]
 * (Nordic-backed) serialises GATT operations and enables CCCDs itself.
 *
 * ## Lossless, ordered notifications
 *
 * StateInfo and ShotSample are [merge]d into ONE collected flow and consumed
 * on one coroutine, so a DE1's notifications are processed strictly in arrival
 * order — they are never split into independently-collected flows that could
 * reorder. [BleTransport.observe] is lossless and non-conflating, and each
 * [BleTransport.Notification] is arrival-stamped inside the transport, so the
 * Rust core sees every ShotSample with a faithful timestamp.
 *
 * Threading: notifications are collected on [scope] (a background dispatcher);
 * the bridge call and [onCoreOutput] dispatch happen there. [CremaBridge] is
 * internally `Mutex`-guarded, so concurrent calls are safe; UI consumers must
 * hop to the main thread themselves.
 */
class De1BleManager(
    private val transport: BleTransport,
    private val bridge: CremaBridge,
    /**
     * The session-wide BLE recorder, shared with [ScaleBleManager] and owned by
     * [coffee.crema.ui.MainViewModel]. A connection counter inside it opens one
     * capture file when the first device connects and closes it when the last
     * disconnects, so a DE1-and-scale session lands in ONE interleaved file.
     */
    private val recorder: BleSessionRecorder,
    /** Called with each raw JSON `CoreOutput` string the core returns. */
    private val onCoreOutput: (String) -> Unit,
    /** Called with human-readable status transitions for the UI log. */
    private val onStatus: (String) -> Unit,
    /** Per-episode reconnect timelines (Settings → Advanced, diagnostics). */
    private val timeline: ReconnectTimelineRecorder? = null,
    /** Where the manager's jobs run; a test dispatcher in the JVM tests. */
    dispatcher: CoroutineDispatcher = Dispatchers.Default,
) {
    enum class State { IDLE, SCANNING, CONNECTING, DISCOVERING, SUBSCRIBING, READY, DISCONNECTED }

    private val _state = MutableStateFlow(State.IDLE)
    val state: StateFlow<State> = _state.asStateFlow()

    /** The manager's coroutine scope; connection + observation jobs run here. The
     *  CoroutineExceptionHandler is a last-resort backstop: an uncaught exception
     *  in any connect/observe job — e.g. a UniFFI-rethrown Rust panic that slips
     *  past the per-notification guards — is logged, never allowed to crash the
     *  process. (handleNotification catches its own FFI call so the stream
     *  survives; this only catches what it doesn't.) */
    private val scope = CoroutineScope(
        SupervisorJob() + dispatcher +
            CoroutineExceptionHandler { _, e -> Log.e(TAG, "Uncaught in DE1 BLE scope", e) },
    )

    /** The connected DE1, or null when not connected. */
    // Written by connect/disconnect on Main and by the session on the
    // manager scope; read from both.
    @Volatile
    private var device: BleTransport.DeviceHandle? = null

    /** The link work submitted now belongs to ([BleLink]). */
    fun currentLink(): BleLink = device?.let(transport::currentLink) ?: BleLink.None

    /** The connected DE1's Bluetooth address (for the Settings "BLE" row), or null. */
    val connectedAddress: String? get() = device?.address

    /** The job collecting the merged StateInfo + ShotSample stream. */
    private val observeJob = AtomicReference<Job?>()

    /** When the DE1 acknowledged each Stop on this link, for the core: in one
     *  stream with its notifications. The next link has its own. */
    @Volatile
    private var stopsWritten: Channel<Long>? = null

    /**
     * Whether this manager currently holds a slot in the shared [recorder]'s
     * connection counter. Set when [recorder.open] is called and cleared by the
     * matching [recorder.close], so the two stay exactly balanced no matter
     * which path — success, connect failure, or [disconnect] — releases it.
     */
    private var recording = false

    /**
     * Whether to auto-reconnect after an *unexpected* link drop (issue: M0).
     * Owned by the user's "Auto-reconnect" setting; [coffee.crema.ui.MainViewModel]
     * keeps it in sync with [coffee.crema.settings.AppPrefs.autoReconnect].
     */
    @Volatile
    var autoReconnectEnabled: Boolean = true

    /**
     * Set the instant a user-initiated [disconnect] begins, so the reconnect
     * [session] loop knows a drop was intentional (don't reconnect) vs. a link
     * loss (do). Reset to false at the start of each [connect].
     */
    @Volatile
    private var userInitiated = false

    /** The connect-and-reconnect supervisor loop; cancelled on [disconnect]. */
    private var sessionJob: Job? = null

    /**
     * Bumped by every [connect]. A replaced session's `finally` teardown runs
     * asynchronously AFTER the new session started — without this guard it
     * nulled [device] (and forced DISCONNECTED) under the new session, which
     * then reached READY with every write "ignored — not connected".
     */
    @Volatile
    private var sessionGen = 0

    /** Interrupts the session's backoff / lurk wait — see [kickReconnect]. */
    private val kicker = ReconnectKicker(nowMs = SystemClock::elapsedRealtime)

    /** Where the reconnect supervisor is: IDLE (no session), ATTEMPTING,
     *  CONNECTED or WAITING (backoff / lurk). */
    val reconnectPhase: ReconnectKicker.Phase get() = kicker.phase

    /** [reconnectPhase], observable. */
    val reconnectPhaseFlow: StateFlow<ReconnectKicker.Phase> get() = kicker.phaseFlow

    /** True after a user [disconnect] until the next [connect] — a session the
     *  user ended must stay ended (no foreground / presence kick revives it). */
    val isUserDisconnected: Boolean get() = userInitiated

    /**
     * The lurk tier's policy, re-read every round — the owner wires it to the
     * companion-device presence (idle while the DE1 is away). Default: a
     * pending (autoConnect) connect where the transport supports one.
     */
    @Volatile
    var lurkPolicy: () -> LurkPolicy = {
        if (transport.supportsPendingConnect) LurkPolicy.PENDING_CONNECT else LurkPolicy.SCAN_INTERVAL
    }

    /** Advertisement misses in a row on reconnect — see [establish]. */
    private var consecutiveAdvertMisses = 0

    /**
     * Passive dead-link detector (geota/crema#65); runs while the link is READY,
     * cancelled on every drop / reconnect / [disconnect]. See [livenessLoop].
     */
    private var livenessJob: Job? = null

    /**
     * `elapsedRealtime()` of the last inbound DE1 notification (or seed/liveness
     * read). A healthy connected DE1 streams water-level notifications ~2/s, so
     * [livenessLoop] only issues an active probe read once this goes quiet — a
     * healthy link (and any in-progress shot) therefore costs no extra GATT ops.
     */
    @Volatile
    private var lastInboundMs = 0L

    // ---- Connect ----------------------------------------------------------

    /**
     * Move the manager into [State.SCANNING]. Called by the owner when it hands
     * the discovery request to the shared [BleScanner], so the connection-status
     * UI shows "scanning" while the scanner hunts — the scanner has no per-device
     * [State] of its own.
     */
    fun markScanning() {
        _state.value = State.SCANNING
        onStatus("Scanning for a DE1…")
    }

    /**
     * Connect to a DE1 the shared [BleScanner] has matched. This is the
     * scanner's `onFound` entry point — discovery happens upstream; this
     * manager owns the connection and the notification observation from here.
     */
    fun connect(device: BleTransport.DeviceHandle) {
        val another = sessionAddress?.let { !it.equals(device.address, ignoreCase = true) } == true
        sessionAddress = device.address
        this.device = device
        reportedState = null
        userInitiated = false
        consecutiveAdvertMisses = 0
        _state.value = State.CONNECTING
        onStatus("Connecting…")
        // One supervisor coroutine owns the whole connect → (drop → reconnect)*
        // lifecycle; a user-initiated disconnect() cancels it.
        sessionJob?.cancel()
        val gen = ++sessionGen
        if (another) {
            // The last DE1's streams and core session end here, as on Disconnect.
            observeJob.getAndSet(null)?.cancel()
            endModelSubscriptions()
            resetCore()
        }
        sessionJob = scope.launch { session(device, gen) }
    }

    /** The DE1 the core's session belongs to. The core keeps it across a drop,
     *  so a steam or shot resumes on that DE1; another one starts afresh (#1095). */
    private var sessionAddress: String? = null

    /** The reset's output carries a scale-timer stop when the DE1 went away
     *  mid-shot (Decenza 29878266): the scale link usually survives. */
    private fun resetCore() {
        runCatching { onCoreOutput(bridge.reset()) }
            .onFailure { Log.e(TAG, "core reset output failed", it) }
    }

    /**
     * Attempt a reconnect NOW (the app came back to the foreground, "Retry
     * now", Bluetooth on, presence): interrupts the supervisor's backoff /
     * lurk wait and resets it to the fast burst. A no-op while READY or with
     * no session, debounced, never a second concurrent attempt, and refused
     * for a session the user disconnected or with auto-reconnect off.
     */
    fun kickReconnect(trigger: ReconnectTrigger): ReconnectKicker.Result {
        if (userInitiated || !autoReconnectEnabled) return ReconnectKicker.Result.IGNORED_IDLE
        val r = kicker.kick(trigger)
        // The attempt a kick asks for goes first in the radio's queue.
        if (r == ReconnectKicker.Result.KICKED || r == ReconnectKicker.Result.RESET_PENDING) urgentNext = true
        return r
    }

    /** The next attempt was asked for (a kick): first in the radio's queue. */
    @Volatile
    private var urgentNext = false

    /**
     * Establish the link, then watch for drops and auto-reconnect (M0).
     *
     * After a successful [establish] the loop suspends on the transport's
     * [BleTransport.connectionState] until the link is gone. A clean teardown
     * (`DISCONNECTED` — e.g. the user tapped Disconnect) ends the session; an
     * unexpected loss (`FAILED`) triggers a backoff reconnect on the SAME
     * peripheral handle (it survives in the transport), up to the shared
     * [reconnectingSession] cap. The DE1 keeps running its profile autonomously
     * during the gap; on reconnect the seed reads re-sync machine state.
     */
    private suspend fun session(device: BleTransport.DeviceHandle, gen: Int) {
        reconnectingSession(
            label = "DE1",
            logTag = TAG,
            status = onStatus,
            isUserInitiated = { userInitiated },
            isAutoReconnectEnabled = { autoReconnectEnabled },
            kicker = kicker,
            timeline = timeline,
            expectPostConnect = true,
            lurkPolicy = { lurkPolicy() },
            establishPending = if (transport.supportsPendingConnect) {
                { feeding(gen) { establishPending(device) } }
            } else {
                null
            },
            establish = { firstConnect -> feeding(gen) { establish(device, gen, firstConnect = firstConnect) } },
            awaitDrop = {
                transport.connectionState(device).first {
                    it == BleTransport.ConnState.FAILED || it == BleTransport.ConnState.DISCONNECTED
                }
                endFeed()
            },
            onConnected = {
                _state.value = State.READY
                onStatus("Ready — receiving DE1 notifications")
                // The seed reads already ran inside establish (READY only once
                // the DE1 has reported a state on this link).
                timeline?.postConnectDone(TIMELINE_DEVICE)
                // Watch for a silent drop even on the idle screensaver (#65).
                startLivenessLoop(device)
            },
            onConnecting = {
                _state.value = State.CONNECTING
                stopLivenessLoop()
            },
            teardown = {
                // A replaced session (a newer connect()) must not tear down the
                // state its successor now owns.
                if (gen != sessionGen) return@reconnectingSession
                stopLivenessLoop()
                endModelSubscriptions()
                if (recording) {
                    recording = false
                    recorder.close()
                }
                this@De1BleManager.device = null
                reportedState = null
                _state.value = State.DISCONNECTED
            },
        )
    }

    /** Run [attempt]: a link it set up only partly may have fed the core
     *  already, so its loss is told like that of a finished one. */
    private suspend fun feeding(gen: Int, attempt: suspend () -> Unit) = try {
        attempt()
    } catch (t: Throwable) {
        // A newer session ends the feed itself, before it starts its own.
        if (gen == sessionGen) withContext(NonCancellable) { endFeed() }
        throw t
    }

    /**
     * The link that fed the core is gone: its feed ends first, then the core
     * hears of the loss, once per feed. Not after our own disconnect, which
     * resets the core. An unexpected drop keeps the core's session for a
     * resume, but the scale's on-device timer must stop if a shot had it
     * running (Decenza 29878266) — the core gates and latches it.
     */
    private suspend fun endFeed() {
        endModelSubscriptions()
        val feed = observeJob.getAndSet(null) ?: return
        feed.cancelAndJoin()
        if (userInitiated) return
        runCatching { onCoreOutput(bridge.de1LinkLost()) }
            .onFailure { Log.e(TAG, "core link-lost output failed", it) }
    }

    /**
     * Bring the link up for one attempt: connect + discover, join the shared
     * recording once per session, then (re)subscribe. Throws on failure so the
     * [session] loop can back off and retry. [firstConnect] distinguishes the
     * initial attempt (open the recorder, "Connecting…") from a reconnect
     * ("Reconnecting…") so the recorder ref-count stays balanced across drops.
     */
    private suspend fun establish(device: BleTransport.DeviceHandle, gen: Int, firstConnect: Boolean) {
        _state.value = State.CONNECTING
        consecutiveWriteFailures = 0 // fresh link, fresh dead-link budget
        onStatus(if (firstConnect) "Connecting…" else "Reconnecting…")
        val urgent = urgentNext.also { urgentNext = false }
        // Connect, discovery and the subscriptions hold the radio alone
        // ([BleTransport.admit]); the seed reads after are ordinary traffic.
        val linked: suspend () -> Unit = {
            timeline?.mark(TIMELINE_DEVICE, ReconnectPhase.GATT_CONNECT)
            // BleTransport.connect suspends until connected AND services discovered;
            // onLinkUp splits the GATT connect from discovery for the timeline.
            transport.connect(device) {
                _state.value = State.DISCOVERING
                timeline?.mark(TIMELINE_DEVICE, ReconnectPhase.DISCOVER)
            }
            transport.currentLink(device).carry { afterLinked(device) }
        }
        // An attempt that fails or is cut off after it started (the slot's
        // cap can land mid-subscribe) closes its half-open link before the
        // radio is handed on; a newer session's link is left alone.
        val release: suspend () -> Unit = {
            if (gen == sessionGen) {
                runCatching { transport.disconnect(device) }
                    .onFailure { Log.w(TAG, "DE1 release after a failed attempt failed", it) }
            }
        }
        if (transport.isLinkHeldByStack(device)) {
            // This device's stack still holds a GATT link to the DE1 (another
            // client, or a client the OS hasn't let go of). A connected DE1
            // never advertises, so waiting for it to be seen would miss it for
            // as long as that link lives; a direct connect joins the open link
            // at once.
            consecutiveAdvertMisses = 0
            if (!firstConnect) onStatus("DE1 link is still open on this device — reusing it")
            transport.admit(LinkRequest(LinkRole.DE1, device, Admission.Direct(LinkScheduler.ATTEMPT_MS), urgent), release, linked)
        } else {
            // Wait for the DE1 to advertise before connecting. A machine that
            // power-cycled (e.g. a power outage — the reported case in
            // geota/crema#65) comes back with a fresh GATT, and Android won't
            // reliably direct-connect a device it hasn't just re-seen in a
            // scan: a blind connect to the stale cached handle storms
            // GATT_ERROR(133) forever. Seeing it first primes the stack and
            // refreshes the handle, and a miss lets the supervisor back off and
            // look again rather than burn a full connect timeout on an absent
            // machine. A first connect from the scanner was just seen.
            if (!firstConnect) {
                _state.value = State.SCANNING
                onStatus("Looking for the DE1…")
                timeline?.mark(TIMELINE_DEVICE, ReconnectPhase.SCAN)
            }
            try {
                transport.admit(LinkRequest(LinkRole.DE1, device, Admission.Sighted(RECONNECT_SCAN_TIMEOUT_MS), urgent), release) {
                    consecutiveAdvertMisses = 0
                    _state.value = State.CONNECTING
                    if (!firstConnect) onStatus("Reconnecting…")
                    linked()
                }
            } catch (e: DeviceNotSeenException) {
                if (firstConnect) throw e
                // Belt and braces: every third miss in a row, try one direct
                // connect anyway rather than back off. The seen-first rule
                // exists for the power-cycled-machine 133 storm, but a stack
                // whose scan misses the DE1 with the screen off (where an
                // unfiltered scan is throttled) would otherwise never
                // reconnect in the background at all.
                consecutiveAdvertMisses++
                if (consecutiveAdvertMisses % DIRECT_FALLBACK_EVERY_N_MISSES != 0) {
                    // A machine we were just connected to that stays unseen is
                    // most likely holding the dead link (see StuckLink.kt): say
                    // so, with the remedies in order, instead of looking forever.
                    error(
                        stuckLinkHint(wasConnected = true, consecutiveMisses = consecutiveAdvertMisses)
                            ?: "DE1 not seen advertising within ${RECONNECT_SCAN_TIMEOUT_MS / 1000}s",
                    )
                }
                onStatus("DE1 not seen advertising — trying a direct connect")
                _state.value = State.CONNECTING
                onStatus("Reconnecting…")
                transport.admit(LinkRequest(LinkRole.DE1, device, Admission.Direct(LinkScheduler.ATTEMPT_MS)), release, linked)
            }
        }
        transport.currentLink(device).carry { seedReads(device) }
    }

    /**
     * The lurk tier's background reconnect: one long-lived pending connect
     * ([BleTransport.connectWhenAvailable] — the OS connects as soon as the DE1
     * advertises, no app scanning), then the same subscribe as [establish].
     * Throws on failure (GATT 133 …) so the supervisor falls back to
     * scan-then-connect.
     */
    private suspend fun establishPending(device: BleTransport.DeviceHandle) {
        _state.value = State.CONNECTING
        consecutiveWriteFailures = 0
        onStatus("Waiting for the DE1 to come back…")
        transport.connectWhenAvailable(device) {
            _state.value = State.DISCOVERING
            timeline?.mark(TIMELINE_DEVICE, ReconnectPhase.DISCOVER)
        }
        transport.currentLink(device).carry {
            afterLinked(device)
            seedReads(device)
        }
    }

    /** Linked + discovered: join the recording and (re)subscribe, awaited. */
    private suspend fun afterLinked(device: BleTransport.DeviceHandle) {
        _state.value = State.DISCOVERING
        onStatus("Connected — discovering services…")
        // Join the shared session recording ONCE per session (not per reconnect),
        // so the recorder's open/close ref-count stays balanced across drops.
        if (!recording) {
            recording = true
            recorder.open()?.let { onStatus("Recording session to $it") }
        }
        _state.value = State.SUBSCRIBING
        onStatus("Subscribing to StateInfo + ShotSample…")
        timeline?.mark(TIMELINE_DEVICE, ReconnectPhase.SUBSCRIBE)
        startObserving(device)
        awaitSubscriptions(device)
    }

    fun disconnect() {
        // Mark intentional BEFORE cancelling so the session loop's finally and
        // any in-flight connectionState wait know not to reconnect.
        userInitiated = true
        timeline?.end(TIMELINE_DEVICE, ReconnectOutcome.CANCELLED)
        sessionJob?.cancel()
        sessionJob = null
        stopLivenessLoop()
        val d = device
        // Leave the shared recording; the capture file closes only once the
        // last device (DE1 or scale) has disconnected.
        if (recording) {
            recording = false
            recorder.close()
        }
        observeJob.getAndSet(null)?.cancel()
        endModelSubscriptions()
        device = null
        reportedState = null
        if (d != null) {
            scope.launch(transport.currentLink(d)) { transport.disconnect(d) }
        }
        sessionAddress = null
        resetCore()
        _state.value = State.DISCONNECTED
        onStatus("Disconnected")
    }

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

    // ---- Observation ------------------------------------------------------

    /**
     * Observe every subscription in the core's table as ONE merged, ordered
     * stream.
     *
     * [merge] interleaves the characteristic flows into a single flow
     * collected on one coroutine, so notifications are consumed in arrival
     * order rather than split into independently-collected flows. Each
     * [BleTransport.Notification] is already arrival-stamped inside the
     * transport. A best-effort flow that fails is caught on its own, so it
     * can't cancel the merge (and with it every other stream); a required one
     * that fails is caught by [awaitSubscriptions], which fails the connect.
     */
    private suspend fun startObserving(device: BleTransport.DeviceHandle) {
        // One feed at a time: one still there is an earlier link's.
        endFeed()
        // What that one left in its buffer is gone for good.
        handledInputs.set(deliveredInputs(device))
        val flows = De1Uuids.SUBSCRIPTIONS.map { sub ->
            val flow = transport.observe(device, De1Uuids.SERVICE, UUID.fromString(sub.characteristic))
            if (sub.required) {
                flow
            } else {
                flow.catch { Log.w(TAG, "DE1 ${sub.name} ${sub.short} stream ended", it) }
            }
        }
        val stops = Channel<Long>(Channel.UNLIMITED).also { stopsWritten = it }
        val inputs = flows.map { flow ->
            flow.map {
                {
                    try {
                        handleNotification(it)
                    } finally {
                        if (it.characteristic in WATCHED_INPUTS) handledInputs.incrementAndGet()
                    }
                }
            }
        } + stops.receiveAsFlow().map { at -> { handleStopWritten(at) } }
        observeJob.set(merge(*inputs.toTypedArray()).onEach { handle -> handle() }.launchIn(scope))
    }

    /**
     * Await every subscription in the core's table, in order (web's connect
     * program does the same). The un-awaited [observe] flows used to be the
     * only subscribe: one that failed was just logged, the merge cancelled
     * every other stream, and READY stayed up over a link with dead
     * notifications (core/shell review 2026-10-30 §2.1-1). Now a required one
     * that fails tears the link down and throws, so the supervisor counts a
     * failed attempt and retries; a best-effort one is logged and skipped.
     */
    private suspend fun awaitSubscriptions(device: BleTransport.DeviceHandle) {
        for (sub in De1Uuids.SUBSCRIPTIONS) {
            try {
                transport.enableNotifications(device, De1Uuids.SERVICE, UUID.fromString(sub.characteristic))
            } catch (c: CancellationException) {
                throw c // the session ended: never judge a link we no longer own
            } catch (e: Exception) {
                if (!sub.required) {
                    onStatus("DE1 ${sub.name} ${sub.short} subscribe skipped: ${e.message}")
                    continue
                }
                Log.w(TAG, "DE1 ${sub.name} ${sub.short} subscribe failed — tearing down", e)
                onStatus("DE1 ${sub.name} ${sub.short} subscribe failed — reconnecting")
                runCatching { transport.disconnect(device) }
                    .onFailure { Log.w(TAG, "Forced DE1 teardown (subscribe) failed", it) }
                throw RequiredSubscriptionException(sub.name, e)
            }
        }
    }

    /** The subscriptions the DE1's model added on this link ([onMachineModel]). Guarded by [modelLock]. */
    private var modelJob: Job? = null
    private val modelLock = Any()

    /**
     * The DE1 answered its `MachineModel` register (the identity reads after
     * READY): subscribe to what the core's table adds for [model]. On a
     * Bengle that is its own sample, `0xA013`, for the wired milk probe
     * (#853); a classic DE1 adds nothing, so nothing is sent to it.
     *
     * Additive (decaid `bengle.dart` `onConnect`, de1app `bluetooth.tcl:2398`):
     * [SUBSCRIPTIONS][De1Uuids.SUBSCRIPTIONS] stay as they are, and `0xA00D`
     * stays the shot sample. It waits until the DE1 is idle or asleep, so it
     * never shares the link with a steam or a shot. Best-effort: a failure is
     * logged and never touches the link. Once per link: the register is read
     * more than once.
     */
    fun onMachineModel(model: UInt) {
        val d = device ?: return
        val subs = De1Uuids.modelSubscriptions(model)
        if (subs.isEmpty()) return
        synchronized(modelLock) {
            if (modelJob?.isActive == true) return
            modelJob = scope.launch(currentLink()) { for (sub in subs) launch { observeForModel(d, sub) } }
        }
    }

    private fun endModelSubscriptions() = synchronized(modelLock) {
        modelJob?.cancel()
        modelJob = null
    }

    /** Enable [sub], then stream it for as long as the link lasts. */
    private suspend fun observeForModel(d: BleTransport.DeviceHandle, sub: De1Subscription) {
        val char = UUID.fromString(sub.characteristic)
        var tries = 0
        while (tries < MODEL_SUBSCRIBE_ATTEMPTS) {
            reportedStates.first { atRest(it) }
            val on = try {
                enableInLane(d, char)
            } catch (p: UrgentWriteGate.WritePreempted) {
                onStatus("DE1 ${sub.name} ${sub.short} subscribe dropped — ${p.message}")
                false
            } catch (t: TimeoutCancellationException) {
                onStatus("DE1 ${sub.name} ${sub.short} subscribe timed out")
                false
            } catch (c: CancellationException) {
                throw c // the link went, or a new one took over
            } catch (e: Exception) {
                onStatus("DE1 ${sub.name} ${sub.short} subscribe failed: ${e.message}")
                false
            }
            if (on != true) {
                // Not its turn (null: a steam began, a flash runs) is no failed try.
                if (on == false) tries++
                delay(MODEL_SUBSCRIBE_RETRY_MS)
                continue
            }
            onStatus("DE1 ${sub.name} ${sub.short} subscribed")
            // The CCCD is on, so this collection writes nothing to the link.
            transport.observe(d, De1Uuids.SERVICE, char)
                .catch { Log.w(TAG, "DE1 ${sub.name} ${sub.short} stream ended", it) }
                .collect { if (device === d) handleNotification(it) }
            return
        }
    }

    /** Idle or asleep: nothing runs that a stop could be needed for. */
    private fun atRest(state: Int?): Boolean = state == DE1_IDLE || state == DE1_SLEEP

    /**
     * One CCCD write on a link in use: an ordinary write's manners. It takes
     * its turn in [gattLane], a stop preempts it, and a firmware flash
     * neither meets it nor starts under it. Null when it isn't its turn: a
     * flash holds the link, or the DE1 is no longer at rest.
     */
    private suspend fun enableInLane(d: BleTransport.DeviceHandle, char: UUID): Boolean? {
        // Counted before the gate is checked, as writeCharacteristic does.
        nonFlashWritesInFlight.incrementAndGet()
        try {
            return UrgentWriteGate.preemptible(coroutineContext[Job], "DE1 subscribe") {
                laned {
                    if (device !== d || firmwareExclusive || !atRest(reportedState)) return@laned null
                    withTimeout(WRITE_TIMEOUT_MS) { transport.enableNotifications(d, De1Uuids.SERVICE, char) }
                    true
                }
            }
        } finally {
            nonFlashWritesInFlight.decrementAndGet()
        }
    }

    /**
     * Connect-time one-shot reads of the characteristics the DE1 answers on a
     * direct GATT read but does NOT spontaneously notify at connect: Version
     * (firmware string → `de1Firmware`), StateInfo (current machine state), and
     * ShotSettings. The web connect program seeds these the same way; without
     * them the Settings firmware row and machine-state readout stay blank even
     * though the connection is healthy and the MMR identity sweep populated.
     *
     * Version and ShotSettings are best-effort + time-boxed: a failure (or a
     * notify-only char on some firmware) just logs and the others still run.
     * **StateInfo is required.** The DE1 answers it on a direct read even while
     * asleep, so a link that can't produce it in two tries is hollow — up at
     * the GATT level, dead for data (a connect at the edge of range). Rather
     * than sit READY with no state behind it, the link is torn down and this
     * throws, so the supervisor counts a failed attempt and backs off before
     * the next ([HOLLOW_LINK_STATUS]). The web connect program applies the
     * same rule. The read bytes are fed to the core through the same seam as
     * a notification, so they decode and record identically.
     *
     * Runs inside [establish] — before READY is published, and in the session
     * coroutine, so a [disconnect] or a replacement [connect] cancels it and
     * a stale judgement can never tear down the next link (cohort review
     * 2026-10-25: report 04 P2-1, report 06 #12).
     */
    private suspend fun seedReads(device: BleTransport.DeviceHandle) {
        // The core's seed table (web reads the same one).
        val seeds = De1Uuids.SEED_READS.mapNotNull { seed ->
            val char = UUID.fromString(seed.characteristic)
            val source = De1Uuids.sourceFor(char) ?: return@mapNotNull null
            SeedSpec(Triple(char, source, seed.label), seed.label, seed.required)
        }
        runSeedReads(
            seeds,
            read = { seed -> val (char, source, label) = seed.key; seedRead(device, char, source, label) },
            onStatus = onStatus,
            teardown = {
                Log.w(TAG, "DE1 machine-state seed read failed twice — hollow link, tearing down")
                runCatching { transport.disconnect(device) }
                    .onFailure { Log.w(TAG, "Forced DE1 teardown (hollow link) failed", it) }
            },
        )
    }

    /**
     * The core's `Command.ReadState`: read StateInfo and feed it back as a
     * state report, so a stop not honoured heals a lost report. A no-op with
     * no link or while a firmware flash holds it.
     */
    suspend fun readState() {
        val d = device ?: return
        if (firmwareExclusive) return
        val link = transport.linkFor(d)
        val bytes = link.carry {
            laned {
                kotlinx.coroutines.withTimeoutOrNull(SEED_READ_TIMEOUT_MS) {
                    transport.read(d, De1Uuids.SERVICE, De1Uuids.STATE_INFO)
                }?.also(::noteState)
            }
        } ?: error("state read timed out")
        if (device != d) return
        feedState(bytes)
    }

    /** Feed a StateInfo read to the core, as its notification would be. */
    private fun feedState(bytes: ByteArray) {
        val tMs = SystemClock.elapsedRealtime()
        lastInboundMs = tMs
        recorder.recordInbound(NotificationSource.DE1_STATE, bytes, tMs)
        onCoreOutput(bridge.onNotification(NotificationSource.DE1_STATE, bytes, tMs.toULong()))
    }

    /** One time-boxed seed read, fed to the core on success. */
    private suspend fun seedRead(
        device: BleTransport.DeviceHandle,
        char: UUID,
        source: NotificationSource,
        label: String,
    ): Result<Unit> = try {
        val bytes = laned {
            kotlinx.coroutines.withTimeoutOrNull(SEED_READ_TIMEOUT_MS) {
                transport.read(device, De1Uuids.SERVICE, char)
            }?.also { if (char == De1Uuids.STATE_INFO) noteState(it) }
        } ?: error("read timed out")
        val tMs = SystemClock.elapsedRealtime()
        recorder.recordInbound(source, bytes, tMs)
        val json = bridge.onNotification(source, bytes, tMs.toULong())
        onCoreOutput(json)
        onStatus("DE1 $label read ✓")
        Result.success(Unit)
    } catch (c: CancellationException) {
        // The session ended (disconnect / replacement connect): never judge
        // a link we no longer own.
        throw c
    } catch (e: Exception) {
        Result.failure(e)
    }

    // ---- Core integration -------------------------------------------------

    /**
     * The FFI/BLE seam: raw GATT bytes -> [CremaBridge] -> JSON `CoreOutput`
     * -> UI.
     */
    private fun handleNotification(notification: BleTransport.Notification) {
        if (notification.link.ended) return // it waited here while its link went
        // The core's characteristic → source map (web uses the same one).
        val source = De1Uuids.sourceFor(notification.characteristic) ?: run {
            Log.w(TAG, "Notification from unmapped characteristic ${notification.characteristic}")
            return
        }
        // The timestamp was stamped at delivery inside the transport; the same
        // value goes to the recorder and the core, so a replayed capture
        // decodes identically to the live session.
        val tMs = notification.atMs
        // Liveness heartbeat: any inbound traffic proves the link is alive, so
        // the passive [livenessLoop] holds off its active probe read (#65).
        lastInboundMs = tMs
        if (source == NotificationSource.DE1_STATE) noteState(notification.data)
        recorder.recordInbound(source, notification.data, tMs)
        feedCore(notification.data, "DE1 ${source.name}", "notification") {
            bridge.onNotification(source, notification.data, tMs.toULong())
        }
    }

    /** The DE1 acknowledged a Stop at [atMs] (`CremaCore::stop_written`). */
    private fun handleStopWritten(atMs: Long) {
        feedCore(ByteArray(0), "DE1 stop", "ack") { bridge.stopWritten(atMs.toULong()) }
    }

    /**
     * Run one core [call] on [bytes] and forward its `CoreOutput` JSON. The FFI
     * call can throw — a UniFFI-rethrown Rust panic from anywhere in the core
     * would otherwise escape this flow collector uncaught and crash the process.
     * Catch it, log the offending bytes ([what] names the stream, [item] the kind
     * of input; the Rust panic hook has already written file:line to the
     * diagnostics log), and drop just this one input so the stream survives a
     * single bad packet. Notifications and synthesized profile acks share it.
     */
    private inline fun feedCore(bytes: ByteArray, what: String, item: String, call: () -> String) {
        // Guard decode AND the onCoreOutput forward together: a failure in either
        // skips only THIS input — feedCore returns normally, so the onEach
        // collector continues with the NEXT packet. It is not a permanent stop.
        runCatching {
            onCoreOutput(call())
        }.onFailure {
            Log.e(TAG, "$what failed — skipping this $item (${Hex.encode(bytes)})", it)
            onStatus("$what error — skipped (see diagnostics)")
        }
    }

    // ---- Machine control (AND5) -------------------------------------------

    // ---- Firmware flash I/O ---------------------------------------------------
    // The flash driver (`coffee.crema.firmware.FirmwareFlashDriver`) performs the
    // core's FlashActions through these. Unlike [writeCharacteristic] they throw,
    // because the core's state machine must see every failure.

    /**
     * While a firmware flash holds the link, every write except the flash's own
     * ([firmwareWrite]) is dropped — a stray 4-byte MMR write interleaved with
     * the 16-byte firmware chunks on the same characteristic would corrupt the
     * flash (decaid `firmware_mmr_gate.dart`, Decenza `de1device.cpp:2091-2124`).
     * The core drops its own commands too; this catches every shell-side writer
     * (keep-awake poke, sweeps, profile sync) as well.
     */
    @Volatile
    var firmwareExclusive: Boolean = false

    /** The A009 collection for a flash ([firmwareSubscribeFwMap]). */
    private var fwMap: FwMapSubscription? = null

    /** Ordinary (non-flash) DE1 writes in flight — a flash waits for zero. */
    private val nonFlashWritesInFlight = java.util.concurrent.atomic.AtomicInteger(0)

    /**
     * Every non-urgent DE1 read and write takes its turn here, FIFO, so this
     * manager knows when an operation reaches the GATT link: Nordic's own
     * queue has nothing of ours ahead of it then. A write's guard
     * (`beforeWrite`, e.g. an idle-only steam-timeout packet, #847) is asked
     * at that turn, not before a slow read ahead of it (#1095). Urgent
     * writes (a stop) skip the lane, as they skip everything else.
     */
    private val gattLane = kotlinx.coroutines.sync.Mutex()

    private suspend fun <T> laned(block: suspend () -> T): T = gattLane.withLock {
        // Its link may have ended while it waited.
        currentCoroutineContext()[BleLink]?.checkUp()
        block()
    }

    /**
     * The state byte of the DE1's last StateInfo on this link, read or
     * notified, recorded as it arrives (a read: before it leaves [gattLane]).
     * The core hears it a moment later, on the core lane; an idle-only write
     * at the head of the lane checks this too, so it never takes a Steam
     * still on its way to the core as Idle (#1102). Null until one arrives.
     */
    private var reportedState: Int?
        get() = reportedStates.value
        set(value) { reportedStates.value = value }
    private val reportedStates = MutableStateFlow<Int?>(null)

    /**
     * [reportedState], read-only: the freshest state this link heard, ahead
     * of the core. An MQTT wake or sleep checks it once more as its write
     * leaves the queue (#827).
     */
    val latestStateByte: Int? get() = reportedStates.value

    /** The [WATCHED_INPUTS] the core has handled, as [BleTransport.delivered] counts them. */
    private val handledInputs = java.util.concurrent.atomic.AtomicLong()

    private fun deliveredInputs(device: BleTransport.DeviceHandle): Long =
        WATCHED_INPUTS.sumOf { transport.delivered(device, it) }

    /**
     * A report of the DE1's state or its settings has arrived and the core
     * hasn't handled it yet: the DE1 may be busy, or hold another water limit.
     * The water after a shot asks as its write leaves the queue (#864).
     */
    val stateBehind: Boolean
        get() = device?.let { deliveredInputs(it) != handledInputs.get() } ?: false

    private fun noteState(bytes: ByteArray) {
        bytes.firstOrNull()?.let { reportedState = it.toInt() and 0xFF }
    }

    /**
     * Wait (at most [timeoutMs]) for ordinary writes that passed the gate
     * before it closed to finish — decaid's firmware gate waits for active MMR
     * operations to drain before taking the lock (`firmware_mmr_gate.dart:44-54`).
     * Returns whether the link went quiet.
     */
    suspend fun awaitNonFlashWritesDrained(timeoutMs: Long): Boolean {
        val deadline = SystemClock.elapsedRealtime() + timeoutMs
        while (nonFlashWritesInFlight.get() > 0) {
            if (SystemClock.elapsedRealtime() >= deadline) return false
            delay(20)
        }
        return true
    }

    /**
     * One flash write, with response, a single bounded attempt (audit M2: no
     * reference app retries a chunk, and a timed-out Nordic write can still be
     * on the air); throws.
     */
    suspend fun firmwareWrite(target: WriteTarget, bytes: ByteArray) {
        val d = device ?: error("DE1 not connected")
        withTimeout(WRITE_TIMEOUT_MS) {
            transport.write(d, De1Uuids.SERVICE, De1Uuids.forWriteTarget(target), bytes)
        }
        // A flash ACK proves the link is alive; keep the liveness probe quiet
        // (its StateInfo read would only add traffic mid-upload).
        lastInboundMs = SystemClock.elapsedRealtime()
    }

    /** A fresh GATT read of A009 (decaid's erase / verify poll). */
    suspend fun firmwareReadFwMap(): ByteArray {
        val d = device ?: error("DE1 not connected")
        val bytes = withTimeout(FW_MAP_READ_TIMEOUT_MS) {
            transport.read(d, De1Uuids.SERVICE, De1Uuids.FW_MAP_REQUEST)
        }
        lastInboundMs = SystemClock.elapsedRealtime()
        return bytes
    }

    /**
     * (Re-)enable A009 notifications and deliver each frame to [onFrame]. Called
     * before erase and again right before verify — de1app re-enables it there
     * (`de1_comms.tcl:1095`) because the upload burst can drop the CCCD.
     */
    suspend fun firmwareSubscribeFwMap(onFrame: (ByteArray) -> Unit) {
        val d = device ?: error("DE1 not connected")
        val link = transport.linkFor(d)
        link.checkUp() // an ended link's flash step leaves the subscription there is
        val sub = fwMap?.takeIf { it.link === link } ?: run {
            fwMap?.cancel()
            FwMapSubscription(
                link = link,
                scope = scope,
                observe = { transport.observe(d, De1Uuids.SERVICE, De1Uuids.FW_MAP_REQUEST).map { it.data } },
                rearm = { transport.rearmNotifications(d, De1Uuids.SERVICE, De1Uuids.FW_MAP_REQUEST) },
            ).also { fwMap = it }
        }
        sub.subscribe(onFrame)
    }

    /** Stop delivering A009 frames (the flash ended). */
    fun firmwareUnsubscribeFwMap() {
        fwMap?.cancel()
        fwMap = null
    }

    /**
     * Write a core-issued `Command.WriteCharacteristic` to the DE1: map the
     * [target] to its GATT characteristic and write [bytes].
     *
     * The DE1 emits NO notification on a `HeaderWrite` / `FrameWrite` (it only
     * ACKs the ATT write), so after a successful [WriteTarget.De1ProfileHeader]
     * or [WriteTarget.De1ProfileFrame] write we synthesize a `De1HeaderAck` /
     * `De1FrameAck` by feeding the just-written bytes back into the core — that
     * is what advances the core's profile-upload state machine
     * ([profileWriteAckSource]). A failed write throws before the ack, so the
     * core fails the upload (cohort review 02 P0-2). Mirrors the web shell's
     * `profileWriteAck`.
     *
     * Returns `true` once written, `false` when skipped (no link, firmware
     * lock, or a setting write's place says so: [SettingWriteOrder]); a failed, timed-out or preempted write throws
     * [De1WriteFailedException] or the transport's exception.
     *
     * The write is for the link it was submitted on ([BleLink]). Once that
     * ends, waiting for its turn or its retry, it throws [LinkEndedException].
     */
    suspend fun writeCharacteristic(
        target: WriteTarget,
        bytes: ByteArray,
        /** The stop-write preemption lane (issue #15): an urgent write first
         *  cancels every registered non-critical in-flight write — Nordic's
         *  GATT mutex is process-GLOBAL, so a wedged poke or a scale op
         *  would otherwise make the shot-stop wait — and itself skips
         *  registration so stops never preempt stops. */
        urgent: Boolean = false,
        /** Asked after a successful profile header / frame write: the core's
         *  number for the upload it belongs to, or null once a newer upload
         *  superseded it (cohort review 2026-10-28, #2 N2). The synthesized
         *  ack names that upload, so the core drops it if a newer upload was
         *  armed in between (round-2 verification V1 P3-1). */
        ackUploadId: () -> UInt? = { null },
        /** Only for a durably claimed scheduled wake: recheck at transport
         * entry after the preemptible child starts, and never retry it. */
        beforeWrite: (() -> Boolean)? = null,
        /** A setting write's place: skipped at its turn on the link once a
         *  newer write of that setting was delivered, or its link is gone
         *  (#1143, #848). */
        order: SettingWriteOrder.Place? = null,
    ): Boolean {
        // Count the write BEFORE checking the gate (audit r2 LOW 3): a write
        // that passes the check is then always visible to the flash's drain,
        // which runs after the gate closes.
        nonFlashWritesInFlight.incrementAndGet()
        if (firmwareExclusive) {
            nonFlashWritesInFlight.decrementAndGet()
            onStatus("DE1 $target write skipped — firmware update in progress")
            order?.refused()
            return false
        }
        val d = device ?: run {
            nonFlashWritesInFlight.decrementAndGet()
            onStatus("Write ignored — DE1 not connected")
            order?.refused()
            return false
        }
        var sent = true
        val link = transport.linkFor(d)
        try {
            link.carry { asDe1WriteFailure(
                "$target write",
                onTimeout = { onWriteFailure(d, link) },
                // Dropped, not failed: deliberately NOT re-queued (see
                // UrgentWriteGate's header) — say so where a field report
                // can see it. Only this write was cancelled; the batch goes on.
                onPreempted = { reason -> onStatus("DE1 $target write dropped — $reason") },
            ) {
                if (urgent) {
                    val dropped = UrgentWriteGate.preempt("an urgent DE1 $target write")
                    if (dropped.isNotEmpty()) {
                        // Field-log visibility: exactly which writes the stop
                        // sacrificed (each dropped write logs its own side too).
                        onStatus("Urgent $target write preempted: ${dropped.joinToString(", ")}")
                    }
                    writeWithOneRetry(d, link, target, bytes, stopsWritten = stopsWritten)
                } else {
                    UrgentWriteGate.preemptible(coroutineContext[Job], "DE1 $target write") {
                        if (beforeWrite != null) {
                            // The owner could have changed while this coroutine
                            // was queued. Keep the exact handle and no retry;
                            // asked at the write's turn on the link.
                            laned {
                                val notIdle = target == WriteTarget.De1ShotSettingsWhenIdle && reportedState != DE1_IDLE
                                val drop = order?.drop()
                                if (drop != null) {
                                    onStatus("DE1 $target write skipped — ${drop.why}")
                                    sent = false
                                } else if (device !== d || firmwareExclusive || notIdle || !runCatching { beforeWrite() }.getOrDefault(false)) {
                                    // The caller's own guard may not have been
                                    // asked: say that nothing went (#1095).
                                    order?.refused()
                                    sent = false
                                } else {
                                    recordingDelivery(order) {
                                        withTimeout(WRITE_TIMEOUT_MS) { transport.write(d, De1Uuids.SERVICE, De1Uuids.forWriteTarget(target), bytes) }
                                    }
                                }
                            }
                        } else {
                            sent = writeWithOneRetry(d, link, target, bytes, inLane = true, order = order)
                        }
                    }
                }
            } }
            if (!sent) return false
            consecutiveWriteFailures = 0
        } catch (e: De1WriteFailedException) {
            throw e // already counted (timeout) or not a failure (preempted)
        } catch (c: CancellationException) {
            throw c // the caller's scope is going away — never swallow
        } catch (e: LinkEndedException) {
            if (!e.mayHaveArrived) order?.refused()
            throw e
        } catch (e: Exception) {
            onWriteFailure(d, link)
            throw e
        } finally {
            nonFlashWritesInFlight.decrementAndGet()
        }
        profileWriteAckSource(target)?.let { source ->
            ackUploadId()?.let { uploadId ->
                val tMs = SystemClock.elapsedRealtime().toULong()
                feedCore(bytes, "DE1 $target ACK", "ack") { bridge.onProfileWriteAck(source, bytes, tMs, uploadId) }
            }
        }
        return true
    }

    /**
     * Best-effort connection-priority hint for the DE1 link — HIGH during a
     * shot (tighter connection interval → steadier ShotSample cadence and a
     * lower-latency stop-at-weight write) and during a firmware transfer (its
     * one-write-at-a-time pace is set by the interval), BALANCED otherwise. Decenza runs
     * its DE1 link at HIGH for the same reason; the shot-window gating (and
     * leaving the scale at BALANCED) avoids the dual-HIGH radio starvation it
     * had to add a backoff latch for (#1093/#1176). No-op when disconnected;
     * a refused request is logged by the transport and changes nothing.
     */
    fun setConnectionPriority(high: Boolean) {
        val d = device ?: return
        // Android may take seconds to answer, and holds the DE1 meanwhile: a stop
        // cuts it short, like a write.
        scope.launch(transport.currentLink(d)) {
            UrgentWriteGate.preemptible(coroutineContext[Job], "DE1 connection priority") { transport.requestConnectionPriority(d, high) }
        }
    }

    /**
     * Consecutive [writeCharacteristic] failures — the keep-awake poke (60 s)
     * and any user-action write feed this; on [MAX_CONSECUTIVE_WRITE_FAILURES]
     * the link is presumed dead and torn down at the TRANSPORT level (not
     * [disconnect], the user path): the state flow drops, the reconnect
     * supervisor sees a non-user drop, and its ladder takes over. Mirrors
     * Decenza's write-retry-exhaustion → `de1LinkFault` and reaprime's
     * consecutive-op-timeout teardown.
     */
    @Volatile // writes complete on any caller thread
    private var consecutiveWriteFailures = 0

    private suspend fun onWriteFailure(d: BleTransport.DeviceHandle, link: BleLink) {
        if (link.ended) return // it says nothing of the DE1's link now
        consecutiveWriteFailures++
        if (consecutiveWriteFailures < MAX_CONSECUTIVE_WRITE_FAILURES) return
        consecutiveWriteFailures = 0
        Log.w(TAG, "DE1 link unresponsive ($MAX_CONSECUTIVE_WRITE_FAILURES consecutive write failures) — forcing teardown")
        onStatus("DE1 link unresponsive — reconnecting…")
        runCatching { withContext(link) { transport.disconnect(d) } }
            .onFailure { Log.w(TAG, "Forced DE1 teardown failed", it) }
    }

    // ---- Liveness (geota/crema#65) ----------------------------------------

    private fun startLivenessLoop(device: BleTransport.DeviceHandle) {
        livenessJob?.cancel()
        lastInboundMs = SystemClock.elapsedRealtime()
        livenessJob = scope.launch(transport.currentLink(device)) { livenessLoop(device) }
    }

    private fun stopLivenessLoop() {
        livenessJob?.cancel()
        livenessJob = null
    }

    /**
     * Passive dead-link detection for the idle screensaver (geota/crema#65).
     *
     * The keep-awake WRITE that feeds [onWriteFailure] is deliberately suppressed
     * on the screensaver (it would wake the machine) — which also disabled the
     * only other silent-drop detector there, so a DE1 that power-cycled under us
     * (a power outage, the reported case) went unnoticed and never reconnected.
     *
     * This loop closes that gap WITHOUT waking the machine: once a second it runs
     * one [De1LivenessCheck] (quiet for 5 s → a passive StateInfo read; two failed
     * reads in a row → dead). On a dead link it tears the link down at the
     * transport level; the [reconnectingSession] supervisor then rescans and
     * reconnects. The check is paused while a firmware flash holds the link
     * ([firmwareExclusive]), as on the web.
     */
    private suspend fun livenessLoop(device: BleTransport.DeviceHandle) {
        val check = De1LivenessCheck(
            now = SystemClock::elapsedRealtime,
            lastInboundMs = { lastInboundMs },
            paused = { firmwareExclusive },
            // The probe's reply is a state report like any other: it heals one
            // lost while a stop is owed.
            probe = { feedState(laned { transport.read(device, De1Uuids.SERVICE, De1Uuids.STATE_INFO).also(::noteState) }) },
        )
        while (true) {
            delay(De1LivenessCheck.CHECK_INTERVAL_MS)
            when (check.check()) {
                De1LivenessCheck.Verdict.PROBE_FAILED -> Log.w(
                    TAG,
                    "DE1 liveness probe failed (${check.failures}/${De1LivenessCheck.MAX_FAILURES}) " +
                        "after ${check.quietMs}ms quiet",
                )
                De1LivenessCheck.Verdict.DEAD -> {
                    Log.w(TAG, "DE1 liveness: ${De1LivenessCheck.MAX_FAILURES} probes failed after ${check.quietMs}ms quiet")
                    onStatus("DE1 link went quiet — reconnecting…")
                    runCatching { transport.disconnect(device) }
                        .onFailure { Log.w(TAG, "Forced DE1 teardown (liveness) failed", it) }
                    return
                }
                else -> Unit
            }
        }
    }

    /**
     * One GATT write with a single spaced retry, each attempt bounded — a hang
     * counts as a failure (a dead link doesn't always deliver a disconnect
     * event; reaprime observed writes hanging forever after a DE1 power
     * outage). de1app double-sends DE1 command writes and Decenza retries up
     * to 10 × 500 ms; one retry covers the common transient without the full
     * ladder — a second failure surfaces to the caller AND the dead-link
     * counter. Safe to repeat: MMR writes and profile header / frame writes
     * are idempotent (same bytes to the same target).
     *
     * A state request that TIMED OUT is not retried ([retryOnTimeout] false,
     * see [retriesAfterTimeout]): it may still land, and a copy sent 500 ms
     * later can arrive after a newer request — a late Idle stops the shot
     * that just started (cohort review 02 P2-2). A state write that failed
     * outright is retried as before.
     *
     * A setting write, or its retry, is skipped once a newer write of that
     * setting was delivered ([SettingWriteOrder]): it would put the old
     * setting back, and the core would go on showing the new one (#848,
     * #1143): returns false, true once written.
     */
    private suspend fun writeWithOneRetry(
        d: BleTransport.DeviceHandle,
        link: BleLink,
        target: WriteTarget,
        bytes: ByteArray,
        /** A non-urgent write: each attempt takes its turn in [gattLane]. */
        inLane: Boolean = false,
        order: SettingWriteOrder.Place? = null,
        /** A Stop: where its acknowledgement goes. */
        stopsWritten: Channel<Long>? = null,
    ): Boolean {
        val characteristic = De1Uuids.forWriteTarget(target)
        suspend fun write() = withTimeout(WRITE_TIMEOUT_MS) {
            if (stopsWritten == null) {
                transport.write(d, De1Uuids.SERVICE, characteristic, bytes)
            } else {
                // Nothing may suspend before the write: another operation
                // could take the link that the preemption freed.
                transport.writeStamped(d, De1Uuids.SERVICE, characteristic, bytes)?.let(stopsWritten::trySend)
            }
        }
        // In the lane, so no other write goes between the answer and the write,
        // or between the delivery and its record.
        suspend fun writeInOrder(): SettingWriteOrder.Drop? = laned {
            order?.drop().also { if (it == null) recordingDelivery(order) { write() } }
        }
        val first = try {
            if (inLane) {
                val drop = writeInOrder() ?: return true
                onStatus("DE1 $target write skipped — ${drop.why}")
                return false
            }
            write()
            return true
        } catch (t: TimeoutCancellationException) {
            if (!retriesAfterTimeout(target)) throw t
            t
        } catch (c: CancellationException) {
            throw c
        } catch (e: LinkEndedException) {
            throw e
        } catch (e: Exception) {
            e
        }
        Log.i(TAG, "DE1 write failed (${first.message}) — one retry in ${WRITE_RETRY_DELAY_MS}ms")
        // However the first try failed, the DE1 may have it.
        return link.whileUp(mayHaveArrived = true) {
            delay(WRITE_RETRY_DELAY_MS)
            // A firmware flash may have taken the link meanwhile (audit M1).
            if (firmwareExclusive) throw IllegalStateException("firmware update in progress — retry dropped")
            if (!inLane) {
                write()
                return@whileUp true
            }
            val drop = writeInOrder() ?: return@whileUp true
            onStatus("DE1 $target retry dropped — ${drop.why}")
            false
        }
    }

    /** Run [write] and record its delivery in [order]. One that timed out may
     *  have landed, so it counts too; one that failed outright doesn't. */
    private suspend fun recordingDelivery(order: SettingWriteOrder.Place?, write: suspend () -> Unit) {
        try {
            write()
        } catch (t: TimeoutCancellationException) {
            order?.delivered()
            throw t
        }
        order?.delivered()
    }

    companion object {
        /** What [stateBehind] waits for. */
        private val WATCHED_INPUTS = listOf(De1Uuids.STATE_INFO, De1Uuids.SHOT_SETTINGS)

        private const val TAG = "De1BleManager"

        /** StateInfo's Idle state byte. */
        private const val DE1_IDLE = 0x02

        /** StateInfo's Sleep (the core's `MachineState::Sleep`). */
        private const val DE1_SLEEP = 0x00

        /** Ceiling on one GATT write before it counts as a dead-link signal —
         *  Decenza uses the same 5 s write timeout. */
        private const val WRITE_TIMEOUT_MS = 5_000L

        /** Consecutive write failures before the link is presumed dead and
         *  torn down for the reconnect supervisor (reaprime uses 3). */
        private const val MAX_CONSECUTIVE_WRITE_FAILURES = 3

        /** Bound on one A009 poll read (decaid `_firmwareMapPollReadTimeout`). */
        private const val FW_MAP_READ_TIMEOUT_MS = 2_000L

        /** Spacing before the single write retry (Decenza's retry delay). */
        private const val WRITE_RETRY_DELAY_MS = 500L

        /** How long to wait for the DE1 to re-advertise before a reconnect
         *  attempt gives up and lets the supervisor back off + rescan (#65).
         *  Short enough to retry briskly, long enough to catch a machine still
         *  booting after a power outage across a couple of advertise cycles. */
        private const val RECONNECT_SCAN_TIMEOUT_MS = 12_000L

        /** Tries at a model's own subscription on one link ([onMachineModel]),
         *  and the wait between them: a stop may drop one. */
        private const val MODEL_SUBSCRIBE_ATTEMPTS = 3
        private const val MODEL_SUBSCRIBE_RETRY_MS = 5_000L

        /** One connect-time seed read's ceiling. */
        private const val SEED_READ_TIMEOUT_MS = 3_000L

        /** Every Nth consecutive advertisement miss falls back to one direct
         *  connect (see [establish]). */
        private const val DIRECT_FALLBACK_EVERY_N_MISSES = 3

        /** The reconnect-timeline device key — matches the supervisor label. */
        const val TIMELINE_DEVICE = "DE1"

        // The liveness numbers live with the rule: see [De1LivenessCheck].


        /**
         * Whether a scanned advertisement name identifies a DE1. The DE1
         * advertises a name starting "DE1"; some units advertise "BENGLE". This
         * mirrors the legacy de1app discovery rule in `bluetooth.tcl`
         * (`de1_ble_handler`). The shared [BleScanner] stays device-agnostic, so
         * this — the "is this a DE1" rule — lives with the DE1 manager.
         */
        fun isDe1Name(name: String): Boolean {
            val upper = name.uppercase()
            return upper.startsWith(De1Uuids.ADVERTISED_NAME_PREFIX) ||
                upper.startsWith("BENGLE")
        }
    }
}

/**
 * The A009 collection behind a firmware flash. The first [subscribe] starts
 * collecting (which enables the CCCD); every later one keeps that collection
 * and re-arms the CCCD with an explicit disable + enable ([rearm]), because a
 * second collection would not write it (Nordic skips an enable it believes is
 * already on) and cancelling one never disables it (audit r2 LOW 4). Frames go
 * to the latest callback.
 */
internal class FwMapSubscription(
    val link: BleLink,
    private val scope: CoroutineScope,
    private val observe: () -> kotlinx.coroutines.flow.Flow<ByteArray>,
    private val rearm: suspend () -> Unit,
) {
    @Volatile
    private var onFrame: (ByteArray) -> Unit = {}
    private var job: Job? = null

    suspend fun subscribe(callback: (ByteArray) -> Unit) {
        onFrame = callback
        if (job?.isActive == true) {
            rearm()
        } else {
            job = observe().onEach { onFrame(it) }.launchIn(scope)
        }
    }

    fun cancel() {
        job?.cancel()
        job = null
    }
}

/**
 * A DE1 write that did not happen: it timed out, or a stop preempted it. An
 * [java.io.IOException], not a cancellation, so the caller's write batch logs
 * it and carries on (cohort review 2026-10-28, Android P2-1) — a
 * `TimeoutCancellationException` escaping as a cancellation used to end the
 * batch silently, dropping every later write and the stop's failure line.
 */
class De1WriteFailedException(message: String, cause: Throwable) :
    java.io.IOException(message, cause)

/**
 * Run one DE1 write ([block]) and turn the write's own timeout or preemption
 * into [De1WriteFailedException] — never into a cancellation of the caller,
 * whose batch goes on with its next write (cohort review 2026-10-28, Android
 * P2-1 / #6 #4). [onTimeout] runs for a timeout (the dead-link counter),
 * [onPreempted] for a stop that dropped this write. A cancellation of the
 * caller itself still propagates. Top-level for JUnit.
 */
internal suspend fun <T> asDe1WriteFailure(
    label: String,
    onTimeout: suspend () -> Unit,
    onPreempted: (reason: String) -> Unit,
    block: suspend () -> T,
): T = try {
    block()
} catch (t: TimeoutCancellationException) {
    onTimeout()
    throw De1WriteFailedException("$label timed out", t)
} catch (c: CancellationException) {
    if (c is UrgentWriteGate.WritePreempted && currentCoroutineContext().isActive) {
        val reason = c.message ?: "preempted"
        onPreempted(reason)
        throw De1WriteFailedException("$label dropped — $reason", c)
    }
    throw c
}

/**
 * The ack the shell synthesises after a SUCCESSFUL profile write, or null:
 * the header confirms as `De1HeaderAck`, every frame as `De1FrameAck`. The
 * core requires the header ack before any frame counts, so a header write
 * that failed fails the upload (cohort review 02 P0-2). Pure, for JUnit.
 */
internal fun profileWriteAckSource(target: WriteTarget): NotificationSource? = when (target) {
    WriteTarget.De1ProfileHeader -> NotificationSource.DE1_HEADER_ACK
    WriteTarget.De1ProfileFrame -> NotificationSource.DE1_FRAME_ACK
    else -> null
}

/**
 * Whether a write that timed out gets the one spaced retry. Not a state
 * request: a timed-out request may still land, and its copy could arrive
 * after a newer request (cohort review 02 P2-2; reaprime awaits each write in
 * sequence, de1app runs one FIFO). Pure, for JUnit.
 */
internal fun retriesAfterTimeout(target: WriteTarget): Boolean =
    target != WriteTarget.De1RequestedState
