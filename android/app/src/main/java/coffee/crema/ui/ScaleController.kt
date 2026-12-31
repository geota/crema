package coffee.crema.ui

import coffee.crema.machine.toRelay
import coffee.crema.ble.ScaleBleManager
import coffee.crema.core.CremaBridge
import coffee.crema.core.Event
import coffee.crema.core.ScaleCapabilities
import coffee.crema.core.ScaleRole
import coffee.crema.settings.Setting
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.async
import kotlinx.coroutines.launch
import kotlinx.serialization.json.Json

/**
 * The scale session as the UI sees it (MainViewModel breakup step 4): the
 * readings and echoed settings, the capability refresh, the scale settings
 * and the beep / timer / peak / tare verbs, and the once-per-connection
 * low-battery warning. [ConnectionController] keeps the link lifecycle.
 *
 * Registers its core-event handlers on [lane] as it is built.
 */
internal class ScaleController(
    private val lane: CoreLane,
    private val json: Json,
    private val bridge: CremaBridge,
    private val scope: CoroutineScope,
    private val uiState: () -> MainUiState,
    private val updateUi: ((MainUiState) -> MainUiState) -> Unit,
    private val updateLive: ((LiveTelemetry) -> LiveTelemetry) -> Unit,
    private val appendLog: (String) -> Unit,
    private val notify: (String) -> Unit,
    /** The VM's remote check for a read-only setter (§7.3): true = refused, said so. */
    private val refusesOwnEdit: (Setting) -> Boolean,
    /** The scale left: re-project the stop targets (stop-at-weight is off). */
    private val refreshStopTargets: () -> Unit,
    /** Tear the scale link down for the reconnect supervisor. */
    private val presumeDead: suspend (String) -> Unit,
    /** The dose scale's twin of [presumeDead]. */
    private val presumeDoseDead: suspend (String) -> Unit = {},
    /** The dose scale said its firmware, which says what settings it has. */
    private val refreshDoseCapabilities: () -> Unit = {},
    /** A press put the DE1 to sleep: not idleness, so no screensaver (as the
     *  power button marks it). */
    private val markAppSleepRequest: () -> Unit = {},
    /** After each cup-scale reading: Brew's weight chip asks the core again
     *  (the cup coming off ends the shot's result, #665). */
    private val onCupReading: () -> Unit = {},
    /** The hub tells its remotes what a press did (a relay `event` frame);
     *  a no-op off the hub. */
    private val broadcastEvent: (String) -> Unit = {},
    /** Save the prefs (the "Set up" nudge is remembered per device). */
    private val persistPrefs: () -> Unit = {},
    /** Whether the scale in a role has a live link now. */
    private val scaleReady: (coffee.crema.core.ScaleRole) -> Boolean = { true },
) {
    /** Whether the low-battery snackbar fired for the current scale
     *  connection (issue #29) — reset in [clearScaleSessionUi] so the next
     *  session warns again, but one connection never nags twice. Lane-owned:
     *  written only on the core lane. */
    private var scaleLowBatteryWarned = false

    /** A scale-button press is being reported: its `ScaleButtonPressed`
     *  arrived and its `ScaleButtonAction` hasn't. The pill speaks for it, so
     *  a refused tare's snackbar is held back. Lane-owned. */
    private var buttonPressInFlight = false

    /** The pill's and the press's numbers (newest wins). Lane-owned. */
    private var pillSeq = 0L
    private var pressSeq = 0L

    init {
        // The dose scale's live weight (#665), for its Devices card and the role sheet.
        lane.on<Event.DoseScaleReading> { event ->
            updateLive { it.copy(doseScaleWeightG = event.content.weight, doseScaleNetG = event.content.net, doseScaleFlowGPerS = event.content.flow) }
            // Its battery for the Devices card (#665 a4): only on a change.
            val battery = event.content.battery?.toInt()
            if (uiState().doseScale.battery != battery) updateUi { it.copy(scales = it.scales.copy(doseScale = it.doseScale.copy(battery = battery))) }
            val said = uiState().doseScale.settings.let {
                it.copy(
                    volume = event.content.device_volume?.toInt() ?: it.volume,
                    standbyMinutes = event.content.device_standby?.toInt() ?: it.standbyMinutes,
                )
            }
            if (uiState().doseScale.settings != said) {
                updateDoseSettings { it.copy(volume = said.volume, standbyMinutes = said.standbyMinutes) }
            }
        }
        lane.on<Event.ScaleReading> { event ->
            val r = event.content
            updateLive { it.copy(
                scaleWeightG = r.weight,
                scaleNetG = r.net,
                // Native per-packet flow when the scale reports one (Bookoo),
                // else the core's derived estimate (FlowEstimator) — web
                // parity (`device_flow ?? flow`). Binding only device_flow
                // left every non-Bookoo scale (Half Decent, Acaia, …)
                // showing "— g/s" forever (issue #24).
                scaleFlowGPerS = r.device_flow ?: r.flow,
                scaleTimerMs = r.device_timer?.toLong(),
            ) }
            onCupReading()
            // The Bookoo echoes its live settings in every weight
            // notification. Project them into the config controls so they
            // show the scale's real current state — `device_*` is null for
            // scales that do not report a setting, in which case the
            // control keeps its last value. The battery doesn't: the core
            // keeps it between reports, and null is a scale on USB power.
            updateUi { it.copy(
                scales = it.scales.copy(
                    scaleVolume = r.device_volume?.toInt() ?: it.scaleVolume,
                    scaleStandbyMinutes = r.device_standby?.toInt()
                        ?: it.scaleStandbyMinutes,
                    cupScale = it.cupScale.copy(batteryPercent = r.device_battery?.toInt()),
                    scaleFlowSmoothing = r.device_flow_smoothing
                        ?: it.scaleFlowSmoothing,
                    scaleAutoStop = r.device_auto_stop?.toInt()
                        ?: it.scaleAutoStop,
                    scaleEchoed = it.scaleEchoed.withEchoes(
                        r.device_volume != null, r.device_standby != null, r.device_flow_smoothing != null, r.device_auto_stop != null,
                    ),
                ),
            ) }
            // Weight is high-rate; do not flood the log with every reading.
            // Low-battery warning (issue #29): one snackbar per connection
            // the first time the battery reads at or below the threshold,
            // so it can be charged before it dies mid-shot.
            val batt = uiState().scaleBatteryPercent
            if (batt != null && batt <= SCALE_LOW_BATTERY_PCT && !scaleLowBatteryWarned) {
                scaleLowBatteryWarned = true
                notify("Scale battery low ($batt%) — charge it soon")
            }
        }
        // A tare that arrived mid-pour was dropped by the core rather
        // than obeyed (geota/crema#50). Say so — otherwise the Tare
        // button just looks broken.
        lane.on<Event.TareRefusedMidShot> {
            appendLog("Tare refused — a shot is pouring")
            // A scale button's tare says so in its own pill.
            if (!buttonPressInFlight) notify(TARE_REFUSED)
        }
        // The vessels on the scales (#670): drawn by [vesselReadout].
        lane.on<Event.VesselChanged> { event ->
            updateLive { it.withVessel(event.content.scale, it.vessel(event.content.scale).after(event.content)) }
        }
        lane.on<Event.MeasureChanged> { event ->
            val m = event.content.measure
            updateLive { it.withVessel(m.scale, it.vessel(m.scale).copy(measure = m)) }
        }
        // The same, while hot water pours (#1120).
        lane.on<Event.TareRefusedHotWater> {
            appendLog("Tare refused — hot water is pouring")
            if (!buttonPressInFlight) {
                notify("Tare ignored — hot water is pouring. Taring now would lose the weight poured so far.")
            }
        }
        // What became of a tare, or a reading that stopped moving: the core's line.
        lane.on<Event.ScaleTrail> { event -> appendLog(event.content.line) }
        lane.on<Event.ScaleStale> {
            updateLive { it.copy(scaleWeightG = null) }
            appendLog("Scale stale")
        }
        lane.on<Event.ScaleLinkDead> { event ->
            // The core presumed the scale link dead (silent 5 s past
            // ScaleStale, or three failed writes with no reading between;
            // once per episode). Tear it down for the reconnect supervisor,
            // but only while the link still claims READY — one already
            // reconnecting is left to its ladder.
            updateLive { it.copy(scaleWeightG = null) }
            appendLog("Scale link dead: ${event.content.reason.string}")
            if (uiState().scaleState == ScaleBleManager.State.READY) {
                scope.launch { presumeDead(event.content.reason.string) }
            }
        }
        lane.on<Event.DoseScaleStale> {
            updateLive { it.copy(doseScaleWeightG = null, doseScaleFlowGPerS = null) }
            appendLog("Dose scale stale")
        }
        lane.on<Event.DoseScaleLinkDead> { event ->
            // The dose slot's dead link (as ScaleLinkDead): tear it down so its
            // reconnect supervisor recovers it, only while it still claims READY.
            updateLive { it.copy(doseScaleWeightG = null, doseScaleFlowGPerS = null) }
            appendLog("Dose scale link dead: ${event.content.reason.string}")
            if (uiState().doseScale.link == ScaleBleManager.State.READY) {
                scope.launch { presumeDoseDead(event.content.reason.string) }
            }
        }
        lane.on<Event.ScaleButtonPressed> { event ->
            // Logged like de1app (bluetooth.tcl:2825-2828); the core maps it
            // and reports the outcome in the `ScaleButtonAction` that follows.
            val button = event.content.button.toInt()
            buttonPressInFlight = true
            appendLog("Scale button pressed: $button")
            // A Decent Scale reports its buttons only after its first press:
            // read the capabilities again so the Scale buttons section shows.
            if (uiState().scaleCapabilities != null && uiState().scaleCapabilities?.buttons == null) {
                readScaleCapabilities()?.let { caps -> updateUi { it.copy(scales = it.scales.copy(cupScale = it.cupScale.copy(capabilities = caps))) } }
            }
            // Press-to-find and the rail dot's pulse.
            val press = ScaleButtonPress(button, ++pressSeq)
            updateUi { it.copy(scales = it.scales.copy(cupScale = it.cupScale.copy(buttonPress = press))) }
        }
        lane.on<Event.ScaleButtonAction> { event -> onButtonAction(event.content) }
        // The dose scale's presses: press-to-find in its Buttons rows (#665 a4).
        lane.on<Event.DoseScaleButtonPressed> { event ->
            appendLog("Dose scale button pressed: ${event.content.button}")
            // As the brew scale's: a Decent says so only after its first press.
            if (uiState().doseScale.caps?.buttons == null) refreshDoseCapabilities()
            val press = ScaleButtonPress(event.content.button.toInt(), ++pressSeq)
            updateUi { it.copy(scales = it.scales.copy(doseScale = it.doseScale.copy(lastPress = press))) }
        }
        lane.on<Event.ScaleConfig> { event ->
            val c = event.content
            if (c.role == ScaleRole.Dose) {
                onDoseScaleConfig(c)
                return@on
            }
            // The Bookoo's `ff12` command channel reports its dynamic
            // config: a `03 0c` serial response carries anti_mistouch (plus
            // serial / firmware), a `03 0e` settings response carries
            // active_mode (and an Ultra's offered modes); newer firmware also
            // says how it powers on or its auto-stop per mode. Any one notification fills only one set, so the
            // other fields are null — fold in whatever is present and keep
            // the last value for the rest, the same two-way pattern the
            // weight-stream settings use.
            updateUi { it.copy(
                scales = it.scales.copy(
                    scaleAntiMistouch = c.anti_mistouch ?: it.scaleAntiMistouch,
                    scaleActiveMode = c.active_mode?.toInt() ?: it.scaleActiveMode,
                    scalePowerOn = c.power_on?.toInt() ?: it.scalePowerOn,
                    scaleOfferedModes = c.offered_modes?.map { id -> id.toInt() }?.toSet() ?: it.scaleOfferedModes,
                    scaleAutoStopFor = it.scaleAutoStopFor +
                        c.auto_stop_for.orEmpty().associate { a -> a.target.toInt() to a.mode.toInt() },
                    scaleEchoed = it.scaleEchoed.withEchoes(
                        volume = false, standby = false, smoothing = false, autoStop = c.auto_stop_for != null,
                    ),
                    // The `03 0c` serial response carries firmware + serial;
                    // the `03 0e` settings response leaves both null — fold in
                    // whatever is present and keep the last value otherwise.
                    cupScale = it.cupScale.copy(firmware = c.firmware ?: it.scaleFirmware, serial = c.serial ?: it.scaleSerial),
                ),
            ) }
            // Some capabilities (a Bookoo's auto-stop, power-off and
            // keep-awake) depend on the firmware just reported: read them
            // again. The heartbeat loop picks up a new cadence on its own.
            if (c.firmware != null && uiState().scaleCapabilities != null) {
                readScaleCapabilities()?.let { caps -> updateUi { it.copy(scales = it.scales.copy(cupScale = it.cupScale.copy(capabilities = caps))) } }
            }
            when {
                c.anti_mistouch != null ->
                    appendLog(
                        "Scale config: anti-mistouch=${c.anti_mistouch}" +
                            (c.serial?.let { ", serial=$it" } ?: "") +
                            (c.firmware?.let { ", fw=$it" } ?: ""),
                    )
                c.active_mode != null ->
                    appendLog(
                        "Scale config: active mode=${c.active_mode}, " +
                            "enabled modes=${c.enabled_modes}",
                    )
                c.power_on != null -> appendLog("Scale config: power on=${c.power_on}")
                c.auto_stop_for != null ->
                    appendLog("Scale config: auto-stop=${c.auto_stop_for.joinToString { a -> "${a.target}:${a.mode}" }}")
            }
        }
    }

    /** What the dose scale said of its own settings, folded in as the brew
     *  scale's are, into its own state. */
    private fun onDoseScaleConfig(c: coffee.crema.core.EventScaleConfigInner) {
        updateDoseSettings {
            it.copy(
                antiMistouch = c.anti_mistouch ?: it.antiMistouch,
                activeMode = c.active_mode?.toInt() ?: it.activeMode,
                powerOn = c.power_on?.toInt() ?: it.powerOn,
                offeredModes = c.offered_modes?.map { id -> id.toInt() }?.toSet() ?: it.offeredModes,
                firmware = c.firmware ?: it.firmware,
            )
        }
        if (c.firmware != null) refreshDoseCapabilities()
        when {
            c.anti_mistouch != null ->
                appendLog("Dose scale config: anti-mistouch=${c.anti_mistouch}" + (c.firmware?.let { ", fw=$it" } ?: ""))
            c.active_mode != null ->
                appendLog("Dose scale config: active mode=${c.active_mode}, enabled modes=${c.enabled_modes}")
            c.power_on != null -> appendLog("Dose scale config: power on=${c.power_on}")
        }
    }

    private fun updateDoseSettings(change: (DoseScaleSettings) -> DoseScaleSettings) =
        updateUi { it.copy(scales = it.scales.copy(doseScale = it.doseScale.copy(settings = change(it.doseScale.settings)))) }

    /** Show a setting of [role]'s scale as the user just set it: on the brew
     *  scale by [cup], on the dose scale by [dose]. */
    private fun showSetting(role: ScaleRole, cup: (ScalesUi) -> ScalesUi, dose: (DoseScaleSettings) -> DoseScaleSettings) =
        if (role == ScaleRole.Dose) updateDoseSettings(dose) else updateUi { it.copy(scales = cup(it.scales)) }

    /** [role]'s scale's capabilities. */
    private fun capsOf(role: ScaleRole): ScaleCapabilities? =
        if (role == ScaleRole.Dose) uiState().doseScale.caps else uiState().scaleCapabilities

    /** "the scale\u2019s [what]", for a refusal's words. */
    private fun of(role: ScaleRole, what: String): String =
        if (role == ScaleRole.Dose) "the dose scale\u2019s $what" else "the scale\u2019s $what"

    /**
     * What a press did: the activity log, the sleep mark, the chart's mark,
     * the remotes' note and the pill. Only the hub's (or a lone device's)
     * core reports presses; a remote shows the hub's relayed note.
     */
    private fun onButtonAction(a: coffee.crema.core.EventScaleButtonActionInner) {
        buttonPressInFlight = false
        val s = uiState()
        val kind = s.scaleCapabilities?.buttons?.kind
        appendLog(scaleButtonLogLine(a, kind))
        val done = a.outcome == coffee.crema.core.ButtonOutcome.Done
        // A press that put an awake DE1 to sleep is the user's, like the
        // power button: the Sleep report that follows doesn't raise the saver.
        if (a.action == coffee.crema.core.ButtonAction.WakeSleep && done && !s.machineStateName.isAsleep()) {
            markAppSleepRequest()
        }
        // A press that stopped the shot marks the live chart where it landed.
        val stops = a.action == coffee.crema.core.ButtonAction.StartStopShot ||
            a.action == coffee.crema.core.ButtonAction.StopRunning
        if (stops && done && s.shotInProgress) {
            updateLive { it.copy(buttonStopAtMs = it.shotElapsedMs) }
            // …and is the shot's stop reason on the Last shot card, as a
            // leg's `StopTriggered` is (stored as a manual stop + flag).
            updateUi { it.copy(lastStopReason = coffee.crema.core.StopReason.ScaleButton) }
        }
        val feedbackOn = s.showButtonFeedback != false
        // The remotes hear only what changed the machine ("Off: presses still work, quietly").
        if (feedbackOn && tellsRemotes(a)) a.message?.let(broadcastEvent)
        val pill = scaleButtonPill(
            a, s.scaleModel, kind, feedbackOn, s.saverVisible, s.scaleButtonsNudged, pillSeq + 1,
        ) ?: return
        pillSeq = pill.seq
        val nudge = pill.action == ScaleButtonPillAction.SetUp
        updateUi { it.copy(
            scales = it.scales.copy(
                cupScale = it.cupScale.copy(buttonPill = pill),
                scaleButtonsNudged = if (nudge && pill.model != null) it.scaleButtonsNudged + pill.model else it.scaleButtonsNudged,
            ),
        ) }
        if (nudge) persistPrefs()
    }

    /** The pill [seq] went (its time ran out, or it was dismissed). */
    fun dismissScaleButtonPill(seq: Long) {
        updateUi { if (it.scaleButtonPill?.seq == seq) it.copy(scales = it.scales.copy(cupScale = it.cupScale.copy(buttonPill = null))) else it }
    }

    /** Run [edit] unless this device is a remote ([refusesOwnEdit]). */
    private inline fun editOwn(setting: Setting, edit: () -> Unit) {
        if (refusesOwnEdit(setting)) return
        edit()
    }

    /** A scale disconnect closed the session: clear the readings, capabilities,
     *  and identity so the scale card/config UI hides until the next scale.
     *  Wired as [ConnectionController]'s onScaleSessionClosed. */
    fun clearScaleSessionUi() {
        // Losing the scale mid-shot silently kills stop-at-weight — the exact
        // complaint in issue #29 ("shots which did not stop on weight due to
        // the scale being disconnected"). The Brew card keeps the yield row
        // with a "no scale" note, but a card the user isn't looking at is not
        // enough for something that will overrun the cup in their hand.
        if (uiState().shotInProgress && uiState().stopTargets?.weightConfiguredG != null) {
            notify("Scale disconnected — stop-at-weight is off for this shot")
        }
        // Re-arm the once-per-connection low-battery warning (issue #29), on
        // the lane: a reading from the old connection still queued there must
        // not see the reset (cohort review 2026-10-25, Android P2-3).
        lane.post { scaleLowBatteryWarned = false }
        refreshStopTargets()
        updateUi { it.copy(
            scales = it.scales.copy(
                scaleVolume = DEFAULT_SCALE_VOLUME,
                scaleStandbyMinutes = DEFAULT_SCALE_STANDBY_MINUTES,
                scaleFlowSmoothing = false,
                scaleAutoStop = null,
                scaleAutoStopFor = emptyMap(),
                scaleAntiMistouch = false,
                scaleActiveMode = null,
                scalePowerOn = null,
                scaleOfferedModes = null,
                scaleEchoed = emptySet(),
                // Drop the capabilities so the config UI hides until the next
                // scale, and the scale's identity so the card clears for it.
                cupScale = it.cupScale.copy(
                    capabilities = null,
                    batteryPercent = null,
                    name = null,
                    model = null,
                    buttonPress = null,
                    firmware = null,
                    serial = null,
                ),
            ),
        ) }
        clearReading()
    }

    /** The cup scale's link ended: its last reading goes. The core's slot is empty by
     *  then, so no [Event.ScaleStale] follows to clear it. */
    fun clearReading() = updateLive { it.copy(
        scaleWeightG = null,
        scaleFlowGPerS = null,
        scaleTimerMs = null,
    ) }

    /**
     * Read the connected scale's [ScaleCapabilities] from the core and fold
     * them into the UI snapshot. Called by [ScaleBleManager] once the core has
     * identified the scale; the UI gates configuration controls on the result.
     *
     * Capability-driven, never device-driven: the UI never branches on the
     * concrete scale model, only on the capability flags.
     *
     * [advertisedName] is the scale's BLE name the scanner resolved — captured
     * into [MainUiState.scaleName] here so the scale card shows the device's
     * identity immediately, before the core's `0x0a` connect query returns the
     * firmware / serial.
     *
     * Also fires a baseline settings query at connect time: the core emits a
     * `Command.WriteScale` carrying the scale's `0x0f` settings-query command
     * (capability-gated — empty for a weight-only scale), routed through the
     * shared command path so the scale's `03 0e` settings response lands in
     * the capture.
     */
    fun refreshScaleCapabilities(advertisedName: String, model: String? = null) =
        // Bridge read + heartbeat-guard mutation → core lane (review #28).
        lane.post { refreshScaleCapabilitiesOnCoreLane(advertisedName, model) }

    /** The connected scale's capabilities from the core; null when none or
     *  unreadable. Call on the core lane. */
    private fun readScaleCapabilities(): ScaleCapabilities? {
        val capsJson = runCatching { bridge.scaleCapabilities() }.getOrNull()
        return capsJson?.let {
            runCatching {
                json.decodeFromString(ScaleCapabilities.serializer(), it)
            }.getOrNull()
        }
    }

    private fun refreshScaleCapabilitiesOnCoreLane(advertisedName: String, model: String?) {
        val caps = readScaleCapabilities()
        updateUi { it.copy(
            scales = it.scales.copy(cupScale = it.cupScale.copy(capabilities = caps, name = advertisedName, model = model)),
        ) }

        val queryRaw = runCatching { bridge.queryScaleSettings() }.getOrElse {
            appendLog("Query scale settings failed: ${it.message}")
            return
        }
        lane.deliver(queryRaw)
    }

    /**
     * Set the connected scale's beeper volume to [level]. Asks the core for the
     * command bytes, then routes the resulting `Command.WriteScale` through the
     * shared command path — the same path as Tare and the core's auto-tare.
     *
     * The requested level is clamped to the connected scale's
     * `ScaleCapabilities.volume` `[min, max]` bounds; the core clamps again, so
     * an out-of-range value is harmless either way. The core only emits a
     * command for a scale whose capabilities include a settable `volume`, so
     * this is capability-gated end to end. The UI's shown volume is updated
     * optimistically; the live `Event.ScaleReading.device_volume` stream then
     * catches up and confirms the scale's real value.
     */
    fun setScaleVolume(level: Int, role: ScaleRole = ScaleRole.Cup) {
        editOwn(Setting.SCALE_VOLUME) {
            val range = capsOf(role)?.volume
            val clamped = if (range != null) {
                level.coerceIn(range.min.toInt(), range.max.toInt())
            } else {
                level
            }
            showSetting(role, { it.copy(scaleVolume = clamped) }, { it.copy(volume = clamped) })
            val raw = runCatching {
                bridge.setScaleVolumeFor(role.string, clamped.toUByte())
            }.getOrElse {
                appendLog("Set volume failed: ${it.message}")
                return
            }
            lane.deliver(raw, asked = Asked(of(role, "volume"), onlyHere = true))
        }
    }

    /**
     * Set the connected scale's auto-standby timeout to [minutes]. Asks the
     * core for the command bytes, then routes the resulting `Command.WriteScale`
     * through the shared command path — the same path as volume and Tare.
     *
     * The requested value is clamped to the connected scale's
     * `ScaleCapabilities.standby_minutes` `[min, max]` bounds; the core clamps
     * again, so an out-of-range value is harmless. Capability-gated end to end:
     * the core emits a command only for a scale that exposes a configurable
     * auto-standby. The UI's shown value is updated optimistically; the live
     * `Event.ScaleReading.device_standby` stream then catches up.
     */
    fun setScaleStandbyMinutes(minutes: Int, role: ScaleRole = ScaleRole.Cup) {
        editOwn(Setting.SCALE_STANDBY) {
            val range = capsOf(role)?.standby
            val clamped = if (range != null) {
                minutes.coerceIn(range.min.toInt(), range.max.toInt())
            } else {
                minutes
            }
            showSetting(role, { it.copy(scaleStandbyMinutes = clamped) }, { it.copy(standbyMinutes = clamped) })
            val raw = runCatching {
                bridge.setScaleStandbyFor(role.string, clamped.toUByte())
            }.getOrElse {
                appendLog("Set standby failed: ${it.message}")
                return
            }
            lane.deliver(raw, asked = Asked(of(role, "standby time"), onlyHere = true))
        }
    }

    /**
     * Enable or disable the connected scale's flow smoothing. Asks the core for
     * the command bytes, then routes the resulting `Command.WriteScale` through
     * the shared command path. Capability-gated: the core emits a command only
     * for a scale that supports flow smoothing. The UI's shown toggle is
     * updated optimistically; the live `Event.ScaleReading.device_flow_smoothing`
     * stream then catches up and confirms the scale's real state.
     */
    fun setScaleFlowSmoothing(enabled: Boolean) {
        editOwn(Setting.SCALE_FLOW_SMOOTHING) {
            updateUi { it.copy(scales = it.scales.copy(scaleFlowSmoothing = enabled)) }
            val raw = runCatching {
                bridge.setScaleFlowSmoothing(enabled)
            }.getOrElse {
                appendLog("Set flow smoothing failed: ${it.message}")
                return
            }
            lane.deliver(raw, asked = Asked("the scale\u2019s flow smoothing", onlyHere = true))
        }
    }

    /**
     * Enable or disable the connected scale's anti-mistouch. Asks the core for
     * the command bytes, then routes the resulting `Command.WriteScale` through
     * the shared command path. Capability-gated: the core emits a command only
     * for a scale that supports anti-mistouch. The UI's shown toggle is updated
     * optimistically (the value is not read back).
     */
    fun setScaleAntiMistouch(enabled: Boolean, role: ScaleRole = ScaleRole.Cup) {
        editOwn(Setting.SCALE_ANTI_MISTOUCH) {
            showSetting(role, { it.copy(scaleAntiMistouch = enabled) }, { it.copy(antiMistouch = enabled) })
            val raw = runCatching {
                bridge.setScaleAntiMistouchFor(role.string, enabled)
            }.getOrElse {
                appendLog("Set anti-mistouch failed: ${it.message}")
                return
            }
            lane.deliver(raw, asked = Asked(of(role, "anti-mistouch setting"), onlyHere = true))
        }
    }

    /**
     * Switch the connected scale to display mode [modeId]. Asks the core for
     * the command bytes, then routes the result through the shared command
     * path. Switching a mode is one `Command.WriteScale` per mode the scale
     * has; the core emits them in order and [CoreLane.applyOutput]'s
     * `commands.forEach` loop preserves that order, so all of them reach `ScaleBleManager` in
     * sequence. Capability-gated: the core emits commands only for a scale that
     * exposes switchable modes and only for a listed [modeId].
     *
     * The UI's shown active mode is updated optimistically; the live
     * `Event.ScaleConfig.active_mode` stream (the scale's `03 0e` settings
     * response) then catches up and confirms the scale's real mode.
     */
    fun setScaleMode(modeId: Int, role: ScaleRole = ScaleRole.Cup) {
        editOwn(Setting.SCALE_MODE) {
            showSetting(role, { it.copy(scaleActiveMode = modeId) }, { it.copy(activeMode = modeId) })
            val raw = runCatching {
                bridge.setScaleModeFor(role.string, modeId.toUByte())
            }.getOrElse {
                appendLog("Set mode failed: ${it.message}")
                return
            }
            lane.deliver(raw, asked = Asked(of(role, "mode"), onlyHere = true))
        }
    }

    /**
     * Select the connected scale's auto-stop mode ([modeId]: 0 = flow-stop,
     * 1 = cup-removal). Asks the core for the command bytes, then routes the
     * resulting `Command.WriteScale` through the shared command path.
     * Capability-gated end to end: the core emits a command only for a scale
     * that supports an auto-stop-mode setting and only for an in-range
     * [modeId]. The UI's shown selection is updated optimistically; the live
     * `Event.ScaleReading.device_auto_stop` stream then catches up and confirms
     * the scale's real mode.
     */
    fun setScaleAutoStop(modeId: Int) {
        editOwn(Setting.SCALE_AUTO_STOP) {
            updateUi { it.copy(scales = it.scales.copy(scaleAutoStop = modeId)) }
            val raw = runCatching {
                bridge.setScaleAutoStop(modeId.toUByte())
            }.getOrElse {
                appendLog("Set auto-stop failed: ${it.message}")
                return
            }
            lane.deliver(raw, asked = Asked("the scale\u2019s auto-stop setting", onlyHere = true))
        }
    }

    /**
     * Set the auto-stop mode for one of the scale's `auto_stop_targets`
     * ([targetId]). Shown once the core emits a write, since not every
     * firmware says what it is.
     */
    fun setScaleAutoStopFor(targetId: Int, modeId: Int) {
        editOwn(Setting.SCALE_AUTO_STOP) {
            val raw = runCatching {
                bridge.setScaleAutoStopFor(targetId.toUByte(), modeId.toUByte())
            }.getOrElse {
                appendLog("Set auto-stop failed: ${it.message}")
                return
            }
            if (!raw.contains("WriteScale")) return
            updateUi { it.copy(scales = it.scales.copy(scaleAutoStopFor = it.scaleAutoStopFor + (targetId to modeId))) }
            lane.deliver(raw, asked = Asked("the scale\u2019s auto-stop setting", onlyHere = true))
        }
    }

    /** Set how the scale powers on ([id]: one of its `power_on` options). The
     *  scale's answer is what the row shows. */
    fun setScalePowerOn(id: Int, role: ScaleRole = ScaleRole.Cup) {
        editOwn(Setting.SCALE_POWER_ON) {
            val raw = runCatching {
                bridge.setScalePowerOnFor(role.string, id.toUByte())
            }.getOrElse {
                appendLog("Set power on failed: ${it.message}")
                return
            }
            lane.deliver(raw, asked = Asked(of(role, "power-on setting"), onlyHere = true))
        }
    }

    /** Have the scale offer one of its `offered_modes` ([id]) or not. The core
     *  writes the whole set and asks for it back; the answer is what the rows
     *  show. */
    fun setScaleModeOffered(id: Int, offered: Boolean, role: ScaleRole = ScaleRole.Cup) {
        editOwn(Setting.SCALE_MODES_OFFERED) {
            val raw = runCatching {
                bridge.setScaleModeOfferedFor(role.string, id.toUByte(), offered)
            }.getOrElse {
                appendLog("Set offered modes failed: ${it.message}")
                return
            }
            lane.deliver(raw, asked = Asked(of(role, "modes"), onlyHere = true))
        }
    }

    /** [MainViewModel.tareScale]'s body on the device holding the machine. */
    fun applyTareScale() {
        val raw = runCatching { bridge.tareScale() }.getOrElse {
            appendLog("Tare failed: ${it.message}")
            return
        }
        lane.deliver(raw, asked = Asked("the tare"))
    }

    /** Tare the dose scale (#667) on the device holding the machine: the
     *  core's `tare_dose_scale`, whether this device's Tare or a remote's. */
    fun applyTareDoseScale() {
        val raw = runCatching { bridge.tareDoseScale() }.getOrElse {
            appendLog("Dose scale tare failed: ${it.message}")
            return
        }
        lane.deliver(raw, asked = Asked("the tare"))
    }

    /** Hand the core the container library, tombstones included (#670). */
    fun pushContainers(containers: List<coffee.crema.core.Container>) =
        lane.route("Containers") { bridge.setContainers(coffee.crema.beans.containersJson(containers)) }

    /** Pick the vessel on [role]'s scale by hand, or none with null (#670). Sends nothing to the scale. */
    fun pickContainer(role: coffee.crema.core.ScaleRole, containerId: String?) {
        // The link itself, not the screen's state: that hears of a drop a moment later.
        if (!scaleReady(role)) return
        lane.route("Pick container") { bridge.pickContainer(role.string, containerId) }
    }

    /** A remote's pick (#677): the core's `hub_pick_container`, which refuses with a reason
     *  what [pickContainer] ignores. On the lane with its output, as [pickContainer] is: of two
     *  picks, the later one is what the core has and what is shown. Sends nothing to the scale. */
    fun applyContainerPick(role: coffee.crema.core.ScaleRole, containerId: String?): Deferred<coffee.crema.machine.CommandOutcome> =
        scope.async(lane.dispatcher) {
            try {
                val links = lane.currentLinks()
                when (val pick = bridge.hubPickContainer(role.toRelay(), containerId, scaleUp = scaleReady(role))) {
                    is coffee.crema.core.RelayedPick.Picked -> {
                        // The core has it by now, whatever showing it does.
                        runCatching { lane.applyJson(pick.output, links) }.onFailure { appendLog("Pick container: ${it.message}") }
                        coffee.crema.machine.CommandOutcome.Accepted
                    }
                    is coffee.crema.core.RelayedPick.Refused -> coffee.crema.machine.CommandOutcome.Refused(pick.reason)
                }
            } catch (e: Exception) {
                // A failure is this pick's refusal, and must not end [scope].
                coffee.crema.machine.CommandOutcome.Refused(e.message ?: "control failed")
            }
        }

    /** The steady weight on [role]'s scale, or null while it moves: the Containers sheet's empty weight. */
    fun steadyWeightG(role: coffee.crema.core.ScaleRole): Float? = runCatching { bridge.steadyWeightG(role.string) }.getOrNull()

    /**
     * Drop the vessel shown on a scale once the core has none: a disconnect
     * clears it there and reports nothing. A link that only dropped keeps it,
     * for when the scale is back. On the lane, after the events before it.
     */
    fun syncVessels() = lane.post {
        for (role in coffee.crema.core.ScaleRole.entries) {
            if (runCatching { bridge.activeVessel(role.string) }.getOrNull() != null) continue
            updateLive { if (it.vessel(role).source == null) it else it.withVessel(role, VesselView.NONE) }
        }
    }

    /** Why a tare during a shot, or a tap on the weight during hot water, did nothing. */
    fun sayTareRefused(hotWater: Boolean) = notify(
        if (hotWater) "Tare ignored — hot water is pouring. Taring now could make it pour too much." else TARE_REFUSED,
    )

    /**
     * Beep [role]'s scale (locate / test tone). Capability-gated — the
     * core only emits a command for a scale that supports it; it throws
     * `CremaException` for one that doesn't, which we surface and swallow.
     */
    fun beepScale(role: ScaleRole = ScaleRole.Cup) {
        val raw = runCatching { if (role == ScaleRole.Dose) bridge.doseScaleBeep() else bridge.scaleBeep() }.getOrElse {
            appendLog("Beep failed: ${it.message}")
            return
        }
        lane.deliver(raw)
    }

    /** Power [role]'s scale off. Capability-gated like [beepScale]. */
    fun powerOffScale(role: ScaleRole = ScaleRole.Cup) {
        val raw = runCatching { if (role == ScaleRole.Dose) bridge.powerOffDoseScale() else bridge.powerOffScale() }.getOrElse {
            appendLog("Power off failed: ${it.message}")
            return
        }
        lane.deliver(raw)
    }

    /** Clear the scale's tracked peak + final weight (Scale page "Reset peak"). */
    fun resetScalePeaks() {
        runCatching { bridge.resetScalePeaks() }.onFailure {
            appendLog("Reset peak failed: ${it.message}")
        }
    }

    /**
     * Start the connected scale's built-in timer. Capability-gated like
     * [beepScale]; routed through the shared command path.
     */
    fun startScaleTimer() {
        val raw = runCatching { bridge.startTimer() }.getOrElse {
            appendLog("Start timer failed: ${it.message}")
            return
        }
        lane.deliver(raw, asked = Asked("the timer start"))
    }

    /**
     * Stop the connected scale's built-in timer: the core's `stop_timer`, the
     * same per-scale frames web sends (a Difluid's stop is followed by its
     * reset frame). Capability-gated in the core like [startScaleTimer].
     */
    fun stopScaleTimer() {
        val raw = runCatching { bridge.stopTimer() }.getOrElse {
            appendLog("Stop timer failed: ${it.message}")
            return
        }
        lane.deliver(raw, asked = Asked("the timer stop"))
    }

    /**
     * Reset the connected scale's built-in timer to zero: the core's
     * `reset_timer`, as web sends it (a Bookoo's reset is preceded by a
     * stop). Capability-gated in the core like [startScaleTimer].
     */
    fun resetScaleTimer() {
        val raw = runCatching { bridge.resetTimer() }.getOrElse {
            appendLog("Reset timer failed: ${it.message}")
            return
        }
        lane.deliver(raw, asked = Asked("the timer reset"))
    }
}

/** A tare during a shot, refused. */
private const val TARE_REFUSED = "Tare ignored — a shot is running. Taring now would break stop-at-weight."
