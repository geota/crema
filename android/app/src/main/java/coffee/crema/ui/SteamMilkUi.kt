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
    /** Brew's note after a milk weigh: the time set, or why none was. */
    val note: SteamNote? = null,
    /** The steam running now; null outside one. */
    val run: SteamRun? = null,
    /** The steam that just ended, while Crema offers a top-up. */
    val done: SteamDone? = null,
    /** The calibration sheet is open. */
    val sheetOpen: Boolean = false,
) {
    /** The milk an example time is for: the last one set for, else the newest point's. */
    val exampleMilkG: Float? get() = view?.appliedMilkG ?: points.maxByOrNull { it.atMs }?.milkG
}

/** The steam time Quick Controls shows: the one set from milk, else the user's own. */
fun MainUiState.steamTimeShownS(): Float = steamMilk.view?.appliedS ?: qcSteamTimeS
