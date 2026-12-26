package coffee.crema.ui.screens

import androidx.compose.runtime.Composable
import coffee.crema.settings.Setting
import coffee.crema.ui.MainUiState
import coffee.crema.ui.MainViewModel
import coffee.crema.ui.components.CremaSettingsRow
import coffee.crema.ui.components.CremaSwitch
import coffee.crema.ui.components.RowGate
import coffee.crema.ui.gate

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
