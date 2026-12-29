package coffee.crema.ui.brewlog

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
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
internal fun BrewDoseCard(of: BrewDose, modifier: Modifier = Modifier, onOpen: () -> Unit, onSet: (g: Double?, keepWater: Boolean?) -> Unit) {
    val dose = of.view
    val chip = LocalDoseChip.current
    Column(modifier.testTag("brew-dose").widthIn(max = 360.dp).padding(top = 8.dp, bottom = 4.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        // As high with a badge or the chip as without.
        val heading = spDp(20.sp) + if (chip != null) 8.dp else 0.dp
        Row(Modifier.height(heading), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(dose.label, style = MaterialTheme.typography.labelLarge)
            doseBadge(dose.from)?.let { DoseStepperBadge(it) }
            // Its slot is always there.
            if (chip != null) Box(Modifier.weight(1f).fillMaxHeight().testTag("dose-chip"), contentAlignment = Alignment.CenterEnd) { chip() }
        }
        CremaStepper(
            value = dose.g.toDouble(),
            unit = "g",
            onChange = { onSet(it, null) },
            step = dose.stepG.toDouble(),
            min = dose.minG.toDouble(),
            max = dose.maxG.toDouble(),
            style = CremaStepperStyle.Boxed,
            onOpen = onOpen,
            editKey = of.recipeId,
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

/** The badge of a dose that isn't the recipe's own. */
internal fun doseBadge(from: CupDoseFrom): String? = when (from) {
    CupDoseFrom.Typed -> "Typed"
    CupDoseFrom.Scale -> "Weighed"
    CupDoseFrom.Recipe -> null
}

/** [v] in the relay's whole units, [per] to one. */
internal fun cupUnits(v: Double, per: Int): UShort = Math.round(v * per).toInt().coerceIn(0, 65_535).toUShort()

/** The "This cup" chip, in the heading of a hand brew's dose stepper; null: the page has it elsewhere. */
internal val LocalDoseChip = compositionLocalOf<(@Composable () -> Unit)?> { null }

@Composable
private fun spDp(v: TextUnit): Dp = with(LocalDensity.current) { v.toDp() }

/** What stands under the steps once the hand brew began, or the shot: "Coffee 20 g · typed for this cup", "20 g → 40 g for this cup". */
@Composable
internal fun BrewDoseLocked(line: String, tag: String = "brew-dose-locked") {
    Text(
        line,
        Modifier.padding(horizontal = 16.dp, vertical = 6.dp).testTag(tag),
        style = MaterialTheme.typography.bodySmall.copy(fontWeight = FontWeight.Normal),
        color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
}
