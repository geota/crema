package coffee.crema.ui.screens

import android.widget.Toast
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import coffee.crema.settings.Setting
import coffee.crema.ui.MainUiState
import coffee.crema.ui.MainViewModel
import coffee.crema.ui.components.CremaButton
import coffee.crema.ui.components.CremaButtonVariant
import coffee.crema.ui.components.CremaSegmentedButton
import coffee.crema.ui.components.CremaSettingsRow
import coffee.crema.ui.components.CremaSwitch
import coffee.crema.ui.components.RowGate
import coffee.crema.ui.components.SegOption
import coffee.crema.ui.gate
import coffee.crema.ui.shareFile

/**
 * "Hot water after the shot" (#864), the same row on the tablet and the
 * phone. The core says whether this DE1 has one, whether it can be switched
 * on and why not.
 */
@Composable
fun WaterAfterShotRow(ui: MainUiState, vm: MainViewModel, last: Boolean) {
    val setting = ui.waterFollow.setting?.takeIf { it.shown } ?: return
    val remote = ui.gate(Setting.WATER_AFTER_SHOT)
    CremaSettingsRow(
        "Hot water after the shot",
        ui.waterFollow.note,
        last = last,
        needsConnection = setting.needsDe1 && remote.editable,
        // On a remote the hub's rule comes first.
        gate = if (remote.editable) RowGate(editable = setting.enabled) else remote,
    ) {
        CremaSwitch(ui.waterAfterShot, vm::setWaterAfterShot)
    }
}

private const val USUAL = "4"

/** A nightly's trial of the hot water after a shot (#864): its delay and its
 *  log. Nothing in any other build. */
@Composable
fun WaterTrialRows(ui: MainUiState, vm: MainViewModel) {
    val trial = vm.waterTrial ?: return
    val context = LocalContext.current
    CremaSettingsRow("Hot water trial delay", "From the end of the shot to its hot water. Back to $USUAL s when Crema restarts.", stacked = true) {
        CremaSegmentedButton(
            options = listOf("2", USUAL, "6", "8").map { SegOption(it, "$it s") },
            value = ui.waterFollow.trialDelayS?.toString() ?: USUAL,
            onChange = { vm.setWaterTrialDelay(it.takeIf { s -> s != USUAL }?.toInt()) },
            fillWidth = true,
        )
    }
    CremaSettingsRow(
        "Hot water trial log",
        "Every state, scale reading and command from the start of each shot until 90 s after its water. For the last ${coffee.crema.diag.WaterTrialLog.KEEP} shots.",
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
            CremaButton(
                onClick = {
                    val text = trial.export()
                    if (text == null) Toast.makeText(context, "No shot logged yet", Toast.LENGTH_SHORT).show()
                    else shareFile(context, "crema-hot-water-trial.txt", "text/plain", text.encodeToByteArray(), "Share the hot water trial log")
                },
                variant = CremaButtonVariant.Text,
                label = "Share",
                modifier = Modifier.testTag("water-trial-share"),
            )
        }
    }
}
