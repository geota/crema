package coffee.crema.ui

import coffee.crema.core.BrewPickLock
import coffee.crema.core.BrewPickLockReason
import coffee.crema.core.PickOrigin
import coffee.crema.core.PickRefusal
import coffee.crema.core.PickRequest
import coffee.crema.core.PickTarget
import coffee.crema.core.PickVerdict
import coffee.crema.core.PickVerdictRefusedInner
import coffee.crema.core.RunEffect
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import kotlinx.serialization.json.Json

/** The gate's types carry their variant under `kind`. */
private val gateJson = Json { classDiscriminator = "kind"; ignoreUnknownKeys = true; explicitNulls = false }

/** The core's pick gate ([ask] is its `pickJson`) on [request]. One that can't answer refuses. */
internal fun pickVerdict(request: PickRequest, ask: (String) -> String): PickVerdict = runCatching {
    gateJson.decodeFromString(PickVerdict.serializer(), ask(gateJson.encodeToString(PickRequest.serializer(), request)))
}.getOrElse { PickVerdict.Refused(PickVerdictRefusedInner(reason = PickRefusal.Shot, message = "Couldn’t check what’s running")) }

/**
 * Brew's picker lock on the recipe boot, from the gate as on web: every row,
 * while something is being made. A run armed or between steps locks nothing.
 */
internal fun gatePickLock(ask: (String) -> String): BrewPickLock? =
    when (val v = pickVerdict(PickRequest(target = PickTarget.Recipe, id = "", origin = PickOrigin.Picker), ask)) {
        is PickVerdict.Allowed -> null
        is PickVerdict.Refused -> BrewPickLock(
            reason = if (v.content.reason == PickRefusal.Brew) BrewPickLockReason.GuidedBrew else BrewPickLockReason.Shot,
            recipesLocked = true, note = v.content.message,
        )
    }

/**
 * This device's picks on the recipe boot (recipes-unified §3.4, #1226): the
 * core's gate refuses one while something is being made, and says when one
 * ends the run armed or between steps. That run is ended first, then the pick
 * is made, with an Undo of the selection. The run stays ended: Undo arms and
 * starts nothing.
 */
internal class RecipePicks(
    private val scope: CoroutineScope,
    private val ask: (String) -> String,
    private val state: () -> MainUiState,
    private val run: RecipeRunController,
    private val restore: Restore,
    private val show: (UndoNotice?) -> Unit,
    private val notify: (String) -> Unit,
) {
    /** How Undo puts each part back. */
    interface Restore {
        fun bag(id: String?)
        fun profile(id: String)
        /** Null: no recipe, Espresso. */
        fun recipe(id: String?)
    }

    /** What a pick can change. */
    private data class Selection(val recipe: String?, val profile: String?, val bag: String?)

    private fun selection() = state().let { Selection(it.activeRecipeId, it.activeProfileId, it.activeBeanId) }

    private class Undo(val notice: UndoNotice, val before: Selection, val after: Selection)

    private var undo: Undo? = null
    private var seq = 0L

    /** The gate decides this device's picks: on the recipe boot, and not on a remote, whose hub decides. */
    val decides: Boolean get() = state().let { it.recipeRun.onRecipes && it.mirror == null }

    /** Why [request] is refused now, or null. */
    fun refusal(request: PickRequest): String? = (gate(request) as? Gate.Refused)?.message

    private sealed interface Gate {
        data class Refused(val message: String) : Gate
        data class Open(val endsRun: Boolean) : Gate
    }

    private fun gate(request: PickRequest): Gate = when (val v = pickVerdict(request, ask)) {
        is PickVerdict.Refused -> Gate.Refused(v.content.message)
        // A shot asked for here and not yet on the machine: the core learns of it when it runs.
        is PickVerdict.Allowed -> state().brewPickLock()?.takeIf { state().shotStarting }?.let { Gate.Refused(it.note) }
            ?: Gate.Open(v.content.runEffect is RunEffect.Ended)
    }

    /**
     * Make the pick [request], called [name], with [make]. False when the gate
     * refuses it, with what to finish. A run in progress is ended first, so
     * the pick is made a moment later, and not at all if the run moved on.
     */
    fun pick(request: PickRequest, name: String, make: () -> Unit): Boolean {
        val open = when (val g = gate(request)) {
            is Gate.Refused -> { notify(g.message); return false }
            is Gate.Open -> g
        }
        val view = state().recipeRun.view?.takeIf { runArmedOrLive(it) }
        val recipe = request.target == PickTarget.Recipe
        // The recipe already armed or running is picked: nothing to replace.
        if (recipe && view != null && view.recipeId == request.id) {
            run.leaveArmed(null)
            make()
            return true
        }
        if (!open.endsRun || view == null || run.hasLeft(view)) {
            make()
            return true
        }
        val made = {
            val before = selection()
            make()
            if (recipe || selection().recipe == null) run.leaveArmed(view.runId)
            val after = when (request.target) {
                PickTarget.Recipe -> before.copy(recipe = request.id)
                PickTarget.Profile -> before.copy(recipe = null, profile = request.id)
                PickTarget.LibraryLoad -> before.copy(profile = request.id)
                else -> before.copy(bag = request.id)
            }
            offer(if (runLive(view)) "Ended “${view.recipeName.orEmpty()}”" else "Picked “$name”", before, after)
        }
        if (!runLive(view)) made()
        else scope.launch { if (run.act(coffee.crema.core.RunActionKind.End, pressed = view.press)) made() }
        return true
    }

    private fun offer(message: String, before: Selection, after: Selection) {
        val notice = UndoNotice(message, ++seq)
        undo = Undo(notice, before, after)
        show(notice)
    }

    /** The message [seq] went: its pick stands. */
    fun dropUndo(seq: Long) {
        if (undo?.notice?.seq != seq) return
        undo = null
        show(null)
    }

    /**
     * Undo the pick [seq]: each part it changed goes back, if it is still as
     * the pick left it. Refused, with what to finish, while something is being
     * made or another recipe is in progress.
     */
    fun undo(seq: Long) {
        val u = undo?.takeIf { it.notice.seq == seq } ?: return
        dropUndo(seq)
        val ask = PickRequest(target = PickTarget.Recipe, id = u.before.recipe.orEmpty(), origin = PickOrigin.Picker)
        refusal(ask)?.let { return notify(it) }
        if (state().recipeRun.live) return notify("Finish the current recipe first")
        val now = selection()
        if (u.before.bag != u.after.bag && now.bag == u.after.bag) restore.bag(u.before.bag)
        // After the bag, whose own profile may have come with it.
        if (u.before.profile != u.after.profile && now.profile == u.after.profile || u.before.bag != u.after.bag) {
            u.before.profile?.takeIf { it != selection().profile }?.let(restore::profile)
        }
        if (u.before.recipe != u.after.recipe && now.recipe == u.after.recipe) {
            run.leaveArmed(null)
            restore.recipe(u.before.recipe)
        }
    }
}
