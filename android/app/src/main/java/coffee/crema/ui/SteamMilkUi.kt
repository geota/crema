package coffee.crema.ui

import coffee.crema.core.CalibrationPoint
import coffee.crema.core.SteamCalibrationSummary
import coffee.crema.core.SteamMilkStatus
import coffee.crema.core.SteamMilkView
import coffee.crema.core.SteamStopRecord
import coffee.crema.settings.SteamMilkSnapshot
import kotlin.math.roundToInt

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
    /** The connected DE1's calibrated flows and its stop count; empty before its serial is read. */
    val calibration: SteamCalibrationSummary = SteamCalibrationSummary(flows = emptyList(), stops = 0u),
    /** The last steam this app session recorded, for the calibration sheet. */
    val lastStop: SteamStopRecord? = null,
    /** What the open calibration sheet holds; null while it is closed. Here, so it outlives the screen. */
    val draft: SteamCalibrationDraft? = null,
    /** On a remote: the jug's name on the hub. */
    val hubJug: String? = null,
) {
    /** The calibration sheet is open. */
    val sheetOpen: Boolean get() = draft != null

    /** The connected DE1's calibration points, oldest first. */
    val points: List<CalibrationPoint> get() = calibration.flows.flatMap { it.points }.sortedBy { it.atMs }

    /** The milk an example time is for: the last one set for, else the newest point's. */
    val exampleMilkG: Float? get() = view?.appliedMilkG ?: points.maxByOrNull { it.atMs }?.milkG
}

/** The name of the jug with container [id]; null for one since deleted. */
private fun MainUiState.jugName(id: String?): String? =
    if (mirror != null) steamMilk.hubJug else id?.let { containers.firstOrNull { c -> c.id == it }?.name }

/**
 * What the hub's snapshot tells a remote: the view without what only the hub
 * acts on (−5 s, Top up, the calibration timer). Milk goes in whole grams, and
 * not while it is weighed, so a filling jug doesn't send a snapshot per gram.
 */
fun MainUiState.steamMilkSnapshot(): SteamMilkSnapshot? = steamMilk.view?.let { view ->
    SteamMilkSnapshot(
        view = view.copy(
            milkG = view.milkG?.takeUnless { view.status == SteamMilkStatus.Weighing }?.roundToInt()?.toFloat(),
            appliedAtMs = null, topUp = null, calibrating = null,
            running = view.running?.copy(canStopSooner = false),
        ),
        jug = jugName(view.note?.containerId ?: view.containerId),
        appliedAtWallMs = steamMilk.appliedAtWallMs,
    )
}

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
