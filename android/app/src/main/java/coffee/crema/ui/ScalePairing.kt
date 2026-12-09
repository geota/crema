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
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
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

/** Known machine activity that supersedes a scale-assignment interaction. */
internal fun MainUiState.scaleAssignmentBusy(): Boolean = shotInProgress || shotStarting ||
    guidedBrew.phase in MainViewModel.RECIPE_RUN_PHASES ||
    machineStateName?.let { it != coffee.crema.core.MachineState.Idle && it != coffee.crema.core.MachineState.Sleep } == true

/** Assignment edits also wait for the first state on a connected machine. */
internal fun MainUiState.scaleAssignmentIdle(): Boolean = !scaleAssignmentBusy() &&
    (machineStateName != null || bleState != coffee.crema.ble.De1BleManager.State.READY)

internal data class ScaleIdentification(
    val session: Long, val role: ScaleRole, val address: String, val name: String,
    val otherAddress: String?, val otherName: String?,
)

/** A read-only physical identification link, never an operational role. */
internal interface ScaleIdentificationProbe {
    val match: BleTransport.ScanMatch
    val weight: StateFlow<Float?>
    val state: StateFlow<ScaleBleManager.State>
    suspend fun release(): Boolean
    fun close()
}

/** One physical-identification session at a time. Its modal disappears as
 * soon as the user confirms/cancels, independently of asynchronous release.
 * A machine-side start can therefore revoke an in-flight confirmation without
 * touching either operational link. Main-thread confined. */
internal class ScaleIdentificationFlow(
    private val scope: CoroutineScope,
    private val available: (ScaleRole, String) -> Boolean,
    private val attach: (ScaleRole, BleTransport.ScanMatch) -> Boolean,
    private val notifyUnavailable: () -> Unit,
) {
    private data class Session(
        val choice: ScaleIdentification,
        val probe: ScaleIdentificationProbe,
        var feed: Job? = null,
        var releasing: Boolean = false,
        var attachRequested: Boolean = false,
    )
    private var active: Session? = null
    private var generation = 0L
    val pending: Boolean get() = active != null
    private val _state = MutableStateFlow<ScaleIdentification?>(null)
    val state = _state.asStateFlow()
    private val _weight = MutableStateFlow<Float?>(null)
    val weight = _weight.asStateFlow()
    private val _ready = MutableStateFlow(false)
    val ready = _ready.asStateFlow()

    fun begin(role: ScaleRole, otherAddress: String?, otherName: String?, createProbe: () -> ScaleIdentificationProbe): Boolean {
        if (pending) return false
        val probe = createProbe()
        val choice = ScaleIdentification(++generation, role, probe.match.device.address, probe.match.name, otherAddress, otherName)
        val session = Session(choice, probe)
        active = session
        _state.value = choice
        session.feed = scope.launch {
            combine(probe.weight, probe.state) { weight, link -> weight to link }.collect { (weight, link) ->
                if (active !== session || session.releasing) return@collect
                _ready.value = link == ScaleBleManager.State.READY
                _weight.value = weight.takeIf { _ready.value }
            }
        }
        return true
    }

    fun confirm(choice: ScaleIdentification) {
        val session = active?.takeIf { it.choice.session == choice.session && !it.releasing } ?: return
        val probe = session.probe
        if (probe.state.value != ScaleBleManager.State.READY || probe.weight.value?.isFinite() != true ||
            !available(session.choice.role, session.choice.address)) return
        finish(session, confirm = true)
    }

    fun cancelRole(role: ScaleRole) {
        active?.choice?.takeIf { it.role == role }?.let { cancel(it) }
    }

    fun cancel(choice: ScaleIdentification? = null) {
        val session = active?.takeIf { choice == null || it.choice.session == choice.session } ?: return
        session.attachRequested = false
        if (!session.releasing) finish(session, confirm = false)
    }

    private fun clearPrompt(session: Session) {
        session.feed?.cancel()
        _state.value = null
        _ready.value = false
        _weight.value = null
    }

    private fun finish(session: Session, confirm: Boolean) {
        session.releasing = true
        session.attachRequested = confirm
        clearPrompt(session)
        scope.launch {
            try {
                val released = session.probe.release()
                val choice = session.choice
                if (session.attachRequested && active === session) {
                    // Nothing captured before the suspension authorizes a later
                    // attach. Check role/address and current idle/owner state again.
                    if (!released || !available(choice.role, choice.address) || !attach(choice.role, session.probe.match)) {
                        notifyUnavailable()
                    }
                }
            } finally {
                if (active === session) active = null
            }
        }
    }

    fun close() {
        val session = active ?: return
        active = null
        session.attachRequested = false
        clearPrompt(session)
        session.probe.close()
    }
}
