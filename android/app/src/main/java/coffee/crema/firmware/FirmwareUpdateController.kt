package coffee.crema.firmware

import androidx.core.content.edit
import coffee.crema.core.FirmwareArtifact
import coffee.crema.core.FirmwareImageCheck
import coffee.crema.core.FlashBlocker
import coffee.crema.core.FlashPhase
import coffee.crema.core.FlashShellConditions
import coffee.crema.core.FlashStartError
import coffee.crema.core.FlashStatus
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.flow.updateAndGet
import kotlinx.coroutines.launch

/*
 * The state behind Settings → Machine → "Update firmware…" (alpha) — the
 * twin of the web's `$lib/firmware/firmware-update.svelte.ts`:
 * alpha warning → choose a build → download it and verify it against the
 * core's pinned manifest → type UPDATE → flash (progress, confirmed
 * cancel) → power-cycle (confirmed exit) → result / retry. The flash itself is
 * the core's state machine driven by [FirmwareFlashDriver]. A persisted marker
 * brings the power-cycle step (and its write lock) back after the process is
 * killed (audit M3).
 *
 * Android has no CORS: the image is downloaded straight from Decent's own
 * channel URL (the file de1app syncs), or build 1359 from Decenza's public
 * repository, and must match the manifest byte for byte. Nothing is bundled.
 */

/** The visible step of the flow. */
enum class FlowStep { Closed, Warning, Choose, Source, Confirm, Flash }

/** Everything the dialog renders. */
data class FirmwareFlowUi(
    val step: FlowStep = FlowStep.Closed,
    val acknowledged: Boolean = false,
    val artifacts: List<FirmwareArtifact> = emptyList(),
    val selectedId: String? = null,
    val downloading: Boolean = false,
    val downloadProgress: Float = 0f,
    val sourceProblem: String? = null,
    /** The bytes that passed verification, with the image they are: what the confirm step shows and starts. */
    val verified: VerifiedImage? = null,
    /**
     * The request the flow is on. A download writes only while it is still
     * this one, so one that was closed or left behind touches nothing.
     */
    val request: Int = 0,
    val blockers: List<FlashBlocker> = emptyList(),
    val status: FlashStatus? = null,
    val startProblem: String? = null,
    /** "Stop the update?" is showing. */
    val confirmingCancel: Boolean = false,
    /** "Exit without confirming the build?" is showing. */
    val confirmingExit: Boolean = false,
) {
    val selected: FirmwareArtifact? get() = artifacts.firstOrNull { it.id == selectedId }
    val running: Boolean get() = status?.phase in RUNNING_PHASES

    /** The flash holds the DE1 link: the shell skips its reconnect sweeps. */
    val holdsLink: Boolean get() = status?.locksWrites == true
}

/** [bytes] that the core verified to be [artifact]. */
class VerifiedImage(val artifact: FirmwareArtifact, val bytes: ByteArray)

/** Move on to a new request: the one before, and what it verified, are dropped. */
private fun FirmwareFlowUi.superseded() = copy(request = request + 1, verified = null, downloading = false)

/** The server answered, but not with the file. */
class FirmwareHttpException(val status: Int) : Exception("HTTP $status")

/** Fetches a URL's bytes ([onProgress] = received / expected). */
fun interface FirmwareFetcher {
    suspend fun fetch(url: String, expected: Long, onProgress: (Float) -> Unit): ByteArray
}

/** The core's manifest + validation (free FFI functions in production). */
interface FirmwareCatalog {
    fun offered(): List<FirmwareArtifact>

    /** The id of the image to select on opening, for the installed build. */
    fun preselected(installed: UInt?): String?
    fun validate(image: ByteArray): FirmwareImageCheck
}

/**
 * What survives a process death while the flash holds the DE1 (audit M3, r2
 * LOW 2 / LOW 7): the power-cycle wait (also written as soon as verify starts,
 * unconfirmed), or the deadline of an erase that may still be running — tied
 * to the DE1 it was for.
 */
data class FlashMarker(
    val build: UInt,
    val unconfirmed: Boolean,
    /** Wall-clock ms until which the DE1 may still be erasing; null = power-cycle wait. */
    val eraseHoldUntil: Long? = null,
    /**
     * Wall-clock ms until which the DE1 may still be verifying the image: a
     * restart before then restores the verify step ("don't switch it off"),
     * not the power-cycle step (report 06 #7).
     */
    val verifyHoldUntil: Long? = null,
    /** The DE1's Bluetooth address, when known. */
    val machine: String? = null,
    /** The DE1's serial number, when known. */
    val serial: UInt? = null,
)

/** The longest an erase can still be running (the core's `ERASE_TIMEOUT_MS`). */
internal const val ERASE_HOLD_MAX_MS = 60_000L

/** The longest the DE1 can still be verifying (the core's `VERIFY_TIMEOUT_MS`). */
internal const val VERIFY_HOLD_MAX_MS = 120_000L

/** Where the [FlashMarker] lives (SharedPreferences in the app). */
interface AwaitingMarkerStore {
    fun read(): FlashMarker?
    fun write(marker: FlashMarker)
    fun clear()
}

class FirmwareUpdateController(
    private val scope: CoroutineScope,
    private val core: FlashCorePort,
    private val catalog: FirmwareCatalog,
    private val fetcher: FirmwareFetcher,
    /** Link, ready, guided brew, power — what the shell knows. */
    private val conditions: () -> FlashShellConditions,
    /** The installed build (MMR `0x800010`), when read. */
    private val installedBuild: () -> UInt?,
    private val log: (String) -> Unit = {},
    private val markers: AwaitingMarkerStore? = null,
    /** The flash let go of the DE1 link (the shell runs what it skipped). */
    private val onRelease: () -> Unit = {},
    /** The connected DE1's Bluetooth address, or null. */
    private val machineId: () -> String? = { null },
    /** Wall clock (ms) for the persisted erase-hold deadline. */
    private val wallClock: () -> Long = System::currentTimeMillis,
    /** Whether the DE1 link is up right now. */
    private val linkUp: () -> Boolean = { false },
    /** A restore is running: a flash can't start under it (restore-safety §2). */
    private val restoreRunning: () -> Boolean = { false },
    driverFactory: ((FlashStatus?) -> Unit) -> FirmwareFlashDriver,
) {
    private val _ui = MutableStateFlow(FirmwareFlowUi())
    val ui: StateFlow<FirmwareFlowUi> = _ui.asStateFlow()

    private val driver: FirmwareFlashDriver = driverFactory(::onStatus)
    private var downloadJob: Job? = null

    /** The DE1 this flash is for (set at start, or from a restored marker). */
    @Volatile
    private var machine: String? = null

    /** The DE1 this flash is for (its Bluetooth address), or null when unknown. */
    val machineAddress: String? get() = machine?.takeIf { it.isNotBlank() }

    /** Called by the driver's status callback. */
    private fun onStatus(status: FlashStatus?) {
        val wasHeld = _ui.value.holdsLink
        // The flow stays on screen for as long as the flash holds the DE1:
        // it's the only place to watch, wait or Exit.
        _ui.update {
            it.copy(status = status, step = if (status?.locksWrites == true && it.step == FlowStep.Closed) FlowStep.Flash else it.step)
        }
        persist(status)
        if (wasHeld && status?.locksWrites != true) onRelease()
    }

    private fun persist(s: FlashStatus?) {
        val store = markers ?: return
        runCatching { markerFor(s, machine, wallClock())?.let(store::write) ?: store.clear() }
    }

    /** After a process restart: bring back the lock a flash held, and show it. */
    fun restore() = scope.launch {
        val m = markers?.read() ?: return@launch
        machine = m.machine
        val hold = m.eraseHoldUntil
        val status = if (hold != null) {
            val left = hold - wallClock()
            if (left <= 0) {
                markers.clear()
                return@launch
            }
            // A wall clock that jumped back can't stretch the hold past what an
            // erase can take (audit r3 LOW-1; the core clamps too).
            driver.restoreEraseHold(m.build, left.coerceAtMost(ERASE_HOLD_MAX_MS))
        } else if (m.verifyHoldUntil != null && m.verifyHoldUntil - wallClock() > 0) {
            // The DE1 may still be checking the image: wait out the rest of the
            // window before asking for the power-cycle (report 06 #7).
            driver.restoreVerifying(m.build, (m.verifyHoldUntil - wallClock()).coerceAtMost(VERIFY_HOLD_MAX_MS))
        } else {
            driver.restoreAwaiting(m.build, m.unconfirmed)
        }
        if (status != null) {
            driver.bindMachine(m.serial ?: 0u, m.machine)
            log("Firmware: restored the lock for build ${m.build} (${if (hold != null) "erase may still run" else "waiting for a restart"}, DE1 ${m.machine ?: "unknown"})")
            // Visible at once, not hidden behind Settings (audit r2 M-B).
            _ui.update { it.copy(step = FlowStep.Flash, status = status) }
            // Already connected (the link beat the restore): read the build now.
            if (linkUp()) onLinkRestored(machineId())
        }
    }

    /** Open — straight to the flash view when one exists. */
    fun open() = scope.launch {
        val status = driver.refresh()
        if (status != null) {
            _ui.update { it.copy(step = FlowStep.Flash, status = status) }
            return@launch
        }
        val artifacts = runCatching { catalog.offered() }.getOrDefault(emptyList())
        val selectedId = runCatching { catalog.preselected(installedBuild()) }.getOrNull()
        downloadJob?.cancel()
        _ui.update { FirmwareFlowUi(step = FlowStep.Warning, artifacts = artifacts, selectedId = selectedId, request = it.request + 1) }
    }

    /**
     * Close. Refused while the flash holds the DE1 (a transfer, an erase that
     * may still run, the power-cycle wait): the modal blocks the app until
     * the DE1 restarts or the user Exits. A finished, unlocked flash is
     * forgotten.
     */
    fun close() = scope.launch {
        val s = _ui.value
        if (s.running || s.holdsLink) return@launch
        downloadJob?.cancel()
        _ui.update { it.superseded() }
        if (s.status != null && !s.holdsLink) driver.dismiss()
        _ui.update { it.copy(step = FlowStep.Closed, confirmingCancel = false, confirmingExit = false) }
    }

    fun setAcknowledged(on: Boolean) = _ui.update { it.copy(acknowledged = on) }

    fun acceptWarning() = _ui.update { if (it.acknowledged) it.copy(step = FlowStep.Choose) else it }

    fun select(id: String) = _ui.update { it.superseded().copy(selectedId = id) }

    fun back() {
        downloadJob?.cancel()
        _ui.update {
            when (it.step) {
                FlowStep.Source, FlowStep.Confirm -> it.superseded().copy(step = FlowStep.Choose, sourceProblem = null)
                FlowStep.Choose -> it.copy(step = FlowStep.Warning)
                else -> it
            }
        }
    }

    /** Download the chosen build and verify it. */
    fun download() {
        downloadJob?.cancel()
        val now = _ui.updateAndGet {
            if (it.selected == null) it
            else it.superseded().copy(step = FlowStep.Source, downloading = true, downloadProgress = 0f, sourceProblem = null)
        }
        val artifact = now.selected ?: return
        downloadJob = scope.launch { downloadNow(artifact, now.request) }
    }

    /** Change the UI for [request], or not at all once the flow has moved on. */
    private fun updateFor(request: Int, change: (FirmwareFlowUi) -> FirmwareFlowUi) =
        _ui.update { if (it.request == request) change(it) else it }

    private suspend fun downloadNow(artifact: FirmwareArtifact, request: Int) {
        var problem: String? = "No download URL."
        for (url in artifact.urls) {
            val bytes = try {
                fetcher.fetch(url, artifact.byteLength.toLong()) { p -> updateFor(request) { it.copy(downloadProgress = p) } }
            } catch (c: CancellationException) {
                throw c
            } catch (e: Exception) {
                log("Firmware: download from $url failed: ${e.message}")
                problem = downloadProblem(artifact, e)
                continue
            }
            problem = verify(artifact, bytes)
            if (problem == null) {
                toConfirm(request, VerifiedImage(artifact, bytes))
                return
            }
            break
        }
        updateFor(request) { it.copy(downloading = false, sourceProblem = problem) }
    }

    /** null when [bytes] is the chosen image, else why not. */
    private fun verify(artifact: FirmwareArtifact, bytes: ByteArray): String? {
        if (bytes.size.toLong() > artifact.byteLength.toLong() * 2) {
            return "${serverName(artifact.channel)} is serving a file far too large to be DE1 firmware."
        }
        val check = catalog.validate(bytes)
        val found = check.artifact
        return when {
            !check.ok || found == null -> imageProblem(check, artifact.channel)
            found.id != artifact.id ->
                "This file is build ${found.build}, not build ${artifact.build}."
            else -> null
        }
    }

    private fun toConfirm(request: Int, verified: VerifiedImage) {
        val blockers = core.blockers(conditions())
        updateFor(request) { it.copy(step = FlowStep.Confirm, downloading = false, verified = verified, blockers = blockers) }
    }

    fun refreshBlockers() = _ui.update { it.copy(blockers = core.blockers(conditions())) }

    /**
     * Start the flash the user confirmed: the image with the id the confirm
     * step showed. The core refuses any other bytes.
     */
    fun start(confirmedId: String) = scope.launch {
        val ui = _ui.value
        val request = ui.request
        val image = ui.verified ?: return@launch
        if (restoreRunning()) {
            updateFor(request) { it.copy(step = FlowStep.Confirm, startProblem = "A restore is running. Try again when it's done.") }
            return@launch
        }
        val blockers = core.blockers(conditions())
        if (blockers.isNotEmpty()) {
            updateFor(request) { it.copy(step = FlowStep.Confirm, blockers = blockers) }
            return@launch
        }
        val shell = conditions()
        if (_ui.value.request != request) return@launch
        machine = machineId()
        when (val err = driver.start(image.bytes, confirmedId, shell)) {
            null -> {
                driver.bindMachine(0u, machine)
                _ui.update { it.copy(step = FlowStep.Flash, startProblem = null) }
            }
            is FlashStartError.Blocked ->
                updateFor(request) { it.copy(step = FlowStep.Confirm, blockers = err.content.blockers) }
            is FlashStartError.InvalidImage ->
                updateFor(request) { it.copy(step = FlowStep.Confirm, startProblem = "The firmware file failed verification.") }
            is FlashStartError.NotConfirmed ->
                updateFor(request) { it.copy(step = FlowStep.Confirm, startProblem = notConfirmed(err.content.build)) }
        }
    }

    /** Ask before cancelling (only while the core still allows it). */
    fun requestCancel() = _ui.update { if (it.status?.canCancel == true) it.copy(confirmingCancel = true) else it }

    fun keepUpdating() = _ui.update { it.copy(confirmingCancel = false) }

    fun confirmCancel() = scope.launch {
        _ui.update { it.copy(confirmingCancel = false) }
        driver.cancel()
    }

    /** Ask before exiting the power-cycle step without a confirmed build. */
    fun requestExit() = _ui.update { if (it.status?.canExit == true) it.copy(confirmingExit = true) else it }

    fun keepWaiting() = _ui.update { it.copy(confirmingExit = false) }

    fun confirmExit() = scope.launch {
        _ui.update { it.copy(confirmingExit = false) }
        if (driver.exit()) _ui.update { it.copy(step = FlowStep.Closed) }
    }

    /** After a failure: back to confirm with the same image (once the link is free). */
    fun retry() = scope.launch {
        if (_ui.value.holdsLink) return@launch
        val request = _ui.value.request
        driver.dismiss()
        val verified = _ui.value.verified
        if (verified == null) {
            updateFor(request) { it.copy(step = FlowStep.Choose) }
        } else {
            toConfirm(request, verified)
        }
    }

    /** Link events from the BLE manager's state. */
    fun onLinkLost() = driver.onLinkLost()

    /**
     * The DE1 link came up — any path: auto-reconnect, a manual connect, a
     * cold start. The core compares the DE1 with the one the flash is for on
     * every link-up: a different DE1 is not read and can neither satisfy the
     * wait nor release the lock (audit r3 LOW-2).
     */
    fun onLinkRestored(connected: String? = machineId()) = scope.launch {
        driver.onLinkRestored(connected.orEmpty())
    }
}

/** [AwaitingMarkerStore] over a private SharedPreferences file. */
/**
 * The marker to persist for [s], or null to clear: the power-cycle wait; the
 * verify phase as an unconfirmed wait (a kill there must still keep the lock,
 * audit r2 LOW 2); an erase that may still run, as a wall-clock deadline.
 */
internal fun markerFor(s: FlashStatus?, machine: String?, nowWallMs: Long): FlashMarker? {
    if (s == null || !s.locksWrites) return null
    val hold = s.eraseHoldMsLeft
    val serial = s.machineSerial
    return when {
        s.phase == FlashPhase.AwaitingPowerCycle -> FlashMarker(s.targetBuild, s.verifyUnconfirmed, machine = machine, serial = serial)
        s.phase == FlashPhase.Verifying -> FlashMarker(
            s.targetBuild,
            unconfirmed = true,
            verifyHoldUntil = s.verifyHoldMsLeft?.takeIf { it > 0u }?.let { nowWallMs + it.toLong() },
            machine = machine,
            serial = serial,
        )
        hold != null -> FlashMarker(s.targetBuild, false, eraseHoldUntil = nowWallMs + hold.toLong(), machine = machine, serial = serial)
        else -> null
    }
}

class SharedPrefsAwaitingMarkers(context: android.content.Context) : AwaitingMarkerStore {
    private val prefs = context.getSharedPreferences("crema.firmware", android.content.Context.MODE_PRIVATE)

    override fun read(): FlashMarker? {
        val build = prefs.getLong(KEY_BUILD, -1L)
        if (build !in 0L..UInt.MAX_VALUE.toLong()) return null
        return FlashMarker(
            build = build.toUInt(),
            unconfirmed = prefs.getBoolean(KEY_UNCONFIRMED, false),
            eraseHoldUntil = prefs.getLong(KEY_HOLD, -1L).takeIf { it >= 0 },
            verifyHoldUntil = prefs.getLong(KEY_VERIFY_HOLD, -1L).takeIf { it >= 0 },
            machine = prefs.getString(KEY_MACHINE, null),
            serial = prefs.getLong(KEY_SERIAL, -1L).takeIf { it in 1L..UInt.MAX_VALUE.toLong() }?.toUInt(),
        )
    }

    override fun write(marker: FlashMarker) {
        prefs.edit {
            putLong(KEY_BUILD, marker.build.toLong())
            putBoolean(KEY_UNCONFIRMED, marker.unconfirmed)
            if (marker.eraseHoldUntil != null) putLong(KEY_HOLD, marker.eraseHoldUntil) else remove(KEY_HOLD)
            if (marker.verifyHoldUntil != null) putLong(KEY_VERIFY_HOLD, marker.verifyHoldUntil) else remove(KEY_VERIFY_HOLD)
            if (marker.machine != null) putString(KEY_MACHINE, marker.machine) else remove(KEY_MACHINE)
            if (marker.serial != null) putLong(KEY_SERIAL, marker.serial.toLong()) else remove(KEY_SERIAL)
        }
    }

    override fun clear() {
        prefs.edit {
            remove(KEY_BUILD)
            remove(KEY_UNCONFIRMED)
            remove(KEY_HOLD)
            remove(KEY_VERIFY_HOLD)
            remove(KEY_MACHINE)
            remove(KEY_SERIAL)
        }
    }

    private companion object {
        const val KEY_BUILD = "flashMarker.v2.build"
        const val KEY_UNCONFIRMED = "flashMarker.v2.unconfirmed"
        const val KEY_HOLD = "flashMarker.v2.eraseHoldUntil"
        const val KEY_VERIFY_HOLD = "flashMarker.v2.verifyHoldUntil"
        const val KEY_MACHINE = "flashMarker.v2.machine"
        const val KEY_SERIAL = "flashMarker.v2.serial"
    }
}
