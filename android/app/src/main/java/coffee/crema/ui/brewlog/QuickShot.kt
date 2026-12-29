package coffee.crema.ui.brewlog

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coffee.crema.core.CupDoseFrom
import coffee.crema.core.CupField
import coffee.crema.core.RelayShotStepSet
import coffee.crema.core.YieldMode
import coffee.crema.core.YieldTarget
import coffee.crema.ui.BrewDial
import coffee.crema.ui.ClosesForWater
import coffee.crema.ui.CupShot
import coffee.crema.ui.MainUiState
import coffee.crema.ui.MainViewModel
import coffee.crema.ui.brewFlows
import coffee.crema.ui.components.CremaButton
import coffee.crema.ui.components.CremaButtonVariant
import coffee.crema.ui.components.RowGate
import coffee.crema.ui.components.SheetDrafts
import coffee.crema.ui.cupSteam
import coffee.crema.ui.doseTyped
import coffee.crema.ui.hubRunShown
import coffee.crema.ui.openShot
import coffee.crema.ui.remoteHubLabel
import coffee.crema.ui.runnerRecipe
import coffee.crema.ui.theme.JetBrainsMono

/*
 * A recipe's one shot (X91, specs/recipe-this-cup.md): Brew shows it as a line
 * of text, and Quick Controls changes it for this cup. The words, the ranges
 * and the arithmetic are the core's.
 */

/** Opens Quick Controls over Brew, from the shot's line and its step's row; null where nothing can. */
internal val LocalOpenQuick = staticCompositionLocalOf<(() -> Unit)?> { null }

/** The shot of the recipe on Brew while it can change, for Quick Controls: the picked recipe's, or on a remote the hub's. */
internal fun MainUiState.quickShot(): CupShot? = openShot(runnerRecipe()?.id ?: hubRunShown()?.recipeId)

/** Whether Quick Controls has anything for what is on Brew: always for a profile, for a recipe its shot or its Steam step to come. */
internal fun MainUiState.quickControlsShown(): Boolean = runnerRecipe() == null || quickShot() != null || cupSteam() != null

/** Which shot it is: a change is for this one alone. */
private val CupShot.which: Any get() = listOf(recipeId, runId, view.stepId)

/**
 * Whether Quick Controls is open over Brew. Opened for a recipe's shot it is
 * that shot's: it closes by itself as the shot starts, or once it is another's.
 * It never covers a Stop that comes meanwhile, and what is half typed as it
 * closes by itself is dropped.
 */
@Stable
internal class QuickSheet(private val vm: MainViewModel) {
    private class Opened(val shot: Any?)

    private var opened by mutableStateOf<Opened?>(null)

    /** The last one opened, and whether it closed by itself. */
    private var last: Opened? = null
    private var ended = false

    val drafts = SheetDrafts { !ended && last.keeps(vm.ui.value) }

    fun open() = vm.openCupEditor {
        ended = false
        last = Opened(vm.ui.value.quickShot()?.which)
        opened = last
    }

    /** By hand. */
    fun close() { opened = null }

    internal fun end() {
        ended = opened != null
        opened = null
    }

    internal fun stays(ui: MainUiState): Boolean = opened.keeps(ui)

    fun shows(ui: MainUiState): Boolean = opened != null && stays(ui)

    internal val ofShot: Boolean get() = opened?.shot != null

    private fun Opened?.keeps(ui: MainUiState): Boolean = this?.shot == null || shot == ui.quickShot()?.which
}

@Composable
internal fun rememberQuickSheet(vm: MainViewModel, ui: MainUiState): QuickSheet {
    val sheet = remember(vm) { QuickSheet(vm) }
    ClosesForWater(ui, sheet::end)
    val flows = ui.brewFlows()
    LaunchedEffect(flows) { if (flows && sheet.ofShot) sheet.end() }
    if (!sheet.stays(ui)) SideEffect(sheet::end)
    return sheet
}

/** The recipe's shot [of] in the open sheet: its values in place of the profile's, and where a change goes. */
class QuickShot internal constructor(private val vm: MainViewModel, private val of: CupShot, val dial: BrewDial?, /** Brew temperature's and pre-infusion's: a remote can't send those for a recipe. */ val brewGate: RowGate?) {
    val view get() = of.view
    val dose: Double get() = view.doseG.toDouble()
    val yieldG: Double get() = view.yieldG.toDouble()
    val ratio: Double? get() = (view.yieldTarget as? YieldTarget.Ratio)?.value?.toDouble()

    /** Whose numbers they are: a half-typed one goes with them. */
    val key: Any get() = of.which

    /** A remote works the other unit out from numbers the hub may still change. */
    val modeEnabled: Boolean get() = !of.waiting

    fun set(field: CupField, v: Double?) = when (field) {
        CupField.Dose -> vm.setRecipeShot(of, RelayShotStepSet.Dose(v?.let { cupUnits(it, 10) }))
        CupField.Yield -> vm.setRecipeShot(of, RelayShotStepSet.Yield(v?.let { cupUnits(it, 10) }))
        CupField.Ratio -> if (v == null) vm.setRecipeShot(of, RelayShotStepSet.Yield(null)) else vm.setRecipeShot(of, RelayShotStepSet.Ratio(cupUnits(v, 100)))
        CupField.BrewTemp, CupField.Preinf -> vm.setCupValue(field, v)
    }

    fun mode(mode: YieldMode) = vm.setRecipeShotMode(of, mode)

    /**
     * What the yield and the hot water do with the dose, and the ways round it.
     * It is as high with nothing changed, so the steppers stay under the
     * finger. [stacked]: the buttons under the line, on a phone.
     */
    @OptIn(ExperimentalLayoutApi::class)
    @Composable
    fun Follows(stacked: Boolean, modifier: Modifier = Modifier) {
        // Its own: for Brew's, a tap just after a sheet closed is none of its buttons'.
        val guard = remember { PressGuard() }
        val buttons: @Composable () -> Unit = {
            view.yieldAction?.let { yields ->
                // Keep's place has Scale next: a double tap is one.
                val control = PressGuard.Control(yields, hand = true)
                CremaButton(
                    onClick = { if (guard.takes(SHOT_YIELD, control)) vm.setRecipeShot(of, RelayShotStepSet.KeepYield(yields.keepYield)) },
                    variant = CremaButtonVariant.Text, label = yields.label, modifier = Modifier.pressOf(guard, SHOT_YIELD, control).testTag(SHOT_YIELD),
                )
            }
            view.backLabel?.let { CremaButton(onClick = { set(CupField.Dose, null) }, variant = CremaButtonVariant.Text, label = it) }
        }
        Column(modifier.fillMaxWidth().watchPresses(guard).testTag("shot-follows")) {
            val line = view.line ?: "As in the recipe"
            if (stacked) Column(Modifier.heightIn(min = 68.dp), verticalArrangement = Arrangement.Center) {
                Note(line)
                // The buttons' words line up with the line: their own padding hangs out.
                if (view.yieldAction != null || view.backLabel != null) FlowRow(Modifier.offset(x = (-12).dp)) { buttons() }
            } else FlowRow(Modifier.heightIn(min = 48.dp), verticalArrangement = Arrangement.Center, itemVerticalAlignment = Alignment.CenterVertically) {
                Note(line)
                buttons()
            }
            listOfNotNull(view.water?.line, view.water?.limit).forEach { Note(it) }
        }
    }
}

/** Where the yield's Keep or Scale button is, for its [PressGuard]. */
private const val SHOT_YIELD = "shot-yield"

/** The recipe's shot for the open sheet; null on a profile, and once the shot can't change. */
@Composable
internal fun rememberQuickShot(vm: MainViewModel, ui: MainUiState): QuickShot? {
    val of = ui.quickShot() ?: return null
    val dial = remember(of.recipeId, of.view.stepId, ui.brewLibrary, ui.profiles, ui.activeBeanId) { vm.recipeShotDial(of) }
    return QuickShot(vm, of, dial, RowGate(editable = false, note = "Change on ${ui.remoteHubLabel()}").takeIf { ui.mirror != null })
}

/** The shot's line at a tablet's and a lead card's size. */
internal val SHOT_LINE = MONO_SMALL.copy(fontSize = 16.sp, lineHeight = 22.sp)

/** On the phone's ready card, where a profile has its targets, and as large. */
internal val SHOT_LINE_LARGE = TextStyle(fontFamily = JetBrainsMono, fontWeight = FontWeight.Medium, fontSize = 40.sp, lineHeight = 44.sp, letterSpacing = (-1.5).sp, fontFeatureSettings = "tnum")

/**
 * What the recipe's shot runs to in this cup: "18 g → 36 g · 1:2". A changed
 * number is copper and italic; a weighed dose says so. A tap opens Quick
 * Controls.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun ShotDoseLine(ui: MainUiState, of: CupShot, modifier: Modifier = Modifier, style: TextStyle = SHOT_LINE) {
    val shot = of.view
    val colors = MaterialTheme.colorScheme
    val large = style.fontSize > 24.sp
    val quiet = SpanStyle(color = colors.onSurfaceVariant)
    val small = if (large) SpanStyle(fontSize = 20.sp, letterSpacing = 0.sp) else SpanStyle()
    val unit = if (large) quiet.merge(SpanStyle(fontFamily = MaterialTheme.typography.bodyLarge.fontFamily, fontSize = 16.sp, fontWeight = FontWeight.Normal, letterSpacing = 0.sp)) else SpanStyle()
    val open = LocalOpenQuick.current?.takeUnless { ui.brewFlows() }
    FlowRow(
        modifier.fillMaxWidth().heightIn(min = 48.dp)
            .then(if (open == null) Modifier else Modifier.clickable(onClickLabel = shot.doseLabel, role = Role.Button, onClick = open))
            .alpha(if (of.waiting) 0.45f else 1f).testTag("shot-dose"),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalArrangement = Arrangement.Center,
        itemVerticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            buildAnnotatedString {
                fun amount(text: String, changed: Boolean) = withStyle(if (changed) SpanStyle(color = colors.primary, fontStyle = FontStyle.Italic) else SpanStyle()) {
                    append(text.substringBeforeLast(' '))
                    withStyle(unit) { append("\u00a0${text.substringAfterLast(' ')}") }
                }
                amount(gramsText(shot.doseG, ui.weightUnit), shot.doseTyped)
                withStyle(quiet.merge(small)) { append(" → ") }
                amount(gramsText(shot.yieldG, ui.weightUnit), shot.yieldChanged)
                withStyle(quiet.merge(small)) { append(" · ") }
                // The core's own: "→ 40 g 1:2".
                withStyle(small.merge(SpanStyle(color = colors.primary))) { append(shot.result.substringAfterLast(' ')) }
            },
            style = style, color = colors.onSurface,
        )
        doseBadge(shot.from)?.takeIf { shot.from == CupDoseFrom.Scale }?.let { Note(it.lowercase()) }
    }
}
