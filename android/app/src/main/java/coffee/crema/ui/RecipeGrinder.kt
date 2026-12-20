package coffee.crema.ui

import coffee.crema.core.BrewSelectionKind
import coffee.crema.core.Grinder
import coffee.crema.core.GrinderApplyStatus
import coffee.crema.core.GrinderApplyTarget
import coffee.crema.core.PickOrigin
import coffee.crema.core.RecipeGrinderPick
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.buildJsonObject

/*
 * A recipe pick's grinder settings (#861, X58), as web's `grinder/apply`:
 * what the pick does is the core's (`recipe_grinder_apply`), the queue that
 * sends it is the core's (`grinder_pick_recipe`), and what it says shows at
 * the bottom of Brew.
 */

/**
 * The pick an automatic grinder apply belongs to. A recipe's names its bag
 * only when the bag filled something in ([beanId] is empty otherwise), and no
 * grinder when none was active.
 */
data class GrinderApplyOwner(val beanId: String, val grinderId: String?, val recipeId: String? = null)

fun GrinderApplyTarget.owner() = GrinderApplyOwner(beanId, grinderId, recipeId)

/** The recipe Brew has selected, or null in Espresso. */
fun MainUiState.selectedRecipeId(): String? =
    brewView().selection?.takeIf { it.kind == BrewSelectionKind.Recipe }?.id

/** The active grinder's catalogue model. */
fun MainUiState.activeGrinderModel(): String? = grinders.firstOrNull { it.id == activeGrinderId }?.presetId

/** Whether Brew still has the pick [owner] selected. */
fun MainUiState.hasPick(owner: GrinderApplyOwner): Boolean = when {
    owner.grinderId != activeGrinderId -> false
    owner.recipeId == null -> owner.beanId == activeBeanId
    else -> owner.recipeId == selectedRecipeId() && (owner.beanId.isEmpty() || owner.beanId == activeBeanId)
}

/** An apply's queued setting writes may go now: the switch is on and Brew still has the pick. */
fun MainUiState.mayWriteGrinderSettings(): Boolean =
    grinderApplySettings && grinderApplyFor?.let { hasPick(it) } == true

/** A recipe pick's grinder message at the bottom of Brew. */
data class RecipeGrinderNote(
    /** One per message, so the same words twice are two messages. */
    val seq: Long,
    /** The core's words, verbatim. */
    val message: String,
    val failed: Boolean,
    val canUndo: Boolean,
    /** On its way with nothing to wait for: not shown, its outcome follows at once. */
    val onItsWay: Boolean,
)

/** The message while Brew still has the recipe it was for, else null. */
fun MainUiState.recipeGrinderNote(): RecipeGrinderNote? {
    val view = grinderApply ?: return null
    val owner = grinderApplyFor?.takeIf { it.recipeId != null } ?: return null
    if (view.message.isEmpty() || !hasPick(owner)) return null
    return RecipeGrinderNote(
        seq = grinderApplySeq,
        message = view.message,
        failed = view.status is GrinderApplyStatus.Failed,
        canUndo = view.canUndo,
        onItsWay = view.status is GrinderApplyStatus.Pending && view.reason == null,
    )
}

/** [origin] as the core reads it: tagged by `kind`, where kotlinx writes `type`. */
internal fun originJson(origin: PickOrigin, json: Json = coreJson): JsonObject {
    val tagged = json.encodeToJsonElement(PickOrigin.serializer(), origin).jsonObject
    return JsonObject(tagged.mapKeys { (k, _) -> if (k == "type") "kind" else k })
}

/** What picking the recipe [doc] (stored JSON) does to the grinder of [s]. */
internal fun recipeGrinderPick(
    doc: String,
    origin: PickOrigin,
    s: MainUiState,
    json: Json = coreJson,
    call: (String, String) -> String = { fn, input -> coffee.crema.core.recipeCall(fn, input) },
): RecipeGrinderPick {
    val bag = s.beans.firstOrNull { it.id == s.activeBeanId }
    val input = buildJsonObject {
        put("doc", json.parseToJsonElement(doc))
        put("origin", originJson(origin, json))
        put("bag", bag?.let { json.encodeToJsonElement(coffee.crema.core.Bean.serializer(), it) } ?: JsonNull)
        put("grinders", json.encodeToJsonElement(ListSerializer(Grinder.serializer()), s.grinders.toList()))
        put("activeGrinderId", kotlinx.serialization.json.JsonPrimitive(s.activeGrinderId))
    }
    return json.decodeFromString(RecipeGrinderPick.serializer(), call("recipe_grinder_apply", input.toString()))
}
