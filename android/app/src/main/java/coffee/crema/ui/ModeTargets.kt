package coffee.crema.ui

import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import coffee.crema.core.CremaBridge
import coffee.crema.core.MachineState
import coffee.crema.core.MmrRegister
import coffee.crema.core.ModeTargetInputs
import coffee.crema.core.ModeTargets
import coffee.crema.core.celsiusToFahrenheit
import coffee.crema.core.resolveModeTargets
import coffee.crema.core.steamEcoDelayMinutes
import coffee.crema.core.steamEcoTemperatureC
import kotlinx.serialization.json.Json

// Service-mode (steam / hot water / flush) display targets — the values the
// Brew mode chips and the mode timers show. The resolution (machine
// ShotSettings/MMR value → the user's Quick-Controls value → legacy de1app
// default, with a partial payload's literal 0 treated as missing) lives in
// the core — `de1_domain::resolve_mode_targets`, review #41: this file and
// the web BrewDashboard's derivation had drifted. One shared call for the
// tablet BrewScreen and the phone PhoneBrewScreen.

/** Wire codec for the resolver FFI round-trip. */
private val modeJson = Json { ignoreUnknownKeys = true }

/** The legacy de1app defaults, should the bridge ever reject (never in
 *  practice) — matches the core's own fallback tier. */
private val MODE_TARGET_FALLBACK = ModeTargets(
    steamTempC = 148f, steamTimeoutS = 90f,
    hotWaterTempC = 92f, hotWaterTimeoutS = 60f,
    flushTempC = 95f, flushTimeS = 4f,
)

/** Resolve the service-mode targets from the UI snapshot via the core.
 *  The FlushTemp MMR word crosses raw (deci-°C) — the ÷10 lives core-side. */
fun modeTargets(ui: MainUiState): ModeTargets {
    val ss = ui.de1ShotSettings
    val inputs = ModeTargetInputs(
        machineSteamTempC = ss?.steam_temp,
        machineSteamTimeoutS = ss?.steam_timeout,
        machineHotWaterTempC = ss?.hot_water_temp,
        machineHotWaterTimeoutS = ss?.hot_water_timeout,
        machineFlushTempDeciC = ui.de1MachineInfo[MmrRegister.FlushTemp]?.toFloat(),
        qcSteamTempC = ui.qcSteamTempC,
        qcSteamTimeS = ui.qcSteamTimeS,
        qcHotWaterTempC = ui.qcHotWaterTempC,
        hotWater = ui.hotWaterTarget,
        qcFlushTempC = ui.qcFlushTempC,
        qcFlushTimeS = ui.qcFlushTimeS,
    )
    return runCatching {
        modeJson.decodeFromString(
            ModeTargets.serializer(),
            resolveModeTargets(modeJson.encodeToString(ModeTargetInputs.serializer(), inputs)),
        )
    }.getOrDefault(MODE_TARGET_FALLBACK)
}

/**
 * [modeTargets] memoized against its actual inputs, for composable call
 * sites — the Brew screens recompose on every telemetry tick, and the
 * resolver is an FFI + JSON round-trip that must not ride that hot path.
 */
@Composable
fun rememberModeTargets(ui: MainUiState): ModeTargets {
    val flushDeci = ui.de1MachineInfo[MmrRegister.FlushTemp]
    val targets = remember(
        ui.de1ShotSettings, flushDeci, ui.qcSteamTempC, ui.qcSteamTimeS,
        ui.qcHotWaterTempC, ui.hotWaterTarget, ui.qcFlushTempC, ui.qcFlushTimeS,
    ) { modeTargets(ui) }
    // −5 s stops a steam before the DE1's own timer (#848).
    val stopsAtS = ui.steamMilk.view?.running?.stopsAtS ?: return targets
    return targets.copy(steamTimeoutS = stopsAtS)
}

/**
 * The mode card's fixed hot-water target, from the core's resolved target
 * (never the machine echo, which can carry the 250 ml scale backstop): the ml
 * poured, or time mode's seconds ("no limit" when it pours until stopped).
 */
fun hotWaterCardTarget(target: coffee.crema.core.HotWaterTarget?, volumeUnit: String): Measurement = when {
    target?.mode != coffee.crema.core.HotWaterMode.Time -> convertVolume(target?.volumeMl, volumeUnit)
    target.timeS == null -> Measurement("no limit", "")
    else -> Measurement(kotlin.math.round(target.timeS).toInt().toString(), "s")
}

/** The active service mode's display label, or null when no mode is running. */
fun modeLabel(state: MachineState?): String? = when (state) {
    MachineState.Steam -> "Steaming"
    MachineState.HotWater -> "Hot water"
    MachineState.HotWaterRinse -> "Flushing"
    else -> null
}

/** The running mode's target ceiling, seconds — the timeout the firmware
 *  enforces (the cap, not the typical session length); null when idle. */
fun modeTargetSeconds(state: MachineState?, t: ModeTargets, hotWater: coffee.crema.core.HotWaterTarget? = null): Float? = when (state) {
    MachineState.Steam -> t.steamTimeoutS
    // Time mode's seconds; a volume or ratio pour has no time target (the 60 s
    // backstop isn't the dose).
    MachineState.HotWater -> hotWater?.let(::hotWaterTargetSeconds) ?: t.hotWaterTimeoutS
    MachineState.HotWaterRinse -> t.flushTimeS
    else -> null
}

/** Live `elapsed / total s` counter for an active mode's chip sub-label. */
fun modeRunningSub(elapsedMs: Long, targetS: Float): String =
    fmt("%.1f / %.0f s", elapsedMs / 1000f, targetS)

/** The service-mode clock at [nowMs] (`elapsedRealtime`) for a mode that
 *  began at [startedAtMs]. Steam is the core's count of flowing steam
 *  (`CremaBridge.steamSteamingElapsedMs`, #655): it holds at 0 through the
 *  warm-up and holds through the puff. Hot water and flush keep the wall
 *  clock. Same rule as the web BrewDashboard's `modeElapsedSec`. */
fun modeClockMs(state: MachineState?, startedAtMs: Long, nowMs: Long, bridge: CremaBridge): Long =
    if (state == MachineState.Steam) {
        runCatching { bridge.steamSteamingElapsedMs(nowMs.toULong()) }.getOrNull()?.toLong() ?: 0L
    } else {
        (nowMs - startedAtMs).coerceAtLeast(0L)
    }

/** The "Steam eco" setting's sub-text: what eco mode does, with the core's
 *  delay and idle temperature in the user's unit. Same text as the web's
 *  `steamEcoSub`. */
fun steamEcoSub(tempUnit: String): String =
    "After ${steamEcoDelayMinutes()} minutes without steaming, the steam heater idles at " +
        "${formatTempCompact(steamEcoTemperatureC(), tempUnit)} to save power. Steaming or using Crema " +
        "brings it back to your steam temperature."

/** Compact whole-degree temperature for the dense mode chips, e.g. "148 °C". */
fun formatTempCompact(celsius: Float, unit: String): String =
    if (unit == "F") fmt("%.0f °F", celsiusToFahrenheit(celsius))
    else fmt("%.0f °C", celsius)
