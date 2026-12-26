package coffee.crema.ui.brewlog

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import coffee.crema.core.CupDoseFrom
import coffee.crema.ui.BrewDose
import coffee.crema.ui.components.CremaButton
import coffee.crema.ui.components.CremaButtonVariant
import coffee.crema.ui.components.CremaStepper
import coffee.crema.ui.components.CremaStepperStyle
import coffee.crema.ui.components.DoseStepperBadge

/**
 * This cup's dose for a recipe's hand brew while it can change (#1215,
 * designs/brew-dose; web's `BrewDose.svelte`): the stepper with its Typed /
 * Weighed badge and one line under it, what the water does and the way back.
 * The words, the range and the arithmetic are the core's.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun BrewDoseCard(of: BrewDose, modifier: Modifier = Modifier, onSet: (g: Double?, keepWater: Boolean?) -> Unit) {
    val dose = of.view
    Column(modifier.widthIn(max = 360.dp).padding(top = 8.dp, bottom = 4.dp).testTag("brew-dose"), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        CremaStepper(
            header = {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(dose.label, style = MaterialTheme.typography.labelLarge)
                    when (dose.from) {
                        CupDoseFrom.Typed -> DoseStepperBadge("Typed")
                        CupDoseFrom.Scale -> DoseStepperBadge("Weighed")
                        CupDoseFrom.Recipe -> Unit
                    }
                }
            },
            value = dose.g.toDouble(),
            unit = "g",
            onChange = { onSet(it, null) },
            step = dose.stepG.toDouble(),
            min = dose.minG.toDouble(),
            max = dose.maxG.toDouble(),
            style = CremaStepperStyle.Boxed,
        )
        dose.line?.let { line ->
            Text(line, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            // The buttons' words line up with the line's: their own padding hangs out.
            FlowRow(Modifier.offset(x = (-12).dp)) {
                dose.waterAction?.let { water ->
                    CremaButton(onClick = { onSet(dose.g.toDouble(), water.keepWater) }, variant = CremaButtonVariant.Text, label = water.label)
                }
                dose.backLabel?.let { CremaButton(onClick = { onSet(null, null) }, variant = CremaButtonVariant.Text, label = it) }
            }
        }
    }
}

/** What stands under the steps once the hand brew began: "Coffee 20 g · typed for this cup". */
@Composable
internal fun BrewDoseLocked(line: String) {
    Text(
        line,
        Modifier.padding(horizontal = 16.dp, vertical = 6.dp).testTag("brew-dose-locked"),
        style = MaterialTheme.typography.bodySmall.copy(fontWeight = FontWeight.Normal),
        color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
}
