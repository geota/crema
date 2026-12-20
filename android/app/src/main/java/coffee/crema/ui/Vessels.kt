package coffee.crema.ui

import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import coffee.crema.beans.wireWeightUnit
import coffee.crema.ble.ScaleBleManager
import coffee.crema.core.Container
import coffee.crema.core.ContainerShape
import coffee.crema.core.EventVesselChangedInner
import coffee.crema.core.MachineState
import coffee.crema.core.MeasureView
import coffee.crema.core.ScaleRole
import coffee.crema.core.VesselReadout
import coffee.crema.core.VesselReadoutInput
import coffee.crema.core.VesselSource
import coffee.crema.core.vesselReadoutJson
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.flow.map
import kotlinx.serialization.builtins.nullable

/*
 * The vessel on a scale as a weight readout shows it (#670), web's
 * `scale/vessel.ts`. Every word and number is the core's
 * (`de1_app::vessel_readout`), so both shells read the same; this keeps the
 * core's last events and gathers what it draws from.
 */

/** The vessel on one scale: which container, how it got there, and what its net weight means. */
@Immutable
data class VesselView(
    /** The active container's id, or null with none (or one that matches nothing). */
    val containerId: String? = null,
    /** How it came to be there; null before any. */
    val source: VesselSource? = null,
    /** Other containers the reading also matched: the chip offers them. */
    val others: List<String> = emptyList(),
    /** What the net weight means now, with the ledger; null with no vessel. */
    val measure: MeasureView? = null,
) {
    /** This view after the core reports a vessel change. */
    fun after(e: EventVesselChangedInner): VesselView = when {
        e.source == VesselSource.Cleared -> NONE
        // Put back: the same vessel, with what was in it.
        e.source == VesselSource.Returned && e.container_id == containerId -> copy(source = e.source)
        else -> VesselView(e.container_id, e.source, e.others)
    }

    companion object {
        val NONE = VesselView()
    }
}

fun LiveTelemetry.vessel(role: ScaleRole): VesselView = if (role == ScaleRole.Dose) doseVessel else cupVessel

fun LiveTelemetry.withVessel(role: ScaleRole, view: VesselView): LiveTelemetry =
    if (role == ScaleRole.Dose) copy(doseVessel = view) else copy(cupVessel = view)

/** A shot or hot water runs on the cup scale: no tare, and nothing is asked. */
val MainUiState.cupScaleBusy: Boolean
    get() = machineStateName == MachineState.Espresso || machineStateName == MachineState.HotWater

/** The cup tile's vessel for its number: none from a shot's start until it completes, when
 *  the tile reads the shot's own weight, as Yield and Ratio do. */
fun MainUiState.tileVessel(cup: VesselReadout?): VesselReadout? =
    cup.takeUnless { shotInProgress || machineStateName == MachineState.Espresso }

/**
 * A recipe's milk is on the dose scale (#856): the core weighs the jug on
 * either. The jug weighed, else any jug; the cup scale's wins while it stands
 * there ([cup] is that scale's readout).
 */
fun MainUiState.milkOnDose(live: LiveTelemetry, cup: VesselReadout?): Boolean {
    if (scaleState != ScaleBleManager.State.READY && doseScale.connected) return true
    val weighed = steamMilk.view?.let { it.containerId ?: it.step?.containerId }
    fun jugOn(role: ScaleRole): Boolean {
        val id = live.vessel(role).containerId ?: return false
        return if (weighed != null) id == weighed else containers.any { it.id == id && it.shape == ContainerShape.Jug }
    }
    return jugOn(ScaleRole.Dose) && (!jugOn(ScaleRole.Cup) || cup?.muted == true)
}

/** The weight Yield and Ratio read between shots: what's in the container, as the tile
 *  shows it, or the scale's own with none on. Milk isn't coffee: it counts as an empty
 *  scale (#1131). A shot's is always the scale's own. */
fun MainUiState.restingWeightG(cup: VesselReadout?, live: LiveTelemetry): Float? {
    val vessel = tileVessel(cup) ?: return live.scaleWeightG
    return if (live.cupVessel.measure?.contents == "milk") 0f else vessel.grams
}

/** Whether this device's core has the vessels. A remote's scales weigh with the hub's
 *  containers, which aren't relayed, so it shows the plain readouts and no Containers card. */
val MainUiState.vesselsHere: Boolean get() = multiDevice.proxyRole != "secondary"

/** What [role]'s readout draws from, or null when it is the plain scale's. */
internal fun MainUiState.vesselInput(live: LiveTelemetry, role: ScaleRole): VesselReadoutInput? {
    val view = live.vessel(role)
    if (view.source == null || !vesselsHere) return null
    val dose = role == ScaleRole.Dose
    fun named(id: String?): Container? = containers.firstOrNull { it.id == id }
    return VesselReadoutInput(
        scale = role,
        container = named(view.containerId),
        otherNames = view.others.mapNotNull { named(it)?.name },
        unrecognised = view.source == VesselSource.Unrecognised,
        anySaved = containers.isNotEmpty(),
        measure = view.measure,
        rawG = (if (dose) live.doseScaleWeightG else live.scaleWeightG)?.takeIf { it.isFinite() },
        netG = (if (dose) live.doseScaleNetG else live.scaleNetG)?.takeIf { it.isFinite() },
        busy = !dose && cupScaleBusy,
        unit = wireWeightUnit(weightUnit),
    )
}

/** The core's drawing of [input], or null for the plain scale readout. */
internal fun vesselReadout(input: VesselReadoutInput): VesselReadout? = coreJson.decodeFromString(
    VesselReadout.serializer().nullable,
    vesselReadoutJson(coreJson.encodeToString(VesselReadoutInput.serializer(), input)),
)

/** The vessel on [role]'s scale, or null for the plain scale readout. */
fun MainUiState.vesselReadout(live: LiveTelemetry, role: ScaleRole): VesselReadout? = vesselInput(live, role)?.let(::vesselReadout)

/** [vesselReadout], asked again only when something it draws from changed (a screen's
 *  readouts recompose at the DE1's sample rate). */
@Composable
fun rememberVessel(ui: MainUiState, live: LiveTelemetry, role: ScaleRole): VesselReadout? {
    val input = ui.vesselInput(live, role)
    return remember(input) { input?.let(::vesselReadout) }
}

/** The dose readouts' line for a vessel on the dose scale ("in Dosing cup (42.6 g) · no tare
 *  needed"), for a screen that doesn't follow the live weight. */
@Composable
fun rememberDoseVesselLine(ui: MainUiState, live: StateFlow<LiveTelemetry>): String? {
    val lines = remember(live, ui.containers, ui.weightUnit, ui.multiDevice.proxyRole) {
        live.map { ui.vesselInput(it, ScaleRole.Dose) }
            .distinctUntilChanged()
            .map { input -> input?.let(::vesselReadout)?.doseLine }
            .distinctUntilChanged()
            .flowOn(Dispatchers.Default)
    }
    val line by lines.collectAsState(null)
    return line
}
