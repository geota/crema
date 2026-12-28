package coffee.crema.ui.brewlog

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.TextUnit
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
import coffee.crema.ui.doseTyped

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
        modifier.testTag("brew-dose"), chip = LocalDoseChip.current?.takeIf { !it.shot }, label = dose.label, from = dose.from, g = dose.g, stepG = dose.stepG, minG = dose.minG, maxG = dose.maxG,
        editKey = of.recipeId, lines = listOfNotNull(dose.line), onOpen = onOpen, onChange = { onSet(it, null) },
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
 * the hand brew's stepper, with the yield it makes beside it and what the
 * yield and the hot water do under that. [narrow], a tablet's column, has both
 * smaller, and the yield under the stepper when they don't fit.
 */
@Composable
internal fun ShotDoseCard(vm: MainViewModel, of: CupShot, modifier: Modifier = Modifier, narrow: Boolean = false) {
    val shot = of.view
    val grams = MONO_SMALL.copy(fontSize = if (narrow) 16.sp else 18.sp, lineHeight = if (narrow) 20.sp else 22.sp)
    CupDoseStepper(
        modifier.testTag("shot-dose"), chip = LocalDoseChip.current?.takeIf { it.shot }, label = "Dose", from = shot.from, g = shot.doseG, stepG = shot.stepG, minG = shot.minG, maxG = shot.maxG,
        changed = shot.doseTyped, valueLabel = shot.doseLabel,
        beside = { m -> ShotResult(of, grams, m) }, besideWidth = textWidth(LONGEST_RESULT, grams), narrow = narrow,
        editKey = listOf(of.recipeId, of.runId, shot.stepId),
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
private fun ShotResult(of: CupShot, style: TextStyle, modifier: Modifier) {
    val changed = of.view.yieldChanged
    val grams = style.changedForCup(changed)
    val color = if (changed) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurface
    val shown = modifier.alpha(if (of.waiting) 0.45f else 1f).testTag("shot-result")
    Column(shown.semantics(mergeDescendants = true) {}) {
        Text(of.view.result.substringBeforeLast(' '), style = grams, color = color, maxLines = 1, softWrap = false)
        Text(of.view.result.substringAfterLast(' '), Modifier.padding(start = textWidth("→ ", style)), style = MONO_SMALL.copy(fontSize = 14.sp), color = MaterialTheme.colorScheme.primary, maxLines = 1)
    }
}

/** The "This cup" chip in the Dose heading, where a page has a dose stepper: the recipe's [shot]'s, else its hand brew's. */
internal class DoseChip(val shot: Boolean, val content: @Composable () -> Unit)

/** Null: the page has the chip elsewhere. */
internal val LocalDoseChip = compositionLocalOf<DoseChip?> { null }

/** The longest yield of a normal cup, "→ 1.27 oz" too: its room beside the stepper is always there, so + stays put as the yield changes. */
private const val LONGEST_RESULT = "→ 100.5 g"

/** The longest dose a stepper shows. */
private const val LONGEST_DOSE = "28.5 g"

/** [CremaStepperStyle.Boxed] with a little less around the number. */
private val NARROW_STEPPER = CremaStepperStyle.Boxed.copy(boxPadding = PaddingValues(horizontal = 2.dp, vertical = 5.dp), buttonSize = 28.dp)
private val NARROW_GAP = 8.dp

@Composable
private fun textWidth(text: String, style: TextStyle): Dp {
    val measurer = rememberTextMeasurer()
    val density = LocalDensity.current
    return remember(measurer, density, text, style) { with(density) { measurer.measure(text, style).size.width.toDp() } }
}

/** The stepper both have: its badge, its number, the [lines] under it and their [buttons]. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun CupDoseStepper(
    modifier: Modifier,
    /** Its slot in the heading is always there. */
    chip: DoseChip?,
    label: String,
    from: CupDoseFrom,
    g: Float,
    stepG: Float,
    minG: Float,
    maxG: Float,
    changed: Boolean = false,
    valueLabel: String? = null,
    /** Whose dose it is ([CremaStepper]). */
    editKey: Any,
    /** What the dose makes, beside the stepper in [besideWidth]; under it when [narrow] has no room. */
    beside: (@Composable (Modifier) -> Unit)? = null,
    besideWidth: Dp = 0.dp,
    narrow: Boolean = false,
    lines: List<String>,
    onOpen: () -> Unit,
    onChange: (Double) -> Unit,
    buttons: @Composable () -> Unit,
) {
    Column(modifier.widthIn(max = 360.dp).padding(top = 8.dp, bottom = if (narrow && lines.isEmpty()) 12.dp else 4.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        // As high with a badge or the chip as without.
        val heading = spDp(20.sp) + if (chip != null) 8.dp else 0.dp
        Row(Modifier.height(heading), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(label, style = MaterialTheme.typography.labelLarge)
            when (from) {
                CupDoseFrom.Typed -> DoseStepperBadge("Typed")
                CupDoseFrom.Scale -> DoseStepperBadge("Weighed")
                CupDoseFrom.Recipe -> Unit
            }
            if (chip != null) Box(Modifier.weight(1f).fillMaxHeight().testTag("dose-chip"), contentAlignment = Alignment.CenterEnd) { chip.content() }
        }
        val stepper = @Composable { m: Modifier, style: CremaStepperStyle ->
            CremaStepper(
                modifier = m,
                value = g.toDouble(),
                unit = "g",
                onChange = onChange,
                step = stepG.toDouble(),
                min = minG.toDouble(),
                max = maxG.toDouble(),
                style = style,
                changed = changed,
                valueLabel = valueLabel,
                onOpen = onOpen,
                editKey = editKey,
            )
        }
        val pair = @Composable { gap: Dp, style: CremaStepperStyle ->
            Row(verticalAlignment = Alignment.Bottom, horizontalArrangement = Arrangement.spacedBy(gap)) {
                stepper(Modifier.weight(1f), style)
                beside?.invoke(Modifier.width(besideWidth))
            }
        }
        if (!narrow) pair(12.dp, CremaStepperStyle.Boxed) else BoxWithConstraints {
            val number = textWidth(LONGEST_DOSE, MONO_SMALL.copy(fontSize = NARROW_STEPPER.valueSize))
            if (maxWidth >= number + 60.dp + NARROW_GAP + besideWidth) pair(NARROW_GAP, NARROW_STEPPER)
            else Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                stepper(Modifier, CremaStepperStyle.Boxed)
                beside?.invoke(Modifier)
            }
        }
        if (lines.isNotEmpty()) {
            lines.forEach { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant) }
            // The buttons' words line up with the line's: their own padding hangs out.
            FlowRow(Modifier.offset(x = (-12).dp)) { buttons() }
        }
    }
}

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
