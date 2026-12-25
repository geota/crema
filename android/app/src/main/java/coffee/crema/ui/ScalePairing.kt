package coffee.crema.ui

import coffee.crema.ble.BleTransport
import coffee.crema.ble.ReconnectKicker
import coffee.crema.ble.ScaleBleManager
import coffee.crema.core.ScaleRole
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

/** One explicit scale chooser at a time. Discovery is another subscriber to the
 * transport's shared scan, not a link or a first-match [coffee.crema.ble.BleScanner]
 * want. Only a choice from this session can start a link. Main-thread confined. */
internal class ScalePairing(
    private val scope: CoroutineScope,
    private val transport: BleTransport,
    private val available: (ScaleRole, String) -> Boolean,
    private val connect: (ScaleRole, BleTransport.ScanMatch) -> Boolean,
    private val timeoutMs: Long = 15_000,
    private val unavailableReason: (ScaleRole, String) -> String? = { _, _ -> null },
    /** Release the previous link, if any, without changing its saved assignment. */
    private val prepare: suspend (ScaleRole) -> Boolean = { true },
    private val notifyUnavailable: () -> Unit = {},
) {
    data class Candidate(val address: String, val name: String, val available: Boolean = true, val unavailableReason: String? = null)
    data class State(
        val role: ScaleRole,
        val session: Long,
        val candidates: List<Candidate> = emptyList(),
        val scanning: Boolean = true,
        val message: String? = null,
    )

    private val _state = MutableStateFlow<State?>(null)
    val state = _state.asStateFlow()
    private val matches = linkedMapOf<String, BleTransport.ScanMatch>()
    private var scan: Job? = null
    private var generation = 0L
    private var attachment: Job? = null
    private var pendingRole: ScaleRole? = null
    val pending: Boolean get() = pendingRole != null

    fun begin(role: ScaleRole, prefixes: List<String>) {
        if (_state.value != null || pending) return
        val session = ++generation
        _state.value = State(role, session)
        scan = scope.launch {
            try {
                withTimeoutOrNull(timeoutMs) {
                    transport.scan { name -> prefixes.any { name.startsWith(it, ignoreCase = true) } }
                        .collect { match ->
                            if (generation != session || _state.value?.session != session) return@collect
                            matches[match.device.address.uppercase()] = match
                            _state.value = State(role, session, matches.values.map { Candidate(it.device.address, it.name, available(role, it.device.address), unavailableReason(role, it.device.address)) })
                        }
                }
                if (generation == session) _state.value = _state.value?.copy(scanning = false)
            } catch (e: CancellationException) {
                throw e
            } catch (_: Exception) {
                if (generation == session) _state.value = _state.value?.copy(scanning = false, message = "Bluetooth scan failed. Try again.")
            }
        }
    }

    fun choose(session: Long, address: String) {
        val state = _state.value?.takeIf { it.session == session } ?: return
        val role = state.role
        val match = matches[address.uppercase()] ?: return
        // Check again: the other role may have reconnected while the chooser
        // was open. The controller also checks the destination link's state.
        if (!available(role, match.device.address)) {
            _state.value = _state.value?.copy(
                candidates = matches.values.map { Candidate(it.device.address, it.name, available(role, it.device.address), unavailableReason(role, it.device.address)) },
                message = "That scale is no longer available.",
            )
            return
        }
        // The selection itself is confirmation. Close the dialog immediately;
        // retain only the exact selected handle while any old link releases.
        clearScan()
        pendingRole = role
        attachment = scope.launch {
            try {
                if (generation != session) return@launch
                val released = available(role, match.device.address) && prepare(role)
                if (generation != session) return@launch
                if (!released || !available(role, match.device.address) || !connect(role, match)) {
                    notifyUnavailable()
                }
            } catch (e: CancellationException) {
                throw e
            } catch (_: Exception) {
                if (generation == session) notifyUnavailable()
            } finally {
                if (generation == session) pendingRole = null
            }
        }
    }

    private fun clearScan() {
        scan?.cancel()
        scan = null
        matches.clear()
        _state.value = null
    }

    fun cancelRole(role: ScaleRole) {
        if (_state.value?.role == role || pendingRole == role) cancel()
    }

    fun cancel() {
        ++generation
        clearScan()
        pendingRole = null
        attachment?.cancel()
        attachment = null
    }
}

/** Only an unused destination slot is available for a new explicit choice. */
internal fun ScaleBleManager.canPair(): Boolean =
    state.value in setOf(ScaleBleManager.State.IDLE, ScaleBleManager.State.DISCONNECTED) &&
        reconnectPhase == ReconnectKicker.Phase.IDLE

internal fun ScaleBleManager.State.isConnectingScale(): Boolean = when (this) {
    ScaleBleManager.State.SCANNING, ScaleBleManager.State.CONNECTING,
    ScaleBleManager.State.DISCOVERING, ScaleBleManager.State.SUBSCRIBING -> true
    else -> false
}

/**
 * Machine activity that supersedes a scale-assignment interaction: a shot or a
 * flow the app starts (espresso, steam, hot water, flush), as on web. Between
 * recipe steps, during descale or any other idle-ish state, scales may change
 * (owner, 2026-12-09).
 */
internal fun MainUiState.scaleAssignmentBusy(): Boolean = shotInProgress || shotStarting ||
    machineStateName?.isAppStartedFlow() == true

/** Assignment edits also wait for the first state on a connected machine. */
internal fun MainUiState.scaleAssignmentIdle(): Boolean = !scaleAssignmentBusy() &&
    (machineStateName != null || bleState != coffee.crema.ble.De1BleManager.State.READY)
