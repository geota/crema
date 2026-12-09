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

    fun begin(role: ScaleRole, prefixes: List<String>) {
        if (_state.value != null) return
        val session = ++generation
        _state.value = State(role, session)
        scan = scope.launch {
            try {
                withTimeoutOrNull(timeoutMs) {
                    transport.scan { name -> prefixes.any { name.startsWith(it, ignoreCase = true) } }
                        .collect { match ->
                            if (generation != session) return@collect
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
        if (!available(role, match.device.address) || !connect(role, match)) {
            _state.value = _state.value?.copy(
                candidates = matches.values.map { Candidate(it.device.address, it.name, available(role, it.device.address), unavailableReason(role, it.device.address)) },
                message = "That scale is no longer available.",
            )
            return
        }
        cancel()
    }

    fun cancel() {
        ++generation
        scan?.cancel()
        scan = null
        matches.clear()
        _state.value = null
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

/** Assignment edits are only offered when the machine is quiet. A missing link
 * is fine; a connected machine whose state is not yet known is not. */
internal fun MainUiState.scaleAssignmentIdle(): Boolean = !shotInProgress && !shotStarting &&
    guidedBrew.phase !in MainViewModel.RECIPE_RUN_PHASES &&
    (bleState != coffee.crema.ble.De1BleManager.State.READY ||
        machineStateName in setOf(coffee.crema.core.MachineState.Idle, coffee.crema.core.MachineState.Sleep))

internal data class ScaleIdentification(
    val role: ScaleRole, val address: String, val name: String,
    val otherAddress: String?, val otherName: String?,
)
