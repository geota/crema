package coffee.crema.saver

import coffee.crema.ble.De1BleManager
import coffee.crema.core.Bean
import coffee.crema.core.SaverBeanLine
import coffee.crema.core.SaverLine
import coffee.crema.core.SaverSnapshot
import coffee.crema.core.SubState
import coffee.crema.core.TimeToReadyView
import coffee.crema.core.saverBeanLineJson
import coffee.crema.core.saverStatusLinesJson
import coffee.crema.ui.LastShot
import coffee.crema.ui.MainUiState
import coffee.crema.ui.coreJson
import coffee.crema.ui.formatWeight
import coffee.crema.ui.timeToReadyAtWallMs
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.builtins.nullable
import java.text.DateFormat
import java.util.Date
import kotlin.math.roundToLong

/** Adapter only: the shared SS1 functions own machine and bean wording,
 *  warning priority and freshness decisions. No new machine command/state. */
@Serializable
private data class StatusInput(val snapshot: SaverSnapshot, val ttr: TimeToReadyView?)

@Serializable
private data class BeanInput(val bag: Bean?, val dose: Float?, val nowUnixMs: Long)

internal fun saverMachineLines(snapshot: SaverSnapshot, ttr: TimeToReadyView?): List<SaverLine> = runCatching {
    val json = coreJson.encodeToString(StatusInput.serializer(), StatusInput(snapshot, ttr))
    coreJson.decodeFromString(ListSerializer(SaverLine.serializer()), saverStatusLinesJson(json))
}.getOrDefault(emptyList())

internal fun saverBeanLine(bag: Bean?, dose: Float?, nowMs: Long): SaverBeanLine? = runCatching {
    val json = coreJson.encodeToString(BeanInput.serializer(), BeanInput(bag, dose, nowMs))
    coreJson.decodeFromString(SaverBeanLine.serializer().nullable, saverBeanLineJson(json))
}.getOrNull()

/** During a new link handshake, suppress the previous connection's telemetry.
 *  This is a projection of existing readouts, not an independent status rule. */
internal fun MainUiState.saverSnapshot(tankDepthMm: Float?): SaverSnapshot {
    val ready = bleState == De1BleManager.State.READY
    val connected = ready || bleState in setOf(
        De1BleManager.State.CONNECTING, De1BleManager.State.DISCOVERING, De1BleManager.State.SUBSCRIBING,
    )
    return SaverSnapshot(
        connected = connected,
        state = machineStateName.takeIf { ready },
        substate = machineSubstate?.takeIf { ready }?.let { name -> SubState.entries.firstOrNull { it.string == name } },
        machineError = machineError.takeIf { ready },
        wakeWithSaver = wakeMachineWithSaver,
        readyTime = timeToReadyAtWallMs?.takeIf { ready }?.let(::saverClockText),
        tankDepthMm = tankDepthMm.takeIf { ready },
        refillThresholdMm = waterRefillThresholdMm.takeIf { ready },
        maintenance = maintenanceReadout,
    )
}

internal fun saverClockText(wallMs: Long): String = DateFormat.getTimeInstance(DateFormat.SHORT).format(Date(wallMs))

/** Only summarize an actual completed shot; omit a missing weight instead of
 *  inventing zero. Units and clock formatting are the existing device ones. */
internal fun LastShot.saverText(weightUnit: String): String? {
    if (completedAtMs <= 0) return null
    return listOfNotNull(
        "Last shot ${saverClockText(completedAtMs)}",
        yieldG?.takeIf { it.isFinite() }?.let { formatWeight(it, weightUnit) },
        "${(durationMs / 1000.0).roundToLong()} s",
    ).joinToString(" · ")
}
