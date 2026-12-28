package coffee.crema.ui.brewlog

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coffee.crema.core.CupField
import coffee.crema.core.RelayShotStepSet
import coffee.crema.core.StepView
import coffee.crema.core.YieldTarget
import coffee.crema.ui.CupShot
import coffee.crema.ui.CupSteam
import coffee.crema.ui.CupSteamRow
import coffee.crema.ui.CupSteamSide
import coffee.crema.ui.MainUiState
import coffee.crema.ui.MainViewModel
import coffee.crema.ui.components.CremaButton
import coffee.crema.ui.components.CremaButtonVariant
import coffee.crema.ui.components.CremaSplitLabel
import coffee.crema.ui.components.CremaStepper
import coffee.crema.ui.components.CremaStepperStyle
import coffee.crema.ui.components.LocalSheetDrafts
import coffee.crema.ui.components.SheetDrafts
import coffee.crema.ui.components.SplitOption
import coffee.crema.ui.brewFlows
import coffee.crema.ui.brewRun
import coffee.crema.ui.cupShot
import coffee.crema.ui.cupSteam
import coffee.crema.ui.fmt
import coffee.crema.ui.fromCup
import coffee.crema.ui.openShot
import coffee.crema.ui.rememberCupSteamSide
import coffee.crema.ui.screens.YieldStepper
import coffee.crema.ui.waterCountingDown

/** What a tap on a step's row changes for this cup, and its [label] for a screen reader. */
internal class RowEdit(val label: String, val onOpen: () -> Unit)

/** The rows of one recipe's steps that open a sheet (#1494): its Shot's the yield, a Steam's the milk or the time. */
internal class CupRows(private val shot: CupShot?, private val steam: CupSteam?, private val open: (String) -> Unit) {
    fun edit(step: StepView): RowEdit? = when {
        shot != null && step.id == shot.view.stepId -> RowEdit(shot.view.yieldLabel) { open(step.id) }
        steam != null && step.id == steam.step.stepId -> RowEdit(if (steam.detail.milkG != null) "Change milk" else "Change steam time") { open(step.id) }
        else -> null
    }
}

/**
 * The rows of recipe [recipeId]'s steps that can change now, with its one shot
 * to change or already pulled (the core's `shot`), and the sheet
 * the last tapped one opened. It closes by itself once its value can't
 * change any more, or is another recipe's or another run's on the hub, and
 * never covers a Stop: no row opens one while something flows, and a flow or
 * a count down to one closes it for good.
 */
@Composable
internal fun rememberCupRows(vm: MainViewModel, ui: MainUiState, recipeId: String?): CupRows {
    var opened by remember { mutableStateOf<OpenedStep?>(null) }
    val now = ui.cupSteps(recipeId)
    opened?.let { asked ->
        val close = { opened = null }
        val drafts = remember(asked) { SheetDrafts { vm.ui.value.cupSteps(recipeId).stays(asked) } }
        if (!now.stays(asked)) androidx.compose.runtime.SideEffect(close)
        else CompositionLocalProvider(LocalSheetDrafts provides drafts) {
            if (asked.stepId == now.shot?.view?.stepId) ShotYieldSheet(vm, ui, now.shot, close) else SteamStepSheet(vm, ui, now.steam!!, close)
        }
    }
    return CupRows(now.shot, now.steam) { step -> vm.openCupEditor { opened = OpenedStep(step, now.whose) } }
}

/** The step whose sheet is open, and [whose] it was as its row was tapped. */
private data class OpenedStep(val stepId: String, val whose: Any)

/** What of a recipe's steps can change now; [whose]: the recipe, and on a remote the hub's run. */
private class CupSteps(val shot: CupShot?, val steam: CupSteam?, val whose: Any, private val counting: Boolean) {
    fun stays(asked: OpenedStep): Boolean =
        !counting && asked.whose == whose && (asked.stepId == shot?.view?.stepId || asked.stepId == steam?.step?.stepId)
}

private fun MainUiState.cupSteps(recipeId: String?): CupSteps {
    val run = brewRun()
    val free = !brewFlows()
    return CupSteps(
        openShot(recipeId).takeIf { free },
        takeIf { free && it.cupShot()?.recipeId == recipeId }
            ?.let { s -> s.cupSteam()?.takeIf { it.gate.editable && run?.recipeId == recipeId } ?: s.recipeRun.steam.takeIf { s.mirror == null } },
        whose = recipeId to run?.runId.takeIf { mirror != null },
        counting = waterCountingDown(run),
    )
}

/** The yield of the recipe's shot for this cup: Quick Controls' own stepper. */
@Composable
private fun ShotYieldSheet(vm: MainViewModel, ui: MainUiState, of: CupShot, onClose: () -> Unit) {
    val shot = of.view
    // One that only follows the dose goes back with the dose. The same grams as a ratio are a change too.
    val set = if (shot.yieldChanged) shot.yieldAction?.keepYield != true else ui.fromCup(CupField.Yield)
    CupSheet(vm, "Shot yield", "shot-yield-sheet", onReset = { vm.setRecipeShot(of, RelayShotStepSet.Yield(null)) }.takeIf { set }, onClose) {
        YieldStepper(
            shot.doseG.toDouble(), shot.yieldG.toDouble(), ratio = (shot.yieldTarget as? YieldTarget.Ratio)?.value?.toDouble(),
            changed = shot.yieldChanged,
            onSet = { field, v -> vm.setRecipeShot(of, if (field == CupField.Ratio) RelayShotStepSet.Ratio(cupUnits(v, 100)) else RelayShotStepSet.Yield(cupUnits(v, 10))) },
            onMode = { vm.setRecipeShotMode(of, it) },
            // A remote works the other one out from numbers the hub may still change.
            modeEnabled = !of.waiting,
            editKey = listOf(of.runId, shot.stepId),
        )
        listOfNotNull(shot.water?.line, shot.water?.limit).forEach { Note(it) }
    }
}

/** The milk, or the time, of the recipe's Steam step for this cup: as the Steam card sets it (#1207). */
@Composable
private fun SteamStepSheet(vm: MainViewModel, ui: MainUiState, cup: CupSteam, onClose: () -> Unit) {
    val side = rememberCupSteamSide(cup)
    val cell = side.cell(cup)
    CupSheet(vm, if (side.hasMilk) "Steam milk" else "Steam", "steam-step-sheet", onReset = { vm.setSteamStep(cup, null) }.takeIf { cup.isSet }, onClose) {
        CremaStepper(
            value = cell.value, unit = cell.unit, min = cell.min, max = cell.max, step = cell.step, chips = cell.chips,
            fmt = { fmt("%.0f", it) },
            onChange = { vm.setSteamStep(cup, cell.set(it)) },
            style = CremaStepperStyle.Boxed,
            changed = cup.isSet,
            editKey = listOf(cup.runId, cup.step.stepId),
            header = {
                CremaSplitLabel(
                    prefix = "",
                    options = listOfNotNull(SplitOption(CupSteamSide.MILK, "Milk").takeIf { side.hasMilk }, SplitOption("time", "Time")),
                    value = if (cell.milk) CupSteamSide.MILK else "time", onChange = side::tap,
                )
            },
        )
        CupSteamRow(cup, ui.weightUnit, onReset = null)
    }
}

/** A small sheet over Brew for one value of this cup. Reset is there, off, with nothing to reset. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun CupSheet(vm: MainViewModel, title: String, tag: String, onReset: (() -> Unit)?, onClose: () -> Unit, content: @Composable () -> Unit) {
    vm.pressGuard.Covered()
    ModalBottomSheet(onDismissRequest = onClose, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(
            Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = 24.dp).padding(bottom = 24.dp).testTag(tag),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Text(title, Modifier.weight(1f), style = MaterialTheme.typography.headlineSmall.copy(fontSize = 21.sp))
                CremaButton(onClick = { onReset?.invoke() }, variant = CremaButtonVariant.Text, enabled = onReset != null, label = "Reset")
            }
            content()
        }
    }
}
