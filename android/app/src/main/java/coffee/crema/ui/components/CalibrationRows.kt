package coffee.crema.ui.components

import coffee.crema.core.ConfirmAction
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import coffee.crema.core.CalTarget
import coffee.crema.core.barToPsi
import coffee.crema.core.celsiusToFahrenheit
import coffee.crema.core.fahrenheitToCelsius
import coffee.crema.core.psiToBar
import coffee.crema.settings.Setting
import coffee.crema.ui.MainUiState
import coffee.crema.ui.MainViewModel
import coffee.crema.ui.calibrationRowText
import coffee.crema.ui.formatPressure
import coffee.crema.ui.formatTemp
import coffee.crema.ui.gate
import kotlin.math.ceil
import kotlin.math.floor

/**
 * Settings › Calibration's temperature and pressure rows (#631), web's
 * layout: the in-use and factory values read from the DE1, and Apply, which
 * asks for what the DE1 reported and what was measured (display units), then
 * the sensor's name typed. The core's guard decides, and a refusal stays in
 * the dialog in the core's words. The factory reset stays hidden behind the
 * core's `CALIBRATION_SHOW_FACTORY_RESET`, as on web. Shared by the tablet
 * and phone Settings.
 */
@Composable
fun CalibrationSensorRows(vm: MainViewModel, ui: MainUiState, connected: Boolean) {
    // Read on opening, on both shells; never on a remote.
    LaunchedEffect(connected, ui.mirror == null) { if (connected && ui.mirror == null) vm.readCalibrations() }
    var editing by remember { mutableStateOf<CalTarget?>(null) }
    for (target in listOf(CalTarget.Temperature, CalTarget.Pressure)) {
        val gate = ui.gate(if (target == CalTarget.Pressure) Setting.PRESSURE_CALIBRATION else Setting.TEMP_CALIBRATION)
        val values = ui.de1Calibration[target]
        val show = { v: Float? -> if (target == CalTarget.Pressure) formatPressure(v, ui.pressureUnit) else formatTemp(v, ui.tempUnit) }
        CremaSettingsRow(
            if (target == CalTarget.Pressure) "Pressure" else "Temperature",
            "In use ${show(values?.current)} · factory ${show(values?.factory)}",
            last = target == CalTarget.Pressure,
            needsConnection = !connected,
            gate = gate,
        ) {
            CremaButton(
                onClick = { editing = target },
                variant = CremaButtonVariant.Outlined,
                enabled = connected && gate.editable,
                label = "Apply",
                modifier = Modifier.testTag("calibration-apply-${target.name.lowercase()}"),
            )
        }
    }
    editing?.let { target -> CalibrationApplyDialog(vm, ui, target) { editing = null } }
}

/** A sensor's display unit: °F / psi when chosen, else canonical. */
internal data class CalUnit(val label: String, val toDisplay: (Float) -> Float, val toCanonical: (Float) -> Float, val step: Double, val decimals: Int)

internal fun calUnit(target: CalTarget, ui: MainUiState): CalUnit = when {
    target == CalTarget.Pressure && ui.pressureUnit == "psi" -> CalUnit("psi", ::barToPsi, ::psiToBar, 1.0, 0)
    target == CalTarget.Pressure -> CalUnit("bar", { it }, { it }, 0.1, 1)
    ui.tempUnit == "F" -> CalUnit("°F", ::celsiusToFahrenheit, ::fahrenheitToCelsius, 0.1, 1)
    else -> CalUnit("°C", { it }, { it }, 0.1, 1)
}

/** The core's band in display units, rounded inward to the stepper's step,
 *  so the guard never refuses a value the stepper offered. */
internal fun displayBand(min: Float, max: Float, unit: CalUnit): Pair<Double, Double> {
    val lo = unit.toDisplay(min).toDouble()
    val hi = unit.toDisplay(max).toDouble()
    val k = 1.0 / unit.step
    return ceil(lo * k - 1e-6) / k to floor(hi * k + 1e-6) / k
}

@Composable
private fun CalibrationApplyDialog(vm: MainViewModel, ui: MainUiState, target: CalTarget, onClose: () -> Unit) {
    val row = remember(target) { calibrationRowText(target) }
    val unit = calUnit(target, ui)
    val (lo, hi) = displayBand(row.min, row.max, unit)
    val start = (ui.de1Calibration[target]?.current?.let { unit.toDisplay(it).toDouble() } ?: lo).coerceIn(lo, hi)
    var reported by remember(target) { mutableStateOf(start) }
    var measured by remember(target) { mutableStateOf(start) }
    var refusal by remember(target) { mutableStateOf<String?>(null) }
    val name = row.confirmWord
    CremaConfirmDialog(
        title = "${name.replaceFirstChar(Char::uppercase)} sensor",
        body = "Calibration changes how the DE1 interprets $name readings from now on. Enter what the DE1 showed and what your reference measured, then type “$name”.",
        confirmLabel = "Apply",
        action = ConfirmAction.CalibrateSensor(target),
        onConfirm = {
            refusal = vm.writeCalibration(target, unit.toCanonical(reported.toFloat()), unit.toCanonical(measured.toFloat()))
            if (refusal == null) onClose()
        },
        onDismiss = onClose,
        extra = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                val f = { v: Double -> String.format(java.util.Locale.ROOT, "%.${unit.decimals}f", v) }
                CremaStepper(label = "Reported by the DE1", value = reported, unit = unit.label, step = unit.step, min = lo, max = hi, fmt = f, style = CremaStepperStyle.Bare, onChange = { reported = it })
                CremaStepper(label = "Measured", value = measured, unit = unit.label, step = unit.step, min = lo, max = hi, fmt = f, style = CremaStepperStyle.Bare, onChange = { measured = it })
                refusal?.let {
                    Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall, modifier = Modifier.testTag("calibration-refusal"))
                }
            }
        },
    )
}
