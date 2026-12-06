package coffee.crema.ui

import coffee.crema.core.MmrRegister
import coffee.crema.core.ShotMachine
import coffee.crema.decent.DecentSync
import coffee.crema.decent.decentModelName
import coffee.crema.history.ShotRow
import coffee.crema.history.isBrewLog
import coffee.crema.visualizer.SyncLogEntry
import coffee.crema.visualizer.VisualizerSync
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex

/** A one-time offer to upload existing shots to a destination that just became able to take them. */
data class CatchUpOffer(val destination: UploadTargetId, val count: Int)

/**
 * Everything the Sharing / History UI reads about cloud destinations, derived
 * here so composables never call into the ViewModel to compute it.
 */
data class SharingUiState(
    /** Shown inline in Settings → Sharing; dismissed or acted on. */
    val catchUpOffer: CatchUpOffer? = null,
    /** True while a catch-up / "Upload N" pass runs (one shared drain). */
    val catchUpBusy: Boolean = false,
    /** Per shot id: the destinations + their state (menu row, pip, view / share links). */
    val uploadTargets: Map<String, List<UploadTarget>> = emptyMap(),
    /** Distinct shots missing from at least one enabled destination — the "Upload N" count. */
    val missingUploadTotal: Int = 0,
    /** Machine shots no upload can take, because they have no telemetry. */
    val noTelemetryShots: Int = 0,
    /** Visualizer's backlog, whether or not uploads are held: what a different account is asked to take. */
    val visualizerUnsent: Int = 0,
    /** Shot ids with an upload in flight to any destination. */
    val uploadingShotIds: Set<String> = emptySet(),
    /** The connected DE1's serial, once read. */
    val connectedSerial: String? = null,
    /** Is [connectedSerial] registered on the linked Decent account? Null = no DE1 serial or no account. */
    val connectedSerialOnDecent: Boolean? = null,
    /** "Recent activity" across destinations, newest first. */
    val syncLog: List<SyncLogEntry> = emptyList(),
)

/**
 * The sharing coordination across cloud destinations (Visualizer, the Decent
 * account) — split out of MainViewModel the way [LibraryController] is. Owns:
 * the capture-time fan-out + the one-notice-per-shot batch, the History menu
 * push, the cross-destination backlog ("Upload N") and the catch-up offer
 * (one shared drain lock), the derived [SharingUiState], and the connected
 * machine's identity for Decent.
 *
 * Destinations are driven through [UploadDestination], keyed by
 * [UploadTargetId] — adding one is a new entry in [destinations], not a new
 * branch here.
 */
class SharingController(
    private val scope: CoroutineScope,
    private val visualizer: VisualizerSync,
    decent: DecentSync,
    /** The live UI snapshot (the destination mirrors, the DE1 info). */
    private val uiFlow: StateFlow<MainUiState>,
    /** Synchronously update the UI snapshot (the VM's `_ui.update`). */
    private val updateUi: ((MainUiState) -> MainUiState) -> Unit,
    /** Surface a user-facing message (the VM's snackbar channel). */
    private val notify: (String) -> Unit,
    /** Model-register → name (core `machineModelName`), injectable for tests. */
    private val modelName: (UInt?) -> String? = { decentModelName(it) },
    /**
     * Every row as the history's store holds it, read in one go (#310 A3a):
     * the backlogs, their counts and each row's targets are worked out from
     * this, never from the view.
     */
    private val syncRows: () -> List<ShotRow>,
    /** Bumped whenever [syncRows] changes: the derived state follows it. */
    private val syncRowsVersion: () -> kotlinx.coroutines.flow.Flow<Long>,
    /**
     * Whether the rows have landed ([LibraryController.rowsReadyFlow]): the
     * destinations' `shotsSettled`, which the counts read, follows it, so the
     * derived state does too. Without it a derivation that ran just before the
     * rows landed kept "not settled" (every count 0) until some other change.
     */
    private val rowsSettled: () -> kotlinx.coroutines.flow.Flow<Boolean> = { kotlinx.coroutines.flow.flowOf(true) },
) {
    val destinations: List<UploadDestination> = listOf(visualizer, decent)

    private fun destination(id: UploadTargetId): UploadDestination = destinations.first { it.id == id }

    private val outcomes = UploadOutcomeCollector(scope) { _, message -> notify(message) }

    /** Settings catch-up and History "Upload N" share this: one drain at a time. */
    private val drainLock = Mutex()

    init {
        for (d in destinations) {
            d.onUploadOutcome = { shotId, outcome -> outcomes.report(shotId, d.id, outcome) }
        }
    }

    private fun sharing(transform: (SharingUiState) -> SharingUiState) =
        updateUi { it.copy(sharing = transform(it.sharing)) }

    // ── Derived state ───────────────────────────────────────────────────────

    private data class Inputs(
        val rows: List<ShotRow>,
        val visualizer: VisualizerSync.UiState,
        val decent: DecentSync.UiState,
        val serial: String?,
        val shotsSettled: Boolean,
    )

    private data class Derived(
        val targets: Map<String, List<UploadTarget>>,
        val missing: Int,
        val noTelemetry: Int,
        val visualizerUnsent: Int,
        val uploading: Set<String>,
        val serial: String?,
        val serialOnDecent: Boolean?,
        val log: List<SyncLogEntry>,
    )

    /** Keep [SharingUiState]'s derived fields current. Call once from the VM's init. */
    fun start() {
        scope.launch {
            // The store's rows change apart from the UI state (a save landing), and
            // the UI state apart from them (a sign-in): either works it out again.
            // So does the rows landing, which the counts' `shotsSettled` reads.
            uiFlow.combine(syncRowsVersion()) { ui, _ -> ui }
                .combine(rowsSettled()) { ui, _ -> ui }
                .map { Inputs(syncRows(), it.visualizer, it.decent, connectedSerial(it), visualizer.shotsSettled) }
                // Rows by identity: the store's list is new whenever a row changes,
                // and a deep compare of every shot on each state change would cost
                // more than the recompute it saves.
                .distinctUntilChanged { a, b ->
                    a.rows === b.rows && a.visualizer == b.visualizer && a.decent == b.decent &&
                        a.serial == b.serial && a.shotsSettled == b.shotsSettled
                }
                .map { derive(it) }
                .flowOn(Dispatchers.Default)
                .collect { d ->
                    sharing {
                        it.copy(
                            uploadTargets = d.targets,
                            missingUploadTotal = d.missing,
                            noTelemetryShots = d.noTelemetry,
                            visualizerUnsent = d.visualizerUnsent,
                            uploadingShotIds = d.uploading,
                            connectedSerial = d.serial,
                            connectedSerialOnDecent = d.serialOnDecent,
                            syncLog = d.log,
                        )
                    }
                }
        }
    }

    private fun derive(i: Inputs): Derived = Derived(
        targets = i.rows.associate { it.id to uploadTargetsFor(it, destinations) },
        missing = missingUploadTotal(i.rows, destinations),
        noTelemetry = i.rows.count(visualizer::noTelemetry),
        visualizerUnsent = visualizer.unsent(i.rows).size,
        uploading = i.visualizer.uploadingShotIds + i.decent.uploadingShotIds,
        serial = i.serial,
        serialOnDecent = if (i.serial == null || !i.decent.linked) null else i.serial in i.decent.serials,
        log = (i.visualizer.log + i.decent.log).sortedByDescending { it.at }.take(LOG_CAP),
    )

    private fun connectedSerial(ui: MainUiState): String? =
        ui.de1MachineInfo[MmrRegister.SerialNumber]?.takeIf { it != 0u }?.toString()

    /**
     * The connected DE1 answered its serial read with 0 — older DE1s do
     * (Decenza `6c83ca06`). Unknown, so nothing is uploaded under it; the
     * Decent upload says why instead of "connect the machine".
     */
    fun liveSerialUnreadable(): Boolean = uiFlow.value.de1MachineInfo[MmrRegister.SerialNumber] == 0u

    /**
     * The connected DE1's identity (#84): serial from the connect-time MMR
     * sweep, the CPU firmware build number, the model name. Null until the
     * serial has been read.
     */
    fun liveMachine(): ShotMachine? {
        val ui = uiFlow.value
        val serial = connectedSerial(ui) ?: return null
        val info = ui.de1MachineInfo
        return ShotMachine(
            serialNumber = serial,
            // decaid's `machine.firmwareVersion` is the CPU build number alone
            // ("1352"), not the Version label; 0 = not reported yet → omitted.
            firmwareVersion = info[MmrRegister.FirmwareVersion]?.takeIf { it != 0u }?.toString(),
            model = modelName(info[MmrRegister.MachineModel]),
        )
    }

    // ── Pushes ──────────────────────────────────────────────────────────────

    /** Capture-time push to every armed destination; ONE notice for those that actually fired. */
    fun autoUpload(shot: ShotRow) {
        // Brew Log rows (issue #10) are local-only: no destination, no notice.
        if (shot.isBrewLog) return
        outcomes.open(shot.id)
        val fired = destinations.filter { it.maybeAutoUpload(shot) }.map { it.id }
        outcomes.seal(shot.id, fired)
    }

    /** Push one shot to the destinations the menu picked (a re-upload where it already is) — one notice. */
    fun uploadShotTo(shot: ShotRow, targets: List<UploadTarget>) {
        if (shot.isBrewLog) return
        outcomes.open(shot.id)
        val fired = targets.filter { t -> destination(t.id).pushShot(shot, replace = t.uploaded) }.map { it.id }
        outcomes.seal(shot.id, fired)
    }

    // ── Catch-up offer (Settings → Sharing) ─────────────────────────────────

    /**
     * Offer the backlog to a destination that just became able to take it (a
     * sign-in, the auto-upload toggle). Reads the destination's own persisted
     * state, so it is right even before the UI mirror catches up.
     */
    fun offerCatchUp(id: UploadTargetId) {
        val d = destination(id)
        if (!d.enabled) return
        val count = d.unsent(syncRows()).size
        if (count > 0) sharing { it.copy(catchUpOffer = CatchUpOffer(id, count)) }
    }

    fun dismissCatchUp() = sharing { it.copy(catchUpOffer = null) }

    /** A destination's auto-upload toggle; turning it on offers the backlog once it is stored. */
    fun setAutoUpload(id: UploadTargetId, enabled: Boolean) {
        scope.launch {
            destination(id).setAutoUploadNow(enabled)
            if (enabled) offerCatchUp(id)
        }
    }

    /** Run the offered catch-up for its destination, then clear the offer. */
    fun runCatchUp() {
        val offer = uiFlow.value.sharing.catchUpOffer ?: return
        drain(setOf(offer.destination), clearOffer = true)
    }

    /** Push the whole backlog to every enabled destination, one summary notice. */
    fun uploadMissing() {
        drain(missingUploadCounts(syncRows(), destinations).keys, clearOffer = false)
    }

    private fun drain(ids: Set<UploadTargetId>, clearOffer: Boolean) {
        if (ids.isEmpty() || !drainLock.tryLock()) return
        sharing { it.copy(catchUpBusy = true) }
        scope.launch {
            try {
                val parts = mutableListOf<String>()
                for (d in destinations.filter { it.id in ids }) {
                    // Each pass reads the store fresh: an earlier destination's
                    // pass may have stamped ids the next one should see.
                    val r = d.uploadUnsentNow(syncRows())
                    if (r.attempted > 0 || r.stopped != null || r.note != null) parts += summarize(d.id, r)
                }
                if (parts.isNotEmpty()) notify("Uploaded ${parts.joinToString(", ")}")
            } finally {
                sharing { it.copy(catchUpBusy = false, catchUpOffer = if (clearOffer) null else it.catchUpOffer) }
                drainLock.unlock()
            }
        }
    }

    private fun summarize(id: UploadTargetId, r: DrainResult): String = buildString {
        append("${r.uploaded} to ${id.displayName}")
        if (r.failed > 0) append(" (${r.failed} failed)")
        if (r.skipped > 0) append(" (${r.skipped} skipped)")
        r.stopped?.let { append(" — stopped: $it") }
        r.note?.let { append(" — $it") }
    }

    private companion object {
        const val LOG_CAP = 20
    }
}
