package coffee.crema.ui

import android.os.SystemClock
import coffee.crema.core.CremaBridge
import coffee.crema.core.DeviceRole
import coffee.crema.core.RecipeIssue
import coffee.crema.core.IssueTier
import coffee.crema.core.MachineState
import coffee.crema.core.DoneCard
import coffee.crema.core.RecipeRunView
import coffee.crema.core.RelaySteamStepSet
import coffee.crema.core.RunActionKind
import coffee.crema.core.RunPhase
import coffee.crema.core.StepGroup
import coffee.crema.core.StepKindName
import coffee.crema.core.StepView
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.builtins.nullable
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray
import kotlinx.serialization.json.putJsonObject
import java.util.concurrent.atomic.AtomicReference

/**
 * The recipe runner in the UI snapshot (recipes-unified §3.2, R12): which
 * boot this session took, and the core's run view. The shell keeps no run
 * state but the last view.
 */
data class RecipeRunUi(
    /** Startup has loaded: the route opens, or [off] says why not. */
    val booted: Boolean = false,
    /** Why no recipe can start now ([recipesOffLine]), or null. */
    val off: RecipesOff? = null,
    /** The core's `RecipeRunView`, or null with no run. */
    val view: RecipeRunView? = null,
    /** Recipe input stopped (the boot failed, a native reply was lost, or a
     *  capture waits for its durable acknowledgement): only a restart recovers. */
    val stopped: Boolean = false,
    /** An action is in flight: the buttons wait for it. */
    val busy: Boolean = false,
    /** The screen hold now: `holds.screen`, or before `holds.screenUntilMs`. */
    val holdsScreen: Boolean = false,
    /** The run that just finished, shown in place of the runner until the
     *  next run moves or the person closes it (#1060). */
    val finished: FinishedRun? = null,
    /** This device's cup as the core pulls the recipe's shot, read as it
     *  starts: the Shot step's dose, yield and temperature, not the picked profile's. */
    val shotCup: coffee.crema.core.ResolvedCup? = null,
    /** The run whose shot the live chart's samples are from; null when no run's. */
    val shotRunId: String? = null,
    /** The Shot step it was pulled for, when it was the run's own at the time. */
    val shotStepId: String? = null,
    /** [shotRunId] of a shot since discarded as aborted: its Undo brings the curve back. */
    val discardedShotRunId: String? = null,
    /** Counts the picks the core has taken: an armed shot that follows Brew's profile (#1488) has its new one from then. */
    val pickRev: Int = 0,
    /** Why the core's gate refuses every pick now ([gatePickLock]), or null. */
    val pickLock: coffee.crema.core.BrewPickLock? = null,
    /** The armed recipe Brew's Save writes to (#1390), read with `resolvedCup`. */
    val save: coffee.crema.core.RecipeSaveTarget? = null,
    /** This cup's dose for the hand brew on Brew, picked or armed (#1215), read with `resolvedCup`. */
    val dose: BrewDose? = null,
    /** This cup's shot of the recipe on Brew (#1494), read with [dose]; an armed or live run's own [view] has its. [cupShot] reads either. */
    val shot: CupShot? = null,
    /** The picked recipe's first Steam step before Start (#1494), read with [shot]; null for one with no [shot], or with a run. */
    val steam: CupSteam? = null,
    /** The run a hub armed whose pick this session can still undo ([RecipePicks.undoHeadless]). */
    val headlessUndo: String? = null,
    /** The run's latest cue, for its step card to flash on, whatever the sound and vibration settings. */
    val stepCue: StepCue? = null,
) {
    val live: Boolean get() = runLive(view)
    val armedOrLive: Boolean get() = runArmedOrLive(view)
    /** The recipe has a Shot step. */
    val pullsShot: Boolean get() = view?.steps.orEmpty().any { it.kind == StepKindName.Shot }
    val current: StepView? get() = view?.current?.let { id -> view.steps.firstOrNull { it.id == id } }
}

/** A cue of the run in progress: `approach`, `boundary` or `step`, and when ([SystemClock.elapsedRealtime]). */
data class StepCue(val kind: String, val atMs: Long)

/** Who arms a recipe with nobody at the app, and why it may not any more ([refusal], asked in the turn of the arm). */
internal class HeadlessArm(val source: coffee.crema.core.HeadlessSource, val refusal: () -> String?)

/**
 * A finished run's Done card: the core's card (its lines outlive its fade
 * here), the recipe's name, and the run's total time when this session saw
 * it run (null: the History row's duration stands in).
 */
data class FinishedRun(val card: DoneCard, val recipeName: String?, val totalMs: Long?, val recipeId: String? = null)

/** The Done card to show with [recipeId] picked: its own, not the last recipe's. */
internal fun RecipeRunUi.finishedOf(recipeId: String): FinishedRun? = finished?.takeIf { it.recipeId == null || it.recipeId == recipeId }

/**
 * The Done card after [view]: a run moving, or one a hub armed (#865), clears it; the core's new card
 * (a run id not shown yet) replaces it, with the total from [lastLive], the
 * last live view of that run; otherwise it stays, past the core's fade. A
 * card the person [closed] doesn't come back.
 */
internal fun finishedAfter(shown: FinishedRun?, lastLive: RecipeRunView?, view: RecipeRunView?, nowWall: Long, closed: String? = null): FinishedRun? {
    if (runLive(view) || (view?.phase == RunPhase.Armed && view.armedBy != null)) return null
    val card = view?.done ?: return shown
    if (card.runId == closed) return null
    if (shown?.card?.runId == card.runId) return shown.copy(card = card)
    val same = lastLive?.takeIf { it.runId == card.runId }
    return FinishedRun(
        card = card,
        recipeName = same?.recipeName ?: view.recipeName,
        totalMs = same?.clock?.let { coffee.crema.ui.brewlog.runClockAt(it, nowWall) },
        recipeId = same?.recipeId ?: view.recipeId,
    )
}

/**
 * This device holds its own recipe runs: it isn't a paired remote, whose hub
 * does (O1), nor a replay, which records nothing. Otherwise the recipe route
 * takes no input, and a run in progress waits, out of sight, until it does
 * again (#860).
 */
internal val MainUiState.ownsRuns: Boolean
    get() = mirror == null && multiDevice.proxyRole != "secondary" && !multiDevice.replayPrimary

/** Recipes run on this device now: startup is done, the history holds them, and the runs are its own. */
internal val MainUiState.runsRecipes: Boolean get() = recipeRun.booted && recipeRun.off == null && ownsRuns

/** Running or paused: it holds the picker and the screen (§3.4, §3.13). */
fun runLive(view: RecipeRunView?): Boolean =
    view?.runId != null && (view.phase == RunPhase.Running || view.phase == RunPhase.Paused)

/** Armed, running or paused: an armed run doesn't lock the picker (§3.4). */
fun runArmedOrLive(view: RecipeRunView?): Boolean =
    view?.runId != null && (view.phase == RunPhase.Armed || runLive(view))

/** A recipe's next shot before it runs: its step, the profile it pulls and this cup's values. */
data class RecipeShot(val stepId: String, val profile: coffee.crema.profiles.CremaProfile, val cup: coffee.crema.core.ResolvedCup)

/** A recipe's steps beside its shot; [current] is null with no run. [follows]:
 *  the step whose water comes by itself after it (#864). */
internal data class ShotSteps(val steps: List<StepView>, val current: String?, val follows: String? = null)

/**
 * A recipe's shot runs or is starting (#856, X56): Brew shows the espresso
 * page, with these steps in the Phase card's place. They are the armed or live
 * run's, or with none (a shot begun at the group head) the selected recipe's
 * own ([preview]). Null: no shot, or a recipe without a Shot step.
 */
internal inline fun MainUiState.recipeShot(preview: () -> List<StepView>?): ShotSteps? {
    if (!(shotStarting || shotInProgress || machineStateName == MachineState.Espresso)) return null
    val run = recipeRun.view?.takeIf { recipeRun.armedOrLive }
    val steps = if (run != null) ShotSteps(run.steps, run.activeStep()?.id, coffee.crema.ui.brewlog.followingStep(run)) else ShotSteps(preview().orEmpty(), null)
    return steps.takeIf { s -> s.steps.any { it.kind == StepKindName.Shot } }
}

/** The live run, or the one whose Done card is up, has pulled a shot, and the chart still holds its curve. */
internal fun MainUiState.recipeCurve(): Boolean =
    recipeRun.pullsShot && recipeRun.shotRunId.let { it != null && it == if (recipeRun.live) recipeRun.view?.runId else recipeRun.finished?.card?.runId }

/** The state the espresso cards show a recipe's shot from: its own cup's
 *  targets. With no run the DE1 pulls the picked profile, so they stay its. */
internal fun MainUiState.onRecipeShot(): MainUiState = copy(resolvedCup = recipeRun.shotCup ?: resolvedCup)

/** The same for the cards that read a profile's targets. */
internal fun MainUiState.recipeShotProfile(): coffee.crema.profiles.CremaProfile? {
    val cup = recipeRun.shotCup ?: return activeProfile()
    return (activeProfile() ?: coffee.crema.profiles.CremaProfile())
        .copy(dose = cup.dose.value, yieldOut = cup.yieldG.value, brewTemp = cup.brewTemp.value)
}

/**
 * The tap that starts a recipe on this step starts the machine too. A Steam
 * step waits for its own Start steam, with the wand in the milk (#856).
 */
internal val StepView.startsWithRun: Boolean get() = group == StepGroup.Machine && kind != StepKindName.Steam

/** The step the next input lands on: while armed the first that runs (the core's `current`), else the current one. */
internal fun RecipeRunView.activeStep(): StepView? = when (phase) {
    RunPhase.Armed -> current?.let { id -> steps.firstOrNull { it.id == id } } ?: steps.firstOrNull()
    RunPhase.Running, RunPhase.Paused -> current?.let { id -> steps.firstOrNull { it.id == id } }
    else -> null
}

/** The run and step a button of the runner showed when it was pressed. */
data class RunPress(val runId: String?, val stepId: String?)

/** What a button shown now acts on. */
internal val RecipeRunView.press: RunPress get() = RunPress(runId, activeStep()?.id)

/** The run holds the saver back: the hub's on a remote (§3.15), else `holds.saver`. An armed one doesn't (Q1). */
fun MainUiState.runHoldsSaver(): Boolean = hubRunHolds()?.saver == true || recipeRun.view?.holds?.saver == true

/** A firmware flash waits: `holds.flashBlocked`. */
fun MainUiState.runBlocksFlash(): Boolean = recipeRun.view?.holds?.flashBlocked == true

/** The run holds the screen on: the hub's on a remote, else the core's answer (#636). */
fun MainUiState.runHoldsScreen(): Boolean = hubRunHolds()?.screen == true || recipeRun.holdsScreen

/**
 * The recipe runner's controller (recipes-unified §3.2–§3.14, R12; web's
 * `RecipeRun`): the core's [RecipeRunView], and the
 * actions a person takes. Every number and every line is the core's; this
 * routes an action to the right core entry, feeds the hand steps their
 * readings and ticks, and maps the run's holds to their surfaces.
 *
 * - **Routing.** Back, Redo and Mark done go to the runner's entry; Start
 *   on a machine step to `recipe_action` (`startMachine`, the Coffee
 *   button's path, #808), and so do Skip, End, Pause and Resume there;
 *   Detach to the detach entry; every other action is a hand input. All through the route's one cut
 *   ([LibraryController.recipeHandInput] and friends), so each checkpoint is
 *   durable before the next input.
 * - **Inputs that would be refused are not sent:** a refusal of a hand
 *   input can't be told from a lost reply, which stops the route until a
 *   restart. Start's refusal is only a message (it changes no checkpoint).
 * - **Readings and ticks** ([onReading], [pump]): the readings of the scale
 *   the run weighs on (the view's `weighsOn`, #877) while a hand step is
 *   armed on a pour or running, at most every [FEED_INTERVAL_MS]; a tick when the core asks (`nextWakeMs`), on
 *   any step, so a run left on a machine step times out too.
 * - **Role** ([followRole]): the route opens when this device first holds its
 *   own runs ([ownsRuns]), at boot or once it stops being a remote. While it
 *   is a remote or a replay it has no view, no holds and takes no input.
 *   After a time as a remote the route reopens from the history, so a run
 *   left in progress comes back by the rules of a relaunch.
 * - **Holds** ([refresh]): the screen hold and its timed end, and the
 *   keep-alive leg with its bounded wake lock (session-holder §7.8). The
 *   saver, the firmware flash and the pick lock read the view in
 *   [MainUiState] ([runHoldsSaver], [runBlocksFlash], [guidedBrewHolds]).
 */
internal class RecipeRunController(
    private val scope: CoroutineScope,
    private val bridge: CremaBridge,
    private val lane: CoreLane,
    private val library: LibraryController,
    private val uiFlow: StateFlow<MainUiState>,
    private val updateUi: ((MainUiState) -> MainUiState) -> Unit,
    /**
     * The doc-JSON seam: the unified recipe doc for a recipe id, or null
     * when it can't run here ([coffee.crema.brew.RecipeLibraryStore.docJson]).
     */
    @Volatile var recipeDocJson: (String) -> String?,
    /** The scale a recipe weighs on, by its id. */
    private val recipeWeighsOn: (String) -> DeviceRole,
    /** Whether a scale role is connected now (for [RecipeScale.armScales]). */
    private val scaleConnected: (DeviceRole) -> Boolean,
    /** The keep-alive leg and its wake-lock end (monotonic ms; null: none). Main thread. */
    private val keepAlive: (active: Boolean, lockUntil: Long?) -> Unit,
    /** Play a cue: `approach`, `boundary`, `step` or `done`. */
    private val cue: (String) -> Unit,
    private val notify: (String) -> Unit,
    /** The run changed: what is read beside it (its next Steam step) may have too. */
    private val runChanged: () -> Unit = {},
    /** A recipe's steps as saved ([coffee.crema.ui.recipes.RecipeDocEdits.previewSteps]). */
    private val storedSteps: (String) -> List<StepView>? = { null },
    private val log: (String) -> Unit,
    private val monoClock: () -> Long = SystemClock::elapsedRealtime,
    private val wallClock: () -> Long = System::currentTimeMillis,
) {
    private fun state(): RecipeRunUi = uiFlow.value.recipeRun

    private fun update(transform: (RecipeRunUi) -> RecipeRunUi) =
        updateUi { it.copy(recipeRun = transform(it.recipeRun)) }

    /** One action or fed input at a time; the cut serializes the rest. */
    private val ops = Mutex()

    /** The core's monotonic clock never goes back (an input behind it is refused). */
    @Volatile private var lastMono = 0L
    private fun mono(): Long = synchronized(this) { maxOf(monoClock(), lastMono).also { lastMono = it } }

    /** The boot failed: stopped for this session. */
    @Volatile private var bootFailed = false

    // ── Boot ─────────────────────────────────────────────────────────────

    /** This session replays a capture until a restart, whatever the setting says since. */
    @Volatile private var replayedAtBoot = false

    /**
     * Once startup has loaded, open the route when this device holds its own
     * runs ([followRole]), or say why recipes are off ([RecipesOff]).
     */
    suspend fun boot() {
        library.awaitRows()
        replayedAtBoot = uiFlow.value.multiDevice.replayPrimary
        val off = library.recipesOff
        update { it.copy(booted = true, off = off) }
        if (off != null) log("Recipes are off: $off") else followRoles()
    }

    /**
     * The history was tried again, or recovered: recipes come back in place
     * once it can hold them, in the order of a start. First what waits in the
     * inbox is written; if that fails, recipes stay off and the next try does
     * it. Then the route opens, once nothing runs on the machine.
     */
    suspend fun historyOpened() {
        if (!state().booted || state().off == null || returning?.isActive == true) return
        // A remote's or a replay's own runs are opened, and recovered, when they are its own again.
        val off = library.recipesOff ?: RecipesOff.ShotWaits.takeIf { uiFlow.value.ownsRuns && !library.recoverRecipeCaptures() }
        if (off != null) return update { it.copy(off = off) }
        returning = scope.launch {
            if (uiFlow.value.machineTaken()) {
                update { it.copy(off = RecipesOff.MachineBusy) }
                uiFlow.first { !it.machineTaken() }
            }
            // It may have closed meanwhile.
            val now = library.recipesOff
            update { it.copy(off = now) }
            if (now == null) followRoles()
        }
    }

    /** [historyOpened]'s wait for the machine. */
    private var returning: Job? = null

    private fun followRoles() {
        // Posted, not immediate: a mode switch sets the role, the mirror and
        // the core's read-only flag in one turn of the main thread, and the
        // route opens only on a core that is no mirror any more.
        scope.launch(Dispatchers.Main) {
            uiFlow.map { it.ownsRuns }.distinctUntilChanged().collect { followRole(it) }
        }
    }

    /** Open the route (journal recovery and resume first) when this device
     *  first [owns] its runs. After that, let the run go when it no longer
     *  does, and have the route reopen from the history when it does again:
     *  the run comes back as after a relaunch, by the same rules. */
    private suspend fun followRole(owns: Boolean) {
        when {
            !owns -> release()
            bootFailed || replayedAtBoot -> Unit
            // Not awaited: pairing again must not wait for it.
            library.recipeRouteReadyNow -> reopening = scope.launch {
                library.reopenRecipeRoute()
                released = false
                // A read that crossed the release may have left its own here.
                synchronized(viewLock) { lastViewRaw = null }
                refresh()
            }
            else -> openRoute()
        }
    }

    /** A failure stops the runner: a capture may be waiting to be recovered. */
    private suspend fun openRoute() {
        try {
            library.enableRecipeRoute(mono(), wallClock())
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            if (!uiFlow.value.ownsRuns) {
                // Paired meanwhile: opened once this device is its own again.
                log("Recipe route not opened on a remote: ${e.message}")
                return
            }
            bootFailed = true
            log("Recipe boot failed: ${e.message}")
            notify("Recipes couldn't start. Restart Crema to recover them.")
            update { it.copy(stopped = true) }
            return
        }
        refresh()
        pumpJob = scope.launch { pump() }
    }

    /** The route is open and the runner may take input. */
    private fun ready(): Boolean = uiFlow.value.runsRecipes && !released && !bootFailed && library.recipeRouteReadyNow

    /** The core still has the run from before this device was a remote: it
     *  isn't shown and takes no input until the route has reopened. */
    @Volatile private var released = false
    private var reopening: Job? = null

    // ── The view and the holds ──────────────────────────────────────────

    private val viewLock = Any()
    /** The last live view's run, name and clock: a Done card's total time. */
    private var lastLive: RecipeRunView? = null
    private var lastViewRaw: String? = null
    private var lastStopped = false
    private var lastKeep: Pair<Boolean, Long?>? = null
    private var screenJob: Job? = null

    /** The live run and its step as last read, an input or not; null when none is live. */
    private var cuedRun: Pair<String, String?>? = null

    /** The cue still to play: the core's approach or boundary, or what the view read since says. */
    private val dueCue = AtomicReference<String?>(null)

    /** After a core output (the lane) or a delivery round: the view may have changed. */
    fun afterCoreOutput() {
        if (state().booted && library.recipeRouteReadyNow) refresh()
    }

    /** Not this device's runs now: nothing of one shows or holds here. Its
     *  last checkpoint stays in the history, for when it is again. */
    private fun release() {
        reopening?.cancel()
        released = library.recipeRouteReadyNow
        synchronized(viewLock) { lastViewRaw = null; cuedRun = null }
        dueCue.set(null)
        pendingReading.set(null)
        lastFedWeight = null
        armedOverFed = 0
        update { it.copy(view = null, holdsScreen = false, pickLock = null, save = null) }
        applyHolds()
    }

    /** The run a hub armed that Undo still takes back; null for none. */
    internal fun offerHeadlessUndo(runId: String?) = update { it.copy(headlessUndo = runId) }

    /** Re-read the core's view, and map its holds. Any thread. */
    fun refresh() {
        if (!uiFlow.value.runsRecipes || released) return
        val changed = publishView()
        playDueCue()
        if (!changed) return
        runChanged()
        applyHolds()
        wake.trySend(Unit)
    }

    /**
     * What moving to [view] cues, as web's `#cueRecipe` and v0.13.0's guided
     * brew: `done` when the run completes, `step` when it moves to a later
     * step, in place of the core's own cue for the same input (a boundary is
     * a step that holds). A run ended early, one just armed and one restored
     * at a start cue nothing. Under [viewLock].
     */
    private fun cueMove(view: RecipeRunView?) {
        val was = cuedRun
        cuedRun = view?.takeIf(::runLive)?.let { it.runId!! to it.current }
        if (was == null) return
        when {
            view?.done?.runId == was.first -> dueCue.set("done")
            cuedRun?.first != was.first -> dueCue.set(null)
            view?.current != was.second && view?.current != view?.steps?.firstOrNull()?.id -> dueCue.set("step")
        }
    }

    /** One cue for each input: heard, felt and shown from here, whatever page is open. */
    private fun playDueCue() {
        val kind = dueCue.getAndSet(null) ?: return
        cue(kind)
        // A finished run has its Done card.
        if (kind != "done") update { it.copy(stepCue = StepCue(kind, SystemClock.elapsedRealtime())) }
    }

    /** Read and published under one lock, so a view read earlier never lands
     *  on one read later. False when it is as shown. */
    private fun publishView(): Boolean = synchronized(viewLock) {
        val raw = runCatching { bridge.recipeRunViewJson() }.getOrElse { return false }
        val stopped = bootFailed
        // Before the run's own change: a machine flow moves the lock alone.
        val lock = gatePickLock(bridge::pickJson)
        if (lock != state().pickLock) updateUi { if (!it.ownsRuns) it else it.copy(recipeRun = it.recipeRun.copy(pickLock = lock)) }
        if (raw == lastViewRaw && stopped == lastStopped) return false
        lastViewRaw = raw
        lastStopped = stopped
        val view = runCatching { coreJson.decodeFromString(RecipeRunView.serializer().nullable, raw) }
            .getOrElse { e -> log("Recipe view unreadable: ${e.message}"); return false }
        cueMove(view)
        val before = lastLive
        if (runLive(view)) lastLive = view
        val finished = finishedAfter(state().finished, before, view, wallClock(), closedRun)
        updateUi {
            // A role change since the read has let the run go.
            if (!it.ownsRuns) it
            else it.copy(recipeRun = it.recipeRun.copy(view = view, stopped = stopped, holdsScreen = screenHeld(view), finished = finished))
        }
        true
    }

    /** The run whose Done card the person closed. */
    @Volatile private var closedRun: String? = null

    /** Close the Done card (its runner view comes back). */
    fun dismissFinished() {
        closedRun = state().finished?.card?.runId ?: closedRun
        update { it.copy(finished = null) }
    }

    /** [recipeId] was picked, or a profile (null): another recipe's Done card is over, and stays so when it's picked again. */
    fun dismissFinishedOfOther(recipeId: String?) {
        if (state().finished?.let { recipeId == null || it.recipeId != recipeId } == true) dismissFinished()
    }

    /** `holds.screen`, or a timed hold (Q1's armed start-on-first-pour) not yet over. */
    private fun screenHeld(view: RecipeRunView?): Boolean {
        val holds = view?.holds ?: return false
        val until = holds.screenUntilMs
        return holds.screen || (until != null && wallClock() < until)
    }

    /** The shown view's holds, read on the main thread: whichever call lands last applies the newest. */
    private fun applyHolds() {
        scope.launch(Dispatchers.Main.immediate) {
            // As the update: a role change since has let the run go.
            val holds = state().view?.holds?.takeIf { uiFlow.value.ownsRuns }
            val until = holds?.screenUntilMs
            val keep = holds?.keepAlive == true
            // Bounded like the headless window: a timed lock that the run's
            // progress renews, never past the core's 20-minute timeout plus the
            // window's slack; rounded to the minute so it re-arms rarely.
            val lock = if (keep) roundUpToMinute(monoClock() + RUN_LOCK_MS) else null
            screenJob?.cancel()
            screenJob = until?.let { at ->
                val left = at - wallClock()
                if (left <= 0) null else scope.launch {
                    delay(left)
                    update { it.copy(holdsScreen = screenHeld(it.view)) }
                }
            }
            val next = keep to lock
            if (next != lastKeep) {
                lastKeep = next
                keepAlive(keep, lock)
            }
        }
    }

    // ── Arming and actions ───────────────────────────────────────────────

    /**
     * Arm [recipeId] for this cup from the doc-JSON seam. False when it can't
     * run here (no doc, a blocking issue, a run in progress, a flow on the
     * machine), with a message, which [tell] shows: here, or on the remote
     * that picked it (#859). For a [headless] source it goes through the
     * core's arm-only entry, which can start nothing (#865).
     */
    suspend fun arm(
        recipeId: String,
        startOnPour: Boolean = true,
        headless: HeadlessArm? = null,
        tell: (String) -> Unit = notify,
    ): Boolean = userOp(tell) {
        val s = uiFlow.value
        if (s.recipeRun.live) return@userOp refuse("Finish the current recipe first", tell)
        val doc = recipeDocJson(recipeId) ?: return@userOp refuse("This recipe can't run here.", tell)
        blockingIssue(doc)?.let { return@userOp refuse(it, tell) }
        val mono = mono()
        val wall = wallClock()
        val arm = armJson(s, startOnPour, recipeWeighsOn(recipeId))
        // A flow on the DE1: the core refuses the arm with a message ("Finish
        // steaming first"), and the route goes on (#1064).
        // Asked in the turn of the arm: nothing below waits before it.
        headless?.refusal()?.let { return@userOp refuse(it, tell) }
        val refusal = library.armRecipe(if (headless == null) bridge::recipeArmLocalOutcomeJson else bridge::recipeArmHeadlessJson) {
            buildJsonObject {
                putJsonObject("at") { put("monoMs", mono); put("wallMs", wall) }
                put("recipe", kotlinx.serialization.json.Json.parseToJsonElement(doc))
                headless?.let { put("source", it.source.string) }
                put("arm", arm)
                putJsonObject("validation") {}
                put("shotProfiles", shotProfiles(doc))
            }.toString()
        }
        refusal?.let { return@userOp refuse(it, tell) }
        true
    }

    /**
     * The foot's one Start (#1060): arm [recipeId] and start it in the same
     * tap. A machine first step's Start goes to the machine, as the Coffee
     * button's does. False when either was refused (with its message), or the
     * tap is no longer [wanted] once it is armed.
     */
    suspend fun armAndStart(recipeId: String, wanted: () -> Boolean = { true }): Boolean {
        if (!arm(recipeId)) return false
        refresh()
        // Another recipe may have been picked, or the run begun, while it armed.
        val armed = state().view?.takeIf { it.recipeId == recipeId && it.phase == RunPhase.Armed } ?: return false
        return wanted() && act(RunActionKind.Start, pressed = armed.press)
    }

    /**
     * Each Shot step's profile, frozen at arm (§3.5): the body its Start
     * runs, by step id: the first the library has of those the core gives
     * for it ("the bean's profile" follows the active bag). A step with none
     * of them has its Start refused.
     */
    internal fun shotProfiles(doc: String): JsonObject = buildJsonObject {
        val input = buildJsonObject {
            put("doc", coreJson.parseToJsonElement(doc))
            put("profiles", coreJson.encodeToJsonElement(coffee.crema.core.DrinkProfiles.serializer(), drinkProfiles(uiFlow.value)))
        }
        val ids = runCatching { coreJson.parseToJsonElement(coffee.crema.core.recipeCall("shot_profile_ids", input.toString())).jsonObject }
            .getOrElse { e -> log("Reading the shot's profile failed: ${e.message}"); null }
        ids?.forEach { (stepId, from) ->
            val body = from.jsonArray.firstNotNullOfOrNull { library.profileJson(it.jsonPrimitive.content) } ?: return@forEach
            put(stepId, coreJson.parseToJsonElement(body))
        }
    }

    /** [shotProfiles] of [doc] for the picked recipe; null until every profile is read. */
    internal fun pickedProfiles(doc: String): JsonObject? = if (library.profilesKnown()) shotProfiles(doc) else null

    /**
     * What the selection gives the run's Shot steps now, which every Start
     * brings: a pick just made may still wait for the lane, and the Start must
     * not run the one before it (#1488).
     */
    internal fun startProfiles(): JsonObject? {
        val recipeId = state().view?.recipeId ?: return null
        val profiles = recipeDocJson(recipeId)?.let(::pickedProfiles) ?: return null
        return buildJsonObject { put("recipeId", recipeId); put("shotProfiles", profiles) }
    }

    /** Recipe [recipeId] as it would start now, with this cup's dose; null when the core can't say. */
    fun readyView(recipeId: String): RecipeRunView? {
        val s = uiFlow.value
        return runCatching {
            val doc = recipeDocJson(recipeId) ?: return null
            val request = buildJsonObject {
                put("doc", kotlinx.serialization.json.Json.parseToJsonElement(doc))
                put("shotProfiles", shotProfiles(doc))
                putJsonObject("units") { put("weight", s.weightUnit); put("temp", s.tempUnit) }
            }
            coreJson.decodeFromString(RecipeRunView.serializer(), bridge.recipeReadyViewJson(request.toString()))
        }.getOrElse { e -> log("Recipe unreadable: ${e.message}"); null }
    }

    /**
     * What the next Shot step of [recipeId] would start with now: its own
     * profile and this cup's values, not the profile picked on Brew. Null with
     * no shot to come, on a remote, and when the core can't say: then no curve
     * shows. A pure read.
     */
    fun shotPreview(recipeId: String): RecipeShot? {
        val s = uiFlow.value
        if (s.mirror != null) return null
        return runCatching {
            val doc = recipeDocJson(recipeId) ?: return null
            val request = buildJsonObject {
                put("doc", kotlinx.serialization.json.Json.parseToJsonElement(doc))
                put("shotProfiles", shotProfiles(doc))
                put("defaults", coreJson.encodeToJsonElement(coffee.crema.core.BrewDefaults.serializer(), s.brewDefaults()))
            }
            val answer = coreJson.decodeFromString<coffee.crema.core.RecipeShotPreview?>(bridge.recipeShotPreviewJson(request.toString())) ?: return null
            RecipeShot(answer.stepId, coreJson.decodeFromJsonElement(coffee.crema.profiles.CremaProfile.serializer(), answer.profile), answer.cup)
        }.getOrElse { e -> log("Recipe shot unreadable: ${e.message}"); null }
    }

    /**
     * The dial of [recipeId]'s Shot step [stepId]: its profile's, with the
     * step's own temperature and pre-infusion in it and nothing of this cup's.
     * Null while the profile isn't known. A pure read.
     */
    fun shotDial(recipeId: String, stepId: String): BrewDial? {
        fun dial(profile: String) = brewDialOf(profile, coreJson, { coffee.crema.core.brewTempRange(it) }, { coffee.crema.core.preinfusionDial(it) })
        return runCatching {
            val doc = recipeDocJson(recipeId) ?: return null
            val profile = shotProfiles(doc)[stepId]?.toString() ?: return null
            val step = coreJson.parseToJsonElement(doc).jsonObject["steps"]?.jsonArray?.map { it.jsonObject }?.find { it["id"]?.jsonPrimitive?.content == stepId } ?: return null
            fun own(field: String) = (step[field] as? JsonPrimitive)?.content?.toDoubleOrNull()
            val changes = buildJsonObject {
                own("tempOffsetC")?.let { offset -> put("brewTemp", (dial(profile) ?: return null).anchor + offset) }
                own("preinfS")?.let { put("preinf", it) }
            }
            dial(coffee.crema.core.effectiveCremaProfile(profile, changes.toString()))?.copy(of = "recipe")
        }.getOrElse { e -> log("The shot's dial is unreadable: ${e.message}"); null }
    }

    /** This cup's dose for the hand brew on Brew, and its shot: the run's, else the picked recipe's, with its steam. */
    fun cupValues(): RecipeCupValues {
        if (!ready()) return RecipeCupValues()
        val run = state().view?.takeIf { runArmedOrLive(it) }
        val view = run ?: uiFlow.value.selectedRecipeId()?.let(::readyView) ?: return RecipeCupValues()
        val steam = if (run != null || view.shot == null) null else readyCupSteam(view, storedSteps(view.recipeId))
        return RecipeCupValues(view.brewDose?.let { BrewDose(view.recipeId, it) }, view.shot?.let { CupShot(view.recipeId, it) }, steam)
    }

    /** The arm's plan: the recipe's scale when it is connected, the units, start on the first pour. */
    internal fun armJson(s: MainUiState, startOnPour: Boolean, weighsOn: DeviceRole): JsonObject = buildJsonObject {
        putJsonObject("cup") {
            putJsonArray("scales") { RecipeScale.armScales(weighsOn, scaleConnected).forEach { add(JsonPrimitive(it.string)) } }
        }
        putJsonObject("units") { put("weight", s.weightUnit); put("temp", s.tempUnit) }
        put("startOnPour", startOnPour)
        put("sensorLagMs", 0)
    }

    /** The first issue that stops [doc] running, from the core's validator; null when none. */
    private fun blockingIssue(doc: String): String? = runCatching {
        val input = """{"doc":$doc,"facts":{}}"""
        coreJson.decodeFromString(ListSerializer(RecipeIssue.serializer()), coffee.crema.core.recipeCall("validate_recipe", input))
            .firstOrNull { it.tier != IssueTier.Info }?.text
    }.getOrElse { "This recipe can't run here." }

    /** The run and step a tap now is for. */
    fun press(): RunPress? = state().view?.press

    /**
     * Take [kind] on the run: on [stepId], or on the step it lands on. Back,
     * Redo and Mark done go to the runner's entry; Start on a machine step to
     * [startMachine]; Detach to [detach]; the rest as a hand input. False
     * when refused (with a message) or when it didn't land. With [pressed],
     * the run and step a button showed, a press that lands after the run
     * moved on does nothing.
     */
    suspend fun act(kind: RunActionKind, stepId: String? = null, pressed: RunPress? = null): Boolean {
        if (kind == RunActionKind.Detach) return detach()
        val view = state().view ?: return false
        val step = stepId?.let { id -> view.steps.firstOrNull { it.id == id } } ?: view.activeStep()
        if (kind == RunActionKind.StartMachine || (kind == RunActionKind.Start && step?.startsWithRun == true)) {
            return startMachine(step?.id, pressed)
        }
        val shown = pressed ?: view.press
        // A tap never waits for a save: what it changes queues behind
        // what waits (X66).
        return userOp { take(kind, stepId, shown) }
    }

    /** Send [kind] to the core, for the run and step [shown]. */
    private suspend fun take(kind: RunActionKind, stepId: String?, shown: RunPress): Boolean {
        val v = state().view ?: return false
        if (shown != v.press) return refuse(MOVED_ON)
        val runId = v.runId ?: return false
        val target = stepId?.let { id -> v.steps.firstOrNull { it.id == id } } ?: v.activeStep()
        if (kind in RUNNER_ACTIONS) {
            if (target == null || !runnerAllowed(target, kind)) return refuse("Not on this step")
            return applyOrRefuse(library.recipeRunnerAction(runId, target.id, kind.string, mono(), wallClock()))
        }
        // A flow on the DE1: the core refuses these with a message ("Finish
        // steaming first"), and the route goes on (#1064).
        if (target == null || !handAllowed(v, target, kind)) return refuse("Not on this step")
        // Skip, End, Pause and Resume on a machine step are the runner's
        // (`recipe_action`); on a hand step, every one is a hand input.
        if (target.group == StepGroup.Machine && kind in MACHINE_STEP_ACTIONS && runLive(v)) {
            return applyOrRefuse(library.recipeMachineStepAction(runId, target.id, kind.string, mono(), wallClock()))
        }
        // Start moves a recipe onto its first step, a Steam step too.
        if (target.group != StepGroup.Hand && kind != RunActionKind.Start) return refuse("Not on this step")
        val action = buildJsonObject {
            put("runId", runId)
            // The step shown: the core refuses the tap if the run has
            // left it since.
            if (kind != RunActionKind.Start) put("stepId", target.id)
            put("action", kind.string)
        }
        val input = buildJsonObject { put("kind", "action"); put("action", action) }
        return applyOrRefuse(library.recipeHandInput(input, mono(), wallClock()) { if (kind == RunActionKind.Start) startProfiles() else null })
    }

    /**
     * A remote's tap on this hub's run (§7.1), as its frame: the core checks
     * its run, step and age, and applies it. [tell] gets why not.
     */
    suspend fun relayedTap(method: String, args: String, tell: (String) -> Unit): Boolean = userOp(tell) {
        val result = library.recipeRelayedTap(method, args, ::startProfiles) { mono() to wallClock() }
        (result["refused"] as? JsonPrimitive)?.content?.let { return@userOp refuse(it, tell) }
        applyResult(result)
        true
    }

    /** Set Steam step [stepId] of run [runId] for this cup; null goes back to the recipe's (#1207). */
    suspend fun setSteamStep(runId: String, stepId: String, set: RelaySteamStepSet?): Boolean = userOp {
        val to = when (set) {
            null -> kotlinx.serialization.json.JsonNull
            is RelaySteamStepSet.MilkG -> buildJsonObject { put("milkG", set.grams.toInt()) }
            is RelaySteamStepSet.SteamS -> buildJsonObject { put("steamS", set.seconds.toInt()) }
        }
        applyOrRefuse(library.recipeSetSteamStep(runId, stepId, to, mono(), wallClock()))
    }

    // ── Brew's Save (#1390) ──────────────────────────────────────────────

    /** [block] in its turn with the taps on the run. */
    suspend fun <T> inTurn(block: suspend () -> T): T = ops.withLock { block() }

    /** The armed recipe as stored, with this cup's values in it; null when
     *  Save has nothing for a recipe. [done]: with what the cup that is Done was
     *  made with instead (#1494). On the lane, with the cup it is read with. */
    fun recipeToSave(done: Boolean = false): coffee.crema.core.QuickSaveRecipe? {
        if (!ready()) return null
        // A typed dose needs no run: the recipe only has to be picked (#1215).
        return listOfNotNull(state().view?.recipeId, uiFlow.value.selectedRecipeId()).distinct().firstNotNullOfOrNull { toSave(it, done) }
    }

    private fun toSave(recipeId: String, done: Boolean): coffee.crema.core.QuickSaveRecipe? {
        val doc = recipeDocJson(recipeId) ?: return null
        return runCatching {
            val request = buildJsonObject { put("recipe", coreJson.parseToJsonElement(doc)) }
            val plan = if (done) bridge.recipeDoneSaveJson(request.toString()) else bridge.recipeQuickSaveJson(request.toString())
            coreJson.decodeFromString(coffee.crema.core.QuickSaveRecipe.serializer().nullable, plan)
        }.getOrElse { e -> log("Reading what Save writes failed: ${e.message}"); null }
    }

    /** The library holds [doc] now, by a Save planned with [cup] or by its
     *  Undo: this cup runs on as it is, the next one is [doc]. [inTurn]. */
    suspend fun recipeSaved(doc: String, cup: kotlinx.serialization.json.JsonElement, undo: Boolean) {
        // With no run armed, the core has the recipe from the pick alone.
        if (((cup as? JsonObject)?.get("runId") as? JsonPrimitive)?.content.isNullOrEmpty()) return
        try {
            val request = buildJsonObject {
                put("recipe", coreJson.parseToJsonElement(doc))
                putJsonObject("validation") {}
                put("shotProfiles", shotProfiles(doc))
                put("cup", cup)
                put("undo", undo)
            }
            applyOrRefuse(library.recipeSaved(request, mono(), wallClock()))
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            failed(e, notify)
        } finally {
            refresh()
            runChanged()
        }
    }

    /** Start the step's machine flow (§3.7): the core's own start, as the Coffee button. */
    private suspend fun startMachine(stepId: String?, pressed: RunPress?): Boolean = userOp {
        val s = uiFlow.value
        val v = s.recipeRun.view ?: return@userOp false
        if (pressed != null && pressed != v.press) return@userOp refuse(MOVED_ON)
        val runId = v.runId ?: return@userOp false
        val step = stepId?.let { id -> v.steps.firstOrNull { it.id == id } } ?: v.activeStep()
        if (step == null || step.group != StepGroup.Machine || step.id != v.activeStep()?.id || v.phase !in START_PHASES) {
            return@userOp refuse("Not on this step")
        }
        // A flow on the DE1 or a shot starting: the core refuses it ("Finish
        // steaming first", "A shot is already starting"), a message only.
        val result = library.recipeStartMachine(runId, step.id, mono(), wallClock(), ::startProfiles)
        (result["refused"] as? JsonPrimitive)?.content?.let { return@userOp refuse(it) }
        applyResult(result)
        true
    }

    /** "↺ Not part of this recipe" (§3.9): the offered step's flow leaves the run. */
    suspend fun detach(): Boolean = userOp {
        val view = state().view ?: return@userOp false
        val offer = view.detachOffer ?: return@userOp false
        if (wallClock() >= offer.untilMs) return@userOp refuse("Too late to take it out of this recipe")
        // The core takes it only on the run still open (a finished run's
        // offer is refused).
        if (!detachTakes(view)) return@userOp refuse("That run has ended")
        val shotId = library.historyRows().firstOrNull { row ->
            val run = row.run as? JsonObject
            run?.get("runId")?.jsonPrimitive?.content == offer.runId && run["stepId"]?.jsonPrimitive?.content == offer.stepId
        }?.id ?: return@userOp refuse("Couldn't find that shot")
        val result = library.recipeDetach(offer.runId, offer.stepId, shotId, mono(), wallClock())
        (result["refused"] as? JsonPrimitive)?.content?.let { return@userOp refuse(it) }
        // Its curve is no longer this drink's.
        updateUi { if (it.recipeRun.shotRunId == offer.runId) it.copy(recipeRun = it.recipeRun.copy(shotRunId = null)) else it }
        notify("Taken out of this recipe")
        true
    }

    /**
     * Decide the pick [request] and end the run it leaves (`commit_pick`,
     * X69). Allowed, the caller makes the selection next, in the same turn.
     * Main thread; it waits for nothing.
     */
    internal fun commitPick(request: coffee.crema.core.PickRequest): PickAnswer {
        if (!ready()) {
            // No route takes what ending a run changes: only a pick that ends none goes.
            val verdict = pickVerdict(request, bridge::pickJson)
            val ends = (verdict as? coffee.crema.core.PickVerdict.Allowed)?.content?.runEffect is coffee.crema.core.RunEffect.Ended
            return if (ends) PickAnswer.Refused(HUB_RECIPE_BUSY) else pickAnswer(verdict)
        }
        return try {
            val result = library.commitPick(pickRequestJson(request), mono(), wallClock())
            applyResult(result)
            pickAnswer(result)
        } catch (e: Exception) {
            log("Pick failed: ${e.message}")
            PickAnswer.Refused(HUB_RECIPE_BUSY)
        } finally {
            refresh()
        }
    }

    /** A cup change on an attributed run is checkpointed with the run, so a restart resumes both. */
    fun checkpointSoon() {
        if (!ready() || !bridge.recipeAttributedActive()) return
        // One queued at a time: a burst of cup changes takes one cut.
        if (!checkpointQueued.compareAndSet(false, true)) return
        scope.launch {
            ops.withLock {
                checkpointQueued.set(false)
                // Queued behind what waits, never dropped while a save waits (X66).
                runCatching { library.recipeCheckpoint(mono(), wallClock()) }
                    .onFailure { e -> if (e is CancellationException) throw e else log("Recipe checkpoint failed: ${e.message}") }
                refresh()
            }
        }
    }

    private val checkpointQueued = java.util.concurrent.atomic.AtomicBoolean(false)

    private fun refuse(message: String, tell: (String) -> Unit = notify): Boolean {
        tell(message)
        return false
    }

    /** Run one user action under [ops], with the buttons waiting. */
    private suspend fun userOp(tell: (String) -> Unit = notify, block: suspend () -> Boolean): Boolean {
        if (!ready()) {
            notHere()?.let(tell)
            return false
        }
        return ops.withLock {
            update { it.copy(busy = true) }
            try {
                block()
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                failed(e, tell)
                false
            } finally {
                update { it.copy(busy = false) }
                refresh()
                // Also when the view reads the same: 130 g set on a 130 g step.
                runChanged()
            }
        }
    }

    /** Why this device runs no recipe of its own now, or null when it does. */
    private fun notHere(): String? {
        val s = uiFlow.value
        return when {
            !s.recipeRun.booted -> null
            s.mirror != null || s.multiDevice.proxyRole == "secondary" -> "This device is paired to ${s.remoteHubLabel()}. Your own recipes run here once it’s unpaired."
            s.multiDevice.replayPrimary -> "Recipes don’t run during a replay."
            replayedAtBoot -> "Restart Crema to run recipes after a replay."
            s.recipesOffLine() != null -> s.recipesOffLine()
            released -> HUB_RECIPE_BUSY
            else -> null
        }
    }

    private fun failed(e: Exception, tell: (String) -> Unit) {
        log("Recipe input failed: ${e.message}")
        tell(HUB_RECIPE_BUSY)
    }

    /** Apply [result], or show the core's refusal (it changed nothing); whether it was applied. */
    private fun applyOrRefuse(result: JsonObject): Boolean {
        (result["refused"] as? JsonPrimitive)?.content?.let { return refuse(it) }
        applyResult(result)
        return true
    }

    /** A transition's ordinary output goes to the core lane; its cue plays with the view read next ([refresh]). */
    private fun applyResult(result: JsonObject) {
        (result["output"] as? JsonObject)?.let { out ->
            val events = out["events"] as? JsonArray
            val commands = out["commands"] as? JsonArray
            if (!events.isNullOrEmpty() || !commands.isNullOrEmpty()) lane.deliver(out.toString())
        }
        (result["events"] as? JsonArray).orEmpty().forEach { e ->
            val o = e as? JsonObject ?: return@forEach
            if (o["kind"]?.jsonPrimitive?.content == "cue") o["cue"]?.jsonPrimitive?.content?.let(dueCue::set)
        }
    }

    // ── Readings and ticks ───────────────────────────────────────────────

    private data class Reading(val role: DeviceRole, val weightG: Float, val flowGS: Float?)

    private val pendingReading = AtomicReference<Reading?>(null)

    /** Test seam: the pump has a reading to take for the run's step, which it
     *  does once its spacing's delay has passed. */
    @androidx.annotation.VisibleForTesting
    internal val readingWaitsForTest: Boolean
        get() = pendingReading.get() != null && ready() && state().view?.activeStep() != null

    /** Test seam: a tap or a reading is with the core, on a thread of its own. */
    @androidx.annotation.VisibleForTesting
    internal val inputTakenForTest: Boolean get() = ops.isLocked

    private val wake = Channel<Unit>(Channel.CONFLATED)
    private var pumpJob: Job? = null
    private var lastFedWeight: Float? = null

    /** Readings over the pour threshold fed in a row while armed. */
    private var armedOverFed = 0

    /** The scale the run weighs on; the brew scale with no run. */
    private fun weighsOn(view: RecipeRunView?): DeviceRole = view?.weighsOn ?: DeviceRole.CupScale

    /** A scale reading (the lane): kept for the pump when it is the scale the run weighs on. */
    fun onReading(role: DeviceRole, weightG: Float, flowGS: Float?) {
        if (!uiFlow.value.runsRecipes || role != weighsOn(state().view)) return
        pendingReading.set(Reading(role, weightG, flowGS))
        wake.trySend(Unit)
    }

    /** Feed the hand step: the latest reading, else a tick the core asked for. */
    private suspend fun pump() {
        var skippedWake: Long? = null
        while (true) {
            // A wake this couldn't feed (a machine step, a flow) waits for
            // the next change instead of polling.
            val wakeAt = state().view?.nextWakeMs?.takeIf { it != skippedWake }
            val due = wakeAt?.let { (it - monoClock()).coerceAtLeast(0) }
            if (due == null) wake.receive() else withTimeoutOrNull(due) { wake.receive() }
            if (!feed()) skippedWake = state().view?.nextWakeMs?.takeIf { it <= monoClock() }
            delay(FEED_INTERVAL_MS)
        }
    }

    /** Feed one input; false when one was due and couldn't be fed. */
    private suspend fun feed(): Boolean {
        val s = uiFlow.value
        val view = s.recipeRun.view ?: return true
        val step = view.activeStep() ?: return false
        // A tick reaches any step (the run's timeout); only a hand step
        // takes readings. While a flow runs on the DE1 the core refuses
        // both, changing nothing (#1064). Neither waits for a save (X66).
        if (!ready()) return false
        val mono = mono()
        val reading = pendingReading.getAndSet(null)?.takeIf { step.group == StepGroup.Hand && it.role == weighsOn(view) }
        val input = when {
            reading != null && wantsReading(view, reading) -> buildJsonObject {
                put("kind", "reading")
                put("role", reading.role.string)
                put("weightG", reading.weightG)
                reading.flowGS?.let { put("flowGS", it) }
            }
            view.nextWakeMs?.let { it <= mono } == true -> buildJsonObject { put("kind", "tick") }
            else -> return true
        }
        if (!ops.tryLock()) return true
        try {
            val result = library.recipeHandInput(input, mono, wallClock())
            if (result["refused"] != null) return false
            if (reading != null && input["kind"]?.jsonPrimitive?.content == "reading") {
                lastFedWeight = reading.weightG
                armedOverFed = if (reading.weightG >= POUR_THRESHOLD_G) armedOverFed + 1 else 0
            }
            applyResult(result)
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            log("Recipe reading not fed: ${e.message}")
        } finally {
            ops.unlock()
            refresh()
        }
        return true
    }

    /**
     * Running, every reading counts (the core records at 4 Hz). Armed to
     * start on the first pour: a reading that moved, or the second over the
     * pour threshold in a row (the core starts on two); a cup sitting on the
     * scale takes no cut. On the dose scale only Start starts it (#877), so
     * an armed run takes none.
     */
    private fun wantsReading(view: RecipeRunView, r: Reading): Boolean = when (view.phase) {
        RunPhase.Running -> true
        RunPhase.Armed -> weighsOn(view) == DeviceRole.CupScale && view.holds.screenUntilMs != null && (
            lastFedWeight.let { it == null || kotlin.math.abs(it - r.weightG) >= ARMED_MOVE_G } ||
                (r.weightG >= POUR_THRESHOLD_G && armedOverFed < 2)
            )
        else -> false
    }

    /** Teardown: the pump stops with the scope; nothing else to release. */
    fun close() {
        pumpJob?.cancel()
        screenJob?.cancel()
    }

    internal companion object {
        /** The runner's own entry (`recipe_live_runner_action`). */
        val RUNNER_ACTIONS = setOf(RunActionKind.Back, RunActionKind.Redo, RunActionKind.MarkDone)

        /** The runner's actions on a machine step that's running or paused. */
        val MACHINE_STEP_ACTIONS = setOf(RunActionKind.Skip, RunActionKind.End, RunActionKind.Pause, RunActionKind.Resume)

        /** A press on a run or step since left, as web says it. */
        const val MOVED_ON = "That has already moved on"

        /** Where Start may go to the machine. */
        val START_PHASES = setOf(RunPhase.Armed, RunPhase.Running)

        /** The pump's spacing: the core's 4 Hz recording. */
        const val FEED_INTERVAL_MS = 250L

        /** An armed run's reading counts once it moved this much. */
        const val ARMED_MOVE_G = 0.05f

        /** The core's start-on-pour threshold (`START_ON_POUR_THRESHOLD_G`). */
        const val POUR_THRESHOLD_G = 2.0f

        /** The run's keep-alive wake lock: the core's 20-minute timeout plus the headless window's slack. */
        val RUN_LOCK_MS = 20 * 60_000L + coffee.crema.headless.HeadlessWindow.CEILING_SLACK_MS

        /** The core's detach entry takes the offer: on the run still open. */
        fun detachTakes(view: RecipeRunView): Boolean =
            view.detachOffer?.runId?.let { it == view.runId } == true && runArmedOrLive(view)

        fun runnerAllowed(step: StepView, kind: RunActionKind): Boolean = when (kind) {
            RunActionKind.Back -> step.actions.back
            RunActionKind.Redo -> step.actions.redo
            RunActionKind.MarkDone -> step.actions.markDone
            else -> false
        }

        /** A hand input the core takes now (one it would refuse can't be told from a lost reply). */
        fun handAllowed(view: RecipeRunView, step: StepView, kind: RunActionKind): Boolean = when (kind) {
            RunActionKind.Start -> view.phase == RunPhase.Armed
            RunActionKind.Pause -> view.phase == RunPhase.Running
            RunActionKind.Resume -> view.phase == RunPhase.Paused
            RunActionKind.End -> runLive(view)
            RunActionKind.Next -> runLive(view) && step.actions.next
            RunActionKind.Skip -> runLive(view) && step.actions.skip
            else -> false
        }

        private fun roundUpToMinute(ms: Long): Long = (ms + 59_999) / 60_000 * 60_000
    }
}
