package coffee.crema.ui

import coffee.crema.core.FlowCalProfileView
import coffee.crema.core.FlowCalShotLine
import coffee.crema.core.FlowCalView
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.serialization.json.Json

/**
 * The Android shell's side of flow calibration (#674): the core decides what
 * to write and when, and every state; this holds the core's latest
 * [FlowCalView], refreshes it on `FlowCalibrationChanged` (and the machine
 * events that move the chip), saves the ledger on each change, and turns the
 * user's taps into core actions with their confirms and Undo snackbars. The
 * open profile sheet lives here, so Settings, the Brew chip and shot detail
 * open the one sheet. The words come from the core.
 */
internal class FlowCalController(
    private val core: Core,
    private val deliver: (String) -> Unit,
    private val nameOf: (String) -> String,
    private val persist: () -> Unit,
    private val notify: (String) -> Unit,
    private val scaleConnected: () -> Boolean,
    private val log: (String) -> Unit,
    private val json: Json = coreJson,
    private val nowMs: () -> Long = System::currentTimeMillis,
) : coffee.crema.ui.components.FlowCalActions {
    /** The bridge calls the controller makes (the generated `CremaBridge`). */
    interface Core {
        fun flowCalViewJson(): String
        fun flowCalSetSwitch(on: Boolean, nowMs: ULong): String
        fun flowCalSetFixed(profileId: String, multiplier: Float?, nowMs: ULong): String
        fun flowCalSetMachineDefault(multiplier: Float, nowMs: ULong): String
        fun flowCalRelearn(profileId: String, nowMs: ULong): String
        fun flowCalUndo(profileId: String?, nowMs: ULong): String
        fun flowCalResolveAttention(keep: Boolean, nowMs: ULong): String
        fun flowCalDismissSuggestion(profileId: String): String
        fun flowCalTryAgain(): String
        fun flowCalShotLineJson(shotId: String, profileId: String?): String
    }

    /** A confirm the UI shows. */
    sealed interface Confirm {
        val title: String
        val body: String
        val confirmLabel: String

        data class TurnOn(override val body: String) : Confirm {
            override val title get() = "Turn on auto flow calibration?"
            override val confirmLabel get() = "Turn on"
        }

        data class Relearn(val profileId: String, override val title: String, override val body: String) : Confirm {
            override val confirmLabel get() = "Relearn"
        }
    }

    /** An Undo snackbar: [profileId] null undoes the machine default. */
    data class UndoOffer(val seq: Long, val message: String, val profileId: String?)

    data class Ui(
        val view: FlowCalView? = null,
        /** The profile whose sheet is open. */
        val sheet: String? = null,
        val confirm: Confirm? = null,
        val undo: UndoOffer? = null,
    )

    private val _ui = MutableStateFlow(Ui())
    val ui: StateFlow<Ui> = _ui.asStateFlow()
    private var seq = 0L

    private fun now(): ULong = nowMs().toULong()

    /** A core text with its names and dates filled in. */
    fun text(raw: String): String = FlowCalText.fill(raw, nameOf)

    private fun profile(id: String): FlowCalProfileView? = _ui.value.view?.profiles?.firstOrNull { it.profileId == id }

    /** Read the view again (any thread); announces Auto changes. */
    fun refresh() {
        val view = runCatching { json.decodeFromString(FlowCalView.serializer(), core.flowCalViewJson()) }
            .getOrElse {
                log("Flow calibration view failed: ${it.message}")
                return
            }
        val before = _ui.value.view
        _ui.update { it.copy(view = view) }
        announceAutoChanges(before, view)
    }

    /** `FlowCalibrationChanged`: refresh and save the ledger. */
    fun onChanged() {
        refresh()
        persist()
    }

    fun open(profileId: String) = _ui.update { it.copy(sheet = profileId) }
    override fun close() = _ui.update { it.copy(sheet = null) }
    fun dismissConfirm() = _ui.update { it.copy(confirm = null) }
    fun consumeUndo(seq: Long) = _ui.update { if (it.undo?.seq == seq) it.copy(undo = null) else it }

    private fun remote(): Boolean = _ui.value.view?.remote == true

    /** Run an action, deliver its output, refresh. */
    private fun run(label: String, action: () -> String): Boolean {
        if (remote()) return false
        val raw = runCatching(action).getOrElse {
            log("$label failed: ${it.message}")
            return false
        }
        deliver(raw)
        refresh()
        return true
    }

    private fun busySuffix(): String {
        val view = _ui.value.view ?: return ""
        val note = view.copy?.busyNote ?: return ""
        return if (view.applying != null) " $note" else ""
    }

    private fun offerUndo(message: String, profileId: String?) {
        seq += 1
        _ui.update { it.copy(undo = UndoOffer(seq, message, profileId)) }
    }

    override fun undo(profileId: String?) {
        run("Flow calibration undo") { core.flowCalUndo(profileId, now()) }
    }

    /** Turn Auto on (asks first, §9.6.4) or off. */
    fun setSwitch(on: Boolean) {
        val view = _ui.value.view ?: return
        if (remote()) return
        if (on) {
            _ui.update { it.copy(confirm = Confirm.TurnOn(text(view.copy?.turnOnBody ?: ""))) }
            return
        }
        if (run("Flow calibration switch") { core.flowCalSetSwitch(false, now()) }) {
            (_ui.value.view ?: view).copy?.switchOffToast?.let(notify)
        }
    }

    /** The user confirmed the open dialog. */
    fun confirm() {
        val c = _ui.value.confirm ?: return
        _ui.update { it.copy(confirm = null) }
        when (c) {
            is Confirm.TurnOn -> run("Flow calibration switch") { core.flowCalSetSwitch(true, now()) }
            is Confirm.Relearn -> if (run("Flow calibration relearn") { core.flowCalRelearn(c.profileId, now()) }) {
                profile(c.profileId)?.copy?.relearnToast?.let { offerUndo(text(it) + busySuffix(), c.profileId) }
            }
        }
    }

    /** Set a profile's Fixed value (null: back to Auto or the machine default). */
    override fun setFixed(profileId: String, multiplier: Float?) {
        if (!run("Flow calibration fixed") { core.flowCalSetFixed(profileId, multiplier, now()) }) return
        if (multiplier == null) return
        profile(profileId)?.copy?.fixedToast?.let { offerUndo(text(it) + busySuffix(), profileId) }
    }

    /** Set the machine default (after its type-to-confirm). */
    fun setMachineDefault(multiplier: Float) {
        run("Flow calibration machine default") { core.flowCalSetMachineDefault(multiplier, now()) }
    }

    /** Relearn a profile (asks first, §9.6.5). */
    override fun relearn(profileId: String) {
        if (remote()) return
        val copy = profile(profileId)?.copy
        _ui.update {
            it.copy(
                confirm = Confirm.Relearn(
                    profileId,
                    text(copy?.relearnTitle ?: "Relearn?"),
                    text(copy?.relearnBody ?: ""),
                ),
            )
        }
    }

    override fun resolveAttention(keep: Boolean) {
        run("Flow calibration attention") { core.flowCalResolveAttention(keep, now()) }
    }

    fun dismissSuggestion(profileId: String) {
        run("Flow calibration suggestion") { core.flowCalDismissSuggestion(profileId) }
    }

    override fun tryAgain() {
        run("Flow calibration try again") { core.flowCalTryAgain() }
    }

    /** What the shot line adds for a stored shot (read-only), names filled. */
    fun shotLine(shotId: String, profileId: String?): String = runCatching {
        text(json.decodeFromString(FlowCalShotLine.serializer(), core.flowCalShotLineJson(shotId, profileId)).suffix)
    }.getOrDefault("")

    /** §9.6.3: an Undo snackbar for each Auto change since the last view. */
    private fun announceAutoChanges(before: FlowCalView?, after: FlowCalView) {
        if (before == null) return
        for (p in after.profiles) {
            val raw = p.copy?.autoToast ?: continue
            val prev = before.profiles.firstOrNull { it.profileId == p.profileId }
            if (prev != null && newestChange(prev) == newestChange(p)) continue
            offerUndo(text(raw), p.profileId)
        }
    }
}

/** A profile's newest flow-calibration change (its history, newest last). */
private fun newestChange(p: FlowCalProfileView): coffee.crema.core.FlowCalHistoryEntry? = p.history.getOrNull(p.history.size - 1)
