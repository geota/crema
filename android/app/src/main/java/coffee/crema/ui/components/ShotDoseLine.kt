package coffee.crema.ui.components

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import coffee.crema.history.ShotMeta
import coffee.crema.history.doseProvenanceLine
import coffee.crema.history.editedDose
import coffee.crema.ui.CoreBounds

/*
 * A machine shot's dose in its detail (X43, #666): one line with its source,
 * "Dose 18.4 g · typed (weighed 18.1 g)", and a stepper behind "Edit dose".
 * Stepping writes, re-settles and syncs nothing: the dose waits here until
 * Save, which hands it on once; Discard puts it back. The detail guards an
 * unsaved dose with [rememberConfirmLeave] (phone and tablet), and web's
 * `ShotDetail.svelte` is the same.
 */

/** The dose stepped on one shot's detail and not yet saved. */
@Stable
class ShotDoseDraft {
    /** The stepper is open. */
    var editing by mutableStateOf(false)

    /** The stepped dose, grams; null until the first step. */
    var pending by mutableStateOf<Float?>(null)

    /** Whether the stepped dose differs from [saved] (the shot's dose). */
    fun unsaved(saved: Float?): Boolean = pending.let { it != null && it != saved }

    /** Close the stepper and forget the stepped dose. */
    fun discard() {
        pending = null
        editing = false
    }
}

/** One draft per shot: a new shot starts clean. */
@Composable
fun rememberShotDoseDraft(shotId: String): ShotDoseDraft = remember(shotId) { ShotDoseDraft() }

/**
 * The dose line and its editor. [onSave] gets the new dose once, on Save, and
 * only when it changed; a dose stepped up and back leaves Save disabled.
 * [centered] lays the line out as the phone's centred meta lines do.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun ShotDoseLine(
    shot: ShotMeta,
    draft: ShotDoseDraft,
    weightUnit: String,
    onSave: (Float) -> Unit,
    modifier: Modifier = Modifier,
    centered: Boolean = false,
) {
    val pending = draft.pending
    val unsaved = draft.unsaved(shot.doseG)
    // An unsaved dose reads as the core's edit would save it ("typed").
    val line = remember(shot.doseG, shot.doseSource, shot.doseWeighed, pending, unsaved, weightUnit) {
        if (unsaved && pending != null) {
            val edit = runCatching { shot.editedDose(pending) }.getOrNull()
            shot.doseProvenanceLine(weightUnit, edit?.doseG, edit?.doseSource)
        } else {
            shot.doseProvenanceLine(weightUnit)
        }
    }
    val align = if (centered) Alignment.CenterHorizontally else Alignment.Start
    Column(
        modifier.fillMaxWidth().testTag("dose-provenance"),
        horizontalAlignment = align,
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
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
            if (!draft.editing) {
                CremaPillButton(icon = "pencil-simple", label = "Edit dose", onClick = { draft.editing = true })
            }
        }
        if (draft.editing) {
            val bounds = CoreBounds.qc.doseG
            CremaStepper(
                label = "Dose",
                value = (pending ?: shot.doseG ?: shot.weighedGrams() ?: 18f).toDouble(),
                unit = "g",
                onChange = { draft.pending = it.toFloat() },
                step = bounds.step.toDouble(),
                min = bounds.min.toDouble(),
                max = bounds.max.toDouble(),
                style = CremaStepperStyle.Boxed,
                modifier = Modifier.widthIn(max = 320.dp),
            )
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                CremaButton(onClick = draft::discard, variant = CremaButtonVariant.Text, label = "Discard")
                CremaButton(
                    onClick = {
                        val dose = draft.pending
                        if (draft.unsaved(shot.doseG) && dose != null) onSave(dose)
                        draft.discard()
                    },
                    enabled = unsaved,
                    label = "Save",
                )
            }
        }
    }
}

/** The weighed capture's grams, the stepper's start for a shot with no dose. */
private fun ShotMeta.weighedGrams(): Float? =
    (doseWeighed?.get("grams") as? kotlinx.serialization.json.JsonPrimitive)?.content?.toFloatOrNull()
