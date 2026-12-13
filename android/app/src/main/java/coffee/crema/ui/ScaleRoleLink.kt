package coffee.crema.ui

import android.os.SystemClock
import coffee.crema.ble.BleScanner
import coffee.crema.ble.BleTransport
import coffee.crema.ble.KickAction
import coffee.crema.ble.KickDebouncer
import coffee.crema.ble.ReconnectKicker
import coffee.crema.ble.ReconnectPhase
import coffee.crema.ble.ReconnectTimelineRecorder
import coffee.crema.ble.ReconnectTrigger
import coffee.crema.ble.ScaleBleManager
import coffee.crema.ble.ScaleSlot
import coffee.crema.ble.planKick
import coffee.crema.ble.showsReconnecting
import coffee.crema.ble.toLinkState
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

/**
 * One scale role's link (#665): the cup scale under the cup, or the dose
 * scale beside the grinder. The same class for both, so a fix to one is a
 * fix to the other (they used to be two copies, ConnectionController's cup
 * scale and DoseScaleConnection, that had drifted apart). Main thread.
 *
 * It owns everything around the role's [ScaleBleManager]: the remembered
 * scale (auto-reconnect while remembered, remembered on its first READY),
 * the connect on launch and on a kick ([planKick]), the role-filtered name
 * scan, the heartbeat, and the firmware-flash hold ([ScaleFlashPause]). One
 * scale holds one role: each role passes over the other's scale.
 *
 * The connect itself waits for the radio ([coffee.crema.ble.LinkScheduler]):
 * a remembered scale connects once it is seen advertising, so the scan here
 * is only a fallback for a scale the transport can't reach by address (or
 * whose name was never saved). It stays registered until the scale shows up
 * or the role is dropped.
 *
 * On a remote the hub owns the scales: the cup scale follows the hub's roster
 * ([RemotePolicy.FOLLOW_HUB]), and the dose scale has no link at all
 * ([RemotePolicy.NO_LINK]).
 */
internal class ScaleRoleLink(
    private val scope: CoroutineScope,
    /** The core lane: the heartbeat's bridge call runs there. */
    private val coreDispatcher: CoroutineDispatcher,
    private val manager: ScaleBleManager,
    private val bleScanner: BleScanner,
    private val transport: BleTransport,
    /** The other role's scale (connected or remembered): never this role's. */
    private val otherRoleAddresses: () -> List<String?>,
    /** The scale's heartbeat cadence, ms, from its capabilities; null = none. */
    private val heartbeatIntervalMs: () -> Long?,
    /** One keep-alive through the core (on [coreDispatcher]). */
    private val sendHeartbeat: () -> Unit,
    private val appendLog: (String) -> Unit,
    /** Persist the remembered scale (reads [state] back). */
    private val persistPrefs: () -> Unit,
    private val remotePolicy: RemotePolicy,
    /** This device is a remote now (the proxy role). */
    private val isRemote: () -> Boolean = { false },
    private val timeline: ReconnectTimelineRecorder? = null,
    private val nowMs: () -> Long = SystemClock::elapsedRealtime,
    /** A scale was just remembered for this role (on its first READY). */
    private val onRemembered: (address: String) -> Unit = {},
    /** The link was dropped on purpose: clear the role's UI slice. */
    private val onSessionClosed: () -> Unit = {},
    /** The link state changed (a hub re-pushes its roster). */
    private val onLinkChanged: () -> Unit = {},
    /** Every [state] change, as it happens. */
    private val onStateChanged: (State) -> Unit = {},
) {
    enum class RemotePolicy { FOLLOW_HUB, NO_LINK }

    /** The role's link, as the UI and prefs read it. */
    data class State(
        val link: ScaleBleManager.State = ScaleBleManager.State.IDLE,
        /** Remembered scale: non-null ⟺ it reconnects by itself. */
        val rememberedAddress: String? = null,
        val rememberedName: String? = null,
        val reconnecting: Boolean = false,
    )

    private val _state = MutableStateFlow(State())
    val state: StateFlow<State> = _state.asStateFlow()

    private fun update(transform: (State) -> State) {
        _state.update(transform)
        onStateChanged(_state.value)
    }

    private val slot: ScaleSlot = manager.slot

    /** What the log lines, the scan want and the timeline call this role. */
    private val label: String = slot.timelineDevice

    /** The other role, as the log names it. */
    private val otherRole: String = if (slot == ScaleSlot.CUP) "dose" else "brew"

    private var heartbeatJob: Job? = null

    /** Set by [setRemoteRole] as a remote role starts (before the proxy
     *  role reads it), for a [RemotePolicy.NO_LINK] role. */
    private var remoteRole = false

    private fun remote(): Boolean = remoteRole || isRemote()

    /** No link at all here now. */
    private fun linkBarred(): Boolean = remote() && remotePolicy == RemotePolicy.NO_LINK

    private var scanGeneration = 0L

    /** When the scan want was registered, for [planKick]'s scan-age rule. */
    private var scanSinceMs: Long? = null

    /** The name the last scan matched: the fallback when the link has none. */
    private var scannedName: String? = null

    private val kickDebouncer = KickDebouncer(nowMs)

    /** Scale Bluetooth stands down while a DE1 firmware flash runs (Decenza 270b89df). */
    private val flashPause = ScaleFlashPause(
        object : ScaleFlashPause.Port {
            override fun scaleWanted(): Boolean {
                if (manager.isUserDisconnected || linkBarred()) return false
                val s = manager.state.value
                return _state.value.rememberedAddress != null ||
                    (s != ScaleBleManager.State.IDLE && s != ScaleBleManager.State.DISCONNECTED) ||
                    manager.reconnectPhase != ReconnectKicker.Phase.IDLE
            }

            override fun standDown() {
                cancelScan()
                manager.heldForFirmwareFlash = true
                val s = manager.state.value
                if (s == ScaleBleManager.State.IDLE || s == ScaleBleManager.State.DISCONNECTED) {
                    // No link to drop; a scan want (state SCANNING) is cancelled above.
                    if (manager.reconnectPhase == ReconnectKicker.Phase.IDLE) return
                }
                manager.disconnect()
                update { it.copy(link = ScaleBleManager.State.DISCONNECTED) }
                onSessionClosed()
            }

            override fun bringBack() {
                if (_state.value.rememberedAddress != null) directOrScan() else if (remote()) connectRemote()
            }

            override fun log(line: String) = appendLog(line)
        },
        label = label,
    )

    fun start() {
        scope.launch {
            combine(manager.state, manager.reconnectPhaseFlow) { link, phase -> link to phase }.collect { (link, phase) ->
                if (link != ScaleBleManager.State.SCANNING) scanSinceMs = null
                val reconnecting = showsReconnecting(_state.value.rememberedAddress != null, manager.isUserDisconnected, phase, link.toLinkState())
                update { it.copy(reconnecting = reconnecting) }
            }
        }
        scope.launch {
            manager.state.collect { link ->
                // Guarded (review #36): a throw inside a StateFlow collector
                // cancels it for good.
                runCatching {
                    update { it.copy(link = link) }
                    // Capability-driven keep-alive: some scales need a periodic
                    // heartbeat write (the Decent's LCD, the Acaia).
                    updateHeartbeat(link == ScaleBleManager.State.READY)
                    // Connecting auto-remembers the scale: its Auto-connect turns ON.
                    if (link == ScaleBleManager.State.READY) remember()
                    onLinkChanged()
                }.onFailure { appendLog("$label state handling failed: ${it.message}") }
            }
        }
    }

    /** Remember the READY scale for this role (a local device only). */
    fun remember() {
        if (remote() || manager.state.value != ScaleBleManager.State.READY) return
        val addr = manager.connectedAddress ?: return
        manager.autoReconnectEnabled = true
        // The link's name, else the scan's, else the one remembered: a
        // remembered name keeps the next connect by address, not a scan.
        val name = manager.connectedName ?: scannedName ?: _state.value.rememberedName
        val st = _state.value
        if (st.rememberedAddress != addr || st.rememberedName != name) {
            val newDevice = st.rememberedAddress != addr
            update { it.copy(rememberedAddress = addr, rememberedName = name) }
            persistPrefs()
            if (newDevice) onRemembered(addr)
        }
    }

    private fun isOtherRole(address: String): Boolean =
        otherRoleAddresses().any { it?.equals(address, ignoreCase = true) == true }

    /**
     * The role-filtered name scan: [onlyAddress] (the remembered scale) on a
     * local device, any supported scale on a remote following its hub.
     */
    private fun scanFor(onlyAddress: String?) {
        val remote = remote()
        if (flashPause.holdConnect() || linkBarred() || (onlyAddress == null && !remote)) return
        cancelScan()
        val generation = scanGeneration
        manager.markScanning()
        // Every supported scale's advertised-name prefix (the core's registry),
        // case-insensitive like the core's `Scale::identify` (AND6).
        val prefixes = manager.supportedScaleNamePrefixes()
        scanSinceMs = nowMs()
        bleScanner.scanFor(
            label,
            { name -> prefixes.any { name.startsWith(it, ignoreCase = true) } },
            skip = { addr -> !remote && (isOtherRole(addr) || !onlyAddress.equals(addr, ignoreCase = true)) },
        ) { device, name ->
            scope.launch {
                // Cancel/role changes can occur between scanner delivery and Main.
                if (generation != scanGeneration || remote != remote() || flashPause.paused ||
                    manager.state.value != ScaleBleManager.State.SCANNING
                ) return@launch
                if (!remote && (!onlyAddress.equals(device.address, ignoreCase = true) ||
                        !_state.value.rememberedAddress.equals(device.address, ignoreCase = true))
                ) {
                    disconnect(forget = false)
                    return@launch
                }
                if (!remote && isOtherRole(device.address)) {
                    disconnect(forget = false)
                    appendLog("Scale is already assigned to the $otherRole role")
                    return@launch
                }
                cancelScan()
                scannedName = name
                manager.connect(device, name)
            }
        }
    }

    /** A remote's scale: the first one its hub advertises. */
    fun connectRemote() = scanFor(null)

    /** The user picked this advertisement for this role. */
    fun connectSelected(match: BleTransport.ScanMatch): Boolean {
        if (flashPause.paused || remote() || !manager.canPair() || isOtherRole(match.device.address)) return false
        manager.autoReconnectEnabled = false
        cancelScan()
        scannedName = match.name
        manager.connect(match.device, match.name)
        return true
    }

    /** Drop the scan want and invalidate a match already queued on Main. */
    private fun cancelScan() {
        ++scanGeneration
        bleScanner.cancel(label)
        scanSinceMs = null
    }

    /** The remembered scale by address when the transport can reach it
     *  (scan-free: it connects once seen), else the role's name scan. The
     *  user's Retry ([userRetry]) makes that connect's first attempt one
     *  short direct connect. */
    fun directOrScan(userRetry: Boolean = false) {
        if (flashPause.holdConnect() || linkBarred()) return
        // A remote follows its hub roster, not identities it saved while local.
        if (remote()) {
            connectRemote()
            return
        }
        val st = _state.value
        val addr = st.rememberedAddress ?: return
        val name = st.rememberedName
        runCatching {
            val direct = if (!isOtherRole(addr)) transport.resolveByAddress(addr, name) else null
            // The remembered name, else the device's own: the codec needs one.
            val codecName = name ?: direct?.name
            if (direct != null && codecName != null && addr.equals(direct.address, ignoreCase = true) && !isOtherRole(direct.address)) {
                cancelScan()
                manager.connect(direct, codecName, userRetry)
            } else {
                timeline?.mark(label, ReconnectPhase.SCAN)
                // A local reconnect may only recover its remembered device.
                scanFor(addr)
            }
        }.onFailure { appendLog("$label connect failed: ${it.message}") }
    }

    /** Drop the link. [forget] also clears the remembered scale, so it
     *  stops reconnecting. */
    fun disconnect(forget: Boolean) {
        cancelScan()
        manager.disconnect()
        if (forget) {
            manager.autoReconnectEnabled = false
            update { it.copy(rememberedAddress = null, rememberedName = null) }
            persistPrefs()
        }
        update { it.copy(link = ScaleBleManager.State.DISCONNECTED) }
        onSessionClosed()
    }

    /** The role's "Auto-connect": ON remembers the scale; OFF forgets it and
     *  disarms the reconnect, leaving a READY link up. */
    fun setAutoConnect(on: Boolean) {
        val addr = if (on) (manager.connectedAddress ?: _state.value.rememberedAddress) else null
        update { it.copy(rememberedAddress = addr) }
        manager.autoReconnectEnabled = addr != null
        if (!on && manager.state.value != ScaleBleManager.State.READY) disconnect(forget = false)
        persistPrefs()
    }

    /** The persisted scale, at launch: arm its reconnect and connect it. */
    fun hydrate(address: String?, name: String?) {
        update { it.copy(rememberedAddress = address, rememberedName = name) }
        manager.autoReconnectEnabled = address != null && !linkBarred()
        val link = manager.state.value
        if (address != null && (link == ScaleBleManager.State.IDLE || link == ScaleBleManager.State.DISCONNECTED) && !linkBarred()) {
            timeline?.begin(label, ReconnectTrigger.LAUNCH)
            directOrScan()
        }
    }

    /** Seed a remembered assignment without opening the link. */
    fun seedRemembered(address: String?, name: String?) {
        update { it.copy(rememberedAddress = address, rememberedName = name) }
        manager.autoReconnectEnabled = address != null && !linkBarred()
    }

    /** Connect the remembered scale now, if there is one. */
    fun connectRemembered() {
        if (_state.value.rememberedAddress != null) directOrScan()
    }

    /**
     * This device became a remote ([on]) or stopped being one. A
     * [RemotePolicy.NO_LINK] role drops its scan, link and reconnect (the
     * remembered scale stays), and leaving the role connects it again, as at
     * launch. Called before the role's transport takes over (entering) and
     * after the new one is in place (leaving).
     */
    fun setRemoteRole(on: Boolean) {
        if (remotePolicy != RemotePolicy.NO_LINK || on == remoteRole) return
        remoteRole = on
        if (on) {
            cancelScan()
            manager.autoReconnectEnabled = false
            val link = manager.state.value
            if (link != ScaleBleManager.State.IDLE && link != ScaleBleManager.State.DISCONNECTED) {
                manager.disconnect()
                update { it.copy(link = ScaleBleManager.State.DISCONNECTED) }
                appendLog("$label disconnected: a remote uses the hub's scales")
            }
        } else {
            hydrate(_state.value.rememberedAddress, _state.value.rememberedName)
        }
    }

    /**
     * Reconnect the remembered scale now (the app came back, the screen
     * unlocked, Bluetooth came back on, the scale is nearby, or the user
     * tapped "Retry now"), by [planKick]: a session's wait is cut short (a
     * user retry also abandons a stuck attempt), else a fresh connect.
     */
    fun kick(trigger: ReconnectTrigger) {
        if (_state.value.rememberedAddress == null || flashPause.paused || linkBarred()) return
        val action = planKick(
            remembered = true,
            userDisconnected = manager.isUserDisconnected,
            phase = manager.reconnectPhase,
            link = manager.state.value.toLinkState(),
            scanAgeMs = scanSinceMs?.let { nowMs() - it },
        )
        when (action) {
            KickAction.NONE -> Unit
            KickAction.KICK_SESSION -> {
                val r = manager.kickReconnect(trigger)
                if (r == ReconnectKicker.Result.KICKED) appendLog("$label: reconnecting now (${trigger.label})")
            }
            KickAction.DIRECT_CONNECT -> {
                if (!kickDebouncer.tryAcquire(label)) return
                appendLog("$label: connecting now (${trigger.label})")
                timeline?.begin(label, trigger)
                directOrScan(userRetry = trigger == ReconnectTrigger.USER_RETRY)
            }
        }
    }

    /**
     * One best-effort (re)connect when the link is down — shot start uses it
     * (issue #29): a forgotten scale can still arrive mid-shot. A live
     * session between attempts has its wait cut short instead of being
     * replaced (replacing used to race its teardown).
     */
    fun kickIfStale() {
        if (flashPause.holdConnect() || linkBarred()) return
        val s = manager.state.value
        val stale = s == ScaleBleManager.State.IDLE || s == ScaleBleManager.State.DISCONNECTED || s == ScaleBleManager.State.SCANNING
        if (!stale) return
        if (manager.reconnectPhase != ReconnectKicker.Phase.IDLE) {
            manager.kickReconnect(ReconnectTrigger.USER_RETRY)
            return
        }
        directOrScan()
    }

    /** A DE1 firmware flash started or ended: pause this role's Bluetooth
     *  for it, and bring the scale back after ([ScaleFlashPause]). */
    fun setFirmwareFlashActive(active: Boolean) {
        // The manager's own hold lifts first, so the reconnect can run.
        if (!active) manager.heldForFirmwareFlash = false
        flashPause.onFlashActive(active)
    }

    /** A flash holds this role's connects now. */
    val heldForFlash: Boolean get() = flashPause.paused

    /** The keep-alive loop, while the scale is READY. */
    private fun updateHeartbeat(ready: Boolean) {
        if (!ready) {
            heartbeatJob?.cancel()
            heartbeatJob = null
            return
        }
        if (heartbeatJob?.isActive == true) return
        // The heartbeat's bridge call runs on the core lane, not Main (review #28).
        heartbeatJob = scope.launch(coreDispatcher) {
            while (true) {
                val interval = heartbeatIntervalMs()
                if (interval != null) {
                    runCatching { sendHeartbeat() }.onFailure { appendLog("$label heartbeat failed: ${it.message}") }
                    delay(interval)
                } else {
                    delay(1_000)
                }
            }
        }
    }

    /** Teardown with the VM: the link, its scan and the manager's scope. */
    fun close() {
        heartbeatJob?.cancel()
        cancelScan()
        manager.disconnect()
        manager.close()
    }
}
