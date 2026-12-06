package coffee.crema.ui

import coffee.crema.ble.BleScanner
import coffee.crema.ble.BleTransport
import coffee.crema.ble.ScaleBleManager
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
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
 */
internal class DoseScaleConnection(
    private val scope: CoroutineScope,
    /** The core lane: the heartbeat's bridge call runs there. */
    private val coreDispatcher: CoroutineDispatcher,
    private val doseScale: ScaleBleManager,
    private val bleScanner: BleScanner,
    private val transport: BleTransport,
    /** The cup scale's device (connected or remembered): never the dose scale. */
    private val cupAddress: () -> String?,
    /** The dose scale's heartbeat cadence, ms, from its capabilities; null = none. */
    private val heartbeatIntervalMs: () -> Long?,
    /** One dose-scale keep-alive through the core (on [coreDispatcher]). */
    private val sendHeartbeat: () -> Unit,
    private val appendLog: (String) -> Unit,
    /** Persist the remembered dose scale (reads [state] back). */
    private val persistPrefs: () -> Unit,
    /** The dose scale reached READY: read its capabilities, refresh the follow. */
    private val onReady: (advertisedName: String) -> Unit = {},
) {
    /** The dose scale's link, as the UI and prefs read it. */
    data class State(
        val link: ScaleBleManager.State = ScaleBleManager.State.IDLE,
        /** Remembered dose scale: non-null ⟺ it reconnects by itself. */
        val rememberedAddress: String? = null,
        val rememberedName: String? = null,
    )

    private val _state = MutableStateFlow(State())
    val state: StateFlow<State> = _state.asStateFlow()

    private var heartbeatJob: Job? = null

    /** A DE1 firmware flash runs: connects are held (as the cup scale's). */
    private var flashHeld = false

    /** Something to bring back once the flash ends. */
    private var bringBackAfterFlash = false

    fun start() {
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
    private fun remember() {
        val addr = doseScale.connectedAddress ?: return
        doseScale.autoReconnectEnabled = true
        val name = doseScale.connectedName
        onReady(name.orEmpty())
        if (_state.value.rememberedAddress != addr || _state.value.rememberedName != name) {
            _state.update { it.copy(rememberedAddress = addr, rememberedName = name) }
            persistPrefs()
        }
    }

    /** Whether [address] is the cup scale's device (one scale, one role). */
    private fun isCupScale(address: String): Boolean = cupAddress()?.equals(address, ignoreCase = true) == true

    /** Scan for a dose scale, passing over the cup scale's device. */
    fun connect() {
        if (flashHeld) {
            bringBackAfterFlash = true
            appendLog("Dose scale waits for the firmware update")
            return
        }
        doseScale.markScanning()
        val prefixes = doseScale.supportedScaleNamePrefixes()
        bleScanner.scanFor(
            SCAN_LABEL,
            { name -> prefixes.any { name.startsWith(it, ignoreCase = true) } },
            skip = ::isCupScale,
        ) { device, name -> doseScale.connect(device, name) }
    }

    /** The remembered dose scale directly by address when possible, else a scan. */
    fun directOrScan() {
        if (flashHeld) {
            bringBackAfterFlash = true
            return
        }
        val st = _state.value
        val addr = st.rememberedAddress
        val name = st.rememberedName
        runCatching {
            val direct = if (addr != null && name != null && !isCupScale(addr)) transport.resolveByAddress(addr, name) else null
            if (direct != null && name != null) {
                bleScanner.cancel(SCAN_LABEL)
                doseScale.connect(direct, name)
            } else {
                connect()
            }
        }
    }

    /** Drop the dose scale. [forget] also clears the remembered one, so it
     *  stops reconnecting (Devices' "Disconnect dose scale"). */
    fun disconnect(forget: Boolean) {
        bleScanner.cancel(SCAN_LABEL)
        doseScale.disconnect()
        if (forget) {
            doseScale.autoReconnectEnabled = false
            _state.update { it.copy(rememberedAddress = null, rememberedName = null) }
            persistPrefs()
        }
        _state.update { it.copy(link = ScaleBleManager.State.DISCONNECTED) }
    }

    /** The persisted dose scale, at launch: arm its reconnect and connect it. */
    fun hydrate(address: String?, name: String?) {
        _state.update { it.copy(rememberedAddress = address, rememberedName = name) }
        doseScale.autoReconnectEnabled = address != null
        if (address != null && doseScale.state.value == ScaleBleManager.State.IDLE) directOrScan()
    }

    /** Swap roles (#665): the remembered dose scale becomes [address] /
     *  [name] (the old cup scale), and connects again. The caller asked the
     *  core's `swap_scale_roles` first. */
    fun takeOver(address: String?, name: String?) {
        disconnect(forget = false)
        _state.update { it.copy(rememberedAddress = address, rememberedName = name) }
        doseScale.autoReconnectEnabled = address != null
        persistPrefs()
        if (address != null) directOrScan()
    }

    /** Reconnect the remembered dose scale now (the app came back, the
     *  screen unlocked, Bluetooth came back on): its link's own reconnect
     *  when one runs, else a fresh connect. */
    fun kick(trigger: coffee.crema.ble.ReconnectTrigger) {
        if (_state.value.rememberedAddress == null || flashHeld) return
        when (doseScale.state.value) {
            ScaleBleManager.State.READY, ScaleBleManager.State.CONNECTING,
            ScaleBleManager.State.DISCOVERING, ScaleBleManager.State.SUBSCRIBING, ScaleBleManager.State.SCANNING -> return
            else -> Unit
        }
        if (doseScale.kickReconnect(trigger) == coffee.crema.ble.ReconnectKicker.Result.IGNORED_IDLE) directOrScan()
    }

    /** A DE1 firmware flash started or ended (as [ScaleFlashPause]). */
    fun setFirmwareFlashActive(active: Boolean) {
        if (active == flashHeld) return
        flashHeld = active
        if (active) {
            val link = doseScale.state.value
            bringBackAfterFlash = _state.value.rememberedAddress != null ||
                (link != ScaleBleManager.State.IDLE && link != ScaleBleManager.State.DISCONNECTED)
            bleScanner.cancel(SCAN_LABEL)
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
        doseScale.disconnect()
        doseScale.close()
    }

    companion object {
        /** The [BleScanner] want label. */
        const val SCAN_LABEL = "Dose scale"
    }
}
