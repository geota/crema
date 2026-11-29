package coffee.crema.decent

import coffee.crema.core.ShotMachine
import coffee.crema.core.uploadRefusedShot
import coffee.crema.history.ShotMeta
import coffee.crema.history.ShotRow
import coffee.crema.history.StoredShot
import coffee.crema.history.BREW_LOG_UPLOAD_SKIP
import coffee.crema.history.isBrewLog
import coffee.crema.history.pulledFromVisualizer
import coffee.crema.sync.OwnStateGate
import coffee.crema.ui.DrainResult
import coffee.crema.ui.TelemetrySample
import coffee.crema.ui.UploadDestination
import coffee.crema.ui.UploadOutcome
import coffee.crema.ui.UploadOutcomeKind
import coffee.crema.ui.UploadTargetId
import coffee.crema.visualizer.SyncLogEntry
import coffee.crema.visualizer.shotMachineOf
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

/**
 * Decent account shot upload (geota/crema#84) — sign-in, the auto-upload
 * pref, and the per-shot push to decentespresso.com's shot history. A
 * self-contained controller like [coffee.crema.visualizer.VisualizerSync]:
 * its [state] is mirrored into `MainUiState.decent`, and the sharing
 * coordination drives it as an [UploadDestination].
 *
 * Gates for the automatic push, in order: an account is linked, auto-upload
 * is on, the shot is at least [MIN_SHOT_SECONDS] long (skips flushes — de1app
 * and decaid use the same floor), and a machine serial is known (stamped on
 * the shot, else the connected DE1 — never for a shot pulled from Visualizer,
 * which may have been pulled on another machine). A manual push skips the
 * auto-upload and length gates.
 *
 * One upload per shot at a time: a second request for a shot already in
 * flight returns without POSTing, and every push re-reads the shot from
 * history first. There is no retry loop here: retries (5xx / 408 / 429 and
 * transport failures, three attempts with backoff, `replace=1` on a resend
 * that may duplicate a stored shot) are the shared HTTP retry policy's job
 * (`net/HttpClients.kt`, applied by [DecentClient]), so each [DecentApi] call
 * returns the FINAL answer. An auth failure flags the account for
 * re-linking, but only when the token it was sent with is still the linked
 * one (a 401 for a login replaced mid-upload leaves the new login alone;
 * decaid `e6a440e1`); a permanent rejection joins [DecentState.rejectedShotIds] and
 * leaves the backlog; any other failure is recorded and reported.
 *
 * A 403 — the serial is not on the account (de1app `5b09f6aa`) — is neither:
 * the serial is remembered for the session and its later automatic / backlog
 * uploads are skipped without a POST, so the reason shows once; the shot stays
 * in the backlog for when the machine is added. A serial of `0` (older DE1s
 * report it) is unknown, never uploaded. A replace Decent answers `"duplicate"`
 * (it kept its earlier copy, Decenza `f5c3ce3e`) is reported, never recorded
 * as an upload.
 */
class DecentSync(
    private val store: DecentStateStore,
    private val client: DecentApi,
    private val scope: CoroutineScope,
    /** Build the ShotRecord JSON (the core converter, [decentShotRecordJson]). */
    private val buildRecord: (shot: StoredShot, machine: ShotMachine, fullSamples: List<TelemetrySample>?) -> String,
    /** The public shot page for a serial + server id (core `decentShotViewUrl`). */
    private val shotViewUrl: (serial: String?, decentId: String?) -> String?,
    /** Surface a user-facing message (the VM's snackbar channel). */
    private val notify: (String) -> Unit,
    /**
     * Persist a successful upload: stamp `decentId` onto the local shot, and
     * [machine] too when the upload used the connected DE1's identity (so its
     * share link names the right serial later).
     */
    private val onShotUploaded: (localId: String, decentId: String, machine: ShotMachine?) -> Unit,
    /** The connected DE1's identity, or null before its serial is known. */
    private val liveMachine: () -> ShotMachine?,
    /** Core's serial rule (`decentKnownSerial`): the serial, or null when blank / `0`. */
    private val knownSerial: (String?) -> String?,
    /** The connected DE1 answered its serial read with `0` (unknown) — for the skip reason. */
    private val liveSerialUnreadable: () -> Boolean = { false },
    /** The row as history holds it NOW (null = deleted). */
    private val currentShot: (localId: String) -> ShotRow?,
    /**
     * The shot whole, read just before every POST (#310 P4a): a row holds no
     * curve. Waits for the rows; null = no longer in history; throws when it
     * can't be read just now, which says nothing about the shot.
     */
    private val loadShot: suspend (localId: String) -> StoredShot?,
    /** The account was just linked — the moment to offer a catch-up of existing shots. */
    private val onLinked: () -> Unit = {},
    private val now: () -> Long = System::currentTimeMillis,
    /** Core `upload_refused_no_samples`: a machine shot with no telemetry doesn't go. */
    /** The core's upload refusal (`upload_refused_shot`): no telemetry, or a replay (#488 batch 6). */
    private val uploadRefused: (isBrewLog: Boolean, sampleCount: UInt?, replay: Boolean) -> Boolean = ::uploadRefusedShot,
) : UploadDestination {
    companion object {
        const val MIN_SHOT_SECONDS = 5

        /** The drain gives up after this many failures in a row (rejections and 5xx alike; web parity). */
        const val FAILURE_STREAK_LIMIT = 3

        /** Edit → replace debounce: the notes field fires per keystroke, stars in bursts (web parity). */
        const val EDIT_REPLACE_DEBOUNCE_MS = 1_500L

        /** Why an upload waits for the serial: the DE1 answered its serial read with 0 (web parity). */
        const val SERIAL_UNREAD_REASON = "Crema couldn’t read this DE1’s serial number yet"

        /** Why a shot isn't uploaded: it has no telemetry (web parity). */
        const val NO_SERIES_REASON = "This shot has no telemetry to upload"
        private const val LOG_CAP = 20
    }

    /** What the Settings / History UI binds to. */
    data class UiState(
        val linked: Boolean = false,
        /** The account email — also kept while [needsReauth] so "Sign in again" is prefilled. */
        val email: String? = null,
        val serials: List<String> = emptyList(),
        val autoUpload: Boolean = false,
        val needsReauth: Boolean = false,
        val lastUpload: DecentLastUpload? = null,
        /** True while a sign-in runs. */
        val busy: Boolean = false,
        /** Shot ids with an upload in flight. */
        val uploadingShotIds: Set<String> = emptySet(),
        /** `done to total` while the backlog drain runs; null otherwise. */
        val backlogProgress: Pair<Int, Int>? = null,
        /** The last sign-in failure, cleared on the next attempt. */
        val signInError: String? = null,
        /** Decent's "Recent activity" lines, newest first. */
        val log: List<SyncLogEntry> = emptyList(),
        /** Shots the server refused for good — out of the backlog until re-uploaded by hand. */
        val rejectedShotIds: Set<String> = emptySet(),
        /** True while "Send logs to Decent support" runs. */
        val appLogBusy: Boolean = false,
        /** The last log upload's result line, for the Diagnostics row. */
        val appLogResult: String? = null,
    )

    /** The log upload's core JSON (its input and body). */
    private val decentJson = kotlinx.serialization.json.Json { ignoreUnknownKeys = true }

    /** What "Send logs to Decent support" would send, shown before it goes. */
    data class AppLogPlan(val email: String, val serial: String, val firmware: String, val body: coffee.crema.core.DecentAppLogBody)

    private val _state = MutableStateFlow(UiState())
    val state: StateFlow<UiState> = _state.asStateFlow()

    @Volatile
    private var persisted = DecentState()
    private val persistMutex = Mutex()

    /** Holds everything that touches [persisted] until [load] has read the file. */
    private val ownState = OwnStateGate("Decent", notify)

    /** Shot ids with an upload running — checked and claimed atomically. */
    private val inFlight = HashSet<String>()

    /** One backlog pass at a time. */
    private val drainMutex = Mutex()

    /**
     * Serials Decent answered 403 for THIS session (de1app's
     * `unlinked_serials`). In memory only: the owner may add the machine at
     * any time, so a restart or a fresh sign-in tries again.
     */
    private val notOnAccountSerials = HashSet<String>()

    private fun isNotOnAccount(serial: String) = synchronized(notOnAccountSerials) { serial in notOnAccountSerials }

    private fun forgetNotOnAccount() = synchronized(notOnAccountSerials) { notOnAccountSerials.clear() }

    /** An edit's replace Decent kept its earlier copy for has been surfaced this session. */
    @Volatile
    private var notReplacedNotified = false

    override var onUploadOutcome: ((shotId: String, outcome: UploadOutcome) -> Unit)? = null

    /**
     * "Send logs to Decent support", step 1: the plan the confirm shows, or
     * why the logs can't go (no linked account, no serial). The serial is the
     * connected DE1's, else the account's one registered machine — the
     * plugin requires one (`plugin.tcl:258-262`).
     */
    fun appLogPlan(log: String, fromMs: Long?, appVersion: String, buildBody: (String) -> String): Result<AppLogPlan> {
        val p = persisted
        val email = p.email
        if (!p.linked || email == null || p.token == null) return Result.failure(IllegalStateException("Link your Decent account first."))
        if (p.needsReauth) return Result.failure(IllegalStateException("Sign in to your Decent account again first."))
        val live = liveMachine()
        val known = p.serials.mapNotNull { knownSerial(it) }
        val serial = knownSerial(live?.serialNumber) ?: known.singleOrNull()
            ?: return Result.failure(IllegalStateException("Connect your DE1 first, so the logs name its serial."))
        val input = coffee.crema.core.DecentAppLogInput(
            appVersion = appVersion, serial = serial, firmwareVersion = live?.firmwareVersion.orEmpty(),
            log = log, fromTs = fromMs?.let { it / 1000 }, nowS = now() / 1000,
        )
        return runCatching {
            val body = decentJson.decodeFromString(
                coffee.crema.core.DecentAppLogBody.serializer(),
                buildBody(decentJson.encodeToString(coffee.crema.core.DecentAppLogInput.serializer(), input)),
            )
            AppLogPlan(email, serial, live?.firmwareVersion.orEmpty(), body)
        }
    }

    /** Step 2, after the user confirmed: one POST, and the result line. */
    fun sendAppLog(plan: AppLogPlan) = scope.launch {
        val token = persisted.token
        if (token == null) {
            _state.update { it.copy(appLogResult = "Link your Decent account first.") }
            return@launch
        }
        _state.update { it.copy(appLogBusy = true, appLogResult = null) }
        val line = try {
            when (val r = client.uploadAppLog(plan.email, token, plan.body.json)) {
                coffee.crema.core.DecentAppLogReply.Sent ->
                    "Sent ${plan.body.lines} log line${if (plan.body.lines == 1u) "" else "s"} to Decent support."
                is coffee.crema.core.DecentAppLogReply.Rejected ->
                    "Decent refused the account (HTTP ${r.content.status}). Sign in again and retry."
                is coffee.crema.core.DecentAppLogReply.Failed ->
                    "Decent couldn't take the logs (HTTP ${r.content.status}). Try again later."
            }
        } catch (c: CancellationException) {
            throw c
        } catch (e: DecentError) {
            e.message ?: "Couldn't reach decentespresso.com"
        }
        _state.update { it.copy(appLogBusy = false, appLogResult = line) }
    }

    /** Hydrate from disk at startup (its own coroutine, so nothing in the row
     *  load can leave the account unread). */
    suspend fun load() {
        try {
            persisted = store.load()
            ownState.opened()
        } finally {
            ownState.failed()
        }
        fold()
    }

    private fun fold() {
        val p = persisted
        _state.update {
            it.copy(
                linked = p.linked,
                email = p.email,
                serials = p.serials,
                autoUpload = p.autoUpload,
                needsReauth = p.needsReauth,
                lastUpload = p.lastUpload,
                log = p.log,
                rejectedShotIds = p.rejectedShotIds,
            )
        }
    }

    /** Apply + store [mutate]; false when the write failed (the in-memory state still applies). */
    private suspend fun persist(mutate: (DecentState) -> DecentState): Boolean {
        if (!ownState.await()) return false
        val ok = persistMutex.withLock {
            persisted = mutate(persisted)
            store.save(persisted)
        }
        fold()
        return ok
    }

    private fun DecentState.logged(direction: String, shot: ShotMeta, error: String? = null): DecentState {
        val entry = SyncLogEntry(
            destination = UploadTargetId.Decent,
            direction = direction,
            entity = "shot",
            id = shot.id,
            name = shot.profileName ?: "Shot",
            at = now(),
            error = error,
        )
        return copy(log = (listOf(entry) + log).take(LOG_CAP))
    }

    // ── Account ─────────────────────────────────────────────────────────────

    /**
     * Exchange email + password for the account token, then fetch the
     * account's machines — both must succeed to link. Linking is the
     * affirmative choice (de1app semantics): auto-upload turns on with it.
     */
    fun signIn(email: String, password: String) {
        val e = email.trim()
        if (e.isEmpty() || password.isEmpty() || _state.value.busy) return
        _state.update { it.copy(busy = true, signInError = null) }
        scope.launch {
            try {
                val token = client.login(e, password)
                if (token == null) {
                    _state.update { it.copy(busy = false, signInError = "Decent didn’t accept that email + password.") }
                    return@launch
                }
                val serials = try {
                    client.fetchMachines(e, token).map { it.serial }
                } catch (err: DecentError.Auth) {
                    _state.update { it.copy(busy = false, signInError = "Decent accepted the password but not the login token — try again.") }
                    return@launch
                }
                forgetNotOnAccount()
                val saved = persist {
                    DecentState(email = e, token = token, serials = serials, autoUpload = true, log = it.log)
                }
                _state.update { it.copy(busy = false) }
                notify(if (saved) "Linked Decent account $e" else "Linked Decent account $e — but couldn’t save the login on this device")
                onLinked()
            } catch (c: CancellationException) {
                _state.update { it.copy(busy = false) }
                throw c
            } catch (err: Exception) {
                _state.update { it.copy(busy = false, signInError = err.message ?: "Sign-in failed") }
            }
        }
    }

    /** Forget the linked account — the token, email, serials and last-upload note. */
    fun signOut() = scope.launch {
        forgetNotOnAccount()
        persist { DecentState(log = it.log) }
        _state.update { it.copy(signInError = null) }
    }

    /**
     * Erase all data: forget the account AND everything else this store keeps
     * (the activity log, the upload settings, the retry list) and delete its
     * file (final review 04 P3-3). Decent has no revoke endpoint.
     */
    suspend fun eraseAll() {
        forgetNotOnAccount()
        ownState.settle()
        persistMutex.withLock {
            persisted = DecentState()
            store.erase()
            ownState.opened()
        }
        fold()
        _state.update { it.copy(signInError = null) }
    }

    fun setAutoUpload(enabled: Boolean) = scope.launch { setAutoUploadNow(enabled) }

    override suspend fun setAutoUploadNow(enabled: Boolean) {
        persist { it.copy(autoUpload = enabled) }
    }

    // ── UploadDestination ───────────────────────────────────────────────────

    override val id: UploadTargetId get() = UploadTargetId.Decent
    override val enabled: Boolean get() = persisted.linked && !persisted.needsReauth
    override val autoUpload: Boolean get() = persisted.autoUpload

    override fun isUploaded(shot: ShotRow): Boolean = shot.decentId != null

    /** The public page when there is one, else the account's shot history. */
    override fun viewUrl(shot: ShotRow): String? =
        shot.decentId?.let { shareUrl(shot) ?: DECENT_HISTORY_URL }

    override fun shareUrl(shot: ShotRow): String? = shotViewUrl(shot.machineSerial, shot.decentId)

    /**
     * A shot pulled from Visualizer can go only with its own stamped serial;
     * a Brew Log row (issue #10) never goes — it is not a DE1 shot.
     */
    override fun canUpload(shot: ShotRow): Boolean =
        !shot.isBrewLog && !shot.replay && (!shot.pulledFromVisualizer || shotMachineOf(shot) != null)

    override fun inBacklog(shot: ShotRow): Boolean =
        shot.decentId == null &&
            shot.durationMs >= MIN_SHOT_SECONDS * 1000L &&
            canUpload(shot) &&
            shot.id !in persisted.rejectedShotIds

    override fun maybeAutoUpload(shot: ShotRow): Boolean {
        val p = persisted
        if (!p.linked || !p.autoUpload || p.needsReauth) return false
        if (shot.isBrewLog) return false
        if (shot.durationMs < MIN_SHOT_SECONDS * 1000L) return false
        if (machineFor(shot) == null) return false
        return uploadShot(shot, manual = false)
    }

    override fun pushShot(shot: ShotRow, replace: Boolean): Boolean =
        uploadShot(shot, manual = true, replace = replace)

    // ── Upload ──────────────────────────────────────────────────────────────

    sealed class Outcome {
        data class Uploaded(val id: String?, val url: String?) : Outcome()

        /** [notOnAccount] — skipped because Decent said this serial is not on the account. */
        data class Skipped(val reason: String, val alreadyRunning: Boolean = false, val notOnAccount: String? = null) : Outcome()
        data class Failed(val error: DecentError) : Outcome()
    }

    private fun claim(shotId: String): Boolean {
        val claimed = synchronized(inFlight) { inFlight.add(shotId) }
        if (claimed) _state.update { it.copy(uploadingShotIds = it.uploadingShotIds + shotId) }
        return claimed
    }

    private fun release(shotId: String) {
        synchronized(inFlight) { inFlight.remove(shotId) }
        _state.update { it.copy(uploadingShotIds = it.uploadingShotIds - shotId) }
    }

    /**
     * The stamped machine, else (for a shot recorded here) the connected DE1.
     * Second = it came from the live DE1. A serial core calls unknown (blank,
     * or `0`) is no serial: a shot stamped `0` borrows the live DE1, and a
     * live `0` is never used.
     */
    private fun resolveMachine(shot: ShotMeta): Pair<ShotMachine, Boolean>? {
        shotMachineOf(shot)?.let { m -> knownSerial(m.serialNumber)?.let { return m.copy(serialNumber = it) to false } }
        if (shot.pulledFromVisualizer) return null
        val live = liveMachine() ?: return null
        val serial = knownSerial(live.serialNumber) ?: return null
        return live.copy(serialNumber = serial) to true
    }

    private fun machineFor(shot: ShotMeta): ShotMachine? = resolveMachine(shot)?.first

    /**
     * Upload one shot in the background; `manual` skips the auto-upload +
     * length gates (an explicit tap must not be vetoed by them) and clears a
     * recorded rejection, `replace` re-uploads over the server's copy.
     * Returns false without doing anything when the shot is already in flight.
     */
    fun uploadShot(
        shot: ShotRow,
        manual: Boolean = true,
        replace: Boolean = false,
    ): Boolean {
        if (!persisted.linked) {
            if (manual) notify("Link your Decent account first (Settings → Sharing)")
            return false
        }
        if (!claim(shot.id)) return false
        scope.launch {
            val outcome = try {
                uploadClaimed(shot, manual, replace, clearRejection = manual)
            } finally {
                release(shot.id)
            }
            report(shot.id, outcome, manual)
        }
        return true
    }

    private fun report(shotId: String, outcome: Outcome, manual: Boolean) {
        val sink = onUploadOutcome
        if (sink != null) {
            sink(
                shotId,
                when (outcome) {
                    is Outcome.Uploaded -> UploadOutcome(UploadOutcomeKind.Uploaded)
                    is Outcome.Failed -> UploadOutcome(UploadOutcomeKind.Failed, outcome.error.message)
                    is Outcome.Skipped -> UploadOutcome(UploadOutcomeKind.Skipped, outcome.reason)
                },
            )
            return
        }
        when (outcome) {
            is Outcome.Uploaded -> notify("Shot uploaded to your Decent account")
            is Outcome.Failed -> notify("Decent upload failed: ${outcome.error.message}")
            // Auto-path skips (too short / no serial) are expected, not errors.
            is Outcome.Skipped -> if (manual) notify("Not uploaded: ${outcome.reason}")
        }
    }

    /** Pending edit → replace uploads, by shot id (still inside their debounce). */
    private val editReplaceJobs = HashMap<String, Job>()

    /**
     * After an edit to an ALREADY-UPLOADED shot's annotations (rating, notes,
     * grind, bean — what the record carries), queue ONE debounced re-upload
     * with `replace=1` so the Decent copy matches.
     *
     * Mirrors the shot-upload plugin's 435acabb: a `shotUpdated` re-POSTs with
     * `replace=1`; only with auto-upload on; rapid edits coalesce into one
     * upload of the latest state; the uploader's own bookkeeping (stamping
     * `decentId`) never triggers it — this runs from the edit paths, not on
     * history writes; an upload already running for the shot keeps its slot
     * and the replace follows it. The auto-path gates (length, serial) still
     * apply. Failures land in Recent activity, without a snackbar — except a
     * replace Decent kept its earlier copy for, said once per session. Returns
     * true when a replace was scheduled.
     */
    fun scheduleReplaceAfterEdit(shotId: String): Boolean {
        val p = persisted
        if (!p.linked || !p.autoUpload || p.needsReauth) return false
        val shot = currentShot(shotId) ?: return false
        if (shot.decentId == null || shot.isBrewLog) return false
        synchronized(editReplaceJobs) {
            editReplaceJobs.remove(shotId)?.cancel()
            lateinit var job: Job
            job = scope.launch {
                delay(EDIT_REPLACE_DEBOUNCE_MS)
                // Past the debounce: a later edit queues a fresh replace
                // rather than cancelling this one mid-POST.
                synchronized(editReplaceJobs) { if (editReplaceJobs[shotId] === job) editReplaceJobs.remove(shotId) }
                while (synchronized(inFlight) { shotId in inFlight }) delay(250)
                val o = uploadNow(currentShot(shotId) ?: return@launch, manual = false, replace = true)
                // Decenza saw the server answer EVERY replace "duplicate" (2026-10-04):
                // say so once per session, not per edit; Recent activity has each one.
                if (o is Outcome.Failed && o.error is DecentError.NotReplaced && !notReplacedNotified) {
                    notReplacedNotified = true
                    notify(o.error.message ?: "Decent kept its earlier copy")
                }
            }
            editReplaceJobs[shotId] = job
        }
        return true
    }

    /** Upload one shot and await the outcome (the backlog drain; tests). */
    internal suspend fun uploadNow(
        shot: ShotRow,
        manual: Boolean,
        replace: Boolean,
        clearRejection: Boolean = false,
        backlog: Boolean = false,
    ): Outcome {
        if (!claim(shot.id)) return Outcome.Skipped("Already uploading", alreadyRunning = true)
        try {
            return uploadClaimed(shot, manual, replace, clearRejection, backlog)
        } finally {
            release(shot.id)
        }
    }

    private suspend fun uploadClaimed(
        snapshot: ShotRow,
        manual: Boolean,
        replace: Boolean,
        clearRejection: Boolean,
        /** Part of a backlog drain: like the auto path, skip a serial Decent said is not on the account. */
        backlog: Boolean = false,
    ): Outcome {
        val p = persisted
        val email = p.email
        val token = p.token
        if (!p.linked || email == null || token == null) return Outcome.Skipped("No Decent account linked")
        if (!manual && !p.autoUpload) return Outcome.Skipped("Auto-upload is off")
        if (p.needsReauth) return Outcome.Skipped("Decent login needs re-linking")
        // The caller's copy may be stale (a second tap, a drain racing a live
        // push): the shot whole, as it stands now (#310 P4a). A read that
        // failed says nothing about the shot: it stays in the backlog.
        val shot = try {
            loadShot(snapshot.id)
        } catch (c: CancellationException) {
            throw c
        } catch (e: java.io.IOException) {
            return Outcome.Skipped("This shot couldn't be read just now; it will go next time")
        } ?: return Outcome.Skipped("Shot no longer in history")
        // Brew Log rows (issue #10): never uploaded, and never stamped with
        // the live DE1 (which the bind after a successful POST would do).
        if (shot.isBrewLog) return Outcome.Skipped(BREW_LOG_UPLOAD_SKIP)
        // A record with no measurements isn't a shot; a replay is a copy of one
        // (#488 batch 6). The row stays where it is.
        if (uploadRefused(false, shot.samples.size.toUInt(), shot.replay)) {
            return Outcome.Skipped(if (shot.replay) coffee.crema.visualizer.REPLAY_NOT_UPLOADED else NO_SERIES_REASON)
        }
        if (shot.decentId != null && !replace) return Outcome.Skipped("Already on Decent")
        if (!manual && shot.durationMs < MIN_SHOT_SECONDS * 1000L) return Outcome.Skipped("Shorter than $MIN_SHOT_SECONDS s")
        val (machine, fromLive) = resolveMachine(shot) ?: return Outcome.Skipped(
            when {
                shot.pulledFromVisualizer -> "Pulled from Visualizer without a DE1 serial"
                liveSerialUnreadable() || !shot.machineSerial.isNullOrBlank() -> SERIAL_UNREAD_REASON
                else -> "No DE1 serial number known — connect the machine first"
            },
        )
        val serial = machine.serialNumber
        if ((!manual || backlog) && isNotOnAccount(serial)) {
            return Outcome.Skipped(DecentError.notOnAccountMessage(serial), notOnAccount = serial)
        }
        if (clearRejection && shot.id in p.rejectedShotIds) persist { it.copy(rejectedShotIds = it.rejectedShotIds - shot.id) }

        val record = try {
            buildRecord(shot, machine, null)
        } catch (c: CancellationException) {
            throw c
        } catch (e: Exception) {
            return failed(DecentError.Invalid(e.message ?: e.javaClass.simpleName), shot)
        }

        // One call: the HTTP layer has already retried whatever was retryable.
        try {
            val result = client.uploadShot(email, token, record, replace)
            val url = shotViewUrl(machine.serialNumber, result.id)
            // No id in the answer: bound with a placeholder, so it leaves the
            // backlog — but no share link is offered for it (url stays null).
            onShotUploaded(shot.id, result.id ?: "uploaded:${now()}", if (fromLive) machine else null)
            persist {
                it.copy(
                    // Only the login this went out with is known good: a
                    // success from a replaced one says nothing about the newer.
                    needsReauth = if (it.token == token) false else it.needsReauth,
                    lastUpload = DecentLastUpload(now(), ok = true, message = "Uploaded", url = url),
                    rejectedShotIds = it.rejectedShotIds - shot.id,
                ).logged("push", shot)
            }
            return Outcome.Uploaded(result.id, url)
        } catch (c: CancellationException) {
            throw c
        } catch (e: DecentError.Auth) {
            persist {
                // Only a 401 for the login that is still linked flags it: one
                // for a login the user has since replaced (or signed out of)
                // while this upload ran says nothing about the new one, and the
                // shot stays in the backlog for it. decaid e6a440e1
                // (`decent_proxy_service.dart:178-196`) checks the same.
                if (it.token == token) {
                    it.copy(needsReauth = true, lastUpload = DecentLastUpload(now(), ok = false, message = e.message ?: "auth"))
                        .logged("skip", shot, e.message)
                } else {
                    it.logged("skip", shot, e.message)
                }
            }
            return Outcome.Failed(e)
        } catch (e: DecentError.Rejected) {
            persist { it.copy(rejectedShotIds = it.rejectedShotIds + shot.id) }
            return failed(e, shot)
        } catch (e: DecentError.NotOnAccount) {
            // Not the shot's fault and not transient: not rejected, so it stays in
            // the backlog for when the machine is on the account.
            synchronized(notOnAccountSerials) { notOnAccountSerials += serial }
            return failed(DecentError.NotOnAccount(serial), shot)
        } catch (e: DecentError) {
            return failed(e, shot)
        }
    }

    private suspend fun failed(e: DecentError, shot: ShotMeta): Outcome {
        persist {
            it.copy(lastUpload = DecentLastUpload(now(), ok = false, message = e.message ?: "failed")).logged("skip", shot, e.message)
        }
        return Outcome.Failed(e)
    }

    /**
     * Drain the backlog oldest-first, awaiting the whole pass. Stops at an auth
     * failure, at the first offline network error (the rest would fail the
     * same way), and after [FAILURE_STREAK_LIMIT] failures in a row of any
     * kind. A serial Decent says is not on the account stops cleanly for that
     * serial: its remaining shots are held back without a POST (not counted as
     * failures) and the result's note says why, once. A second call while a
     * pass runs returns at once.
     */
    override suspend fun uploadUnsentNow(shots: List<ShotRow>): DrainResult {
        if (!drainMutex.tryLock()) return DrainResult(stopped = "A Decent upload pass is already running")
        try {
            if (!enabled) return DrainResult()
            val backlog = unsent(shots).sortedBy { it.completedAtMs }
            if (backlog.isEmpty()) return DrainResult()
            _state.update { it.copy(backlogProgress = 0 to backlog.size) }
            var uploaded = 0
            var failed = 0
            var skipped = 0
            var streak = 0
            var stopped: String? = null
            val heldBack = LinkedHashMap<String, Int>()
            for ((i, shot) in backlog.withIndex()) {
                when (val o = uploadNow(shot, manual = true, replace = false, backlog = true)) {
                    is Outcome.Uploaded -> { uploaded++; streak = 0 }
                    is Outcome.Skipped ->
                        if (o.notOnAccount != null) heldBack.merge(o.notOnAccount, 1, Int::plus) else skipped++
                    is Outcome.Failed -> if (o.error is DecentError.NotOnAccount) {
                        heldBack.merge(o.error.serial.orEmpty(), 1, Int::plus)
                    } else {
                        failed++
                        val e = o.error
                        streak++
                        stopped = when {
                            // A 401 for a login replaced mid-drain leaves the
                            // account unflagged: the next shot goes with the new one.
                            e is DecentError.Auth && persisted.needsReauth -> "Decent login needs re-linking"
                            e.offline -> "Offline"
                            streak >= FAILURE_STREAK_LIMIT -> "$streak uploads failed in a row"
                            else -> null
                        }
                    }
                }
                _state.update { it.copy(backlogProgress = (i + 1) to backlog.size) }
                if (stopped != null) break
            }
            val note = heldBack.entries.joinToString(" ") { (serial, n) ->
                "$n shot${if (n == 1) "" else "s"} held back: ${DecentError.notOnAccountMessage(serial.ifBlank { null })}"
            }.ifBlank { null }
            return DrainResult(uploaded, failed, skipped, stopped, note)
        } finally {
            _state.update { it.copy(backlogProgress = null) }
            drainMutex.unlock()
        }
    }
}
