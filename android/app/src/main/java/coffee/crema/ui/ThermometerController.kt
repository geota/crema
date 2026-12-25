package coffee.crema.ui

import android.os.SystemClock
import coffee.crema.ble.BleScanner
import coffee.crema.ble.BleTransport
import coffee.crema.ble.KickAction
import coffee.crema.ble.KickDebouncer
import coffee.crema.ble.ReconnectKicker
import coffee.crema.ble.ReconnectTrigger
import coffee.crema.ble.ThermometerBleManager
import coffee.crema.ble.planKick
import coffee.crema.ble.toLinkState
import coffee.crema.core.Event
import coffee.crema.core.ThermometerLinkDeadReason
import coffee.crema.core.deviceScanFilters
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json

/**
 * The milk thermometer's connection lifecycle (#853, alpha) on top of
 * [ThermometerBleManager], the way [GrinderController] owns the grinder's:
 * the shared scan by name, the remembered thermometer and its reconnect, the
 * DE1 firmware-flash pause, and what the core says about the link.
 *
 * Connecting is the user's: Crema connects only a thermometer the user picked
 * or the one it remembers from that. A remote never connects one: the hub
 * owns the probe and the stop (milk-probes spec §3.1). Main thread, but for
 * the lane's events.
 */
class ThermometerController internal constructor(
    private val scope: CoroutineScope,
    private val lane: CoreLane,
    private val manager: ThermometerBleManager,
    private val bleScanner: BleScanner,
    private val transport: BleTransport,
    private val uiState: () -> MainUiState,
    private val updateUi: ((MainUiState) -> MainUiState) -> Unit,
    private val appendLog: (String) -> Unit,
    private val persistPrefs: () -> Unit,
    private val nowMs: () -> Long = SystemClock::elapsedRealtime,
    /** How long the user's scan hunts before it gives up. */
    private val scanTimeoutMs: Long = GrinderController.SCAN_TIMEOUT_MS,
) {
    @Serializable
    private data class ScanFilter(
        val name_prefixes: List<String> = emptyList(),
        val service_uuids: List<String> = emptyList(),
    )

    private val filters: ScanFilter by lazy {
        runCatching { Json { ignoreUnknownKeys = true }.decodeFromString(ScanFilter.serializer(), deviceScanFilters("Thermometer")) }
            .getOrDefault(ScanFilter())
    }

    /** The thermometers' services: never relayed to mirrors ([coffee.crema.ble.proxy.RelayHub]). */
    val serviceUuids: Set<java.util.UUID> by lazy {
        filters.service_uuids.mapNotNull { runCatching { java.util.UUID.fromString(it) }.getOrNull() }.toSet()
    }

    private val flashPause = ScaleFlashPause(object : ScaleFlashPause.Port {
        override fun scaleWanted(): Boolean = allowed() && wanted()
        override fun standDown() {
            manager.heldForFirmwareFlash = true
            drop()
        }
        override fun bringBack() {
            if (uiState().rememberedThermometerAddress != null) directOrScan() else connect()
        }
        override fun log(line: String) = appendLog(line)
    }, label = "Thermometer", quietWhenUnwanted = true)

    private var scanTimeout: Job? = null

    /** The scan under way. A match the scanner delivered just before a cancel
     *  belongs to an older one, and is dropped. */
    private var scanToken: Any? = null
    private var scanSinceMs: Long? = null
    private val kickDebouncer = KickDebouncer(nowMs)

    /** Connect it again once the role switch under way has landed. */
    private var resumeAfterRole = false

    /** It answered since the last connect the user or the launch asked for (lane-owned). */
    @Volatile private var everReady = false

    /** Links in a row without a first reading (lane-owned). */
    @Volatile private var silentLinks = 0

    init {
        lane.on<Event.ThermometerReady> { e ->
            everReady = true
            silentLinks = 0
            val name = e.content.info.name
            appendLog("Thermometer ready: $name")
            updateUi { it.copy(thermometer = it.thermometer.copy(name = name)) }
            scope.launch { remember() }
        }
        lane.on<Event.ThermometerLinkDead> { e ->
            // One queued from a thermometer since replaced drops nothing.
            fun current() = e.content.device_id.equals(manager.connectedAddress, ignoreCase = true)
            if (!current()) return@on
            val reason = e.content.reason
            appendLog("Thermometer link dead: ${reason.string}")
            if (reason == ThermometerLinkDeadReason.NoFirstReading) silentLinks += 1
            // The grinder's rule: one that never answered stops at once, one
            // that did stops after NO_DATA_GIVE_UP silent links in a row.
            val stop = reason == ThermometerLinkDeadReason.NoFirstReading && (!everReady || silentLinks >= NO_DATA_GIVE_UP)
            scope.launch {
                if (!current()) return@launch
                if (stop) {
                    manager.giveUp("not sending data")
                    problem(if (everReady) ThermometerProblem.NoData else ThermometerProblem.NoAnswer)
                } else manager.presumeDead(reason.string)
            }
        }
    }

    /** Collect the manager's state. Called from the VM's `init`. */
    fun start() {
        scope.launch {
            manager.state.collect { s ->
                if (s != ThermometerBleManager.State.SCANNING) scanSinceMs = null
                val back = everReady && !manager.isUserDisconnected && manager.reconnectPhase != ReconnectKicker.Phase.IDLE &&
                    s != ThermometerBleManager.State.READY && s != ThermometerBleManager.State.SCANNING
                updateUi { it.copy(thermometer = it.thermometer.copy(link = s, reconnecting = back)) }
                if (s == ThermometerBleManager.State.DISCONNECTED && manager.gaveUp == ThermometerBleManager.MISMATCH_MESSAGE) problem(ThermometerProblem.WrongDevice)
            }
        }
    }

    private fun problem(problem: ThermometerProblem?) = updateUi { it.copy(thermometer = it.thermometer.copy(problem = problem)) }

    /** It answered: it connects by itself from now on. */
    private fun remember() {
        val (address, name) = manager.answering ?: return
        manager.autoReconnectEnabled = true
        val st = uiState()
        if (st.rememberedThermometerAddress == address && st.rememberedThermometerName == name) return
        updateUi { it.copy(rememberedThermometerAddress = address, rememberedThermometerName = name) }
        persistPrefs()
    }

    private fun allowed(): Boolean = uiState().multiDevice.proxyRole != "secondary"

    /** Linked, on its way, or remembered, and not ended by the user. */
    private fun wanted(): Boolean = !manager.isUserDisconnected &&
        (uiState().rememberedThermometerAddress != null || manager.reconnectPhase != ReconnectKicker.Phase.IDLE || scanning())

    private fun scanning(): Boolean = manager.state.value == ThermometerBleManager.State.SCANNING

    /** Scan for a thermometer and connect the first one found. */
    fun connect() = scan(onlyAddress = null)

    private fun scan(onlyAddress: String?) {
        if (!allowed() || flashPause.holdConnect()) return
        freshSession()
        val prefixes = filters.name_prefixes
        val token = Any().also { scanToken = it }
        manager.markScanning()
        scanSinceMs = nowMs()
        scanTimeout?.cancel()
        scanTimeout = scope.launch {
            delay(scanTimeoutMs)
            // Whatever the state: the old link dropping meanwhile moves it on.
            endScan()
            manager.markNotFound()
            if (onlyAddress == null) problem(ThermometerProblem.NotFound)
            appendLog("No milk thermometer found")
        }
        bleScanner.scanFor(
            SCAN_LABEL,
            { name -> prefixes.any { name.startsWith(it, ignoreCase = true) } },
            // The remembered one's scan never takes a stranger's.
            skip = { address -> onlyAddress != null && !onlyAddress.equals(address, ignoreCase = true) },
        ) { device, name ->
            scope.launch {
                // A cancel can land between the scanner's delivery and here.
                if (scanToken !== token || !allowed() || flashPause.paused) return@launch
                endScan()
                manager.connect(device, name)
            }
        }
    }

    /** The scan under way is over: found, given up or no longer wanted. */
    private fun endScan() {
        scanToken = null
        bleScanner.cancel(SCAN_LABEL)
        scanTimeout?.cancel()
    }

    /** Drop the link and keep the remembered thermometer. */
    fun disconnect() {
        resumeAfterRole = false
        flashPause.dropHeld()
        drop()
    }

    /** Drop the link and stop connecting by itself. */
    fun forget() {
        disconnect()
        manager.autoReconnectEnabled = false
        updateUi { it.copy(rememberedThermometerAddress = null, rememberedThermometerName = null) }
        persistPrefs()
    }

    private fun drop() {
        endScan()
        problem(null)
        if (manager.state.value == ThermometerBleManager.State.IDLE) return
        manager.disconnect()
        updateUi { it.copy(thermometer = it.thermometer.copy(name = null)) }
    }

    /** At launch (prefs loaded): connect the remembered thermometer, if there is one. */
    fun hydrate() {
        val remembered = uiState().rememberedThermometerAddress != null
        manager.autoReconnectEnabled = remembered
        val idle = manager.state.value.let { it == ThermometerBleManager.State.IDLE || it == ThermometerBleManager.State.DISCONNECTED }
        if (remembered && idle) directOrScan()
    }

    /** Foreground, Bluetooth back on: reconnect the remembered thermometer now. */
    fun kickReconnect(trigger: ReconnectTrigger) {
        if (!allowed() || uiState().rememberedThermometerAddress == null || flashPause.paused) return
        val action = planKick(
            remembered = true,
            userDisconnected = manager.isUserDisconnected,
            phase = manager.reconnectPhase,
            link = manager.state.value.toLinkState(),
            scanAgeMs = scanSinceMs?.let { nowMs() - it },
        )
        when (action) {
            KickAction.NONE -> Unit
            KickAction.KICK_SESSION -> manager.kickReconnect(trigger)
            KickAction.DIRECT_CONNECT -> if (kickDebouncer.tryAcquire(SCAN_LABEL)) directOrScan()
        }
    }

    /** Whether [address] is the connected or the remembered thermometer: the
     *  hub never relays it to remotes. */
    fun isThermometerAddress(address: String): Boolean =
        address.equals(manager.connectedAddress, ignoreCase = true) ||
            address.equals(uiState().rememberedThermometerAddress, ignoreCase = true)

    /** A DE1 firmware flash started or ended: pause the link for it. */
    fun onFirmwareFlash(active: Boolean) {
        if (!active) manager.heldForFirmwareFlash = false
        flashPause.onFlashActive(active)
    }

    /** A role switch is about to change the radio underneath: drop the link,
     *  and remember whether to bring it back ([onRoleApplied]). */
    fun onRoleSwitch() {
        if (wanted()) resumeAfterRole = true
        drop()
    }

    /** The switch landed. A remote keeps no link; the resume waits until this
     *  device stops being one. */
    fun onRoleApplied() {
        if (!allowed() || !resumeAfterRole) return
        resumeAfterRole = false
        directOrScan()
    }

    /** A connect the user (or the launch) asked for starts the silent-link count over. */
    private fun freshSession() {
        problem(null)
        lane.post {
            everReady = false
            silentLinks = 0
        }
    }

    /** The remembered thermometer by address, else by a scan for it alone. */
    private fun directOrScan() {
        if (!allowed() || flashPause.holdConnect()) return
        val st = uiState()
        val address = st.rememberedThermometerAddress ?: return
        val name = st.rememberedThermometerName
        val direct = name?.let { transport.resolveByAddress(address, it) }
        if (direct == null || name == null) {
            scan(onlyAddress = address)
            return
        }
        endScan()
        freshSession()
        manager.connect(direct, name)
    }

    /** VM teardown. */
    fun close() {
        bleScanner.cancel(SCAN_LABEL)
        manager.disconnect()
        manager.close()
    }

    private companion object {
        const val SCAN_LABEL = "Thermometer"
    }
}
