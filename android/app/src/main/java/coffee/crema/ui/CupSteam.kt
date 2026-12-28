package coffee.crema.ui

import androidx.compose.foundation.layout.Row
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import coffee.crema.core.RecipeRunView
import coffee.crema.core.RelaySteamStepSet
import coffee.crema.core.StepDetail
import coffee.crema.core.StepDetailSteamInner
import coffee.crema.core.SteamStepTime
import coffee.crema.core.SteamStepView
import coffee.crema.core.SteamTimeSource
import coffee.crema.settings.Setting
import coffee.crema.ui.components.CremaIconButton
import coffee.crema.ui.components.RowGate
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.floatOrNull
import kotlin.math.roundToInt

/**
 * A recipe's Steam step as the Steam card sets it for this cup (#1207,
 * settings-layering §2.8; web's `steam/cup-steam.ts`), on this device's run or
 * the hub's. The recipe and the person's own steam time are never written.
 */
data class CupSteam(
    val recipeName: String,
    /** Empty before Start. */
    val runId: String,
    /** The step as the recipe has it. */
    val detail: StepDetailSteamInner,
    /** The step in this cup. */
    val step: SteamStepView,
    /** Whether it can be set from here. */
    val gate: RowGate,
) {
    /** Something is set for this cup. */
    val isSet: Boolean get() = step.setMilkG != null || step.setS != null
}

/**
 * The first Steam step of the picked recipe before Start, for this cup: set
 * with no run id, it waits in the core for the arm. [ready] is the core's ready
 * view, whose step has what was set; [doc] the recipe as stored; [time] the
 * core's steam time for a stored step.
 */
internal fun pickedSteam(ready: RecipeRunView, doc: JsonObject, time: (String) -> SteamStepTime?): CupSteam? {
    val step = ready.steps.firstOrNull { it.detail is StepDetail.Steam } ?: return null
    val shown = (step.detail as StepDetail.Steam).content
    val stored = (doc["steps"] as? JsonArray)?.firstNotNullOfOrNull { s -> (s as? JsonObject)?.takeIf { (it["id"] as? JsonPrimitive)?.content == step.id } } ?: return null
    fun own(key: String) = (stored[key] as? JsonPrimitive)?.floatOrNull
    val detail = shown.copy(milkG = own("milkG"), steamS = own("steamS"))
    val setG = shown.milkG.takeIf { it != detail.milkG }
    val setS = shown.steamS.takeIf { it != detail.steamS }
    val runs = time(JsonObject(stored + listOfNotNull(setG?.let { "milkG" to JsonPrimitive(it) })).toString()) ?: return null
    return CupSteam(
        ready.recipeName, runId = "", detail,
        SteamStepView(
            stepId = step.id, setMilkG = setG, setS = setS, onDe1 = false,
            time = if (setS != null) runs.copy(seconds = setS, source = SteamTimeSource.Typed, notSet = null, neededS = null) else runs,
        ),
        RowGate.Open,
    )
}

/** The Steam step the run has next, while the card edits it; null without one. */
fun MainUiState.cupSteam(): CupSteam? {
    val step = steamMilk.view?.step ?: return null
    val run = (if (mirror != null) mirror.recipes?.recipeRun else recipeRun.view) ?: return null
    val runId = run.runId ?: return null
    val detail = (run.steps.firstOrNull { it.id == step.stepId }?.detail as? StepDetail.Steam)?.content ?: return null
    val open = mirror == null || hubTakesTaps() && mirror.snapshot?.steamStepTaps == true
    return CupSteam(run.recipeName, runId, detail, step, if (open) RowGate.Open else gate(Setting.QC_STEAM_TIME))
}

/** What the Steam stepper shows and sets for this cup, on its Milk or its Time side. */
class CupSteamCell(val milk: Boolean, val value: Double, val min: Double, val max: Double, val step: Double, val chips: List<Double>) {
    val unit get() = if (milk) "g" else "s"

    fun set(v: Double): RelaySteamStepSet =
        v.roundToInt().toUShort().let { if (milk) RelaySteamStepSet.MilkG(it) else RelaySteamStepSet.SteamS(it) }
}

/** The card's Milk or Time side, as tapped on this step; else the one that was set. */
class CupSteamSide(private val cup: CupSteam?) {
    private var tapped by mutableStateOf<Boolean?>(null)

    /** Only a step by milk has a Milk side. */
    val hasMilk: Boolean get() = cup?.detail?.milkG != null

    fun tap(option: String) { tapped = option == MILK }

    fun cell(now: CupSteam): CupSteamCell {
        val milkG = stepMilkG(now.step, now.detail)
        if (milkG != null && tapped ?: (now.step.setS == null)) {
            return with(CoreBounds.recipe.milkG) { CupSteamCell(true, milkG.toDouble(), lo, hi, inc, listOf(100.0, 130.0, 150.0, 200.0, 250.0)) }
        }
        return with(CoreBounds.recipe.steamS) { CupSteamCell(false, (now.step.time.seconds ?: 0f).toDouble(), lo, hi, inc, listOf(5.0, 10.0, 15.0, 20.0, 30.0)) }
    }

    companion object { const val MILK = "milk" }
}

@Composable
fun rememberCupSteamSide(cup: CupSteam?): CupSteamSide = remember(cup?.runId, cup?.step?.stepId, cup?.detail) { CupSteamSide(cup) }

/** The Steam card's line while a recipe's Steam step sets it, with ↺ back to the recipe's. */
@Composable
fun CupSteamRow(cup: CupSteam, unit: String, /** Null: its Reset is elsewhere. */ onReset: (() -> Unit)?) {
    val line = cupSteamLine(cup.step, cup.detail, cup.recipeName, unit)
    Row(Modifier.testTag("cup-steam-line"), verticalAlignment = Alignment.CenterVertically) {
        Text(line.text, Modifier.weight(1f, fill = false), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        if (onReset != null && line.backTo != null && cup.gate.editable) {
            CremaIconButton(icon = "arrow-counter-clockwise", onClick = onReset, contentDescription = "Back to ${line.backTo}")
        }
    }
}
