package coffee.crema.ui

import coffee.crema.core.BrewPickLock
import coffee.crema.core.BrewPickLockReason
import coffee.crema.core.PickOrigin
import coffee.crema.core.PickRefusal
import coffee.crema.core.PickRequest
import coffee.crema.core.PickTarget
import coffee.crema.core.PickVerdict
import coffee.crema.core.PickVerdictRefusedInner
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonPrimitive

/** The gate's types carry their variant under `kind`. */
private val gateJson = Json { classDiscriminator = "kind"; ignoreUnknownKeys = true; explicitNulls = false }

/** The core's pick gate ([ask] is its `pickJson`) on [request]. One that can't answer refuses. */
internal fun pickVerdict(request: PickRequest, ask: (String) -> String): PickVerdict = runCatching {
    gateJson.decodeFromString(PickVerdict.serializer(), ask(gateJson.encodeToString(PickRequest.serializer(), request)))
}.getOrElse { PickVerdict.Refused(PickVerdictRefusedInner(reason = PickRefusal.Shot, message = "Couldn’t check what’s running")) }

/**
 * Brew's picker lock, from the gate as on web: every row,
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

/** What `commit_pick` did with a pick. */
internal sealed interface PickAnswer {
    /** Nothing changed: [message] says what to finish. */
    data class Refused(val message: String) : PickAnswer

    /** The pick may be made now. [undo]: it ended a run, so it comes with an Undo. */
    data class Allowed(val undo: Boolean) : PickAnswer
}

/** The core's [result] of `commitPickJson`. */
internal fun pickAnswer(result: JsonObject): PickAnswer {
    result["refused"]?.jsonPrimitive?.content?.let { return PickAnswer.Refused(it) }
    return pickAnswer(gateJson.decodeFromJsonElement(PickVerdict.serializer(), result.getValue("verdict")))
}

internal fun pickAnswer(verdict: PickVerdict): PickAnswer = when (verdict) {
    is PickVerdict.Refused -> PickAnswer.Refused(verdict.content.message)
    is PickVerdict.Allowed -> PickAnswer.Allowed(verdict.content.offerUndo)
}

/** [request] as `commitPickJson` takes it. */
internal fun pickRequestJson(request: PickRequest): JsonElement = gateJson.encodeToJsonElement(PickRequest.serializer(), request)

/**
 * This device's picks (recipes-unified §3.4, #1226): the
 * core refuses one while something is being made, and ends the run an allowed
 * one leaves, armed or between steps (`commit_pick`, X69). The pick is made in
 * the same turn, with an Undo of the selection. The run stays ended: Undo arms
 * and starts nothing.
 */
internal class RecipePicks(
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
        /** What the pick cleared of the recipe's cup (#1494). */
        fun cup()
    }

    /** What a pick can change. */
    private data class Selection(val recipe: String?, val profile: String?, val bag: String?)

    private fun selection() = state().let { Selection(it.activeRecipeId, it.activeProfileId, it.activeBeanId) }

    private class Undo(val notice: UndoNotice, val before: Selection, val after: Selection)

    private var undo: Undo? = null
    private var seq = 0L

    /** The core decides this device's picks, except on a remote, whose hub decides. */
    val decides: Boolean get() = state().mirror == null

    /** Why [request] is refused now, or null. Changes nothing. */
    fun refusal(request: PickRequest): String? = (pickAnswer(pickVerdict(request, ask)) as? PickAnswer.Refused)?.message

    /** Make the pick [request], called [name], with [make]. False when it is refused, with what to finish. */
    fun pick(request: PickRequest, name: String, make: () -> Unit): Boolean {
        tryPick(request, name, make)?.let { notify(it); return false }
        return true
    }

    /** As [pick], but the refusal is returned for the caller to show; null once made. */
    fun tryPick(request: PickRequest, name: String, make: () -> Unit): String? {
        val before = selection()
        run.refresh()
        val left = state().recipeRun.view
        when (val answer = commit(request)) {
            is PickAnswer.Refused -> return answer.message
            is PickAnswer.Allowed -> {
                make()
                // A parked run (the DE1 slept) stays parked: nothing was left.
                if (answer.undo && runArmedOrLive(left)) offer(if (runLive(left)) "Ended “${left?.recipeName.orEmpty()}”" else "Picked “$name”", before, selection())
            }
        }
        return null
    }

    /** A remote's pick [request], which its caller makes next: why not, for that remote. It has no Undo here. */
    fun refusalOrLeave(request: PickRequest): String? = (commit(request) as? PickAnswer.Refused)?.message

    /** Every pick passes here: one that is made is newer than a hub's, whose Undo goes with it. */
    private fun commit(request: PickRequest): PickAnswer = run.commitPick(request).also {
        if (it is PickAnswer.Allowed && headless != null) {
            headless = null
            run.offerHeadlessUndo(null)
        }
    }

    private fun offer(message: String, before: Selection, after: Selection) {
        val notice = UndoNotice(message, ++seq)
        undo = Undo(notice, before, after)
        show(notice)
    }

    /** The run a hub's pick armed, and the selection before and after that pick. */
    private class Headless(val runId: String, val before: Selection, val after: Selection)

    private var headless: Headless? = null

    /**
     * A hub's pick (#865): [arm] arms it, whether it did, and calls its
     * argument in the turn of the arm; then [select] shows it on Brew. The runner's card says where it came from, with an Undo
     * until the recipe starts ([undoHeadless]).
     */
    suspend fun headlessPick(arm: suspend (now: () -> Unit) -> Boolean, select: () -> Unit): Boolean {
        var before = selection()
        if (!arm { before = selection() }) return false
        select()
        val runId = state().recipeRun.view?.runId
        headless = runId?.let { Headless(it, before, selection()) }
        run.offerHeadlessUndo(runId)
        return true
    }

    /**
     * Undo a hub's pick: its run is disarmed, and the selection before it is
     * back, as with any pick's Undo. It arms nothing. The profile always goes
     * back: preparing the recipe's shot made the recipe's the one on Brew and
     * the DE1, and any other pick since would have ended the run.
     */
    fun undoHeadless() {
        run.refresh()
        val u = headless ?: return
        val recipeRun = state().recipeRun
        if (recipeRun.view?.runId != u.runId || recipeRun.live) return
        // Back to the profile: a pick that ends an armed run of any recipe.
        refusalOrLeave(PickRequest(target = PickTarget.Profile, id = u.before.profile.orEmpty(), origin = PickOrigin.Picker))
            ?.let { return notify(it) }
        putBack(u.before, u.after) { u.before.profile }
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
     * made. The pick left no run, so one that is there now is newer (a
     * remote's, say): then nothing goes back.
     */
    fun undo(seq: Long) {
        val u = undo?.takeIf { it.notice.seq == seq } ?: return
        dropUndo(seq)
        val ask = PickRequest(target = PickTarget.Recipe, id = u.before.recipe.orEmpty(), origin = PickOrigin.Picker)
        refusal(ask)?.let { return notify(it) }
        run.refresh()
        val recipeRun = state().recipeRun
        if (recipeRun.live) return notify("Finish the current recipe first")
        if (recipeRun.armedOrLive) return notify("Not undone: another recipe is ready")
        val now = selection().profile
        val profile = if (u.before.profile != u.after.profile && now == u.after.profile) u.before.profile else now
        if (u.before.recipe != u.after.recipe && selection().recipe == u.after.recipe) restore.cup()
        // After the bag, which may load its own linked profile.
        putBack(u.before, u.after) { profile?.takeIf { it != selection().profile } }
    }

    /** Each part a pick changed from [before] to [after] goes back, if it is still as the pick left it; then the profile is [profile]. */
    private fun putBack(before: Selection, after: Selection, profile: () -> String?) {
        val now = selection()
        if (before.bag != after.bag && now.bag == after.bag) restore.bag(before.bag)
        profile()?.let(restore::profile)
        if (before.recipe != after.recipe && now.recipe == after.recipe) restore.recipe(before.recipe)
    }
}
