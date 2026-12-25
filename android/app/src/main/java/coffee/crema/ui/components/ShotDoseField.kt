package coffee.crema.ui.components

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import coffee.crema.history.ShotMeta
import coffee.crema.history.ShotRow
import coffee.crema.history.doseProvenanceSource
import coffee.crema.history.methodRatioLabel
import coffee.crema.ui.CoreBounds

/*
 * Shot detail's dose stepper and Save (X43, amended 2026-12-10, second
 * layout): every field edits the shot's draft in place; Save in the header
 * (next to ⋮, always there, greyed out until something differs) writes it,
 * and "Discard changes" in ⋮ drops it. The dose sits with the other editable
 * values below the chart: Grind and Dose side by side under the rating, the
 * dose styled like the grind, with where it came from under it, and the
 * ratio it would leave while it's pending. Web's `ShotDetail.svelte` is the
 * same.
 */

/** Test tags of the detail's Save, its dose stepper and the line under it. */
const val SHOT_SAVE_TAG = "shot-edits-save"
const val SHOT_DOSE_STEPPER_TAG = "dose-stepper"
const val SHOT_DOSE_SOURCE_TAG = "dose-source"

/** The ⋮ item that drops every pending edit. */
const val DISCARD_CHANGES_LABEL = "Discard changes"

/**
 * The line under the dose stepper: where [shown]'s dose came from (the
 * core's `source`, "typed (weighed 18.1 g)"), and, while the dose is
 * [pending], "· ratio 1:2.2", the core's ratio of the shot as Save would
 * leave it. Null when there's nothing to say.
 */
fun shotDoseCaption(shown: ShotMeta, pending: Boolean, weightUnit: String): String? {
    val source = shown.doseProvenanceSource(weightUnit)
    val ratio = if (pending) shown.methodRatioLabel()?.let { "ratio $it" } else null
    return listOfNotNull(source, ratio).joinToString(" · ").ifEmpty { null }
}

/**
 * The dose stepper, styled like [ShotGrindStepper] with its "DOSE" label,
 * and [shotDoseCaption] under it. [stored] is the shot as saved, [shown] as
 * Save would leave it; each step goes to [onChange] (held until Save).
 */
@Composable
fun ShotDoseStepper(
    stored: ShotRow,
    shown: ShotRow,
    weightUnit: String,
    onChange: (Float) -> Unit,
    modifier: Modifier = Modifier,
) {
    val pending = shown.doseG != stored.doseG
    val caption = remember(shown.doseG, shown.doseSource, shown.doseWeighed, shown.yieldG, pending, weightUnit) {
        shotDoseCaption(shown, pending, weightUnit)
    }
    val bounds = CoreBounds.qc.doseG
    Column(modifier, horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(2.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Eyebrow("Dose")
            CremaStepper(
                value = (shown.doseG ?: shown.weighedGrams() ?: 18f).toDouble(),
                unit = "g",
                // No dose shows none; the first step starts from the weighed one.
                blank = if (shown.doseG == null) StepperBlank("", shown.weighedGrams()?.toDouble() ?: 18.0) else null,
                onChange = { onChange(it.toFloat()) },
                // A typed dose joins the draft as it's typed (review 8).
                commitAsTyped = true,
                step = bounds.step.toDouble(),
                min = bounds.min.toDouble(),
                max = bounds.max.toDouble(),
                modifier = Modifier.testTag(SHOT_DOSE_STEPPER_TAG),
            )
        }
        if (caption != null) {
            Text(
                caption,
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.testTag(SHOT_DOSE_SOURCE_TAG),
            )
        }
    }
}

/**
 * Grind and Dose side by side, wrapping Dose onto its own line only when
 * the two don't fit. [dose] is null on a brew log (its dose is one of its
 * facts); [grind] is the grind stepper with its label. [tds] takes a line of
 * its own under them.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun ShotGrindDoseRow(
    grind: @Composable () -> Unit,
    dose: (@Composable () -> Unit)?,
    modifier: Modifier = Modifier,
    tds: (@Composable () -> Unit)? = null,
) {
    FlowRow(
        modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalArrangement = Arrangement.spacedBy(8.dp),
        itemVerticalAlignment = Alignment.Top,
    ) {
        grind()
        dose?.invoke()
        tds?.invoke()
    }
}

/** The weighed capture's grams, the stepper's start for a shot with no dose. */
private fun ShotMeta.weighedGrams(): Float? =
    (doseWeighed?.get("grams") as? kotlinx.serialization.json.JsonPrimitive)?.content?.toFloatOrNull()
