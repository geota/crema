package coffee.crema.ui

import coffee.crema.ble.De1BleManager
import coffee.crema.ble.ThermometerBleManager
import coffee.crema.core.MachineState
import coffee.crema.core.MilkProbeRecord
import coffee.crema.core.MilkProbeStatus
import coffee.crema.core.MilkProbeView
import coffee.crema.core.MilkStopCause
import coffee.crema.core.MilkStopPath
import coffee.crema.core.ProbeSource
import coffee.crema.core.StartPolicy
import coffee.crema.core.celsiusToFahrenheit
import coffee.crema.settings.MilkStopAnswer
import kotlin.math.floor
import kotlin.math.roundToInt

/*
 * A milk probe that can stop steam (#857), as drawn in
 * planning/designs/milk-probe/milk-probe.html: what it is in charge of, and
 * its words. Alpha; the steam timer is always behind it.
 */

/** This device's answer to "may a probe stop steam". */
data class MilkStopUi(
    val answer: MilkStopAnswer = MilkStopAnswer(),
    /** False until the stored answer is in: nothing is asked or changed before. */
    val loaded: Boolean = false,
)

/** Why a milk thermometer's link ended without a retry. */
enum class ThermometerProblem(val text: String) {
    NotFound("No probe found. Make sure it’s on and not connected to its maker’s app, then try again."),
    NoAnswer("The probe didn’t answer. Close its maker’s app, turn the probe off and on, and try again."),
    NoData("The probe stopped sending. Check it’s on and not connected to another app, then connect again."),
    WrongDevice("${ThermometerBleManager.MISMATCH_MESSAGE}."),
}

/** The probe, once it reads; null with none. On a remote, the hub's. */
val MainUiState.probe: MilkProbeView? get() = milkProbe?.takeIf { it.status != MilkProbeStatus.NoProbe }

/** A probe reads and nobody has said whether it may stop steam. Not while anything flows: the question never covers Stop. */
val MainUiState.probeAsks: Boolean get() = mirror == null && milkStop.loaded && milkStop.answer.stop == null && probe != null && scaleAssignmentIdle()

/** A probe may stop steam: this device's yes, or on a remote the hub's. */
val MainUiState.probeAllowed: Boolean get() = if (mirror != null) probe?.targetC != null else milkStop.answer.stop == true

/** "Stop at", °C. */
val MainUiState.probeStopAtC: Float get() = if (mirror != null) probe?.targetC ?: MilkStopAnswer.START_C else milkStop.answer.atC

/** This DE1 steams only from its group head, so Crema says when instead of stopping it. A Bengle's own probe stops it itself. */
val MainUiState.probeAtGroupHead: Boolean get() = startPolicy == StartPolicy.GroupHeadOnly && probe?.source != ProbeSource.BengleWired

/** Crema can only say "Stop now". */
val MainUiState.probeCueOnly: Boolean get() = probeAllowed && probe != null &&
    (probeAtGroupHead || bleState == De1BleManager.State.READY && probe?.path == MilkStopPath.ObserveOnly)

/** The probe, when it stops the next steam as things stand: not a step for a time, nor a probe still hot. */
val MainUiState.probeStopsNext: MilkProbeView? get() = probe?.takeIf {
    (it.path == MilkStopPath.App || it.path == MilkStopPath.Firmware) && it.status != MilkProbeStatus.ProbeHot
}

/** The rail's Probe dot, while a thermometer is connected or coming up. */
fun MainUiState.probeRailDot(): GrinderDot? = when {
    thermometer.link == ThermometerBleManager.State.READY -> GrinderDot.CONNECTED
    thermometer.comingUp -> GrinderDot.CONNECTING
    else -> null
}

/** The Devices sheet has a Milk probe row: one is connected, coming up or remembered. A remote's hub has it. */
val MainUiState.showProbeDevice: Boolean get() = mirror == null && (probeRailDot() != null || rememberedThermometerAddress != null)

/** "Connected · 8 °C". */
fun MainUiState.probeDeviceStat(): String =
    listOfNotNull(thermometer.status, probe?.milkC?.let { formatTempCompact(it, tempUnit) }.takeIf { probeRailDot() == GrinderDot.CONNECTED }).joinToString(" · ")

private val PROBE_NAMES = mapOf(
    ProbeSource.BengleWired to "Bengle’s own probe",
    ProbeSource.DecentTemp to "Decent Temp",
    ProbeSource.Meater to "MEATER",
)

/** "Decent Temp"; "Milk probe" while nobody has said which. */
fun probeName(source: ProbeSource?, linked: String? = null): String = PROBE_NAMES[source] ?: linked ?: "Milk probe"

/** "5 °C", or a dash while there is no fresh reading. */
fun milkTempText(c: Float?, tempUnit: String): String = c?.let { formatTempCompact(it, tempUnit) } ?: "—"

/** A running steam with a probe in charge, or meant to be. */
data class ProbeRun(
    /** The milk's temperature leads the card; else the seconds do, as with no probe. */
    val leads: Boolean,
    /** The target is reached and Crema can't stop this machine. */
    val stopNow: Boolean,
    val reading: String,
    val to: String,
    /** The bar, 0 to 1. */
    val fraction: Float,
    /** "5 s sooner than 60 °C, this steam only". */
    val sooner: String?,
    val note: String?,
    /** [note] is a problem with the probe. */
    val warn: Boolean,
    /** The Bengle stops it by itself. */
    val firmware: Boolean,
)

/** Milk from the fridge: where the bar starts, °C. */
private const val COLD_MILK_C = 5f

/** What the steaming card shows of the probe; null when it has no part in this steam. */
fun probeRun(view: MilkProbeView?, stopsAtS: Float?, tempUnit: String): ProbeRun? {
    val target = view?.targetC ?: return null
    if (view.status == MilkProbeStatus.NoProbe || view.status == MilkProbeStatus.Off || view.path == MilkStopPath.Off) return null
    val at = stopsAtS?.let(::steamSeconds)
    val stops = at?.let { "Stops at $it." } ?: "Stops on the timer."
    val soonerS = view.soonerS
    val soonerThanC = view.soonerThanC
    val run = ProbeRun(
        leads = true,
        stopNow = view.status == MilkProbeStatus.StopNow,
        reading = milkTempText(view.milkC, tempUnit),
        to = formatTempCompact(target, tempUnit),
        fraction = view.milkC?.let { ((it - COLD_MILK_C) / (target - COLD_MILK_C)).coerceIn(0f, 1f) } ?: 0f,
        sooner = if (soonerS == null || soonerThanC == null) null
        else "${steamSeconds(soonerS)} sooner than ${formatTempCompact(soonerThanC, tempUnit)}, this steam only",
        note = "The Bengle takes over from the next steam.".takeIf { view.firmwarePending },
        warn = false,
        firmware = view.path == MilkStopPath.Firmware,
    )
    fun onTimer(note: String) = run.copy(leads = false, note = note, warn = true)
    return when (view.status) {
        MilkProbeStatus.ProbeLost -> onTimer("Probe lost. The timer stops it${at?.let { " at $it" }.orEmpty()}.")
        MilkProbeStatus.ReadingDropped -> onTimer("Is the probe out of the milk? $stops")
        MilkProbeStatus.ProbeHot -> onTimer("Probe already at ${milkTempText(view.milkC, tempUnit)}. $stops")
        MilkProbeStatus.Stale, MilkProbeStatus.NoReading -> run.copy(note = "No new reading · timer backstop${at?.let { " at $it" }.orEmpty()}", warn = true)
        else -> run
    }
}

/** The probe's part in the steam running now; none once the timer ended it and the wand only puffs. */
fun MainUiState.probeRun(): ProbeRun? = steamRun()?.takeIf { !it.puffing }?.let { probeRun(probe, it.stopsAtS, tempUnit) }

/** "23 s so far · timer backstop at 44 s", with the milk first where there is room. */
fun ProbeRun.behind(milk: String?, elapsedS: Float, stopsAtS: Float?, appStop: Boolean): String = listOfNotNull(
    milk,
    "${floor(elapsedS).toInt()} s so far",
    stopsAtS?.let { "${if (appStop || firmware) "timer backstop" else "the timer stops it"} at ${steamSeconds(it)}" },
).joinToString(" · ")

/** After a steam the probe was to stop: [title] in place of "Steamed 34 s". */
data class ProbeDone(val title: String, val sub: String? = null)

/** "Stopped at 60 °C · peaked 63 °C", or that the timer came first; null for a steam with no probe in charge. */
fun probeDone(record: MilkProbeRecord?, steamingS: Float, tempUnit: String): ProbeDone? {
    val target = record?.target_c ?: return null
    val at = record.reading_at_stop_c ?: return null
    fun shown(c: Float) = (if (tempUnit == "F") celsiusToFahrenheit(c) else c).roundToInt()
    if (record.stop == MilkStopCause.Timer && shown(at) < shown(target)) return ProbeDone(
        "The timer stopped it at ${steamSeconds(steamingS)}",
        "The milk was at ${formatTempCompact(at, tempUnit)}, not ${formatTempCompact(target, tempUnit)}.",
    )
    return ProbeDone("Stopped at ${formatTempCompact(at, tempUnit)}${record.peak_after_stop_c?.let { " · peaked ${formatTempCompact(it, tempUnit)}" }.orEmpty()}")
}

/** The next steam, when the probe stops it: what Brew's note and a recipe's step say. */
data class ProbePlan(val stopsAt: String, val milk: String, val backstop: String)

fun MainUiState.probePlan(): ProbePlan? = probeStopsNext?.let {
    ProbePlan(milkTempText(it.targetC, tempUnit), milkTempText(it.milkC, tempUnit), "timer backstop${it.timerS?.let { s -> " at ${steamSeconds(s)}" }.orEmpty()}")
}

/** The Steam button's line while a probe is in charge: "milk to 60 °C"; else null. */
fun MainUiState.probeButtonLine(phone: Boolean): String? {
    if (machineStateName == MachineState.Steam) {
        val run = probeRun()?.takeIf { it.leads } ?: return null
        return if (run.stopNow) "stop now" else "${run.reading} → ${run.to}"
    }
    val to = probePlan()?.stopsAt ?: return null
    return if (phone) to else "milk to $to"
}

/** Under the Steam card's stepper: what stops the next steam. */
data class ProbeLine(val text: String, val warn: Boolean = false, /** "Change" follows. */ val change: Boolean = false)

fun MainUiState.probeLine(): ProbeLine? {
    val view = probe ?: return null
    val timer = view.timerS?.let(::steamSeconds)
    // The milk the timer was worked out from.
    val milk = steamMilk.view?.appliedMilkG?.takeIf { view.timerFromMilk == true }?.let { "${milkText(it, weightUnit)} milk" }
    val at = timer?.let { ", at $it" }.orEmpty()
    return when {
        !probeAllowed -> ProbeLine("The probe only shows the temperature. The timer stops steam.")
        probeCueOnly -> ProbeLine("${milk?.let { "Timer set for $it. " }.orEmpty()}Crema says “Stop now” at ${formatTempCompact(probeStopAtC, tempUnit)}.", change = true)
        view.status == MilkProbeStatus.ProbeHot -> ProbeLine("Put the probe in cold milk first. Until then steam stops on the timer$at.", warn = true)
        milk != null -> ProbeLine("Backstop: the timer$at for $milk.", change = true)
        timer != null && view.timerFromMilk != true -> ProbeLine("Backstop: the timer$at. That’s your own time, so it may stop first.", change = true)
        else -> ProbeLine("Backstop: the timer$at.", change = true)
    }
}
