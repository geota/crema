package coffee.crema.ui.recipes

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import coffee.crema.brew.CoreJson
import coffee.crema.brew.RecipeLibraryStore
import coffee.crema.core.RunDetailPart
import coffee.crema.core.RunDetailRecipe
import coffee.crema.core.RunDetailView
import coffee.crema.core.StepKindName
import coffee.crema.core.ViewUnits
import coffee.crema.history.ShotRow
import coffee.crema.ui.MainUiState
import coffee.crema.ui.MainViewModel
import coffee.crema.ui.components.CremaButton
import coffee.crema.ui.components.CremaButtonVariant
import coffee.crema.ui.components.CremaOverflowMenu
import coffee.crema.ui.components.Eyebrow
import coffee.crema.ui.components.OverflowItem
import coffee.crema.ui.components.PhIcon
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.put
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/*
 * A history row's Recipe section (recipes-unified §4.6,
 * designs/recipes/history.html, #1218): each step of its run asked against
 * measured. Every line is the core's (`run_detail_view`). Make again only
 * picks the recipe in Brew; nothing here starts anything.
 */

/** The section of one row: the core's lines, and the recipe Edit opens (null = a built-in, or gone). */
data class RunSection(val rowId: String, val view: RunDetailView, val recipeId: String?)

internal object RunSections {
    private val SHOT_KEYS = setOf("id", "profileName", "yieldTarget", "metadata", "run", "recipeName", "brewMethod", "runOnly")

    /** Every recipe, deleted ones and built-ins too; null when the library couldn't be read. */
    fun libraryOf(store: RecipeLibraryStore): List<RunDetailRecipe>? = if (store.frozen) null else
        store.views.mapNotNull { v -> v.id?.let { RunDetailRecipe(it, v.name.orEmpty(), v.deletedAt, v.opaque) } } +
            store.builtins.map { RunDetailRecipe(it.id, it.name) } +
            store.drinks().mapNotNull { d -> string(d["id"])?.let { RunDetailRecipe(it, string(d["name"]).orEmpty()) } }

    /** The section of a row in [runJson]'s run; [shots] are its rows still in the history. */
    fun ofRun(core: (String, String) -> String, rowId: String, runJson: String, shots: List<String>, library: List<RunDetailRecipe>?, units: ViewUnits): RunSection? {
        val run = CoreJson.parseToJsonElement(runJson).jsonObject
        val rows = shots.map { CoreJson.parseToJsonElement(it).jsonObject }.map { row ->
            // The numbers, not the curves.
            JsonObject(row.filterKeys { it in SHOT_KEYS } + mapOf("record" to duration(row)))
        }
        val view = read(core, library, units) { put("run", run); put("shots", JsonArray(rows)) } ?: return null
        return RunSection(rowId, view, string(run["recipeId"]))
    }

    /** The section of a guided brew from before recipes (§4.5): its name and stage marks. */
    fun ofLegacy(core: (String, String) -> String, rowId: String, row: JsonObject, library: List<RunDetailRecipe>?, units: ViewUnits): RunSection? {
        val view = read(core, library, units) {
            put("row", buildJsonObject {
                put("recipeName", row["recipeName"] ?: JsonNull)
                put("brewSeries", buildJsonObject { put("stageMarks", (row["brewSeries"] as? JsonObject)?.get("stageMarks") ?: JsonNull) })
                put("record", duration(row))
            })
        } ?: return null
        return RunSection(rowId, view, null)
    }

    private fun duration(row: JsonObject): JsonElement = buildJsonObject {
        put("duration", (row["record"] as? JsonObject)?.get("duration") ?: JsonNull)
    }

    private fun read(
        core: (String, String) -> String,
        library: List<RunDetailRecipe>?,
        units: ViewUnits,
        of: kotlinx.serialization.json.JsonObjectBuilder.() -> Unit,
    ): RunDetailView? {
        val input = buildJsonObject {
            of()
            put("library", library?.let { CoreJson.encodeToJsonElement(ListSerializer(RunDetailRecipe.serializer()), it) } ?: JsonNull)
            put("units", CoreJson.encodeToJsonElement(ViewUnits.serializer(), units))
        }
        return coffee.crema.ui.coreJson.decodeFromString<RunDetailView?>(core("run_detail_view", input.toString()))
    }
}

/** The section of [row], read again when the row, the history or the library changes; null = it has none. */
@Composable
fun rememberRunSection(vm: MainViewModel, row: ShotRow?, ui: MainUiState): RunSection? {
    var section by remember { mutableStateOf<RunSection?>(null) }
    LaunchedEffect(row?.id, ui.history.version, ui.brewLibrary, ui.weightUnit, ui.tempUnit) {
        section = if (row != null) vm.runSection(row) else null
    }
    // The row before this one's section never shows.
    return section?.takeIf { it.rowId == row?.id }
}

/** What the section's buttons do; the shell asks about unsaved edits first. */
class RunSectionActions(
    /** When the run's shot was pulled, "18:04"; null = not in the history. */
    val shotTime: (id: String) -> String?,
    val onOpenShot: (id: String) -> Unit,
    val onMakeAgain: (recipeId: String) -> Unit,
    /** The name of the recipe "Update … from this" changes, and Edit opens; null = neither is offered. */
    val updateRecipe: String?,
    val onUpdateRecipe: () -> Unit,
    val onEditRecipe: (recipeId: String) -> Unit,
    val onSaveAsRecipe: () -> Unit,
    /** "Not part of a recipe"; `said` is the core's line for the message. */
    val onTakeOut: (said: String) -> Unit,
)

/** Shot [id]'s time of day as History's rows show it, "18:04"; null = not in the history. */
internal fun MainUiState.historyShotTime(id: String): String? =
    history[id]?.let { SimpleDateFormat("HH:mm", Locale.getDefault()).format(Date(it.completedAtMs)) }

/** A step's tile; null = made on a newer Crema. */
internal fun stepIcon(kind: StepKindName?): String = when (kind) {
    StepKindName.Shot -> "coffee"
    StepKindName.Steam -> "wind"
    StepKindName.Water, StepKindName.Pour -> "drop"
    StepKindName.Bloom -> "plant"
    StepKindName.Add -> "plus"
    StepKindName.Wait -> "hourglass"
    StepKindName.Steep -> "cooking-pot"
    StepKindName.Stir -> "arrows-clockwise"
    StepKindName.Press -> "arrow-line-down"
    StepKindName.Drawdown -> "funnel"
    StepKindName.Instruction -> "info"
    null -> "question"
}

/** A number stays on its unit's line: "29 s". */
private val NUMBER_UNIT = Regex("(\\d) (?=\\S)")
private fun unbroken(text: String) = text.replace(NUMBER_UNIT, "$1\u00a0")

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun RunSectionCard(section: RunSection, actions: RunSectionActions, phone: Boolean, modifier: Modifier = Modifier) {
    val view = section.view
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    Column(modifier.fillMaxWidth().testTag("run-section"), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), itemVerticalAlignment = Alignment.CenterVertically) {
            Eyebrow("Recipe")
            if (view.name.isNotBlank()) {
                // The dot stays on the name's line when the status wraps.
                Row(Modifier.testTag("run-recipe-name")) {
                    Text(
                        view.name, style = MaterialTheme.typography.bodyMedium.copy(fontWeight = FontWeight.SemiBold), color = MaterialTheme.colorScheme.onSurface,
                        maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = false),
                    )
                    if (view.status != null || view.facts.isNotEmpty()) Text(" ·", style = MaterialTheme.typography.bodyMedium, color = quiet)
                }
            }
            view.status?.takeIf { view.partial }?.let { status ->
                Surface(shape = MaterialTheme.shapes.extraLarge, color = MaterialTheme.colorScheme.tertiaryContainer) {
                    Text(
                        status, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onTertiaryContainer,
                        modifier = Modifier.padding(horizontal = 8.dp, vertical = 2.dp),
                    )
                }
            }
            val facts = listOfNotNull(view.status.takeUnless { view.partial }) + view.facts
            if (facts.isNotEmpty()) Text(facts.joinToString(" · "), style = MaterialTheme.typography.bodySmall, color = quiet)
        }
        Surface(shape = MaterialTheme.shapes.large, color = MaterialTheme.colorScheme.surfaceContainer, modifier = Modifier.fillMaxWidth()) {
            Column {
                view.parts.forEachIndexed { i, part ->
                    if (i > 0) HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
                    PartRow(part, section.rowId, actions)
                }
                if (view.deleted) {
                    if (view.parts.isNotEmpty()) HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
                    DeletedNotice(view, phone)
                }
                Actions(section, actions, phone)
            }
        }
    }
}

@Composable
private fun PartRow(part: RunDetailPart, rowId: String, actions: RunSectionActions) {
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    val other = part.shotId?.takeIf { it != rowId }
    val time = other?.let { actions.shotTime(it) }
    Row(
        Modifier.fillMaxWidth()
            .then(
                if (other != null && time != null) {
                    Modifier.clickable(role = Role.Button, onClickLabel = "Open the shot at $time") { actions.onOpenShot(other) }.testTag("run-open-shot")
                } else {
                    Modifier.semantics(mergeDescendants = true) {}.testTag("run-part")
                },
            )
            .heightIn(min = 48.dp)
            .padding(horizontal = 14.dp, vertical = 12.dp),
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Text("${part.number}", style = MaterialTheme.typography.labelMedium, color = quiet, modifier = Modifier.width(14.dp).padding(top = 8.dp))
        Surface(shape = RoundedCornerShape(10.dp), color = MaterialTheme.colorScheme.surfaceContainerHigh) {
            Box(Modifier.size(34.dp), contentAlignment = Alignment.Center) { PhIcon(stepIcon(part.kind), sizeDp = 16) }
        }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(part.title, style = MaterialTheme.typography.bodyMedium.copy(fontWeight = FontWeight.SemiBold))
            Text(
                buildAnnotatedString {
                    part.value.forEach { t -> if (t.quiet) withStyle(SpanStyle(color = quiet)) { append(unbroken(t.text)) } else append(unbroken(t.text)) }
                },
                style = MaterialTheme.typography.bodyMedium,
            )
            part.note?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = quiet) }
        }
        if (part.shotId == rowId) {
            Text("this shot", style = MaterialTheme.typography.labelSmall, color = quiet, modifier = Modifier.padding(top = 8.dp))
        } else if (time != null) {
            Row(Modifier.padding(top = 6.dp), horizontalArrangement = Arrangement.spacedBy(4.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(time, style = MaterialTheme.typography.labelMedium)
                PhIcon("caret-right", sizeDp = 14)
            }
        }
    }
}

private fun dayMonth(ms: Long): String = SimpleDateFormat("d MMM", Locale.getDefault()).format(Date(ms))

@Composable
private fun DeletedNotice(view: RunDetailView, phone: Boolean) {
    val on = view.deletedAt?.let { " on ${dayMonth(it)}" }.orEmpty()
    val made = view.madeAs?.takeUnless { phone }?.let { " of the recipe as it was made: $it" }.orEmpty()
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 12.dp).testTag("run-deleted"),
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        PhIcon("info", sizeDp = 16)
        Text(
            buildAnnotatedString {
                withStyle(SpanStyle(fontWeight = FontWeight.SemiBold)) { append("${view.name.ifBlank { "This recipe" }} was deleted") }
                append("$on. This run keeps a frozen copy$made.")
            },
            style = MaterialTheme.typography.bodySmall,
        )
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Actions(section: RunSection, actions: RunSectionActions, phone: Boolean) {
    val view = section.view
    val again = view.makeAgain
    HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
    Row(Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 10.dp), verticalAlignment = Alignment.CenterVertically) {
        FlowRow(
            Modifier.weight(1f),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
            itemVerticalAlignment = Alignment.CenterVertically,
        ) {
            if (again != null) {
                CremaButton(
                    onClick = { actions.onMakeAgain(again) }, variant = CremaButtonVariant.Tonal, icon = "play",
                    label = "Make again", modifier = Modifier.testTag("run-make-again"),
                )
            }
            actions.updateRecipe?.let { name ->
                CremaButton(
                    onClick = actions.onUpdateRecipe, variant = CremaButtonVariant.Tonal, icon = "arrow-right",
                    label = if (phone) "Update…" else "Update $name from this",
                    modifier = Modifier.testTag("run-update").semantics { contentDescription = "Update $name from this" },
                )
            }
            if (again == null) {
                CremaButton(
                    onClick = actions.onSaveAsRecipe, icon = "copy",
                    variant = if (view.deleted) CremaButtonVariant.Filled else CremaButtonVariant.Tonal,
                    label = "Save as recipe", modifier = Modifier.testTag("run-save-as-recipe"),
                )
                if (view.deleted && !phone) Note("from the frozen copy · Make again needs the recipe")
            }
        }
        // A phone keeps these in its bar's ⋮.
        if (!phone) {
            val items = recipeMenu(section, actions)
            if (items.isNotEmpty()) CremaOverflowMenu(items)
        }
    }
}

/** The section's ⋯: Edit, Save as a new recipe while Make again has the button, and Not part of a recipe. */
internal fun recipeMenu(section: RunSection, actions: RunSectionActions): List<OverflowItem> = buildList {
    val id = section.recipeId
    val name = actions.updateRecipe
    if (id != null && name != null) add(OverflowItem("pencil-simple", "Edit $name", { actions.onEditRecipe(id) }))
    if (section.view.makeAgain != null) add(OverflowItem("copy", "Save as a new recipe…", actions.onSaveAsRecipe))
    section.view.parts.firstOrNull { it.shotId == section.rowId }?.takeOut?.let { said ->
        add(OverflowItem("x", "Not part of a recipe", { actions.onTakeOut(said) }))
    }
}
