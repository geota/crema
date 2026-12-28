package coffee.crema.ui

import android.os.SystemClock
import coffee.crema.core.CalibrationPoint
import coffee.crema.core.CremaBridge
import coffee.crema.core.Event
import coffee.crema.core.MmrRegister
import coffee.crema.core.SteamCalibrationSummary
import coffee.crema.core.SteamMilkView
import coffee.crema.core.SteamStepTime
import coffee.crema.settings.SteamCalibrationStore
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

/**
 * Steam from milk weight on this device (#848). The core weighs, computes and
 * writes the steam time; this keeps its view in [MainUiState.steamMilk], saves
 * the calibration and the recorded stops on each change, and turns the
 * calibration sheet's taps into core calls. A remote's own core says nothing
 * here: it shows the hub's view and changes nothing.
 */
internal class SteamMilkController(
    private val scope: CoroutineScope,
    private val lane: CoreLane,
    private val bridge: CremaBridge,
    private val store: SteamCalibrationStore,
    private val uiState: () -> MainUiState,
    private val updateUi: ((MainUiState) -> MainUiState) -> Unit,
    /** The view or the calibrated flows changed: what a Steam step's time comes from. */
    private val changed: () -> Unit = {},
    private val log: (String) -> Unit,
    private val elapsedMs: () -> Long = SystemClock::elapsedRealtime,
    private val wallMs: () -> Long = System::currentTimeMillis,
) {
    init {
        lane.on<Event.SteamFromMilk> { e ->
            if (remote()) return@on
            val view = e.content.view
            val appliedAt = view.appliedAtMs?.let { wallMs() - (elapsedMs() - it) }
            update { it.copy(view = view, appliedAtWallMs = appliedAt, draft = it.draft?.weighed(view)) }
            // The run may have moved since the core said this.
            runChanged()
            refreshPoints()
        }
        // The points are the connected DE1's. Its serial needn't change the
        // view: with no milk weighed, the core sends none.
        lane.on<Event.MmrValue> { e ->
            if (e.content.register == MmrRegister.SerialNumber && !remote()) refreshPoints()
        }
        lane.on<Event.SteamStopRecorded> { e ->
            if (remote()) return@on
            update { it.copy(lastStop = e.content.record, draft = it.draft?.steamed(e.content.record)) }
            refreshPoints()
        }
        lane.on<Event.SteamCalibrationChanged> {
            if (remote()) return@on
            refreshPoints()
            scope.launch {
                runCatching { store.save(bridge::steamCalibrationJson) }
                    .onFailure { log("Steam calibration save failed: ${it.message}") }
            }
        }
    }

    private fun remote() = uiState().mirror != null

    private fun update(edit: (SteamMilkUi) -> SteamMilkUi) {
        val was = uiState().steamMilk
        updateUi { it.copy(steamMilk = edit(it.steamMilk)) }
        val now = uiState().steamMilk
        if (now.view != was.view || now.calibration != was.calibration) changed()
    }

    /** Read the recipe's next Steam step again: a tap on the run or its end sends no event for it (#1207). */
    fun runChanged() {
        if (remote()) return
        val view = runCatching { coreJson.decodeFromString(SteamMilkView.serializer(), bridge.steamFromMilkViewJson()) }
            .getOrElse { return log("Steam step read failed: ${it.message}") }
        // With no event from the core yet (an idle DE1, no scale), this is the first view.
        if (view.step != uiState().steamMilk.view?.step) update { it.copy(view = it.view?.copy(step = view.step) ?: view) }
    }

    /** The stored calibration into the core, at startup. */
    suspend fun seed() = store.seed { document -> lane.deliver(bridge.loadSteamCalibrationJson(document)) }

    /** Read the connected DE1's calibrated flows again, timed for the example milk. */
    fun refreshPoints() {
        fun read(milkG: Float?) = coreJson.decodeFromString(SteamCalibrationSummary.serializer(), bridge.steamCalibrationSummaryJson(milkG))
        runCatching {
            val example = uiState().steamMilk.copy(calibration = read(null)).exampleMilkG
            val summary = read(example)
            update { it.copy(calibration = summary) }
        }.onFailure { log("Steam calibration read failed: ${it.message}") }
    }

    /** Save [point] to the connected DE1's calibration. The core's reason when it refuses, else null. */
    fun addPoint(point: CalibrationPoint): String? {
        if (remote()) return null
        val output = runCatching { bridge.addSteamCalibrationPoint(coreJson.encodeToString(CalibrationPoint.serializer(), point)) }
            .getOrElse {
                log("Steam calibration point refused: ${it.message}")
                return it.message ?: "Couldn't save this point."
            }
        lane.deliver(output)
        // A DE1 whose serial reads 0 changes without an event.
        refreshPoints()
        return null
    }

    /** Remove the connected DE1's point made at [atMs]. */
    fun removePoint(atMs: Long) {
        if (remote()) return
        lane.route("Remove steam calibration point", then = ::refreshPoints) { bridge.removeSteamCalibrationPoint(atMs) }
    }

    /** −5 s: end the running steam 5 s sooner. */
    fun stopSooner() = lane.route("Stop steam 5 s sooner") { bridge.steamStopSooner() }

    /** Top up: the next steam runs 5 s. */
    fun topUp() = lane.route("Top up steam") { bridge.steamTopUp() }

    fun openCalibration() {
        if (remote() || uiState().steamMilk.sheetOpen) return
        refreshPoints()
        update { it.copy(draft = SteamCalibrationDraft(openedAtMs = wallMs()).weighed(it.view)) }
        lane.route("Calibration timer on") { bridge.setSteamCalibrating(true) }
    }

    /** The user typed in the sheet, or picked how hot the milk was. */
    fun editCalibration(edit: (SteamCalibrationDraft) -> SteamCalibrationDraft) = update { it.copy(draft = it.draft?.let(edit)) }

    /** The DE1 went away, and its points with it. */
    fun onDe1Dropped() {
        if (!remote()) refreshPoints()
    }

    /** A DE1 is ready. A disconnect ended the timer, and a sheet still open asks this DE1 for it. */
    fun onDe1Ready() {
        val steam = uiState().steamMilk
        if (!remote() && steam.sheetOpen && steam.view?.calibrating == null) {
            lane.route("Calibration timer on") { bridge.setSteamCalibrating(true) }
        }
    }

    /** The sheet is gone, whichever way: the DE1's timer goes back to the user's time. */
    fun closeCalibration() {
        if (!uiState().steamMilk.sheetOpen) return
        update { it.copy(draft = null) }
        lane.route("Calibration timer off") { bridge.setSteamCalibrating(false) }
    }

    /** How long [milkG] would steam with [point] saved, seconds. */
    fun preview(point: CalibrationPoint, milkG: Float): Float? =
        runCatching { bridge.steamCalibrationPreview(coreJson.encodeToString(CalibrationPoint.serializer(), point), milkG) }.getOrNull()

    /** What a recipe's Steam step (as stored) would steam for on this DE1 (#856); null on a remote, whose own core has no DE1. */
    fun stepPreview(stepJson: String): SteamStepTime? = if (remote()) null else runCatching {
        bridge.steamStepPreview(stepJson)?.let { coreJson.decodeFromString(SteamStepTime.serializer(), it) }
    }.onFailure { log("Steam step time failed: ${it.message}") }.getOrNull()

    /** Erase all data, the memory half: an empty document in the core. */
    fun eraseInMemory() {
        closeCalibration()
        lane.route("Clear steam calibration") { bridge.loadSteamCalibrationJson(null) }
        update { SteamMilkUi(view = it.view, appliedAtWallMs = it.appliedAtWallMs) }
    }
}
