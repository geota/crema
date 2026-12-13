package coffee.crema.ui

import coffee.crema.ble.BleScanner
import coffee.crema.ble.BleTransport
import coffee.crema.ble.KickAction
import coffee.crema.ble.ScaleBleManager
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
 * The dose scale's link (#665): a second scale beside the grinder whose
 * steady weight fills Brew's dose through the core's dose follow (#664). Its
 * own [ScaleBleManager] feeds the core's dose slot, so the cup scale keeps
 * driving the shot. One scale, one role: each role's scan passes over the
 * other role's scale. Remembered like the cup scale (auto-reconnect while
 * remembered), kept alive by its own heartbeat, and held during a DE1
 * firmware flash. Main thread, like [ConnectionController].
 *
 * It never slows the cup scale or the DE1 (#812): its scan is a want on the
 * one shared scan, filtered by role, and time-limited ([scanTimeoutMs]) so it
 * never keeps the radio scanning; its connect is its own manager's. A remote
 * holds no dose link at all (the hub owns the scales): nothing connects,
 * reconnects or scans there, and entering the remote role drops the link.
 */
internal class DoseScaleConnection(
    private val scope: CoroutineScope,
    /** The core lane: the heartbeat's bridge call runs there. */
    private val coreDispatcher: CoroutineDispatcher,
    private val doseScale: ScaleBleManager,
    private val bleScanner: BleScanner,
    private val transport: BleTransport,
    /** The cup scale's device (connected or remembered): never the dose scale. */
    private val cupAddresses: () -> List<String?>,
    /** The dose scale's heartbeat cadence, ms, from its capabilities; null = none. */
    private val heartbeatIntervalMs: () -> Long?,
    /** One dose-scale keep-alive through the core (on [coreDispatcher]). */
    private val sendHeartbeat: () -> Unit,
    private val appendLog: (String) -> Unit,
    /** Persist the remembered dose scale (reads [state] back). */
    private val persistPrefs: () -> Unit,
    /** How long one dose scan runs before it gives up (as the grinder's). */
    private val scanTimeoutMs: Long = SCAN_TIMEOUT_MS,
) {
    /** The dose scale's link, as the UI and prefs read it. */
    data class State(
        val link: ScaleBleManager.State = ScaleBleManager.State.IDLE,
        /** Remembered dose scale: non-null ⟺ it reconnects by itself. */
        val rememberedAddress: String? = null,
        val rememberedName: String? = null,
        val reconnecting: Boolean = false,
    )

    private val _state = MutableStateFlow(State())
    val state: StateFlow<State> = _state.asStateFlow()

    private var heartbeatJob: Job? = null

    /** A DE1 firmware flash runs: connects are held (as the cup scale's). */
    private var flashHeld = false

    /** Something to bring back once the flash ends. */
    private var bringBackAfterFlash = false

    /** This device is a remote (or becoming one): no dose link at all. */
    private var remote = false

    /** The running scan's give-up timer. */
    private var scanTimeout: Job? = null
    private var scanGeneration = 0L

    /** The name the last scan matched: the fallback when the link has none. */
    private var scannedName: String? = null

    fun start() {
        scope.launch {
            combine(doseScale.state, doseScale.reconnectPhaseFlow) { link, phase -> link to phase }.collect { (link, phase) ->
                val reconnecting = showsReconnecting(_state.value.rememberedAddress != null, doseScale.isUserDisconnected, phase, link.toLinkState())
                _state.update { it.copy(reconnecting = reconnecting) }
            }
        }
        scope.launch {
            doseScale.state.collect { link ->
                runCatching {
                    _state.update { it.copy(link = link) }
                    updateHeartbeat(link == ScaleBleManager.State.READY)
                    if (link == ScaleBleManager.State.READY) remember()
                }.onFailure { appendLog("Dose scale state handling failed: ${it.message}") }
            }
        }
    }

    /** Connecting auto-remembers the dose scale. */
    fun remember() {
        if (remote || doseScale.state.value != ScaleBleManager.State.READY) return
        val addr = doseScale.connectedAddress ?: return
        doseScale.autoReconnectEnabled = true
        // The link's name, else the scan's, else the one remembered: a
        // remembered name keeps the next connect direct, not a scan.
        val name = doseScale.connectedName ?: scannedName ?: _state.value.rememberedName
        if (_state.value.rememberedAddress != addr || _state.value.rememberedName != name) {
            _state.update { it.copy(rememberedAddress = addr, rememberedName = name) }
            persistPrefs()
        }
    }

    /** Whether [address] is the cup scale's device (one scale, one role). */
    private fun isCupScale(address: String): Boolean = cupAddresses().any { it?.equals(address, ignoreCase = true) == true }

    private fun scanForScale(onlyAddress: String) {
        if (remote) return
        if (flashHeld) {
            bringBackAfterFlash = true
            appendLog("Dose scale waits for the firmware update")
            return
        }
        cancelScan()
        val generation = scanGeneration
        doseScale.markScanning()
        val prefixes = doseScale.supportedScaleNamePrefixes()
        scanTimeout = scope.launch {
            delay(scanTimeoutMs)
            if (generation == scanGeneration && doseScale.state.value == ScaleBleManager.State.SCANNING) {
                cancelScan()
                doseScale.disconnect()
                _state.update { it.copy(link = ScaleBleManager.State.DISCONNECTED) }
                appendLog("Dose scale not found")
            }
        }
        bleScanner.scanFor(
            SCAN_LABEL,
            { name -> prefixes.any { name.startsWith(it, ignoreCase = true) } },
            skip = { addr -> isCupScale(addr) || !onlyAddress.equals(addr, ignoreCase = true) },
        ) { device, name ->
            scope.launch {
                // Cancel/role changes can occur between scanner delivery and Main.
                if (generation != scanGeneration || remote || flashHeld || doseScale.state.value != ScaleBleManager.State.SCANNING) return@launch
                if (!onlyAddress.equals(device.address, ignoreCase = true) ||
                    !_state.value.rememberedAddress.equals(device.address, ignoreCase = true)) {
                    disconnect(forget = false)
                    return@launch
                }
                if (isCupScale(device.address)) {
                    disconnect(forget = false)
                    appendLog("Scale is already assigned to the brew role")
                    return@launch
                }
                cancelScan()
                scannedName = name
                doseScale.connect(device, name)
            }
        }
    }

    /** The role was chosen before connecting, so no post-connect role prompt. */
    fun connectSelected(match: BleTransport.ScanMatch): Boolean {
        if (remote || flashHeld || !doseScale.canPair() || isCupScale(match.device.address)) return false
        doseScale.autoReconnectEnabled = false
        cancelScan()
        scannedName = match.name
        doseScale.connect(match.device, match.name)
        return true
    }

    private fun cancelScan() {
        ++scanGeneration
        scanTimeout?.cancel()
        scanTimeout = null
        bleScanner.cancel(SCAN_LABEL)
    }

    /** The remembered dose scale directly by address when possible, else a scan. */
    fun directOrScan() {
        if (remote) return
        if (flashHeld) {
            bringBackAfterFlash = true
            return
        }
        val st = _state.value
        val addr = st.rememberedAddress ?: return
        val name = st.rememberedName
        runCatching {
            val direct = if (!isCupScale(addr)) transport.resolveByAddress(addr, name) else null
            // The remembered name, else the device's own: the codec needs one.
            val codecName = name ?: direct?.name
            if (direct != null && codecName != null && addr.equals(direct.address, ignoreCase = true) && !isCupScale(direct.address)) {
                cancelScan()
                doseScale.connect(direct, codecName)
            } else {
                scanForScale(addr)
            }
        }
    }

    /** Drop the dose scale. [forget] also clears the remembered one, so it
     *  stops reconnecting (Devices' "Disconnect dose scale"). */
    fun disconnect(forget: Boolean) {
        cancelScan()
        doseScale.disconnect()
        if (forget) {
            doseScale.autoReconnectEnabled = false
            _state.update { it.copy(rememberedAddress = null, rememberedName = null) }
            persistPrefs()
        }
        _state.update { it.copy(link = ScaleBleManager.State.DISCONNECTED) }
    }

    /** The persisted dose scale, at launch: arm its reconnect and connect
     *  it. On a remote it is only remembered, for when the role ends. */
    fun hydrate(address: String?, name: String?) {
        _state.update { it.copy(rememberedAddress = address, rememberedName = name) }
        doseScale.autoReconnectEnabled = address != null && !remote
        val link = doseScale.state.value
        if (address != null && (link == ScaleBleManager.State.IDLE || link == ScaleBleManager.State.DISCONNECTED)) directOrScan()
    }

    /**
     * This device became a remote ([on]) or stopped being one. A remote
     * holds no dose link: the scan, the link and its reconnect all go, the
     * remembered scale stays. Leaving the role connects it again, as at
     * launch. Called before the role's transport takes over (entering) and
     * after the new one is in place (leaving).
     */
    fun setRemoteRole(on: Boolean) {
        if (on == remote) return
        remote = on
        if (on) {
            cancelScan()
            doseScale.autoReconnectEnabled = false
            val link = doseScale.state.value
            if (link != ScaleBleManager.State.IDLE && link != ScaleBleManager.State.DISCONNECTED) {
                doseScale.disconnect()
                _state.update { it.copy(link = ScaleBleManager.State.DISCONNECTED) }
                appendLog("Dose scale disconnected: a remote uses the hub's scales")
            }
        } else {
            hydrate(_state.value.rememberedAddress, _state.value.rememberedName)
        }
    }

    /** Seed a remembered assignment without opening the link. */
    internal fun seedRemembered(address: String?, name: String?) {
        _state.update { it.copy(rememberedAddress = address, rememberedName = name) }
        doseScale.autoReconnectEnabled = address != null && !remote
    }

    /** Connect the remembered dose scale now, if there is one. */
    fun connectRemembered() {
        if (_state.value.rememberedAddress != null) directOrScan()
    }

    /** Reconnect the remembered dose scale now (the app came back, the
     *  screen unlocked, Bluetooth came back on, or the user tapped "Retry
     *  now"): the cup scale's rule ([planKick]) — its session's wait is cut
     *  short (a user retry also abandons a stuck attempt), else a fresh
     *  connect. A live session between attempts reads CONNECTING, so the
     *  link state alone no longer turns the kick away. */
    fun kick(trigger: coffee.crema.ble.ReconnectTrigger) {
        if (remote || _state.value.rememberedAddress == null || flashHeld) return
        val link = doseScale.state.value
        val action = planKick(
            remembered = true,
            userDisconnected = doseScale.isUserDisconnected,
            phase = doseScale.reconnectPhase,
            link = link.toLinkState(),
            // The dose scan is short-lived ([scanTimeoutMs]): let it run.
            scanAgeMs = if (link == ScaleBleManager.State.SCANNING) 0L else null,
        )
        when (action) {
            KickAction.NONE -> Unit
            KickAction.KICK_SESSION -> doseScale.kickReconnect(trigger)
            KickAction.DIRECT_CONNECT -> directOrScan()
        }
    }

    /** A DE1 firmware flash started or ended (as [ScaleFlashPause]). */
    fun setFirmwareFlashActive(active: Boolean) {
        if (active == flashHeld) return
        flashHeld = active
        if (active) {
            val link = doseScale.state.value
            bringBackAfterFlash = !remote && (_state.value.rememberedAddress != null ||
                (link != ScaleBleManager.State.IDLE && link != ScaleBleManager.State.DISCONNECTED))
            cancelScan()
            doseScale.heldForFirmwareFlash = true
            if (link != ScaleBleManager.State.IDLE && link != ScaleBleManager.State.DISCONNECTED) doseScale.disconnect()
            if (bringBackAfterFlash) appendLog("Dose scale: Bluetooth paused for the firmware update")
        } else {
            doseScale.heldForFirmwareFlash = false
            if (bringBackAfterFlash) {
                bringBackAfterFlash = false
                appendLog("Dose scale: firmware update over, reconnecting")
                directOrScan()
            }
        }
    }

    /** The dose scale's keep-alive, while it is READY (as the cup scale's). */
    private fun updateHeartbeat(ready: Boolean) {
        if (!ready) {
            heartbeatJob?.cancel()
            heartbeatJob = null
            return
        }
        if (heartbeatJob?.isActive == true) return
        heartbeatJob = scope.launch(coreDispatcher) {
            while (true) {
                val interval = heartbeatIntervalMs()
                if (interval != null) {
                    runCatching { sendHeartbeat() }.onFailure { appendLog("Dose scale heartbeat failed: ${it.message}") }
                    delay(interval)
                } else {
                    delay(1_000)
                }
            }
        }
    }

    fun close() {
        heartbeatJob?.cancel()
        cancelScan()
        doseScale.disconnect()
        doseScale.close()
    }

    companion object {
        /** The [BleScanner] want label. */
        const val SCAN_LABEL = "Dose scale"

        /** One dose scan's limit, ms: the grinder's ([GrinderController.SCAN_TIMEOUT_MS]). */
        const val SCAN_TIMEOUT_MS = GrinderController.SCAN_TIMEOUT_MS
    }
}
