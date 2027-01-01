package coffee.crema.ui.components

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import coffee.crema.core.BehindLabel
import coffee.crema.core.BehindLabelInput
import coffee.crema.core.BehindShot
import coffee.crema.core.GraphBehind
import coffee.crema.history.ShotRow as HistoryRow
import coffee.crema.history.StoredShot
import coffee.crema.history.liveCoffeeLookup
import coffee.crema.history.shotCoffee
import coffee.crema.ui.MainUiState
import coffee.crema.ui.MainViewModel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.json.Json
import java.util.TimeZone

/** The core's words for [shot] at [nowMs]; null when it can't say. */
internal fun behindWords(shot: BehindShot, weightUnit: String, nowMs: Long): BehindLabel? = runCatching {
    fun offsetMin(atMs: Long) = TimeZone.getDefault().getOffset(atMs) / 60_000
    val input = BehindLabelInput(nowMs, offsetMin(nowMs), offsetMin(shot.completedAt), weightUnit)
    Json.decodeFromString(
        BehindLabel.serializer(),
        coffee.crema.core.behindLabel(
            Json.encodeToString(BehindShot.serializer(), shot.copy(points = emptyList())),
            Json.encodeToString(BehindLabelInput.serializer(), input),
        ),
    )
}.getOrNull()

/**
 * Which earlier shot is behind the graph, above it, and the choice it opens
 * (shot-insight spec, part B): the setting "Behind the graph" itself. Nothing
 * while there is none.
 */
@Composable
fun BehindLabel(vm: MainViewModel, ui: MainUiState, wide: Boolean, modifier: Modifier = Modifier) {
    val shot by vm.behindShot.collectAsStateWithLifecycle()
    var open by remember { mutableStateOf(false) }
    // The label names the day, and Brew stays open overnight.
    val now by produceState(System.currentTimeMillis()) {
        while (true) {
            delay(60_000)
            value = System.currentTimeMillis()
        }
    }
    val words = remember(shot, ui.weightUnit, now) { shot?.let { behindWords(it, ui.weightUnit, now) } }
    if (words != null) {
        Surface(
            onClick = { open = true },
            modifier = modifier.testTag("behind-label").semantics { contentDescription = "Behind the graph: ${words.long}. Change it" },
            shape = CircleShape,
            color = androidx.compose.ui.graphics.Color.Transparent,
            border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
        ) {
            Row(
                Modifier.heightIn(min = 32.dp).padding(horizontal = 12.dp).clearAndSetSemantics {},
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(7.dp),
            ) {
                PhIcon("target", sizeDp = 16, tint = MaterialTheme.colorScheme.primary)
                Text(
                    buildAnnotatedString {
                        if (wide) append("Behind: ")
                        withStyle(SpanStyle(color = MaterialTheme.colorScheme.onSurface, fontWeight = FontWeight.Medium)) { append(if (wide) words.long else words.short) }
                    },
                    Modifier.weight(1f, fill = false),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                PhIcon("caret-down", sizeDp = 12, tint = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
    }
    if (open) SheetFrame("Behind the graph", wide, "behind-choices", onClose = { open = false }) {
        Column(Modifier.padding(start = 20.dp, end = 20.dp, bottom = 20.dp)) {
            CHOICES.forEachIndexed { i, (value, label, sub) ->
                if (i > 0) HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
                val on = value == (ui.graphBehind ?: GraphBehind.Off)
                Row(
                    Modifier.fillMaxWidth()
                        .selectable(on, role = Role.RadioButton) {
                            open = false
                            vm.setGraphBehind(value)
                        }
                        .heightIn(min = 48.dp).padding(vertical = 12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    RadioButton(selected = on, onClick = null)
                    Column {
                        Text(label, style = MaterialTheme.typography.bodyLarge, color = MaterialTheme.colorScheme.onSurface)
                        if (sub != null) Text(sub, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
            }
        }
    }
}

private val CHOICES = listOf(
    Triple(GraphBehind.Marked, "Shot to match", "The one you marked for this coffee and profile"),
    Triple(GraphBehind.Last, "Last shot", "With this coffee and profile"),
    Triple(GraphBehind.Off, "Nothing", null),
)

/** Settings' row for the same choice. */
@Composable
fun GraphBehindRow(value: GraphBehind?, onChange: (GraphBehind) -> Unit, stacked: Boolean = false) = CremaSettingsRow(
    "Behind the graph",
    "Draws an earlier shot of the same coffee and profile, faint, behind the live one. Mark a shot to match in History.",
    last = true,
    stacked = stacked,
) {
    CremaSegmentedButton(
        options = CHOICES.map { (v, label) -> SegOption(v.string, label) },
        value = (value ?: GraphBehind.Off).string,
        onChange = { id -> onChange(GraphBehind.entries.first { it.string == id }) },
        // Its own widest segment leaves "Shot to match" a hair too little room.
        groupWidth = if (stacked) null else 372.dp,
        fillWidth = stacked,
    )
}

/**
 * "Use this" on a saved shot, and its way back (shot-insight spec, part B).
 * Offered when the core takes [full], the whole shot; a marked one keeps it
 * whatever it says, to be undone.
 */
@Composable
fun ShotToMatchRow(vm: MainViewModel, shot: HistoryRow, full: StoredShot?, modifier: Modifier = Modifier) {
    val marks by vm.matchMarks.collectAsStateWithLifecycle()
    val on = shot.id in marks
    val usable = coffee.crema.ui.rememberOffMain(full) { full?.let(vm::canMatch) } == true
    if (!on && !usable) return
    val ui by vm.ui.collectAsStateWithLifecycle()
    val coffee = remember(shot, ui.beans, ui.roasters) {
        shotCoffee(shot, liveCoffeeLookup(ui.beans, ui.roasters))?.let { listOfNotNull(it.roaster, it.name).joinToString(" · ") }
    }
    val scope = rememberCoroutineScope()
    var busy by remember(shot.id) { mutableStateOf(false) }
    Column(modifier.fillMaxWidth().testTag("shot-to-match"), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Column(Modifier.weight(1f)) {
                Text("Shot to match", style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurface)
                Text(
                    if (on) "For ${listOfNotNull(coffee, shot.profileName).filter { it.isNotBlank() }.joinToString(", ")}"
                    else "Shown behind the graph next time you brew this coffee with this profile",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            CremaButton(
                onClick = {
                    if (!busy) {
                        busy = true
                        scope.launch {
                            vm.markToMatch(shot.id, !on).join()
                            busy = false
                        }
                    }
                },
                modifier = Modifier.semantics {
                    selected = on
                    contentDescription = if (on) "Stop using this as the shot to match" else "Use this as the shot to match"
                },
                variant = if (on) CremaButtonVariant.Filled else CremaButtonVariant.Tonal,
                icon = if (on) "check" else null,
                label = if (on) "In use" else "Use this",
            )
        }
    }
}

/** A list row's mark on the shot to match, after its name, where a pinned shot says so. */
@Composable
fun ShotToMatchMark() = PhIcon("target", Modifier.testTag("row-match"), tint = MaterialTheme.colorScheme.primary, sizeDp = 14, contentDescription = "Shot to match")
