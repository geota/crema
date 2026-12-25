package coffee.crema.mqtt

import coffee.crema.core.MachineState
import coffee.crema.core.MqttInputs
import coffee.crema.core.MqttLastShot
import coffee.crema.core.MqttLiveSample
import coffee.crema.core.MqttReadiness
import coffee.crema.core.RecipeStatus
import coffee.crema.core.SubState
import coffee.crema.core.TimeToReadyView
import coffee.crema.core.TtrStatus

/*
 * What Android knows now, as the core's `MqttInputs` (#827), the twin of the
 * web's `inputs.ts`. Pure: the caller passes the facts, so a test can build
 * any moment. What Crema doesn't track yet stays null and the state topic
 * carries null for it (shots today / week / month, the espresso count).
 */

/** The facts, read from the session. */
data class MqttFacts(
    val nowMs: Long,
    /** The DE1 link is up and subscribed (and it is the DE1 the topics name). */
    val connected: Boolean,
    val state: MachineState?,
    /** The substate's name as the UI keeps it (`SubState`'s serial name). */
    val substate: String?,
    /** A firmware flash runs, or holds the link for its power cycle. */
    val firmwareUpdate: Boolean,
    val groupC: Float?,
    val steamC: Float?,
    val tankMm: Float?,
    val tankMl: Float?,
    val tankPct: Float?,
    val timeToReady: TimeToReadyView?,
    val profile: String?,
    val bean: String?,
    /** The recipe armed or in progress, and the last one that closed; null when this device runs none. */
    val recipe: RecipeStatus?,
    val scaleConnected: Boolean,
    val lastShot: MqttLastShot?,
    val descaleDue: Boolean?,
    val filterDue: Boolean?,
    val machineError: String?,
    /** The live numbers, while something is being made. */
    val elapsedS: Float,
    val pressure: Float?,
    val flow: Float?,
    val weight: Float?,
)

/** Crema's readiness, as Brew shows it ([coffee.crema.ui.brewReadiness]), plus what the machine is making. */
fun mqttReadiness(connected: Boolean, state: MachineState?, substate: SubState?): MqttReadiness = when {
    !connected -> MqttReadiness.NotConnected
    state == null -> MqttReadiness.Syncing
    state == MachineState.Sleep -> MqttReadiness.Asleep
    state == MachineState.Espresso -> MqttReadiness.Brewing
    state == MachineState.Steam || state == MachineState.SteamRinse -> MqttReadiness.Steaming
    state == MachineState.HotWater -> MqttReadiness.Water
    state == MachineState.HotWaterRinse -> MqttReadiness.Flushing
    substate == SubState.Heating -> MqttReadiness.Heating
    else -> MqttReadiness.Ready
}

private fun Float?.finite(): Float? = this?.takeIf { it.isFinite() }

/** `MqttInputs` for this moment. */
fun mqttInputs(f: MqttFacts): MqttInputs {
    val connected = f.connected
    val state = if (connected) f.state else null
    val substate = if (connected) f.substate?.let { name -> SubState.entries.firstOrNull { it.string == name } } else null
    val readiness = mqttReadiness(connected, state, substate)
    val making = readiness == MqttReadiness.Brewing || readiness == MqttReadiness.Steaming ||
        readiness == MqttReadiness.Water || readiness == MqttReadiness.Flushing
    val heating = f.timeToReady != null && f.timeToReady.status != TtrStatus.Inactive
    return MqttInputs(
        nowMs = maxOf(0L, f.nowMs),
        connected = connected,
        state = state,
        substate = substate,
        readiness = readiness,
        firmwareUpdate = f.firmwareUpdate,
        groupC = if (connected) f.groupC.finite() else null,
        steamC = if (connected) f.steamC.finite() else null,
        tankMl = if (connected) f.tankMl.finite() else null,
        tankPct = if (connected) f.tankPct.finite() else null,
        tankMm = if (connected) f.tankMm.finite() else null,
        readyInS = if (connected && heating) f.timeToReady?.secs?.toFloat() else null,
        profile = f.profile,
        bean = f.bean,
        recipe = f.recipe,
        scaleConnected = f.scaleConnected,
        lastShot = f.lastShot,
        descaleDue = f.descaleDue,
        filterDue = f.filterDue,
        machineError = if (connected) f.machineError else null,
        live = if (connected && making) {
            MqttLiveSample(
                t = maxOf(0f, f.elapsedS),
                pressure = f.pressure.finite(),
                flow = f.flow.finite(),
                weight = f.weight.finite(),
                groupC = f.groupC.finite(),
            )
        } else {
            null
        },
    )
}
