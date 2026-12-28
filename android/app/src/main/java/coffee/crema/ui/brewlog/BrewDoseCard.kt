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
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coffee.crema.core.CupDoseFrom
import coffee.crema.core.RelayShotStepSet
import coffee.crema.ui.BrewDose
import coffee.crema.ui.CupShot
import coffee.crema.ui.MainViewModel
import coffee.crema.ui.components.CremaButton
import coffee.crema.ui.components.CremaButtonVariant
import coffee.crema.ui.components.CremaStepper
import coffee.crema.ui.components.CremaStepperStyle
import coffee.crema.ui.components.DoseStepperBadge
import coffee.crema.ui.components.changedForCup

/**
 * This cup's dose for a recipe's hand brew while it can change (#1215,
 * designs/brew-dose; web's `BrewDose.svelte`): the stepper with its Typed /
 * Weighed badge and one line under it, what the water does and the way back.
 * The words, the range and the arithmetic are the core's.
 */
@Composable
internal fun BrewDoseCard(of: BrewDose, modifier: Modifier = Modifier, onOpen: () -> Unit, onSet: (g: Double?, keepWater: Boolean?) -> Unit) {
    val dose = of.view
    CupDoseStepper(
        modifier.testTag("brew-dose"), label = dose.label, from = dose.from, g = dose.g, stepG = dose.stepG, minG = dose.minG, maxG = dose.maxG,
        lines = listOfNotNull(dose.line), onOpen = onOpen, onChange = { onSet(it, null) },
    ) {
        dose.waterAction?.let { water ->
            CremaButton(onClick = { onSet(dose.g.toDouble(), water.keepWater) }, variant = CremaButtonVariant.Text, label = water.label)
        }
        dose.backLabel?.let { CremaButton(onClick = { onSet(null, null) }, variant = CremaButtonVariant.Text, label = it) }
    }
}

/** Where the yield's Keep or Scale button is, for the page's [PressGuard]. */
private const val SHOT_YIELD = "shot-yield"

/**
 * This cup's dose for a recipe's one shot (#1494, designs/recipe-this-cup):
 * the hand brew's stepper, with the yield it makes beside it, or under it when
 * [narrow], and what the yield and the hot water do under that.
 */
@Composable
internal fun ShotDoseCard(vm: MainViewModel, of: CupShot, modifier: Modifier = Modifier, narrow: Boolean = false) {
    val shot = of.view
    CupDoseStepper(
        modifier.testTag("shot-dose"), label = "Dose", from = shot.from, g = shot.doseG, stepG = shot.stepG, minG = shot.minG, maxG = shot.maxG,
        changed = shot.doseChanged, valueLabel = shot.doseLabel,
        beside = { m -> ShotResult(of, narrow, m) }, narrow = narrow,
        lines = listOfNotNull(shot.line, shot.water?.line.takeIf { shot.line != null }, shot.water?.limit),
        onOpen = vm::recipeEditorOpened, onChange = { vm.setRecipeShot(of, RelayShotStepSet.Dose(cupUnits(it, 10))) },
    ) {
        shot.yieldAction?.let { yields ->
            // Keep's place has Scale next: a double tap is one.
            val control = PressGuard.Control(yields, hand = true)
            CremaButton(
                onClick = { if (vm.pressGuard.takes(SHOT_YIELD, control)) vm.setRecipeShot(of, RelayShotStepSet.KeepYield(yields.keepYield)) },
                variant = CremaButtonVariant.Text, label = yields.label, modifier = Modifier.pressOf(vm.pressGuard, SHOT_YIELD, control).testTag(SHOT_YIELD),
            )
        }
        shot.backLabel?.let { CremaButton(onClick = { vm.setRecipeShot(of, RelayShotStepSet.Dose(null)) }, variant = CremaButtonVariant.Text, label = it) }
    }
}

/** [v] in the relay's whole units, [per] to one. */
internal fun cupUnits(v: Double, per: Int): UShort = Math.round(v * per).toInt().coerceIn(0, 65_535).toUShort()

/** "→ 40 g 1:2": the ratio under the grams, where the ready card has its targets. */
@Composable
private fun ShotResult(of: CupShot, oneLine: Boolean, modifier: Modifier) {
    val changed = of.view.yieldChanged
    val grams = MONO_SMALL.copy(fontSize = 18.sp, lineHeight = 22.sp).changedForCup(changed)
    val color = if (changed) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurface
    val shown = modifier.alpha(if (of.waiting) 0.45f else 1f).testTag("shot-result")
    if (oneLine) return Text(of.view.result, shown, style = grams, color = color, maxLines = 1)
    Column(shown.semantics(mergeDescendants = true) {}) {
        Text(of.view.result.substringBeforeLast(' '), style = grams, color = color, maxLines = 1)
        Text(of.view.result.substringAfterLast(' '), Modifier.padding(start = 22.dp), style = MONO_SMALL.copy(fontSize = 14.sp), color = MaterialTheme.colorScheme.primary, maxLines = 1)
    }
}

/** The stepper both have: its badge, its number, the [lines] under it and their [buttons]. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun CupDoseStepper(
    modifier: Modifier,
    label: String,
    from: CupDoseFrom,
    g: Float,
    stepG: Float,
    minG: Float,
    maxG: Float,
    changed: Boolean = false,
    valueLabel: String? = null,
    /** What the dose makes, beside the stepper; under it when [narrow]. */
    beside: (@Composable (Modifier) -> Unit)? = null,
    narrow: Boolean = false,
    lines: List<String>,
    onOpen: () -> Unit,
    onChange: (Double) -> Unit,
    buttons: @Composable () -> Unit,
) {
    Column(modifier.widthIn(max = 360.dp).padding(top = 8.dp, bottom = if (narrow && lines.isEmpty()) 12.dp else 4.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Row(verticalAlignment = Alignment.Bottom, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            CremaStepper(
                modifier = Modifier.weight(1f),
                header = {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Text(label, style = MaterialTheme.typography.labelLarge)
                        when (from) {
                            CupDoseFrom.Typed -> DoseStepperBadge("Typed")
                            CupDoseFrom.Scale -> DoseStepperBadge("Weighed")
                            CupDoseFrom.Recipe -> Unit
                        }
                    }
                },
                value = g.toDouble(),
                unit = "g",
                onChange = onChange,
                step = stepG.toDouble(),
                min = minG.toDouble(),
                max = maxG.toDouble(),
                style = CremaStepperStyle.Boxed,
                changed = changed,
                valueLabel = valueLabel,
                onOpen = onOpen,
            )
            if (!narrow) beside?.invoke(Modifier)
        }
        if (narrow) beside?.invoke(Modifier.padding(top = 4.dp))
        if (lines.isNotEmpty()) {
            lines.forEach { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant) }
            // The buttons' words line up with the line's: their own padding hangs out.
            FlowRow(Modifier.offset(x = (-12).dp)) { buttons() }
        }
    }
}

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
