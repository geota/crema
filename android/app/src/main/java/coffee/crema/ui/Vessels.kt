package coffee.crema.ui

import coffee.crema.beans.containerRows
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import coffee.crema.beans.wireWeightUnit
import coffee.crema.ble.ScaleBleManager
import coffee.crema.core.Container
import coffee.crema.core.ContainerShape
import coffee.crema.core.DoseFollowView
import coffee.crema.core.EventVesselChangedInner
import coffee.crema.core.MachineState
import coffee.crema.core.MeasureView
import coffee.crema.core.RelayedVessel
import coffee.crema.core.RelayedVesselInput
import coffee.crema.core.ScaleRole
import coffee.crema.core.VesselReadout
import coffee.crema.core.VesselReadoutInput
import coffee.crema.core.VesselSource
import coffee.crema.core.relayedVesselJson
import coffee.crema.core.relayedVesselReadoutJson
import coffee.crema.core.vesselReadoutJson
import coffee.crema.settings.VesselsSnapshot
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.collectLatest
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
    if (scaleState != ScaleBleManager.State.READY && doseScaleUp) return true
    val weighed = steamMilk.view?.let { it.containerId ?: it.step?.containerId }
    fun jugOn(role: ScaleRole): Boolean {
        val hubs = hubVessel(role)?.container
        val id = vesselId(live, role) ?: return false
        if (weighed != null) return id == weighed
        return (hubs ?: containers.firstOrNull { it.id == id })?.shape == ContainerShape.Jug
    }
    return jugOn(ScaleRole.Dose) && (!jugOn(ScaleRole.Cup) || cup?.muted == true)
}

/** The weight Yield and Ratio read between shots: what's in the container, as the tile
 *  shows it, or the scale's own with none on. Milk isn't coffee: it counts as an empty
 *  scale (#1131). A shot's is always the scale's own. */
fun MainUiState.restingWeightG(cup: VesselReadout?, live: LiveTelemetry): Float? {
    val vessel = tileVessel(cup) ?: return live.scaleWeightG
    val measure = if (vesselsHere) live.cupVessel.measure else hubVessel(ScaleRole.Cup)?.measure
    return if (measure?.contents == "milk") 0f else vessel.grams
}

/** Whether this device's core has the vessels. A remote's scales weigh with the hub's
 *  containers ([hubVessel]): it shows them and has no Containers card. */
val MainUiState.vesselsHere: Boolean get() = multiDevice.proxyRole != "secondary"

/** The containers to pick from: on a remote, the hub's (#677). */
internal val MainUiState.pickableContainers: List<Container>
    get() = if (vesselsHere) containers else mirror?.snapshot?.containers.orEmpty()

/** Whether a container can be picked here. A remote asks its hub, one that says it takes
 *  picks by sending its containers, unless this remote is view-only or the link is down.
 *  Not before this session's own snapshot: the one kept from the last session may be old. */
val MainUiState.picksVessels: Boolean
    get() = vesselsHere || mirror?.lastRev != null && mirror.snapshot?.containers != null && !hubLinkDown() && !multiDevice.mirrorViewOnly

/** The container on [role]'s scale, by its id. */
internal fun MainUiState.vesselId(live: LiveTelemetry, role: ScaleRole): String? =
    if (vesselsHere) live.vessel(role).containerId else hubVessel(role)?.container?.id

/** The other container [role]'s reading matched, by its id. A hub sends a remote its name:
 *  null when two containers for that scale share it. */
internal fun MainUiState.otherVessel(live: LiveTelemetry, role: ScaleRole): String? {
    if (vesselsHere) return live.vessel(role).others.firstOrNull()
    val name = hubVessel(role)?.otherNames?.firstOrNull() ?: return null
    return containerRows(pickableContainers, weightUnit, role).filter { it.name == name }.singleOrNull()?.id
}

/** On a remote, what the hub sent of the vessel on [role]'s scale (#677); null on the
 *  device whose core has the vessels, and from an older hub. */
internal fun MainUiState.hubVessel(role: ScaleRole): RelayedVessel? =
    mirror?.vessels?.takeUnless { vesselsHere }?.let { if (role == ScaleRole.Dose) it.dose else it.cup }

/** The dose scale is connected: on a remote, the hub's. */
val MainUiState.doseScaleUp: Boolean
    get() = if (vesselsHere) doseScale.connected else mirror?.doseScale?.connected == true && !hubLinkDown()

/** The dose scale's reading, container and all. A remote gets the hub's as its dose
 *  follow reads it, net of a container on it. */
fun MainUiState.doseReadingG(live: LiveTelemetry): Float? = when {
    vesselsHere -> live.doseScaleWeightG
    doseScaleUp -> doseFollow?.liveG?.let { it - (hubVessel(ScaleRole.Dose)?.offsetG ?: 0f) }
    else -> null
}

/** The hub's dose follow as its remotes get it: with the live weight, which the core
 *  reports apart from the view (#667). */
internal fun MainUiState.hubDoseFollow(live: LiveTelemetry): DoseFollowView? =
    doseFollow?.let { v -> live.doseScaleWeightG?.let { v.copy(liveG = live.doseScaleNetG ?: it) } ?: v }

/** What a hub's two readouts draw from. */
internal data class VesselInputs(val cup: VesselReadoutInput?, val dose: VesselReadoutInput?) {
    /** The containers on them as a remote gets them (#677). */
    fun snapshot() = VesselsSnapshot(cup?.let(::relayedVessel), dose?.let(::relayedVessel))
}

internal fun MainUiState.vesselInputs(live: LiveTelemetry) = VesselInputs(vesselInput(live, ScaleRole.Cup), vesselInput(live, ScaleRole.Dose))

internal fun MainUiState.vesselsSnapshot(live: LiveTelemetry): VesselsSnapshot = vesselInputs(live).snapshot()

private fun relayedVessel(input: VesselReadoutInput): RelayedVessel? = coreJson.decodeFromString(
    RelayedVessel.serializer().nullable,
    relayedVesselJson(coreJson.encodeToString(VesselReadoutInput.serializer(), input)),
)

/** Only what has been measured differs from [sent]: the net weight a remote works out with
 *  either is the same, to what a scale shows. */
internal fun VesselsSnapshot?.onlyMeasuresMovedFrom(sent: VesselsSnapshot?): Boolean {
    if (this == null || sent == null) return false
    fun RelayedVessel?.still() = this?.copy(offsetG = null, measure = measure?.copy(stepG = 0f, vesselTotalG = measure.vesselTotalG?.let { 0f }))
    fun same(a: RelayedVessel?, b: RelayedVessel?): Boolean {
        val (x, y) = a?.offsetG to b?.offsetG
        return a.still() == b.still() && (x == y || x != null && y != null && kotlin.math.abs(x - y) < OFFSET_STILL_G)
    }
    return same(cup, sent.cup) && same(dose, sent.dose)
}

/**
 * Call [send] as a hub's containers change (#677): at once when a remote would work out
 * another net weight, else at most once in [minMs]. True when the dose scale's offset
 * moved: its weight goes along, since a remote gets that net.
 */
internal suspend fun Flow<VesselsSnapshot?>.sendVessels(minMs: Long, nowMs: () -> Long, send: (withDose: Boolean) -> Unit) {
    var sent: VesselsSnapshot? = null
    var sentAt = 0L
    distinctUntilChanged().collectLatest { now ->
        if (now.onlyMeasuresMovedFrom(sent)) delay(sentAt + minMs - nowMs())
        send(now?.dose?.offsetG != sent?.dose?.offsetG)
        sent = now
        sentAt = nowMs()
    }
}

/** An offset that moved less than half of what a scale shows (0.1 g). */
private const val OFFSET_STILL_G = 0.05f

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

/** What a remote draws the hub's vessel on [role]'s scale from (#677). */
private fun MainUiState.relayedVesselInput(live: LiveTelemetry, role: ScaleRole): RelayedVesselInput? {
    val dose = role == ScaleRole.Dose
    return RelayedVesselInput(
        scale = role,
        vessel = hubVessel(role) ?: return null,
        rawG = (if (dose) doseReadingG(live) else live.scaleWeightG)?.takeIf { it.isFinite() },
        busy = !dose && cupScaleBusy,
        canPick = picksVessels,
        unit = wireWeightUnit(weightUnit),
    )
}

private fun vesselReadout(input: RelayedVesselInput): VesselReadout? = coreJson.decodeFromString(
    VesselReadout.serializer().nullable,
    relayedVesselReadoutJson(coreJson.encodeToString(RelayedVesselInput.serializer(), input)),
)

/** The vessel on [role]'s scale, or null for the plain scale readout. */
fun MainUiState.vesselReadout(live: LiveTelemetry, role: ScaleRole): VesselReadout? =
    vesselInput(live, role)?.let(::vesselReadout) ?: relayedVesselInput(live, role)?.let(::vesselReadout)

/** [vesselReadout], asked again only when something it draws from changed (a screen's
 *  readouts recompose at the DE1's sample rate). [readOnly]: a
 *  recipe's readouts neither tare nor pick, so they don't say to. */
@Composable
fun rememberVessel(ui: MainUiState, live: LiveTelemetry, role: ScaleRole, readOnly: Boolean = false): VesselReadout? {
    val own = ui.vesselInput(live, role)?.let { if (readOnly) it.copy(busy = true) else it }
    val hubs = ui.relayedVesselInput(live, role)
    return remember(own, hubs) { own?.let(::vesselReadout) ?: hubs?.let(::vesselReadout) }
}

/** The dose readouts' line for a vessel on the dose scale ("in Dosing cup (42.6 g) · no tare
 *  needed"), for a screen that doesn't follow the live weight. */
@Composable
fun rememberDoseVesselLine(ui: MainUiState, live: StateFlow<LiveTelemetry>): String? {
    // A remote's dose weight comes with the hub's state, not its own readings.
    if (!ui.vesselsHere) return rememberVessel(ui, NO_READINGS, ScaleRole.Dose)?.doseLine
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

private val NO_READINGS = LiveTelemetry()
