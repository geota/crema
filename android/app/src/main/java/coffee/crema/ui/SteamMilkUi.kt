package coffee.crema.ui

import coffee.crema.core.CalibrationPoint
import coffee.crema.core.SteamMilkView
import coffee.crema.core.SteamStopRecord

/**
 * Steam from milk weight (#848): what the core says about the milk on the
 * scale and the steam time, and this DE1's calibration. Written by
 * [SteamMilkController]; on a remote [view] is the hub's, from its snapshot.
 */
data class SteamMilkUi(
    /** The core's view; null until it has said anything. */
    val view: SteamMilkView? = null,
    /** When [SteamMilkView.appliedAtMs] was, in wall-clock ms. */
    val appliedAtWallMs: Long? = null,
    /** The connected DE1's calibration points, oldest first; empty before its serial is read. */
    val points: List<CalibrationPoint> = emptyList(),
    /** The last steam this app session recorded, for the calibration sheet. */
    val lastStop: SteamStopRecord? = null,
    /** The calibration sheet is open. */
    val sheetOpen: Boolean = false,
) {
    /** The milk an example time is for: the last one set for, else the newest point's. */
    val exampleMilkG: Float? get() = view?.appliedMilkG ?: points.maxByOrNull { it.atMs }?.milkG
}

/** The name of the jug with container [id]; null for one since deleted. */
private fun MainUiState.jugName(id: String?): String? = id?.let { containers.firstOrNull { c -> c.id == it }?.name }

/** The jug on the scale now. */
fun MainUiState.steamJug(): String? = jugName(steamMilk.view?.containerId)

/** Brew's note after a milk weigh: the time set, or why none was. */
fun MainUiState.steamNote(): SteamNote? = steamMilk.view?.note?.let {
    SteamNote(it.milkG, jugName(it.containerId), it.seconds, it.neededS, it.notSet, flowMlS = steamMilk.view.flowMlS)
}

/** The steam that just ended, while Crema offers a top-up. */
fun MainUiState.steamDone(): SteamDone? {
    val topUp = steamMilk.view?.topUp ?: return null
    val stop = steamMilk.lastStop ?: return null
    return SteamDone(stop.steamingS, stop.milkG, topUp)
}

/** The steam time Quick Controls shows: the one set from milk, else the user's own. */
fun MainUiState.steamTimeShownS(): Float = steamMilk.view?.appliedS ?: qcSteamTimeS
