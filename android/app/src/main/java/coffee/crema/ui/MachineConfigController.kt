package coffee.crema.ui

import coffee.crema.core.CommonSettings
import coffee.crema.core.CremaBridge
import coffee.crema.core.HotWaterTarget
import coffee.crema.core.MmrReg
import coffee.crema.core.SteamHotWaterTargets
import coffee.crema.core.WeightUnit
import coffee.crema.core.brewTempRange
import coffee.crema.core.preinfusionDial
import coffee.crema.machine.MachineCommand
import coffee.crema.machine.QcField
import coffee.crema.settings.Setting
import coffee.crema.settings.hotWaterDose
import kotlin.math.roundToInt
import kotlinx.serialization.builtins.nullable
import kotlinx.serialization.builtins.serializer
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject

/**
 * The machine's configuration on the device that owns it (MainViewModel
 * breakup step 9c): what a config command does here ([showConfig],
 * [commitConfig]; [MainViewModel]'s machine actions forward to them for this
 * device's own UI and a remote's relayed commands alike), the settings the
 * core follows ([pushCoreInputs]), the steam / hot-water packet and its target,
 * and the machine and session setters that reach the core. A remote refuses
 * those setters ([refusesOwnEdit]). Machine state and the shot path are
 * [MachineSessionController]'s; hub / remote config is [RemoteConfigController]'s.
 *
 * Holds no state of its own and registers no core-event handlers. Building it
 * only stores these values: it is built before the controllers its callbacks
 * reach, which run only when invoked.
 */
internal class MachineConfigController(
    private val lane: CoreLane,
    private val bridge: CremaBridge,
    private val json: Json,
    private val uiState: () -> MainUiState,
    private val updateUi: ((MainUiState) -> MainUiState) -> Unit,
    private val effectiveState: () -> MainUiState,
    private val appendLog: (String) -> Unit,
    /** Whether [setting] is refused here (a remote), saying so. */
    private val refusesOwnEdit: (setting: Setting) -> Boolean,
    private val persistPrefs: () -> Unit,
    /** Push the config snapshot to mirrors. */
    private val pushConfig: () -> Unit,
    private val profileJson: (String) -> String?,
    private val persistLibrary: () -> Unit,
    /** A bag was selected (its id, the bag selected before it, and whether a
     *  peer picked it): resolve the profile, grinder and grind it brings (#488,
     *  review F6); a peer's pick returns the selection to send back. */
    private val onBagSelected: (String, String?, Boolean) -> coffee.crema.core.BagSelection?,
    /** A grinder was selected: Brew's grind takes the pick order (#488). */
    private val onGrinderSelected: (String?) -> Unit = {},
    /** Push the stop targets from a state, the desired profile after a delay in ms. */
    private val pushStopTargets: (state: MainUiState) -> Unit,
    private val refreshStopTargetProjection: () -> Unit,
    /** Latch the start settings in the core, from this device's own state. */
    private val pushStartSettings: () -> Unit,
    /** The idle-sleep timer's "Sleep after", in minutes. */
    private val configureIdleSleep: (Int) -> Unit,
    /** Hand the core the schedule ([PresenceController.pushSchedule]). */
    private val pushSchedule: () -> Unit = {},
    /** A paired remote's all-fields dial onto this cup, in the core (#662):
     *  each value it carries ([MachineSessionController.adjustCup], #663). */
    private val adjustCup: (coffee.crema.core.CupChanges) -> Unit = {},
    /** Reset this cup in the core ([MachineSessionController.resetCup]). */
    private val resetCup: () -> Unit = {},
    /** Clear one of this cup's values (a remote's ↺). */
    private val clearCupValue: (coffee.crema.core.CupField) -> Unit = {},
    private val editLibraryState: ((MainUiState) -> MainUiState) -> Unit = updateUi,
    /** Whether hot water may follow a shot here (#864): not in a headless
     *  window nobody has opened. */
    private val mayFollowWater: () -> Boolean = { true },
) {
    /** [state]'s settings as the core gets them here. */
    internal fun settingsForCore(state: MainUiState): CommonSettings =
        state.commonSettings().let { if (mayFollowWater()) it else it.copy(waterAfterShot = null) }

    /**
     * Run [edit], the body of a read-only machine or session setter (§7.3),
     * unless this device is a remote: there it changes nothing — no own value,
     * no machine write — and says where to change it.
     */
    private inline fun editOwnSetting(setting: Setting, edit: () -> Unit) {
        if (refusesOwnEdit(setting)) return
        edit()
    }

    // ── Config commands ───────────────────────────────────────────────────────

    /** A bag pick [showConfig] applied, with the bag selected before it. */
    private var bagBefore: Pair<MachineCommand.SetActiveBean, String?>? = null

    /** The visible half of a config command on the device that owns the
     *  config: update the UI state now; [commitConfig] does the rest. A remote
     *  shows its relayed edits in its mirror slice instead ([RemoteConfigController.showPending]). */
    fun showConfig(cmd: MachineCommand.Config) {
        // The bag selected before a pick, for its commit (re-picking it is a no-op, FINAL N7).
        when (cmd) {
            is MachineCommand.SetActiveBean -> editLibraryState { state ->
                bagBefore = cmd to state.activeBeanId
                cmd.applyTo(state)
            }
            is MachineCommand.SetActiveGrinder -> editLibraryState { cmd.applyTo(it) }
            // This cup is the core's (#662): a remote's relayed dial sets only
            // the values that moved, one at a time, and Reset ends the cup.
            is MachineCommand.AdjustCup -> adjustCup(cmd.changes)
            // A remote's ↺ clears that value; with none, Reset ends the cup.
            is MachineCommand.ResetCup -> cmd.field?.let { clearCupValue(it) } ?: resetCup()
            else -> updateUi { cmd.applyTo(it) }
        }
    }

    /** The brew-temperature dial for the profile on screen (the core's range,
     *  anchor and pre-infusion seed); `null` with no active profile. */
    fun brewDial(): BrewDial? {
        val s = effectiveState()
        // On a remote the hub's copy of its custom profile wins over this
        // library's (possibly out-of-date) one.
        val cremaJson = s.mirroredProfileJson?.takeIf { uiState().mirror != null }
            ?: s.activeProfileId?.let { profileJson(it) } ?: s.mirroredProfileJson
        return brewDialOf(cremaJson, json, ::brewTempRange, ::preinfusionDial)
    }

    /** The rest of a config command on the device that owns the config:
     *  persist it, write the machine, push it to mirrors. A peer's bag pick
     *  ([relayed]) returns the core's selection for the peer to show (F6). */
    fun commitConfig(cmd: MachineCommand.Config, relayed: Boolean = false): coffee.crema.core.BagSelection? {
        var picked: coffee.crema.core.BagSelection? = null
        when (cmd) {
            is MachineCommand.SetActiveProfile -> {
                persistPrefs()
                pushStopTargets(effectiveState()) // new profile's recipe yield/volume become the stop targets
            }
            is MachineCommand.SetActiveBean -> {
                persistLibrary()
                pushConfig() // bean activation persists via the library, not prefs
                // The one selection change (linked profile, starred grinder, its
                // grind; review F6). Only user acts reach this — boot/library
                // restore writes activeBeanId directly — so firing here matches
                // the "explicit activation only" rule.
                // Unknown (no showConfig for it): resolved as a new pick.
                val before = bagBefore?.takeIf { it.first === cmd }?.second
                bagBefore = null
                if (cmd.id != null) picked = onBagSelected(cmd.id, before, relayed)
            }
            is MachineCommand.SetActiveGrinder -> {
                onGrinderSelected(cmd.id) // persists the pointer; Brew's grind takes the pick order
                pushConfig()
            }
            is MachineCommand.SetStopOnWeight -> {
                runCatching { bridge.setStopOnWeight(cmd.on) }.onFailure {
                    appendLog("Set stop-on-weight failed: ${it.message}")
                }
                persistPrefs()
            }
            is MachineCommand.SetAutoTare -> {
                runCatching { bridge.setAutoTare(cmd.on) }.onFailure {
                    appendLog("Set auto-tare failed: ${it.message}")
                }
                persistPrefs()
            }
            is MachineCommand.SetQc -> {
                persistPrefs()
                when (cmd.field) {
                    // The user's steam time wins over one set from milk weight,
                    // even an equal one: it goes as theirs, not in the targets
                    // (#847, #1095).
                    QcField.STEAM_TIME -> lane.route("Set steam time") { bridge.setSteamTime(cmd.value) }
                    // One read-modify-write packet carries these and the dose.
                    QcField.STEAM_TEMP, QcField.HOT_WATER_TEMP -> applySteamHotWater()
                    QcField.HOT_WATER_VOLUME -> {
                        // A bare volume edit (no remote sends one since relay v4):
                        // it switched the dose to volume mode (`applyTo`).
                        appendLog("Hot-water volume ${cmd.value.toInt()} ml: switched to volume mode")
                        applySteamHotWater()
                    }
                    QcField.STEAM_FLOW -> lane.route("Set steam flow") { bridge.setSteamFlow(cmd.value) }
                    QcField.FLUSH_TIME -> lane.route("Set flush time") { bridge.setFlushTimeout((cmd.value * 1000f).toUInt()) }
                    QcField.FLUSH_TEMP -> lane.route("Set flush temp") { bridge.setFlushTemp(cmd.value) }
                }
            }
            // Grind never reaches the machine: it's recorded onto the next shot.
            is MachineCommand.SetGrind -> persistPrefs()
            // Mirrors get the cup from the core's `CupChanged`, once it's read
            // again (#751): a push here read the cup before the lane applied
            // the edit, so the snapshot ahead of the reply carried the old one
            // and a remote's cup hold never engaged (#915).
            is MachineCommand.AdjustCup -> {
                // The new yield override becomes the live stop-at-weight target
                // now; the core uploads the dialled profile once the dial rests.
                pushStopTargets(effectiveState())
            }
            is MachineCommand.ResetCup -> {
                pushStopTargets(effectiveState()) // drop the per-shot override; the profile recipe target takes over
            }
        }
        return picked
    }

    /**
     * The core inputs that follow settings, from [state] (spec §7.4): the
     * stop-on-weight, auto-tare, max-duration and volume-stop flags, the stop
     * targets, the idle-sleep timer and the weight unit (the scale LCD and
     * set-grams writes follow it). Called with [effectiveState]: after
     * each applied snapshot on a remote, at the end of every own-state writer
     * (the VM's `loadPrefs`, `applyRestoredSettings`, `resetPreferences`,
     * `eraseAll`) in every role, and on leaving the remote role.
     */
    fun pushCoreInputs(state: MainUiState) {
        // Every settings-driven core input in one call (auto-tare,
        // stop-on-weight, volume stop, max shot, weight unit, low-water
        // threshold, and the start settings: pre-flush, require-scale,
        // steam purge) — the core's apply_common_settings, on both shells.
        runCatching { bridge.applyCommonSettings(json.encodeToString(CommonSettings.serializer(), settingsForCore(state))) }
            .onFailure { appendLog("Apply settings to the core failed: ${it.message}") }
        // The steam / hot-water packet's targets and the hot-water dose: a
        // restore, reset or erase that changes the dose must not leave the old
        // packet for the group-head button.
        applySteamHotWater(state)
        pushStopTargets(state)
        configureIdleSleep(state.idleSleepMin)
        pushSchedule()
        pushScaleButtons(state)
        pushSteamFromMilk(state)
        // The saved mains pin (#651): before any telemetry, so volume never
        // integrates on the host clock while a pin is set.
        runCatching { bridge.setLineFrequencyOverride(state.lineFreqOverride) }
            .onFailure { appendLog("Set line frequency failed: ${it.message}") }
    }

    /** The scale-button map (`CommonSettings.scaleButtons`) to the core,
     *  which dispatches presses from it; kept across a core reset. Runs
     *  with [pushCoreInputs] and on every edit. */
    fun pushScaleButtons(state: MainUiState) {
        runCatching { bridge.setScaleButtons(scaleButtonsJson(state.scaleButtons)) }
            .onFailure { appendLog("Set scale buttons failed: ${it.message}") }
    }

    /** "Shot timer on the scale" (#1513) to the core, on an edit;
     *  [pushCoreInputs] carries it with the shared settings. */
    fun pushScaleTimerModes(state: MainUiState) {
        val modes = kotlinx.serialization.builtins.ListSerializer(coffee.crema.core.ScaleTimerMode.serializer())
        runCatching { bridge.setScaleTimerModes(json.encodeToString(modes, state.scaleTimerModes)) }
            .onFailure { appendLog("Set the scale's shot timer failed: ${it.message}") }
    }

    /** "Turn the scale off when the DE1 sleeps" to the core, on an edit;
     *  [pushCoreInputs] carries it with the shared settings. */
    fun pushScaleOffOnSleep(role: coffee.crema.core.ScaleRole, on: Boolean) {
        runCatching { bridge.setScaleOffOnSleep(role.string, on) }
            .onFailure { appendLog("Set scale off with the DE1 failed: ${it.message}") }
    }

    /** "Steam from milk weight" and "Learn from my stops" (#848) to the core. A
     *  remote's own core sets no steam time and learns nothing: the hub does.
     *  Runs with [pushCoreInputs] and on every edit. */
    fun pushSteamFromMilk(state: MainUiState) = lane.route("Steam from milk weight") {
        bridge.setSteamLearnFromStops(state.mirror == null && state.steamLearnFromStops)
        bridge.setSteamFromMilk(state.mirror == null && state.steamFromMilk)
    }

    // ── Quick-Controls steam / hot-water ──────────────────────────────────────

    /** Push the steam / hot-water targets and the hot-water dose to the core —
     *  the one push for the combined cuuid_0B packet (spec §4), from [state]'s
     *  settings: the core keeps the packet in step (the volume and timeout
     *  from the dose, the group target the effective profile's). Every writer
     *  of these settings ends here: a Quick Controls edit, a relayed one, and
     *  the whole-bundle writes through [pushCoreInputs]. */
    private fun applySteamHotWater(state: MainUiState = uiState()) {
        val ui = state
        val targets = SteamHotWaterTargets(
            steamTempC = ui.qcSteamTempC,
            steamTimeoutS = ui.qcSteamTimeS,
            hotWaterTempC = ui.qcHotWaterTempC,
            hotWater = ui.hotWaterDose(),
        )
        lane.route("Set steam/hot-water", then = ::refreshHotWaterTarget) {
            bridge.setSteamHotwaterTargets(json.encodeToString(SteamHotWaterTargets.serializer(), targets))
        }
    }

    /** Re-read the core's hot-water target after an input change of this
     *  device's own: with nothing connected no output carries its
     *  `HotWaterTarget` event. A remote shows nothing of its own core's. */
    fun refreshHotWaterTarget() {
        if (uiState().mirror != null) return
        val raw = runCatching { bridge.hotWaterTargetJson() }.getOrNull() ?: return
        val target = runCatching {
            json.decodeFromString(HotWaterTarget.serializer().nullable, raw)
        }.getOrNull()
        setHotWaterTarget(target)
    }

    /** Show [target]; a hub tells its remotes when it changed (they show the
     *  hub's own number, from the snapshot). */
    fun setHotWaterTarget(target: HotWaterTarget?) {
        if (uiState().hotWaterTarget == target) return
        updateUi { it.copy(hotWaterTarget = target) }
        pushConfig()
    }

    /** [setHotWaterDose] on the device holding the machine: store, push, show. */
    fun applyHotWaterDose(dose: coffee.crema.core.HotWaterDose) {
        updateUi { it.withHotWaterDose(dose) }
        persistPrefs() // pushes the hub's snapshot too
        applySteamHotWater()
    }

    // ── Machine and session setters ───────────────────────────────────────────

    /**
     * Set the mains heater voltage. The core @Throws unless [volts] is 120 or
     * 230, so callers (the Settings segmented control behind a confirm) must
     * only pass those — guarded here too so an out-of-range value is a no-op.
     */
    fun setHeaterVoltage(volts: Int) {
        editOwnSetting(Setting.HEATER_VOLTAGE) {
            if (volts != 120 && volts != 230) {
                appendLog("Heater voltage $volts ignored (only 120 / 230 allowed)")
                return
            }
            lane.route("Set heater voltage", asked = Asked("the heater voltage", onlyHere = true)) { bridge.setHeaterVoltage(volts.toUByte()) }
            lane.route("Read heater voltage") { bridge.readMmr(MmrReg.HEATER_VOLTAGE) }
        }
    }

    /**
     * Override the AC mains frequency. The core @Throws unless [hz] is 0.0
     * (auto-detect), 50.0, or 60.0 — guarded here so a bad value is a no-op.
     * Returns Unit (no BLE write); the resolved value is re-read into
     * [MainUiState.lineFreqHz].
     */
    fun setLineFrequency(hz: Float) {
        editOwnSetting(Setting.LINE_FREQUENCY) {
            if (hz != 0.0f && hz != 50.0f && hz != 60.0f) {
                appendLog("Line frequency $hz ignored (only 0 / 50 / 60 allowed)")
                return
            }
            runCatching { bridge.setLineFrequencyOverride(hz) }.onFailure {
                appendLog("Set line frequency failed: ${it.message}")
                return
            }
            val resolved = runCatching { bridge.lineFrequencyHz() }.getOrNull() ?: hz
            updateUi { it.copy(de1Device = it.de1Device.copy(lineFreqHz = resolved), lineFreqOverride = hz) }
            persistPrefs() // a pin survives a relaunch (#651)
            pushConfig() // remotes show the hub's line frequency (§6.1)
        }
    }

    // ── Temperature and pressure calibration (#631) ────────────────────────

    /** Settings › Calibration opened: read the in-use and factory
     *  temperature and pressure calibration on opening, on both shells. Not on a
     *  remote, whose rows show "Change on <hub>". */
    fun readCalibrations() {
        if (uiState().mirror != null) return
        for (sensor in listOf(coffee.crema.core.CalSensor.TEMPERATURE, coffee.crema.core.CalSensor.PRESSURE)) {
            lane.route("Read calibration") { bridge.readCalibration(sensor) }
            lane.route("Read factory calibration") { bridge.readFactoryCalibration(sensor) }
        }
    }

    /**
     * Apply a calibration: the DE1 reported [reported] while the measured
     * value was [measured], both canonical (°C / bar). The core's guard
     * decides (Sleep or Idle heard on this link, no request outstanding, in
     * band); a refusal comes back as the core's sentence and nothing is
     * written. Otherwise the write goes out and the in-use value is re-read.
     * Null when it went out.
     */
    fun writeCalibration(target: coffee.crema.core.CalTarget, reported: Float, measured: Float): String? {
        if (refusesOwnEdit(calibrationSetting(target))) return "Change on ${uiState().remoteHubLabel()}"
        val sensor = calSensor(target)
        val raw = runCatching { bridge.writeCalibration(sensor, reported, measured) }.getOrElse {
            appendLog("Write calibration failed: ${it.message}")
            return "The calibration request failed."
        }
        val out = runCatching { json.decodeFromString(coffee.crema.core.CoreOutput.serializer(), raw) }.getOrNull()
        val refused = out?.events?.firstNotNullOfOrNull { (it as? coffee.crema.core.Event.CalibrationRefused)?.content?.reason }
        if (refused != null) return calibrationRefusalMessage(refused)
        lane.deliver(raw, asked = Asked("the calibration", onlyHere = true))
        lane.route("Read calibration") { bridge.readCalibration(sensor) }
        return null
    }

    /** Re-read the auto-detector's current resolved line frequency so the AC-
     *  frequency hint can show "Currently locked at X Hz" live while on Auto. */
    fun refreshLineFrequency() {
        val resolved = runCatching { bridge.lineFrequencyHz() }.getOrNull()
        updateUi { it.copy(de1Device = it.de1Device.copy(lineFreqHz = resolved)) }
    }

    /**
     * Set the maximum shot duration, seconds (null = clear the cap). Returns
     * Unit (a sans-IO core setting); no event echo.
     */
    fun setMaxShotDuration(seconds: Float?) {
        editOwnSetting(Setting.MAX_SHOT_DURATION) {
            runCatching { bridge.setMaxShotDuration(seconds) }.onFailure {
                appendLog("Set max shot duration failed: ${it.message}")
            }
            if (seconds != null) {
                updateUi { it.copy(machineSettings = it.machineSettings.copy(maxShotDurationS = seconds)) }
                persistPrefs() // also pushes the hub's snapshot (§6.1)
            }
            refreshStopTargetProjection()
        }
    }

    /**
     * Weight readout unit (`"g" | "oz"`). Persisted display pref. The core
     * gets it too, and a connected scale's display switches now rather than
     * on the next Idle entry or reconnect (as on web).
     */
    fun setWeightUnit(unit: String) {
        updateUi { it.copy(deviceSettings = it.deviceSettings.copy(weightUnit = unit)) }
        persistPrefs()
        val wire = coreWeightUnit(unit)
        runCatching { bridge.setWeightUnitPref(wire) }.onFailure {
            appendLog("Set weight unit failed: ${it.message}")
            return
        }
        // Each call is capability-gated and fails for a scale without it (or
        // no scale): a no-op is intended.
        runCatching { bridge.enableScaleLcd(wire) }.onSuccess(lane::deliver)
        if (wire == WeightUnit.Grams.string) {
            runCatching { bridge.setScaleUnitGrams() }.onSuccess(lane::deliver)
        }
    }

    /** Low-water warning threshold, canonical ml (0 = off) — #33 follow-up.
     *  Persisted; re-arms the once-per-dip warning so a raised threshold can
     *  fire on the very next level report. */
    fun setWaterWarnMl(ml: Float) {
        updateUi { it.copy(machineSettings = it.machineSettings.copy(waterWarnMl = ml)) }
        persistPrefs()
        // The core's monitor re-arms on a threshold change.
        lane.post { runCatching { bridge.setWaterWarnMl(ml) } }
    }

    /** The machine's own refill threshold, raw sensor mm (geota/crema#47).
     *  Persisted AND pushed straight through, so the DE1 stops (or starts)
     *  demanding water at the new level without waiting for a reconnect. */
    fun setWaterRefillPointMm(mm: Float) {
        editOwnSetting(Setting.WATER_REFILL_POINT) {
            val clamped = mm.coerceIn(REFILL_POINT_MIN_MM, REFILL_POINT_MAX_MM)
            updateUi { it.copy(machineSettings = it.machineSettings.copy(waterRefillPointMm = clamped)) }
            persistPrefs()
            lane.route("Set refill point") { bridge.setRefillThreshold(clamped) }
        }
    }

    /** Fan-on temperature threshold, °C (0..=60). Persisted + written to the
     *  machine immediately; re-seeded on every connect. */
    fun setFanThreshold(tempC: Float) {
        editOwnSetting(Setting.FAN_THRESHOLD) {
            updateUi { it.copy(machineSettings = it.machineSettings.copy(fanThresholdC = tempC)) }
            persistPrefs()
            lane.route("Set fan threshold") {
                bridge.setFanThreshold(tempC.roundToInt().coerceIn(0, 60).toUByte())
            }
        }
    }

    /** Opt-in "require scale to start" block (geota/crema#29). Persisted. */
    fun setRequireScale(on: Boolean) {
        editOwnSetting(Setting.REQUIRE_SCALE) {
            updateUi { it.copy(machineSettings = it.machineSettings.copy(requireScale = on)) }
            persistPrefs()
            pushStartSettings()
        }
    }

    /** DE1 firmware two-tap steam stop. Persisted + written to the machine
     *  immediately; re-seeded on every connect. */
    fun setSteamTwoTap(enabled: Boolean) {
        editOwnSetting(Setting.STEAM_TWO_TAP) {
            updateUi { it.copy(machineSettings = it.machineSettings.copy(steamTwoTap = enabled)) }
            persistPrefs()
            lane.route("Set steam two-tap stop") {
                bridge.setSteamTwoTapStop(if (enabled) 1u else 0u)
            }
        }
    }

    /** The pre-shot flush preference: persisted, and latched in the core,
     *  which runs the start (F16). */
    fun setPreFlush(enabled: Boolean) {
        editOwnSetting(Setting.PRE_FLUSH) {
            updateUi { it.copy(machineSettings = it.machineSettings.copy(preFlush = enabled)) }
            persistPrefs()
            pushStartSettings()
        }
    }

    /** The post-steam purge preference: persisted, and latched in the core,
     *  which runs the purge (F16). */
    fun setSteamPurge(enabled: Boolean) {
        editOwnSetting(Setting.STEAM_PURGE) {
            updateUi { it.copy(machineSettings = it.machineSettings.copy(steamPurge = enabled)) }
            persistPrefs()
            pushStartSettings()
        }
    }
}

/** The core's wire spelling (`"grams" | "ounces"`) of the `"g" | "oz"` weight-unit pref. */
private fun coreWeightUnit(pref: String): String =
    if (pref == "oz") WeightUnit.Ounces.string else WeightUnit.Grams.string

private fun calSensor(target: coffee.crema.core.CalTarget): coffee.crema.core.CalSensor = when (target) {
    coffee.crema.core.CalTarget.Temperature -> coffee.crema.core.CalSensor.TEMPERATURE
    coffee.crema.core.CalTarget.Pressure -> coffee.crema.core.CalSensor.PRESSURE
    coffee.crema.core.CalTarget.Flow -> coffee.crema.core.CalSensor.FLOW
}

private fun calibrationSetting(target: coffee.crema.core.CalTarget): Setting =
    if (target == coffee.crema.core.CalTarget.Pressure) Setting.PRESSURE_CALIBRATION else Setting.TEMP_CALIBRATION

/** The app's core JSON: it knows the core's kind-tagged enums. */
private val calibrationJson get() = coreJson

/** A calibration refusal's sentence, the core's (`calibration_refusal_message`),
 *  the same words on both shells. The refusal goes back as the core tags it
 *  (`kind` / `details`). */
internal fun calibrationRefusalMessage(
    reason: coffee.crema.core.CalibrationRefusal,
    core: (String) -> String = { coffee.crema.core.calibrationRefusalMessageJson(it) },
): String = runCatching {
    val tagged = calibrationJson.encodeToJsonElement(coffee.crema.core.CalibrationRefusal.serializer(), reason).jsonObject
    val asCore = kotlinx.serialization.json.JsonObject(tagged.mapKeys { (k, _) -> if (k == "type") "kind" else k })
    val input = kotlinx.serialization.json.buildJsonObject { put("reason", asCore) }
    calibrationJson.decodeFromString(String.serializer(), core(input.toString()))
}.getOrDefault("The calibration request was refused.")

/** A calibration row's confirm word, reset flag and band, the core's (#631). */
internal fun calibrationRowText(target: coffee.crema.core.CalTarget): coffee.crema.core.CalibrationRowText =
    calibrationJson.decodeFromString(
        coffee.crema.core.CalibrationRowText.serializer(),
        coffee.crema.core.calibrationRowTextJson(
            calibrationJson.encodeToString(coffee.crema.core.CalibrationRowInput.serializer(), coffee.crema.core.CalibrationRowInput(target)),
        ),
    )
