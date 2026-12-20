package coffee.crema.ui.screens

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import coffee.crema.settings.Setting
import coffee.crema.ui.MainUiState
import coffee.crema.ui.MainViewModel
import coffee.crema.ui.components.SteamFromMilkRows
import coffee.crema.ui.components.SteamPointsSheet
import coffee.crema.ui.gate

/** Settings › Brew defaults › Steam from milk weight, and a flow's points sheet. */
@Composable
fun SteamFromMilkSettings(ui: MainUiState, vm: MainViewModel, wide: Boolean) {
    var editing by remember { mutableStateOf<Float?>(null) }
    val calibration = ui.steamMilk.calibration
    SteamFromMilkRows(
        on = ui.steamFromMilk, onToggle = vm::setSteamFromMilk,
        flows = calibration.flows, exampleG = ui.steamMilk.exampleMilkG, unit = ui.weightUnit,
        learn = ui.steamLearnFromStops, onLearn = vm::setSteamLearnFromStops,
        stops = calibration.stops.toInt(),
        gate = ui.gate(Setting.STEAM_FROM_MILK), learnGate = ui.gate(Setting.STEAM_LEARN_FROM_STOPS),
        onEdit = { editing = it.flowMlS }, onCalibrate = vm.steamMilk::openCalibration,
    )
    // Its last point deleted, the flow and its sheet are gone.
    calibration.flows.firstOrNull { it.flowMlS == editing }?.let { flow ->
        SteamPointsSheet(flow, ui.weightUnit, ui.tempUnit, wide, onDelete = vm.steamMilk::removePoint, onClose = { editing = null })
    }
}
