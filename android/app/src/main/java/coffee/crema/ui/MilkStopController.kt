package coffee.crema.ui

import coffee.crema.core.CremaBridge
import coffee.crema.core.Event
import coffee.crema.core.MilkProbeStatus
import coffee.crema.settings.MilkStopAnswer
import coffee.crema.settings.MilkStopStore
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

/**
 * Whether a milk probe may stop steam (#857, decision X57). Nobody is asked
 * until a probe first reads. Until the answer is yes the core gets no target,
 * so the timer stops every steam; taking the yes back takes the target away at
 * once, also mid-steam. A remote asks nothing: its hub has the probe.
 */
internal class MilkStopController(
    private val scope: CoroutineScope,
    private val lane: CoreLane,
    private val bridge: CremaBridge,
    private val store: MilkStopStore,
    private val uiState: () -> MainUiState,
    private val updateUi: ((MainUiState) -> MainUiState) -> Unit,
    private val log: (String) -> Unit,
    /** The hand brews' "stop pouring" cue, if their sounds are on. */
    private val cue: () -> Unit,
) {
    /** Lane-owned: where the probe last stood. */
    private var status: MilkProbeStatus? = null

    init {
        // "Stop now": Crema can't stop this machine itself.
        lane.on<Event.MilkProbe> { e ->
            val was = status
            status = e.content.view.status
            if (status == MilkProbeStatus.StopNow && was != status && uiState().mirror == null) cue()
        }
    }

    /** The stored answer, at startup and before the DE1's connect. */
    suspend fun seed() {
        val answer = store.load()
        updateUi { it.copy(milkStop = MilkStopUi(answer, loaded = true)) }
        push()
    }

    /** Give the core the answer; also on each DE1 connect, as a disconnect resets it. */
    fun push() {
        val answer = uiState().milkStop.answer
        lane.route("Milk probe stop") { bridge.setMilkStopTarget(answer.atC.takeIf { answer.stop == true }) }
    }

    /** Yes or no. */
    fun allow(stop: Boolean) = change { it.copy(stop = stop) }

    fun stopAt(atC: Float) = change { it.copy(atC = atC.coerceIn(MilkStopAnswer.LEAST_C, MilkStopAnswer.MOST_C)) }

    private fun change(edit: (MilkStopAnswer) -> MilkStopAnswer) {
        if (uiState().mirror != null || !uiState().milkStop.loaded) return
        updateUi { it.copy(milkStop = it.milkStop.copy(answer = edit(it.milkStop.answer))) }
        push()
        scope.launch {
            runCatching { store.save { uiState().milkStop.answer } }.onFailure { log("Milk probe answer save failed: ${it.message}") }
        }
    }

    /** Erase all data, the memory half: nobody has answered. */
    fun eraseInMemory() {
        updateUi { it.copy(milkStop = MilkStopUi(loaded = true)) }
        push()
    }
}
