package coffee.crema.ui.recipes

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.selection.toggleable
import androidx.compose.material3.Checkbox
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import coffee.crema.brew.CoreJson
import coffee.crema.core.RecipeFacts
import coffee.crema.core.RecipeUpdateDiff
import coffee.crema.core.ViewUnits
import coffee.crema.history.ShotRow
import coffee.crema.ui.MainUiState
import coffee.crema.ui.MainViewModel
import coffee.crema.ui.UndoNotice
import coffee.crema.ui.components.CremaButton
import coffee.crema.ui.components.CremaButtonVariant
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.put
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/*
 * "Update … from this" (recipes-unified §4.6, designs/recipes/history.html,
 * #863): what one run did differently from its recipe. The rows, their ticks
 * and the edit are the core's. Nothing is written until Update recipe, which
 * is one save with one Undo.
 */

internal fun string(e: JsonElement?): String? = (e as? JsonPrimitive)?.takeIf { it.isString }?.content?.takeIf { it.isNotBlank() }

/** The run a history row's `run` link names. */
internal fun runIdOf(link: JsonElement?): String? = string((link as? JsonObject)?.get("runId"))

/** The history rows a run record's shots wrote. */
internal fun runShotIds(runJson: String): List<String> =
    ((CoreJson.parseToJsonElement(runJson) as? JsonObject)?.get("parts") as? JsonArray).orEmpty()
        .mapNotNull { string((it as? JsonObject)?.get("shotId")) }

/** The open sheet. [raw] goes back to the core unchanged. */
data class RecipeUpdateSheetState(
    val recipeId: String,
    val name: String,
    /** When the cup was made: "07:41". */
    val from: String,
    val diff: RecipeUpdateDiff,
    val raw: JsonObject,
    /** A shot of the run isn't in the history any more. */
    val shotGone: Boolean,
    internal val run: JsonObject,
    internal val shots: JsonArray,
)

class RecipeUpdates(
    private val core: (String, String) -> String,
    private val facts: () -> RecipeFacts,
    private val units: () -> ViewUnits,
    /** A stored recipe of the person's own, live and readable; else null. */
    private val docOf: (String) -> String?,
    private val putDoc: (String) -> Boolean,
    private val notify: (String) -> Unit,
    private val clock: () -> Long,
) {
    private val _sheet = MutableStateFlow<RecipeUpdateSheetState?>(null)
    val sheet: StateFlow<RecipeUpdateSheetState?> = _sheet.asStateFlow()

    private val _undo = MutableStateFlow<UndoNotice?>(null)
    /** The last update's Undo message. */
    val undo: StateFlow<UndoNotice?> = _undo.asStateFlow()

    private class Undo(val seq: Long, val recipeId: String, val name: String, val op: JsonElement, val saved: JsonObject)

    private var last: Undo? = null
    private var seq = 0L

    private fun doc(id: String): JsonObject? = docOf(id)?.let { CoreJson.parseToJsonElement(it) as? JsonObject }

    private fun nameIn(doc: JsonObject, run: JsonObject): String = string(doc["name"]) ?: string(run["recipeName"]) ?: "recipe"

    /** The name of the recipe [runJson] can update, or null. */
    fun nameOf(runJson: String): String? = runCatching {
        val run = CoreJson.parseToJsonElement(runJson).jsonObject
        string(run["recipeId"])?.let(::doc)?.let { nameIn(it, run) }
    }.getOrNull()

    /** Open the sheet for a run; [shots] are its rows still in the history. Throws what the core refuses. */
    fun open(runJson: String, shots: List<String>, madeAtMs: Long) {
        val run = CoreJson.parseToJsonElement(runJson).jsonObject
        val rows = shots.map { row -> CoreJson.parseToJsonElement(row).jsonObject.filterKeys { it in SHOT_KEYS }.let(::JsonObject) }
        _sheet.value = read(run, JsonArray(rows), SimpleDateFormat("HH:mm", Locale.getDefault()).format(Date(madeAtMs)))
    }

    private fun read(run: JsonObject, shots: JsonArray, from: String): RecipeUpdateSheetState {
        val id = string(run["recipeId"]) ?: error("That run has no recipe")
        val doc = doc(id) ?: error(GONE)
        val raw = call("recipe_update_diff") {
            put("doc", doc)
            put("run", run)
            put("shots", shots)
        }
        val here = shots.mapNotNull { string(it.jsonObject["id"]) }.toSet()
        return RecipeUpdateSheetState(
            recipeId = id,
            name = nameIn(doc, run),
            from = from,
            diff = TypedJson.decodeFromJsonElement(RecipeUpdateDiff.serializer(), raw),
            raw = raw,
            shotGone = runShotIds(run.toString()).any { it !in here },
            run = run,
            shots = shots,
        )
    }

    /** Cancel, Back or the scrim: nothing was written. */
    fun cancel() {
        _sheet.value = null
    }

    /** Write the ticked rows as one save with one Undo. */
    fun confirm(ticked: List<Boolean>) {
        val s = _sheet.value ?: return
        runCatching {
            val now = read(s.run, s.shots, s.from)
            if (now.raw != s.raw) {
                // Edited since the sheet opened: show what differs now first.
                _sheet.value = now
                notify("${now.name} has changed. Check the list again.")
                return
            }
            val out = call("apply_recipe_update") {
                put("doc", doc(s.recipeId) ?: error(GONE))
                put("diff", s.raw)
                put("ticked", JsonArray(ticked.map(::JsonPrimitive)))
                put("facts", TypedJson.encodeToJsonElement(RecipeFacts.serializer(), facts()))
            }
            check(out["refused"].let { it == null || it is JsonNull }) { "${s.name} can’t be updated from this" }
            val saved = save(out.getValue("doc").jsonObject)
            _sheet.value = null
            val op = out["undo"]?.takeIf { it !is JsonNull } ?: return
            last = Undo(++seq, s.recipeId, s.name, op, saved)
            _undo.value = UndoNotice("${s.name} updated", seq)
        }.onFailure { notify(it.message ?: "Couldn’t update ${s.name}") }
    }

    /** Put the recipe back as it was before update [seq], unless it was changed or deleted after. */
    fun undo(seq: Long) {
        val u = last?.takeIf { it.seq == seq } ?: return
        dropUndo(seq)
        runCatching {
            val doc = doc(u.recipeId) ?: error("${u.name} was deleted")
            check(EDITED.all { doc[it] == u.saved[it] }) { "${u.name} was changed after that, so it wasn’t undone" }
            val out = call("recipe_edit") {
                put("doc", doc)
                put("op", u.op)
                put("facts", TypedJson.encodeToJsonElement(RecipeFacts.serializer(), facts()))
            }
            check(out["refused"].let { it == null || it is JsonNull }) { "Couldn’t undo the update" }
            save(out.getValue("doc").jsonObject)
        }.onFailure { notify(it.message ?: "Couldn’t undo the update") }
    }

    /** The message for [seq] went without Undo. */
    fun dropUndo(seq: Long) {
        if (last?.seq == seq) last = null
        _undo.update { it?.takeIf { n -> n.seq != seq } }
    }

    private fun save(doc: JsonObject): JsonObject {
        val stamped = JsonObject(doc + ("updatedAt" to JsonPrimitive(clock())))
        check(putDoc(stamped.toString())) { "The recipe couldn’t be saved" }
        return stamped
    }

    private fun call(fn: String, fill: kotlinx.serialization.json.JsonObjectBuilder.() -> Unit): JsonObject {
        val input = buildJsonObject {
            fill()
            put("units", TypedJson.encodeToJsonElement(ViewUnits.serializer(), units()))
        }
        return CoreJson.parseToJsonElement(core(fn, input.toString())).jsonObject
    }

    private companion object {
        const val GONE = "This recipe was deleted"

        /** What the core reads of a shot's row: its numbers, not its curves. */
        val SHOT_KEYS = setOf("id", "yieldTarget", "preinfuseTarget", "metadata")

        /** What an update can change, and when it was last changed. */
        val EDITED = listOf("updatedAt", "steps", "brew")
        val TypedJson get() = coffee.crema.ui.coreJson
    }
}

/** The name of the recipe [row]'s run can update, read again when the row or the library changes. */
@Composable
fun rememberUpdatableRecipe(vm: MainViewModel, row: ShotRow?, ui: MainUiState): String? {
    val on = ui.recipeRun.onRecipes
    val name by produceState<String?>(null, row?.id, ui.brewLibrary, on) {
        value = null
        value = if (on && row != null) vm.updatableRecipe(row) else null
    }
    return name
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun UpdateRecipeSheet(updates: RecipeUpdates) {
    val sheet by updates.sheet.collectAsStateWithLifecycle()
    val s = sheet ?: return
    val ticks = remember(s) { mutableStateListOf<Boolean>().apply { addAll(s.diff.rows.map { it.defaultTicked }) } }
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    SmallSheet(onDismiss = updates::cancel, tag = "recipe-update") {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.Bottom) {
            Text("Update ${s.name}", style = MaterialTheme.typography.titleLarge, modifier = Modifier.weight(1f, fill = false))
            Text("from ${s.from}", style = MaterialTheme.typography.bodySmall, color = quiet)
        }
        Column {
            Text("What changes", style = MaterialTheme.typography.titleSmall)
            Text("Tick what this cup should teach the recipe", style = MaterialTheme.typography.bodySmall, color = quiet)
        }
        s.diff.rows.forEachIndexed { i, row ->
            Row(
                horizontalArrangement = Arrangement.spacedBy(12.dp),
                verticalAlignment = Alignment.CenterVertically,
                modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp)
                    .toggleable(value = ticks[i], role = Role.Checkbox) { ticks[i] = it }
                    .testTag("recipe-update-row"),
            ) {
                Checkbox(checked = ticks[i], onCheckedChange = null)
                Column(Modifier.weight(1f).semantics(mergeDescendants = true) {
                    contentDescription = "${row.label}: ${row.from} to ${row.to}, ${row.note}"
                }) {
                    Text(row.label, style = MaterialTheme.typography.bodyMedium.copy(fontWeight = FontWeight.SemiBold))
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), itemVerticalAlignment = Alignment.CenterVertically) {
                        Text(row.from, style = MaterialTheme.typography.bodyMedium, color = quiet, textDecoration = TextDecoration.LineThrough)
                        Text("→", style = MaterialTheme.typography.bodyMedium, color = quiet)
                        Text(row.to, style = MaterialTheme.typography.bodyMedium)
                        Text(row.note, style = MaterialTheme.typography.bodySmall, color = quiet)
                    }
                }
            }
        }
        if (s.diff.rows.isEmpty()) Note("Nothing to change from this cup.")
        if (s.shotGone) Note("A shot of this run isn’t in History any more, so its dose and yield aren’t listed.")
        s.diff.note?.let { Note(it) }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp, Alignment.End)) {
            CremaButton(onClick = updates::cancel, variant = CremaButtonVariant.Outlined, label = "Cancel")
            CremaButton(
                onClick = { updates.confirm(ticks.toList()) },
                label = "Update recipe",
                enabled = ticks.any { it },
                modifier = Modifier.testTag("recipe-update-save"),
            )
        }
    }
}
