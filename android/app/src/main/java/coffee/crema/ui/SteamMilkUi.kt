package coffee.crema.ui

import coffee.crema.ble.De1BleManager
import coffee.crema.core.CalibrationPoint
import coffee.crema.core.MachineState
import coffee.crema.core.StartPolicy
import coffee.crema.core.SteamCalibrationSummary
import coffee.crema.core.SteamMilkStatus
import coffee.crema.core.SteamMilkView
import coffee.crema.core.SteamRunView
import coffee.crema.core.SteamStopRecord
import coffee.crema.settings.SteamMilkSnapshot
import coffee.crema.ui.screens.ghcPresent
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
    return SteamDone(stop.steamingS, stop.milkG, topUp, probeDone(milkProbe?.done, stop.steamingS, tempUnit))
}

/** The steam running now; null once the DE1 says anything else, or is gone. */
fun MainUiState.steamRun(): SteamRunView? = steamMilk.view?.running.takeIf { machineStateName == MachineState.Steam }

/** What the calibration sheet's button does now. [Steam] starts; the others are Brew's Stop. */
enum class SheetSteam { Steam, Stop, Purge }

/**
 * The calibration sheet's button, or null on a DE1 the app isn't known to
 * start and stop. While it steams that is the core's `appStop`, Brew's rule
 * for Stop. At rest the same rule is read here: the group head word has been
 * read, and it says there is none. The policy is asked too, as it alone is
 * forgotten when another DE1 takes over.
 */
fun MainUiState.sheetSteam(): SheetSteam? {
    if (machineStateName == MachineState.Steam) {
        val run = steamRun()?.takeIf { it.appStop } ?: return null
        return if (run.puffing) SheetSteam.Purge else SheetSteam.Stop
    }
    val noGroupHead = startPolicy == StartPolicy.AppStart && ghcPresent(de1MachineInfo) == false
    return if (noGroupHead) SheetSteam.Steam else null
}

/**
 * Steam may start from the calibration sheet: the DE1 is connected and at
 * rest, with no shot, flow or cleaning cycle running or on its way, and no
 * recipe brewing. (Old firmware reports Idle while a descale preheats.)
 * The sheet also opens from Settings, and Steam would end any of those.
 */
fun MainUiState.sheetSteamReady(): Boolean = steamAtRest() && !guidedBrewHolds()

/** The DE1 is connected and at rest, with nothing running or on its way that a steam would end. */
fun MainUiState.steamAtRest(): Boolean = bleState == De1BleManager.State.READY &&
    machineStateName in setOf(MachineState.Idle, MachineState.SchedIdle, MachineState.Sleep) &&
    !shotInProgress && !shotStarting && !flowStarting && maintenanceRun == null

/** A shot, steam, hot water or a flush runs on the DE1. One only asked for doesn't count. */
fun MainUiState.flowRunning(): Boolean = shotInProgress || machineStateName in setOf(
    MachineState.Espresso, MachineState.Steam, MachineState.SteamRinse, MachineState.HotWater, MachineState.HotWaterRinse,
)

/**
 * [flowRunning], or a descale, clean or air purge, or a shot or another flow
 * asked for and not started yet. (Old firmware reports Idle while a descale preheats.)
 */
fun MainUiState.machineTaken(): Boolean = flowRunning() || shotStarting || flowStarting || maintenanceRun != null ||
    machineStateName in setOf(MachineState.Descale, MachineState.Clean, MachineState.AirPurge)

/** The steam time Quick Controls shows: the one set from milk, else the user's own. */
fun MainUiState.steamTimeShownS(): Float = steamMilk.view?.appliedS ?: qcSteamTimeS
