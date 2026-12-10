package coffee.crema.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import androidx.compose.ui.zIndex
import coffee.crema.history.ShotMeta
import coffee.crema.history.ShotRow
import coffee.crema.history.doseProvenanceLine
import coffee.crema.history.isBrewLog
import coffee.crema.ui.CoreBounds
import coffee.crema.ui.ShotEditSession

/*
 * Shot detail's dose line and its edits row (X43, amended 2026-12-10): the
 * dose with its source, "Dose 18.4 g · typed (weighed 18.1 g)", an "Edit
 * dose" pill, and one compact row — the dose stepper while it's open,
 * Discard, Save — that every pending edit of the shot shares. Nothing is
 * written, re-settled or synced until Save; Discard drops every edit. The row
 * shows while the stepper is open or anything is unsaved, and sticks to the
 * top of the detail's scroll area once scrolled past ([stickyTop]), so the
 * unsaved state stays in sight. Web's `ShotDetail.svelte` is the same.
 */

/** Test tags of the edits row. */
const val SHOT_EDITS_ROW_TAG = "shot-edits-row"
const val SHOT_EDITS_SAVE_TAG = "shot-edits-save"
const val SHOT_EDITS_DISCARD_TAG = "shot-edits-discard"

/**
 * The dose line and the edits row. [row] is the shot as stored, [shown] as
 * Save would leave it. [onDoseChange] gets each step; [onSave] saves every
 * pending edit. [centered] lays the line out as the phone's centred meta
 * lines do.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun ShotEditsLine(
    row: ShotRow,
    shown: ShotRow,
    session: ShotEditSession,
    weightUnit: String,
    onDoseChange: (Float) -> Unit,
    onSave: () -> Unit,
    sticky: StickyScroll?,
    modifier: Modifier = Modifier,
    centered: Boolean = false,
) {
    val machine = !row.isBrewLog
    val editing = machine && session.editingDose(row.id)
    val unsaved = session.unsaved(row)
    val line = remember(shown.doseG, shown.doseSource, shown.doseWeighed, weightUnit) { shown.doseProvenanceLine(weightUnit) }
    val align = if (centered) Alignment.CenterHorizontally else Alignment.Start
    Column(
        modifier.fillMaxWidth().testTag("dose-provenance"),
        horizontalAlignment = align,
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        if (machine) {
            FlowRow(
                horizontalArrangement = Arrangement.spacedBy(12.dp, align),
                verticalArrangement = Arrangement.Center,
                itemVerticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    "Dose ${line ?: "—"}",
                    style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.testTag("dose-line"),
                )
                if (!editing) {
                    CremaPillButton(icon = "pencil-simple", label = "Edit dose", onClick = { session.openDoseEditor(row.id) })
                }
            }
        }
        if (editing || unsaved) {
            Row(
                (if (sticky != null) Modifier.stickyTop(sticky) else Modifier)
                    .fillMaxWidth()
                    .background(MaterialTheme.colorScheme.background)
                    .padding(vertical = 2.dp)
                    .testTag(SHOT_EDITS_ROW_TAG),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(4.dp, if (centered) Alignment.CenterHorizontally else Alignment.Start),
            ) {
                if (editing) {
                    val bounds = CoreBounds.qc.doseG
                    CremaStepper(
                        value = (shown.doseG ?: row.weighedGrams() ?: 18f).toDouble(),
                        unit = "g",
                        onChange = { onDoseChange(it.toFloat()) },
                        step = bounds.step.toDouble(),
                        min = bounds.min.toDouble(),
                        max = bounds.max.toDouble(),
                        style = CremaStepperStyle.BareCompact,
                        modifier = Modifier.testTag("dose-stepper"),
                    )
                } else {
                    Text(
                        "Unsaved changes",
                        style = MaterialTheme.typography.labelMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(end = 4.dp),
                    )
                }
                CremaButton(
                    onClick = session::discard,
                    variant = CremaButtonVariant.Text,
                    label = "Discard",
                    modifier = Modifier.height(36.dp).testTag(SHOT_EDITS_DISCARD_TAG),
                )
                CremaButton(
                    onClick = onSave,
                    variant = CremaButtonVariant.Tonal,
                    enabled = unsaved,
                    label = "Save",
                    modifier = Modifier.height(36.dp).testTag(SHOT_EDITS_SAVE_TAG),
                )
            }
        }
    }
}

/** The weighed capture's grams, the stepper's start for a shot with no dose. */
private fun ShotMeta.weighedGrams(): Float? =
    (doseWeighed?.get("grams") as? kotlinx.serialization.json.JsonPrimitive)?.content?.toFloatOrNull()

/**
 * A scroll area whose rows can stick to its top ([stickyTop]): put
 * [stickyViewport] on the scrolling container ahead of its `verticalScroll`.
 */
@Stable
class StickyScroll {
    internal var viewportTop by mutableFloatStateOf(0f)
}

@Composable
fun rememberStickyScroll(): StickyScroll = remember { StickyScroll() }

/** Marks the scroll area's viewport for [stickyTop]; before `verticalScroll` in the chain. */
fun Modifier.stickyViewport(sticky: StickyScroll): Modifier =
    onGloballyPositioned { sticky.viewportTop = it.positionInRoot().y }

/**
 * Keeps this row at the top of [sticky]'s viewport once it's scrolled past:
 * drawn moved down by how far above the top it would be, over what follows.
 * Its own place in the layout doesn't move, so nothing below jumps.
 */
fun Modifier.stickyTop(sticky: StickyScroll): Modifier = composed {
    var top by remember { mutableFloatStateOf(0f) }
    this
        .onGloballyPositioned { top = it.positionInRoot().y - sticky.viewportTop }
        .zIndex(10f)
        .graphicsLayer { translationY = (-top).coerceAtLeast(0f) }
}
