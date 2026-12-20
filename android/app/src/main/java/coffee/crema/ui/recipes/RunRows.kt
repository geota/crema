package coffee.crema.ui.recipes

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.constrainWidth
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coffee.crema.brew.CoreJson
import coffee.crema.core.RunDetailRecipe
import coffee.crema.core.RunRowTag
import coffee.crema.core.RunRowView
import coffee.crema.core.ViewUnits
import coffee.crema.history.ShotList
import coffee.crema.history.ShotRow
import coffee.crema.history.beanLabel
import coffee.crema.history.grindLabel
import coffee.crema.ui.MainUiState
import coffee.crema.ui.MainViewModel
import coffee.crema.ui.theme.JetBrainsMono
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject

/**
 * What History's rows say about the recipe they came from (recipes-unified
 * §4.6, #1224): its name, who it was for, its tags and what its other steps
 * did. Every word is the core's (`run_row_views`).
 */
object RunRows {
    /** The rows asked about come in blocks of this many, with one block of lead each way. */
    const val BLOCK = 32

    /** The rows to ask about while [first] to [last] are on screen: whole blocks, so a scroll of one row asks nothing new. */
    fun range(first: Int, last: Int, count: Int): IntRange =
        ((first / BLOCK - 1) * BLOCK).coerceAtLeast(0) until ((last / BLOCK + 2) * BLOCK).coerceAtMost(count)

    /** A row that may have come from a recipe. */
    fun mayHave(row: ShotRow): Boolean = row.run != null || !row.recipeName.isNullOrBlank()

    /** Each of [rows]' view by its id; a row that came from no recipe, or whose run isn't in [runs], has none. */
    fun views(core: (String, String) -> String, rows: List<ShotRow>, runs: List<String>, library: List<RunDetailRecipe>?, units: ViewUnits): Map<String, RunRowView> {
        val input = buildJsonObject {
            put("rows", JsonArray(rows.map(::slim)))
            put("runs", JsonArray(runs.map { CoreJson.parseToJsonElement(it) }))
            put("library", library?.let { CoreJson.encodeToJsonElement(ListSerializer(RunDetailRecipe.serializer()), it) } ?: JsonNull)
            put("units", CoreJson.encodeToJsonElement(ViewUnits.serializer(), units))
        }
        val views = coffee.crema.ui.coreJson.decodeFromString<List<RunRowView?>>(core("run_row_views", input.toString()))
        return rows.zip(views).mapNotNull { (row, view) -> view?.let { row.id to it } }.toMap()
    }

    /** The part of a row the core reads. */
    private fun slim(row: ShotRow) = buildJsonObject {
        put("id", JsonPrimitive(row.id))
        put("run", row.run ?: JsonNull)
        put("runOnly", JsonPrimitive(row.runOnly))
        put("recipeName", JsonPrimitive(row.recipeName))
        put("brewMethod", JsonPrimitive(row.brewMethod))
        put("metadata", buildJsonObject { put("drinker", JsonPrimitive(row.drinker)) })
        put("record", buildJsonObject { put("duration", JsonPrimitive(row.durationMs)) })
    }
}

/**
 * The views of the rows [state] shows and those near them, by row id. A row
 * without one is drawn as any other. [toRow] maps a list item to a row, as
 * in [coffee.crema.ui.TrackVisibleRows].
 */
@Composable
fun rememberRunRows(vm: MainViewModel, list: ShotList, state: LazyListState, ui: MainUiState, toRow: (Int) -> Int = { it }): Map<String, RunRowView> {
    val map by rememberUpdatedState(toRow)
    var views by remember { mutableStateOf(emptyMap<String, RunRowView>()) }
    val on = ui.recipeRun.onRecipes
    LaunchedEffect(list, state, ui.history.version, ui.brewLibrary, ui.weightUnit, ui.tempUnit, on) {
        if (!on) {
            views = emptyMap()
            return@LaunchedEffect
        }
        snapshotFlow {
            val items = state.layoutInfo.visibleItemsInfo
            val first = map(items.firstOrNull()?.index ?: state.firstVisibleItemIndex)
            val last = map(items.lastOrNull()?.index ?: state.firstVisibleItemIndex)
            RunRows.range(first.coerceAtLeast(0), last.coerceAtLeast(0), list.count ?: 0).mapNotNull(list::rowAt).filter(RunRows::mayHave)
        }.distinctUntilChanged().collectLatest { rows ->
            if (rows.isEmpty()) return@collectLatest
            val read = vm.runRows(rows)
            // Rows further off keep theirs, so the list above doesn't change height.
            views = views - rows.mapTo(HashSet()) { it.id } + read
        }
    }
    return views
}

/** Characters of a recipe's name that stay before its tags give way. */
private const val NAME_KEPT = 12

/** A row's title when a recipe made it: its name, who it was for and [marks] ("pinned"), then its tags. */
@Composable
fun RunRowTitle(view: RunRowView, marks: String, style: TextStyle, modifier: Modifier = Modifier) {
    val quiet = SpanStyle(color = MaterialTheme.colorScheme.onSurfaceVariant, fontWeight = FontWeight.Normal)
    Layout(
        modifier = modifier,
        content = {
            Text(
                buildAnnotatedString {
                    append(view.name)
                    withStyle(quiet) { append(view.drinker?.let { " · $it" }.orEmpty() + marks) }
                },
                style = style,
                color = MaterialTheme.colorScheme.onSurface,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.testTag("run-row-name"),
            )
            view.tags.forEach { Tag(it) }
        },
    ) { measurables, constraints ->
        val name = measurables.first()
        val tags = measurables.drop(1)
        val gap = 6.dp.roundToPx()
        // An average character is a little over half the text's size wide.
        val kept = minOf(name.maxIntrinsicWidth(Constraints.Infinity), (style.fontSize.toPx() * 0.58f * NAME_KEPT).toInt())
        val widths = tagWidths(tags.map { it.maxIntrinsicWidth(Constraints.Infinity) + gap }, constraints.maxWidth - kept, gap + 20.dp.roundToPx())
        val drawn = tags.zip(widths).filter { it.second > 0 }.map { (tag, w) -> tag.measure(Constraints(maxWidth = w - gap)) }
        val title = name.measure(Constraints(maxWidth = (constraints.maxWidth - widths.sum()).coerceAtLeast(0)))
        val height = maxOf(title.height, drawn.maxOfOrNull { it.height } ?: 0)
        layout(constraints.constrainWidth(title.width + widths.sum()), height) {
            title.placeRelative(0, (height - title.height) / 2)
            var x = title.width
            drawn.forEach {
                x += gap
                it.placeRelative(x, (height - it.height) / 2)
                x += it.width
            }
        }
    }
}

/** The room each tag gets out of [room], its gap included: all it asks for, else a share, and none below [least]. */
internal fun tagWidths(asked: List<Int>, room: Int, least: Int): List<Int> {
    val all = asked.sum()
    if (all <= room) return asked
    return asked.map { (it.toLong() * room.coerceAtLeast(0) / all).toInt() }.map { if (it < least) 0 else it }
}

@Composable
private fun Tag(tag: RunRowTag) {
    val colors = MaterialTheme.colorScheme
    Text(
        tag.text,
        style = MaterialTheme.typography.labelSmall.copy(fontSize = 10.sp, lineHeight = 14.sp),
        color = if (tag.warn) colors.onTertiaryContainer else colors.onSurfaceVariant,
        maxLines = 1,
        overflow = TextOverflow.Ellipsis,
        modifier = Modifier
            .background(if (tag.warn) colors.tertiaryContainer else colors.onSurface.copy(alpha = 0.07f), RoundedCornerShape(999.dp))
            .padding(horizontal = 6.dp),
    )
}

/** A line's height under the name of a row that may have come from a recipe, at any text size. */
private val LINE = 16.sp

/**
 * How many lines a row keeps room for under its name, so it has one height
 * before and after its run is read: the steps' line and the quiet line of a
 * row in a run, the quiet line of a brew from before recipes.
 */
internal fun linesKept(row: ShotRow, on: Boolean): Int = when {
    !on -> 0
    row.run != null -> 2
    RunRows.mayHave(row) -> 1
    else -> 0
}

/** The lines under a row's name: what the run's other steps did ("+ milk 152 g · 33 s"), then the quiet [line]. */
@Composable
fun RunRowLines(parts: String?, line: String?, style: TextStyle, color: Color) {
    val height = with(LocalDensity.current) { LINE.toDp() }
    parts?.let {
        Box(Modifier.height(height), contentAlignment = Alignment.CenterStart) {
            Text(
                it,
                style = TextStyle(fontFamily = JetBrainsMono, fontSize = 12.sp, fontFeatureSettings = "tnum"),
                color = MaterialTheme.colorScheme.onSurface.copy(alpha = 0.8f),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.testTag("run-row-parts"),
            )
        }
    }
    line?.let {
        Box(Modifier.height(height), contentAlignment = Alignment.CenterStart) {
            Text(it, style = style, color = color, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
    }
}

/** Room above and below for the lines of [kept] this row doesn't have; [spacing] is the column's. */
@Composable
fun Modifier.runRowRoom(kept: Int, parts: String?, line: String?, spacing: Dp): Modifier {
    val missing = kept - listOfNotNull(parts, line).size
    if (missing <= 0) return this
    return padding(vertical = with(LocalDensity.current) { (LINE.toDp() + spacing) * missing / 2 })
}

/** The quiet line of a recipe's row: its bean, profile and grind, or the core's words for a run with neither shot nor brew. */
internal fun runRowLine(view: RunRowView, row: ShotRow): String? =
    if (view.time != null) view.note else listOfNotNull(row.beanLabel, row.profileName, row.grindLabel, view.note).filter { it.isNotBlank() }.joinToString(" · ").ifBlank { null }
