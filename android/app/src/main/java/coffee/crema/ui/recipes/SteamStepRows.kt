package coffee.crema.ui.recipes

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coffee.crema.core.Container
import coffee.crema.core.StepDetailSteamInner
import coffee.crema.core.StepField
import coffee.crema.core.StepFieldFinishCInner
import coffee.crema.core.StepFieldMilkGInner
import coffee.crema.core.StepFieldMilkInner
import coffee.crema.core.StepFieldSteamSInner
import coffee.crema.core.StepFieldSteamTempCInner
import coffee.crema.core.SteamStepTime
import coffee.crema.core.StepView
import coffee.crema.ui.HeatingAmber
import coffee.crema.ui.MainUiState
import coffee.crema.ui.QcSteam
import coffee.crema.ui.STEP_MILKS
import coffee.crema.ui.SteamLine
import coffee.crema.ui.byMilk
import coffee.crema.ui.components.CremaButton
import coffee.crema.ui.components.CremaButtonVariant
import coffee.crema.ui.components.CremaFilterDropdown
import coffee.crema.ui.components.CremaSegmentedButton
import coffee.crema.ui.components.CremaStepper
import coffee.crema.ui.components.CremaStepperStyle
import coffee.crema.ui.components.PhIcon
import coffee.crema.ui.components.SegOption
import coffee.crema.ui.components.SortKey
import coffee.crema.ui.flowText
import coffee.crema.ui.fmt
import coffee.crema.ui.jugSub
import coffee.crema.ui.milkName
import coffee.crema.ui.steamSeconds
import coffee.crema.ui.stepReason
import coffee.crema.ui.theme.JetBrainsMono

/** The milk a step gets when it is first set by milk: the flat white's. */
private const val NEW_MILK_G = 130f

/** A steam under 5 s is a purge: it would never count for the step. */
private const val MIN_STEAM_S = 5.0

/**
 * A Steam step's rows in its sheet (#856, design sections 1 to 5): by milk
 * (grams, milk type, finish and jug, its time worked out from the
 * calibration) or for a time. While the milk can't set the time, the step's
 * own seconds do, and the row says why. [time] is what the step would steam
 * for on this DE1, when known.
 */
@Composable
internal fun SteamStepRows(
    d: StepDetailSteamInner,
    time: SteamStepTime?,
    ui: MainUiState,
    readOnly: Boolean,
    onField: (StepField) -> Unit,
    onChooseJug: () -> Unit,
    onCalibrate: () -> Unit,
) {
    val milkG = d.milkG
    val jug = ui.containers.firstOrNull { it.id == d.vesselId }
    val flow = ui.steamMilk.view?.flowMlS
    RowLabel("How long")
    CremaSegmentedButton(
        options = listOf(SegOption("milk", "By milk"), SegOption("time", "For a time")),
        value = if (milkG != null) "milk" else "time",
        onChange = { how -> onField(StepField.MilkG(StepFieldMilkGInner(NEW_MILK_G.takeIf { how == "milk" }))) },
        modifier = Modifier.fillMaxWidth(),
        compact = true,
        enabled = !readOnly,
    )
    if (milkG != null) {
        Stepper("Milk", milkG, "g", 10.0, 1000.0, readOnly, step = 5.0) { onField(StepField.MilkG(StepFieldMilkGInner(it))) }
        RowLabel("Milk type")
        val milk = d.milk ?: STEP_MILKS.first().first
        // A milk from a newer Crema stays in the list as it is.
        val milks = STEP_MILKS.map { (id, name) -> SortKey(id, name) }
        CremaFilterDropdown(
            icon = "drop",
            keys = if (milks.any { it.id == milk }) milks else milks + SortKey(milk, milk),
            selectedKey = milk,
            onKeyChange = { onField(StepField.Milk(StepFieldMilkInner(it))) },
            modifier = Modifier.testTag("recipe-step-milk-type"),
        )
        Stepper("Finish", d.finishC ?: d.milkFinishC, "°C", 40.0, 75.0, readOnly, about = true) { onField(StepField.FinishC(StepFieldFinishCInner(it))) }
        OwnOr(
            own = d.finishC != null,
            note = if (d.finishC == null) "${milkName(milk)}’s. Estimated, not measured" else "Estimated, not measured",
            reset = fmt("${milkName(milk)}’s %.0f °C", d.milkFinishC), readOnly = readOnly,
        ) { onField(StepField.FinishC(StepFieldFinishCInner(null))) }
        RowLabel("Jug")
        JugRow(jug, ui.weightUnit, onChooseJug, Modifier.testTag("recipe-step-jug"), enabled = !readOnly) {
            if (!readOnly) PhIcon("caret-right", sizeDp = 18, contentDescription = null)
        }
    }
    val worked = time?.takeIf { it.byMilk }?.seconds
    if (worked != null) {
        RowLabel("Steam time")
        Text("≈ ${steamSeconds(worked)}", style = TextStyle(fontFamily = JetBrainsMono, fontSize = 16.sp, fontWeight = FontWeight.Medium), color = MaterialTheme.colorScheme.onSurface)
        Note("From your calibration at ${flowText(flow)}")
    } else {
        Stepper("Steam time", d.steamS ?: time?.seconds ?: ui.qcSteamTimeS, "s", MIN_STEAM_S, QcSteam.MAX_TIME_S, readOnly) { onField(StepField.SteamS(StepFieldSteamSInner(it))) }
        val most = "Up to ${steamSeconds(QcSteam.MAX_TIME_S.toFloat())}".takeIf { milkG == null }
        OwnOr(own = d.steamS != null, note = if (d.steamS == null) listOfNotNull("Machine’s", most).joinToString(". ") else most, reset = "Machine’s", readOnly = readOnly) {
            onField(StepField.SteamS(StepFieldSteamSInner(null)))
        }
    }
    if (milkG != null && time != null) stepReason(d, time, jug?.name, flow, ui.weightUnit)?.let { why ->
        Text(
            why.text, Modifier.testTag("recipe-step-why"), style = MaterialTheme.typography.bodySmall,
            color = if (why.tone == SteamLine.Tone.Warn) HeatingAmber else MaterialTheme.colorScheme.onSurfaceVariant,
        )
        if (why.calibrate) CremaButton(onCalibrate, variant = CremaButtonVariant.Text, label = "Calibrate")
    }
    Stepper("Steam heater", d.steamTempC ?: ui.qcSteamTempC, "°C", QcSteam.MIN_TEMP_C, QcSteam.MAX_TEMP_C, readOnly) { onField(StepField.SteamTempC(StepFieldSteamTempCInner(it))) }
    OwnOr(own = d.steamTempC != null, note = "Machine’s".takeIf { d.steamTempC == null }, reset = "Machine’s", readOnly = readOnly) {
        onField(StepField.SteamTempC(StepFieldSteamTempCInner(null)))
    }
}

/** The containers a Steam step can name, in the sheet's place: any, or one of them. */
@Composable
internal fun JugChooser(step: StepView, jugId: String?, jugs: List<Container>, unit: String, onChoose: (String?) -> Unit, onBack: () -> Unit, onClose: () -> Unit) {
    Column(Modifier.testTag("recipe-step-jugs"), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        ChooserHead(step, "Choose a jug", onBack, onClose)
        val named = jugs.firstOrNull { it.id == jugId }
        (listOf(null) + jugs).forEach { jug ->
            JugRow(jug, unit, { onChoose(jug?.id) }, chosen = jug?.id == named?.id) {
                if (jug?.id == named?.id) PhIcon("check", sizeDp = 18, tint = MaterialTheme.colorScheme.primary, contentDescription = "Chosen")
            }
        }
    }
}

/** "Step 2 · Steam" over [title], with the way back to the step. */
@Composable
internal fun ChooserHead(step: StepView, title: String, onBack: () -> Unit, onClose: () -> Unit) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        IconButton(onClick = onBack, modifier = Modifier.testTag("recipe-doc-chooser-back")) { PhIcon("arrow-left", contentDescription = "Back to the step") }
        Column(Modifier.weight(1f)) {
            Text("Step ${step.number} · ${step.label}", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            Text(title, style = MaterialTheme.typography.titleMedium)
        }
        IconButton(onClick = onClose) { PhIcon("x", contentDescription = "Done") }
    }
}

@Composable
private fun JugRow(jug: Container?, unit: String, onClick: () -> Unit, modifier: Modifier = Modifier, enabled: Boolean = true, chosen: Boolean = false, end: @Composable () -> Unit) {
    Surface(
        onClick = onClick,
        enabled = enabled,
        shape = RoundedCornerShape(10.dp),
        color = if (chosen) MaterialTheme.colorScheme.primary.copy(alpha = 0.18f) else MaterialTheme.colorScheme.onSurface.copy(alpha = 0.05f),
        modifier = modifier.fillMaxWidth(),
    ) {
        Row(Modifier.padding(horizontal = 12.dp, vertical = 10.dp), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text(jug?.name ?: "Any jug", style = MaterialTheme.typography.bodyLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Note(jugSub(jug, unit))
            }
            end()
        }
    }
}

@Composable
private fun RowLabel(text: String) = Text(text, style = MaterialTheme.typography.labelMedium)

@Composable
private fun Stepper(label: String, value: Float, unit: String, min: Double, max: Double, readOnly: Boolean, step: Double = 1.0, about: Boolean = false, onChange: (Float) -> Unit) {
    RowLabel(label)
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        if (about) Text("≈", style = MaterialTheme.typography.titleMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        CremaStepper(
            value = value.toDouble(), unit = unit, step = step, min = min, max = max, fmt = { fmt("%.0f", it) },
            onChange = { onChange(it.toFloat()) }, style = CremaStepperStyle.Boxed, enabled = !readOnly,
            modifier = Modifier.weight(1f).testTag("recipe-step-${label.lowercase().replace(' ', '-')}"),
        )
    }
}

/** Under a value the step can leave to the machine or the milk: [note], and [reset] to give its own up. */
@Composable
private fun OwnOr(own: Boolean, note: String?, reset: String, readOnly: Boolean, onReset: () -> Unit) {
    if (note == null && !own) return
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) { note?.let { Note(it) } }
        if (own && !readOnly) CremaButton(onReset, variant = CremaButtonVariant.Text, label = reset)
    }
}
