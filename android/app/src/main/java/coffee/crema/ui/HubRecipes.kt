package coffee.crema.ui

import coffee.crema.machine.HubShot
import coffee.crema.core.BrewPickLock
import coffee.crema.core.BrewPickLockReason
import coffee.crema.core.BrewRecipe
import coffee.crema.core.PickLock
import coffee.crema.core.PickLockReason
import coffee.crema.core.RecipeRelayFields
import coffee.crema.core.RecipeRunView
import coffee.crema.core.RelayRecipePick
import coffee.crema.core.RunActionKind
import coffee.crema.core.RunHolds
import coffee.crema.core.RunPhase
import coffee.crema.core.StartPolicy
import coffee.crema.core.StepKindName
import coffee.crema.core.RelayRecipeStepAction
import coffee.crema.machine.MachineCommand
import coffee.crema.core.recipeCall
import coffee.crema.settings.ConfigSnapshot
import kotlinx.serialization.builtins.nullable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.put

/*
 * A hub's recipes on its remotes (#859, recipes-unified §7.1). A paired remote
 * is a remote control of the hub (O1): it lists the hub's recipes that need
 * the DE1, picks by id and shows the hub's run. Its own recipes stay in its
 * library and come back to Brew once it is unpaired.
 *
 * The core builds the fields, reads them and decides each pick; this only
 * carries them.
 */

/** A pick the hub couldn't take because its store or its recipe route is busy. */
internal const val HUB_RECIPE_BUSY = "The recipe is busy. Try again in a moment."

/** The gate's answers carry their variant under `kind`. */
private val kindJson = Json { classDiscriminator = "kind"; ignoreUnknownKeys = true }

// ── The hub ──

/** The snapshot's recipe fields from the core ([fields] is its `recipeRelayFieldsJson`) and the stored [records]. */
internal fun hubRecipeFields(records: List<JsonElement>, fields: (String) -> String): JsonObject =
    coreJson.parseToJsonElement(fields(buildJsonObject { put("records", JsonArray(records)) }.toString())).jsonObject

/** The recipes a home automation hub can arm: the core's `recipe_menu` over the stored [records]. */
internal fun hubRecipeMenu(records: List<JsonElement>): List<coffee.crema.core.RecipeSummary> = coreJson.decodeFromString(
    kotlinx.serialization.builtins.ListSerializer(coffee.crema.core.RecipeSummary.serializer()),
    recipeCall("recipe_menu", buildJsonObject { put("records", JsonArray(records)) }.toString()),
)

/**
 * Why this hub refuses [remote]'s pick of recipe [id], or null: the core's
 * gate ([pick] is its `relayRecipePickJson`). It never lets a remote end a
 * recipe in progress, between its steps either: a remote has no Undo for that,
 * as a pick on this hub has.
 */
internal fun hubPickRefusal(
    id: String,
    remote: String,
    hub: String,
    records: List<JsonElement>,
    pick: (String) -> String,
): String? {
    val input = buildJsonObject {
        put("id", id)
        put("remote", remote)
        put("hub", hub)
        put("records", JsonArray(records))
    }
    return when (val answer = kindJson.decodeFromString(RelayRecipePick.serializer(), pick(input.toString()))) {
        is RelayRecipePick.Refused -> answer.content.message
        is RelayRecipePick.Allowed -> null
    }
}

/**
 * What this hub announces for a remote's tap on its [run] ("<who> started
 * steam"): a flow on the DE1, as for a plain start, or the end of the recipe.
 * Null for the rest, which the run shows by itself.
 */
internal fun relayedTapSaid(tap: MachineCommand.Control, run: RecipeRunView?): String? = when (tap) {
    is MachineCommand.EndRecipe -> "ended the recipe"
    is MachineCommand.RecipeStep -> when (run?.steps?.firstOrNull { it.id == tap.step }?.kind.takeIf { tap.action == RelayRecipeStepAction.START_MACHINE }) {
        StepKindName.Shot -> "started a shot"
        StepKindName.Steam -> "started steam"
        StepKindName.Water -> "started hot water"
        else -> null
    }
    else -> null
}

// ── The remote ──

/** [cfg]'s recipe fields as the core reads them, or null from a hub that sends none. */
internal fun readHubRecipes(cfg: ConfigSnapshot): RecipeRelayFields? {
    val sent = listOf("recipeMenu" to cfg.recipeMenu, "recipeRun" to cfg.recipeRun, "lastRun" to cfg.lastRun, "pickLock" to cfg.pickLock, "recipeSave" to cfg.recipeSave, "waterPour" to cfg.waterPour)
        .mapNotNull { (key, value) -> value?.let { key to it } }.toMap()
    if (sent.isEmpty()) return null
    return coreJson.decodeFromString(RecipeRelayFields.serializer(), recipeCall("recipe_relay_read", JsonObject(sent).toString()))
}

/** The hub whose recipes Brew's picker lists, by name; null when they are this device's own. */
internal fun MainUiState.pickerHub(): String? = if (mirror != null) remoteHubLabel() else null

/**
 * The recipes Brew's picker lists that only the runner brews: the hub's on a
 * remote, else this device's own and the built-in drinks that aren't hidden,
 * in the library's order. A hidden one stays while it is
 * Brew's recipe, as on the web.
 */
internal fun MainUiState.pickerDocRecipes(): List<DocRecipe> {
    if (mirror != null) return hubRecipeRows()
    val drinks = brewLibrary.docRecipes.filter { it.builtin && (it.id !in hiddenBuiltinRecipes || it.id == activeRecipeId) }
    return brewLibrary.inLibraryOrder(brewLibrary.ownDocRecipes + drinks.sortedByDescending { it.lastUsedAt ?: 0 }) { it.id }
}

/**
 * The phone picker's recipes, [BrewRecipe]s and [DocRecipe]s, as on the web
 * (recipes-unified §5.2): the selected one, then the core's favorites and
 * recently made ones, three in all. With no answer from the core, the first three.
 */
internal fun MainUiState.phoneRecipeRows(recipes: List<BrewRecipe>, docs: List<DocRecipe>, selectedId: String?): List<Any> {
    val byId: Map<String, Any> = recipes.associateBy { it.id } + docs.associateBy { it.id }
    val listed = brewLibrary.phonePicker ?: byId.keys
    return (listOfNotNull(selectedId) + listed).distinct().mapNotNull { byId[it] }.take(3)
}

/** The link to the hub is down: its run stands still here, and nothing sent arrives. */
internal fun MainUiState.hubLinkDown(): Boolean = mirror?.reconnecting == true

/**
 * Whether the DE1 the shown run is made on starts from the app: the hub's on a
 * remote, whose own core never reads one, and unknown from an older hub. Only
 * the runner asks: the rest of a remote doesn't know the hub's group head.
 */
internal fun MainUiState.runStartPolicy(): StartPolicy =
    if (mirror != null) mirror.snapshot?.startPolicy ?: StartPolicy.Unknown else startPolicy

/**
 * The hub takes this remote's taps on its run: it says it does (an older hub
 * that sends its run doesn't), the link is up, this remote isn't view-only,
 * and the hub's clock is known, which each tap's time is on.
 */
internal fun MainUiState.hubTakesTaps(): Boolean =
    mirror?.snapshot?.recipeTaps == true && !hubLinkDown() && !multiDevice.mirrorViewOnly && multiDevice.hubClockKnown

/**
 * [kind] on the hub's run, for the run and step [at] a button showed, tapped
 * at [tappedMs] on the hub's clock. Null for what a remote can't ask: Pause,
 * Resume and "Not part of this recipe" are the hub's own.
 */
internal fun hubTap(kind: RunActionKind, at: RunPress, tappedMs: Long): MachineCommand.Control? {
    val run = at.runId ?: return null
    val step = at.stepId ?: return null
    val ms = tappedMs.coerceAtLeast(0).toULong()
    val action = when (kind) {
        RunActionKind.Next -> RelayRecipeStepAction.NEXT
        RunActionKind.Skip -> RelayRecipeStepAction.SKIP
        RunActionKind.Back -> RelayRecipeStepAction.BACK
        RunActionKind.Redo -> RelayRecipeStepAction.REDO
        RunActionKind.MarkDone -> RelayRecipeStepAction.DONE
        RunActionKind.Start -> RelayRecipeStepAction.START
        RunActionKind.StartMachine -> RelayRecipeStepAction.START_MACHINE
        RunActionKind.End -> return MachineCommand.EndRecipe(run, step, ms)
        RunActionKind.Pause, RunActionKind.Resume, RunActionKind.Detach -> return null
    }
    return MachineCommand.RecipeStep(run, step, action, ms)
}

/** The hub's recipes this remote lists, in the hub's order; empty off a remote. */
fun MainUiState.hubRecipeRows(): List<DocRecipe> = mirror?.recipes?.recipeMenu.orEmpty().map { r ->
    DocRecipe(
        id = r.id, name = r.name, method = r.method, summary = r,
        chainLine = r.chain.orEmpty().joinToString(" › ") { it.text ?: it.glyph }.ifBlank { null },
    )
}

/** The hub's run in progress on this remote, or null. A phase this build doesn't know is one. */
internal fun MainUiState.hubLiveRun(): RecipeRunView? =
    mirror?.recipes?.recipeRun?.takeIf { runLive(it) || it.phase == RunPhase.Unknown }

/**
 * What the hub's run holds on this remote (its screen on, its saver off), or
 * null. Nothing while the link is down: the hub may be done, or gone.
 */
internal fun MainUiState.hubRunHolds(): RunHolds? = hubLiveRun()?.holds?.takeUnless { hubLinkDown() }

/**
 * The hub's run Brew shows on this remote: the one in progress, else the
 * recipe picked here while the hub has it armed. The next cup the hub arms by
 * itself leaves Brew, and its Coffee button, alone.
 */
internal fun MainUiState.hubRunShown(): RecipeRunView? = hubLiveRun()
    ?: mirror?.recipes?.recipeRun?.takeIf { it.phase == RunPhase.Armed && it.recipeId == mirror.pickedRecipe }

/**
 * The run and Shot step a change of this cup's dose or yield names, while a
 * recipe of the hub's with one shot has them (#1494). An older hub names no
 * step; null for a profile, and for a recipe with no shot or several.
 */
internal fun MainUiState.hubShotOfRun(): HubShot? = hubRunShown()
    ?.takeIf { run -> run.shot != null || run.steps.count { it.kind == StepKindName.Shot } == 1 }
    ?.let { run -> HubShot(run.runId, run.shot?.stepId) }

/** The hub's steps beside its shot on this remote, or null for a run without a shot. */
internal fun MainUiState.hubShotSteps(): ShotSteps? = hubRunShown()
    ?.takeIf { run -> run.steps.any { it.kind == StepKindName.Shot } }
    ?.let { ShotSteps(it.steps, it.activeStep()?.id) }

/**
 * The picker's lock on a remote: the hub's, which locks every row, with its
 * note. A recipe in progress locks them too, between its steps as well: the
 * hub refuses a pick then.
 */
internal fun MainUiState.hubPickLock(): BrewPickLock? {
    val lock: PickLock? = mirror?.recipes?.pickLock
    return when {
        lock != null -> BrewPickLock(
            reason = if (lock.reason == PickLockReason.Brew) BrewPickLockReason.GuidedBrew else BrewPickLockReason.Shot,
            recipesLocked = true, note = lock.note,
        )
        hubLiveRun() != null -> BrewSelectionRules.lock(shotRunning = false, guidedBrewRunning = true)
        else -> null
    }
}

/**
 * What a shot starting now is, as it starts (#860): a remote's copy of the
 * hub's shot, and then the hub's run and step it is for (the core's
 * `mirror_shot_ref`, from the hub's run as relayed). Frozen at the start, so
 * the hub moving on, or the link going, before the shot ends changes neither.
 */
data class ShotStartClaim(val mirrorCopy: Boolean, val run: coffee.crema.core.RunRef?)

internal fun MainUiState.shotStartClaim(): ShotStartClaim {
    val raw = mirror?.snapshot?.recipeRun ?: return ShotStartClaim(mirrorCopy = mirror != null, run = null)
    val run = runCatching {
        coreJson.decodeFromString(
            coffee.crema.core.RunRef.serializer().nullable,
            recipeCall("mirror_shot_ref", JsonObject(mapOf("recipeRun" to raw)).toString()),
        )
    }.getOrNull()
    return ShotStartClaim(mirrorCopy = true, run = run)
}
