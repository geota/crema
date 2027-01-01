package coffee.crema.ui

import android.app.Application
import android.content.Intent
import android.net.Uri
import androidx.core.content.FileProvider
import coffee.crema.beans.BagEmptyPrompt
import coffee.crema.beans.BeanImageStore
import coffee.crema.beans.BeanLibrary
import coffee.crema.beans.LibraryStore
import coffee.crema.beans.grinderNamed
import coffee.crema.beans.mergeBeanImport
import coffee.crema.beans.newBean
import coffee.crema.beans.newRoaster
import coffee.crema.beans.weightSet
import coffee.crema.core.BackupCounts
import coffee.crema.core.profilesToExportJson as coreProfilesToExport
import coffee.crema.mqtt.forBackup
import coffee.crema.mqtt.mqttSettingsFromBackup
import coffee.crema.saver.headlinesForBackup
import java.io.File
import coffee.crema.drive.BackupZip
import coffee.crema.core.Bean
import coffee.crema.core.BrewTempRange
import coffee.crema.core.brewTempRange
import coffee.crema.core.CommonSettings
import coffee.crema.core.CremaBridge
import coffee.crema.core.MaintenanceState
import coffee.crema.core.Roaster
import coffee.crema.core.ShotBean
import coffee.crema.core.ShotPatch
import coffee.crema.core.ShotDisposition
import coffee.crema.core.ShotQualityReport
import coffee.crema.core.VisualizerSyncPrefs
import coffee.crema.core.blankCremaProfile
import coffee.crema.core.builtinCremaProfiles
import coffee.crema.core.cremaProfileFromWire
import coffee.crema.core.cremaProfileToWire
import coffee.crema.core.effectiveCremaProfile
import coffee.crema.core.withDerivedBrewTemp
import coffee.crema.core.preinfusionSeconds
import coffee.crema.history.editedDose
import coffee.crema.core.ShotCaptureContext
import coffee.crema.core.ShotSelections
import coffee.crema.core.ShotEffects
import coffee.crema.core.ShotEffectsInput
import coffee.crema.core.shotEffectsJson
import coffee.crema.core.shotDebitJson
import coffee.crema.core.shotBagMoveJson
import coffee.crema.core.ShotDebit
import coffee.crema.core.ShotDebitInput
import coffee.crema.core.ShotBagMove
import coffee.crema.core.ShotBagMoveInput
import coffee.crema.core.BagWeight
import coffee.crema.core.shotBeanSnapshotJson
import coffee.crema.core.BrewLogGrind
import coffee.crema.core.BrewLogGrindInput
import coffee.crema.core.brewLogGrindJson
import coffee.crema.core.exportProfileFile
import coffee.crema.core.importProfileFile
import coffee.crema.core.exportV2JsonShot
import coffee.crema.core.newShotId
import coffee.crema.history.HistoryStore
import coffee.crema.history.RecipeCaptureFifo
import coffee.crema.history.RecipePhysicalContext
import coffee.crema.history.RecipeCompletionFacts
import coffee.crema.history.RecipeEntryCut
import coffee.crema.history.effectiveGrindSetting
import coffee.crema.machine.CommandOutcome
import coffee.crema.beans.savedGrind
import coffee.crema.beans.ArchiveApplyPlan
import coffee.crema.beans.ArchiveRefused
import coffee.crema.beans.ReadArchive
import coffee.crema.beans.ShotKey
import coffee.crema.beans.archiveFileName
import coffee.crema.beans.pickedArchiveName
import coffee.crema.beans.planArchiveApply
import coffee.crema.beans.readArchive
import coffee.crema.beans.writeBeanconquerorArchive
import coffee.crema.beans.writeLibraryArchive
import coffee.crema.core.ArchiveFormat
import coffee.crema.beans.activeGrinder
import coffee.crema.history.HistoryHealth
import coffee.crema.history.ShotRow
import coffee.crema.history.StoredShot
import coffee.crema.history.joined
import coffee.crema.history.withHeavy
import coffee.crema.history.coreShotJson
import coffee.crema.history.isBrewLog
import coffee.crema.history.brewDateError
import coffee.crema.history.HistoryMerge
import coffee.crema.history.historyCutNotice
import coffee.crema.history.historyDroppedNotice
import coffee.crema.history.historyWith
import coffee.crema.beans.applyBeanDraft
import coffee.crema.history.mergePulled
import coffee.crema.history.mergeHistory
import coffee.crema.history.isManualLog
import coffee.crema.history.newestFirst
import coffee.crema.persist.ImportLimits
import coffee.crema.persist.ImportTooLargeException
import coffee.crema.persist.readBytesCapped
import coffee.crema.persist.readZipCapped
import coffee.crema.profiles.BrewDefaults
import coffee.crema.profiles.CremaProfile
import coffee.crema.profiles.CustomProfileStore
import coffee.crema.profiles.HiddenProfileStore
import coffee.crema.profiles.PinnedProfileStore
import coffee.crema.profiles.SegmentEdit
import coffee.crema.profiles.brewDefaultsJson
import coffee.crema.profiles.duplicatedCustomProfileJson
import coffee.crema.profiles.patchCremaProfileJson
import coffee.crema.profiles.withEditedSegmentsJson
import coffee.crema.profiles.profileIdOf
import coffee.crema.profiles.quickPresetJson
import coffee.crema.profiles.setProfilePinnedJson
import coffee.crema.settings.AppPrefs
import coffee.crema.settings.toCommonSettings
import coffee.crema.settings.withCommonSettings
import coffee.crema.visualizer.PulledParts
import coffee.crema.visualizer.VisualizerSync
import coffee.crema.visualizer.shotHistoryJsonl
import coffee.crema.visualizer.shotsFromCremaJsonl
import coffee.crema.visualizer.storedShotFromBackupJson
import coffee.crema.visualizer.wireShotJson
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.selects.onTimeout
import coffee.crema.history.deleting
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.builtins.serializer
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.floatOrNull
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonObject
import coffee.crema.core.ShotMachine
import coffee.crema.persist.Eraser
import coffee.crema.history.toHistory
import coffee.crema.history.toSet as toWeightSet

/*
 * The library controller — profiles (built-in + custom + editor), the bean
 * library + roaster directory (+ bag photos), the shot history (capture,
 * edits, discard-undo), and import/export/backup/restore — extracted from
 * MainViewModel (review #43).
 *
 * A self-contained sibling of ProxyController / ConnectionController /
 * VisualizerSync. It OWNS the library persistence (the five stores + the raw
 * profile-JSON caches). Unlike the other controllers it does NOT keep its own
 * State flow: the library rows live in [MainUiState] (profiles, beans,
 * roasters, history, editor drafts) and this controller reads/writes them
 * SYNCHRONOUSLY through [uiState]/[updateUi] — the VM functions that stay
 * behind (pushStopTargets, configSnapshotJson, startShot) read those fields
 * immediately after library mutations (e.g. refreshProfiles → setActiveProfile
 * → pushStopTargets), so an async mirror would introduce read-after-write
 * races. Whole-app concerns cross as callbacks: the active-profile setter
 * (relay guard + stop targets), the restored-settings/maintenance apply, the
 * prefs snapshot, and the SAW-model persist.
 */
class LibraryController internal constructor(
    private val app: Application,
    private val json: Json,
    private val scope: CoroutineScope,
    /** The Rust core, for the import/convert/analyze calls. */
    private val bridge: CremaBridge,
    /** Visualizer sync — auto-upload on capture, edit PATCH mirror, backup prefs. */
    private val visualizer: VisualizerSync,
    /** The connected DE1's identity, stamped onto each recorded shot (#84). */
    private val liveMachine: () -> ShotMachine?,
    /** Push a just-recorded shot to every armed destination, one notice for the batch ([SharingController.autoUpload]). */
    private val autoUploadShot: (shot: ShotRow) -> Unit,
    /** Erase all data, in memory: the VM-owned recipe library and its organisation. */
    private val clearRecipes: () -> Unit = {},
    /** Every stored recipe row with an id, verbatim (recipes-unified §7.2):
     *  tombstones and rows this build keeps opaque included, never a built-in. */
    private val recipeRows: () -> List<kotlinx.serialization.json.JsonElement> = { emptyList() },
    /** Apply a backup's custom brewing methods (merge by id / wipe); returns how many were added. */
    private val applyRestoredCustomMethods: (methods: List<coffee.crema.core.CustomBrewMethod>, wipe: Boolean) -> Int = { _, _ -> 0 },
    /** Read this device's own UI snapshot (library rows, active ids,
     *  live-shot state): what the library persists. */
    private val uiState: () -> MainUiState,
    private val uiStore: UiStore,
    /** The UI snapshot as the screens show it: on a remote, the hub's machine
     *  and session settings over this device's own (spec §7.2). Library
     *  actions that act on what is on screen read this. */
    private val effectiveState: () -> MainUiState = uiState,
    /** Whether Google Drive is busy now: its own state, not the UI's mirror, which can lag (REVIEW-440 R1). */
    private val driveBusy: () -> Boolean = { uiState().drive.busy },
    /** A restore holds the engine: a backup built now would read its writes (#680). */
    private val restoreRunning: () -> Boolean = { false },
    /** Synchronously update the UI snapshot (the VM's `_ui.update`). Keeps the rows. */
    private val updateUi: ((MainUiState) -> MainUiState) -> Unit,
    /** Change the history or the bean library: [UiStore.edit]. */
    private val applyRows: EditRows,
    /** Surface a user-facing message (the VM's snackbar channel). */
    private val notify: (String) -> Unit,
    /** Show a message on this hub's paired remotes; nothing off the hub. */
    private val tellRemotes: (String) -> Unit = {},
    /** Append to the session event log. */
    private val appendLog: (String) -> Unit,
    /** Send a webhook event (#661): the sender decides whether it goes out. */
    private val fireWebhook: (String, JsonObject) -> Unit = { _, _ -> },
    /** The same finished shot for MQTT's `shot` topic (#827), when its webhook fires. */
    private val mqttShot: (coffee.crema.core.MqttCompletedShot) -> Unit = {},
    /** A bag pick's grinder settings, for the core to send (GW3). */
    private val applyGrinderSettings: (coffee.crema.core.GrinderApplyTarget) -> Unit = {},
    /** What a grinder record's grinder is set to now, while connected and linked (GW3). */
    private val grinderSettingsFor: (String?) -> coffee.crema.core.GrinderSyncSettings? = { null },
    /** The current prefs snapshot (the backup's portable-settings source). */
    private val currentPrefs: () -> AppPrefs,
    /** This device's MQTT: its settings go in a backup, never the password (#1296). */
    private val mqtt: () -> coffee.crema.mqtt.MqttController,
    /** This device's screensaver: its headlines go in a backup (#830). */
    private val saver: () -> coffee.crema.saver.SaverController,
    /** Persist the learned SAW drip model (bridge + SawModelStore; VM). */
    private val persistSawModel: suspend () -> Unit,
    /** Persist the flow-calibration ledger (#673; bridge + FlowCalibrationStore; VM). */
    private val persistFlowCalibration: suspend () -> Unit = {},
    /** The VM's setActiveProfile — relay guard + persistPrefs + stop targets. */
    private val setActiveProfile: (String) -> Unit,
    /** Load the profile a Save just wrote, with the block: a pick, so the core
     *  may refuse it (its message is returned, and nothing was loaded). */
    private val loadSaved: (id: String, load: () -> Unit) -> String? = { _, load -> load(); null },
    /** Push the active profile on screen to the core again (its bytes changed
     *  in place without a load); the core's profile sync waits for Idle. */
    private val pushActiveProfile: () -> Unit,
    /** A Save wrote this cup's changes to the profile in [String] (its JSON):
     *  the core ends the cup and takes that profile in one step (#662). */
    private val cupSaved: (String, coffee.crema.core.CupChanges) -> Unit = { _, _ -> },
    /** The core's side of a Save. */
    private val brewSave: BrewSaveCore,
    /** Restore what the last cup end cleared (a Save's Undo), with the
     *  profile body it put back. */
    private val undoCupEnd: (String?) -> Unit = {},
    /** The active profile was cleared (its profile deleted or hidden): persist
     *  the selection and push the stop targets and the desired profile, as a
     *  pick would. */
    private val onProfileCleared: () -> Unit = {},
    /** Persist this device's own selection (the prefs), with nothing else. */
    private val persistSelection: () -> Unit = {},
    /**
     * A stored shot's record-carried annotations (rating, notes, grind, bean)
     * were edited — the Decent destination queues its debounced
     * `replace=1` re-upload ([coffee.crema.decent.DecentSync.scheduleReplaceAfterEdit]).
     */
    private val onShotAnnotationsEdited: (shotId: String) -> Unit = {},
    /** Set Brew's grind dial (#488: a bag or grinder pick resets it, review F9):
     *  stored with the prefs and pushed to remotes; null = no dial. */
    private val setGrindDial: (String?) -> Unit = {},
    /** Push the hub's config snapshot (a grinder record edit changes what a remote shows). */
    private val pushConfig: () -> Unit = {},
    /** A remote's Undo of its relayed bag pick (F6): send what goes back to
     *  the hub as ordinary profile, grinder (with the hub's grinder name
     *  before the pick) and grind commands. */
    private val relaySelectionUndo: (change: coffee.crema.core.SelectionChange, grinderNameBefore: String?) -> Unit = { _, _ -> },
    /** A shot recorded here whose dose was ground (`ShotEffects.debit`): the
     *  shower-screen and burr counters ([MaintenanceController.recordShot]). */
    private val onShotGround: (grinderId: String?, doseG: Float?) -> Unit = { _, _ -> },
    /** A real shot kept in this device's history: recorded here (not a
     *  remote's mirror copy), not a replay, not an aborted pull (#825). */
    private val onShotKept: (shot: coffee.crema.history.StoredShot) -> Unit = {},
) {

    // ── Persistence (controller-owned stores) ────────────────────────────────

    /** Bean-library persistence — a JSON file in filesDir. */
    private val library = LibraryStore(app, json)

    /** The library, for history.db to keep its copy of the bags' weights right (X70). Declared before the store that has it. */
    private val bagLibrary = object : coffee.crema.history.BagLibrary {
        // An id that isn't in the file yet says nothing: then history.db compares the
        // file, as the next start would.
        override fun stored(): coffee.crema.core.HistoryLibraryBags? {
            val here = uiStore.storedBags() ?: return null
            val saved = library.saved
            return if (saved == null || saved.bagsId == here.id) here
            else here.copy(id = saved.bagsId, bags = saved.beans.filter { it.deletedAt == null }.map { it.weightSet().toHistory() })
        }

        override fun reconciled(held: coffee.crema.core.HistoryHeldBags) {
            val was = uiStore.storedBags()
            uiStore.weigh(held.bags.map { it.toWeightSet() }, bagsId = held.id)
            // Bags here that the file, and so history.db, didn't have.
            val known = held.bags.mapTo(HashSet()) { it.beanId }
            was?.bags?.filterNot { it.beanId in known }?.takeIf { it.isNotEmpty() }?.let { new -> historyStore.bagsChanged(new.associate { it.beanId to it.toWeightSet() }) }
            if (library.saved?.bagsId != held.id || uiStore.storedBags() != was) saveBagCopy() else confirmBags(held.id)
        }

        override fun moved(bags: List<coffee.crema.beans.BagWeightSet>, emptied: List<String>) {
            uiStore.weigh(bags, atMs = System.currentTimeMillis())
            saveBagCopy()
            for (id in emptied) uiState().beans.firstOrNull { it.id == id }?.let(::onBagEmptied)
        }

        // Not stamped as edited: the edit, import or restore that sets them has its own stamp.
        override fun set(bags: List<coffee.crema.beans.BagWeightSet>) {
            uiStore.weigh(bags)
            saveBagCopy()
        }
    }

    /** The library isn't saved with the weights history.db gave it. A kill now is made up for at the next start. */
    @Volatile private var bagCopyOwed = false
    /** The library's id history.db knows is saved. */
    @Volatile private var confirmedBagsId: String? = null
    /** Test seam: the last weight set for an edit. */
    @androidx.annotation.VisibleForTesting
    @Volatile internal var bagWork: Job? = null

    /** Test seam: every shot has taken from its bag, every weight asked for is set, and the rows say so. */
    @get:androidx.annotation.VisibleForTesting
    internal val bagsSettledForTest: Boolean
        // In this order: a save that let the last one go is still at it until its rows are out.
        get() = historyStore.takesWaiting() == 0 && bagWork?.isCompleted != false && !historyStore.busyForTest

    private fun saveBagCopy() {
        bagCopyOwed = true
        scope.launch { writeBagCopy() }
    }

    private suspend fun writeBagCopy() {
        if (!bagCopyOwed) return
        bagCopyOwed = false
        if (!saveLibrary(uiStore.librarySnapshot())) bagCopyOwed = true
    }

    /** Set bags' weights in history.db, and here after. Unless it can, they stay, and the person is told. */
    private suspend fun setBags(bags: List<coffee.crema.beans.BagWeightSet>): Boolean {
        val out = historyStore.setBags(bags)
        // The rest of the edit is saved, and its editor closed: say what isn't.
        when (out) {
            coffee.crema.history.BagSet.SET -> {}
            coffee.crema.history.BagSet.WAITING -> notify("The bag was saved, but its weight wasn't changed: a shot is still being saved. Try again in a moment.")
            coffee.crema.history.BagSet.UNAVAILABLE -> notify("The bag was saved, but its weight wasn't changed: history isn't available.")
        }
        return out == coffee.crema.history.BagSet.SET
    }

    /** Why a bag's weight isn't set, for the person. */
    private fun bagNotSet(out: coffee.crema.history.BagSet): String? = when (out) {
        coffee.crema.history.BagSet.SET -> null
        coffee.crema.history.BagSet.WAITING -> "Still saving a shot. Try again in a moment."
        coffee.crema.history.BagSet.UNAVAILABLE -> "History isn't available, so the bag's weight can't be changed."
    }

    /** Shot-history persistence — a JSON file in filesDir. */
    private val historyStore: HistoryStore = HistoryStore(app, json).also { store ->
        // What waits in the core, numbered and not yet in the inbox, is part
        // of the one recipe fence (#1047 R2, X66).
        store.recipeHeadPending = {
            bridge.recipeWaiting() > 0u || bridge.recipePendingKind() != null ||
                recipeFifoDelegate.isInitialized() && recipeFifo.holds
        }
        store.recipeRefused = { appendLog(it) }
        store.bagLibrary = bagLibrary
        uiStore.bagHolder = object : UiStore.BagHolder {
            override val holds get() = store.holdsBags
            override fun changed(bags: Map<String, coffee.crema.beans.BagWeightSet?>) = store.bagsChanged(bags)
            override fun set(bags: List<coffee.crema.beans.BagWeightSet>) {
                // Asked for before returning, so a shot made next comes off it.
                bagWork = scope.launch(start = CoroutineStart.UNDISPATCHED) { setBags(bags) }
            }
        }
        // The core words it, once per recipe (#1323); the remotes may have
        // been told that the recipe ended, so they get the same note.
        store.recipeSetAside = { change ->
            scope.launch {
                runCatching { bridge.recipeRefusedLine(change.toString()) }
                    .onFailure { appendLog("Refused recipe change not shown: ${it.message}") }
                    .getOrNull()?.let { notify(it); tellRemotes(it) }
            }
        }
    }

    // The local recipe route (recipes-unified R12): opened once
    // startup has loaded, closed on teardown and erase. Every recipe input,
    // capture and transition runs through it.
    @Volatile private var recipeRouteOpen = false
    // Every completion the core queues is stored here before the core lets
    // it go, so a blocked delivery never leaves one only in memory.
    private val recipeInbox by lazy {
        coffee.crema.history.RecipeCaptureInbox(java.io.File(app.filesDir, coffee.crema.history.RecipeCaptureInbox.DIR_NAME))
    }
    private val recipeFifoDelegate = lazy { RecipeCaptureFifo(bridge, json, recipeInbox) }
    private val recipeFifo by recipeFifoDelegate

    /** Under the FIFO's lock, then the route's: the one order the two are
     * taken in (intake holds the FIFO's and asks for the route's). */
    private inline fun <T> fifoThenRoute(block: () -> T): T =
        if (recipeFifoDelegate.isInitialized()) synchronized(recipeFifo) { synchronized(recipeRouteLock, block) }
        else synchronized(recipeRouteLock, block)
    // Each context is keyed by its native completion identity
    // (`ShotCompleted.recipe_capture`), so only that completion's head takes it.
    private val recipeContexts = LinkedHashMap<UInt, RecipePhysicalContext>()
    // The one drain consumer, started with the route and stopped on close.
    // Producers only signal; a conflated channel keeps a signal sent while a
    // round runs, so it always goes round again. Only the consumer decides
    // whether it is blocked: after a failed round it waits for a retry, its
    // own timer's or an explicit one.
    // Two conflated signals: a wake from any producer, and the explicit
    // retry, which goes past a failed round at once. Guarded by
    // [recipeRouteLock]; one consumer per open route.
    private class RecipeConsumer(
        val wake: kotlinx.coroutines.channels.Channel<Unit>,
        val retry: kotlinx.coroutines.channels.Channel<Unit>,
    ) {
        lateinit var job: Job
    }
    private var recipeConsumer: RecipeConsumer? = null
    // Rounds running now; the consumer's own count, read by tests.
    @Volatile private var recipeRounds = 0
    // Earlier heads may finish before a later head blocks the cut. Keep their
    // physical post-processing receipts until the whole UI cut can publish.
    private val recipePresentation = mutableListOf<RecipeEntryCut.Receipt>()
    private val recipeRouteLock = Any()
    private var recipeRouteClosing = false
    @Volatile private var recipeRouteReady = false
    private var expireRecipeDiscard = false
    // A verdict (set aside, discarded) leaves the core's run ahead of the
    // store's: the route reopens once nothing waits, re-seeding the run from
    // the store (X66 item 6).
    private val recipeReseed = MutableStateFlow(false)
    /** The last intake left a change in the core: the inbox couldn't take it. */
    @Volatile private var recipeIntakeFailed = false
    @androidx.annotation.VisibleForTesting
    @Volatile internal var recipeWorkForTest: Job? = null
        private set

    /** A recipe cut runs: what the FIFO holds is its own until it ends. */
    @Volatile private var recipeCutRunning = false

    /** A recipe entry is still to be written, or being written: the history waits for it. */
    internal val recipeWaits: Boolean get() = recipeCutRunning || historyStore.recipeBacklog()

    @androidx.annotation.VisibleForTesting
    internal fun updateUiForTest(transform: (MainUiState) -> MainUiState) = updateUi(transform)

    /** No round running and no signal waiting. A signal handed straight to
     * the suspended consumer resumes it on the main looper, which a test
     * idles before asking. */
    @OptIn(kotlinx.coroutines.ExperimentalCoroutinesApi::class)
    @androidx.annotation.VisibleForTesting
    internal val recipeDrainIdleForTest get() = recipeRounds == 0 &&
        synchronized(recipeRouteLock) { recipeConsumer }.let { it == null || (it.wake.isEmpty && it.retry.isEmpty) }

    @androidx.annotation.VisibleForTesting
    internal val recipeRoundsInFlightForTest get() = recipeRounds

    @androidx.annotation.VisibleForTesting
    internal val recipeConsumerForTest get() = synchronized(recipeRouteLock) { recipeConsumer }?.job

    /** Where intake runs. A test runs it on its caller's own thread: intake
     * then ends without a suspension, as it now and then does on IO when it is
     * done before its caller has suspended. */
    @androidx.annotation.VisibleForTesting
    @Volatile internal var recipeIntakeContext: kotlin.coroutines.CoroutineContext = kotlinx.coroutines.Dispatchers.IO

    /** Runs after a cut's work, before the cut ends. */
    @androidx.annotation.VisibleForTesting
    @Volatile internal var beforeRecipeCutReleaseForTest: (() -> Unit)? = null

    /** Room held back for a delivery that fails on a full disk (#1059). */
    private val spaceReserve by lazy {
        coffee.crema.history.SpaceReserve(java.io.File(app.noBackupFilesDir, coffee.crema.history.SpaceReserve.FILE_NAME))
    }

    /** Whether [e] failed for want of space: its own kind, or a disk with less free than the reserve. */
    private fun outOfSpace(e: Throwable): Boolean =
        coffee.crema.history.SpaceReserve.isOutOfSpace(e) ||
            runCatching { historyStore.freeBytes() < coffee.crema.history.SpaceReserve.BYTES }.getOrDefault(false)

    /**
     * After a failure [e]: release the reserve when [e] was a full disk and
     * the reserve held space, so the caller can try once more (#1059).
     * Whether it did.
     */
    private fun releaseReserveFor(e: Throwable): Boolean {
        if (e is kotlinx.coroutines.CancellationException || !outOfSpace(e) || !spaceReserve.release()) return false
        appendLog("Recipe capture ran out of space: released the reserve and trying again")
        return true
    }

    /** Hold the reserve again once there is room to spare for it. */
    private suspend fun keepSpaceReserve() {
        if (spaceReserve.held) return
        withContext(Dispatchers.IO) { runCatching { spaceReserve.ensure(historyStore.freeBytes()) } }
    }

    /**
     * [keepSpaceReserve] in the background while the recipe route is open,
     * whenever space may have come back: after a save, a delete, Free up
     * space and a storage check (#1082 review). A capture cut that used it
     * may have left too little to write it again right then.
     */
    private fun keepSpaceReserveSoon() {
        if (!recipeRouteOpen || spaceReserve.held) return
        spaceReserveWork = scope.launch { keepSpaceReserve() }
    }

    /** Test seam: the last background [keepSpaceReserveSoon]. */
    @androidx.annotation.VisibleForTesting
    @Volatile internal var spaceReserveWork: Job? = null

    /** Test seam: whether the space reserve is on disk. */
    @androidx.annotation.VisibleForTesting
    internal val spaceReserveHeldForTest: Boolean get() = spaceReserve.held

    /**
     * [recipeCutOnce], and for a delivery ([spaceRetry] true) once more when
     * it failed on a full disk and the reserve could be released (#1059): a
     * shot waiting in the inbox fences every history delete and Free up
     * space, so without this nothing in Crema could free the room it needs.
     * The second cut recovers what the first left exactly as a later retry
     * would. Once it works, the reserve comes back when there is room.
     */
    private suspend fun <T> recipeCut(
        preflight: () -> Unit = {},
        route: Boolean = true,
        spaceRetry: () -> Boolean = { false },
        block: (RecipeEntryCut) -> T,
    ): T {
        val result = try {
            recipeCutOnce(preflight, route, block)
        } catch (e: Exception) {
            if (!spaceRetry() || !releaseReserveFor(e)) throw e
            recipeCutOnce(preflight, route, block)
        }
        if (spaceRetry()) keepSpaceReserve()
        return result
    }

    /** One exclusive cut of the history. The library isn't part of it: a person changes that as usual meanwhile (X70). */
    private suspend fun <T> recipeCutOnce(
        preflight: () -> Unit = {},
        route: Boolean = true,
        block: (RecipeEntryCut) -> T,
    ): T = coffee.crema.persist.StoreLock.mutex.withLock {
        synchronized(recipeRouteLock) {
            val state = uiState()
            check((!route || recipeRouteOpen && !recipeRouteClosing) && !restoreRunning() && state.mirror == null && !state.multiDevice.replayPrimary)
            preflight()
            recipeCutRunning = true
        }
        withContext(NonCancellable) {
            try {
                historyStore.withRecipeEntryCut(block).also { beforeRecipeCutReleaseForTest?.invoke() }
            } finally {
                recipeCutRunning = false
                fifoThenRoute {
                    if (recipeFifoDelegate.isInitialized()) {
                        if (recipeRouteClosing) recipeFifo.close()
                        else if (expireRecipeDiscard) recipeFifo.expireDiscard()
                    }
                    expireRecipeDiscard = false
                }
                historyStore.recipeCutEnded()
                // Edits made while its entries waited go in now.
                if (historyStore.changesWaitForRecipe) scope.launch { persistHistory() }
            }
        }
    }

    /** Open the route once startup has loaded ([RecipeRunController.boot]):
     * everything the inbox holds is written first, then the core opens the
     * write-behind route from the store's identity and last checkpoint and
     * resumes the run as the store has it (X66). A recovered process cannot
     * synthesize Undo. A failure leaves the route closed or stopped. */
    internal suspend fun enableRecipeRoute(
        monoMs: Long = android.os.SystemClock.elapsedRealtime(),
        atMs: Long = System.currentTimeMillis(),
    ) {
        awaitRows()
        check(historyStore.supportsRuns && uiState().mirror == null && !uiState().multiDevice.replayPrimary)
        synchronized(recipeRouteLock) {
            check(!recipeRouteClosing && !recipeRouteReady)
            recipeRouteOpen = true
        }
        recipeCut(spaceRetry = { true }) { cut ->
            // What a kill left is written first, in order, so the
            // checkpoint read next already includes it.
            recipeFifo.adoptLegacyJournal(app.filesDir)
            recipeFifo.deliver(cut, recipePresentation::add, ::unownedDelivery)
            check(recipeInbox.size() == 0) { "A recipe change waits for an earlier one's acknowledgement" }
            openRecipeRoute(cut, monoMs, atMs)
            recipeReseed.value = false
        }
        recipeRouteReady = true
        startRecipeConsumer()
    }

    /** The core opens the write-behind route from the store's identity and
     * last checkpoint: from here every completion and tap is queued as a
     * numbered entry for the one consumer. */
    private fun openRecipeRoute(cut: RecipeEntryCut, monoMs: Long, atMs: Long) =
        bridge.recipeOpenRouteJson(routeRequest(cut, monoMs, atMs))

    private fun routeRequest(cut: RecipeEntryCut, monoMs: Long, atMs: Long): String {
        val (authority, checkpoint) = cut.route()
        return buildJsonObject {
            put("authority", authority)
            put("checkpoint", checkpoint)
            put("at", buildJsonObject { put("monoMs", monoMs); put("wallMs", atMs) })
        }.toString()
    }

    /** The route is open and has recovered: it takes input. */
    internal val recipeRouteReadyNow: Boolean get() = recipeRouteOpen && recipeRouteReady

    /** Why the history can't hold a recipe run now, or null when it can: it is open, its rows are in `history.db`, and this build may write it. */
    internal val recipesOff: RecipesOff?
        get() = when {
            historyStore.tooNew -> RecipesOff.TooNew
            historyStore.supportsRuns -> null
            historyStore.health == HistoryHealth.LOST || historyStore.health == HistoryHealth.UNAVAILABLE -> RecipesOff.HistoryClosed
            else -> RecipesOff.NotUpgraded
        }

    /** Everything the route took is written: ready, and nothing waiting
     * (a completion, a numbered change). No input waits for this (X66). */
    internal val recipeInputSettled: Boolean
        get() = recipeRouteReady &&
            !recipeWaits && recipeFifoDelegate.isInitialized() && recipeFifo.inputSettled &&
            synchronized(recipeRouteLock) { recipeContexts.isEmpty() }

    /** A tap goes to the core now: the route is open and recovered, and the
     * store isn't being restored. Saves failing stop no tap: what it changes
     * waits behind them; only a new recipe is refused (X66 item 6). */
    private fun checkRecipeRoute() = synchronized(recipeRouteLock) {
        val state = uiState()
        check(recipeRouteOpen && !recipeRouteClosing && recipeRouteReady && !restoreRunning() && state.mirror == null && !state.multiDevice.replayPrimary)
    }

    /**
     * Arm through the route: the core queues the arm as a numbered entry
     * and the consumer writes it afterwards; [request] takes no history
     * facts (X66). The core's expected refusal (a flow on the DE1, a recipe
     * already running, saves failing) changed nothing: its message is
     * returned, and the route goes on (#1064). Null once armed. [arm] is the
     * bridge's: this app's own, or a headless source's.
     */
    internal suspend fun armRecipe(arm: (String) -> String = bridge::recipeArmLocalOutcomeJson, request: () -> String): String? {
        checkRecipeRoute()
        val raw = arm(request())
        intakeNow()
        signalRecipeDrain()
        // Armed: JSON null; refused: `{"refused": message}`.
        return ((json.parseToJsonElement(raw) as? JsonObject)?.get("refused") as? JsonPrimitive)?.content?.also { retryRecipeDrain() }
    }

    /** A tap on the run: the core applies it and queues what changed as a
     * numbered entry, which the consumer writes afterwards (X66). */
    private suspend fun recipeTransition(apply: () -> String): JsonObject {
        checkRecipeRoute()
        val result = json.parseToJsonElement(apply())
        // A command for the DE1 (a machine step's Start) goes out as soon as
        // the caller has the answer: its intake doesn't hold it up.
        val commands = ((result as? JsonObject)?.get("output") as? JsonObject)?.get("commands") as? JsonArray
        if (commands.isNullOrEmpty()) intakeNow() else scope.launch { intakeNow() }
        signalRecipeDrain()
        return result as? JsonObject ?: JsonObject(emptyMap())
    }

    private fun at(monoMs: Long, atMs: Long) = buildJsonObject { put("monoMs", monoMs); put("wallMs", atMs) }

    /** The runner's own actions (Back, Redo, Mark done). Closing the run ends
     * this cup, so the answer may carry a command (a Bookoo Ultra gets the
     * profile's dose back): it goes out with the rest of the answer. The
     * core's refusal ("Finish steaming first") comes back as
     * `{"refused": message}`: it changed nothing, and the route goes on. */
    internal suspend fun recipeRunnerAction(runId: String, stepId: String, action: String, monoMs: Long, atMs: Long): JsonObject {
        check(action in setOf("back", "redo", "markDone"))
        return recipeTransition {
            bridge.recipeActionOutcomeJson(buildJsonObject {
                put("at", at(monoMs, atMs))
                put("action", buildJsonObject { put("runId", runId); put("stepId", stepId); put("action", action) })
            }.toString())
        }
    }

    /**
     * A hand input on the run ([input]: an action, a reading or a tick, the
     * core's `HandInput`). The core's expected refusal ("Finish steaming
     * first") comes back as `{"refused": message}`: it changed nothing, and
     * the route goes on (#1064). A Start brings what the selection gives the
     * run now ([picked], [RecipeRunController.startProfiles]).
     */
    internal suspend fun recipeHandInput(input: JsonObject, monoMs: Long, atMs: Long, picked: () -> JsonObject? = { null }): JsonObject = recipeTransition {
        bridge.recipeHandInputOutcomeJson(buildJsonObject {
            put("at", at(monoMs, atMs))
            put("input", input)
            picked()?.let { put("picked", it) }
        }.toString())
    }

    /**
     * Decide a pick and end the run it leaves (`commit_pick`, X69). It waits
     * for nothing, so the selection is made in the same turn: what it queued
     * is written after that, by the consumer, in a later turn.
     */
    internal fun commitPick(request: JsonElement, monoMs: Long, atMs: Long): JsonObject {
        checkRecipeRoute()
        val result = json.parseToJsonElement(bridge.commitPickJson(buildJsonObject {
            put("request", request)
            put("at", at(monoMs, atMs))
        }.toString())).jsonObject
        scope.launch {
            intakeNow()
            signalRecipeDrain()
        }
        return result
    }

    /** Skip, End, Pause or Resume on a machine step (`recipe_action`, rule E
     * of #839): the runner's, with its contract. */
    internal suspend fun recipeMachineStepAction(runId: String, stepId: String?, action: String, monoMs: Long, atMs: Long): JsonObject {
        check(action in setOf("skip", "end", "pause", "resume"))
        return recipeTransition {
            bridge.recipeActionOutcomeJson(buildJsonObject {
                put("at", at(monoMs, atMs))
                put("action", buildJsonObject {
                    put("runId", runId)
                    stepId?.let { put("stepId", it) }
                    put("action", action)
                })
            }.toString())
        }
    }

    /**
     * Start the named machine step on the DE1 (`recipe_action` with
     * `startMachine`, §3.7, #808): the core's own start path for that flow,
     * as the Coffee button. The returned output carries its commands; the
     * caller delivers it on the core lane. Start changes no checkpoint (the
     * run moves when the machine reports the flow): a refusal ("Finish the
     * current shot first") is only a message, and has what waits tried
     * again: it may be why. [picked]: what the selection gives the run now.
     */
    internal suspend fun recipeStartMachine(runId: String, stepId: String, monoMs: Long, atMs: Long, picked: () -> JsonObject?): JsonObject = recipeTransition {
        bridge.recipeActionOutcomeJson(buildJsonObject {
            put("at", at(monoMs, atMs))
            put("action", buildJsonObject { put("runId", runId); put("stepId", stepId); put("action", "startMachine") })
            picked()?.let { put("picked", it) }
        }.toString())
    }.also { if ("refused" in it) retryRecipeDrain() }

    /**
     * A remote's tap on the run (`hub_apply_relay_command`, §7.1): its frame,
     * for the core to decode, check and apply. [now] is read as the core
     * gets it, so the tap's age is the core's to judge. A Start runs what
     * this hub's selection gives the run now ([picked]).
     */
    internal suspend fun recipeRelayedTap(method: String, args: String, picked: () -> JsonObject?, now: () -> Pair<Long, Long>): JsonObject =
        recipeTransition {
            val (monoMs, wallMs) = now()
            bridge.hubApplyRelayCommandJson(buildJsonObject {
                put("at", at(monoMs, wallMs))
                put("method", method)
                put("args", args)
                picked()?.let { put("picked", it) }
            }.toString())
        }

    /**
     * Set Steam step [stepId] for this cup, `{"milkG": 150}` or
     * `{"steamS": 25}`, or null for the recipe's own
     * (`recipe_set_steam_step`, #1207), with a run action's contract.
     */
    internal suspend fun recipeSetSteamStep(runId: String, stepId: String, set: JsonElement, monoMs: Long, atMs: Long): JsonObject = recipeTransition {
        bridge.recipeSetSteamStepJson(buildJsonObject {
            put("at", at(monoMs, atMs))
            put("runId", runId)
            put("stepId", stepId)
            put("set", set)
        }.toString())
    }

    /** Brew's Save stored a recipe, or its Undo did ([request]:
     *  `recipe_saved_json`, #1390), with a run action's contract. */
    internal suspend fun recipeSaved(request: JsonObject, monoMs: Long, atMs: Long): JsonObject = recipeTransition {
        bridge.recipeSavedJson(JsonObject(request + ("at" to at(monoMs, atMs))).toString())
    }

    /** "↺ Not part of this recipe" (§3.9): take [shotId], the flow of the
     * offered machine step, out of the run. Its row stays; its run link goes.
     * The change edits a stored row, so the core numbers it for a write now,
     * only with nothing of its own waiting ("Still saving…"); it is stored
     * behind the inbox's entries and written in order. The core refuses
     * before it changes anything: `{"refused": message}`. */
    internal suspend fun recipeDetach(runId: String, stepId: String, shotId: String, monoMs: Long, atMs: Long): JsonObject = recipeTransition {
        recipeFifo.numberNow {
            bridge.recipeDetachLocalOutcomeJson(buildJsonObject {
                put("at", at(monoMs, atMs))
                put("action", buildJsonObject { put("runId", runId); put("stepId", stepId); put("action", "detach") })
                put("shotId", shotId)
            }.toString())
        }
    }

    /** Checkpoint the live native session (the cup and the run) in history:
     * after a cup change on an attributed run, and after a genuine reset/lost
     * first flow, which has no positive row release (never a fabricated shot). */
    internal suspend fun recipeCheckpoint(monoMs: Long, atMs: Long): JsonObject = recipeTransition {
        bridge.recipeCheckpointLocalJson(buildJsonObject { put("at", at(monoMs, atMs)) }.toString())
    }

    /** Reset/loss can enqueue a native rowless head without a ShotCompleted
     * event. Called after the actual CoreLane output application; only the
     * open route drains it, with no fake context. */
    internal fun afterCoreOutputApplied() {
        if (!recipeRouteOpen || !recipeRouteReady) return
        val state = uiState()
        if (state.mirror == null && !state.multiDevice.replayPrimary && bridge.recipePendingKind() != null) {
            signalRecipeDrain()
            scope.launch { intakeNow() }
        }
    }

    /** Write what the inbox holds, in order; returns how many were written. */
    internal suspend fun drainRecipeCaptures(atMs: Long): Int =
        recipeCut(preflight = { check(recipeRouteReady) }, spaceRetry = { true }) { cut ->
            recipeFifo.deliver(cut, recipePresentation::add, ::unownedDelivery)
        }

    /**
     * Until no recipe capture waits: delivered by the route's consumer, or by
     * the same recovery as at boot when no route runs. Never call it holding
     * the store lock: the delivery needs it (#1047 review 2).
     */
    internal suspend fun awaitRecipeCaptureDelivered() {
        if (!historyStore.recipeBacklog()) return
        if (!recipeRouteReady) recoverRecipeCaptures()
        historyStore.awaitNoRecipeBacklog()
    }

    /**
     * Recovery without the route (#1040 review 2): what a kill left in the
     * inbox (or an older version's journal) is written at startup, or once
     * the history opens, in order. A failure leaves it there, and the
     * history's writes waiting; the next start, the timer or the route tries
     * again. Whether nothing waits any more.
     */
    internal suspend fun recoverRecipeCaptures(): Boolean {
        if (!coffee.crema.history.recipeCapturePending(app.filesDir)) return true
        awaitRows()
        if (!historyStore.supportsRuns) return false
        try {
            recipeCut(route = false, spaceRetry = { true }) { cut ->
                recipeFifo.adoptLegacyJournal(app.filesDir)
                recipeFifo.deliver(cut, recipePresentation::add, ::unownedDelivery)
            }
            val receipts = recipePresentation.toList()
            recipePresentation.clear()
            for (receipt in receipts) presentRecipeReceipt(receipt)
        } catch (e: kotlinx.coroutines.CancellationException) {
            throw e
        } catch (e: Exception) {
            appendLog("Recipe capture recovery blocked: ${e.message}")
        }
        return !coffee.crema.history.recipeCapturePending(app.filesDir)
    }

    @androidx.annotation.VisibleForTesting
    internal val recipeContextCountForTest get() = synchronized(recipeRouteLock) { recipeContexts.size }

    internal fun closeRecipeRoute() {
        synchronized(recipeRouteLock) {
            recipeRouteOpen = false
            recipeRouteClosing = true
            // A cut in progress still finishes (it runs NonCancellable).
            recipeConsumer?.let { consumer ->
                consumer.job.cancel()
                consumer.wake.close()
                consumer.retry.close()
            }
        }
        // Every completion the route saw is stored before it lets go; the
        // next route delivers it.
        if (recipeFifoDelegate.isInitialized()) intakeRecipeHeads()
        fifoThenRoute {
            if (!recipeCutRunning && recipeFifoDelegate.isInitialized()) recipeFifo.close()
        }
        // Later completions are ordinary again, and the attribution and run
        // the route owned go with it: nothing queues for a consumer that
        // no longer runs.
        runCatching { bridge.recipeRetireRoute() }.onSuccess { dropped ->
            if (dropped > 0u) appendLog("Recipe capture route closed with $dropped completion(s) it never saw")
        }
    }

    /** Intake: store every sealed native head in the inbox before the core
     * lets it go. No cut, and it runs even while delivery is blocked. A
     * failure (a full inbox, a storage error) is a capture outage: the
     * heads stay in the core and the next round tries again. Returns how
     * many heads it stored. */
    private fun intakeRecipeHeads(): Int {
        fun intake() = recipeFifo.intake(
            contextFor = { capture -> synchronized(recipeRouteLock) { recipeContexts[capture] } },
            consumed = { capture -> synchronized(recipeRouteLock) { recipeContexts.remove(capture) } },
        )
        return try {
            try {
                intake()
            } catch (e: Exception) {
                // A full disk: once more with the reserve released (#1059).
                // Storing a head the inbox already holds is a no-op.
                if (!releaseReserveFor(e)) throw e
                intake()
            }.also { recipeIntakeFailed = false }
        } catch (e: kotlinx.coroutines.CancellationException) {
            throw e
        } catch (e: Exception) {
            recipeIntakeFailed = true
            appendLog("Recipe capture outage: ${e.message}")
            0
        }
    }

    @androidx.annotation.VisibleForTesting
    internal val recipeInboxKindsForTest get() = recipeInbox.entries().map { it.kind }

    /** Test seam: runs as a restore's final deletes begin, under the store lock. */
    @androidx.annotation.VisibleForTesting
    @Volatile internal var beforeRestoreDeletesForTest: (suspend () -> Unit)? = null

    @androidx.annotation.VisibleForTesting
    internal fun setRecipeInboxCapacityForTest(capacity: Int) { recipeInbox.capacity = capacity }

    /** Shots the route still has to write, by the id the completion gave them:
     *  completed with the row they became, for the shot's capture (#645). */
    private val landings = java.util.concurrent.ConcurrentHashMap<String, CompletableDeferred<LandedShot>>()

    /** The last of them, until its capture is asked for right after ([saveShotCapture]). */
    private var queuedLanding: Pair<String, CompletableDeferred<LandedShot>>? = null

    /** A shot the route wrote: its row's id (the core's), and the shot as the core assembled it. */
    private class LandedShot(val id: String, val shotJson: String)

    private fun queueRecipeCompletion(capture: UInt, context: RecipePhysicalContext) {
        context.shot.id?.let { id -> queuedLanding = id to CompletableDeferred<LandedShot>().also { landings[id] = it } }
        synchronized(recipeRouteLock) {
            check(recipeContexts.put(capture, context) == null) { "Recipe completion $capture delivered twice" }
        }
        signalRecipeDrain()
        scope.launch { intakeNow() }
    }

    /**
     * Intake now, on the caller's turn (the consumer contract): what the
     * core just queued is in the inbox before the tap is answered, not
     * after whatever the consumer is writing meanwhile. A failure leaves it
     * in the core for the consumer's next round.
     */
    private suspend fun intakeNow() {
        if (!recipeRouteOpen || !recipeRouteReady || !recipeFifoDelegate.isInitialized()) return
        // Never cancelled halfway: the tap's answer follows it.
        withContext(NonCancellable + recipeIntakeContext) { intakeRecipeHeads() }
    }

    /** Producers only signal; the consumer alone decides what to do. */
    private fun signalRecipeDrain() {
        synchronized(recipeRouteLock) { recipeConsumer }?.wake?.trySend(Unit)
    }

    /** Try what waits now, not at the consumer's own next retry. */
    private fun retryRecipeDrain() {
        synchronized(recipeRouteLock) { recipeConsumer }?.retry?.trySend(Unit)
    }

    @androidx.annotation.VisibleForTesting
    @Suppress("UNUSED_PARAMETER")
    internal fun retryRecipeCompletionForTest(atMs: Long) = retryRecipeDrain()

    private fun startRecipeConsumer() {
        val conflated = kotlinx.coroutines.channels.Channel.CONFLATED
        val consumer = RecipeConsumer(kotlinx.coroutines.channels.Channel(conflated), kotlinx.coroutines.channels.Channel(conflated))
        synchronized(recipeRouteLock) {
            check(recipeConsumer == null) { "Recipe drain consumer already started" }
            recipeConsumer = consumer
            // Work queued before the route was ready is drained at once.
            // So is what the route's open queued (a resumed run's change).
            if (recipeContexts.isNotEmpty() || recipeInbox.size() > 0 || bridge.recipeWaiting() > 0u) consumer.wake.trySend(Unit)
        }
        // Always in a turn of its own, never inside the one that signalled it
        // (`Main.immediate` would): a pick's parts are all made in the
        // pick's turn (X69).
        consumer.job = scope.launch(kotlinx.coroutines.Dispatchers.Main) { consumeRecipeSignals(consumer) }
    }

    /** The consumer loop: receive, drain one round, present its receipts.
     * After a round that failed it tries again by itself, at
     * [RECIPE_RETRY_DELAYS_MS]: a store or a disk that recovers says so to
     * nobody, and until a round succeeds no recipe arms or starts. */
    @OptIn(kotlinx.coroutines.ExperimentalCoroutinesApi::class)
    private suspend fun consumeRecipeSignals(consumer: RecipeConsumer) {
        // The consumer's own state: after a failed delivery it is blocked,
        // and only a retry delivers again; a wake only takes in, never spins
        // on the store (the retry drains everything waiting).
        var blocked = false
        // Failed tries in a row, and when the next one is due. A time, not a
        // delay from the last signal: wakes keep coming and don't put it off.
        var failures = 0
        var retryAt: Long? = null
        while (true) {
            val retried = kotlinx.coroutines.selects.select<Boolean?> {
                consumer.wake.onReceiveCatching { if (it.isClosed) null else false }
                consumer.retry.onReceiveCatching { if (it.isClosed) null else true }
                retryAt?.let { at -> onTimeout((at - android.os.SystemClock.elapsedRealtime()).coerceAtLeast(0)) { true } }
            } ?: break
            var reseedFailed = false
            recipeRounds++
            try {
                // Until neither moves (#1040 review 3): intake, then delivery,
                // again while a head still waits in the core. A full inbox
                // stores nothing, delivery frees room, and the next intake
                // takes the head that waited. Intake never waits on
                // delivery: a blocked consumer still stores every completion.
                var deliver = !blocked || retried
                do {
                    val taken = withContext(recipeIntakeContext) { intakeRecipeHeads() }
                    var delivered = 0
                    if (deliver) {
                        try {
                            delivered = drainRecipeCaptures(System.currentTimeMillis())
                            // Every receipt here, unowned ones included, is durable already.
                            val receipts = recipePresentation.toList()
                            recipePresentation.clear()
                            for (receipt in receipts) presentRecipeReceipt(receipt)
                            blocked = false
                        } catch (e: kotlinx.coroutines.CancellationException) {
                            throw e
                        } catch (e: Exception) {
                            appendLog("Recipe capture blocked: ${e.message}")
                            blocked = true
                            deliver = false
                        }
                    }
                } while ((taken > 0 || delivered > 0) && bridge.recipePendingKind() != null)
                if (!blocked) {
                    try {
                        reseedRecipeRoute()
                    } catch (e: kotlinx.coroutines.CancellationException) {
                        throw e
                    } catch (e: Exception) {
                        // The route closed meanwhile, or the store failed: the next round tries again.
                        reseedFailed = true
                        appendLog("Recipe route not reopened: ${e.message}")
                    }
                }
            } finally {
                // Saves failing stop a new recipe (X66 item 6): the core
                // refuses an arm, and a Start, with the waiting line. A full
                // disk fails the inbox first, with nothing there to deliver.
                val failing = blocked || recipeIntakeFailed
                runCatching { bridge.recipeSetSavesFailing(failing, recipeWaiting()) }
                if (!failing && !reseedFailed) {
                    failures = 0
                    retryAt = null
                } else if (retried || retryAt == null) {
                    retryAt = android.os.SystemClock.elapsedRealtime() + RECIPE_RETRY_DELAYS_MS[failures.coerceAtMost(RECIPE_RETRY_DELAYS_MS.lastIndex)]
                    failures++
                }
                recipeRounds--
                afterRecipeRound()
            }
        }
    }

    /** Changes waiting to be written: the core's queue and the inbox. */
    private fun recipeWaiting(): UInt =
        bridge.recipeWaiting() + (runCatching { recipeInbox.size() }.getOrDefault(0)).toUInt()

    /**
     * After a verdict (an entry set aside or discarded) the core's run is
     * ahead of the store's. Once nothing waits, the route reopens from the
     * store, which re-seeds the run as stored (X66 item 6); until then later
     * entries of the same run may be set aside too.
     */
    private suspend fun reseedRecipeRoute() {
        // A remote has no route to reopen: once it is unpaired.
        if (!recipeReseed.value || uiState().mirror != null) return
        recipeCut(preflight = { check(recipeRouteReady) }) { cut ->
            if (synchronized(recipeRouteLock) { recipeContexts.isNotEmpty() }) return@recipeCut
            // One step in the core, only while nothing waits there either:
            // a change queued meanwhile is never dropped with the old route.
            val reopened = recipeFifo.reseedIfQuiet {
                bridge.recipeReopenRouteJson(routeRequest(cut, android.os.SystemClock.elapsedRealtime(), System.currentTimeMillis()))
            }
            if (!reopened) return@recipeCut
            recipeReseed.value = false
            appendLog("Recipe route reopened from history")
            // What the resume queued (a run that timed out meanwhile).
            if (bridge.recipeWaiting() > 0u) signalRecipeDrain()
        }
    }

    /** Reopen the route from the history as [reseedRecipeRoute] does, for a
     * device that was a remote meanwhile (#860). Returns once it has. */
    internal suspend fun reopenRecipeRoute() {
        recipeReseed.value = true
        retryRecipeDrain()
        recipeReseed.first { !it }
    }

    /** After each delivery round of the route's consumer: the run's view may
     * have changed with what it delivered (the recipe runner re-reads it). */
    internal var afterRecipeRound: () -> Unit = {}

    /**
     * An unowned shot's exact delivery, frozen once: its native row (with
     * the bag's tags), which takes from its bag as it lands, or, while an
     * aborted pull waits for its Undo, what it takes with no row (X70). The
     * dose is the one the core recorded, else the fallback frozen at
     * completion, never one resolved again now.
     */
    private fun unownedDelivery(shot: coffee.crema.history.RecipeOrdinaryShot): JsonObject {
        val facts = checkNotNull(shot.context.event) { "Unowned completion has no event facts" }
        val effects = shotEffects(facts.disposition, recordedHere = true, replay = false)
        val raw = json.parseToJsonElement(shot.storedShotJson).jsonObject
        val captured = checkNotNull(storedShotFromBackupJson(raw, json)) { "Unowned shot is not a stored shot" }
        val dose = captured.doseG ?: shot.context.fallbackDoseG
        val tags = (raw["bean"] as? JsonObject)?.get("tags") as? JsonArray
        val row = JsonObject(raw.toMutableMap().apply {
            // The shot's tags are its bag's at the start, as the ordinary path.
            if (tags.isNullOrEmpty()) remove("tags") else put("tags", tags)
        })
        val recorded = effects.record && !effects.offerUndo
        return buildJsonObject {
            put("rowJson", if (recorded) JsonPrimitive((if (effects.debit) coffee.crema.history.takingRow(row, dose) else row).toString()) else JsonNull)
            put("take", if (recorded || !effects.debit) JsonNull else buildJsonObject {
                put("shotId", captured.id)
                put("beanId", captured.bean?.beanId)
                put("doseG", dose)
            })
            put("present", buildJsonObject {
                put("shotJson", row.toString())
                put("disposition", json.encodeToJsonElement(ShotDisposition.serializer(), facts.disposition))
                put("durationMs", facts.durationMs)
                put("yieldG", facts.yieldG)
                put("peakPressure", facts.peakPressure)
                put("peakTemp", facts.peakTemp)
                put("peakWeightG", facts.peakWeightG)
                put("doseG", dose)
            })
        }
    }

    /** An unowned shot's kept-shot effects, after its row and debit landed. */
    private fun presentUnownedReceipt(unowned: JsonObject, landed: (String, String) -> Unit) {
        // A refused capture with no shot to show (#1187).
        val p = unowned["present"] as? JsonObject ?: return
        fun num(k: String) = (p[k] as? JsonPrimitive)?.floatOrNull
        val disposition = json.decodeFromJsonElement(ShotDisposition.serializer(), p.getValue("disposition"))
        val effects = shotEffects(disposition, recordedHere = true, replay = false)
        val shotJson = p.getValue("shotJson").jsonPrimitive.content
        val captured = storedShotFromBackupJson(json.parseToJsonElement(shotJson).jsonObject, json) ?: return
        val shot = captured.copy(peakPressure = num("peakPressure") ?: captured.peakPressure, peakTemp = num("peakTemp") ?: captured.peakTemp,
            peakWeightG = num("peakWeightG") ?: captured.peakWeightG,
            // For an Undo's row: history.db knows its coffee is paid.
            debitNow = coffee.crema.history.DebitNow(coffee.crema.history.DebitNow.NEW, num("doseG")).takeIf { effects.debit })
        val dose = num("doseG")
        val durationMs = (p["durationMs"] as? JsonPrimitive)?.longOrNull ?: shot.durationMs
        val yieldG = num("yieldG") ?: shot.yieldG
        if (!effects.record && !effects.offerUndo) {
            runCatching { bridge.releaseShotGrind(shot.id) }
            appendLog("Cleaning run finished — not recorded as a shot")
            return
        }
        if (effects.debit) onShotGround(shot.grinderId, dose)
        if (effects.webhook) announceShot(shot, ShotEffectsInput(disposition, recordedHere = true, replay = false), dose, durationMs, yieldG)
        if (effects.offerUndo) {
            discardedShot = shot to effects
            runCatching { bridge.releaseShotGrind(shot.id) }
            updateUi { it.copy(lastShot = null, discardToastMessage = "Aborted shot discarded (${fmt("%.1f", durationMs / 1000f)} s)") }
            appendLog("Shot discarded as aborted (<10 s, <5 g)")
        } else {
            val row = findShot(shot.id) ?: return
            updateUi { it.copy(lastShot = LastShot(row.durationMs, row.yieldG, row.peakPressure, row.peakTemp, row.completedAtMs, row.id)) }
            landed(row.id, shotJson)
            kept(row, effects)
            onShotKept(shot)
        }
        scope.launch { persistSawModel() }
        scope.launch { persistFlowCalibration() }
    }

    /** The finished [shot]'s webhook (#661) and MQTT's `shot` topic (#827), which share the core's gate ([facts]). */
    private fun announceShot(shot: StoredShot, facts: ShotEffectsInput, dose: Float?, durationMs: Long, yieldG: Float?) {
        val ratio = if (dose != null && yieldG != null) coffee.crema.core.brewRatio(dose, yieldG) else null
        fireWebhook(
            "shotCompleted",
            coffee.crema.net.shotCompletedPayload(shot.profileName, shot.profileId, durationMs, yieldG, shot.peakPressure, shot.peakTemp, ratio),
        )
        mqttShot(
            coffee.crema.core.MqttCompletedShot(
                id = shot.id,
                effects = facts,
                completedAtMs = shot.completedAtMs,
                profile = shot.profileName,
                bean = shot.bean?.name,
                doseG = dose,
                yieldG = yieldG,
                durationS = durationMs / 1000f,
                stopReason = shot.stopReason,
                stopEstimated = shot.stopEstimated,
                stopByScaleButton = shot.stopByScaleButton,
            ),
        )
    }

    private fun presentRecipeReceipt(receipt: RecipeEntryCut.Receipt) {
        val landing = receipt.completion?.let(landings::remove)
        try {
            presentRecipeReceipt(receipt) { id, shotJson -> landing?.complete(LandedShot(id, shotJson)) }
        } finally {
            // Kept no row: nor its capture.
            landing?.cancel()
        }
    }

    /** [landed] gets the row a kept shot became, and the shot as the core assembled it. */
    private fun presentRecipeReceipt(receipt: RecipeEntryCut.Receipt, landed: (String, String) -> Unit) {
        if (receipt.refused != null) recipeReseed.value = true
        if (receipt.unowned != null) return presentUnownedReceipt(receipt.unowned, landed)
        if (receipt.refused != null) return
        val capture = receipt.capture ?: return
        val ground = capture["aborted_ground"] as? JsonObject
        val physical = capture["component_debit"] as? JsonObject ?: ground?.get("plan") as? JsonObject
        val rawRows = (capture["rows"] as? JsonArray).orEmpty().map { row ->
            json.parseToJsonElement(row.jsonObject.getValue("row_json").jsonPrimitive.content).jsonObject
        }
        val physicalId = (physical?.get("rowId") as? JsonPrimitive)?.content
        val rawShot = ground?.get("shotJson")?.jsonPrimitive?.content?.let { json.parseToJsonElement(it).jsonObject }
            ?: rawRows.firstOrNull { it["id"]?.jsonPrimitive?.content == physicalId }
        val shot = rawShot?.let { storedShotFromBackupJson(it, json) }
        if (physical != null && shot != null) {
            val dose = physical["doseG"]?.jsonPrimitive?.floatOrNull
            onShotGround(shot.grinderId, dose)
            val disposition = if (ground != null) ShotDisposition.DiscardAborted else ShotDisposition.Record
            announceShot(shot, ShotEffectsInput(disposition, recordedHere = true, replay = false), dose, shot.durationMs, shot.yieldG)
        }
        if (ground != null && receipt.abortProof != null && recipeFifo.canKeepDiscard) {
            discardedShot = null
            // Nor is its curve the drink's, unless Undo keeps it.
            updateUi { it.copy(
                lastShot = null, discardToastMessage = "Aborted recipe shot discarded",
                recipeRun = if (it.shotInProgress) it.recipeRun else it.recipeRun.copy(shotRunId = null, discardedShotRunId = it.recipeRun.shotRunId),
            ) }
        } else if (shot != null) {
            val row = findShot(shot.id) ?: return
            updateUi { it.copy(lastShot = LastShot(row.durationMs, row.yieldG, row.peakPressure, row.peakTemp, row.completedAtMs, row.id)) }
            landed(row.id, rawShot.toString())
            kept(row, shotEffects(ShotDisposition.Record, recordedHere = true, replay = false))
            onShotKept(shot)
        }
        scope.launch { persistSawModel() }
        scope.launch { persistFlowCalibration() }
    }

    /**
     * The deleted-shots ledger (#723): a deleted shot's import key, so a
     * re-import of the same archive can't bring it back. A delete updates it
     * at once, under [ledgerLock], before the row leaves the store: a shot is
     * always live or on the ledger. A delete before the first load is held in
     * [ledgerPending] and folded in when the load lands, so it can't be lost
     * or saved over. Every save writes the ledger as it stands when the write
     * runs (saveStore's order), so the last write is the newest.
     */
    private val deletedShotStore = coffee.crema.history.DeletedShotStore(app)
    private val ledgerLock = Any()
    @Volatile private var deletedShots: List<coffee.crema.core.DeletedShot> = emptyList()
    /** The stored ledger couldn't be read this session: Merge is refused (#1013). */
    @Volatile private var deletedShotsUnavailable = false
    /** Guarded by [ledgerLock]. */
    private var ledgerLoaded = false
    /** Deletes before the first load, guarded by [ledgerLock]. */
    private val ledgerPending = mutableListOf<Pair<List<coffee.crema.core.DeletingShot>, Long>>()
    private val deletedShotsLoaded = CompletableDeferred<Unit>()

    /** When a backup file was last saved and the reminder dismissed (#619). */
    private val backupStamps = BackupStamps(app)

    init {
        // A delete held for the load is folded in and saved even if the
        // ViewModel ends meanwhile (#754): its row's delete still lands.
        scope.launch(start = CoroutineStart.ATOMIC) {
            withContext(NonCancellable) { loadDeletedShots() }
        }
        scope.launch {
            val file = backupStamps.fileBackupAtMs
            val dismissed = backupStamps.reminderDismissedAtMs
            updateUi { it.copy(storedData = it.storedData.copy(fileBackupAtMs = file, backupReminderDismissedAtMs = dismissed)) }
        }
        // What the screens show of the whole history (#310 A3b): worked out off the
        // main thread whenever the store's rows change, the newest change winning.
        scope.launch {
            historyStore.rowsVersion.collectLatest { v ->
                val state = withContext(Dispatchers.Default) { HistoryState.of(historyStore.rows(), v, historyStore::row) }
                updateUi { it.copy(history = state) }
            }
        }
    }

    /** Custom-profile persistence — a JSON file in filesDir. */
    private val customProfileStore = CustomProfileStore(app, json)
    private var customProfilesLoaded = false

    /** Pinned built-in ids (Favorites star) — a JSON file in filesDir. */
    private val pinnedProfileStore = PinnedProfileStore(app, json)

    /** When each profile was last loaded on Brew (#623: the library's Recent sort). */
    private val profileUseStore = coffee.crema.profiles.ProfileUseStore(app)
    private val hiddenProfileStore = HiddenProfileStore(app, json)

    // ── Raw profile caches ───────────────────────────────────────────────────

    /**
     * Raw built-in profile JSON, keyed by id — the full `CremaProfile` shape, kept
     * for upload because [MainUiState.profiles]'s thin model drops fields the wire
     * conversion ([cremaProfileToWire]) needs. Populated in [loadBuiltinProfiles].
     */
    private var builtinProfileJson: Map<String, String> = emptyMap()

    /** Built-in profiles parsed into the thin display model, cached for [refreshProfiles]. */
    private var builtinProfiles: List<CremaProfile> = emptyList()

    /**
     * Custom (user) profiles as complete `CremaProfile` JSON, newest first — the
     * editor's save target, persisted via [CustomProfileStore]. Kept as full JSON
     * (not the thin model) so every wire-relevant field round-trips on upload; see
     * [coffee.crema.profiles.patchCremaProfileJson].
     */
    private var customProfilesJson: List<String> = emptyList()

    /**
     * Pinned BUILT-IN profile ids (the Favorites star), persisted via
     * [PinnedProfileStore] and overlaid onto the built-ins in [refreshProfiles].
     * Customs carry `pinned` in their own JSON, so they aren't tracked here.
     */
    private var pinnedIds: Set<String> = emptySet()

    /** Hidden (archived) BUILT-IN profile ids, persisted via [HiddenProfileStore].
     *  Built-ins can't be deleted, so "archive" hides them from the active grid. */
    private var hiddenIds: Set<String> = emptySet()

    /**
     * Complete `CremaProfile` JSON by id — built-ins + customs — the lookup
     * the VM's startShot feeds to [cremaProfileToWire]. Rebuilt by [refreshProfiles].
     */
    private var profileJsonById: Map<String, String> = emptyMap()

    /**
     * A new / duplicated profile's complete base JSON, held between [startNewProfile]
     * / [duplicateProfile] and the editor's [saveProfile]; null otherwise.
     */
    private var draftProfileJson: String? = null

    /** The profile the editor opened on (REVIEW-FINAL-2 N2): a Save merges what the
     *  user changed against it onto the stored row, so a pin or a Quick Save written
     *  meanwhile stays. Set when the editor opens, and to what a Save wrote. */
    private var editorBaseJson: String? = null

    /** Where the editor was opened from (#646): its Save loads the profile only
     *  as the core's `save_load_plan` says for this origin. Set by every
     *  start*Profile / duplicate; Library (never loads) until one runs. */
    var editorOrigin: coffee.crema.core.SaveOrigin = coffee.crema.core.SaveOrigin.Library
        private set

    /** The aborted shot held for the undo window (not yet in history), and
     *  what it does when the Undo keeps it. */
    private var discardedShot: Pair<StoredShot, ShotEffects>? = null

    // ── VM lookups (the whole-profile JSON the shot/proxy paths need) ────────

    /** The complete profile JSON for [id] (built-in or custom), or null. */
    fun profileJson(id: String): String? = profileJsonById[id]

    /** Every custom profile, as core JSON (what a shared recipe embeds). */
    fun customProfiles(): List<String> = customProfilesJson

    /** Every profile, as core JSON, built-ins too (a recipe import matches against them). */
    fun allProfiles(): Collection<String> = profileJsonById.values

    /** Whether [id] resolves to any known profile (built-in or custom). */
    fun hasProfile(id: String): Boolean = profileJsonById.containsKey(id)

    /** Whether [id] was deleted: not in the library, once the customs are in. */
    fun profileGone(id: String): Boolean = customProfilesLoaded && !hasProfile(id)

    /** Whether every profile is read, so one missing is gone. */
    fun profilesKnown(): Boolean = customProfilesLoaded && builtinProfileJson.isNotEmpty()

    /** Whether [id] is a BUILT-IN profile (the config snapshot ships only customs). */
    fun isBuiltinProfile(id: String): Boolean = builtinProfileJson.containsKey(id)

    /** Adopt a complete custom-profile JSON into the library (newest first),
     *  refresh + persist — a hub's custom profile, which a remote adopts when
     *  it becomes standalone (issue 05). Returns once it is on disk, so the
     *  T6 commit never saves an `activeProfileId` that isn't (§7.5 step 5). */
    suspend fun adoptCustomProfile(raw: String) {
        customProfilesJson = listOf(raw) + customProfilesJson
        refreshProfiles()
        customProfileStore.save(customProfilesJson, ++customProfilesGeneration)
    }

    // ── Startup loads (called from the VM's init, same order as before) ──────

    /**
     * Load the core's built-in profiles once and seed the Brew header's active
     * selection. `builtinCremaProfiles()` is a sans-IO core call returning a
     * JSON array of `CremaProfile`; the adapter logic lives in the Rust core
     * (de1_domain::crema_profile) and every shell shares it. Failures are
     * swallowed — the header just shows "No profile selected".
     */
    fun loadBuiltinProfiles() {
        val raw = runCatching { builtinCremaProfiles() }.getOrElse {
            appendLog("Load built-in profiles failed: ${it.message}")
            return
        }
        val list = runCatching {
            json.decodeFromString(ListSerializer(CremaProfile.serializer()), raw)
        }.getOrElse {
            appendLog("Parse built-in profiles failed: ${it.message}")
            return
        }
        // Retain the full per-profile JSON (keyed by id) for upload — the thin
        // CremaProfile model decoded above is for display only and drops fields
        // the wire conversion needs.
        builtinProfileJson = runCatching {
            json.parseToJsonElement(raw).jsonArray.associate { element ->
                val id = element.jsonObject["id"]?.jsonPrimitive?.content.orEmpty()
                id to element.toString()
            }
        }.getOrElse { emptyMap() }
        builtinProfiles = list.map { p -> p.copy(preinfusionS = builtinProfileJson[p.id]?.let(::corePreinfusion)) }
        refreshProfiles(seedEmpty = true)
    }

    /** The core's pre-infusion seconds for a full profile JSON (cards, brew
     *  header); null when the core can't read it. */
    private fun corePreinfusion(raw: String): Float? = runCatching { preinfusionSeconds(raw) }.getOrNull()

    /** Test seam: the window where a shot assembles, off the state it read. */
    @androidx.annotation.VisibleForTesting
    internal var assembling: () -> Unit = {}

    /** Test seam: a kept shot offered to the upload destinations. */
    @androidx.annotation.VisibleForTesting
    internal var offeredForUpload: (ShotRow) -> Unit = {}

    /**
     * An edit of the whole list (a merge, the legacy backend's cap) on the
     * history store's rows as they stand (#310 A3b): the rows it adds or
     * changes are in memory at once, and the rows it leaves out are let go
     * ([HistoryStore.drop]: gone on the legacy backend, kept on `shots.db`,
     * where only a named delete removes a row). Returns the list it made.
     * Not saved: the caller saves ([saveHistory]).
     */
    private fun editHistory(edit: (HistoryRows) -> HistoryRows): List<ShotRow> =
        historyStore.edit { rows -> edit(rowsForEdit(rows)) }

    /** The cap the view has now: none from P6a, but on the legacy backend. */
    private val viewCap: Int? get() = historyStore.viewCap

    /** [viewCap], for a Visualizer pull's plan. */
    val historyCap: Int? get() = viewCap

    private fun coreHealth(h: coffee.crema.persist.StoreHealth) = when (h) {
        coffee.crema.persist.StoreHealth.LOADING -> coffee.crema.core.LocalHealth.Loading
        coffee.crema.persist.StoreHealth.OK -> coffee.crema.core.LocalHealth.Ok
        coffee.crema.persist.StoreHealth.ABSENT -> coffee.crema.core.LocalHealth.Absent
        coffee.crema.persist.StoreHealth.DAMAGED -> coffee.crema.core.LocalHealth.Damaged
        coffee.crema.persist.StoreHealth.UNAVAILABLE -> coffee.crema.core.LocalHealth.Unavailable
    }

    /** When a bag's grind for a grinder was last saved here (bag, grinder), for [autoSaveGrind]. The
     * bag's own `updatedAt` can't say: a shot's debit stamps it too. */
    private val grindSavedAt = java.util.concurrent.ConcurrentHashMap<Pair<String, String>, Long>()

    /** Every library edit here, noting the grinds it saves ([grindSavedAt]). */
    private fun editRows(rows: (LibraryRows) -> LibraryRows, rest: (MainUiState) -> MainUiState) {
        var saved = emptyList<Pair<String, String>>()
        applyRows({ before ->
            rows(before).also { after ->
                val was = before.beans.associateBy { it.id }
                saved = after.beans.flatMap { b ->
                    val a = was[b.id]
                    if (a == null || a.grinds == b.grinds) return@flatMap emptyList()
                    (a.grinds.orEmpty() + b.grinds.orEmpty()).map { it.grinderId }.distinct()
                        .filter { a.savedGrind(it)?.grind != b.savedGrind(it)?.grind }.map { b.id to it }
                }
            }
        }, rest)
        val now = System.currentTimeMillis()
        saved.forEach { grindSavedAt[it] = now }
    }

    private fun editBeans(edit: (BeanRows) -> BeanRows) = editRows({ it.copy(beans = edit(it.beans)) }, { it })

    private fun editRoasters(edit: (RoasterRows) -> RoasterRows) = editRows({ it.copy(roasters = edit(it.roasters)) }, { it })

    /** How many older rows the cap dropped for a row made here, from the edit's
     *  last run (an update can run its lambda again). */
    private inner class CapCut {
        var dropped = 0

        /** A save that drops a row says so (#310 P0). Pinned rows never go (#311). */
        fun say() {
            // From P3a a row past the cap stays in the store, hidden: nothing was dropped.
            if (!historyStore.usesSql) historyCutNotice(dropped, newKept = true)?.let(notify)
        }
    }

    /** These rows with [shot], made here, added by date and capped; [cut]
     *  counts what the cap dropped. */
    private fun HistoryRows.withMade(shot: ShotRow, cut: CapCut): HistoryRows {
        val next = historyWith(listOf(shot), this, keepId = shot.id, cap = viewCap)
        val kept = next.mapTo(HashSet()) { it.id }
        cut.dropped = count { it.id !in kept }
        return next
    }

    /**
     * [row], made here, into the history: on `shots.db` straight into the
     * store's memory, with no pass over the other rows (REVIEW-467 N4); on the
     * legacy backend in by date and capped ([withMade]), [cut] counting what
     * the cap dropped. Not saved: the caller saves.
     */
    private fun addMade(row: ShotRow, cut: CapCut) {
        if (viewCap == null) {
            cut.dropped = 0
            historyStore.put(listOf(row))
        } else {
            editHistory { rows -> rows.withMade(row, cut) }
        }
    }

    /** What to say of rows the view's cap let go: dropped on the legacy backend, kept (hidden) on `shots.db`. */
    private fun droppedNotice(dropped: Int): String = if (historyStore.usesSql) "" else historyDroppedNotice(dropped)

    /**
     * Write what the history store holds in memory and hasn't written
     * ([HistoryStore.flush]: upserts only, from P3a), then show what couldn't
     * be saved.
     */
    private suspend fun persistHistory(): Boolean {
        val ok = historyStore.flush()
        noteUnsaved()
        return ok
    }

    /**
     * Write [rows]' ids as one batch: a restore's merge step, past any cap.
     * Memory has held every restored row since the settle, so each is written
     * as memory holds it now ([HistoryStore.flush] of these ids, read under
     * the lock): an edit or an upload stamp made since isn't undone, and a row
     * deleted since stays gone (REVIEW-470 B1).
     */
    private suspend fun persistHistoryAll(rows: List<ShotRow>): Boolean {
        val ok = historyStore.flush(rows.map { it.id })
        noteUnsaved()
        return ok
    }

    private suspend fun noteUnsaved() {
        val unsaved = historyUnsaved
        if (uiState().historyUnsaved != unsaved) updateUi { it.copy(storedData = it.storedData.copy(historyUnsaved = unsaved)) }
        // The statfs after a save, off the main thread (PR #1014 review 14).
        val free = withContext(Dispatchers.IO) { historyStore.freeBytes() }
        storageLevelIs(free)
        keepSpaceReserveSoon()
    }

    /**
     * Read the free space where the history lives and set the storage notices
     * (#310 P6a, SPEC §1): after each save (off the main thread), at load and
     * on resume. A statfs, cheap enough for every save. The getting-full
     * notice, once dismissed, comes back only after the space recovers and
     * runs low again. What couldn't be saved before is tried again.
     */
    fun checkStorage() {
        storageLevelIs(historyStore.freeBytes())
        keepSpaceReserveSoon()
        if (historyUnsaved.isNotEmpty() || historyStore.takesWaiting() > 0) scope.launch { persistHistory() }
        if (bagCopyOwed) scope.launch { writeBagCopy() }
    }

    private fun storageLevelIs(freeBytes: Long) {
        val level = coffee.crema.history.StorageSpace.levelOf(freeBytes)
        val s = uiState()
        if (s.storageLevel == level) return
        updateUi { it.copy(storedData = it.storedData.copy(storageLevel = level, storageNoticeDismissed = it.storageNoticeDismissed && level != coffee.crema.history.StorageLevel.OK)) }
    }

    /** The user dismissed the getting-full notice. */
    fun dismissStorageNotice() = updateUi { it.copy(storedData = it.storedData.copy(storageNoticeDismissed = true)) }

    /** Not now: the backup reminder stays away for another 14 days, and until there are newer shots (#619). */
    fun dismissBackupReminder() {
        val at = System.currentTimeMillis()
        backupStamps.noteDismissed(at)
        updateUi { it.copy(storedData = it.storedData.copy(backupReminderDismissedAtMs = at)) }
    }

    /**
     * Write the history's edits in the background. Every edit is in the
     * store's memory already, so every reader has it now (#310 A3a, A3b);
     * the write takes what memory holds as it runs.
     */
    private fun saveHistory() {
        shotEditCounts.historySaves++
        scope.launch { persistHistory() }
    }

    /** [loadLibrary] has put the bags in the UI state, or found them unreadable. */
    internal val libraryLoaded = CompletableDeferred<Unit>()

    /** Load the persisted bean library into the UI snapshot at startup. */
    suspend fun loadLibrary() {
        val snapshot = library.loadSnapshot()
        val lib = snapshot.library
        // Photos stored under the old, colliding file names move to the new
        // ones before anything reads them (#722 review), only for bags that
        // still have a photo (#730); then any a migration set aside that a
        // bag still names comes back.
        withContext(Dispatchers.IO) {
            runCatching {
                BeanImageStore.migrateLegacyNames(app, BeanImageStore.photoClaimants(lib.beans)) { appendLog(it) }
                BeanImageStore.recoverSetAside(app, lib.beans) { appendLog(it) }
            }
                .onFailure { appendLog("Bag photos: couldn't move to the new file names: ${it.message}") }
        }
        uiStore.installLibrary(snapshot)
        library.openSaves()
        libraryLoaded.complete(Unit)
        // Off this chain: the history may still be opening, and moving its rows.
        scope.launch { historyStore.libraryRead() }
    }

    /**
     * Load the shot log, off the startup chain (#310 P3a): the rows only, no
     * series (P4a), so the startup sequence (prefs, auto-connect) never waits
     * on it. The first launch moves the rows into `shots.db` here. The rows
     * **merge** with what memory holds by then, so a shot captured before they
     * landed survives. A shot's series loads when something needs it
     * ([loadShot]).
     */
    suspend fun loadHistory() {
        val loaded = landed
        historySettled = false
        val load = historyStore.loadAll()
        land(load, loaded)
    }

    /** [load] into the UI state, merged with the rows made meanwhile.
     *  Returns how many rows the view's cap let go (dropped on the legacy backend). */
    private suspend fun land(
        load: coffee.crema.history.HistoryLoad,
        loaded: CompletableDeferred<Unit>,
    ): Int {
        // A change the store's journal couldn't land and set aside is said, not only logged (#1262).
        historyStore.takeRefusedChanges().takeIf { it > 0 }?.let { n ->
            notify(if (n == 1) "1 change couldn't be saved" else "$n changes couldn't be saved")
        }
        var madeHere: List<ShotRow> = emptyList()
        var dropped = 0
        try {
            // The store's memory holds the rows it loaded and the rows made here since
            // it last opened, which it hasn't written (#310 A3b), with those it held before a
            // reload that the load didn't bring. A row can be in both under another id, if it
            // came from Visualizer: the loaded one stays.
            val now = historyStore.rows()
            val unwritten = historyStore.unwritten().mapTo(HashSet()) { it.id }
            val made = now.filter { it.id in unwritten }
            val loadedRows = now.filter { it.id !in unwritten }
            madeHere = madeWhileRefused(made, loadedRows)
            val keep = madeHere.mapTo(HashSet()) { it.id }
            val drop = made.map { it.id }.filterNot { it in keep }
            historyStore.drop(drop)
            historyStore.unstage(drop)
            if (madeHere.isNotEmpty()) {
                // In by date, and on the legacy backend capped, as when they were made.
                val ids = madeHere.mapTo(HashSet()) { it.id }
                editHistory { rows ->
                    val mine = rows.filter { it.id in ids }
                    val merged = mergeHistory(mine, rows.filter { it.id !in ids }, cap = viewCap)
                    dropped = merged.dropped
                    rows.with(merged.rows)
                }
            }
            updateUi { it.copy(storedData = it.storedData.copy(historyLoaded = true, historyHealth = load.health, historyLost = historyStore.lostChoices, historyError = historyStore.lastError, historyFlipError = historyStore.flipError, historyTooNew = historyStore.tooNew)) }
            historySettled = when (load.health) {
                // A damaged shots.json moved as nothing: its rows, pinned ones too, weren't read.
                HistoryHealth.OK -> !historyStore.sourceDamaged
                HistoryHealth.LEGACY -> historyStore.storeHealth.let { it == coffee.crema.persist.StoreHealth.OK || it == coffee.crema.persist.StoreHealth.ABSENT }
                else -> false
            }
            historyStore.openSaves()
            checkStorage()
            rowsLoaded.complete(Unit)
            // A shot made before the rows landed, and memory's newer versions, go into the store now.
            if (historyStore.takeKeptNewer() || madeHere.isNotEmpty()) persistHistory()
            if (load.health == HistoryHealth.LEGACY && !legacyNoticed) {
                legacyNoticed = true
                notify("Shot history stays in its old format for now, keeping the newest ${coffee.crema.history.HistoryStore.LEGACY_MAX_SHOTS}. It will try again at the next launch.")
            }
        } finally {
            loaded.complete(Unit)
            _rowsReadyFlow.value = rowsReady
        }
        return dropped
    }

    /**
     * The stage-1 history index (#310 A1): its boot check, and a full diff on
     * a miss ([force]: one anyway). Nothing reads the index yet.
     */
    suspend fun syncHistoryIndex(force: Boolean = false): coffee.crema.history.IndexDiffReport? = historyStore.syncIndex(force)

    /** The index's health and a row-by-row check against `shots.db`, for the debug screen. */
    suspend fun historyIndexHealth(): coffee.crema.history.IndexHealth = historyStore.indexHealth()

    /** History's reads of the index while it can answer, else null: the in-memory rows (#310 A2). */
    val historyIndexReads: kotlinx.coroutines.flow.StateFlow<coffee.crema.history.HistoryIndexReads?> get() = historyStore.indexReads

    /** Why History reads the in-memory rows now, or null (the debug screen). */
    val historyIndexFallback: String? get() = historyStore.fallbackReason

    /** The live bean and method libraries into the index (#310 A2): derived data its coffee, tag and method answers read. */
    suspend fun mirrorHistoryLive(live: coffee.crema.core.HistoryLive): Boolean =
        historyStore.setIndexLive(live).also { liveKept = if (it) live to historyIndexReads.value?.bridge else null }

    /** The libraries the history has, and the open store that took them. */
    @Volatile private var liveKept: Pair<coffee.crema.core.HistoryLive, Any?>? = null

    /** [mirrorHistoryLive] of the libraries in [ui]. Not before the bean library is read: a history told of no
     *  bags goes by the names its shots were pulled under. Whether the history has them. */
    suspend fun mirrorHistoryLive(ui: MainUiState): Boolean {
        if (!uiStore.libraryRead) return false
        return mirrorHistoryLive(coffee.crema.history.historyLiveOf(ui.beans, ui.roasters, ui.customMethods))
    }

    /** What [BehindFeed] reads. The libraries are sent only when the history doesn't have them: sending them is a change of its own. */
    val behindReads = object : BehindReads {
        override suspend fun liveIn(): Boolean {
            val ui = uiState()
            if (!uiStore.libraryRead || !historyStore.onHistoryDb) return false
            val live = coffee.crema.history.historyLiveOf(ui.beans, ui.roasters, ui.customMethods)
            return liveKept == live to historyIndexReads.value?.bridge || mirrorHistoryLive(live)
        }

        override suspend fun shots(pair: String): String? = historyStore.shotsBehind(pair)

        override suspend fun curve(id: String): String? = loadShotOrNull(id)?.let { shot ->
            val record = coffee.crema.visualizer.wireShotJson(shot, forBackup = true)["record"] as kotlinx.serialization.json.JsonObject
            coffee.crema.core.behindCurve(record.getValue("samples").toString())
        }
    }

    suspend fun compareHistoryIndex(): coffee.crema.history.IndexComparison? = historyStore.compareIndex()

    /** The legacy-backend notice is said once per session. */
    private var legacyNoticed = false

    /** Load the shot log again, once it can be read (the legacy backend's refused
     *  file). Shots made while it couldn't be stay, and go into it now. Everything
     *  that reads a series waits for this load too. */
    suspend fun reloadHistory() {
        val loaded = reloading()
        val dropped = land(historyStore.loadAll(), loaded)
        if (dropped > 0) notify("Shot history reloaded${droppedNotice(dropped)}")
    }

    /**
     * Try the store again: a move that didn't finish, either half (Settings' Try
     * again), or a store that wouldn't open (the banner, the timer and each resume). The rows in memory
     * merge in, as at launch.
     */
    suspend fun retryHistory() {
        val before = historyStore.health
        if (before == HistoryHealth.LOST || historyStore.tooNew) return
        if (before != HistoryHealth.OK) {
            val load = historyStore.retry()
            if (load.health == before && load.health != HistoryHealth.LEGACY) {
                updateUi { it.copy(storedData = it.storedData.copy(historyError = historyStore.lastError, historyTooNew = historyStore.tooNew)) }
                return
            }
            landAgain(load)
        }
        finishMove()
        // What waits to be written goes again, into the store that opened.
        retryRecipeDrain()
    }

    /** The other half of a move to `history.db` that didn't finish, if there is one: recipes need it. */
    private suspend fun finishMove() {
        val moved = historyStore.finishMove()
            ?: return updateUi { it.copy(storedData = it.storedData.copy(historyFlipError = historyStore.flipError)) }
        landAgain(moved)
    }

    /** The rows are on their way again: who waits for them ([awaitRows]) waits for the one returned. */
    private fun reloading() = CompletableDeferred<Unit>().also {
        landed = it
        _rowsReadyFlow.value = false
    }

    private suspend fun landAgain(load: coffee.crema.history.HistoryLoad) = land(load, reloading())

    /** What the user chose for a lost store: each is explicit (SPEC §6). */
    enum class LostChoice { SNAPSHOT, OLD_COPY, START_EMPTY }

    /** Rebuild a lost store the way the user chose, then load it, and move an older one on to `history.db`. */
    suspend fun resolveLostHistory(choice: LostChoice) {
        if (historyStore.health != HistoryHealth.LOST) return
        val load = when (choice) {
            LostChoice.SNAPSHOT -> historyStore.restoreSnapshot()
            LostChoice.OLD_COPY -> historyStore.recoverOldCopy()
            LostChoice.START_EMPTY -> historyStore.startEmpty()
        }
        // The rebuilt file holds no live bags, and no change of theirs may come to send them.
        if (historyStore.onHistoryDb && !mirrorHistoryLive(uiState())) appendLog("The bags didn't reach the rebuilt history")
        landAgain(load)
        if (load.health == HistoryHealth.OK) notify("Shot history is back: ${historyStore.rows().size} shots")
        finishMove()
    }

    /**
     * Whether a cleanup that spares pinned shots may run (#311): the rows are in
     * the history, from a load that read them or found no file. Not before, as
     * an early BLE connect would see no pinned shots, and not after a damaged or
     * unavailable load, as an unread row may be a pinned one. Set as the rows
     * land, so a load in progress never counts.
     */
    @Volatile var historySettled: Boolean = false
        private set

    /** Whether a Visualizer pull may run: not while the rows couldn't be read,
     *  as it would match against a list that doesn't hold them. */
    val historyRefused: Boolean get() = historyStore.savesRefused

    /** Completes once the rows are in the UI state (SPEC §3 `rowsLoaded`): the
     *  gate for code that reads the history as a whole. */
    private val rowsLoaded = CompletableDeferred<Unit>()

    /** Completes once the latest load (the first, or a reload, a retry, a lost
     *  store's rebuild) has landed in the UI state. */
    @Volatile private var landed = CompletableDeferred<Unit>()

    /** Wait for the rows ([rowsLoaded]) and for any load in progress to land:
     *  everything that reads the history as a whole (backup, export, uploads,
     *  a Visualizer pull, a restore) awaits this first. No series is loaded:
     *  what needs one calls [loadShot] (#310 P4a). */
    suspend fun awaitRows() {
        rowsLoaded.await()
        landed.await()
    }

    /** Whether the rows have landed ([awaitRows]). */
    val rowsReady: Boolean get() = rowsLoaded.isCompleted && landed.isCompleted

    private val _rowsReadyFlow = kotlinx.coroutines.flow.MutableStateFlow(false)

    /**
     * [rowsReady] as a flow, for what derives from it (Sharing's counts read it
     * through the destinations' `shotsSettled`): set as each load lands, after
     * [rowsLoaded] and [landed] complete, and cleared when a reload starts.
     */
    val rowsReadyFlow: kotlinx.coroutines.flow.StateFlow<Boolean> get() = _rowsReadyFlow

    // ── The history's rows: the store's, never the UI state's (#310 A3a, A3b) ──

    /**
     * Every row, newest first: the history store's, in memory, with every
     * edit made so far ([HistoryStore.rows]), read in one go (SPEC S3). What
     * every reader of the whole history reads: sync's planners and backlogs,
     * backups and exports, imports' id checks, the screens' counts, and
     * History's list while the index can't answer.
     */
    fun historyRows(): List<ShotRow> = historyStore.rows()

    /** [historyRows], under the names its callers knew it by. */
    fun allShots(): List<ShotRow> = historyRows()
    fun syncRows(): List<ShotRow> = historyRows()

    /**
     * The row [id] as the store holds it now ([HistoryStore.row]): every
     * lookup by id, what an upload re-reads before it goes, and what "is it
     * gone, is it bound" reads after (P3 spec, #354 review). Null = deleted.
     */
    fun findShot(id: String): ShotRow? = historyStore.row(id)
    fun syncShot(id: String): ShotRow? = findShot(id)

    /** Test seam: the store's health now, and a mid-session loss as SQLite's error handler makes one ([HistoryStore.quarantineForTest]). */
    @androidx.annotation.VisibleForTesting
    internal val historyHealthForTest: HistoryHealth get() = historyStore.health

    @androidx.annotation.VisibleForTesting
    internal fun quarantineHistoryForTest(aside: File) = historyStore.quarantineForTest(aside)

    /** Bumped whenever the rows change: what derives from them follows it. */
    val syncRowsVersion: kotlinx.coroutines.flow.StateFlow<Long> get() = historyStore.rowsVersion

    /** Whether [shot] has a curve: staged, or (its summary says so) on disk. */
    fun hasCurve(shot: ShotRow): Boolean = historyStore.hasCurve(shot)

    /** Whether shot [id] has its profile, staged or stored. */
    fun shotHasProfile(id: String): Boolean = historyStore.hasProfile(id)

    /**
     * The shot [id] whole, its series, profile and brew series under its row as
     * it stands now (SPEC §4 `loadShot`). Waits for the rows. Null when no row
     * has it. Throws [coffee.crema.history.HistoryReadException] when it can't
     * be read just now: that says nothing about the shot, so a caller never
     * reads it as having no curve.
     */
    suspend fun loadShot(id: String): StoredShot? {
        awaitRows()
        val full = historyStore.loadShot(id) ?: return null
        // The row as the store holds it (#310 A3a): an upload builds its payload from this.
        val row = findShot(id) ?: return null
        return row.joined(full)
    }

    /** [loadShot], or null (and a line in the log) when it can't be read: for what can only show it. */
    /** The run record [id] as stored, or null. */
    suspend fun runJson(id: String): String? = historyStore.runJson(id)

    /** Shot [id] out of its recipe run ([HistoryStore.takeOutOfRun]). Throws with nothing changed. */
    suspend fun takeOutOfRun(id: String) {
        check(!restoreRunning()) { "A restore is running" }
        historyStore.takeOutOfRun(id)
    }

    /** Its Undo ([HistoryStore.putBackInRun]). */
    suspend fun putBackInRun(runId: String, id: String) {
        check(!restoreRunning()) { "A restore is running" }
        historyStore.putBackInRun(runId, id)
    }

    /** The run records of [ids] as stored; a missing one is left out. */
    suspend fun runsJson(ids: List<String>): List<String> = historyStore.runsJson(ids)

    /** Shot [id]'s row in the core's shape, or null when it isn't in the history any more. Throws when it can't be read. */
    suspend fun coreShotRow(id: String): String? =
        historyStore.nativeRowJson(id) ?: loadShot(id)?.let { coffee.crema.visualizer.wireShotJson(it, forBackup = true).toString() }

    suspend fun loadShotOrNull(id: String): StoredShot? =
        runCatching { loadShot(id) }.onFailure { appendLog("Couldn't read shot $id: ${it.message}") }.getOrNull()

    /** The row for [shot], made or brought here whole: its heavy parts wait for the next save ([HistoryStore.stage]). */
    private fun staged(shot: StoredShot): ShotRow = historyStore.stage(shot)

    /**
     * The row [id] changed by [transform], on the row as the store holds it
     * now, in memory at once (every reader has it from here) and then
     * written. Not saved when the store holds no such row. The changed row.
     */
    private fun editShot(id: String, transform: (ShotRow) -> ShotRow): ShotRow? {
        val next = historyStore.update(id, transform) ?: return null
        saveHistory()
        return next
    }

    /** Rows whose curve or row couldn't be saved: the lasting banner's. */
    val historyUnsaved: Set<String> get() = historyStore.notSaved

    /** Load the pinned/hidden built-in overlays at startup (before the customs). */
    suspend fun loadProfileMeta() {
        pinnedIds = pinnedProfileStore.load()
        pinnedProfileStore.openSaves()
        hiddenIds = hiddenProfileStore.load()
        hiddenProfileStore.openSaves()
        val used = withContext(Dispatchers.IO) { profileUseStore.load() }
        updateUi { it.copy(profileLastUsed = used) }
    }

    /** A profile was loaded on Brew: stamp it for the library's Recent sort (#623). */
    fun noteProfileUsed(id: String) {
        val at = System.currentTimeMillis()
        scope.launch {
            val used = withContext(Dispatchers.IO) { profileUseStore.stamp(id, at) }
            updateUi { it.copy(profileLastUsed = used) }
        }
    }

    /** Load the persisted custom profiles into the merged list at startup. */
    suspend fun loadCustomProfiles() {
        // The top-level brew temp follows the first step (the dial's anchor):
        // re-derived for customs saved before that rule.
        customProfilesJson = customProfileStore.load().map(::derivedBrewTemp)
        customProfilesLoaded = true
        customProfileStore.openSaves()
        refreshProfiles(seedEmpty = true)
    }

    /** [raw] with its top-level brew temp derived from its first step by the
     *  core, so the cards, the dial and the editor show the same number; a
     *  profile the core can't read is kept as it is. */
    /** [raw] with its brew temp derived from the first step, and a ratio
     *  profile's grams kept equal to dose × ratio (#662): every save and load
     *  goes through it, so a stored `yieldOut` never goes stale. */
    private fun derivedBrewTemp(raw: String): String = runCatching {
        coffee.crema.core.withRatioYieldJson(withDerivedBrewTemp(raw))
    }.getOrDefault(raw)

    /**
     * The editor's segments after its Brew temp field moved to [target]: the
     * core shifts every step by the difference from the first step's
     * temperature, keeping the shape and the bounds (Decenza
     * `applyTemperatureToProfile`). Unchanged when the profile can't be found
     * or read.
     */
    fun editorBrewTemp(id: String, segments: List<SegmentEdit>, target: Double): List<SegmentEdit> {
        val base = draftProfileJson?.takeIf { uiState().editingProfileId == id } ?: profileJsonById[id] ?: return segments
        return runCatching {
            val edited = withEditedSegmentsJson(base, segments, json)
            val shifted = effectiveCremaProfile(edited, """{"brewTemp":$target}""")
            val temps = json.parseToJsonElement(shifted).jsonObject["segments"]!!.jsonArray
                .map { it.jsonObject["temp"]?.jsonPrimitive?.floatOrNull }
            segments.mapIndexed { i, seg -> temps.getOrNull(i)?.let { seg.copy(temp = it) } ?: seg }
        }.getOrDefault(segments)
    }

    /** The editor's Brew temp field range for these [segments]: the core's
     *  `brew_temp_range` (F6), so no step leaves the core's bounds after a
     *  shift. Null when the draft can't be built (the caller falls back). */
    fun editorBrewTempRange(id: String, segments: List<SegmentEdit>): Pair<Double, Double>? {
        val base = draftProfileJson?.takeIf { uiState().editingProfileId == id } ?: profileJsonById[id] ?: return null
        return runCatching {
            val r = json.decodeFromString(BrewTempRange.serializer(), brewTempRange(withEditedSegmentsJson(base, segments, json)))
            r.min.toDouble() to r.max.toDouble()
        }.getOrNull()
    }

    // ── Profile list derivation + persistence ────────────────────────────────

    /**
     * Recompute the merged profile list (customs first, then built-ins) and the
     * id → full-JSON upload map from the two raw-JSON sources. Seeds the active
     * selection to the first profile when none is set. Called whenever the
     * built-in or custom sources change.
     */
    private fun refreshProfiles(seedEmpty: Boolean = false) {
        val customThin = customProfilesJson.mapNotNull { raw ->
            runCatching { json.decodeFromString(CremaProfile.serializer(), raw) }.getOrNull()
                ?.copy(preinfusionS = corePreinfusion(raw))
        }
        // Customs carry `pinned` in their own JSON; built-ins get the Favorites
        // star overlaid from the persisted [pinnedIds] set (they re-decode from the
        // core each launch with pinned=false).
        val all = customThin + builtinProfiles.map { it.copy(pinned = pinnedIds.contains(it.id)) }
        profileJsonById = buildMap {
            putAll(builtinProfileJson)
            customProfilesJson.forEach { raw ->
                profileIdOf(raw, json)?.takeIf { it.isNotEmpty() }?.let { put(it, raw) }
            }
        }
        // Self-heal a stale selection (a hidden built-in restored from prefs,
        // a custom a restore replaced) by reseeding to the first visible
        // profile, and seed an empty one at the startup loads ([seedEmpty]).
        // No selection is kept otherwise: deleting or hiding the active
        // profile clears it (review 2026-11-21 F5), and a later refresh (a
        // pin, an import) must not pick one behind the user's back.
        val own = uiState().activeProfileId
        val current = own?.takeIf { id -> all.any { it.id == id } }
        updateUi { st ->
            // A selection the user cleared stays clear at the startup loads too (follow-up 5).
            val reseed = if (own != null || (seedEmpty && !st.profileCleared)) all.firstOrNull { it.id !in hiddenIds }?.id else null
            val active = current ?: reseed
            // A reseeded selection is a profile change: the override goes too.
            val reseeded = if (active == st.activeProfileId) st else st.withActiveProfileId(active)
            reseeded.copy(profiles = all, hiddenProfileIds = hiddenIds)
        }
    }

    /** Persist the current custom profiles (best-effort, off the main thread). */
    private fun persistCustomProfiles() {
        val snapshot = customProfilesJson
        // Numbered as the snapshot is taken: the store skips one that lands
        // after a newer one (the awaited T6 adoption save, say).
        val generation = ++customProfilesGeneration
        scope.launch { customProfileStore.save(snapshot, generation) }
    }

    /** The last custom-profile snapshot's number. */
    private var customProfilesGeneration = 0L

    /**
     * Toggle a profile's Favorites star (the `pinned` flag the Quick-Controls
     * favorites strip reads). Custom → patch + persist its own JSON; built-in →
     * flip membership in the persisted [pinnedIds] set. Either way [refreshProfiles]
     * re-derives the merged list so the card, header count, and favorites strip
     * stay in lock-step.
     */
    fun togglePinProfile(id: String) {
        val profile = uiState().profiles.firstOrNull { it.id == id } ?: return
        val next = !profile.pinned
        if (profile.source == "custom") {
            val base = customProfilesJson.firstOrNull { profileIdOf(it, json) == id } ?: return
            val patched = runCatching { setProfilePinnedJson(base, next, json) }.getOrElse {
                appendLog("Pin profile failed: ${it.message}"); return
            }
            customProfilesJson = customProfilesJson.map { if (profileIdOf(it, json) == id) patched else it }
            refreshProfiles()
            persistCustomProfiles()
        } else {
            pinnedIds = if (next) pinnedIds + id else pinnedIds - id
            refreshProfiles()
            val snapshot = pinnedIds
            scope.launch { pinnedProfileStore.save(snapshot) }
        }
    }

    /** What an in-place Quick Controls Save replaced, until its Undo goes. */
    private data class QuickSaveUndo(
        val seq: Long,
        /** What the Save wrote, for the core's guarded Undo (`quick_save_undo`, REVIEW-CORE M2). */
        val wrote: coffee.crema.core.QuickSaveUndo,
        /** The profile's body before the Save; null when it wrote a recipe. */
        val previousJson: String? = null,
        /** What the core is told of a recipe's Undo ([QuickSaveRecipe.cup]). */
        val cup: JsonElement = JsonNull,
    )

    private var quickSaveUndo: QuickSaveUndo? = null
    private var quickSaveSeq = 0L

    /**
     * Quick Controls' **Save** (review 2026-11-21 F1): write each changed part
     * of the core's plan ([quickSavePlan], `quick_save_plan`) to its owner, in
     * one message. The grind goes to the active bag's row for the active
     * grinder (#488, the core's `save_bag_grind`: adds the row, never moves
     * the star). The recipe dials go to the profile: a custom one is updated
     * in place (Undo in the message) unless [asNew]; a built-in, or [asNew],
     * becomes a copy named [copyName], made active unless the core's plan holds
     * it back ([QuickSavePlan.activateCopy], #611). A copy without a name
     * writes nothing (the prompt asks first). A Save that writes retires the
     * older Save's Undo message (follow-up 3). Runs on the device that owns
     * the session: a remote sends it here (review F8). With a recipe armed the
     * dials go to its steps instead (#1390), unless [toProfile]. [done]: the
     * Done line's Save, of what that cup was made with (#1494).
     */
    suspend fun quickSave(
        copyName: String? = null,
        asNew: Boolean = false,
        toProfile: Boolean = copyName != null,
        now: Long = System.currentTimeMillis(),
        grindOnly: Boolean = false,
        done: Boolean = false,
    ): CommandOutcome = brewSave.inTurn { quickSaveInTurn(copyName, asNew, toProfile, now, grindOnly, done) }

    private suspend fun quickSaveInTurn(copyName: String?, asNew: Boolean, toProfile: Boolean, now: Long, grindOnly: Boolean, done: Boolean): CommandOutcome {
        // The selections and dials on screen: on the hub (where a remote's Save
        // lands too, review F8) they are its own; a remote sends Save there.
        // This cup as the core holds it now, so a Save right after a tap
        // writes the tap (#751 review).
        val read = brewSave.read(done)
        if (done && read.recipe == null) return CommandOutcome.Refused("Nothing to save")
        val s = effectiveState().let { st -> read.cup?.let { st.copy(resolvedCup = it) } ?: st }
        val plan = quickSavePlan(s.quickSaveInput(read.recipe).copy(toProfile = toProfile)).let { p ->
            // The ready card's grind line saves the grind alone (#662).
            if (grindOnly) p.copy(writesRecipe = false, recipe = null, enabled = p.grind != null) else p
        }
        if (!plan.enabled) return CommandOutcome.Refused("Nothing to save")
        val copying = plan.writesRecipe && (asNew || plan.profileWrite == coffee.crema.core.QuickSaveProfileWrite.Copy)
        val name = copyName?.trim()?.takeIf { it.isNotEmpty() }
        // The name was for a built-in recipe's copy (#1215), and Brew has no such recipe now.
        if (copyName != null && !asNew && !toProfile && plan.recipe?.copy != true) return CommandOutcome.Refused("Nothing to save")
        if ((copying || plan.recipe?.copy == true) && name == null) return CommandOutcome.Refused("A copy needs a name")
        // Everything that can fail first: nothing is written unless all of it can be.
        var base: String? = null
        var written: String? = null
        if (plan.writesRecipe) {
            val id = plan.profileId ?: return CommandOutcome.Refused("No profile")
            base = profileJsonById[id] ?: return CommandOutcome.Refused("That profile isn’t here")
            // The dial baked in by the core exactly as a shot runs it: brew temp
            // shifts every segment, pre-infusion rescales the leading segments,
            // dose / yield replace (id / name / everything else preserved).
            val cup = json.encodeToString(coffee.crema.core.CupChanges.serializer(), s.cupChanges())
            val effective = runCatching { effectiveCremaProfile(base, cup) }.getOrElse {
                appendLog("Save profile failed: ${it.message}")
                return CommandOutcome.Refused("Save failed")
            }
            written = if (copying) {
                runCatching { quickPresetJson(effective, name!!, json) }.getOrElse {
                    appendLog("Save profile failed: ${it.message}")
                    return CommandOutcome.Refused("Save failed")
                }
            } else {
                effective
            }
        }
        val parts = mutableListOf<String>()
        var undo: QuickSaveUndo? = null
        // A copy the lock kept from loading: the message offers "Load now".
        var heldCopy: String? = null
        var heldRecipe: String? = null
        var heldNote = plan.copyLoadNote
        plan.recipe?.takeIf { it.copy }?.let { to ->
            val id = brewSave.copyRecipe(to.doc.toString(), name!!) ?: return CommandOutcome.Refused("Couldn’t save the recipe")
            parts += "Saved “$name”"
            // A drink that isn't finished goes on: picking the copy would end it.
            if (to.keepRun != true) {
                brewSave.pickCopy(id, name, to.id)?.let { refused ->
                    heldRecipe = id
                    heldNote = refused
                }
            }
        }
        plan.recipe?.takeUnless { it.copy }?.let { to ->
            val before = brewSave.recipe(to.id)
            if (before == null || !brewSave.putRecipe(to.doc.toString())) return CommandOutcome.Refused("Couldn’t save the recipe")
            val stored = brewSave.recipe(to.id) ?: to.doc.toString()
            brewSave.recipeSaved(stored, to.cup, undo = false)
            val name = to.name.ifBlank { "recipe" }
            parts += "Saved to $name"
            val wrote = coffee.crema.core.QuickSaveUndo(
                profileId = "",
                profileName = name,
                writtenProfile = JsonNull,
                recipe = coffee.crema.core.QuickSaveRecipeUndo(to.id, name, json.parseToJsonElement(before), json.parseToJsonElement(stored)),
            )
            undo = QuickSaveUndo(++quickSaveSeq, wrote, cup = to.cup)
        }
        if (written != null && base != null) {
            val id = plan.profileId!!
            if (copying) {
                customProfilesJson = listOf(written) + customProfilesJson
                refreshProfiles()
                persistCustomProfiles()
                // Saved either way; made active only while nothing holds the
                // profile (a shot, its start or a guided brew: §4, #611). The
                // core's plan decides; held back, the message offers Load now.
                val copyId = profileIdOf(written, json)
                if (plan.activateCopy && copyId != null) {
                    loadSaved(copyId) {
                        // The copy holds this cup's values: the core ends the cup
                        // and takes the copy in one step, before the pick.
                        cupSaved(written, s.cupChanges())
                        setActiveProfile(copyId)
                    }?.let { refused ->
                        heldCopy = copyId
                        heldNote = refused
                    }
                } else {
                    heldCopy = copyId
                }
                parts += "Saved “$name”"
            } else {
                customProfilesJson = customProfilesJson.map { if (profileIdOf(it, json) == id) written else it }
                refreshProfiles()
                persistCustomProfiles()
                // The values live in the profile now: the core ends this cup and
                // takes the profile as written in one step (no target moves).
                cupSaved(written, s.cupChanges())
                parts += "“${plan.profileName}” updated"
                val wrote = coffee.crema.core.QuickSaveUndo(
                    profileId = id,
                    profileName = plan.profileName.orEmpty(),
                    writtenProfile = json.parseToJsonElement(written),
                )
                undo = QuickSaveUndo(++quickSaveSeq, wrote, base)
            }
        }
        val grind = plan.grind
        val beanId = plan.beanId
        if (grind != null && beanId != null) {
            val grinder = s.activeGrinder()
            val slot = grinder?.id ?: coffee.crema.beans.NO_GRINDER_ID
            // With the grinder linked and connected, its preset and speeds now
            // are saved with the grind (grind-by-weight GW3, Brew's Save).
            val settings = grinderSettingsFor(grinder?.id)
            var saved: coffee.crema.core.GrindSave? = null
            var before: coffee.crema.core.Bean? = null
            editBeans { rows ->
                rows.mapped { b ->
                    if (b.id != beanId) return@mapped b
                    before = b
                    val out = runCatching { coffee.crema.beans.saveBagGrind(b, grinder, grind, now, settings) }
                        .onFailure { appendLog("Save grind failed: ${it.message}") }.getOrNull()
                    saved = out
                    out?.bean ?: b
                }
            }
            val out = saved
            val was = before
            if (out != null && out.changed && was != null) {
                persistLibrary()
                val label = coffee.crema.beans.formatGrind(grind, grinder?.scale)
                val where = listOfNotNull(plan.beanName, grinder?.name).joinToString(" · ")
                parts += if (parts.isEmpty()) "Grind $label saved to $where" else "grind $label saved to $where"
                undo = undo?.let { u ->
                    u.copy(
                        wrote = u.wrote.copy(
                            grind = coffee.crema.core.QuickSaveGrindUndo(
                                beanId = beanId, grinderId = slot, before = was.savedGrind(slot), written = out.bean.savedGrind(slot),
                                grindsWereNone = was.grinds == null,
                            ),
                        ),
                    )
                }
            }
        }
        if (parts.isEmpty()) return CommandOutcome.Accepted
        // This Save is the newest: the older Save's Undo message goes (follow-up 3).
        retireQuickSaveUndo()
        val message = parts.joinToString(" · ")
        val held = heldCopy
        when {
            undo != null -> {
                quickSaveUndo = undo
                appendLog(message)
                updateUi { it.copy(quickSaveUndo = UndoNotice(message, undo.seq)) }
            }
            held != null || heldRecipe != null -> offerLoadNow(listOfNotNull(message, heldNote).joinToString(" · "), held.orEmpty(), heldRecipe)
            else -> notify(listOfNotNull(message, heldNote.takeIf { plan.recipe?.keepRun == true }).joinToString(" · "))
        }
        return CommandOutcome.Accepted
    }

    private var loadNowSeq = 0L

    /**
     * A saved profile that wasn't loaded (a library save, or one the lock held
     * back, #646 / #611): [message] with a "Load now" action, which loads
     * [profileId] through the core's load verdict, or picks [recipeId]. A newer offer replaces it.
     */
    private fun offerLoadNow(message: String, profileId: String, recipeId: String? = null) {
        appendLog(message)
        val offer = LoadNowOffer(message, profileId, ++loadNowSeq, recipeId)
        updateUi { it.copy(loadNowOffer = offer) }
    }

    /** The older Save's Undo goes: its message is dismissed (the screen drops a notice that's gone). */
    private fun retireQuickSaveUndo() {
        if (quickSaveUndo == null && uiState().quickSaveUndo == null) return
        quickSaveUndo = null
        updateUi { it.copy(quickSaveUndo = null) }
    }

    /** Undo the in-place Save [seq] by the core's guard (`quick_save_undo`):
     *  each half comes back only while it is still what the Save wrote, so an
     *  edit made since (a star, a rename, a new grind) stands. The profile's
     *  body brings its dial back, unless the user dialled again since. */
    suspend fun undoQuickSave(seq: Long, now: Long = System.currentTimeMillis()) = brewSave.inTurn { undoInTurn(seq, now) }

    private suspend fun undoInTurn(seq: Long, now: Long) {
        val u = quickSaveUndo?.takeIf { it.seq == seq } ?: return
        quickSaveUndo = null
        updateUi { st -> if (st.quickSaveUndo?.seq == seq) st.copy(quickSaveUndo = null) else st }
        val profileId = u.wrote.profileId
        val nowProfile = customProfilesJson.firstOrNull { profileIdOf(it, json) == profileId }
            ?.let { runCatching { json.parseToJsonElement(it) }.getOrNull() } ?: JsonNull
        val nowRecipe = u.wrote.recipe?.let { brewSave.recipe(it.id) }?.let { json.parseToJsonElement(it) }
        val nowBag = u.wrote.grind?.let { g -> uiState().beans.firstOrNull { it.id == g.beanId } }
        val plan = runCatching {
            coffee.crema.ui.quickSaveUndo(coffee.crema.core.QuickSaveUndoInput(undo = u.wrote, nowProfile = nowProfile, nowBag = nowBag, nowRecipe = nowRecipe), now)
        }.getOrElse {
            appendLog("Save undo failed: ${it.message}")
            return
        }
        plan.restoreRecipe?.let { back ->
            if (!brewSave.putRecipe(back.toString())) return notify("Couldn’t save the recipe")
            brewSave.recipeSaved(brewSave.recipe(u.wrote.recipe?.id.orEmpty()) ?: back.toString(), u.cup, undo = true)
        }
        if (plan.restoreProfile && u.previousJson != null) {
            customProfilesJson = customProfilesJson.map { if (profileIdOf(it, json) == profileId) u.previousJson else it }
            refreshProfiles()
            persistCustomProfiles()
            // This cup comes back unless a value moved since (the core closes
            // its Undo window on any new change).
            if (uiState().activeProfileId == profileId) undoCupEnd(u.previousJson)
        }
        // A bag that had no rows before the Save goes back to none, not []: the
        // core's restore carries it (`grindsWereNone`, #44), so no guard here.
        plan.restoreBean?.let { back ->
            var put = false
            editBeans { rows ->
                rows.mapped { b ->
                    // Only over the row the core checked: anything since stands.
                    if (b.id != back.id || b != nowBag) return@mapped b
                    put = true
                    back
                }
            }
            if (put) persistLibrary()
        }
        val name = uiState().profiles.firstOrNull { it.id == profileId }?.name ?: u.wrote.profileName.takeIf { it.isNotBlank() }
        val quoted = name?.let { "“$it”" }
        notify(
            when (plan.outcome) {
                coffee.crema.core.QuickSaveUndoOutcome.Undone -> "Save undone"
                coffee.crema.core.QuickSaveUndoOutcome.ProfileOnly -> "${quoted ?: "The profile"} put back; the grind changed since, not undone"
                coffee.crema.core.QuickSaveUndoOutcome.GrindOnly -> "Grind put back; ${quoted ?: "the profile"} changed since, not undone"
                coffee.crema.core.QuickSaveUndoOutcome.NotUndone -> "${quoted ?: "The profile"} changed since; not undone"
            },
        )
    }

    /** The Save [seq]'s message went without Undo: the save stands. */
    fun consumeQuickSaveUndo(seq: Long) {
        if (quickSaveUndo?.seq == seq) quickSaveUndo = null
        updateUi { st -> if (st.quickSaveUndo?.seq == seq) st.copy(quickSaveUndo = null) else st }
    }

    // ── Profile editor (the `profile-edit` route) ─────────────────────────────

    /** Open an existing saved (custom) profile in the editor, from [origin]. */
    fun startEditProfile(id: String, origin: coffee.crema.core.SaveOrigin) {
        editorOrigin = origin
        draftProfileJson = null
        editorBaseJson = customProfilesJson.firstOrNull { profileIdOf(it, json) == id }
        updateUi { it.copy(editingProfileId = id, draftProfile = null) }
    }

    /**
     * Begin a brand-new custom profile: the core mints a complete blank
     * `CremaProfile` (a fresh id, `source: "custom"`, the default segment list)
     * seeded from the user's brew defaults. Held as a draft until the editor saves.
     * [origin] is where the editor was opened from (#646).
     */
    fun startNewProfile(origin: coffee.crema.core.SaveOrigin) {
        editorOrigin = origin
        // Seed from the persisted Settings → Brew defaults (the wiring point
        // brewDefaultsJson documents).
        val s = uiState()
        val defaults = brewDefaultsJson(
            doseG = s.defaultDoseG,
            ratio = s.defaultRatio,
            brewTempC = s.defaultBrewTempC,
            preinfusionS = s.defaultPreinfuseS,
        )
        val blank = runCatching { blankCremaProfile(defaults) }.getOrElse {
            appendLog("New profile failed: ${it.message}")
            return
        }
        beginDraft(blank)
    }

    /**
     * Duplicate any profile (built-in or custom) into a fresh custom draft — the
     * full recipe (every segment, temp, limiter) is preserved verbatim so the copy
     * uploads identically; only id / source / name / pinned change. Opens the editor.
     * [origin] is where the editor was opened from (#646): the editor's own
     * Duplicate passes [editorOrigin].
     */
    fun duplicateProfile(id: String, origin: coffee.crema.core.SaveOrigin) {
        editorOrigin = origin
        // An unsaved new/duplicated draft isn't in profileJsonById yet — fall back
        // to the draft JSON so "Duplicate" inside the editor never silently no-ops.
        val base = profileJsonById[id]
            ?: draftProfileJson?.takeIf { uiState().editingProfileId == id }
            ?: run {
                appendLog("Duplicate: profile $id not found")
                return
            }
        val copy = runCatching { duplicatedCustomProfileJson(base, json) }.getOrElse {
            appendLog("Duplicate failed: ${it.message}")
            return
        }
        beginDraft(copy)
    }

    /** Stash a complete profile JSON as the editor's draft and route the editor to it. */
    private fun beginDraft(fullJson: String) {
        val thin = runCatching {
            json.decodeFromString(CremaProfile.serializer(), fullJson)
        }.getOrElse {
            appendLog("Draft parse failed: ${it.message}")
            return
        }
        draftProfileJson = fullJson
        editorBaseJson = fullJson
        updateUi { it.copy(editingProfileId = thin.id, draftProfile = thin) }
    }

    /**
     * Save the editor's non-curve edits. Patches only the edited fields into the
     * profile's complete JSON base (the draft for a new / duplicated profile, else
     * the custom the editor opened on), so every wire-relevant field — per-segment
     * temp / mode / ramp, notes, beverage type — round-trips untouched to the DE1.
     * An edit of a stored custom then goes through the core's `merge_profile_edit`
     * (REVIEW-FINAL-2 N2): only the fields the user changed land on the row as it
     * is stored now, so a pin or an in-place Quick Save made meanwhile stays.
     * Upserts into the custom store (newest first for a new profile; in place for
     * an edit), refreshes the merged list, and persists.
     *
     * @param segments (target, time) per existing segment, in order — the non-curve
     *   editor never adds / removes segments, so this matches the base length.
     */
    fun saveProfile(
        id: String,
        name: String,
        roast: String?,
        tags: List<String>,
        pinned: Boolean,
        notes: String,
        author: String,
        beverageType: String?,
        dose: Float,
        yieldOut: Float,
        brewTemp: Float,
        maxTotalVolumeMl: Int,
        preinfuseStepCount: Int,
        tankTemperatureC: Float,
        segments: List<SegmentEdit>,
        targetRatio: Float? = null,
        yieldModeEdited: Boolean = false,
    ) {
        val current = customProfilesJson.firstOrNull { profileIdOf(it, json) == id }
        val isExisting = current != null
        val base = when {
            draftProfileJson != null && uiState().editingProfileId == id -> draftProfileJson
            isExisting -> editorBaseJson?.takeIf { uiState().editingProfileId == id && profileIdOf(it, json) == id } ?: current
            else -> null
        }
        if (base == null) {
            // The stored profile the editor opened on is gone (deleted elsewhere
            // while open, REVIEW-519): the Save never adds it back, and says so,
            // as the bag editor does.
            if (editorBaseJson?.let { profileIdOf(it, json) } == id) {
                val shown = name.trim().ifEmpty { "This profile" }
                notify("“$shown” was deleted elsewhere; your changes weren’t saved")
            }
            appendLog("Save profile: base for $id not found")
            return
        }
        val patched = runCatching {
            patchCremaProfileJson(
                baseJson = base,
                name = name,
                roast = roast,
                tags = tags,
                pinned = pinned,
                notes = notes,
                author = author,
                beverageType = beverageType,
                dose = dose,
                yieldOut = yieldOut,
                brewTemp = brewTemp,
                maxTotalVolumeMl = maxTotalVolumeMl,
                preinfuseStepCount = preinfuseStepCount,
                tankTemperatureC = tankTemperatureC,
                segments = segments,
                json = json,
                targetRatio = targetRatio,
                yieldModeEdited = yieldModeEdited,
            )
        }.getOrElse {
            appendLog("Save profile failed: ${it.message}")
            return
        }
        // The saved brew temp is the first step's (the editor's field shifted
        // every step as it moved; a direct segment 0 edit moves it too).
        val edited = derivedBrewTemp(patched)
        // A stored custom: what the user changed, onto the row as it is now.
        val saved = if (current == null) edited else runCatching {
            val opened = derivedBrewTemp(coffee.crema.profiles.profileEditorSeedJson(base, json))
            coffee.crema.profiles.mergeProfileSave(opened, edited, current)
        }.getOrElse {
            appendLog("Save profile failed: ${it.message}")
            return
        }
        editorBaseJson = saved
        customProfilesJson = if (isExisting) {
            customProfilesJson.map { if (profileIdOf(it, json) == id) saved else it }
        } else {
            listOf(saved) + customProfilesJson
        }
        // Clear the draft but KEEP editingProfileId: the saved profile is now in
        // customProfilesJson, so the editor still resolves it (no "no profile"
        // flash before the nav pops), and a double-tap Save updates in place via
        // the isExisting branch rather than appending a duplicate. The next
        // start*Profile / cancel resets editingProfileId.
        draftProfileJson = null
        updateUi { it.copy(draftProfile = null) }
        refreshProfiles()
        // Load it only as the core says (#646): a save from Brew loads unless a
        // shot or guided brew holds the pick; a library save never does. Not
        // loaded, the message names the saved profile (a built-in's edit is a
        // new copy) and offers Load now.
        val load = effectiveState().saveLoadPlan(editorOrigin)
        val refused = if (load.load) loadSaved(id) { setActiveProfile(id) } else null
        val loaded = load.load && refused == null
        persistCustomProfiles()
        // An in-place edit of the profile that is already active: nothing to
        // load, but the core gets its new bytes now (as a load would), and the
        // message offers no Load now.
        val alreadyActive = effectiveState().activeProfileId == id
        if (!loaded && alreadyActive) pushActiveProfile()
        if (!loaded && (load.offerLoadNow || refused != null) && !alreadyActive) {
            val shown = name.trim().ifEmpty { "Profile" }
            offerLoadNow(listOfNotNull("Saved “$shown”", refused ?: load.note).joinToString(" · "), id)
        }
    }

    /** Close the editor without saving (discards any new / duplicated draft). */
    fun cancelProfileEdit() {
        draftProfileJson = null
        editorBaseJson = null
        updateUi { it.copy(editingProfileId = null, draftProfile = null) }
    }

    /**
     * Delete a custom profile (built-ins are not deletable — they have no store
     * entry, so this is a no-op for them). Deleting the active one clears the
     * selection: Brew shows "No profile" rather than a profile the user didn't
     * pick (review 2026-11-21 F5).
     */
    fun deleteProfile(id: String) {
        if (customProfilesJson.none { profileIdOf(it, json) == id }) return
        customProfilesJson = customProfilesJson.filterNot { profileIdOf(it, json) == id }
        val wasActive = uiState().activeProfileId == id
        if (wasActive) updateUi { it.withActiveProfileId(null) }
        // Cascade: a deleted custom is gone for good — clear bean links so
        // the auto-load never chases a tombstone, and stamp the bags so a
        // sync sees the change (web onDeleted parity, review F9).
        if (uiState().beans.any { it.linkedProfileId == id }) {
            val now = System.currentTimeMillis()
            editBeans { rows -> rows.mapped { if (it.linkedProfileId == id) it.copy(linkedProfileId = null, updatedAt = now) else it } }
            persistLibrary()
        }
        refreshProfiles()
        persistCustomProfiles()
        if (wasActive) clearedActive()
    }

    /** The active profile was deleted or hidden and is now none: the stop
     *  targets, the desired profile and the mirrors follow, as on a pick (on
     *  this device's own selection; a remote's screen shows its hub's). */
    private fun clearedActive() {
        // A remote keeps its own cleared selection across a restart too
        // (follow-up 5); its stop targets are the hub's.
        if (uiState().mirror != null) return persistSelection()
        onProfileCleared()
    }

    /** Archive (hide) a built-in profile — built-ins can't be deleted, so this
     *  hides it from the active grid. Restored from the "Hidden" filter, or at
     *  once from the message's Undo (#632: hiding loses nothing, so no confirm). Persisted. */
    fun archiveBuiltinProfile(id: String) {
        val name = builtinProfiles.firstOrNull { it.id == id }?.name
        hiddenIds = hiddenIds + id
        // Hiding the active profile clears the selection (F5), as a delete does.
        val wasActive = uiState().activeProfileId == id
        if (wasActive) updateUi { it.withActiveProfileId(null) }
        refreshProfiles()
        if (wasActive) clearedActive()
        val snapshot = hiddenIds
        scope.launch { hiddenProfileStore.save(snapshot) }
        val seq = ++hideUndoSeq
        hideUndo = seq to id
        updateUi { it.copy(profileHideUndo = UndoNotice(if (name != null) "Hid \"$name\"" else "Profile hidden", seq)) }
    }

    private var hideUndoSeq = 0L
    private var hideUndo: Pair<Long, String>? = null

    /** Undo the hide [seq]: the profile comes back to the library. */
    fun undoHideProfile(seq: Long) {
        val (s, id) = hideUndo?.takeIf { it.first == seq } ?: return
        consumeHideUndo(s)
        if (id in hiddenIds) unarchiveBuiltinProfile(id)
    }

    /** The hide [seq]'s message went without Undo. */
    fun consumeHideUndo(seq: Long) {
        if (hideUndo?.first == seq) hideUndo = null
        updateUi { st -> if (st.profileHideUndo?.seq == seq) st.copy(profileHideUndo = null) else st }
    }

    /** Restore a hidden built-in profile back to the active grid. Persisted. */
    fun unarchiveBuiltinProfile(id: String) {
        hiddenIds = hiddenIds - id
        refreshProfiles()
        val snapshot = hiddenIds
        scope.launch { hiddenProfileStore.save(snapshot) }
    }

    // ── Export / share + history actions ────────────────────────────────────

    /** One profile as the core's community-v2 `.json` profile file (the file
     *  web downloads, readable by de1app, reaprime and Decenza), with the name
     *  to save it under (#634): the screens save it through the document picker. */
    fun profileFile(id: String): Pair<String, String>? {
        val text = profilesFile(listOf(id)) { notify(it) } ?: return null
        val name = uiState().profiles.firstOrNull { it.id == id }?.name?.ifBlank { null } ?: "profile"
        return "${name.replace(Regex("[^\\w.-]+"), "_")}.json" to text
    }

    /** The core's profile file for the profiles [ids], in order: pretty v2 for
     *  one, JSON lines for several. Null (after telling [report] why) when none
     *  is found or the core refuses. */
    fun profilesFile(ids: List<String>, report: (String) -> Unit): String? {
        val profiles = ids.mapNotNull { id ->
            profileJsonById[id] ?: customProfilesJson.firstOrNull { profileIdOf(it, json) == id }
        }
        if (profiles.isEmpty()) { report("Export — no profiles"); return null }
        return runCatching { exportProfileFile("[${profiles.joinToString(",")}]") }
            .getOrElse { report("Export profiles failed: ${it.message}"); null }
    }

    /**
     * One stored shot as a community-v2 `.shot.json` file, with the name web
     * gives it (`yyyyMMddTHHmmss.shot.json`, the shot's local time): the
     * core's exporter (F10), which web and every DE1 app read. Phone and
     * tablet save the same bytes through the document picker (#625). Null
     * after saying why when the shot can't be read.
     */
    suspend fun shotFile(id: String): Pair<String, String>? {
        // The shot whole, just before it goes (#310 P4a): a row holds no curve.
        val shot = runCatching { loadShot(id) }
            .getOrElse { notify("Couldn't read that shot just now. Try again."); return null } ?: return null
        val text = runCatching { exportV2JsonShot(wireShotJson(shot).toString()) }
            .getOrElse { appendLog("Export shot failed: ${it.message}"); return null }
        return shotFileName(shot.completedAtMs) to text
    }

    /** Share one shot's `.shot.json` through the share sheet, as a file:
     *  the storage banner's "Share" of a shot that couldn't be saved. */
    fun shareShot(id: String) {
        scope.launch {
            val (name, text) = shotFile(id) ?: return@launch
            if (!shareFile(app, name, "application/json", text.toByteArray(Charsets.UTF_8), "Share shot")) {
                appendLog("Share failed")
            }
        }
    }

    // ── Export-content builders (file export via SAF; a share intent can't carry
    //    file content — the Binder transaction limit, and #613's text-share
    //    guard). Return null + set a status when there's nothing to export. ──

    /**
     * The file name the save picker suggests for the bean library in [format]
     * (the core's stem and extension), or null after saying there's nothing
     * to export.
     */
    fun beansArchiveFileName(format: ArchiveFormat): String? {
        val s = uiState()
        val live = s.beans.filter { it.deletedAt == null }
        if (live.isEmpty() && (format == ArchiveFormat.Beanconqueror || s.roasters.isEmpty())) {
            notify("Export — no beans")
            return null
        }
        return archiveFileName(format, fileStamp())
    }

    /** Write the bean library in [format] to the picked [uri]. Off the main thread. */
    fun exportBeansArchive(uri: Uri, format: ArchiveFormat) {
        scope.launch {
            val bytes = beansArchiveBytes(format)
            if (bytes == null) return@launch
            val ok = withContext(Dispatchers.IO) {
                runCatching { app.contentResolver.openOutputStream(uri)?.use { it.write(bytes) } != null }.getOrDefault(false)
            }
            notify(if (ok) "Exported to file" else "Export failed — couldn't write")
        }
    }

    /**
     * The bean library in [format], built by the core's plan (#612, #613): the
     * Crema library (bags, roasters, grinders, photos) or the Beanconqueror
     * archive (bags, roasters, every shot as a brew, photos). Null after
     * saying why.
     */
    suspend fun beansArchiveBytes(format: ArchiveFormat): ByteArray? {
        val s = uiState()
        if (format == ArchiveFormat.Beanconqueror && !rowsReady) {
            // Not loaded is not empty: the file would carry no brews.
            notify("Shot data is still loading — try again in a moment")
            return null
        }
        val shots = if (format == ArchiveFormat.Beanconqueror) syncRows() else emptyList()
        return runCatching {
            withContext(Dispatchers.IO) {
                val out = java.io.ByteArrayOutputStream()
                val photo: (Bean) -> ByteArray? = { b ->
                    BeanImageStore.beanImageFile(app, b.id).takeIf { it.isFile }?.let { f -> runCatching { f.readBytes() }.getOrNull() }
                }
                val now = System.currentTimeMillis()
                when (format) {
                    ArchiveFormat.CremaLibrary -> writeLibraryArchive(
                        s.beans, s.roasters, s.grinders, photo, now, coffee.crema.BuildConfig.VERSION_NAME, out,
                    )
                    ArchiveFormat.Beanconqueror -> writeBeanconquerorArchive(
                        s.beans, s.roasters,
                        // Every stored shot, as the core's StoredShot with its bag snapshot.
                        shots.map { coffee.crema.visualizer.wireShotJson(it.withHeavy(emptyList(), null, null)) },
                        photo, now, out,
                    )
                }
                out.toByteArray()
            }
        }.getOrElse {
            appendLog("Bean export failed: ${it.message}")
            notify("Export failed")
            null
        }
    }

    /** Shots as the core's Crema `crema/v1` JSONL ([shotHistoryJsonl]) — all
     *  (ids null) or only the given ids. Both shells import it (F10). With
     *  [community], one compact community-v2 shot per line instead, the
     *  second format web's History export offers too (#625). */
    suspend fun shotsJson(ids: List<String>?, community: Boolean = false): String? {
        // Until the rows have loaded, say so rather than export none.
        if (!rowsReady) { notify("Shot data is still loading — try again in a moment"); return null }
        // The store's rows, not the view's (#310 A3a): every shot it holds.
        val history = syncRows()
        val rows = if (ids == null) history else { val w = ids.toHashSet(); history.filter { it.id in w } }
        if (rows.isEmpty()) { notify("Export — no shots"); return null }
        // Each shot whole, read one at a time (#310 P4a). A read that fails
        // stops the export: a file without that shot's curve would look whole.
        // A read that fails just now is tried twice more, as a backup's is.
        val missing = java.util.concurrent.ConcurrentHashMap.newKeySet<String>()
        val shots = try {
            withContext(Dispatchers.IO) {
                rows.map { row ->
                    var last: coffee.crema.history.HistoryReadException? = null
                    repeat(3) {
                        try {
                            return@map historyStore.loadFull(row, missing)
                        } catch (e: coffee.crema.history.HistoryReadException) {
                            last = e
                        }
                    }
                    throw last!!
                }
            }
        } catch (e: coffee.crema.history.HistoryReadException) {
            notify("Couldn't read every shot just now, so nothing was exported. Try again.")
            appendLog("Export shots: ${e.message}")
            return null
        }
        // A damaged or missing curve goes without it, and says so, as a backup does (#419 N2).
        if (missing.isNotEmpty()) notify("${missing.size} shot(s) have damaged telemetry and are exported without their curves")
        return withContext(Dispatchers.Default) {
            runCatching {
                if (community) {
                    shots.joinToString("\n") { json.parseToJsonElement(exportV2JsonShot(wireShotJson(it).toString())).toString() }
                } else {
                    shotHistoryJsonl(shots, System.currentTimeMillis(), coffee.crema.BuildConfig.VERSION_NAME)
                }
            }.getOrElse { appendLog("Export shots failed: ${it.message}"); null }
        }
    }

    /**
     * Run the core's shot-quality analysis (the Decenza `ShotAnalysis` port)
     * over a stored shot. The core builds its own analysis input from the
     * stored record — real per-sample frame markers, the same path the web
     * shell uses (review #39). Null when the shot is too thin to analyze
     * (the core bails under 10 samples, returning the string `"null"`) or
     * the bridge/decode rejects the input — the detail views render nothing
     * in that case.
     */
    fun analyzeShotQuality(shot: StoredShot): ShotQualityReport? {
        return runCatching {
            when (val report = bridge.analyzeStoredShotQuality(shot.coreShotJson().toString())) {
                "null" -> null
                else -> json.decodeFromString(ShotQualityReport.serializer(), report)
            }
        }.getOrNull()
    }

    /**
     * What ended each step of a stored shot, in the core's words
     * (`de1_domain::step_endings`): the Steps card and the graph's step lines.
     * Worked out on view, nothing stored; empty when it can't be told.
     */
    fun shotSteps(shot: StoredShot): List<coffee.crema.core.ShotStep> = runCatching {
        decodeSteps(bridge.storedShotSteps(shot.coreShotJson().toString(), stepUnitsJson(uiState())))
    }.getOrDefault(emptyList())

    /**
     * The pour's averages (pressure, flow, head temperature), first flow to
     * last, from the core (`de1_domain::pour_averages`, #299) — derived on
     * view like the quality analysis, nothing stored. Null when the shot's
     * samples hold no pour (no telemetry, an import without it), so the detail
     * shows nothing rather than zeros.
     */
    fun pourAverages(shot: StoredShot): coffee.crema.core.PourAverages? {
        return runCatching {
            when (val averages = bridge.pourAveragesForShot(shot.coreShotJson().toString())) {
                "null" -> null
                else -> json.decodeFromString(coffee.crema.core.PourAverages.serializer(), averages)
            }
        }.getOrNull()
    }

    /** "Export all profiles" as the core's profile file: one community-v2
     *  profile per line (`.jsonl`). The set and order are the core's
     *  `profiles_to_export` (#634), as web exports: built-ins first in library
     *  order, hidden ones left out, then the customs. */
    fun allProfilesFile(): String? {
        val ids = runCatching { exportedProfileIds() }
            .getOrElse { notify("Export profiles failed: ${it.message}"); return null }
        return profilesFile(ids) { notify(it) }
    }

    /** The ids "Export all profiles" writes, from the core ([allProfilesFile]). */
    internal fun exportedProfileIds(core: (String) -> String = ::coreProfilesToExport): List<String> {
        val input = coffee.crema.core.ProfilesToExportInput(
            builtinIds = builtinProfiles.map { it.id },
            customIds = customProfilesJson.mapNotNull { profileIdOf(it, json) },
            hiddenIds = hiddenIds.toList(),
        )
        return json.decodeFromString(
            ListSerializer(String.serializer()),
            core(json.encodeToString(coffee.crema.core.ProfilesToExportInput.serializer(), input)),
        )
    }

    /** Write export [text] to a SAF document Uri (large-payload safe). */
    fun writeTextToUri(uri: Uri, text: String) {
        scope.launch {
            val ok = withContext(Dispatchers.IO) {
                runCatching {
                    app.contentResolver.openOutputStream(uri)?.use { it.write(text.toByteArray(Charsets.UTF_8)) }
                    true
                }.getOrDefault(false)
            }
            notify(if (ok) "Exported to file" else "Export failed — couldn't write")
        }
    }

    /** Write raw [bytes] to a SAF document Uri — the binary backup save (a
     *  `.crema.zip`). Off the main thread; large-payload safe. */
    /** Copy a built backup [file] to the picked [uri], then remove the temporary file. */
    fun writeFileToUri(uri: Uri, file: File) {
        scope.launch {
            notify(if (saveBackupFile(uri, file)) "Backed up to file" else "Backup failed — couldn't write")
        }
    }

    /**
     * The user-facing reason the last import read was refused for size
     * ([ImportTooLargeException], review 05 P3-2), consumed by [readFailure] so
     * the snackbar names the limit instead of a generic "couldn't read".
     */
    @Volatile private var lastTooLarge: String? = null

    /** Note a size refusal from [block]; any other failure stays a plain null. */
    private inline fun <T> capped(block: () -> T?): T? =
        runCatching(block).onFailure { if (it is ImportTooLargeException) lastTooLarge = it.message }.getOrNull()

    /** The message for a failed import read: the size refusal if there was one, else [fallback]. */
    private fun readFailure(fallback: String): String = lastTooLarge?.also { lastTooLarge = null } ?: fallback

    /** Read a content Uri as UTF-8 text (at most [ImportLimits.MAX_FILE_BYTES]), off the main thread. */
    private suspend fun readUriText(uri: Uri): String? = withContext(Dispatchers.IO) {
        lastTooLarge = null
        capped {
            app.contentResolver.openInputStream(uri)?.use { String(it.readBytesCapped(ImportLimits.MAX_FILE_BYTES), Charsets.UTF_8) }
        }
    }

    /** Read a SAF [uri]'s raw bytes (at most [ImportLimits.MAX_FILE_BYTES]), or null on failure. */
    private suspend fun readUriBytes(uri: Uri): ByteArray? = withContext(Dispatchers.IO) {
        lastTooLarge = null
        capped { app.contentResolver.openInputStream(uri)?.use { it.readBytesCapped(ImportLimits.MAX_FILE_BYTES) } }
    }

    /** Import profiles from any profile file — community-v2 `.json`, a `.jsonl`
     *  bundle, a de1app `.tcl`, a Crema backup, an old Android export — read by
     *  the core, which returns fresh custom profiles (core id, brew temp from the
     *  first step) and what didn't import (#12, F12). The core skips, and counts,
     *  the profiles already in the library — custom and built-in, hidden ones
     *  included — by title and steps (F12b). */
    fun importProfiles(uri: Uri) {
        scope.launch {
            val text = readUriText(uri)
            if (text.isNullOrBlank()) { notify(readFailure("Import failed — couldn't read that file")); return@launch }
            val library = "[" + (customProfilesJson + builtinProfileJson.values).joinToString(",") + "]"
            val result = runCatching { json.parseToJsonElement(importProfileFile(text, library)).jsonObject }
                .getOrElse { notify("Couldn’t import profile — ${it.message}"); return@launch }
            val imported = result["profiles"]?.jsonArray.orEmpty().map { it.toString() }
            val skipped = result["skipped_duplicates"]?.jsonPrimitive?.intOrNull ?: 0
            val errors = result["errors"]?.jsonArray.orEmpty().map { e ->
                val obj = e.jsonObject
                val message = obj["message"]?.jsonPrimitive?.content.orEmpty()
                obj["item"]?.jsonPrimitive?.intOrNull?.let { "item $it: $message" } ?: message
            }
            if (imported.isNotEmpty()) {
                customProfilesJson = imported + customProfilesJson
                refreshProfiles()
                persistCustomProfiles()
            }
            notify(profileImportSummary(imported.size, skipped, errors))
        }
    }

    /** Import shots from a Crema export — the `crema/v1` JSONL, or an older
     *  Android flat array / single / .jsonl — skipping ids already in history. */
    fun importShots(uri: Uri) {
        scope.launch {
            val text = readUriText(uri)?.trim()
            if (text.isNullOrBlank()) { notify(readFailure("Import failed — couldn't read that file")); return@launch }
            // Crema `crema/v1` JSONL (the all-shots export, F10) through the core.
            var shots = shotsFromCremaJsonl(text, json)
            if (shots.isEmpty()) shots = runCatching {
                if (text.startsWith("[")) json.decodeFromString(ListSerializer(StoredShot.serializer()), text)
                else listOf(json.decodeFromString(StoredShot.serializer(), text))
            }.getOrElse {
                runCatching {
                    text.lineSequence().map { it.trim() }.filter { it.startsWith("{") }
                        .map { json.decodeFromString(StoredShot.serializer(), it) }.toList()
                }.getOrElse { emptyList() }
            }
            // Not Crema's own shape? Try external shot files via the core: a de1app
            // v2 `.shot.json` (`{`-leading) or a legacy `.tcl`/`.shot`.
            if (shots.isEmpty()) {
                val ext = runCatching {
                    val wire = if (text.startsWith("{")) bridge.importV2JsonShot(text)
                    else bridge.importLegacyTclShot(text)
                    storedShotFromBackupJson(json.parseToJsonElement(wire).jsonObject, json)
                }
                ext.getOrNull()?.let { shots = listOf(it) }
                if (shots.isEmpty()) {
                    val why = ext.exceptionOrNull()?.message?.takeIf { it.isNotBlank() }
                    notify(why?.let { "Couldn’t import shot — $it" }
                        ?: "No shots imported — unrecognised file")
                    return@launch
                }
            }
            var merged = HistoryMerge<ShotRow>(emptyList(), emptyList(), 0)
            var added: List<ShotRow> = emptyList()
            // Every row the store holds (#310 A3b): a shot already here isn't imported again.
            val present = historyRows().mapTo(HashSet()) { it.id }
            // Each new shot's curve, profile and brew series wait for the save.
            val incoming = shots.filterNot { it.id in present }.distinctBy { it.id }.map(::staged)
            editHistory { rows ->
                val existing = rows.mapTo(HashSet()) { it.id }
                added = incoming.filterNot { it.id in existing }
                merged = mergeHistory(added, rows, cap = viewCap)
                rows.with(merged.rows)
            }
            // What the legacy backend's cap dropped isn't written: its staged parts go too.
            val landing = merged.kept.mapTo(HashSet()) { it.id }
            historyStore.unstage(incoming.map { it.id }.filterNot { it in landing })
            visualizer.forgetTombstones(merged.kept.map { it.id })
            notify("Imported ${merged.kept.size} shot(s)${droppedNotice(merged.dropped)}")
            persistHistory()
        }
    }

    // ── Full-app backup & restore (crema-backup/v1) ──────────────────────────
    // One portable bundle: custom profiles + beans/roasters + shot history + the
    // portable settings subset, (de)serialised by the core (exportBackupBundle /
    // the line-tagged JSONL). OAuth tokens + per-device BLE/proxy state are
    // stripped on export and preserved on import — a backup moves between devices
    // without dragging this device's bindings along.

    /** Snapshot the backup inputs, or null + a notice when there's nothing to
     *  back up. Custom profiles only — built-ins ship with the app, so backing
     *  them up would only create duplicates. Cheap; runs on the caller. */
    /**
     * A backup's snapshot at one acknowledged capture boundary (#1033 D):
     * under the store lock a recipe cut holds to its end, with no capture
     * pending, the bags are read and the history walk is opened, so both come from the same side
     * of every local capture. Null + a notice while a capture is pending.
     */
    private suspend fun atCaptureBoundary(snapshot: () -> BackupSnapshot?): BackupSnapshot? =
        coffee.crema.persist.StoreLock.mutex.withLock {
            if (historyStore.recipeBacklog()) {
                notify("A recipe shot is still being saved. Back up once it's done.")
                return@withLock null
            }
            val snap = snapshot() ?: return@withLock null
            withContext(Dispatchers.IO) { snap.openWalk() }
            snap
        }

    private fun backupSnapshot(quiet: Boolean = false, hasRuns: Boolean): BackupSnapshot? {
        val customs = customProfilesJson
        val s = uiState()
        // Brew recipes: every stored row, verbatim — built-ins are bundled.
        val userRecipes = recipeRows()
        // Every row the store holds (#310 A3b), each read whole one at a time by the walk.
        val shots = historyRows()
        // "Nothing to back up" only when no section the stores fill holds anything ([BackupGate]).
        // The flow-calibration ledger (#673): the core's copy, seeded at startup.
        val flowCalibration = runCatching { bridge.flowCalibrationJson() }.getOrNull()
        val visualizerPrefs = visualizer.backupPrefs()
        val mqttSettings = mqtt().settings.value.forBackup(json)
        val headlines = saver().state.value.prefs.headlinesForBackup()
        val gate = BackupGate(
            customs, s, pinnedIds, hiddenIds, userRecipes, hasShots = shots.isNotEmpty(), hasRuns = hasRuns, prefs = currentPrefs(), json = json,
            visualizerPrefs = visualizerPrefs, flowCalibration = flowCalibration, deletedShots = deletedShots, mqtt = mqttSettings, headlines = headlines,
        )
        if (!gate.holdsAnything()) {
            if (!quiet) notify("Nothing to back up yet")
            return null
        }
        // Hidden rows the walk finds without the curve their summary names: counted for the report (#408 S5).
        val missingCurves = java.util.concurrent.ConcurrentHashMap.newKeySet<String>()
        val full: (ShotRow) -> coffee.crema.history.StoredShot = { historyStore.loadFull(it, missingCurves) }
        return BackupSnapshot(
            customs, s, pinnedIds, hiddenIds, currentPrefs(), visualizerPrefs, userRecipes,
            shots = shots,
            full = full,
            missingCurves = missingCurves,
            flowCalibration = flowCalibration,
            // The deleted-shots ledger (#944, X28); loaded before a backup is built.
            deletedShots = deletedShots,
            mqtt = mqttSettings,
            headlines = headlines,
            // On history.db (#310 A5) the backup walks the store's export walk, which holds a
            // delete made during it (S6), each row read whole here, its missing curves counted.
            source = historyStore.backupSource(full),
        )
    }


    /**
     * Wrap [backupBundle]'s JSONL into a `.crema.zip`: `backup.jsonl` plus, for
     * every bean with a stored photo, `images/<RAW bean id>` (the cross-shell key
     * web + Android restore by). Photos resolve by file existence (not by parsing
     * `imageRef`), so a web-restored bag's photo rides along too. Null + a notice
     * when there's nothing to back up. Shared by the local SAF save + Drive upload.
     * Snapshots on the caller's thread, then serialises, exports and zips on
     * [Dispatchers.Default] — never on Main.
     */
    suspend fun buildBackupZipFile(): File? = buildBackupZip(BackupKind.FILE)?.file

    /** The backup as a temporary file ([buildBackupZipFile]), with what's in it. */
    suspend fun buildBackupZip(kind: BackupKind): BackupZip? {
        // The cancel exists from here, so a Cancel tapped while the series
        // still load isn't lost (#391 review).
        val cancel = backupRuns.start(kind)
        try {
            // Marked running first, then the restore checked: a Replace that
            // starts from here sees this build and waits ([backupRunning]), and
            // one already running is seen here (#680).
            if (restoreRunning()) {
                notify("A restore is running. Back up once it's done.")
                return null
            }
            // Never back up before the rows are in (F10 validation P1-2: the
            // startup auto-backup ran during the load). Each shot's curve is
            // read as the walk reaches it (#310 P4a).
            awaitRows()
            // Nor before the deleted-shots ledger (#944): unloaded reads as empty.
            deletedShotsLoaded.await()
            mqtt().awaitLoaded()
            saver().awaitLoaded()
            if (cancel.get()) {
                notify("Backup cancelled: nothing was saved.")
                return null
            }
            reportUnreadableSeries()
            reportUnhealthyStores()
            return buildBackupZipNow(kind, cancel)
        } finally {
            backupRuns.end(kind, cancel)
        }
    }

    /** A store that couldn't be read this session isn't in a backup made now:
     *  a manual one goes ahead, and says what it's missing. */
    private fun reportUnhealthyStores() {
        val missing = coffee.crema.persist.Stores.unhealthy()
        if (missing.isEmpty()) return
        val list = if (missing.size == 1) missing[0] else missing.dropLast(1).joinToString(", ") + " and " + missing.last()
        notify("This backup doesn't include your $list: ${if (missing.size == 1) "it" else "they"} couldn't be read.")
    }

    /** Shots whose telemetry file couldn't be read go into a backup without a
     *  curve: say so once per backup. */
    private fun reportUnreadableSeries() {
        historyStore.unreadableRows.size.takeIf { it > 0 }?.let { n ->
            notify("$n shot${if (n == 1) "" else "s"} couldn't be read and ${if (n == 1) "isn't" else "aren't"} in this backup")
        }
        val unreadable = historyStore.unreadableSeries
        if (unreadable.isEmpty()) return
        val n = allShots().count { it.id in unreadable }
        if (n > 0) notify("$n shot(s) have damaged telemetry and are backed up without their curves")
    }

    /** Each running build's cancel, by kind: a cancel stops only its own build (#391 review). */
    private val backupRuns = BackupRuns()

    /** Stop the [kind] backup being built, keeping nothing. */
    fun cancelBackup(kind: BackupKind) = backupRuns.cancel(kind)

    /**
     * Build the backup one line at a time into a temporary file in the cache
     * directory ([streamBackupZip], #310 P2a), reporting its progress in the UI
     * state under its [kind]. A cancel, a failure or a backup past the limits
     * keeps nothing.
     */
    private suspend fun buildBackupZipNow(kind: BackupKind, cancel: java.util.concurrent.atomic.AtomicBoolean): BackupZip? {
        // A build that finished as its caller was cancelled never reaches anyone
        // who'd release it: release it here, so the sweep can take it (#391 review).
        var built: BackupZip? = null
        var taken: BackupSnapshot? = null
        return try {
            val hasRuns = historyStore.hasRunRecords()
            // A shot still to be saved isn't in the backup's rows, and its coffee isn't off the bag (X70).
            if (historyStore.holdsBags) historyStore.setBags(emptyList())
            historyStore.takesWaiting().takeIf { it > 0 }?.let { n ->
                notify("$n shot${if (n == 1) " is" else "s are"} still being saved. Back up once ${if (n == 1) "it's" else "they're"} done.")
                return null
            }
            taken = atCaptureBoundary { backupSnapshot(hasRuns = hasRuns) } ?: return null
            val snap = taken
            snapshotThenBuild({ snap }, Dispatchers.Default) { streamBackupNow(it, kind, cancel).also { built = it } }
        } catch (c: kotlinx.coroutines.CancellationException) {
            built?.release()
            throw c
        } finally {
            taken?.releaseWalk()
            updateUi { it.copy(storedData = it.storedData.copy(backupProgress = it.backupProgress - kind)) }
        }
    }

    private fun streamBackupNow(snap: BackupSnapshot, kind: BackupKind, cancel: java.util.concurrent.atomic.AtomicBoolean): BackupZip? {
        backupWalkStarts()
        val cache = app.cacheDir
        sweepBackupTemp(cache)
        val photos = photosOf(snap)
        return runCatching {
            streamBackupZip(
                snap, json, System.currentTimeMillis(), coffee.crema.BuildConfig.VERSION_NAME, deviceLabel(),
                photos, backupTempFile(cache),
                stop = { if (cancel.get()) throw BackupCancelled() },
                onProgress = { p -> updateUi { it.copy(storedData = it.storedData.copy(backupProgress = it.backupProgress + (kind to p))) } },
                shotJson = backupShotJson,
            )
        }.fold(
            onSuccess = { built ->
                val gaps = BuiltBackup(jsonl = "", degraded = built.degraded, omitted = built.omitted)
                // A shot by its place in the walk (#310 R1a): the snapshot's rows needn't be the walk's.
                fun idOf(row: OmittedBackupRow) = if (row.kind == "shot") row.id ?: built.shotIds.getOrNull(row.index) else omittedRowId(row, snap)
                built.omitted.forEach { appendLog("Backup left out ${it.kind} ${idOf(it) ?: "at ${it.index}"}") }
                built.degraded.forEach { appendLog("Backup left out the profile of shot $it") }
                built.photosSkipped.forEach { appendLog("Backup left out the photo of bean $it") }
                backupGapsNotice(gaps)?.let { notify(it) }
                // Rows past the view's cap the walk read without their curve (the view's are reported before it).
                snap.missingCurves.size.takeIf { it > 0 }?.let { n ->
                    snap.missingCurves.forEach { appendLog("Backup left out the curve of shot $it: its telemetry is damaged or missing") }
                    notify("$n older shot${if (n == 1) " has" else "s have"} damaged telemetry and ${if (n == 1) "is" else "are"} backed up without ${if (n == 1) "its curve" else "their curves"}")
                }
                // What this backup doesn't hold whole: Free up space keeps these (REVIEW-440 B1).
                // An omitted shot it can't name makes the whole set unknown.
                val omittedShots = built.omitted.filter { it.kind == "shot" }.map(::idOf)
                val inBackup = built.shotIds.toHashSet()
                val curveless = snap.missingCurves + historyStore.unreadableSeries.filter { it in inBackup }
                val whole = if (omittedShots.any { it == null }) null else inBackup - (omittedShots.filterNotNull() + curveless + built.degraded).toSet()
                BackupZip(built.file, built.counts, built.contentHash, release = { releaseBackupFile(built.file) }, whole = whole, mark = built.mark)
            },
            onFailure = {
                when (it) {
                    is BackupCancelled -> notify("Backup cancelled: nothing was saved.")
                    is BackupTooLarge -> notify("Backup failed: ${it.message}")
                    else -> { appendLog("Backup failed: ${it.message}"); notify(BACKUP_FAILED) }
                }
                null
            },
        )
    }

    /** The bean photos a backup of [snap] holds: bean id → file. */
    private fun photosOf(snap: BackupSnapshot): List<Pair<String, File>> =
        snap.state.beans
            .filter { BeanImageStore.exists(app, it.id) }
            .map { it.id to BeanImageStore.beanImageFile(app, it.id) }

    /**
     * Auto-backup's quick "changed?" mark of a backup made now (#310 R1a):
     * the history's write mark and a hash of the rest ([backupMark]), with
     * no walk. Null when the history keeps no write counter (P3a's store),
     * when there's nothing to back up, or before the rows are in.
     */
    suspend fun backupMark(): String? {
        if (!rowsReady || !deletedShotsLoaded.isCompleted || !mqtt().isLoaded || !saver().isLoaded) return null
        val snap = backupSnapshot(quiet = true, hasRuns = historyStore.hasRunRecords()) ?: return null
        return withContext(Dispatchers.Default) {
            snap.history.writeMark()?.let { backupMark(it, backupEnvelope(snap, json).toString(), photosOf(snap)) }
        }
    }

    /** Now as `yyyyMMdd-HHmm`, for the file names the save picker suggests. */
    private fun fileStamp(): String {
        val c = java.util.Calendar.getInstance()
        return fmt("%04d%02d%02d-%02d%02d",
            c.get(java.util.Calendar.YEAR), c.get(java.util.Calendar.MONTH) + 1, c.get(java.util.Calendar.DAY_OF_MONTH),
            c.get(java.util.Calendar.HOUR_OF_DAY), c.get(java.util.Calendar.MINUTE),
        )
    }

    /** A suggested filename for the SAF create-document picker. */
    fun backupFileName(): String {
        val label = deviceLabel().replace(Regex("[^A-Za-z0-9._-]"), "_")
        val stamp = fileStamp()
        // `.crema.zip` (backup.jsonl + images/<beanId> photos); the `crema-backup`
        // prefix keeps it recognisable + is what the Drive list query matches on.
        return "crema-backup-$label-$stamp.crema.zip"
    }

    // ── Restore through the core's plan (restore-safety PR7a) ─────────────────

    /** What a restore's sink needs from outside the library. */
    class RestoreDeps(
        val machineBusy: () -> Boolean,
        val totalLitres: () -> Double,
        val restoreRecipes: suspend (
            /** The rows the plan leaves, verbatim (either shape). */
            recipes: List<kotlinx.serialization.json.JsonElement>,
            methods: List<coffee.crema.core.CustomBrewMethod>,
            defaults: Map<String, String>?,
            hidden: Set<String>?,
            /** Built-in favorites, id → rank. */
            pins: Map<String, UInt>?,
        ) -> Boolean,
        val restoreSettings: suspend (AppPrefs) -> Boolean,
        val restoreMaintenance: suspend (MaintenanceState) -> Boolean,
        /** Rows in the device's flow-calibration ledger (#673), or null when unknown. */
        val flowCalibrationRows: () -> Int? = { null },
        /**
         * Store a backup's flow-calibration ledger and seed the core with it (#673), or,
         * with `merge` (a merge into a ledger with rows, #697), merge it into the core's
         * and store the result.
         */
        val restoreFlowCalibration: suspend (blob: String, merge: Boolean) -> coffee.crema.settings.FlowCalibrationStore.RestoreResult =
            { _, _ -> coffee.crema.settings.FlowCalibrationStore.RestoreResult.Applied },
    )

    /** Test seam: runs between step 7's series writes and its rows. */
    @Volatile internal var afterRestoreSeries: (suspend () -> Unit)? = null

    /** Test seam: runs between step 7's change to the view (and to what sync reads) and its row saves. */
    @Volatile internal var beforeRestoreRows: (suspend () -> Unit)? = null

    /** Test seam: runs between step 7's merge into `shots.db` and its removes (a kill there leaves the union). */
    @Volatile internal var beforeRestoreRemove: (suspend () -> Unit)? = null

    /** Sharing a restored Visualizer line wanted and didn't get: for the report. */
    @Volatile var restoreHeldSharing: List<String> = emptyList()
        private set

    /** The last restore's webhook settings, held for the user's OK (#661), or null. */
    @Volatile private var restoreHeldWebhook: coffee.crema.core.HeldWebhook? = null

    /** The last restore's held webhook settings, once: the confirm takes them. */
    fun takeRestoreHeldWebhook(): coffee.crema.core.HeldWebhook? = restoreHeldWebhook.also { restoreHeldWebhook = null }

    /** Test seam: the history's store (#310 A5). */
    @get:androidx.annotation.VisibleForTesting
    internal val historyStoreForTest: HistoryStore get() = historyStore

    /** `history.db`'s `write_seq` when this restore's step 7 began (M3), or null on `shots.db`. */
    @Volatile private var restoreSeq: ULong? = null

    /** The shots a plan writes whole: in Replace all of them; in Merge, all but its fills. */
    private fun writesWhole(plan: coffee.crema.core.RestorePlan): (String) -> Boolean {
        if (plan.mode == coffee.crema.core.RestoreMode.Replace) return { true }
        val whole = with(plan.shots) { (overwrite + revive + add).toHashSet() }
        return { it in whole }
    }

    /**
     * Step 7 on P3a's `shots.db` (#310 R1a), or on `history.db` (A5): the store's memory, and the store under it.
     *
     * On `history.db` every row is written in the core's shape (#1262): a
     * shot the plan writes whole patches the backup's own row, so a field
     * this app doesn't model comes back as the backup holds it; a Merge's
     * fill patches the row here with the backup's curve. An edit fenced by a
     * capture stops the restore, with why. A row the core writer refuses is
     * left out and said ([refused]): the others still land.
     */
    private inner class RestoringShots(private val records: coffee.crema.restore.RestoreRecords, plan: coffee.crema.core.RestorePlan) : coffee.crema.history.ShotsRestore {
        private val whole = writesWhole(plan)

        /** The shots the history wouldn't take. */
        val refused = mutableSetOf<String>()

        override suspend fun rows(): List<ShotRow> = allShots()

        override fun hasCurve(row: ShotRow): Boolean = this@LibraryController.hasCurve(row)

        override fun rowFor(shot: coffee.crema.history.StoredShot): ShotRow = historyStore.rowFor(shot)

        override suspend fun writeSeries(shots: List<coffee.crema.history.StoredShot>): Int = historyStore.writeSeriesOf(shots)

        override suspend fun settle(next: (List<ShotRow>) -> coffee.crema.restore.NextShots): coffee.crema.restore.NextShots {
            var out: coffee.crema.restore.NextShots? = null
            // On the rows as they stand, every restored row in memory at once: what sync
            // reads from now, not batch by batch as the merges land. Uploads aren't paused
            // by a restore, and a Replace's bound row must never read as unbound
            // (REVIEW-467 N3). A row the plan leaves out stays in the store: only the
            // named remove takes one (rule 1).
            val why = historyStore.editOrWhy { rows -> rowsForEdit(rows).with(next(rows).also { out = it }.next) }
            why?.let { throw coffee.crema.restore.RestoreRefusal("the history refused the backup’s shots ($it)") }
            val settled = checkNotNull(out)
            beforeRestoreRows?.invoke()
            return settled
        }

        override fun stage(shot: coffee.crema.history.StoredShot) {
            check(historyStore.rowsRefusal(listOf(shot.id)) == null) { "Recipe capture is pending" }
            historyStore.stage(shot)
            historyStore.restoring(listOf(shot.id))
            if (whole(shot.id)) records.parsed.shotRows[shot.id]?.let { historyStore.stageBase(shot.id, it) }
        }

        override suspend fun merge(rows: List<ShotRow>): Boolean {
            if (persistHistoryAll(rows)) return true
            // A row the history refuses for what it holds is refused each time: said at the end,
            // and the rest lands. False only for rows still waiting (the disk).
            val no = historyStore.takeRefusedRows(rows.map { it.id })
            refused += no
            return no.isNotEmpty() && persistHistoryAll(rows)
        }

        // The plan named them, less the rows still listed: the backup's ids are already out. On
        // history.db only rows made before the run began go (M3, #310 A5).
        override suspend fun remove(named: List<String>, backupIds: Set<String>) = historyStore.restoreRemove(named, backupIds, restoreSeq)
    }

    /** [store]'s health, as a restore's plan is told it. */
    private fun restoreHealthOf(store: coffee.crema.persist.Store): coffee.crema.core.LocalHealth = when (store) {
        // A lost store takes no restore until the user chooses its way back (the banner):
        // a merge would only go to the journal (#408 N3).
        coffee.crema.persist.Store.SHOT_HISTORY ->
            if (historyStore.health == HistoryHealth.LOST) coffee.crema.core.LocalHealth.Unavailable else coreHealth(historyStore.storeHealth)
        else -> coreHealth(coffee.crema.persist.Stores.health(java.io.File(app.filesDir, store.healthFile)))
    }

    /** The stores a restore writes, through the library's state. */
    fun restoreSink(deps: RestoreDeps): coffee.crema.restore.RestoreSink = object : coffee.crema.restore.RestoreSink {
        /** What the backup holds is what History shows afterwards: a delete still owed lands first (#1313). */
        override suspend fun restoreStarts() = historyStore.awaitDeletes()

        override suspend fun localState(): coffee.crema.core.LocalState {
            awaitRows()
            // Merge leaves out a backup shot deleted here whose row is gone (#956).
            deletedShotsLoaded.await()
            val s = uiState()
            // Every row, past the view's cap too: the plan must know them (#310 P3a).
            val shots = allShots()
            val deleted = visualizer.deletedShotIds() - shots.mapTo(HashSet()) { it.id }
            return coffee.crema.core.LocalState(
                shell = "android",
                // From P3a the store keeps every row; only the legacy backend has a cap.
                historyCapacity = historyStore.capacity?.toUInt(),
                machineBusy = deps.machineBusy(),
                runs = if (historyStore.supportsRuns) emptyList() else null,
                // Each store the registry reports to a restore, in its order.
                health = coffee.crema.persist.Store.restoreHealth.map { store ->
                    coffee.crema.core.LocalStoreHealth(store.restore!!.health!!, restoreHealthOf(store))
                },
                // Bag tombstones too, named, so Replace keeps them (#488 review S5).
                beans = s.beans.withTombstones().map { it.id },
                deletedBeans = s.beans.withTombstones().filter { it.deletedAt != null }.map { it.id },
                // Roaster tombstones too, named, so Replace keeps them (#488 review SF1).
                roasters = s.roasters.withTombstones().map { it.id },
                deletedRoasters = s.roasters.withTombstones().filter { it.deletedAt != null }.map { it.id },
                // #488: grinder records, archived and tombstones included, and the device's pointer.
                grinders = s.grinders.map { it.id },
                // #670: every container row, tombstones too, so a Merge keeps one deleted here deleted.
                containers = s.containers.withTombstones().map { it.id },
                activeGrinderId = s.activeGrinderId,
                profiles = customProfilesJson.mapNotNull { profileIdOf(it, json) },
                // Every stored row, tombstones and opaque rows included.
                recipes = recipeRows().mapNotNull { recipeRowId(it) },
                customMethods = s.customMethods.map { it.id },
                shots = shots.map { coffee.crema.core.LocalShot(it.id, hasSamples = hasCurve(it), pinned = it.pinned) } +
                    deleted.map { coffee.crema.core.LocalShot(it, hasSamples = false, deleted = true) },
                photos = s.beans.filter { BeanImageStore.exists(app, it.id) }.map { it.id },
                beansMissingPhoto = s.beans.filter { it.imageRef != null && !BeanImageStore.exists(app, it.id) }.map { it.id },
                profileMeta = coffee.crema.core.ProfileMeta(pinnedIds.toList(), hiddenIds.toList()),
                recipeMeta = coffee.crema.core.RecipeMeta(HashMap(s.lastRecipeByMethod), s.hiddenBuiltinRecipes.toList(), HashMap(s.brewLibrary.builtinPins)),
                common = currentPrefs().toCommonSettings(),
                visualizerPrefs = visualizer.backupPrefs(),
                totalLitres = deps.totalLitres(),
                flowCalibrationRows = deps.flowCalibrationRows()?.toUInt(),
                activeBeanId = s.activeBeanId,
                // The engine fills this from its marker.
                addedBeans = emptyList(),
                deletedShots = deletedShots,
                deletedShotsUnavailable = deletedShotsUnavailable,
                // Replace is refused while a local recipe run is open (#1033 D).
                recipeRunOpen = historyStore.openRecipeRunShots() != null,
            )
        }

        override fun machineBusy(): Boolean = deps.machineBusy()

        override suspend fun cancelTombstones(ids: List<String>): Boolean = visualizer.forgetTombstonesNow(ids)

        override suspend fun putPhotos(plan: coffee.crema.core.RestorePlan, staged: Map<String, java.io.File>): Boolean =
            withContext(Dispatchers.IO) {
                plan.photos.put.all { id ->
                    val file = staged[id] ?: return@all true
                    runCatching { BeanImageStore.put(app, id, file.readBytes()) }.isSuccess
                }
            }

        override suspend fun applyRecipes(plan: coffee.crema.core.RestorePlan, records: coffee.crema.restore.RestoreRecords): Boolean {
            val s = uiState()
            val meta = plan.recipeMeta.takeIf { it.action == coffee.crema.core.PlanAction.Apply }
            return deps.restoreRecipes(
                coffee.crema.restore.nextRows(recipeRows(), records.parsed.recipeRows, plan.recipes) { recipeRowId(it).orEmpty() },
                coffee.crema.restore.nextRows(s.customMethods, records.parsed.customMethods, plan.customMethods) { it.id },
                meta?.defaults,
                meta?.hiddenBuiltins?.toSet(),
                meta?.builtinPins,
            )
        }

        override suspend fun applyLibrary(plan: coffee.crema.core.RestorePlan, records: coffee.crema.restore.RestoreRecords): Boolean {
            // All the weights there are, in history.db first, in one transaction (X70).
            val held = historyStore.holdsBags
            if (held) {
                val here = uiState().beans.withTombstones()
                val next = coffee.crema.restore.nextRows(here, records.parsed.beans, plan.beans) { it.id }
                // A bag the restore leaves alone keeps the weight it has when this lands.
                val kept = here.associateBy { it.id }
                val out = historyStore.setBags(next.filter { it.deletedAt == null }.map { b -> b.weightSet().let { w -> if (kept[b.id] === b) w.copy(from = w) else w } }, all = true)
                bagNotSet(out)?.let { appendLog("Restore: $it"); return false }
            }
            editRows(
                { rows ->
                    rows.copy(
                        beans = rows.beans.with(coffee.crema.restore.nextRows(rows.beans, records.parsed.beans, plan.beans) { it.id }),
                        roasters = rows.roasters.with(coffee.crema.restore.nextRows(rows.roasters, records.parsed.roasters, plan.roasters) { it.id }),
                        grinders = rows.grinders.with(coffee.crema.restore.nextRows(rows.grinders, records.parsed.grinders, plan.grinders) { it.id }),
                        containers = rows.containers.with(coffee.crema.restore.nextRows(rows.containers, records.parsed.containers, plan.containers) { it.id }),
                    ).let { next -> next.copy(beans = next.beans.with(keepingGrinds(next.beans, rows.beans, plan.beansKeepGrinds)), sets = if (held) emptyList() else next.beans.map { it.weightSet() }) }
                },
                // No bean or grinder is picked for the user: an active one the backup lacks goes, and "none" lasts.
                { st ->
                    st.copy(
                        activeBeanId = if (plan.clearActiveBean) null else st.activeBeanId,
                        activeGrinderId = if (plan.clearActiveGrinder) null else st.activeGrinderId,
                    )
                },
            )
            return saveLibrary(uiStore.librarySnapshot())
        }

        override suspend fun applyProfiles(plan: coffee.crema.core.RestorePlan, records: coffee.crema.restore.RestoreRecords): Boolean {
            val added = plan.profiles.add.toHashSet()
            val incoming = records.parsed.profiles.map { raw -> if (profileIdOf(raw, json) in added) derivedBrewTemp(raw) else raw }
            customProfilesJson = coffee.crema.restore.nextRows(customProfilesJson, incoming, plan.profiles) { profileIdOf(it, json).orEmpty() }
            val meta = plan.profileMeta.takeIf { it.action == coffee.crema.core.PlanAction.Apply }
            if (meta != null) {
                pinnedIds = meta.pinned.toSet()
                hiddenIds = meta.hiddenBuiltins.toSet()
            }
            refreshProfiles()
            var ok = customProfileStore.save(customProfilesJson, ++customProfilesGeneration)
            if (meta != null) {
                ok = pinnedProfileStore.save(pinnedIds) && ok
                ok = hiddenProfileStore.save(hiddenIds) && ok
            }
            return ok
        }

        override fun backupRunning(): String? = this@LibraryController.backupRunning()

        override suspend fun applyShots(plan: coffee.crema.core.RestorePlan, records: coffee.crema.restore.RestoreRecords): Int? =
            applyShotRows(plan, records)

        /** The backup's rows step 7 writes over rows held in the core's shape, checked before step 1 (#1262). */
        override suspend fun shotsRefusal(plan: coffee.crema.core.RestorePlan, records: coffee.crema.restore.RestoreRecords): String? {
            // First, every time: step 7 can't write or remove a row while a capture is on its way in.
            historyStore.recipeBacklogRefusal()?.let { return it }
            // Nor bring back a row whose delete is still to land (#1313).
            if (historyStore.deletesOwed()) return "a deleted shot is still being removed; try again in a moment"
            // Its weights go to history.db, once no shot waits to take from one (X70).
            return if (historyStore.holdsBags) bagNotSet(historyStore.setBags(emptyList())) else null
        }

        /** The deleted-shots ledger (#944, X28), after the history: the backup's
         *  entries are added to this device's, in either mode. */
        override suspend fun applyDeletedShots(plan: coffee.crema.core.RestorePlan, records: coffee.crema.restore.RestoreRecords): Boolean {
            val ledger = records.parsed.deletedShots ?: return true
            return plan.deletedShots != coffee.crema.core.PlanAction.Apply || restoreDeletedShots(ledger)
        }

        private suspend fun applyShotRows(plan: coffee.crema.core.RestorePlan, records: coffee.crema.restore.RestoreRecords): Int? {
            val replace = plan.mode == coffee.crema.core.RestoreMode.Replace
            var gone = emptyList<String>()
            if (!historyStore.restoreRuns(records.parsed.runs) { gone = it }) return null
            if (historyStore.usesSql) return applyShotsToStore(plan, records, replace, gone)
            // Series first, with no change to memory.
            val first = coffee.crema.restore.nextShots(historyRows(), records.parsed.shots, plan.shots, replace, hasCurve = ::hasCurve, rowOf = historyStore::rowFor)
            var failed = historyStore.writeSeriesOf(first.series)
            afterRestoreSeries?.invoke()
            // Then, over the rows as they are now: the legacy list is the file.
            var second = first
            editHistory { rows ->
                second = coffee.crema.restore.nextShots(rows, records.parsed.shots, plan.shots, replace, hasCurve = ::hasCurve, rowOf = historyStore::rowFor)
                rows.with(second.next)
            }
            // Their heavy parts wait for the save (#310 P4a), staged only now: staged
            // before, they'd read as curves here and the recompute wouldn't fill them.
            second.series.forEach(historyStore::stage)
            if (!persistHistory()) return null
            // A curve the recompute found anew went inline with the rows; its file now, before done.
            val written = first.series.mapTo(HashSet()) { it.id }
            failed += historyStore.writeSeriesOf(second.series.filterNot { it.id in written })
            return failed
        }

        /**
         * Step 7 on `shots.db` (SPEC §7, P3): merge, then remove, through the
         * history seam ([coffee.crema.restore.restoreShots], #310 R1a). Every
         * row the plan leaves is written straight to the store, past the
         * view's cap, incoming rows over local ones with the same id; then one
         * explicit delete of the rows not in the backup. A kill between leaves
         * the union: re-running the restore finishes it. Dismissing the marker
         * instead keeps the union for good (its `runDeletes` skips ids still
         * listed), which loses nothing. The view takes the newest rows.
         */
        private suspend fun applyShotsToStore(plan: coffee.crema.core.RestorePlan, records: coffee.crema.restore.RestoreRecords, replace: Boolean, gone: List<String>): Int? {
            // The bags restored above say which shots are one coffee.
            val told = mirrorHistoryLive(uiState())
            // Step 0 (M3): a row written after this is never in the wipe.
            restoreSeq = historyStore.restoreBegin()
            // On history.db both are needed: without them the restore stops here, before it writes a shot.
            if (historyStore.onHistoryDb && (!told || restoreSeq == null)) {
                appendLog("Restore: the history isn't ready (bags $told, begun ${restoreSeq != null}); no shot was written")
                return null
            }
            val to = RestoringShots(records, plan)
            return coffee.crema.restore.restoreShots(
                to, plan, records, replace, gone,
                afterSeries = { afterRestoreSeries?.invoke() },
                marks = { restoreMarks(plan, records, replace, to.refused) },
                beforeRemove = { beforeRestoreRemove?.invoke() },
            ).also {
                val n = to.refused.size
                if (n > 0) {
                    appendLog("The history refused $n of the backup's shots: ${to.refused.take(5).joinToString()}")
                    notify(if (n == 1) "1 shot in the backup couldn't be restored" else "$n shots in the backup couldn't be restored")
                }
            }
        }

        /** The shots to match, once every row is in. A Replace from a backup with no shots leaves them as they are. False stops the restore. */
        private suspend fun restoreMarks(plan: coffee.crema.core.RestorePlan, records: coffee.crema.restore.RestoreRecords, replace: Boolean, refused: Set<String>): Boolean {
            if (!historyStore.onHistoryDb) return true
            // Neither a shot the history refused nor one the plan removes is the backup's.
            val ids = records.parsed.matchMarks - refused - plan.shots.remove.toSet()
            val carriesShots = with(plan.shots) { overwrite.isNotEmpty() || add.isNotEmpty() || revive.isNotEmpty() }
            if (if (replace) !carriesShots else ids.isEmpty()) return true
            return try {
                historyStore.restoreMarks(ids, replace)
                true
            } catch (e: kotlinx.coroutines.CancellationException) {
                throw e
            } catch (e: Exception) {
                appendLog("Restore: the shots to match weren't written: ${e.message}")
                false
            }
        }

        override suspend fun applySingletons(plan: coffee.crema.core.RestorePlan, records: coffee.crema.restore.RestoreRecords): coffee.crema.restore.SingletonRestoreResult {
            val p = records.parsed
            var ok = true
            var flowCalibrationKept = false
            restoreHeldWebhook = null
            if (plan.settings.common == coffee.crema.core.PlanAction.Apply) {
                val extras = plan.settings.extras == coffee.crema.core.PlanAction.Apply
                // What this device sends now: kept unless the user OKs the backup's (#661).
                val now = currentPrefs()
                val target = p.common?.let { c ->
                    restoreHeldWebhook = heldWebhook(now.toCommonSettings(), p.commonRaw, json)
                    val withCommon = now.withCommonSettings(c)
                    if (!extras) {
                        withCommon
                    } else {
                        withCommon.copy(
                            qcGrind = p.qcGrind ?: withCommon.qcGrind,
                            lineFrequencyOverride = p.lineFrequencyHz ?: withCommon.lineFrequencyOverride,
                        )
                    }
                } ?: p.prefs?.takeIf { extras }
                if (target != null) ok = deps.restoreSettings(target.keepingWebhook(now)) && ok
                p.headlines?.let { ok = saver().restoreHeadlines(it, plan.mode == coffee.crema.core.RestoreMode.Replace) && ok }
                if (extras) p.mqtt?.let { ok = restoreMqtt(it, plan.mode == coffee.crema.core.RestoreMode.Replace) && ok }
            }
            if (plan.maintenance == coffee.crema.core.PlanAction.Apply) {
                p.maintenance?.let { ok = deps.restoreMaintenance(it) && ok }
            }
            if (plan.flowCalibration == coffee.crema.core.PlanAction.Apply) {
                p.flowCalibration?.let {
                    val result = deps.restoreFlowCalibration(it.toString(), plan.flowCalibrationMerge == true)
                    flowCalibrationKept = result == coffee.crema.settings.FlowCalibrationStore.RestoreResult.Kept
                    ok = result != coffee.crema.settings.FlowCalibrationStore.RestoreResult.Failed && ok
                }
            }
            if (plan.visualizerPrefs == coffee.crema.core.PlanAction.Apply) {
                p.visualizerPrefs?.let { incoming ->
                    // Never widen sharing from a backup: held fields keep this device's value.
                    val guarded = guardRestoredPrefs(visualizer.backupPrefs(), incoming, json)
                    visualizer.restorePrefs(guarded.apply)
                    restoreHeldSharing = guarded.held
                }
            }
            return coffee.crema.restore.SingletonRestoreResult(ok, flowCalibrationKept)
        }

        /** The backup's MQTT settings (#1296), left off; a merge keeps the ones set up here. */
        private suspend fun restoreMqtt(backup: JsonObject, replace: Boolean): Boolean {
            mqtt().awaitLoaded()
            if (!replace && mqtt().settings.value.forBackup(json) != null) return true
            return mqtt().restore(mqttSettingsFromBackup(backup, json))
        }

        override suspend fun runDeletes(deletes: coffee.crema.restore.MarkerDeletes): Boolean {
            beforeRestoreDeletesForTest?.invoke()
            // Only over a store that loaded: a corrupt load reads as "not listed" (#325).
            fun loaded(file: String) =
                coffee.crema.persist.Stores.health(java.io.File(app.filesDir, file)) == coffee.crema.persist.StoreHealth.OK
            // Not before the rows are in: until then every id reads as "not listed".
            if (deletes.shots.isNotEmpty()) awaitRows()
            var shotsOk = deletes.shots.isEmpty() || historyStore.storeHealth == coffee.crema.persist.StoreHealth.OK
            val photosOk = deletes.photos.isEmpty() || loaded(LibraryStore.FILE_NAME)
            if (shotsOk && deletes.shots.isNotEmpty()) {
                val listed = allShots().mapTo(HashSet()) { it.id }
                // Under the store lock: a recipe capture that waits keeps these
                // owed in the marker, never waited for here (#1047 review 2).
                shotsOk = historyStore.deleteSeriesOf(deletes.shots.filterNot { it in listed })
            }
            if (photosOk && deletes.photos.isNotEmpty()) {
                val listedBeans = uiState().beans.mapTo(HashSet()) { it.id }
                withContext(Dispatchers.IO) {
                    deletes.photos.filterNot { it in listedBeans }.forEach { BeanImageStore.beanImageFile(app, it).delete() }
                }
            }
            return shotsOk && photosOk
        }

        override fun pauseDeletes() = historyStore.pauseDeletes()

        override fun resumeDeletes() = historyStore.resumeDeletes()

        override fun changedDirs(): List<java.io.File> =
            listOf(app.filesDir, historyStore.seriesDirectory, BeanImageStore.beanImageFile(app, "x").parentFile!!)
    }

    // ── Free up space (#310 P6a, SPEC §8) ────────────────────────────────────

    /**
     * What Free up space would delete: every unpinned shot dated before
     * [beforeMs], with about the space they take. Null while a cleanup that
     * spares pinned shots may not run ([historySettled]): an unread row may be
     * a pinned one. Reads only: nothing is deleted until [freeUpSpace].
     */
    suspend fun planFreeUp(beforeMs: Long): coffee.crema.history.FreeUpPlan? {
        if (!rowsReady || !historySettled) return null
        // A queued upload or an unsent edit not yet read would look like none (REVIEW-440 R2).
        if (!unsentKnown()) return null
        val older = allShots().filter { it.completedAtMs < beforeMs }
        val unpinned = older.filterNot { it.pinned }
        // A shot with an upload or an edit still to reach Visualizer stays (REVIEW-440 N1, web parity).
        val (kept, doomed) = unpinned.partition(::unsent)
        val ids = doomed.map { it.id }
        return coffee.crema.history.FreeUpPlan(beforeMs, ids, older.count { it.pinned }, historyStore.bytesOf(ids), syncKept = kept.size)
    }

    /** How long Free up space waits for Visualizer's queue to load before it refuses (REVIEW-440 R2). */
    private val UNSENT_READ_WAIT_MS = 10_000L

    /** Whether Visualizer's queue and unsent edits are read, waiting a little for them at launch. */
    private suspend fun unsentKnown(): Boolean =
        kotlinx.coroutines.withTimeoutOrNull(UNSENT_READ_WAIT_MS) { visualizer.awaitUnsentRead() } == true

    /** Whether [row] still has something to send to Visualizer: an upload pending or an edit unsent. */
    private fun unsent(row: ShotRow): Boolean = visualizer.uploadPending(row) || visualizer.hasPendingEdit(row.id)

    /**
     * Why a backup is running now, or null: a build of any kind (a file, Drive,
     * the daily one) or Drive busy. Free up space waits for it, as the walk reads
     * each shot whole as it reaches it, and a shot deleted before that would go
     * in without its curve (REVIEW-440 B1).
     */
    fun backupRunning(): String? = when {
        backupRuns.running() || uiState().backupProgress.isNotEmpty() -> "a backup is being made"
        driveBusy() -> "Google Drive is busy"
        else -> null
    }

    /**
     * Delete what [plan] named, the user's explicit choice: only those ids,
     * and of them only the ones still here, still unpinned and still dated
     * before the plan's date, checked on the rows as they stand. A shot pinned
     * since the preview stays. Bag weights don't change: no history removal
     * credits a bag (SPEC §8). The Visualizer copies stay where they are.
     * A shot the last backup left out, or wrote without its curve or profile,
     * stays too, read as the delete runs (REVIEW-437 B1): there is no
     * "delete anyway". Returns how many went, and how many of the named ones
     * the backup's gaps kept.
     */
    suspend fun freeUpSpace(
        plan: coffee.crema.history.FreeUpPlan,
        notInBackup: Set<String> = emptySet(),
    ): coffee.crema.history.FreeUpResult {
        if (!rowsReady || !historySettled) return coffee.crema.history.FreeUpResult(0, refused = "your shot history isn't fully read yet")
        // Before the backup check: nothing may suspend between it and the rows' removal.
        if (!unsentKnown()) return coffee.crema.history.FreeUpResult(0, refused = "Visualizer's sync state isn't read yet")
        // The UI isn't the only guard: a walk still running would write these shots without their curves.
        backupRunning()?.let { return coffee.crema.history.FreeUpResult(0, refused = it) }
        if (plan.ids.isEmpty()) return coffee.crema.history.FreeUpResult(0)
        // Its deletes would wait for the capture (#1047 R2): say so now instead.
        if (historyStore.recipeBacklog()) return coffee.crema.history.FreeUpResult(0, refused = "a recipe shot is still being saved")
        val backupKept = plan.ids.count { it in notInBackup }
        val named = plan.ids.filterNot { it in notInBackup }.toHashSet()
        // Pinned and unsent are read on the rows as they stand: a shot pinned, queued or edited since the preview stays.
        fun goes(row: ShotRow) = row.id in named && !row.pinned && row.completedAtMs < plan.beforeMs && !unsent(row)
        // Every row the store holds (#310 A3b), and gone from every reader at once.
        val ids = historyRows().filter(::goes).mapTo(HashSet()) { it.id }
        val syncKept = plan.ids.count { id -> id in named && id !in ids && findShot(id)?.let(::unsent) == true }
        if (ids.isEmpty()) return coffee.crema.history.FreeUpResult(0, backupKept, syncKept)
        historyStore.forget(ids)
        // Gone from memory now, so the disk half must land even if the
        // ViewModel ends meanwhile, as a single delete's does (#754, #760):
        // started whatever the scope's state, and not cancelled by it.
        val disk = scope.launch(start = CoroutineStart.ATOMIC) {
            withContext(NonCancellable) {
                persistHistory()
                freeUpSavedForTest()
                historyStore.delete(ids)
                // The space is there now: a curve held in memory after a failed write goes to disk (REVIEW-440 N2).
                if (historyUnsaved.isNotEmpty()) persistHistory()
                checkStorage()
            }
        }
        freeUpDiskForTest = disk
        disk.join()
        return coffee.crema.history.FreeUpResult(ids.size, backupKept, syncKept)
    }

    /**
     * A file backup for Free up space, built in the caller's scope (the VM's,
     * so closing the dialog doesn't cancel it): the file and the shots it
     * doesn't hold whole, or null when it didn't finish (REVIEW-440 B1).
     */
    suspend fun buildFreeUpBackup(): BackupZip? = buildBackupZip(BackupKind.FILE)

    /** Write the built backup [file] to [uri] (the save picker's), then release it. True when it's written. */
    suspend fun saveBackupFile(uri: Uri, file: File): Boolean = withContext(Dispatchers.IO) {
        try {
            copyBackupToDocument(
                file,
                open = { mode -> app.contentResolver.openOutputStream(uri, mode) },
                delete = { android.provider.DocumentsContract.deleteDocument(app.contentResolver, uri) },
            ).also { saved -> if (saved) noteFileBackup() }
        } finally {
            releaseBackupFile(file)
        }
    }

    /** A backup file was saved: the reminder's clock starts again (#619). */
    private fun noteFileBackup() {
        val at = System.currentTimeMillis()
        backupStamps.noteFileBackup(at)
        updateUi { it.copy(storedData = it.storedData.copy(fileBackupAtMs = at)) }
    }

    /** Test seam: runs as a backup's walk starts, after its snapshot (REVIEW-440's probe holds it there). */
    @androidx.annotation.VisibleForTesting
    internal var backupWalkStarts: () -> Unit = {}

    /** Test seam: how the backup writes a shot's line ([streamBackupZip]'s default in the app). */
    @androidx.annotation.VisibleForTesting
    internal var backupShotJson: (StoredShot) -> String = { coffee.crema.visualizer.wireShotJson(it, forBackup = true).toString() }

    /** Test seam: runs between Free up space's history save and its rows' delete (#760). */
    @androidx.annotation.VisibleForTesting
    internal var freeUpSavedForTest: suspend () -> Unit = {}

    /** Test seam: the last Free up space's disk half, to wait on (#760). */
    @androidx.annotation.VisibleForTesting
    internal var freeUpDiskForTest: Job? = null

    /** Test seam: runs between a delete's history save and the row's delete (#754). */
    @androidx.annotation.VisibleForTesting
    internal var deleteSavedForTest: suspend () -> Unit = {}

    /**
     * Remove a stored shot from the local history. Persisted: the returned job
     * completes once the ledger and the row's delete are on disk, or once a
     * failed ledger save has left the row where it was. [ledgerSaved] runs
     * once the ledger is on disk, before the row goes (the Visualizer
     * tombstone: never for a delete that doesn't happen).
     */
    fun deleteShot(id: String, ledgerSaved: () -> Unit = {}): Job {
        // Its import key goes on the deleted-shots ledger first (#723), so a
        // re-import of the same archive can't bring it back.
        val ledger = findShot(id)?.let { row -> noteShotsDeleted(listOf(row.deleting())) }
        // The one way a row leaves the store: named (#310 P3a). The legacy
        // backend's list save goes first, so its series go only after. The
        // delete must reach the disk even if the ViewModel ends meanwhile
        // (the user leaves right after): started whatever the scope's state,
        // and not cancelled by it, or the row comes back at the next launch
        // (#754).
        return scope.launch(start = CoroutineStart.ATOMIC) {
            withContext(NonCancellable) {
                // The ledger reaches the disk before the row is touched at
                // all (#1034 A6): a crash after it still keeps a re-import
                // out, and a ledger that didn't land leaves the row as it
                // was. Hidden earlier, a save meanwhile (the legacy
                // backend's whole-list write) would drop it without its
                // entry, and a Merge from an older backup would bring it back.
                if (ledger != null && !ledger.saved.await()) {
                    undoShotsDeleted(ledger)
                    appendLog("Deleting shot $id failed: the deleted-shots list couldn't be saved")
                    notify("The shot wasn't deleted: Crema couldn't save its list of deleted shots")
                    return@withContext
                }
                ledgerSaved()
                // Gone from every reader at once.
                historyStore.forget(listOf(id))
                persistHistory()
                deleteSavedForTest()
                historyStore.delete(listOf(id))
                keepSpaceReserveSoon()
            }
        }
    }

    /**
     * A delete's ledger entries: [saved] completes with whether the ledger
     * holding them reached the disk, and [undoShotsDeleted] takes them back
     * out. [replaced] are the entries the record took out (a same-key entry,
     * or one past the cap), known when the ledger was loaded.
     */
    private class LedgerNote(
        val saved: kotlinx.coroutines.Deferred<Boolean>,
        val ids: Set<String>,
        val at: Long,
        val replaced: List<coffee.crema.core.DeletedShot>,
    )

    /**
     * Add [shots] to the deleted-shots ledger (#723) now, before their rows
     * go, then persist it. Before the first load they wait in [ledgerPending],
     * and the save waits for the load.
     */
    private fun noteShotsDeleted(shots: List<coffee.crema.core.DeletingShot>): LedgerNote {
        val at = System.currentTimeMillis()
        var replaced = emptyList<coffee.crema.core.DeletedShot>()
        synchronized(ledgerLock) {
            if (ledgerLoaded) {
                val before = deletedShots
                deletedShots = coffee.crema.history.recordDeletedShots(before, shots, at)
                replaced = before - deletedShots.toSet()
            } else {
                ledgerPending += shots to at
            }
        }
        // Started whatever the scope's state, like the row's delete (#754).
        val saved = scope.async(start = CoroutineStart.ATOMIC) {
            withContext(NonCancellable) {
                deletedShotsLoaded.await()
                saveDeletedShots()
            }
        }
        return LedgerNote(saved, shots.mapNotNullTo(HashSet()) { it.shotId }, at, replaced)
    }

    /**
     * Take a delete's entries back off the ledger, its save having failed: the
     * rows stay, and an entry for a live row would keep it out of a restore.
     * What the record replaced comes back. Saved, as a later delete's save may
     * have written the entries meanwhile.
     */
    private suspend fun undoShotsDeleted(note: LedgerNote) {
        synchronized(ledgerLock) {
            val kept = deletedShots.filterNot { it.shotId in note.ids && it.deletedAt == note.at }
            deletedShots = if (note.replaced.isEmpty()) kept
            else coffee.crema.history.recordDeletedShots(kept, emptyList(), System.currentTimeMillis(), restored = note.replaced)
        }
        if (!saveDeletedShots()) appendLog("The deleted-shots list couldn't be saved after a failed delete")
    }

    /** Load the ledger, fold in the deletes made before it, and save those. */
    private suspend fun loadDeletedShots() {
        val stored = deletedShotStore.load()
        // An unreadable ledger may be missing deletes: Merge is refused until
        // Erase all data, and the deletes made here still go on it.
        if (stored == null) deletedShotsUnavailable = true
        val folded = synchronized(ledgerLock) {
            var ledger = stored.orEmpty()
            for ((shots, at) in ledgerPending) ledger = coffee.crema.history.recordDeletedShots(ledger, shots, at)
            val any = ledgerPending.isNotEmpty()
            ledgerPending.clear()
            deletedShots = ledger
            ledgerLoaded = true
            any
        }
        if (folded) saveDeletedShots()
        deletedShotsLoaded.complete(Unit)
    }

    /** Write the ledger as it stands when the write runs; whether it landed. */
    private suspend fun saveDeletedShots(): Boolean = deletedShotStore.save { deletedShots }

    /**
     * Add a backup's ledger to this device's (#944, X28): the core's rule over
     * both, so each key keeps its newer delete and the cap holds; nothing here
     * is dropped but what the cap leaves out. Whether the save landed.
     */
    private suspend fun restoreDeletedShots(entries: List<coffee.crema.core.DeletedShot>): Boolean {
        deletedShotsLoaded.await()
        val at = System.currentTimeMillis()
        synchronized(ledgerLock) {
            // As restored entries: a time past now is held to now (#956 review).
            deletedShots = coffee.crema.history.recordDeletedShots(deletedShots, emptyList(), at, restored = entries)
        }
        return saveDeletedShots()
    }

    // ── Erase-all (the library/history/profile share of Settings ▸ Erase) ────

    /** Clear the bean library, roaster directory, shot history, custom
     *  profiles, pins / hidden built-ins and recipes + custom methods in
     *  memory and in the UI; built-ins remain and the active profile reseeds
     *  via [refreshProfiles]. The disk half is [eraseStoredData]. The VM
     *  composes both with its settings + maintenance resets. */
    fun eraseAll() {
        if (recipeRouteOpen) closeRecipeRoute()
        // A discarded shot goes too: no Undo brings it back.
        consumeDiscardToast()
        customProfilesJson = emptyList()
        pinnedIds = emptySet()
        hiddenIds = emptySet()
        // Brew recipes + custom methods: cleared; the disk half erases their files.
        applyRestoredCustomMethods(emptyList(), true)
        clearRecipes()
        // Gone from every reader at once; the disk half erases the store ([eraseStoredData]).
        historyStore.forget(historyRows().map { it.id })
        editRows(
            { it.copy(beans = it.beans.with(emptyList()), roasters = it.roasters.with(emptyList()), grinders = it.grinders.with(emptyList()), containers = it.containers.with(emptyList())) },
            { it.copy(activeBeanId = null, activeProfileId = null, activeGrinderId = null, profileCleared = false, profileLastUsed = emptyMap()) },
        )
        // Back to a fresh install's selection.
        refreshProfiles(seedEmpty = true)
    }

    /**
     * The disk half of [eraseAll], the library's share of Erase all data:
     * [eraseStored] for each of [LIBRARY_ERASERS], in order.
     */
    suspend fun eraseStoredData(): List<String> = LIBRARY_ERASERS.flatMap { eraseStored(it) }

    /**
     * One of the library's erase calls ([LIBRARY_ERASERS]): delete each store's file
     * and every copy of it (`.bak`, `.tmp`, `.corrupt-*`) rather than saving
     * an empty value, which would keep the full old file as `.bak` (final
     * review 05 N-1), plus the bag photos and the last-shot diagnostic
     * (review 05 P2-1). Returns what it couldn't delete; a store file that
     * stays is reported by [coffee.crema.persist.eraseStore] too.
     */
    suspend fun eraseStored(eraser: Eraser): List<String> = when (eraser) {
        // Every completion the recipe route stored ([eraseAll] closed it):
        // none outlives the data it would land in (#1033 D).
        Eraser.RECIPE_CAPTURES -> withContext(Dispatchers.IO) {
            recipeInbox.clear()
            val refused = java.io.File(app.filesDir, RecipeEntryCut.REFUSED_NAME)
            if (coffee.crema.persist.SafeFile.erase(refused)) emptyList() else listOf(refused.name)
        }
        Eraser.BEAN_LIBRARY -> library.erase().also { if (it.isEmpty()) uiStore.resetLibraryStamp(library.loadSnapshot()) }
        // A lost or unreadable store's banner goes with it, but not when a file stayed:
        // a restore still refuses then, and the banner says why.
        Eraser.SHOT_HISTORY -> historyStore.erase().also { stayed ->
            if (stayed.isEmpty()) updateUi { it.copy(storedData = it.storedData.copy(historyHealth = historyStore.health, historyLost = null, historyError = null, historyFlipError = null, historyTooNew = false)) }
        }
        Eraser.CUSTOM_PROFILES -> emptyList<String>().also { customProfileStore.erase() }
        Eraser.PINNED_PROFILES -> emptyList<String>().also { pinnedProfileStore.erase() }
        Eraser.HIDDEN_PROFILES -> emptyList<String>().also { hiddenProfileStore.erase() }
        Eraser.DELETED_SHOTS -> {
            synchronized(ledgerLock) {
                deletedShots = emptyList()
                ledgerPending.clear()
            }
            deletedShotStore.erase()
            deletedShotsUnavailable = false
            emptyList()
        }
        Eraser.PROFILE_USE -> emptyList<String>().also { withContext(Dispatchers.IO) { profileUseStore.erase() } }
        Eraser.BEAN_PHOTOS -> emptyList<String>().also { withContext(Dispatchers.IO) { BeanImageStore.deleteAll(app) } }
        Eraser.SHOT_DIAG -> emptyList<String>().also { withContext(Dispatchers.IO) { coffee.crema.diag.ShotDiag.clear(app) } }
        // The shots' replayable captures, the whole directory (#645).
        Eraser.SHOT_CAPTURES -> emptyList<String>().also { withContext(Dispatchers.IO) { shotCaptures.erase() } }
        else -> error("$eraser isn't the library's to erase")
    }

    // ── Visualizer sync hooks (pull/backfill/synced stamps) ──────────────────

    /**
     * Insert pulled Visualizer stubs into the history (dedup by id, newest
     * first) and persist. A pull never removes a row ([mergePulled]), so this
     * answers the ids a full history refused.
     */
    fun insertPulledShots(stubs: List<StoredShot>): Set<String> {
        if (stubs.isEmpty()) return emptySet()
        var kept = emptySet<String>()
        var present = emptySet<String>()
        // Every row the store holds, edits not yet written included (#310 A3a):
        // a pull of one of them adds no copy.
        val held = historyRows().mapTo(HashSet()) { it.id }
        // A pulled shot comes whole (its curve and recipe): they wait for the save.
        val incoming = stubs.filterNot { it.id in held }.distinctBy { it.id }.map(::staged)
        editHistory { rows ->
            val merge = mergePulled(incoming, rows, cap = viewCap)
            kept = merge.kept.mapTo(HashSet()) { it.id }
            present = rows.mapTo(HashSet()) { it.id } + held
            rows.with(merge.rows)
        }
        // A pull the full view refused isn't written: its staged parts go too.
        historyStore.unstage(incoming.map { it.id }.filterNot { it in kept })
        // On history.db the core stores a pulled duplicate once (N8, #310 A5).
        historyStore.markPulled(kept)
        saveHistory()
        return stubs.mapTo(HashSet()) { it.id } - kept - present
    }

    /**
     * Apply what a Visualizer pull may change on a bound shot (the core's
     * `merge_remote_shot`), in one write on the rows as they stand: tags it
     * adds, a barista into a blank one, the curve and recipe when the row has
     * none, and the remote version last. Persisted when anything changed.
     */
    fun applyRemoteShot(localId: String, patch: ShotPatch, pulled: PulledParts) {
        // Before the rows load, every shot looks curve-less: a pulled series
        // would replace the shot's own (the pull awaits [awaitRows]). The store
        // says whether the shot has its curve and its profile (#310 P4a).
        val backfill = patch.backfillSamples == true && rowsReady && !historyStore.hasCurve(localId) && pulled.samples.isNotEmpty()
        val fillProfile = patch.fillProfile == true && pulled.profile != null && !historyStore.hasProfile(localId)
        // The curve and recipe wait for the save; the row takes the summary they give.
        val filled = if (backfill || fillProfile) {
            findShot(localId)?.let { row ->
                historyStore.stage(
                    row.withHeavy(
                        // The whole pulled series (F10).
                        samples = if (backfill) pulled.samples else emptyList(),
                        profile = if (fillProfile) pulled.profile else null,
                        brewSeries = null,
                    ),
                )
            }
        } else {
            null
        }
        val apply = { it: ShotRow ->
            var next = it
            patch.tags?.let { tags -> next = next.copy(tags = tags) }
            patch.barista?.takeIf { next.barista.isNullOrBlank() }?.let { b -> next = next.copy(barista = b) }
            if (filled != null && backfill) {
                next = next.copy(
                    summary = filled.summary,
                    durationMs = if (next.durationMs > 0) next.durationMs else pulled.durationMs,
                )
            }
            patch.remoteVersion?.let { v -> next = next.copy(visualizerUpdatedAt = v) }
            next
        }
        val before = findShot(localId) ?: return
        val after = historyStore.update(localId, apply) ?: return
        if (after == before && filled == null) return
        saveHistory()
    }

    /** Stamp a successful Decent shot-history upload onto the local shot (#84). Persisted. */
    fun markShotDecentUploaded(localId: String, decentId: String, machine: ShotMachine? = null) {
        editShot(localId) { shot ->
            when {
                // Brew Log rows (issue #10) never carry a machine stamp.
                shot.isBrewLog -> shot
                // The upload used the connected DE1 (DecentSync passes it only
                // when the shot had no usable serial — none, or an unknown `0`):
                // stamp its identity too, so the share link names the serial the
                // server filed it under.
                machine != null -> shot.copy(
                    decentId = decentId,
                    machineSerial = machine.serialNumber,
                    machineFirmware = machine.firmwareVersion,
                    machineModel = machine.model,
                )
                else -> shot.copy(decentId = decentId)
            }
        }
    }

    /** Stamp a successful Visualizer upload onto the local shot. Persisted. */
    fun markShotSynced(localId: String, visualizerId: String) {
        // A row past the view's cap is still here (#354 review): it takes the id too.
        editShot(localId) { it.copy(visualizerId = visualizerId) }
    }

    // ── Bean library ────────────────────────────────────────────────────────

    /** Persist the current bean library (beans + roasters + active selection). */
    fun persistLibrary() {
        val snapshot = uiStore.librarySnapshot()
        // Queue before returning: saves run in the order they were asked for.
        scope.launch(start = kotlinx.coroutines.CoroutineStart.UNDISPATCHED) { saveLibrary(snapshot) }
    }

    /** Every ordinary save of the library: with the bags' weights as they are when it runs. */
    private suspend fun saveLibrary(snapshot: LibraryStore.Snapshot): Boolean =
        library.save(snapshot) { uiState().beans.withTombstones() }.also { saved ->
            if (saved) snapshot.bagsId?.let {
                scope.launch { historyStore.tellBagsNow() }
                confirmBags(it)
            }
        }

    /** The library is saved with the id [id]. Not awaited: a caller may hold what the history's lock waits for. */
    private fun confirmBags(id: String) {
        if (id != confirmedBagsId) scope.launch { if (historyStore.confirmBags(id)) confirmedBagsId = id }
    }

    /** [persistLibrary], awaited: the remote → standalone commit saves the
     *  adopted bean before the role switch starts (spec §7.5, I3). */
    suspend fun persistLibraryNow() {
        saveLibrary(uiStore.librarySnapshot())
    }

    /**
     * Find a roaster by name (case-insensitive) or mint one. Returns the roaster
     * id (null for a blank name) and the possibly-extended roaster directory.
     */
    private fun resolveRoaster(
        name: String,
        roasters: List<Roaster>,
        nowMs: Long,
    ): Pair<String?, List<Roaster>> {
        val trimmed = name.trim()
        if (trimmed.isEmpty()) return null to roasters
        // A tombstone (#488 review SF1) is deleted: a bag is never filed under it by name.
        val existing = roasters.firstOrNull { it.deletedAt == null && it.name.equals(trimmed, ignoreCase = true) }
        return if (existing != null) {
            existing.id to roasters
        } else {
            val r = newRoaster(trimmed, nowMs)
            r.id to (roasters + r)
        }
    }

    /**
     * Import a bean library file (a system file-picker Uri): a Crema library
     * (`.crema.zip`, or an older bare `.crema.jsonl`) or a Beanconqueror export
     * (`.zip` or its `.json`). Every rule is the core's (#612, #613), the calls
     * web makes: which file kind it is and which entries to read, the records
     * read whole (a damaged or partial file is refused before anything is
     * written), the merge, the shots already here, and which bag each photo
     * lands on ([readArchive], [planArchiveApply]).
     */
    fun importBeanconquerorUri(uri: Uri) {
        scope.launch {
            // The dedupe reads the deleted-shots ledger (#723).
            deletedShotsLoaded.await()
            lastTooLarge = null
            var refused: String? = null
            val read = withContext(Dispatchers.IO) {
                capped {
                    val bytes = app.contentResolver.openInputStream(uri)
                        ?.use { it.readBytesCapped(ImportLimits.MAX_FILE_BYTES) } ?: return@capped null
                    try {
                        readArchive(pickedName(uri, bytes), bytes, System.currentTimeMillis())
                    } catch (e: ArchiveRefused) {
                        refused = e.message
                        null
                    }
                }
            }
            if (read == null) {
                notify(refused ?: readFailure("Import failed — couldn't read that file"))
                return@launch
            }
            applyArchive(read)
        }
    }

    /** The picked file's name for the core's read plan ([pickedArchiveName]). */
    private fun pickedName(uri: Uri, bytes: ByteArray): String = pickedArchiveName(shownName(uri), bytes)

    /** The picked file's name as its provider gives it. */
    fun shownName(uri: Uri): String? = runCatching {
        app.contentResolver.query(uri, arrayOf(android.provider.OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
            if (c.moveToFirst()) c.getString(0) else null
        }
    }.getOrNull() ?: uri.lastPathSegment?.substringAfterLast('/')

    /** Every stored shot as the import's dedupe sees it. */
    private fun shotKeys(): List<ShotKey> = allShots().map { ShotKey(it.completedAtMs, it.bean?.name) }

    /** Every deleted shot's key (#723), so a re-import can't bring it back,
     *  and the summary counts it apart (#729): the ledger's time is already
     *  down to the second, its name trimmed and lowercased, as the core's
     *  dedupe keys them. */
    private fun deletedShotKeys(): List<ShotKey> = deletedShots.map { ShotKey(it.completedAt, it.beanName) }

    /** What an import leaves out and says so: shots deleted here, and
     *  Beanconqueror's barista-mode brews. */
    private fun leftOutNotice(read: ReadArchive, deleted: Int): String = buildString {
        if (deleted > 0) append(" · $deleted deleted shot${if (deleted == 1) "" else "s"} left out")
        if (read.baristaModeSkipped) append(" · Beanconqueror barista-mode brews aren\u2019t imported")
    }

    /**
     * Land a read archive: the bags, roasters and grinders (merged again on the
     * rows as they stand), the shots that aren't here yet, then the photos.
     * Persisted.
     */
    private suspend fun applyArchive(read: ReadArchive) {
        // Not loaded is not empty: with no rows the dedupe would see no shots,
        // and every brew would land again (#722 review).
        awaitRows()
        val s = uiState()
        // A bag "has a photo" when its file is there: one with a ref but no
        // file (a failed write) takes the import's photo, so importing again
        // finishes it (#722 review).
        val hasPhoto: (Bean) -> Boolean = { it.imageRef != null && BeanImageStore.exists(app, it.id) }
        val deletedKeys = deletedShotKeys()
        val plan: (List<Bean>, List<coffee.crema.core.Roaster>, List<coffee.crema.core.Grinder>, List<ShotKey>) -> ArchiveApplyPlan? =
            { beans, roasters, grinders, keys ->
                runCatching { planArchiveApply(read, beans, roasters, grinders, keys, deletedKeys, hasPhoto) }
                    .onFailure { appendLog("Import: the core's plan failed: ${it.message}") }
                    .getOrNull()
            }
        // Every row, tombstones included, as the merge below reads them: a file
        // row that only meets a tombstone is "nothing new" here too (#488 S5, SF1).
        val preview = plan(s.beans.withTombstones(), s.roasters.withTombstones(), s.grinders, shotKeys())
        if (preview == null) {
            notify("Import failed — couldn't read that file")
            return
        }
        val m = preview.merge
        if (m.newBeans.isEmpty() && m.newRoasters.isEmpty() && m.updatedBeans.isEmpty() &&
            m.updatedRoasters.isEmpty() && preview.shots.isEmpty() && preview.photoBinds.isEmpty() &&
            m.newGrinders.isEmpty() && m.updatedGrinders.isEmpty()
        ) {
            val nothing = when {
                m.skipped > 0u || preview.shotDuplicates > 0 -> "Already imported — nothing new to add"
                // Only shots deleted here: the file wasn't empty (#729).
                preview.shotsDeleted > 0 -> "Nothing new to add"
                else -> "No beans found in that file"
            }
            notify(nothing + leftOutNotice(read, preview.shotsDeleted))
            return
        }
        // Planned again on the rows as they stand (issue 11): an edit since the
        // preview isn't overwritten.
        var applied: ArchiveApplyPlan? = null
        val keys = shotKeys()
        // On history.db a bag the import replaces is weighed there first; when it can't be, the bag is left as it is (X70).
        val held = historyStore.holdsBags
        val here = s.beans.associate { it.id to it.weightSet() }
        val replaced = m.updatedBeans.map { it.weightSet().copy(from = here[it.id]) }
        importReadWeightsForTest()
        val notSet = if (held && replaced.isNotEmpty()) bagNotSet(historyStore.setBags(replaced)) else null
        var skipped = emptyList<Bean>()
        editRows(
            { rows ->
                // A retried edit starts clean: a failed retry must not leave the
                // first attempt's plan to land shots and photos without its bags.
                applied = null
                val planned = plan(rows.beans, rows.roasters, rows.grinders, keys) ?: return@editRows rows
                skipped = if (notSet == null) emptyList() else planned.merge.updatedBeans
                val again = if (skipped.isEmpty()) planned else planned.withoutBagUpdates()
                applied = again
                val merge = again.merge
                rows.copy(
                    beans = rows.beans.with(rows.beans.replacingById(merge.updatedBeans) { it.id } + merge.newBeans),
                    roasters = rows.roasters.with(rows.roasters.replacingById(merge.updatedRoasters) { it.id } + merge.newRoasters),
                    grinders = rows.grinders.with(rows.grinders.replacingById(merge.updatedGrinders) { it.id } + merge.newGrinders),
                    // A bag the import replaces takes the file's weight.
                    sets = if (held) emptyList() else merge.updatedBeans.map { it.weightSet() },
                )
            },
            // An import never selects a bag (REVIEW-FINAL-2 SF2, as web): "No
            // bag" may be the user's choice, and a pick goes through the core's
            // bag selection with its message.
            { it },
        )
        val landed = applied
        if (landed == null) {
            notify("Import failed — couldn't read that file")
            return
        }
        persistLibrary()
        // The shots: the core has mapped them (metadata, no telemetry) and
        // dropped the ones here; staged all the same, so the save writes them whole.
        val importedShots = buildImportedShots(landed.shots, landed.merge.beanIdRemap).map(::staged)
        var mergedShots = HistoryMerge<ShotRow>(emptyList(), emptyList(), 0)
        if (importedShots.isNotEmpty()) {
            editHistory { rows -> rows.with(mergeHistory(importedShots, rows, cap = viewCap).also { mergedShots = it }.rows) }
        }
        val landing = mergedShots.kept.mapTo(HashSet()) { it.id }
        historyStore.unstage(importedShots.map { it.id }.filterNot { it in landing })
        if (importedShots.isNotEmpty()) saveHistory()
        // The photos: a photo that fails leaves its bag without one; importing
        // the same file again finishes it (the core binds a photo to a bag that has none).
        // Hold the photo lock through both the writes and the batch row edit:
        // neither a user's set nor clear can land between a file and its ref
        // (#704, #965). Keep the edit batched for large libraries.
        val stored = photoWrites.withLock {
            val written = landed.photoBinds.mapNotNull { bind ->
                val bytes = read.photoBytes[bind.source] ?: return@mapNotNull null
                if (uiState().beans.any { it.id == bind.beanId && hasPhoto(it) }) return@mapNotNull null
                withContext(Dispatchers.IO) { runCatching { BeanImageStore.put(app, bind.beanId, bytes) }.getOrNull() }?.let { bind.beanId }
            }.toHashSet()
            if (written.isNotEmpty()) {
                importPhotosWrittenForTest()
                val now = System.currentTimeMillis()
                editRows(
                    { rows -> rows.copy(beans = rows.beans.mapped { if (it.id in written) it.copy(imageRef = BeanImageStore.refForBean(it.id), updatedAt = now) else it }) },
                    { it },
                )
            }
            written
        }
        if (stored.isNotEmpty()) persistLibrary()
        // The grinders the import names (#488): its bags' old grinder fields
        // become records and saved grinds (the library migration), and its
        // shots' grinder names get records too.
        addGrindersNamed(mergedShots.kept.mapNotNull { it.grinderModel })
        migrateGrinderLibrary()
        val bn = landed.merge.newBeans.size; val rn = landed.merge.newRoasters.size; val sn = mergedShots.kept.size
        val un = landed.merge.updatedBeans.size; val pn = stored.size
        updateUi { it.copy(
            status = buildString {
                append("Imported $bn bean${if (bn == 1) "" else "s"} · $rn roaster${if (rn == 1) "" else "s"}")
                if (un > 0) append(" · updated $un bean${if (un == 1) "" else "s"}")
                if (sn > 0) append(" · $sn shot${if (sn == 1) "" else "s"}")
                if (pn > 0) append(" · $pn photo${if (pn == 1) "" else "s"}")
                append(droppedNotice(mergedShots.dropped))
                append(leftOutNotice(read, landed.shotsDeleted))
                if (skipped.isNotEmpty()) append(". Not updated: ${skipped.joinToString { it.name }}. $notSet")
            },
        ) }
    }

    /** This list with each row that shares an id with one of [rows] swapped for it, order kept. */
    private fun <T> List<T>.replacingById(rows: List<T>, id: (T) -> String): List<T> {
        if (rows.isEmpty()) return this
        val byId = rows.associateBy(id)
        return map { byId[id(it)] ?: it }
    }

    /**
     * Decode the import plan's `shots` (core `ImportedShot`: the sans-IO
     * `StoredShot` + resolved bean/roaster/grinder strings) into this shell's
     * flattened [StoredShot] rows. The shots already here are dropped by the
     * core's plan first ([planArchiveApply]). Telemetry stays empty — BC's `flow_profile` sidecar parse is deferred,
     * exactly as on web.
     */
    @androidx.annotation.VisibleForTesting
    internal fun buildImportedShots(plan: JsonObject, beanIdRemap: Map<String, String>): List<StoredShot> =
        buildImportedShots(plan["shots"]?.let { runCatching { it.jsonArray }.getOrNull() } ?: JsonArray(emptyList()), beanIdRemap)

    /** The core's `ImportedShot` [entries] (already deduped by the core's plan) as this shell's rows. */
    private fun buildImportedShots(entries: List<JsonElement>, beanIdRemap: Map<String, String>): List<StoredShot> {
        val out = ArrayList<StoredShot>(entries.size)
        for (el in entries) {
            val imp = runCatching { el.jsonObject }.getOrNull() ?: continue
            val stored = imp["storedShot"]?.let { runCatching { it.jsonObject }.getOrNull() } ?: continue
            val meta = stored["metadata"]?.let { runCatching { it.jsonObject }.getOrNull() }
            fun JsonObject.num(key: String): Double? =
                runCatching { (this[key] as? JsonPrimitive)?.content?.toDoubleOrNull() }.getOrNull()
            fun JsonObject.str(key: String): String? =
                runCatching { (this[key] as? JsonPrimitive)?.takeIf { it.isString }?.content }.getOrNull()
            val completedAt = stored.num("completedAt")?.toLong() ?: continue
            val beanName = imp.str("beanName")?.trim().orEmpty()
            // Core `record.duration` is a serde `Duration` — `{secs, nanos}`.
            val durationMs = stored["record"]?.let { runCatching { it.jsonObject }.getOrNull() }
                ?.get("duration")?.let { d ->
                    runCatching { d.jsonObject }.getOrNull()?.let { obj ->
                        ((obj.num("secs") ?: 0.0) * 1000.0 + (obj.num("nanos") ?: 0.0) / 1_000_000.0).toLong()
                    } ?: (d as? JsonPrimitive)?.content?.toDoubleOrNull()?.toLong()
                } ?: 0L
            val bean = if (beanName.isNotEmpty()) {
                ShotBean(
                    beanId = imp.str("beanId")?.let { beanIdRemap[it] ?: it },
                    name = beanName,
                    roasterName = imp.str("roasterName"),
                    roastedOn = imp.str("roastedOn"),
                    roastLevel = imp.num("roastLevel")?.toInt()?.toUByte(),
                )
            } else {
                null
            }
            out.add(
                StoredShot(
                    id = "shot:bc:" + java.util.UUID.randomUUID(),
                    completedAtMs = completedAt,
                    durationMs = durationMs,
                    yieldG = meta?.num("yieldOut")?.toFloat(),
                    doseG = meta?.num("dose")?.toFloat(),
                    grindSetting = coffee.crema.beans.grindTextOf(meta?.get("grinderSetting") as? JsonPrimitive),
                    profileName = null,
                    bean = bean,
                    rating = meta?.num("rating")?.toInt()?.takeIf { it > 0 },
                    notes = meta?.str("notes")?.takeIf { it.isNotBlank() },
                    // Brew Log rows (issue #10): the core now imports BC's
                    // non-espresso brews with a method + water-in instead of
                    // skipping them.
                    brewMethod = stored.str("brewMethod"),
                    waterG = meta?.num("waterG")?.toFloat(),
                    tds = meta?.num("tds")?.toFloat(),
                    extractionYield = meta?.num("extractionYield")?.toFloat(),
                    brewTempC = stored.num("brewTempTarget")?.toFloat(),
                    // The core's 0: an imported brew never debited its bag.
                    bagDebitG = bean?.let { stored.num("bagDebit")?.toFloat() },
                ),
            )
        }
        return out
    }

    /** Open a bean in the editor (the `bean-edit` route reads this). */
    fun startEditBean(id: String) {
        editedBag = null
        updateUi { it.copy(editingBeanId = id, draftBean = null, editingBeanGone = null) }
    }

    /** The stored bag the editor is on, as last seen (PLAN follow-up 10). */
    private var editedBag: Bean? = null

    /** A bag this device deleted itself: its editor going isn't news. */
    private var deletedHere: String? = null

    /**
     * Watch the bag the editor is on (PLAN follow-up 10): when it goes from the
     * library while open, deleted elsewhere (a sync, another device), the
     * editor says its changes weren't saved instead of losing the draft
     * silently. A new bag's draft and this device's own delete are not news.
     */
    fun watchEditedBag(st: MainUiState) {
        val id = st.editingBeanId
        if (id == null || st.draftBean?.id == id) {
            editedBag = null
            return
        }
        val stored = st.beans.firstOrNull { it.id == id }
        if (stored != null) {
            editedBag = stored
            return
        }
        val held = editedBag?.takeIf { it.id == id } ?: return
        editedBag = null
        if (deletedHere == id || st.editingBeanGone != null) return
        editedBagGone(id, held.name)
    }

    /** The bag [id] the editor is on is gone: the editor and a message say its changes weren't saved (PLAN follow-up 10). */
    private fun editedBagGone(id: String, bagName: String) {
        val name = bagName.trim().ifEmpty { "This bag" }
        val told = uiState().editingBeanGone != null
        updateUi { if (it.editingBeanId == id) it.copy(editingBeanGone = name) else it }
        if (!told) notify("“$name” was deleted elsewhere; your changes weren’t saved")
    }

    /** Start a brand-new bean in the full editor — stash a blank draft and point
     *  the editor at it. Added to the library only on Save (via [updateBean]). */
    fun startNewBean() {
        val draft = newBean(name = "", roasterId = null, roastLevel = null, roastedOn = null, nowMs = System.currentTimeMillis())
        editedBag = null
        updateUi { it.copy(draftBean = draft, editingBeanId = draft.id, editingBeanGone = null) }
    }

    /**
     * Apply edits to an existing bean (the editor's Save). Resolves the roaster
     * by name (find-or-create), stamps `updatedAt`, and persists. [opened] is the
     * bag as the form opened on it: see [applyBeanDraft].
     */
    fun updateBean(
        id: String,
        roasterName: String,
        roasterPick: coffee.crema.core.CataloguePickRoaster? = null,
        opened: Bean? = null,
        transform: (Bean) -> Bean,
    ) {
        val now = System.currentTimeMillis()
        var saved = false
        var tombstoned = false
        var tombName = ""
        editRows(
            { rows ->
                // Resolve from the library, or from a new-bean draft (the "Add bean"
                // → full-editor Save path — the bean isn't in [beans] yet).
                val current = rows.beans.firstOrNull { it.id == id }
                // A tombstone (a Visualizer-bound bag deleted while the editor was
                // open, #512) stays as the delete left it: stripped, never edited
                // (REVIEW-516 follow-up 1). The edits aren't saved, and the editor says so.
                tombstoned = current?.deletedAt != null
                if (tombstoned) {
                    tombName = current?.name.orEmpty()
                    saved = false
                    return@editRows rows
                }
                val draft = uiState().draftBean?.takeIf { it.id == id }
                val existing = current ?: draft
                saved = existing != null
                if (existing == null) return@editRows rows
                // A catalogue pick's roaster (the editor only passes it while the
                // roaster input still names it): write the updated existing row, or
                // create the seeded one, and file the bag under it. Otherwise resolve
                // the typed name (find-or-create) as before.
                val (roasterId, roasters) = if (roasterPick != null) {
                    val row = coffee.crema.beans.pickedRoasterRow(roasterPick) { name -> newRoaster(name, now) }
                    val held = rows.roasters.firstOrNull { it.id == row.id && it.deletedAt == null }
                    if (held == null) {
                        // A seed is created; a matched row that vanished since → by name.
                        if (roasterPick.isNew) row.id to (rows.roasters + row) else resolveRoaster(roasterName, rows.roasters, now)
                    } else {
                        // Only the catalogue fields; anything else edited since stays.
                        val merged = held.copy(
                            name = row.name, website = row.website, country = row.country,
                            catalogueRoasterId = row.catalogueRoasterId, updatedAt = now,
                        )
                        row.id to rows.roasters.map { if (it.id == row.id) merged else it }
                    }
                } else {
                    // The name it already files under: keep that roaster, rather than
                    // whichever row of that name comes first.
                    val filed = current?.roasterId?.let { rid -> rows.roasters.firstOrNull { it.id == rid } }
                    when {
                        // A bag a "this device only" delete left under a roaster
                        // tombstone shows no roaster here; left blank, it keeps
                        // that link, so the push never clears it on Visualizer
                        // (#488 review SF1).
                        filed != null && filed.deletedAt != null && roasterName.isBlank() -> filed.id to rows.roasters.toList()
                        filed != null && filed.deletedAt == null && filed.name.equals(roasterName.trim(), ignoreCase = true) ->
                            filed.id to rows.roasters.toList()
                        else -> resolveRoaster(roasterName, rows.roasters, now)
                    }
                }
                // The form holds what the bag was when it opened: only what the user
                // changed lands, so a debit or a sync since then stands.
                val edited = when {
                    current == null -> transform(existing)
                    opened == null -> transform(current)
                    else -> {
                        val draft = transform(opened)
                        val merged = applyBeanDraft(current, draft, opened, json)
                        // The grind rows merge row by row (#488, the core's rule), so
                        // a grind auto-saved while the editor was open survives.
                        if (draft.grinds == opened.grinds) merged
                        else merged.copy(grinds = runCatching { coffee.crema.beans.mergeBagGrinds(opened, draft, current, now) }.getOrElse { draft.grinds })
                    }
                }
                val updated = edited.copy(roasterId = roasterId, updatedAt = now)
                rows.copy(
                    // Only a Remaining or a size changed here: an edit that touched neither sets nothing.
                    sets = listOfNotNull(current?.weightSet()?.let { was -> updated.weightSet().takeIf { it != was }?.copy(from = was) }),
                    beans = rows.beans.with(if (current == null) rows.beans + updated else rows.beans.map { if (it.id == id) updated else it }),
                    roasters = rows.roasters.with(roasters),
                )
            },
            { st -> if (saved) st.copy(draftBean = null) else st },
        )
        if (saved) persistLibrary()
        if (tombstoned) editedBagGone(id, uiState().editingBeanGone ?: tombName)
    }

    // ── Bean bag photos (Phase C) ────────────────────────────────────────────
    /**
     * A FileProvider content Uri for the camera (TakePicture) to write a freshly
     * captured bag photo into — a temp JPEG under `cacheDir/bean-capture/`. The
     * authority matches the manifest's `${'$'}{applicationId}.fileprovider`. Null
     * only if the Uri can't be minted (no FileProvider configured).
     */
    fun newCameraOutputUri(beanId: String): Uri? = runCatching {
        cameraUri(BeanImageStore.captureFile(app, beanId).apply { parentFile?.mkdirs() })
    }.getOrNull()

    private fun cameraUri(file: java.io.File): Uri =
        FileProvider.getUriForFile(app, "${coffee.crema.BuildConfig.APPLICATION_ID}.fileprovider", file)

    /**
     * Held across a bag photo's file write and its `imageRef` (#704): the
     * user's set and clear, and an import's photo writes, which check under it
     * that the bag still has none.
     */
    private val photoWrites = kotlinx.coroutines.sync.Mutex()

    /** Test seam: imported bytes landed, before their refs are published under the lock. */
    @androidx.annotation.VisibleForTesting
    internal var importPhotosWrittenForTest: suspend () -> Unit = {}

    /** Test seam: an import has read the bags' weights and is about to set those it replaces. */
    @androidx.annotation.VisibleForTesting
    internal var importReadWeightsForTest: () -> Unit = {}

    /**
     * Store a captured / picked bag photo for [beanId]: read the [uri]'s bytes,
     * write them via [BeanImageStore], and mark the bean (`imageRef` + `updatedAt`)
     * so the library + editor show it without an app restart. Handles both a
     * library bean and a not-yet-saved new-bean [MainUiState.draftBean]. Persisted.
     * The camera's original goes once the photo is stored; it stays when storing
     * fails, or when a newer photo of the bag was taken over it meanwhile.
     */
    fun setBeanImageFromUri(beanId: String, uri: Uri) {
        scope.launch {
            // Null for a photo picked from another app.
            val original = BeanImageStore.captureFile(app, beanId).takeIf { runCatching { cameraUri(it) }.getOrNull() == uri }
            val takenAt = original?.lastModified()
            val bytes = readUriBytes(uri)
            if (bytes == null || bytes.isEmpty()) { notify(readFailure("Couldn't read that image")); return@launch }
            photoWrites.withLock {
                val stored = withContext(Dispatchers.IO) {
                    runCatching { BeanImageStore.put(app, beanId, bytes) }
                        .onSuccess { if (original?.lastModified() == takenAt) original?.delete() }
                }
                stored.onFailure { notify("Couldn't save that photo"); return@launch }
                val ref = BeanImageStore.refForBean(beanId)
                val now = System.currentTimeMillis()
                editRows(
                    { rows -> rows.copy(beans = rows.beans.mapped { if (it.id == beanId) it.copy(imageRef = ref, updatedAt = now) else it }) },
                    { st -> st.copy(draftBean = st.draftBean?.let { if (it.id == beanId) it.copy(imageRef = ref, updatedAt = now) else it }) },
                )
            }
            persistLibrary()
        }
    }

    /** Remove a bean's bag photo — delete the file + clear `imageRef`. Persisted. */
    fun clearBeanImage(beanId: String) {
        scope.launch {
            photoWrites.withLock {
                withContext(Dispatchers.IO) { BeanImageStore.delete(app, beanId) }
                val now = System.currentTimeMillis()
                editRows(
                    { rows -> rows.copy(beans = rows.beans.mapped { if (it.id == beanId) it.copy(imageRef = null, updatedAt = now) else it }) },
                    { st -> st.copy(draftBean = st.draftBean?.let { if (it.id == beanId) it.copy(imageRef = null, updatedAt = now) else it }) },
                )
            }
            persistLibrary()
        }
    }

    // ── Grinders and bag grinds (#488) ───────────────────────────────────────

    /**
     * The library migration (#488): grinder records from the old grinder
     * names, and each bag's old `grinderSetting` as a saved grind. Runs once
     * the library and the settings have loaded (the settings' `grinderModel`
     * is one of its inputs), and after every import and restore. Idempotent:
     * with grinder records (archived ones count) its first step doesn't run
     * again, so a removed grinder stays removed. Only `grinds` is taken from
     * the bags it returns, and only onto bags that still have none.
     */
    fun migrateGrinderLibrary(now: Long = System.currentTimeMillis()) {
        val s = uiState()
        // Only over a library and settings that read (REVIEW-CORE H5): the core runs nothing otherwise.
        val settingsFile = java.io.File(app.filesDir, coffee.crema.settings.SettingsStore.FILE_NAME)
        val gate = coffee.crema.beans.migrationGate(
            library = coffee.crema.persist.Stores.health(java.io.File(app.filesDir, LibraryStore.FILE_NAME)),
            settings = coffee.crema.persist.Stores.health(settingsFile),
            settingsKeptAside = coffee.crema.persist.SafeFile.keptAside(settingsFile).isNotEmpty(),
            grinderModel = s.grinderModel,
        )
        val out = runCatching { coffee.crema.beans.migrateGrinderLibrary(s.grinders, s.beans, s.grinderModel, gate, now) }.getOrElse {
            appendLog("Grinder migration failed (runs again next load): ${it.message}")
            return
        }
        out.skipped?.let { why ->
            appendLog("Grinder migration skipped (runs again next load): ${if (why == coffee.crema.core.MigrationSkip.LibraryUnreadable) "the bean library" else "the settings"} couldn't be read")
            return
        }
        val pointerChanges = out.grindersMigrated && s.activeGrinderId != out.activeGrinderId
        if (out.newGrinders.isEmpty() && out.updatedBeans.isEmpty() && !pointerChanges) return
        val grinds = out.updatedBeans.associate { it.id to it.grinds }
        editRows(
            { rows ->
                val have = rows.grinders.mapTo(HashSet()) { it.id }
                rows.copy(
                    grinders = rows.grinders.with(rows.grinders + out.newGrinders.filter { it.id !in have }),
                    beans = rows.beans.mapped { b -> if (b.grinds == null && b.id in grinds) b.copy(grinds = grinds[b.id]) else b },
                )
            },
            // The pointer only when the grinders step ran: there were no records for it to name.
            { st -> if (out.grindersMigrated) st.copy(activeGrinderId = out.activeGrinderId) else st },
        )
        persistLibrary()
        if (out.newGrinders.isNotEmpty()) appendLog("Grinders: ${out.newGrinders.size} added from your grinder names")
    }

    /** Grinder records for [names] (an import's shots) that no grinder has yet. Persisted. */
    private fun addGrindersNamed(names: List<String>, now: Long = System.currentTimeMillis()) {
        if (names.none { it.isNotBlank() }) return
        var added = emptyList<coffee.crema.core.Grinder>()
        editRows({ rows ->
            added = coffee.crema.beans.grindersForNames(rows.grinders, names.distinct(), now)
            rows.copy(grinders = rows.grinders.with(rows.grinders + added))
        }, { it })
        if (added.isNotEmpty()) persistLibrary()
    }

    /** [grinder] into the records, replacing the row with its id. */
    private fun upsertGrinder(grinder: coffee.crema.core.Grinder, rest: (MainUiState) -> MainUiState = { it }) {
        editRows(
            { rows ->
                val next = if (rows.grinders.any { it.id == grinder.id }) {
                    rows.grinders.map { if (it.id == grinder.id) grinder else it }
                } else {
                    rows.grinders + grinder
                }
                rows.copy(grinders = rows.grinders.with(next))
            },
            rest,
        )
        persistLibrary()
    }

    /**
     * Add a grinder from the type-or-pick box (Devices, the Brew picker, the
     * bag editor): catalogue entry [catalogueId], or the typed [name]. A name
     * or entry an archived record has brings that record back, same id, so
     * its bag grinds come back. Returns the live record, or null.
     */
    fun addGrinder(name: String, catalogueId: String?, now: Long = System.currentTimeMillis()): coffee.crema.core.Grinder? {
        val add = runCatching { coffee.crema.beans.addGrinder(uiState().grinders, name, catalogueId, now) }.getOrElse {
            appendLog("Add grinder failed: ${it.message}")
            return null
        } ?: return null
        if (add.kind == coffee.crema.core.GrinderAddKind.Existing) {
            // Already one of yours: the message offers a second one of the model (follow-up 18).
            val offer = AddAnotherOffer(name, catalogueId, add.grinder.name, ++addAnotherSeq)
            updateUi { it.copy(addAnotherOffer = offer) }
            return add.grinder
        }
        return landGrinderAdd(add)
    }

    private var addAnotherSeq = 0L

    /** A new or revived grinder lands: stored, and Brew's when none is active. */
    private fun landGrinderAdd(add: coffee.crema.core.GrinderAdd): coffee.crema.core.Grinder {
        upsertGrinder(add.grinder)
        if (add.kind == coffee.crema.core.GrinderAddKind.Revived) notify("${add.grinder.name} is back, with its saved grinds")
        // With no grinder active, the one just added becomes Brew's (review 499):
        // on the device that owns the session; a remote's pick goes to its hub.
        val s = uiState()
        if (s.mirror == null && s.grinders.activeGrinder(s.activeGrinderId) == null) {
            editRows({ it }, { it.copy(activeGrinderId = add.grinder.id) })
            onGrinderSelected(add.grinder.id)
            pushConfig()
        }
        return add.grinder
    }

    /**
     * "Add another" on the offer [seq] (#488 follow-up 18, core
     * `add_another_grinder`): an archived grinder of that model comes back,
     * else a new record "‹name› 2" with its own id and the same preset.
     * Returns the record, or null when the offer has gone.
     */
    fun addAnotherGrinder(seq: Long, now: Long = System.currentTimeMillis()): coffee.crema.core.Grinder? {
        val offer = uiState().addAnotherOffer?.takeIf { it.seq == seq } ?: return null
        updateUi { st -> if (st.addAnotherOffer?.seq == seq) st.copy(addAnotherOffer = null) else st }
        val add = runCatching { coffee.crema.beans.addAnotherGrinder(uiState().grinders, offer.name, offer.catalogueId, now) }.getOrElse {
            appendLog("Add grinder failed: ${it.message}")
            return null
        } ?: return null
        if (add.kind == coffee.crema.core.GrinderAddKind.Existing) return add.grinder
        val out = landGrinderAdd(add)
        if (add.kind == coffee.crema.core.GrinderAddKind.Created) notify("Added ${out.name}")
        return out
    }

    /** The "Add another" offer [seq] went without the action. */
    fun consumeAddAnotherOffer(seq: Long) {
        updateUi { st -> if (st.addAnotherOffer?.seq == seq) st.copy(addAnotherOffer = null) else st }
    }

    /**
     * The bag editor's "Add a grinder" pick, staged in its draft (FINAL S7,
     * core `stage_grinder_pick`): nothing is stored and the active grinder
     * stays until Save. Null when the pick names nothing.
     */
    fun stageGrinderPick(pick: GrinderPick, staged: List<coffee.crema.core.Grinder>, now: Long = System.currentTimeMillis()): coffee.crema.core.StagedGrinderPick? {
        val (kind, id, name) = when (pick) {
            is GrinderPick.Owned -> Triple(coffee.crema.core.GrinderMatchKind.Owned, pick.id, "")
            is GrinderPick.Catalogue -> Triple(coffee.crema.core.GrinderMatchKind.Catalogue, pick.id, "")
            is GrinderPick.Archived -> Triple(coffee.crema.core.GrinderMatchKind.Archived, pick.id, "")
            is GrinderPick.Create -> Triple(null, "", pick.name)
        }
        val input = coffee.crema.core.GrinderPickInput(grinders = uiState().grinders, staged = staged, kind = kind, id = id, name = name)
        return runCatching { coffee.crema.beans.stageGrinderPick(input, now) }.getOrElse {
            appendLog("Add grinder failed: ${it.message}")
            null
        }
    }

    /**
     * The bag editor's Save of its [staged] grinders, after the bag [beanId]
     * is stored (core `staged_grinders_on_save`): the grinders its rows still
     * name are stored (an archived one restored from the row as stored now),
     * and with no grinder active the bag's starred one, else the first picked,
     * becomes Brew's (review 499), on the device that owns the session.
     */
    fun saveStagedGrinders(beanId: String, staged: List<coffee.crema.core.Grinder>, now: Long = System.currentTimeMillis()) {
        if (staged.isEmpty()) return
        val s = uiState()
        val input = coffee.crema.core.StagedGrindersInput(
            grinders = s.grinders,
            staged = staged,
            bag = s.beans.firstOrNull { it.id == beanId },
            activeGrinderId = s.activeGrinderId,
        )
        val out = runCatching { coffee.crema.beans.stagedGrindersOnSave(input, now) }.getOrElse {
            appendLog("Saving the bag's grinders failed: ${it.message}")
            return
        }
        if (out.grinders.isNotEmpty()) {
            editRows(
                { rows -> rows.copy(grinders = rows.grinders.with(rows.grinders.replacingById(out.grinders) { it.id } + out.grinders.filter { g -> rows.grinders.none { it.id == g.id } })) },
                { it },
            )
            persistLibrary()
            out.grinders.filter { g -> s.grinders.any { it.id == g.id } }.forEach { notify("${it.name} is back, with its saved grinds") }
        }
        // A remote's pick goes to its hub: the pointer only on the device that owns the session.
        val active = out.activeGrinderId?.value
        if (active != null && uiState().mirror == null) {
            editRows({ it }, { it.copy(activeGrinderId = active) })
            onGrinderSelected(active)
            pushConfig()
        }
    }

    /**
     * Devices → Grinder "Remove": archive [id]. Shots and bag grinds keep it;
     * the active one is cleared (Brew shows "No grinder", review F5).
     */
    fun archiveGrinder(id: String, now: Long = System.currentTimeMillis()) {
        val g = uiState().grinders.firstOrNull { it.id == id } ?: return
        val out = runCatching { coffee.crema.beans.archiveGrinder(g, uiState().activeGrinderId, now) }.getOrElse {
            appendLog("Remove grinder failed: ${it.message}")
            return
        }
        val wasActive = uiState().activeGrinderId == id
        upsertGrinder(out.grinder) { st -> if (st.activeGrinderId == id) st.copy(activeGrinderId = out.activeGrinderId) else st }
        if (wasActive) pushConfig()
        notify("${g.name} removed. Its saved grinds stay on your bags; restore it from Archived.")
    }

    /** Devices → Grinder "Archived" → Restore: owned again, same id. */
    fun restoreGrinder(id: String, now: Long = System.currentTimeMillis()) {
        val g = uiState().grinders.firstOrNull { it.id == id } ?: return
        val back = runCatching { coffee.crema.beans.restoreGrinder(g, now) }.getOrElse {
            appendLog("Restore grinder failed: ${it.message}")
            return
        }
        upsertGrinder(back)
    }

    /**
     * Devices → Grinder edit (name, scale, preset): the fields changed
     * ([edited] against [base], the row the form opened on) onto the row as
     * stored. Refused (false) when the scale isn't usable.
     */
    fun saveGrinderEdit(base: coffee.crema.core.Grinder, edited: coffee.crema.core.Grinder, now: Long = System.currentTimeMillis()): Boolean {
        coffee.crema.beans.scaleRefusal(edited.scale.min, edited.scale.max, edited.scale.step, edited.scale.unit)?.let { notify(it); return false }
        if (edited.name.isBlank()) { notify("Enter a name"); return false }
        val current = uiState().grinders.firstOrNull { it.id == base.id } ?: return false
        val merged = runCatching { coffee.crema.beans.mergeGrinderEdit(base, edited.copy(name = edited.name.trim()), current, now) }.getOrElse {
            appendLog("Save grinder failed: ${it.message}")
            return false
        }
        upsertGrinder(merged)
        if (uiState().activeGrinderId == base.id) pushConfig()
        return true
    }

    // ── Containers (#670) ───────────────────────────────────────────────────

    /**
     * Save the Containers sheet: over container [id], or as a new one when
     * [id] is null or gone (deleted since, so nothing typed is lost). Null
     * when saved, else why it can't be.
     */
    fun saveContainer(id: String?, draft: coffee.crema.core.ContainerDraft, now: Long = System.currentTimeMillis()): String? {
        val existing = id?.let { i -> uiState().containers.firstOrNull { it.id == i } }
        val out = runCatching {
            if (existing != null) coffee.crema.beans.editContainer(existing, draft, now) else coffee.crema.beans.addContainer(draft, now)
        }.getOrElse {
            appendLog("Save container failed: ${it.message}")
            return "Couldn't save this container"
        }
        return when (out) {
            is coffee.crema.core.ContainerEdit.Refused -> out.details
            is coffee.crema.core.ContainerEdit.Saved -> {
                putContainer(out.details)
                null
            }
        }
    }

    /** Delete container [id]: its tombstone stays, so a restore can't bring it back. */
    fun deleteContainer(id: String, now: Long = System.currentTimeMillis()) {
        val existing = uiState().containers.firstOrNull { it.id == id } ?: return
        val gone = runCatching { coffee.crema.beans.deleteContainer(existing, now) }.getOrElse {
            appendLog("Delete container failed: ${it.message}")
            return
        }
        putContainer(gone)
    }

    /** [container] into the library, replacing the row with its id. */
    private fun putContainer(container: coffee.crema.core.Container) {
        editRows(
            { rows ->
                val next = if (rows.containers.any { it.id == container.id }) {
                    rows.containers.map { if (it.id == container.id) container else it }
                } else {
                    rows.containers + container
                }
                rows.copy(containers = rows.containers.with(next))
            },
            { it },
        )
        persistLibrary()
    }

    /** The bag's newest grind per grinder, from the history this device holds. */
    fun lastGrindsForBag(beanId: String): List<coffee.crema.core.LastGrind> =
        coffee.crema.beans.lastGrindsForBag(beanId, historyStore.rows())

    /**
     * A grinder was picked (the commit of `SetActiveGrinder`, here or relayed
     * from a remote): Brew's grind takes the pick order (the bag's saved grind
     * for it, else the newest shot on the bag with it, else as it is; review F9).
     */
    fun onGrinderSelected(id: String?) {
        val s = uiState()
        val bag = s.activeBag()
        val grind = bag?.let {
            runCatching {
                coffee.crema.beans.resolveGrinderSwitch(
                    coffee.crema.core.GrinderSwitchInput(
                        bag = it, grinderId = id, grinders = s.grinders, lastGrinds = lastGrindsForBag(it.id),
                        // Switching onto the grinder whose collar sets the grind leaves it to the collar (§5.3).
                        followedGrinderId = followedGrinderId(),
                    ),
                )
            }.onFailure { e -> appendLog("Grinder switch failed: ${e.message}") }.getOrNull()
        }
        // Nothing saved and no shot with it: the grind stays as it is (the core's pick order).
        // A text grind ("2.1.3") is Brew's grind too: a pick never clears it.
        grind?.let { setGrindDial(it) }
        persistLibrary()
    }

    /**
     * The one Undo of a bag selection's change (review F6): the selection as
     * applied. [relayed] when this remote picked through the hub: the Undo
     * then runs against the hub's state as mirrored here and goes to the hub
     * as ordinary commands, the grinder with [grinderNameBefore], the name of
     * the hub's grinder before the pick (the hub checks it is the same record).
     */
    private data class BagSelectUndo(
        val seq: Long,
        val selection: coffee.crema.core.BagSelection,
        val relayed: Boolean = false,
        val grinderNameBefore: String? = null,
    )

    private var bagSelectUndo: BagSelectUndo? = null
    private var bagSelectSeq = 0L

    /**
     * A bag was selected on Brew (the commit of `SetActiveBean`, here or
     * relayed): the core resolves everything else the pick changes (the
     * linked profile, the starred grinder, its grind) into one change, with
     * the one message and its Undo and any notices, worded by the core
     * (review F6, REVIEW-FINAL-2 SF4). Mid-shot the core leaves the profile
     * out and says so. Replaces the old linked-profile auto-load.
     * [activeBeanIdBefore] is the bag selected before this pick: picking the
     * one already selected changes nothing (FINAL N7), so an unsaved grind on
     * Brew stays. A peer's pick ([relayed]) is applied here and returned, for
     * the peer to show with its own Undo; this device shows nothing.
     */
    fun onBagSelected(beanId: String, activeBeanIdBefore: String?, relayed: Boolean = false): coffee.crema.core.BagSelection? {
        val s = uiState()
        val bag = s.beans.firstOrNull { it.id == beanId } ?: return null
        val linked = bag.linkedProfileId
        val missing = linked != null && s.profiles.none { it.id == linked }
        val resolved = runCatching {
            coffee.crema.beans.resolveBagSelection(
                coffee.crema.core.BagSelectInput(
                    bag = bag,
                    activeProfileId = s.activeProfileId,
                    linkedProfileMissing = missing,
                    linkedProfileName = linked?.let { id -> s.profiles.firstOrNull { it.id == id }?.name },
                    // A pending start or a guided brew holds the profile as a
                    // running shot does (brew-modes §4, REVIEW-532 M1): the
                    // linked profile is skipped, with the core's notice ("Brew
                    // in progress" for a guided brew).
                    shotInProgress = s.shotInProgress || s.shotStarting,
                    brewInProgress = s.guidedBrewHolds(),
                    activeGrinderId = s.activeGrinderId,
                    grind = s.brewGrindView().value,
                    grinders = s.grinders,
                    lastGrinds = lastGrindsForBag(bag.id),
                    activeBeanId = activeBeanIdBefore,
                    // A pick onto the followed grinder: "set the collar to …" (§5.3).
                    followedGrinderId = followedGrinderId(),
                ),
                // The running core, as the change is applied: an armed recipe
                // may keep its own profile (#1307).
                bridge::resolveBagSelectionJson,
            )
        }.getOrElse {
            appendLog("Bag selection failed: ${it.message}")
            return null
        }
        if (resolved.changed) applySelectionChange(resolved.change)
        // The bag's grinder settings go to the core, which sends them only
        // when it may (grind-by-weight GW3, the Off switch included).
        resolved.grinderApply?.let { applyGrinderSettings(it) }
        val worded = resolved.changed || !resolved.notices.isNullOrEmpty()
        if (relayed) return resolved.takeIf { worded }
        showBagSelection(resolved, relayed = false, grinderNameBefore = null)
        return null
    }

    /**
     * This remote's bag pick, as the hub answered it (F6): the core's message
     * with this device's own Undo, and its notices. [grinderNameBefore] is
     * the hub's grinder's name before the pick, for the Undo's grinder pick.
     */
    fun showRelayedBagSelection(selection: coffee.crema.core.BagSelection, grinderNameBefore: String?) =
        showBagSelection(selection, relayed = true, grinderNameBefore = grinderNameBefore)

    /** Show [selection]'s notices and its message with one Undo, verbatim as the core words them. */
    private fun showBagSelection(selection: coffee.crema.core.BagSelection, relayed: Boolean, grinderNameBefore: String?) {
        selection.notices.orEmpty().forEach { notify(it.text) }
        val message = selection.message?.takeIf { selection.changed && it.isNotBlank() } ?: return
        appendLog(message)
        val seq = ++bagSelectSeq
        bagSelectUndo = BagSelectUndo(seq, selection, relayed, grinderNameBefore)
        updateUi { it.copy(bagSelectUndo = UndoNotice(message, seq)) }
    }

    /** Apply [change]'s parts: the profile (none clears it), the grinder pointer, Brew's grind. */
    private fun applySelectionChange(change: coffee.crema.core.SelectionChange) {
        change.profileId?.let { to ->
            val id = to.value
            if (id != null) {
                setActiveProfile(id)
            } else {
                updateUi { it.withActiveProfileId(null) }
                onProfileCleared()
            }
        }
        change.grinderId?.let { to ->
            editRows({ it }, { it.copy(activeGrinderId = to.value) })
            persistLibrary()
            pushConfig()
        }
        change.grind?.let { to -> setGrindDial(to.value) }
    }

    /** Save Brew's grind to the bag alone: the ready card's grind line (#662). */
    fun saveBrewGrindOnly() {
        scope.launch { quickSave(grindOnly = true) }
    }

    /** Undo the bag selection [seq] (core `bag_selection_undo`, REVIEW-CORE H4):
     *  each part goes back only while it's still what the selection set, so a
     *  change made since stands; mid-shot the profile stays (no upload). A
     *  remote's Undo of its relayed pick reads the hub's state as mirrored
     *  here and sends what goes back to the hub ([relaySelectionUndo]). */
    fun undoBagSelection(seq: Long) {
        val u = bagSelectUndo?.takeIf { it.seq == seq } ?: return
        bagSelectUndo = null
        updateUi { st -> if (st.bagSelectUndo?.seq == seq) st.copy(bagSelectUndo = null) else st }
        val s = if (u.relayed) effectiveState() else uiState()
        val now = coffee.crema.core.SelectionState(
            profileId = s.activeProfileId,
            grinderId = s.activeGrinderId,
            grind = s.qcGrind,
            // A guided brew holds the profile as a shot does (no upload mid-brew).
            shotInProgress = s.shotInProgress || s.guidedBrewHolds(),
        )
        val still = runCatching { coffee.crema.beans.bagSelectionUndo(u.selection, now) }.getOrElse {
            appendLog("Bag selection undo failed: ${it.message}")
            return
        }
        if (!u.relayed) return applySelectionChange(still)
        relaySelectionUndo(still, u.grinderNameBefore)
        // "No profile" and "no grind" don't relay: say what stays (#50).
        relayedUndoLeftover(still, uiState().remoteHubLabel())?.let(notify)
    }

    /** The bag selection [seq]'s message went without Undo. */
    fun consumeBagSelectUndo(seq: Long) {
        if (bagSelectUndo?.seq == seq) bagSelectUndo = null
        updateUi { st -> if (st.bagSelectUndo?.seq == seq) st.copy(bagSelectUndo = null) else st }
    }

    /**
     * Auto-save (#488, review F8): after a kept shot recorded on this device,
     * with "Save each shot's grind to its bag" on, its grind is saved for its
     * bag and grinder as Brew's Save would. A remote's mirror copy never
     * saves. A message only when the saved value changed. A shot written late
     * leaves a grind saved after it finished alone.
     */
    private fun autoSaveGrind(shot: coffee.crema.history.ShotMeta, now: Long = System.currentTimeMillis()) {
        val s = uiState()
        if (s.grindAutoSave != true) return
        val beanId = shot.bean?.beanId ?: return
        val slot = beanId to (shot.grinderId?.takeIf { it.isNotBlank() } ?: coffee.crema.beans.NO_GRINDER_ID)
        if ((grindSavedAt[slot] ?: 0) > shot.completedAtMs) return
        var saved: coffee.crema.core.GrindSave? = null
        editBeans { rows ->
            rows.mapped { b ->
                if (b.id != beanId) return@mapped b
                val out = runCatching {
                    coffee.crema.beans.autoSaveShotGrind(
                        coffee.crema.core.AutoSaveInput(
                            enabled = true,
                            recordedHere = s.mirror == null,
                            shotBeanId = beanId,
                            shotGrinderId = shot.grinderId,
                            shotGrinderName = shot.grinderModel,
                            shotGrind = shot.grindSetting?.takeIf { it.isNotBlank() },
                            bag = b,
                        ),
                        now,
                    )
                }.onFailure { appendLog("Auto-save of the grind failed: ${it.message}") }.getOrNull()
                saved = out
                out?.bean ?: b
            }
        }
        val out = saved ?: return
        // As of the shot, so the next one that waited still saves its own.
        grindSavedAt[slot] = shot.completedAtMs
        if (!out.changed) return
        persistLibrary()
        val grind = shot.grindSetting?.takeIf { it.isNotBlank() } ?: return
        val scale = s.grinders.firstOrNull { it.id == shot.grinderId }?.scale
        notify("Grind ${coffee.crema.beans.formatGrind(grind, scale)} saved to ${listOfNotNull(out.bean.name, shot.grinderModel).joinToString(" · ")}")
    }

    /**
     * Remove a bean bag; deleting the active one clears the selection (Brew
     * shows "No bag", review 2026-11-21 F5). [alsoOnVisualizer] then deletes
     * its Visualizer copy (best-effort; the id is captured before the local
     * row goes). Persisted.
     *
     * A bag that is on Visualizer leaves a tombstone, in either scope: the row
     * stays, hidden, with `deletedAt` set and no photo, so the next pull
     * doesn't add it back (#488 review S5). So does one whose first upload is
     * still running ([coffee.crema.visualizer.BagFirstUploads], #41): the
     * core's pull matches the remote it creates to the tombstone. Any other
     * bag is removed outright.
     */
    fun deleteBean(id: String, alsoOnVisualizer: Boolean = false) {
        val doomed = uiState().beans.firstOrNull { it.id == id } ?: return
        // The editor's own Delete (or the list's): not "deleted elsewhere".
        deletedHere = id
        val wasActive = uiState().activeBeanId == id
        val now = System.currentTimeMillis()
        editRows(
            { rows ->
                rows.copy(
                    beans = rows.beans.with(
                        rows.beans.mapNotNull { b ->
                            when {
                                b.id != id -> b
                                // On Visualizer, or on its way there: a first upload still
                                // running may yet create it (#41).
                                b.deletedAt == null && (!b.visualizerId.isNullOrEmpty() || coffee.crema.visualizer.BagFirstUploads.running(b.id)) ->
                                    coffee.crema.beans.beanTombstone(b, now)
                                b.deletedAt != null -> b
                                else -> null
                            }
                        },
                    ),
                )
            },
            { if (wasActive) it.copy(activeBeanId = null) else it },
        )
        // Drop the bag's photo too, so a deleted bean leaves no orphan blob.
        scope.launch(Dispatchers.IO) { BeanImageStore.delete(app, id) }
        persistLibrary()
        if (alsoOnVisualizer) doomed.visualizerId?.let { visualizer.deleteRemote(listOf(it), label = doomed.name) }
    }

    /**
     * Change the bean library from a Visualizer bean sync: the run applies each
     * row to the current list as it goes, so an edit made during it stands. The
     * run persists through [persistLibrary] when it ends.
     */
    fun editBeanLibrary(edit: (BeanLibrary) -> BeanLibrary) {
        editRows(
            { rows ->
                val next = edit(BeanLibrary(rows.beans, rows.roasters, null))
                rows.copy(beans = rows.beans.with(next.beans), roasters = rows.roasters.with(next.roasters))
            },
            { it },
        )
    }

    /**
     * Duplicate a bag into a fresh row via the core copy
     * ([coffee.crema.beans.duplicateBean]: new id, "name (copy)", no remote
     * links). Persisted.
     */
    fun duplicateBean(id: String) {
        val base = uiState().beans.firstOrNull { it.id == id } ?: return
        val copy = coffee.crema.beans.duplicateBean(base, System.currentTimeMillis())
        editBeans { rows -> rows.with(rows + copy) }
        persistLibrary()
    }

    /**
     * Freeze a bag through the core rule ([coffee.crema.beans.setBeanFrozen]):
     * stamps `frozenOn` today, or carries an earlier freeze. Persisted.
     */
    fun freezeBean(id: String) = mutateBean(id) { coffee.crema.beans.setBeanFrozen(it, true, System.currentTimeMillis()) }

    /**
     * Defrost a bag through the core rule ([coffee.crema.beans.setBeanFrozen]):
     * records `defrostedOn` and KEEPS `frozenOn`, so the frozen span stays off
     * the off-roast count ("currently frozen" is `frozenOn != null && defrostedOn == null`).
     */
    fun defrostBean(id: String) = mutateBean(id) { coffee.crema.beans.setBeanFrozen(it, false, System.currentTimeMillis()) }

    /** Archive a bag — stamps `archivedAt`. Persisted. */
    fun archiveBean(id: String) = mutateBean(id) { it.copy(archivedAt = System.currentTimeMillis()) }

    /** Unarchive a bag — clears `archivedAt`. Persisted. */
    fun unarchiveBean(id: String) = mutateBean(id) { it.copy(archivedAt = null) }

    /** Toggle the brew-page favourite star. Persisted. */
    fun toggleBeanFavourite(id: String) = mutateBean(id) { it.copy(favourite = !(it.favourite ?: false)) }

    /** Map a single bean through [transform], stamp `updatedAt`, persist. */
    internal fun mutateBean(id: String, transform: (Bean) -> Bean) {
        val now = System.currentTimeMillis()
        editBeans { rows -> rows.mapped { if (it.id == id) transform(it).copy(updatedAt = now) else it } }
        persistLibrary()
    }

    // ── Roaster directory ───────────────────────────────────────────────────

    /**
     * Select the roaster the pushed `roaster-edit` route edits (phone form
     * factor; the tablet edits roasters in an inline dialog). Null = a new
     * roaster draft.
     */
    fun startEditRoaster(id: String?) {
        updateUi { it.copy(editingRoasterId = id) }
    }

    /** Add a roaster to the directory. Persisted. */
    /** Duplicate a roaster through the core copy ([coffee.crema.beans.duplicateRoaster], #635). Persisted. */
    fun duplicateRoaster(id: String) {
        val live = uiState().roasters.filter { it.deletedAt == null }
        val base = live.firstOrNull { it.id == id } ?: return
        val copy = runCatching { coffee.crema.beans.duplicateRoaster(base, live.map { it.name }, System.currentTimeMillis()) }
            .getOrElse { appendLog("Duplicate roaster failed: ${it.message}"); return }
        editRoasters { rows -> rows.with(rows + copy) }
        persistLibrary()
        notify("Added \"${copy.name}\"")
    }

    fun addRoaster(name: String, website: String?, city: String?, country: String?, notes: String, catalogueRoasterId: String? = null) {
        if (name.isBlank()) return
        val now = System.currentTimeMillis()
        val r = newRoaster(name.trim(), now).copy(
            website = website?.takeIf { it.isNotBlank() },
            city = city?.takeIf { it.isNotBlank() },
            country = country?.takeIf { it.isNotBlank() },
            notes = notes,
            catalogueRoasterId = catalogueRoasterId?.takeIf { it.isNotBlank() },
        )
        editRoasters { rows -> rows.with(rows + r) }
        persistLibrary()
    }

    /**
     * Update a roaster's editable fields. Persisted. [catalogueRoasterId] is the
     * Visualizer catalogue link the editor holds (set by a catalogue pick,
     * cleared by unlink); the duplicate-of pointer is never touched.
     */
    fun updateRoaster(
        id: String,
        name: String,
        website: String?,
        city: String?,
        country: String?,
        notes: String,
        catalogueRoasterId: String?,
    ) {
        if (name.isBlank()) return
        val now = System.currentTimeMillis()
        editRoasters { rows ->
            rows.mapped {
                // A tombstone stays as the delete left it (#488 review SF1).
                if (it.id == id && it.deletedAt == null) it.copy(
                    name = name.trim(),
                    website = website?.takeIf { w -> w.isNotBlank() },
                    city = city?.takeIf { c -> c.isNotBlank() },
                    country = country?.takeIf { c -> c.isNotBlank() },
                    notes = notes,
                    catalogueRoasterId = catalogueRoasterId?.takeIf { c -> c.isNotBlank() },
                    updatedAt = now,
                ) else it
            }
        }
        persistLibrary()
    }

    /**
     * Delete a roaster (web `RoasterDeleteSplit`): [cascade] = false detaches its
     * bags (roaster cleared), true deletes them too. The core's
     * `plan_roaster_delete` decides which bags go and the Visualizer ids;
     * [alsoOnVisualizer] then deletes those remote copies (bags first, then the
     * roaster). A roaster on Visualizer stays as a tombstone, and "this device
     * only" ([alsoOnVisualizer] off) leaves its bags filed under it, so the next
     * pull doesn't add it back and Visualizer's bags keep their roaster (#488
     * review SF1). Persisted.
     */
    fun deleteRoaster(id: String, alsoOnVisualizer: Boolean = false, cascade: Boolean = false) {
        val s = uiState()
        val plan = runCatching {
            coffee.crema.beans.planRoasterDelete(
                json, s.roasters.withTombstones(), s.beans.withTombstones(), id, cascade, s.activeBeanId,
                localOnly = !alsoOnVisualizer,
            )
        }.getOrNull() ?: return
        val name = s.roasters.firstOrNull { it.id == id }?.name.orEmpty()
        val now = System.currentTimeMillis()
        var after = BeanLibrary()
        editRows(
            { rows ->
                after = coffee.crema.beans.applyRoasterDelete(BeanLibrary(rows.beans, rows.roasters, s.activeBeanId), plan, now)
                rows.copy(roasters = rows.roasters.with(after.roasters), beans = rows.beans.with(after.beans))
            },
            // The pointer as the core plans it (REVIEW-CORE M3): cleared when the
            // cascade deletes the active bag (F5, Brew shows "No bag"); no other bag
            // is made active. One picked since the plan stands unless it went too.
            { st ->
                st.copy(
                    activeBeanId = if (st.activeBeanId == s.activeBeanId) plan.activeBeanIdAfter
                    else st.activeBeanId?.takeUnless { it in plan.deletedBeanIds },
                )
            },
        )
        // Cascaded bags leave no orphan photos.
        if (plan.deletedBeanIds.isNotEmpty()) {
            scope.launch(Dispatchers.IO) { plan.deletedBeanIds.forEach { BeanImageStore.delete(app, it) } }
        }
        persistLibrary()
        if (alsoOnVisualizer) visualizer.deleteRemote(plan.remoteBeanIds, plan.remoteRoasterId, label = name)
    }

    /**
     * Merge roaster [dupeId] into [canonicalId] (web Roasters tab): the core's
     * `plan_roaster_merge` lists the dupe's bags, which move to the canonical
     * roaster; the dupe is kept but tagged (`canonicalRoasterId`), so it hides
     * from the directory and can be un-merged. The moved bags are stamped, so
     * the next Visualizer sync PATCHes their new roaster. Persisted.
     */
    fun mergeRoaster(canonicalId: String, dupeId: String) {
        val s = uiState()
        val plan = runCatching {
            coffee.crema.beans.planRoasterMerge(json, s.roasters, s.beans, canonicalId, dupeId)
        }.getOrNull() ?: return
        val moving = plan.beanIds.toSet()
        val now = System.currentTimeMillis()
        editRows(
            { rows ->
                rows.copy(
                    beans = rows.beans.mapped { if (it.id in moving) it.copy(roasterId = plan.canonicalId, updatedAt = now) else it },
                    roasters = rows.roasters.mapped { if (it.id == plan.dupeId) it.copy(canonicalRoasterId = plan.canonicalId, updatedAt = now) else it },
                )
            },
            { it },
        )
        persistLibrary()
        val names = s.roasters.associate { it.id to it.name }
        notify("Merged “${names[dupeId]}” into “${names[canonicalId]}” — ${moving.size} bag(s) moved")
    }

    /** Un-merge a tagged duplicate: clear its duplicate-of pointer (its bags stay where they are). Persisted. */
    fun unmergeRoaster(id: String) {
        val now = System.currentTimeMillis()
        editRoasters { rows -> rows.mapped { if (it.id == id && it.deletedAt == null) it.copy(canonicalRoasterId = null, updatedAt = now) else it } }
        persistLibrary()
    }

    /** Open a roaster's website in the browser (best-effort; prepends https:// if bare). */
    fun visitRoasterWebsite(url: String?) {
        val u = url?.takeIf { it.isNotBlank() } ?: return
        val full = if (u.startsWith("http", ignoreCase = true)) u else "https://$u"
        val intent = Intent(Intent.ACTION_VIEW, android.net.Uri.parse(full)).apply { addFlags(Intent.FLAG_ACTIVITY_NEW_TASK) }
        runCatching { app.startActivity(intent) }.onFailure { appendLog("Visit failed: ${it.message}") }
    }

    // ── Shot history ──────────────────────────────────────────────────────────

    /** The grinder record whose collar sets Brew's grind now (follow mode), or null. */
    private fun followedGrinderId(): String? = runCatching { bridge.followedGrinderId() }.getOrNull()

    /** What Brew has selected in [s], the effective state ([shotSelections]). */
    fun shotSelectionsOf(s: MainUiState): ShotSelections = shotSelections(s)

    /** Hand [selections] to the core for the next shot's start. */
    fun pushShotSelections(selections: ShotSelections) {
        runCatching { bridge.setShotSelections(json.encodeToString(ShotSelections.serializer(), selections)) }
            .onFailure { appendLog("Shot selections not handed to the core: ${it.message}") }
    }

    /**
     * Capture a completed shot into the log (newest first, capped) and persist.
     * The bag, profile, grinder and grind are those the core froze at the
     * shot's start ([shotSelectionsOf]); what the completion does besides the
     * row is the core's [shotEffects].
     */
    fun captureCompletedShot(
        durationMs: Long,
        yieldG: Float?,
        peakPressure: Float?,
        peakTemp: Float?,
        now: Long = System.currentTimeMillis(),
        shotId: String = newShotId(),
        disposition: ShotDisposition = ShotDisposition.Record,
        peakWeightG: Float? = null,
        sampleCount: UInt,
        recipeCapture: UInt? = null,
        /** What the shot was as it started (#860): null when this device didn't see it start. */
        atStart: ShotStartClaim? = null,
    ) {
        // What the completion does is the core's rule (REVIEW-CORE M4): only
        // the device that records the shot acts on it. A remote's mirror copy
        // of the hub's shot (02 F2: it still records the shot it watched) never
        // debits its own copy of the hub's bag, uploads or auto-saves; a replay
        // touches nothing real but still uploads.
        val s = effectiveState()
        // A remote's copy of the hub's shot, as it was when the shot started:
        // a link that went or came back meanwhile changes neither (#860).
        val mirrored = atStart?.mirrorCopy ?: (s.mirror != null)
        // Explicit synthetic route only: native allocated identity and exact
        // physical handoff replace the legacy assembly/debit, never both.
        // The event's own native identity decides: it names the handoff this
        // completion queued (attributed or unowned), and its context is kept
        // for that identity alone, whatever the FIFO head is right now and
        // whatever order outputs arrive in. While the route holds the core's
        // local capture, every recordable completion has one, claimless ones
        // too, so none waits in the core's one-shot ordinary slot. No
        // identity: nothing recordable was queued (a cleaning run, no
        // telemetry, or no route), and the ordinary take below applies.
        if (recipeCapture != null && recipeRouteOpen && !mirrored && !s.multiDevice.replayPrimary) {
            val ctx = ShotCaptureContext(completedAt = now, id = shotId, barista = s.baristaName.trim().ifEmpty { null },
                machine = liveMachine(), replay = false, mirrorCopy = false)
            val fallback = s.profiles.firstOrNull { it.id == s.activeProfileId }?.dose
            val facts = RecipeCompletionFacts(durationMs, yieldG, peakPressure, peakTemp, peakWeightG, disposition)
            queueRecipeCompletion(recipeCapture, RecipePhysicalContext(ctx, fallback, facts))
            return
        }
        val facts = ShotEffectsInput(disposition, recordedHere = !mirrored, replay = s.multiDevice.replayPrimary)
        val effects = shotEffects(facts.disposition, facts.recordedHere, facts.replay)
        // SkipCleaning: machine maintenance runs in the DE1's Espresso state, so a
        // cleaning/backflush profile would be recorded as a shot — skip the
        // capture entirely (no history row, no Visualizer, no bean debit;
        // nothing was ground). Decenza #1325 (maincontroller.cpp:1841-1853).
        // Descale/calibrate run in their own machine states, never here.
        if (!effects.record && !effects.offerUndo) {
            // Take the core's pending shot anyway, so it never outlives its
            // completion (web takes it whatever the disposition too). Nothing
            // was ground for it: the grind before it goes back (review #554 S2).
            runCatching {
                val taken = bridge.takeStoredShot(json.encodeToString(ShotCaptureContext.serializer(), ShotCaptureContext(completedAt = now, replay = s.multiDevice.replayPrimary)))
                ((json.parseToJsonElement(taken) as? JsonObject)?.get("id") as? JsonPrimitive)
                    ?.takeIf { it.isString }?.content?.let { bridge.releaseShotGrind(it) }
            }
            appendLog("Cleaning run finished — not recorded as a shot")
            return
        }
        // The core assembles the shot (F10, the rule set web uses too): its own
        // record (the full series with frames and scale overlays), the profile
        // the DE1 held and its dose / yield / brew temp / pre-infusion, the stop
        // reason and switches. The bag, profile, grinder and grind are the ones
        // it froze at its own shot start, the app's or the group head's, from
        // [shotSelectionsOf] (REVIEW-CORE H3). The shell hands in only what the
        // core can't know.
        val ctx = ShotCaptureContext(
            completedAt = now,
            id = shotId,
            // The Settings default barista (dye2 audit #1), editable later.
            barista = s.baristaName.trim().ifEmpty { null },
            // The DE1 this ran on — frozen here so a later Decent upload (#84)
            // carries the serial the server verifies.
            machine = liveMachine(),
            // A replay's row carries the replay mark (#488 batch 6).
            replay = s.multiDevice.replayPrimary,
            // A remote's copy of the hub's shot carries the mirror-copy mark
            // (#488 follow-up 51): a History move of it then moves nothing.
            mirrorCopy = mirrored,
            // And the hub's run and step it was pulled for (#860).
            mirrorRun = atStart?.run?.takeIf { mirrored },
        )
        assembling()
        val assembled = runCatching {
            bridge.takeStoredShot(json.encodeToString(ShotCaptureContext.serializer(), ctx))
        }.onFailure { appendLog("Shot assembly failed: ${it.message}") }.getOrNull()
        recordAssembledShot(assembled, s, facts, effects, durationMs, yieldG, peakPressure, peakTemp, peakWeightG)
        // A shot of a run the hub has closed already: its record gets the link.
        if (ctx.mirrorRun != null) s.mirror?.snapshot?.lastRun?.let { last -> scope.launch { keepMirrorRun(last) } }
    }

    private val mirrorRunLock = kotlinx.coroutines.sync.Mutex()

    /**
     * Keep this remote's copy of the hub's closed run [last] (#860, §7.1):
     * the core's `mirror_run_record` over the copies of its shots here, and
     * the copy stored already. Only once one of its shots is here: a run this
     * device was away for gets no row. Nothing is written when the stored
     * copy says it all, as after every reconnect.
     */
    suspend fun keepMirrorRun(last: JsonElement) = mirrorRunLock.withLock {
        val hubId = ((last as? JsonObject)?.get("id") as? JsonPrimitive)?.takeIf { it.isString }?.content ?: return@withLock
        // The copy's id, as the core's `mirror_run_id` makes it: the shots here name it.
        val id = "mirror:$hubId"
        val shots = historyRows()
            .mapNotNull { row -> (row.run as? JsonObject)?.let { row to it } }
            .filter { (_, run) -> (run["runId"] as? JsonPrimitive)?.content == id }
            .sortedBy { (row, _) -> row.completedAtMs }
            .map { (row, run) -> buildJsonObject { put("stepId", run["stepId"] ?: JsonPrimitive("")); put("shotId", row.id) } }
        if (shots.isEmpty()) return@withLock
        val stored = historyStore.runJson(id)
        val input = buildJsonObject {
            put("lastRun", last)
            put("shots", JsonArray(shots))
            put("seenAtMs", System.currentTimeMillis())
            if (stored != null) put("stored", json.parseToJsonElement(stored))
        }
        val record = runCatching { coffee.crema.core.recipeCall("mirror_run_record", input.toString()) }
            .onFailure { appendLog("Mirror run failed: ${it.message}") }.getOrNull() ?: return@withLock
        if (json.parseToJsonElement(record) == JsonNull) return@withLock
        if (!historyStore.putRun(record)) appendLog("Mirror run $id wasn't written")
    }

    /** Record a shot the core assembled ([captureCompletedShot]'s ordinary
     * take): row, debit and the kept-shot effects. */
    private fun recordAssembledShot(
        assembled: String?,
        s: MainUiState,
        facts: ShotEffectsInput,
        effects: coffee.crema.core.ShotEffects,
        durationMs: Long,
        yieldG: Float?,
        peakPressure: Float?,
        peakTemp: Float?,
        peakWeightG: Float?,
    ) {
        val core = assembled?.let { json.parseToJsonElement(it) as? JsonObject }
        // No telemetry at all (or the core refused): nothing to record.
        val captured = core?.let { storedShotFromBackupJson(it, json) }?.let { c ->
            c.copy(
                // The core's running peaks from the event, as before.
                peakPressure = peakPressure,
                peakTemp = peakTemp,
                peakWeightG = peakWeightG,
                // The shot's tags are its bag's at the start: a copy, so a later
                // edit to the bag's tags doesn't rewrite history.
                tags = c.bean?.tags.orEmpty(),
            )
        }
        if (captured == null) {
            appendLog("Shot had no telemetry — not recorded")
            return
        }
        // Burn this shot's dose down from the bag it recorded (its frozen
        // `bean.beanId`), and record what it took on the row. The dose the core
        // recorded — the Quick Controls dial when the DE1 ran the dialled
        // profile (review §2.3-6) — else the recorded profile's. A row with a
        // bag this device didn't debit (a remote's mirror copy, a replay)
        // records 0, never null (core `shot_debit`, review MF1).
        val dose = captured.doseG ?: captured.profileId?.let { id ->
            (s.mirroredProfile?.takeIf { it.id == id } ?: s.profiles.firstOrNull { it.id == id })?.dose
        }
        // On history.db the row takes as it lands, and an aborted pull, with
        // no row until its Undo, takes by itself (X70).
        val bagId = captured.bean?.beanId?.takeIf { it.isNotBlank() }
        val takes = historyStore.holdsBags
        val charged = if (takes) {
            captured.copy(
                bagDebitG = 0f.takeIf { bagId != null && !effects.debit },
                debitNow = coffee.crema.history.DebitNow(coffee.crema.history.DebitNow.NEW, dose).takeIf { bagId != null && effects.debit },
            )
        } else {
            captured.copy(bagDebitG = debitShot(bagId, dose, effects.debit))
        }
        if (effects.offerUndo) charged.debitNow?.let {
            historyStore.oweDebit(coffee.crema.history.BagDebitLine(charged.id, bagId, dose))
            bagWork = scope.launch(start = CoroutineStart.UNDISPATCHED) { historyStore.flush() }
        }
        // The same rule counts the shot for the shower screen and its dose for
        // the grinder's burrs.
        if (effects.debit) onShotGround(captured.grinderId, dose)
        val shot = charged
        // Its webhook (#661), an aborted pull's too: the core's rule says whether this device sends it.
        if (effects.webhook) announceShot(shot, facts, dose, durationMs, yieldG)
        // Aborted-shot auto-discard (Decenza abortedshotclassifier.h:19-25,
        // validated over 882 shots): under 10 s of flow AND under 5 g in the
        // cup is an aborted pull, not a shot — it would only pollute history
        // and Visualizer. The rule lives in the core now; the mechanics stay
        // here: held for an undo toast instead of a modal. The bean debit above
        // still ran (the dose was physically ground), and the SAW model save
        // below still runs (its own gates reject bad samples); the uploads and
        // the auto-save wait for the Undo.
        if (effects.offerUndo) {
            discardedShot = shot to effects
            // An aborted pull isn't the grind's shot: the retry gets it; the
            // Undo below claims it back (review #554 S2).
            runCatching { bridge.releaseShotGrind(shot.id) }
            updateUi { it.copy(
                // The Last-shot card would point at a shot history doesn't
                // hold — clear it for an aborted pull.
                lastShot = null,
                discardToastMessage = "Aborted shot discarded (${fmt("%.1f", durationMs / 1000f)} s)",
            ) }
            appendLog("Shot discarded as aborted (<10 s, <5 g)")
        } else {
            val cut = CapCut()
            // The row goes on screen; its curve, profile and brew series wait for the save (#310 P4a).
            val row = staged(shot)
            addMade(row, cut)
            // Its capture's context line reads the shot as the core assembled it (#872).
            captureShot = assembled?.let { shot.id to it }
            // Its capture waits for this save attempt (#645, review-759). Asked for here, not
            // once Main gets to it: a session that ends first would lose the shot and its debit.
            keptSave = scope.launch(start = CoroutineStart.UNDISPATCHED) { persistHistory() }
            cut.say()
            kept(row, effects)
            if (s.mirror == null && !s.multiDevice.replayPrimary) onShotKept(shot)
        }
        // Persist the learned SAW drip model — a weight-stopped shot just
        // added a training sample in the core.
        scope.launch { persistSawModel() }
        // And the flow-calibration ledger (#673): `takeStoredShot` above just
        // appended the shot's row.
        scope.launch { persistFlowCalibration() }
    }

    /** The shots' replayable captures (#645). */
    private val shotCaptures = coffee.crema.capture.ShotCaptureStore(app)

    /** The last kept shot's history save: its capture is written after it. */
    private var keptSave: kotlinx.coroutines.Job? = null

    /**
     * Keep the shot [id]'s replayable capture [jsonl] (the core's slice for
     * the shot's span, #645), on both shells: once the row's save attempt has
     * finished, whatever its result (a failed save keeps the row in memory or
     * the journal), or, for a shot the recipe route queued, once it has
     * written it. Only while the history still holds the shot: a delete or
     * Erase all queued ahead of this write takes the row out of memory first,
     * so the write is skipped rather than leaving a file behind (#885).
     * Nothing when "Captures kept" is Off, for a replay, or on a remote. Then
     * the captures past the limit go, pinned shots spared.
     */
    fun saveShotCapture(id: String, jsonl: String, atStart: coffee.crema.core.ShotStartContext? = null, toMs: Long? = null) {
        val s = uiState()
        val recorded = captureShot?.takeIf { it.first == id }?.second
        captureShot = null
        val queued = queuedLanding?.takeIf { it.first == id }?.second
        queuedLanding = null
        if (jsonl.isBlank() || s.bleSessionsKeep == coffee.crema.ble.BleSessionRecorder.SESSIONS_OFF || s.multiDevice.replayPrimary || s.mirror != null) return
        val save = keptSave
        scope.launch {
            // The route writes the shot afterwards, under the core's id.
            val landed = queued?.await()
            if (landed == null) save?.join()
            val row = landed?.id ?: id
            if (findShot(row) == null) return@launch
            // The shot-context line after the core's prelude (#872): the line web
            // writes too, so a replay restores the shot's selections on both.
            val shotJson = landed?.shotJson ?: recorded
            val line = if (shotJson != null && toMs != null) captureContextLine(shotJson, atStart, toMs) else null
            val full = if (line == null) jsonl else jsonl.trimEnd('\n') + "\n" + line + "\n"
            withContext(Dispatchers.IO) {
                runCatching { shotCaptures.write(row, full) }.onFailure { appendLog("Couldn't keep the shot's capture: ${it.message}") }
            }
            pruneShotCaptures()
        }
    }

    /** The shot this device just recorded, as the core assembled it, for its
     *  capture's context line ([saveShotCapture]): id and stored-shot JSON. */
    private var captureShot: Pair<String, String>? = null

    /** The core's `shot_capture_context` line for [shotJson], or null. */
    private fun captureContextLine(shotJson: String, atStart: coffee.crema.core.ShotStartContext?, toMs: Long): String? = runCatching {
        val input = buildJsonObject {
            put("shot", json.parseToJsonElement(shotJson))
            put("atStart", json.encodeToJsonElement(coffee.crema.core.ShotStartContext.serializer(), atStart ?: coffee.crema.core.ShotStartContext()))
            put("tMs", JsonPrimitive(toMs.coerceAtLeast(0L)))
        }
        coffee.crema.core.shotCaptureContextJson(input.toString()).takeIf { it != "null" }
    }.onFailure { appendLog("Capture context line failed: ${it.message}") }.getOrNull()

    /**
     * Drop the captures past "Captures kept" (the core's `captures_to_drop`,
     * review-759): only over shots that have a capture, pinned ones spared,
     * and only ids the history names, never an orphan. Not until the history
     * has loaded healthy, and checked again just before the delete.
     */
    suspend fun pruneShotCaptures(core: (String) -> String = { coffee.crema.core.capturesToDropJson(it) }) {
        fun ready() = rowsReady && historySettled
        if (!ready()) return
        val keep = uiState().bleSessionsKeep
        if (keep == coffee.crema.ble.BleSessionRecorder.SESSIONS_ALL) return
        val ids = withContext(Dispatchers.IO) { shotCaptures.ids() }
        if (ids.isEmpty()) return
        val rows = historyRows().filter { it.id in ids }
        val shots = kotlinx.serialization.json.buildJsonArray {
            for (r in rows) add(kotlinx.serialization.json.buildJsonObject {
                put("id", kotlinx.serialization.json.JsonPrimitive(r.id))
                put("completedAtMs", kotlinx.serialization.json.JsonPrimitive(r.completedAtMs))
                put("pinned", kotlinx.serialization.json.JsonPrimitive(r.pinned))
            })
        }
        val keepJson = if (keep <= 0) """{"kind":"Off"}""" else """{"kind":"Newest","details":{"count":$keep}}"""
        val drop = runCatching {
            json.decodeFromString(ListSerializer(String.serializer()), core("""{"shots":$shots,"keep":$keepJson}"""))
        }.getOrElse { appendLog("Capture retention failed: ${it.message}"); return }
        if (drop.isEmpty() || !ready()) return
        withContext(Dispatchers.IO) { shotCaptures.delete(drop) }
    }

    /** Whether the shot [id] has a replayable capture (#645). */
    fun hasShotCapture(id: String): Boolean = shotCaptures.has(id)

    /** The shot [id]'s replayable capture with the name web gives it
     *  (`<shot stamp>.jsonl`), or null when it has none. */
    suspend fun shotCaptureFile(id: String): Pair<String, String>? {
        val row = historyRows().firstOrNull { it.id == id } ?: return null
        val text = withContext(Dispatchers.IO) { shotCaptures.read(id) } ?: return null
        return captureEntryName(row.completedAtMs) to text
    }

    /**
     * Whether "Replayable captures (.zip)" has anything to save: some live shot
     * has a capture. When none does, it says so and the picker never opens.
     */
    suspend fun hasShotCaptures(): Boolean {
        val rows = historyRows()
        val have = withContext(Dispatchers.IO) { shotCaptures.ids() }
        val n = rows.count { it.id in have }
        if (n == 0) notify("No replayable captures found: ${rows.size} shot(s) have no raw bytes. Use Community v2 for those.")
        return n > 0
    }

    /**
     * Every live shot's capture, zipped straight into the picked [uri] (#885:
     * the picker opens first, and each capture is read as it is written, so
     * nothing waits in memory across the picker). Web's layout:
     * `<shot stamp>.jsonl` per captured shot, the rest skipped; two shots in
     * one second get `-2`, `-3` … so none drops out (review-759).
     */
    fun exportShotCaptures(uri: Uri) {
        scope.launch {
            val rows = historyRows()
            val result = withContext(Dispatchers.IO) {
                runCatching {
                    val have = shotCaptures.ids()
                    val names = HashSet<String>()
                    var included = 0
                    val entries = rows.asSequence().filter { it.id in have }.mapNotNull { row ->
                        shotCaptures.read(row.id)?.let { text ->
                            included++
                            uniqueName(captureEntryName(row.completedAtMs), names) to text.toByteArray(Charsets.UTF_8)
                        }
                    }.asIterable()
                    val out = app.contentResolver.openOutputStream(uri) ?: error("no output stream")
                    // Through the shell's one zip writer (#613).
                    out.use { coffee.crema.persist.writeZip(it, entries) }
                    included
                }
            }
            notify(
                result.fold(
                    { n -> "Exported $n replayable shot(s)" + if (rows.size > n) "; skipped ${rows.size - n} without raw bytes" else "" },
                    { "Export failed — couldn't write" },
                ),
            )
        }
    }

    /** A kept shot's [row]: offered to the armed upload destinations and its
     *  grind auto-saved to its bag (#488), as [effects] say. */
    private fun kept(row: ShotRow, effects: ShotEffects) {
        // Auto-upload to every armed destination (Visualizer, Decent), one
        // notice for the batch; each reads the shot whole, from the stage.
        if (effects.upload) {
            offeredForUpload(row)
            autoUploadShot(row)
        }
        if (effects.autoSave) autoSaveGrind(row)
    }

    /**
     * A shot's debit on its bag [bagId] (core `shot_debit`, review MF1), read
     * from what the bag holds now: the bag is persisted, and its `updatedAt`
     * touched, only on a real debit, and a debit that empties it asks what to
     * do. Returns the row's `bagDebit`: the grams taken, 0 for a bag that
     * wasn't debited ([debit] false, empty, or not held here), null only when
     * the row has no bag.
     */
    private fun debitShot(bagId: String?, dose: Float?, debit: Boolean): Float? {
        val id = bagId?.takeIf { it.isNotBlank() } ?: return null
        val now = System.currentTimeMillis()
        var planned: ShotDebit? = null
        var bag: Bean? = null
        editRows({ rows ->
            // A tombstone isn't a bag this device holds.
            val row = rows.beans.firstOrNull { it.id == id && it.deletedAt == null }
            val plan = shotDebit(ShotDebitInput(hasBag = true, bag = row?.weight(), doseG = dose, debit = debit))
            planned = plan
            bag = row
            rows.setting(listOfNotNull(plan.remaining?.let { row?.weightSet(it) }), now)
        }, { it })
        val plan = planned ?: return 0f
        if (plan.remaining != null) persistLibrary()
        if (plan.emptied) bag?.let(::onBagEmptied)
        return plan.bagDebit
    }

    /**
     * A debit just emptied [bean]: ask what to do with it. Not on a remote: its
     * library is its own, the hub asks about the hub's bag, and dropping the
     * active bag here would change the hub's. A passing notice says so instead.
     */
    private fun onBagEmptied(bean: Bean) {
        if (uiState().mirror != null) {
            notify("That was the last of ${bean.name}; bag empty")
            return
        }
        val prompt = BagEmptyPrompt(bean.id, bean.name, unrated = (bean.rating?.toInt() ?: 0) == 0)
        updateUi { it.copy(bagEmptyPrompt = prompt) }
    }

    /**
     * The answer to the bag-empty prompt's first question. [archive] archives
     * the bag; the caller then drops it as the active bag. An unrated bag goes on
     * to the rating question.
     */
    fun answerBagEmpty(archive: Boolean) {
        val prompt = uiState().bagEmptyPrompt ?: return
        if (archive) archiveBean(prompt.beanId)
        updateUi { it.copy(bagEmptyPrompt = if (prompt.unrated) prompt.copy(askingRating = true) else null) }
    }

    /** Close the bag-empty prompt. */
    fun dismissBagEmptyPrompt() {
        updateUi { it.copy(bagEmptyPrompt = null) }
    }

    /** The Log-brew form's payload (issue #10). */
    data class ManualBrewInput(
        val method: String,
        val completedAtMs: Long,
        val beanId: String?,
        val doseG: Float?,
        val waterG: Float?,
        val yieldG: Float?,
        /** The form's grind; null = none, 0 is a grind. */
        val grind: Double?,
        val brewTempC: Float?,
        val durationMs: Long?,
        val rating: Int?,
        val notes: String?,
        val nextPlan: String?,
        /** The custom method's label, snapshotted on the row (`custom:` methods only). */
        val methodLabel: String? = null,
        /** The active grinder the brew is stamped with; null = no grinder. */
        val grinder: coffee.crema.core.Grinder? = null,
    )

    /**
     * Record a Brew Log entry (issue #10) — a manually logged brew, or a
     * finished guided session. The one path that legitimately persists a
     * telemetry-less row. Debits the bag exactly like a live shot
     * (`debitRemaining` → bag-empty prompt) and never touches Visualizer
     * (logged brews are local-only, like `nextPlan`).
     */
    fun addManualBrew(input: ManualBrewInput): StoredShot {
        val s = uiState()
        val bean = input.beanId?.let { id -> s.beans.firstOrNull { it.id == id } }
        val roasterName = bean?.roasterId?.let { rid -> s.roasters.firstOrNull { it.id == rid }?.name }
        // The core's snapshot (REVIEW-FINAL S2, N6): the bag's notes, never
        // its legacy grind and grinder.
        val beanSnapshot = bean?.let { shotBeanSnapshot(it, roasterName) }
        // The grinder and grind, stamped as a shot's are (REVIEW-FINAL S4): the
        // brew counts for its bag's newest grind on that grinder and uploads
        // under it; the grind is text on its scale, 0 kept.
        val stamp = brewLogGrind(input.grinder, input.grind)
        // Burn the dose down from the bag — the whole point of the feature. On history.db the row does as it lands.
        val takes = historyStore.holdsBags
        val bagDebit = if (takes) null else debitShot(bean?.id, input.doseG, debit = true)
        val shot = StoredShot(
            id = coffee.crema.core.newShotId(),
            completedAtMs = input.completedAtMs,
            durationMs = input.durationMs ?: 0L,
            yieldG = input.yieldG,
            doseG = input.doseG,
            bagDebitG = bagDebit,
            debitNow = coffee.crema.history.DebitNow(coffee.crema.history.DebitNow.NEW).takeIf { takes && bean != null },
            grindSetting = stamp.grind,
            grinderId = stamp.grinderId,
            grinderModel = stamp.grinderName,
            profileName = null,
            bean = beanSnapshot,
            rating = input.rating?.coerceIn(1, 5),
            notes = input.notes?.ifBlank { null },
            nextPlan = input.nextPlan?.ifBlank { null },
            brewMethod = input.method,
            brewMethodLabel = input.methodLabel?.ifBlank { null },
            waterG = input.waterG,
            brewTempC = input.brewTempC,
            barista = uiState().baristaName.trim().ifEmpty { null },
            // No machine stamp (issue #10): a logged brew involves no DE1, so
            // machineSerial / Firmware / Model stay null — the #84 record-time
            // stamp belongs to the live-shot path only.
        )
        val cut = CapCut()
        val row = staged(shot)
        addMade(row, cut)
        saveHistory()
        notify("Brew logged")
        cut.say()
        return shot
    }

    /**
     * Re-tag a brew row with a (newly saved) custom method — the "Save 'X' as
     * a method?" offer. Snapshots the label beside the id. Persisted.
     */
    fun retagBrewMethod(id: String, method: String, label: String) {
        historyStore.update(id) { it.copy(brewMethod = method, brewMethodLabel = label) }
        saveHistory()
    }

    /**
     * Edit the user-entered facts of a MANUAL brew row (dose / water /
     * yield / temp / time). Measured (machine / guided) rows are left
     * alone. A dose change re-settles the bag through the same
     * credit/debit pair bean re-attribution uses. A new date moves the row
     * to its place in the list; a future one refuses the whole edit. Logged
     * brews are local-only, so nothing goes to Visualizer.
     */
    fun updateManualBrew(
        id: String,
        doseG: Float? = null,
        waterG: Float? = null,
        yieldG: Float? = null,
        brewTempC: Float? = null,
        durationMs: Long? = null,
        completedAtMs: Long? = null,
        nowMs: Long = System.currentTimeMillis(),
    ) {
        val shot = findShot(id) ?: return
        if (!shot.isManualLog) return
        if (completedAtMs != null && brewDateError(completedAtMs, nowMs) != null) return
        if (doseG != null && bagsHeld()) return
        val edit = editShotAndBags(id, nowMs) { row ->
            row.copy(
                doseG = doseG ?: row.doseG,
                waterG = waterG ?: row.waterG,
                yieldG = yieldG ?: row.yieldG,
                brewTempC = brewTempC ?: row.brewTempC,
                durationMs = durationMs ?: row.durationMs,
                completedAtMs = completedAtMs ?: row.completedAtMs,
            )
        } ?: return
        if (!edit.refused) saveHistory()
    }

    /** What [editShotAndBags] did: [refused] when the bags couldn't move, so the row didn't change; the bag it [emptied]. */
    private class ShotAndBags(val refused: Boolean = false, val emptied: Bean? = null)

    /**
     * Change the shot [id] by [change] and what it took from its bags
     * ([shotBags]), in one step on the row and the bags as they stand (#324):
     * the one path for a new bag or dose on a stored shot. [change] returns
     * null to leave the row. The library is persisted; the history isn't.
     * Null when the store holds no such row.
     */
    private fun editShotAndBags(id: String, nowMs: Long, change: (ShotRow) -> ShotRow?): ShotAndBags? {
        val remote = uiState().mirror != null
        var out = ShotAndBags()
        var moved = false
        historyStore.update(id) { row ->
            out = ShotAndBags()
            moved = false
            val next = change(row) ?: return@update row
            if (row.bean?.beanId == next.bean?.beanId && row.doseG == next.doseG) return@update next
            // On history.db the row moves its bags as it lands (X70). One that hasn't landed is still new;
            // an old mirror copy, told from the row alone as below, moves none, and is marked as the
            // copy it is, so a later edit moves none either, wherever it is made.
            if (historyStore.holdsBags) {
                val copy = next.mirrorCopy || remote && !row.isBrewLog && row.bagDebitG == null && row.debitNow == null
                return@update next.copy(mirrorCopy = copy, debitNow = historyStore.debitOfEdit(row, copy))
            }
            var bagDebit = row.bagDebitG
            editRows({ rows ->
                // The flags describe the row, not the device (REVIEW-521 M1): a row a
                // remote recorded itself (a logged brew, a shot from when it held the
                // machine) moves as on any device. Only a row with no recorded take at
                // all is guessed to be an old mirror copy (review 3).
                val bags = shotBags(rows.beans, row, next, legacyMirrorRow = remote && !row.isBrewLog && row.bagDebitG == null)
                out = ShotAndBags(refused = bags == null, emptied = bags?.emptied)
                moved = !bags?.sets.isNullOrEmpty()
                if (bags != null) bagDebit = bags.bagDebit
                rows.setting(bags?.sets.orEmpty(), nowMs)
            }, { it })
            if (out.refused) row else next.copy(bagDebitG = bagDebit)
        } ?: return null
        if (moved) persistLibrary()
        if (out.refused) appendLog("Changing the shot failed: the bag move was refused")
        return out
    }

    /** What the history edits did (tests read it): row saves, PATCHes scheduled and sent, Decent re-sends. */
    internal class ShotEditCounts {
        @Volatile var historySaves = 0
        @Volatile var patches = 0
        @Volatile var decentResends = 0

        /** The shots whose debounced PATCH ran, in order. */
        val patched: MutableList<String> = java.util.Collections.synchronizedList(ArrayList())

        /** The thread the last [saveShotEdits] ran on (review 14: never Main). */
        @Volatile var saveThread: String? = null
    }
    internal val shotEditCounts = ShotEditCounts()

    /** Queue the Decent copy's re-send after an edit of what its record carries. */
    private fun resendDecent(id: String) {
        shotEditCounts.decentResends++
        onShotAnnotationsEdited(id)
    }

    /**
     * Shot detail's Save (X43, amended 2026-12-10): every pending edit of the
     * shot ([draft]) in one row write, one bag re-settle, one Visualizer PATCH
     * and one Decent re-send. [ShotSaveResult.Unchanged], with nothing
     * written, moved or sent, when the draft changes nothing (net: a dose
     * stepped up and back, a tag added and taken away) or the row is no
     * longer held; [ShotSaveResult.Refused] for a refused brew date or bag
     * move; [ShotSaveResult.Conflict] when a field the draft changes was
     * changed elsewhere since the draft began (PR #1014 review 6): nothing is
     * written over it unasked.
     *
     * Runs off the main thread (the view model's save lane, review 14): the
     * history store's lock, the bag work and the core calls never hold up
     * the UI. Each step's state is thread-safe (the store's lock, the UI
     * store's atomic updates).
     *
     * The bags follow by [shotBags]' rule. On a remote the edit stays on this
     * device's copy: no shot edit goes over the relay. The bag-empty prompt
     * reads the new bag's final balance, once (review 12).
     *
     * Tags go on as a net change ([ShotEditDraft.applyTo]) and are marked once
     * with it (#626, #942), so the website's own tag edits stay.
     */
    suspend fun saveShotEdits(id: String, draft: coffee.crema.history.ShotEditDraft, nowMs: Long = System.currentTimeMillis()): coffee.crema.history.ShotSaveResult {
        shotEditCounts.saveThread = Thread.currentThread().name.substringBefore(" @")
        val unchanged = coffee.crema.history.ShotSaveResult.Unchanged
        val refusal = coffee.crema.history.ShotSaveResult.Refused
        if (draft.shotId != id) return unchanged
        if (draft.dateRefused || draft.tdsRefused) return refusal
        val shot = findShot(id) ?: return unchanged
        draft.conflicts(shot).takeIf { it.isNotEmpty() }?.let { return coffee.crema.history.ShotSaveResult.Conflict(it, shot) }
        val s = uiState()
        // The new bag's snapshot from the library as it is now (setShotBean's).
        val freshBean = draft.bean?.let { e ->
            val bid = e.value?.beanId
            val bean = bid?.let { b -> s.beans.firstOrNull { it.id == b } }
            val roasterName = bean?.roasterId?.let { rid -> s.roasters.firstOrNull { it.id == rid }?.name }
            coffee.crema.history.Edit(bean?.let { shotBeanSnapshot(it, roasterName) } ?: e.value)
        }
        val target = draft.applyTo(shot, freshBean)
        if (target == shot) return unchanged
        // A recipe shot's recorded facts (its bag, dose, yield, time, grinder) stay as the
        // capture wrote them (#1034): a Save that changes one is refused whole.
        if (historyStore.isRecipeRow(id) && !historyStore.nativeEditable(shot, target)) {
            appendLog("Saving the shot's edits refused: a recipe shot's recorded facts can't be edited")
            notify("A recipe shot's bag, dose and other recorded facts can't be edited")
            return refusal
        }
        if (shot.isManualLog && target.completedAtMs != shot.completedAtMs &&
            brewDateError(target.completedAtMs, nowMs) != null
        ) return refusal
        // A bag's weight can't change while a recipe entry waits to be written (it may debit
        // the same bag): wait for it, or say so and keep the draft.
        if ((target.bean?.beanId != shot.bean?.beanId || target.doseG != shot.doseG) && !awaitBagsWritable()) {
            notify(RECIPE_STILL_SAVING)
            return refusal
        }
        val effects = coffee.crema.history.ShotEditEffects.between(shot, target)
        val decent = coffee.crema.history.decentResend(shot, target)
        // The marks before the row changes (saveMarkedEdit), once each.
        var marked = (effects.annotations || effects.barista || effects.extraction) &&
            markForVisualizer(id, annotations = effects.annotations, barista = effects.barista, extraction = effects.extraction)
        if (effects.tags && shot.visualizerId != null && visualizer.markTagEdited(id, shot.tags, target.tags)) marked = true
        var conflict: ShotRow? = null
        val edit = editShotAndBags(id, nowMs) { row ->
            // Changed elsewhere between the check above and now: refuse too.
            conflict = row.takeIf { draft.conflicts(it).isNotEmpty() }
            if (conflict == null) draft.applyTo(row, freshBean) else null
        } ?: return unchanged
        conflict?.let { row ->
            return coffee.crema.history.ShotSaveResult.Conflict(draft.conflicts(row), row)
        }
        if (edit.refused) return refusal
        saveMarkedEdit(marked)
        if (effects.patch) schedulePatchEdited(id)
        if (decent) resendDecent(id)
        edit.emptied?.let(::onBagEmptied)
        return coffee.crema.history.ShotSaveResult.Saved
    }

    /** Until no recipe entry waits, for at most [BAGS_WAIT_MS]: whether the bags can change now. */
    private suspend fun awaitBagsWritable(): Boolean {
        kotlinx.coroutines.withTimeoutOrNull(BAGS_WAIT_MS) { historyStore.awaitNoRecipeBacklog() }
        return !historyStore.recipeBacklog()
    }

    /** Whether a bag's weight can't change now, and so neither does its shot: said when so. */
    private fun bagsHeld(): Boolean = historyStore.recipeBacklog().also { if (it) notify(RECIPE_STILL_SAVING) }

    /** A recipe-captured row's annotation edit (#1034), in memory at once and
     * written as any edit is: a recipe entry still to be written holds it
     * back, never drops it ([HistoryStore.rowsRefusal]). Local only but for
     * [after]. False for any other row. */
    private fun editRecipeRow(id: String, transform: (ShotRow) -> ShotRow, after: () -> Unit = {}): Boolean {
        if (!historyStore.isRecipeRow(id)) return false
        if (historyStore.update(id, transform) == null) return true
        after()
        recipeWorkForTest = scope.launch { persistHistory() }
        return true
    }

    /** Apply a user rating / tasting-notes edit to a logged shot. Persisted.
     *  An already-uploaded shot mirrors the edit to Visualizer (soft). */
    fun updateShot(id: String, rating: Int, notes: String) {
        // The notes the caller read go in only if they are an edit, so a quick
        // rating never puts back notes a Save landed meanwhile (#1096 review).
        val shown = findShot(id)?.notes
        val newNotes = notes.ifBlank { null }
        if (editRecipeRow(id, { row ->
                row.copy(rating = rating.coerceIn(0, 5).takeIf { r -> r > 0 }, notes = if (newNotes != shown) newNotes else row.notes)
            }, { resendDecent(id) })) return
        val marked = markForVisualizer(id, annotations = true)
        historyStore.update(id) { it.copy(rating = rating.coerceIn(0, 5).takeIf { r -> r > 0 }, notes = notes.ifBlank { null }) }
        saveMarkedEdit(marked)
        schedulePatchEdited(id)
        resendDecent(id)
    }

    /**
     * Set a shot's forward-looking "next time" plan. Persisted. Local-only
     * workflow state — deliberately NOT mirrored to Visualizer (no
     * [schedulePatchEdited]): the exporter never carries it, so a PATCH
     * would be a no-op round trip.
     */
    fun setShotNextPlan(id: String, nextPlan: String) {
        if (editRecipeRow(id, { it.copy(nextPlan = nextPlan.ifBlank { null }) })) return
        historyStore.update(id) { it.copy(nextPlan = nextPlan.ifBlank { null }) } ?: return
        saveHistory()
    }

    /**
     * Pin or unpin a shot (#311): a pinned shot's BLE session keeps its capture
     * past the limit, and it is exempt from any cleanup. Persisted; local only,
     * so nothing goes to Visualizer.
     */
    fun setShotPinned(id: String, pinned: Boolean) {
        // On history.db only the store takes a pin off, and the mark of the shot to match with it.
        if (!pinned && historyStore.onHistoryDb) {
            changeMark("Couldn't unpin the shot. Try again.") { historyStore.unpin(id) }
            return
        }
        if (editRecipeRow(id, { it.copy(pinned = pinned) })) return
        historyStore.update(id) { it.copy(pinned = pinned) }
        saveHistory()
    }

    /** The shots to match, by id. */
    val matchMarks: kotlinx.coroutines.flow.StateFlow<Set<String>> get() = historyStore.matchMarks

    /** "Use this" on a shot, and its way back ([on] false): the one to match for its coffee and profile, and pinned.
     *  [done] once it is. */
    fun markToMatch(id: String, on: Boolean, done: () -> Unit = {}) = changeMark("Couldn't change the shot to match. Try again.") {
        historyStore.markToMatch(id, on)
        done()
    }

    /** Whether the history keeps a shot to match, and the core takes [shot], read whole, as one. */
    fun canMatch(shot: StoredShot): Boolean = historyStore.onHistoryDb &&
        runCatching { coffee.crema.core.canMatch(coffee.crema.visualizer.wireShotJson(shot, forBackup = true).toString()) }.getOrDefault(false)

    /** [change] to a mark or a pin, not while a restore runs; [failed] is said when it doesn't land. */
    private fun changeMark(failed: String, change: suspend () -> Unit): kotlinx.coroutines.Job =
        scope.launch {
            try {
                check(!restoreRunning()) { "A restore is running" }
                // Which shots are one coffee is the live bags' to say.
                check(mirrorHistoryLive(uiState())) { "The bags aren't in the history" }
                check(!restoreRunning()) { "A restore is running" }
                change()
            } catch (e: kotlinx.coroutines.CancellationException) {
                throw e
            } catch (e: Exception) {
                appendLog("$failed ${e.message}")
                notify(failed)
            }
        }

    /**
     * Set (or with null / blank, clear) who made (`"barista"`) or drank
     * (`"drinker"`) a shot. Persisted. The barista mirrors to Visualizer
     * (its `barista` field); both re-send the Decent copy, whose workflow
     * context carries them.
     */
    fun setShotPerson(id: String, field: String, name: String?) {
        val value = name?.trim()?.takeIf { it.isNotEmpty() }
        // Only a barista edit sends the barista (final review 06 #1).
        val marked = field == "barista" && markForVisualizer(id, barista = true)
        historyStore.update(id) {
            when (field) {
                "barista" -> it.copy(barista = value)
                "drinker" -> it.copy(drinker = value)
                else -> it
            }
        }
        saveMarkedEdit(marked)
        if (field == "barista") schedulePatchEdited(id)
        resendDecent(id)
    }

    /**
     * Set (or with null, clear) a shot's per-upload Visualizer privacy
     * override. Persisted; mirrors to the uploaded copy like [updateShot].
     */
    fun setShotPrivacy(id: String, privacy: String?) {
        val marked = markForVisualizer(id, annotations = true)
        historyStore.update(id) { it.copy(privacy = privacy) }
        saveMarkedEdit(marked)
        schedulePatchEdited(id)
    }

    /**
     * Set (or with null, clear) the grind recorded on a stored shot (issue
     * #16 follow-up: dialing-in spans shots, so the log needs fixing up after
     * the fact). Persisted; mirrors to the uploaded copy like [updateShot].
     */
    /**
     * Replace a shot's tags (#626, web `saveTags`): normalised as Visualizer
     * stores them (core `normalize_tags`), marked for an uploaded shot through
     * the core's `mark_tag_edit` before the row changes, then pushed. Tags
     * aren't in the Decent copy, so it isn't re-sent.
     */
    fun setShotTags(id: String, tags: List<String>) {
        val row = findShot(id) ?: return
        val strings = kotlinx.serialization.builtins.ListSerializer(String.serializer())
        val after = runCatching {
            kotlinx.serialization.json.Json.decodeFromString(
                strings,
                coffee.crema.core.normalizeTags(kotlinx.serialization.json.Json.encodeToString(strings, tags)),
            )
        }.getOrDefault(tags)
        val before = row.tags
        if (after == before) return
        val marked = row.visualizerId != null && visualizer.markTagEdited(id, before, after)
        historyStore.update(id) { it.copy(tags = after) }
        saveMarkedEdit(marked)
        schedulePatchEdited(id)
    }

    /**
     * Add a tag push's website tags to a shot's own (#626): to the row as it
     * stands now, never a whole list, so a tag edit made while the push
     * settled stays. Normalised as [setShotTags] does; a tag already there is
     * kept once.
     */
    fun addRemoteTags(id: String, tags: List<String>) {
        val strings = kotlinx.serialization.builtins.ListSerializer(String.serializer())
        val before = findShot(id) ?: return
        val after = historyStore.update(id) { row ->
            val merged = runCatching {
                kotlinx.serialization.json.Json.decodeFromString(
                    strings,
                    coffee.crema.core.normalizeTags(kotlinx.serialization.json.Json.encodeToString(strings, row.tags + tags)),
                )
            }.getOrDefault(row.tags)
            row.copy(tags = merged)
        } ?: return
        if (after.tags != before.tags) saveHistory()
    }

    fun setShotGrind(id: String, grind: String?) {
        val marked = markForVisualizer(id, annotations = true)
        // A grind typed with its speed ("15 1300rpm") is the shot's speed too,
        // so the two never disagree (review #555 M1).
        historyStore.update(id) { it.copy(grindSetting = grind, grindRpm = grindEditSpeed(grind, it.grindRpm)) }
        saveMarkedEdit(marked)
        schedulePatchEdited(id)
        resendDecent(id)
    }

    /**
     * Set (null clears) a stored shot's grinding speed, rpm (SPEC grinder-ble
     * §4.2, the shot editor's RPM field). A grind text that ends in a speed
     * ("15 1200rpm", an imported shot's) gets the new speed in place of the
     * old one, or loses it when cleared: never a second speed. Clearing the
     * speed of a pulled shot whose snapshot grind is only that speed drops
     * the snapshot's grind too, so the speed doesn't come back ([rpmEditGrind]).
     */
    fun setShotGrindRpm(id: String, rpm: Int?) {
        val shot = findShot(id) ?: return
        val value = rpm?.takeIf { it > 0 }
        if (shot.grindRpm == value) return
        val marked = markForVisualizer(id, annotations = true)
        historyStore.update(id) {
            val edit = rpmEditGrind(it, value)
            it.copy(grindRpm = value, grindSetting = edit.grinderSetting, bean = rpmEditBean(it.bean, edit))
        }
        saveMarkedEdit(marked)
        schedulePatchEdited(id)
        resendDecent(id)
    }

    /**
     * Change (or with null / blank, clear) the grinder a stored shot names
     * (REVIEW-FINAL-2 N7, web History's `setGrinderModel`). The id follows the
     * name (REVIEW-499 M2): the grinder the core's `grinder_named` finds for
     * it ("Niche" names an owned Niche Zero), else none, so lookups by id
     * never keep pointing at the old grinder. The name is kept as typed,
     * through the core's `clean_grinder_name`.
     * Persisted; mirrors to the uploaded copy like [updateShot].
     */
    fun setShotGrinder(id: String, name: String?) {
        // Cleaned as the core stores a grinder's name (REVIEW-513 1): no control characters.
        val typed = name?.let { coffee.crema.core.cleanGrinderName(it) }?.takeIf { it.isNotEmpty() }
        val shot = findShot(id) ?: return
        if (shot.grinderModel == typed) return
        val grinderId = uiState().grinders.grinderNamed(typed)?.id
        val marked = markForVisualizer(id, annotations = true)
        historyStore.update(id) { it.copy(grinderModel = typed, grinderId = grinderId) }
        saveMarkedEdit(marked)
        schedulePatchEdited(id)
        resendDecent(id)
    }

    /**
     * Re-attribute a stored shot to another library bean — or with null, to no
     * bean (issue #16 follow-up: the wrong bean was active when the shot was
     * pulled). Freezes a fresh snapshot from the CURRENT library bean, the
     * same shape capture builds, so the display label, Visualizer wire, and
     * bean-search all follow. The recorded grind is untouched — it describes
     * the physical pull, not the attribution.
     */
    fun setShotBean(id: String, beanId: String?) {
        // A recipe shot's bag is a recorded fact (#1034).
        if (historyStore.isRecipeRow(id)) return
        val s = uiState()
        val shot = findShot(id) ?: return
        val oldBeanId = shot.bean?.beanId
        if (oldBeanId == beanId) return // same attribution — nothing to do
        if (bagsHeld()) return
        val bean = beanId?.let { bid -> s.beans.firstOrNull { it.id == bid } }
        val roasterName = bean?.roasterId?.let { rid -> s.roasters.firstOrNull { it.id == rid }?.name }
        // The core's snapshot (REVIEW-FINAL S2, N6): the bag's notes, never
        // its legacy grind and grinder.
        val beanSnapshot = bean?.let { shotBeanSnapshot(it, roasterName) }
        // The bag debit moves with the attribution. The mark goes before the row changes.
        val marked = markForVisualizer(id, annotations = true)
        val edit = editShotAndBags(id, System.currentTimeMillis()) { it.copy(bean = beanSnapshot) } ?: return
        if (edit.refused) return
        edit.emptied?.let(::onBagEmptied)
        saveMarkedEdit(marked)
        schedulePatchEdited(id)
        resendDecent(id)
    }

    /**
     * Mark what an edit of an uploaded shot changed, before the row changes, so
     * the PATCH sends only that and a failed one is retried by the drain. True
     * when the stored marks must change first ([saveMarkedEdit]).
     */
    private fun markForVisualizer(id: String, annotations: Boolean = false, barista: Boolean = false, extraction: Boolean = false): Boolean {
        if (findShot(id)?.visualizerId == null) return false
        return visualizer.markShotEdited(id, annotations = annotations, barista = barista, extraction = extraction)
    }

    /**
     * Save the history after an edit, the mark ([marked]) on disk first: a kill
     * between the two then leaves at most a mark with nothing new to send, never
     * a saved barista clear without its mark, which the next pull would refill
     * (V3 #6). The rows are read as the save runs, so a later edit's save that
     * got there first is never undone by this one.
     */
    private fun saveMarkedEdit(marked: Boolean) {
        if (!marked) {
            saveHistory()
            return
        }
        shotEditCounts.historySaves++
        // Every reader has the edit now (it's in the store's memory); its write waits for the marks.
        scope.launch {
            visualizer.storeMarks()
            persistHistory()
        }
    }

    /** Debounced edit→Visualizer mirror: the notes field fires per keystroke
     *  and star taps come in bursts — one PATCH goes out 1.5 s after the last
     *  edit, with the shot's then-current state. */
    /** One debounce per shot (review 13): a Save of another shot never cancels this one's PATCH. */
    private val shotPatchJobs = java.util.concurrent.ConcurrentHashMap<String, Job>()
    private fun schedulePatchEdited(id: String) {
        shotEditCounts.patches++
        val job = scope.launch(start = CoroutineStart.LAZY) {
            delay(1_500)
            shotEditCounts.patched += id
            findShot(id)?.let { visualizer.patchEditedShot(it) }
        }
        job.invokeOnCompletion { shotPatchJobs.remove(id, job) }
        shotPatchJobs.put(id, job)?.cancel()
        job.start()
    }

    /** Undo an aborted-shot discard: persist the held shot after all. */
    fun undoDiscardShot() {
        if (recipeRouteOpen && recipeFifoDelegate.isInitialized() && recipeFifo.canKeepDiscard) {
            if (recipeCutRunning) return
            recipeWorkForTest = scope.launch(start = CoroutineStart.UNDISPATCHED) {
                val now = System.currentTimeMillis()
                runCatching { recipeCut { cut ->
                    // Refused while anything waits; else stored, and written now.
                    recipeFifo.keepDiscard(cut, android.os.SystemClock.elapsedRealtime(), now).also {
                        recipeFifo.deliver(cut, recipePresentation::add, ::unownedDelivery)
                    }
                } }.onSuccess { result ->
                    // A set-aside keep (#1187) keeps its shot as a plain row with the same id.
                    val id = result.ordinaryId ?: (result.capture?.get("rows") as? JsonArray)
                        ?.firstOrNull()?.jsonObject?.get("row_json")?.jsonPrimitive?.content
                        ?.let { json.parseToJsonElement(it).jsonObject.getValue("id").jsonPrimitive.content }
                    val row = id?.let(::findShot)
                    if (row != null) {
                        updateUi { it.copy(discardToastMessage = null,
                            recipeRun = it.recipeRun.discardedShotRunId?.let { id -> it.recipeRun.copy(shotRunId = id, discardedShotRunId = null) } ?: it.recipeRun,
                            lastShot = LastShot(row.durationMs, row.yieldG, row.peakPressure, row.peakTemp, row.completedAtMs, row.id)) }
                        kept(row, shotEffects(ShotDisposition.Record, recordedHere = true, replay = false))
                    }
                }.onFailure {
                    appendLog("Recipe Keep blocked: ${it.message}")
                    // Something is still being saved: Undo stays, to try again (X66 item 4).
                    val saving = coffee.crema.core.recipeStillSaving()
                    if (it.message?.contains(saving) == true) notify(saving)
                    // Kept by the core already: its shot is written with what waits.
                    if (!recipeFifo.canKeepDiscard) updateUi { s -> s.copy(discardToastMessage = null) }
                }
                signalRecipeDrain()
            }
            return
        }
        val (shot, effects) = discardedShot ?: return
        discardedShot = null
        runCatching { bridge.claimShotGrind(shot.id) }
        val cut = CapCut()
        val row = staged(shot)
        addMade(row, cut)
        editRows(
            { it },
            { it.copy(
                discardToastMessage = null,
                lastShot = LastShot(
                    durationMs = shot.durationMs,
                    yieldG = shot.yieldG,
                    peakPressure = shot.peakPressure,
                    peakTemp = shot.peakTemp,
                    completedAtMs = shot.completedAtMs,
                    id = shot.id,
                ),
            ) },
        )
        saveHistory()
        // An undone discard is a kept shot.
        kept(row, effects)
    }

    /** The discard snackbar timed out / was dismissed — drop the held shot. */
    fun consumeDiscardToast() {
        if (recipeRouteOpen && recipeFifoDelegate.isInitialized()) fifoThenRoute {
            if (recipeCutRunning) expireRecipeDiscard = true else recipeFifo.expireDiscard()
        }
        discardedShot = null
        updateUi { it.copy(discardToastMessage = null, recipeRun = it.recipeRun.copy(discardedShotRunId = null)) }
    }
}

/**
 * [next] with the device's own `grinds` kept on the bags in [keepIds]: a
 * Replace that overwrote them with a backup row from an app before #488 (no
 * `grinds`) mustn't erase their saved grinds (review F7, the plan's
 * `beansKeepGrinds`). [local] is the library before the restore.
 */
internal fun keepingGrinds(next: List<Bean>, local: List<Bean>, keepIds: List<String>): List<Bean> {
    if (keepIds.isEmpty()) return next
    val keep = keepIds.toHashSet()
    val held = local.filter { it.id in keep }.associateBy { it.id }
    return next.map { b -> held[b.id]?.takeIf { b.grinds == null }?.let { b.copy(grinds = it.grinds) } ?: b }
}

/** Rows a restore writes to the store per batch. */
/** The message after a profile import: "Imported 2 profiles; 3 already in your
 *  library", with the first error when some didn't import (web words it the
 *  same, F12b). */
/**
 * The rows of [session], the list in memory while the shot log couldn't be read,
 * that aren't in [stored], the log once it could. A row can be in both under
 * another id, if it came from Visualizer, so that id counts too.
 */
internal fun <T : coffee.crema.history.ShotMeta> madeWhileRefused(session: List<T>, stored: List<coffee.crema.history.ShotMeta>): List<T> {
    val ids = stored.mapTo(HashSet()) { it.id }
    val remote = stored.mapNotNullTo(HashSet()) { it.visualizerId }
    return session.filter { it.id !in ids && it.visualizerId !in remote }
}

internal fun profileImportSummary(imported: Int, skipped: Int, errors: List<String>): String {
    if (imported == 0 && skipped == 0) {
        return errors.firstOrNull()?.let { "Couldn’t import profile — $it" } ?: "No profiles imported"
    }
    val head = if (errors.isEmpty()) "Imported $imported profile${if (imported == 1) "" else "s"}"
    else "Imported $imported of ${imported + errors.size}"
    val already = if (skipped > 0) "; $skipped already in your library" else ""
    val tail = errors.firstOrNull()?.let { " — $it" }.orEmpty()
    return head + already + tail
}

/**
 * What a backup holds, without when it was made (#311): SHA-256 over its JSONL
 * past the header line, which carries the export time, and over each photo.
 * The same data gives the same hash, so an unchanged daily backup isn't
 * uploaded again.
 */
internal fun backupContentHash(jsonl: String, images: List<Pair<String, ByteArray>>): String {
    val md = java.security.MessageDigest.getInstance("SHA-256")
    md.update(jsonl.substringAfter('\n').toByteArray(Charsets.UTF_8))
    for ((id, bytes) in images.sortedBy { it.first }) {
        md.update(id.toByteArray(Charsets.UTF_8))
        md.update(bytes)
    }
    return md.digest().joinToString("") { "%02x".format(it) }
}

/**
 * What a completed shot does besides its history row: the core's one rule
 * (`shot_effects`, REVIEW-CORE M4). Should the bridge refuse, the shot is
 * still recorded (or held for its Undo) and nothing else runs.
 */
internal fun shotEffects(
    disposition: ShotDisposition,
    recordedHere: Boolean,
    replay: Boolean,
    core: (String) -> String = ::shotEffectsJson,
): ShotEffects = runCatching {
    coreJson.decodeFromString(
        ShotEffects.serializer(),
        core(coreJson.encodeToString(ShotEffectsInput.serializer(), ShotEffectsInput(disposition, recordedHere, replay))),
    )
}.getOrElse {
    ShotEffects(
        record = disposition == ShotDisposition.Record,
        offerUndo = disposition == ShotDisposition.DiscardAborted,
        debit = false,
        webhook = false,
        autoSave = false,
        upload = false,
    )
}

/** [this] bag's weight as the core's debit rules read it. */
internal fun coffee.crema.core.Bean.weight(): BagWeight = BagWeight(remaining = remaining ?: 0f, bagSize = bagSize ?: 0f)

/**
 * A completed shot's bag change and its row's `bagDebit` (core `shot_debit`,
 * review MF1). Should the bridge refuse, the bag is left as it is and a row
 * with a bag records 0: nothing a later move could credit back.
 */
internal fun shotDebit(
    input: ShotDebitInput,
    core: (String) -> String = ::shotDebitJson,
): ShotDebit = runCatching {
    coreJson.decodeFromString(ShotDebit.serializer(), core(coreJson.encodeToString(ShotDebitInput.serializer(), input)))
}.getOrElse { ShotDebit(remaining = null, bagDebit = if (input.hasBag) 0f else null, emptied = false) }

/**
 * A logged shot moved to another bag or to none (core `shot_bag_move`,
 * review MF1), or null when the bridge refuses: then nothing moves.
 */
internal fun shotBagMove(
    input: ShotBagMoveInput,
    core: (String) -> String = ::shotBagMoveJson,
): ShotBagMove? = runCatching {
    coreJson.decodeFromString(ShotBagMove.serializer(), core(coreJson.encodeToString(ShotBagMoveInput.serializer(), input)))
}.getOrNull()

/**
 * What Brew has selected (REVIEW-CORE H3) in [s], the effective state: the
 * core freezes it on its own shot start, the app's or the group head's, and
 * the shot records that copy. On a remote the bag is the hub's, as its
 * snapshot names it ([grindBag], REVIEW-FINAL-2 N5): a remote's mirror copy
 * of the hub's shot names the hub's bag, never this device's own copy of it
 * (missing, or with an old name), so it has the hub's id, name and roaster only.
 */
internal fun shotSelections(s: MainUiState): ShotSelections {
    val bean = s.grindBag()
    val grinder = s.activeGrinder()
    val profile = s.activeProfile()
    return ShotSelections(
        bean = bean?.let { b ->
            shotBeanSnapshot(b, if (s.mirror != null) s.mirroredBagRoaster else b.roasterId?.let { rid -> s.roasters.firstOrNull { it.id == rid }?.name })
        },
        profileId = profile?.id,
        profileName = profile?.name,
        grinderId = grinder?.id,
        grinderName = grinder?.name?.trim()?.ifEmpty { null },
        grind = s.brewGrindView().value,
    )
}

/**
 * [bean]'s snapshot for a shot, a logged brew or a shot moved to it: the
 * core's one builder (`ShotBean::snapshot_of`), so its notes are kept and its
 * legacy grind and grinder never are (REVIEW-FINAL S2, N6).
 */
internal fun shotBeanSnapshot(
    bean: coffee.crema.core.Bean,
    roasterName: String?,
    core: (String, String) -> String = ::shotBeanSnapshotJson,
): ShotBean = runCatching {
    coreJson.decodeFromString(ShotBean.serializer(), core(coreJson.encodeToString(coffee.crema.core.Bean.serializer(), bean), roasterName.orEmpty()))
}.getOrElse { ShotBean(beanId = bean.id, name = bean.name) }

/**
 * A logged brew's grinder and grind (core `brew_log_grind`, REVIEW-FINAL S4):
 * [grinder]'s id and name, and [grind] as text on its scale (0 kept). Should
 * the bridge refuse, the grinder is still stamped and the grind left out.
 */
internal fun brewLogGrind(
    grinder: coffee.crema.core.Grinder?,
    grind: Double?,
    core: (String) -> String = ::brewLogGrindJson,
): BrewLogGrind = runCatching {
    coreJson.decodeFromString(BrewLogGrind.serializer(), core(coreJson.encodeToString(BrewLogGrindInput.serializer(), BrewLogGrindInput(grinder, grind))))
}.getOrElse { BrewLogGrind(grinderId = grinder?.id?.ifBlank { null }, grinderName = grinder?.name?.trim()?.ifEmpty { null }) }

/** A speed as the core's `u32`; a negative one (never stored) is none. */
private fun Int?.asRpm(): UInt? = this?.takeIf { it >= 0 }?.toUInt()

/**
 * [grind] with its trailing speed ("15 1200rpm") replaced by [rpm], or
 * dropped when [rpm] is null; a grind with no trailing speed is unchanged
 * (the speed lives in `grindRpm`, and the core appends it for Visualizer).
 * The core's `grind_with_rpm`, as web's `withGrindRpm`.
 */
internal fun grindWithSpeed(grind: String?, rpm: Int?): String? =
    runCatching { coffee.crema.core.grindWithRpm(grind, rpm.asRpm()) }.getOrDefault(grind)

/**
 * The grind a shot keeps when its speed is edited to [rpm] (core
 * `rpm_edit_grind`, web's `rpmEditGrind`): the effective grind (a pulled
 * shot's may live on its bean snapshot) with its trailing speed replaced or
 * dropped; the stored grind as it is when that changes nothing (review #555
 * M1). `clearBeanGrind`: the snapshot held only the speed being cleared and
 * goes too, so it doesn't come back. Should the bridge refuse, nothing changes.
 */
internal fun rpmEditGrind(shot: coffee.crema.history.ShotMeta, rpm: Int?): coffee.crema.core.RpmEditGrind = runCatching {
    coreJson.decodeFromString(
        coffee.crema.core.RpmEditGrind.serializer(),
        coffee.crema.core.rpmEditGrindJson(shot.grindSetting, shot.bean?.grinderSetting, rpm.asRpm()),
    )
}.getOrElse { coffee.crema.core.RpmEditGrind(grinderSetting = shot.grindSetting, clearBeanGrind = false) }

/** [bean] without its legacy grind when [edit] drops it ([rpmEditGrind]). */
internal fun rpmEditBean(bean: coffee.crema.core.ShotBean?, edit: coffee.crema.core.RpmEditGrind): coffee.crema.core.ShotBean? =
    if (edit.clearBeanGrind) bean?.copy(grinderSetting = null) else bean

/** The library's erase calls ([LibraryController.eraseStored]), in [Eraser] order. */
internal val LIBRARY_ERASERS: List<Eraser> = listOf(
    Eraser.RECIPE_CAPTURES, Eraser.BEAN_LIBRARY, Eraser.SHOT_HISTORY, Eraser.CUSTOM_PROFILES, Eraser.PINNED_PROFILES,
    Eraser.HIDDEN_PROFILES, Eraser.DELETED_SHOTS, Eraser.PROFILE_USE, Eraser.BEAN_PHOTOS, Eraser.SHOT_DIAG, Eraser.SHOT_CAPTURES,
)

/** The speed a shot keeps when its grind is edited to [grind] (core
 *  `grind_edit_rpm`, web's `grindEditSpeed`): one typed in the grind
 *  ("15 1300rpm") wins, else the one it had (review #555 M1). */
internal fun grindEditSpeed(grind: String?, had: Int?): Int? =
    runCatching { coffee.crema.core.grindEditRpm(grind, had.asRpm())?.toInt() }.getOrDefault(had)

/** A shot file's name, as web's `shotFilename`: the shot's local time, `yyyyMMddTHHmmss.shot.json`. */
internal fun shotFileName(completedAtMs: Long): String {
    val c = java.util.Calendar.getInstance().apply { timeInMillis = completedAtMs }
    return String.format(
        java.util.Locale.ROOT, "%04d%02d%02dT%02d%02d%02d.shot.json",
        c.get(java.util.Calendar.YEAR), c.get(java.util.Calendar.MONTH) + 1, c.get(java.util.Calendar.DAY_OF_MONTH),
        c.get(java.util.Calendar.HOUR_OF_DAY), c.get(java.util.Calendar.MINUTE), c.get(java.util.Calendar.SECOND),
    )
}

/** A capture's file name, as web names it: the shot's stamp, `.jsonl`. */
internal fun captureEntryName(completedAtMs: Long): String = shotFileName(completedAtMs).removeSuffix(".shot.json") + ".jsonl"

/** [name], or `name-2.jsonl`, `-3` … the first not in [taken] (which it joins). */
internal fun uniqueName(name: String, taken: MutableSet<String>): String {
    var candidate = name
    var n = 2
    while (!taken.add(candidate)) {
        candidate = name.removeSuffix(".jsonl") + "-$n.jsonl"
        n++
    }
    return candidate
}

/** A shot's new bag or dose can't be set while a recipe entry waits to be written. */
internal const val RECIPE_STILL_SAVING = "A recipe shot is still being saved. Try again in a moment."

/** How long a Save that moves a bag's weight waits for the recipe entries ahead of it. */
private const val BAGS_WAIT_MS = 10_000L

/** When the recipe consumer tries again after a round that failed, the last
 *  one over and over (the core's `profile_sync::RETRY_DELAYS`). */
internal val RECIPE_RETRY_DELAYS_MS = listOf(3_000L, 10_000L, 30_000L)
