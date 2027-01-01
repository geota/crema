package coffee.crema.ui

import android.content.Context
import android.os.BatteryManager
import android.os.SystemClock
import android.util.Log
import coffee.crema.ProcessScope
import coffee.crema.core.BrewDefaults
import coffee.crema.core.Command
import coffee.crema.core.ConnectSweepSettings
import coffee.crema.core.CupChanges
import coffee.crema.core.CupUndoRefusal
import coffee.crema.core.CupField
import coffee.crema.core.ResolvedCup
import coffee.crema.core.resolveCupJson
import coffee.crema.core.CoreOutput
import coffee.crema.core.CremaBridge
import coffee.crema.core.Event
import coffee.crema.core.HotWaterTarget
import coffee.crema.core.MachineRequest
import coffee.crema.core.MachineState
import coffee.crema.core.MaintenancePhase
import coffee.crema.core.MmrRegister
import coffee.crema.core.ProfileSyncOutput
import coffee.crema.core.ProfileSyncStatus
import coffee.crema.core.ScaleTimerStage
import coffee.crema.core.ShotDisposition
import coffee.crema.core.StartPhase
import coffee.crema.core.StartRefusal
import coffee.crema.core.StartShotResult
import coffee.crema.core.StopReason
import coffee.crema.core.SubState
import coffee.crema.core.WriteTarget
import coffee.crema.core.cremaProfileToWire
import coffee.crema.core.newShotId
import coffee.crema.machine.CommandOutcome
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.builtins.nullable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.floatOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlin.math.roundToInt

/** The DE1 registers a hub sends its remotes (spec §6.1: A12, A13, A15). */
private val MIRRORED_REGISTERS = setOf(MmrRegister.HeaterVoltage, MmrRegister.CalibrationFlowMultiplier, MmrRegister.CupWarmerTemp)

/**
 * The machine session (MainViewModel breakup step 9).
 *
 * As the core reports it (9a): every machine event's projection into the UI
 * state and the event log — machine state and faults, the service-mode
 * clock, the shot (start, phase, frame, telemetry chart, stop targets and
 * stops, completion and its record), water and steam sessions, the tank,
 * SAW notices, identity and MMR reads, the core's shot start and
 * machine-request outcomes, and profile uploads.
 *
 * What the shell asks of the machine (9b): the shot start, the desired
 * profile (the core waits for the dial to rest), the stop targets, machine-state writes
 * (sleep-on-quit's included), and the connect-time setup (identity reads,
 * the settings sweep, the USB-charger minute tick) with its session clear.
 *
 * Registers its core-event handlers on [lane] as it is built, before the
 * other owners of the same events (maintenance), the order they ran in as
 * the VM's own.
 */
internal class MachineSessionController(
    private val lane: CoreLane,
    /** `WaterFollowChanged` (#864). */
    private val waterFollowChanged: () -> Unit = {},
    private val app: Context,
    private val scope: CoroutineScope,
    private val uiState: () -> MainUiState,
    private val updateUi: ((MainUiState) -> MainUiState) -> Unit,
    private val updateLive: ((LiveTelemetry) -> LiveTelemetry) -> Unit,
    private val effectiveState: () -> MainUiState,
    private val appendLog: (String) -> Unit,
    private val notify: (String) -> Unit,
    /** A hub tells its remotes (a no-op elsewhere). */
    private val tellRemotes: (String) -> Unit,
    /** Presence's half of a state report, before the new state is shown. */
    private val onMachineState: (prev: MachineState?, state: MachineState, mode: Boolean) -> Unit,
    /** The DE1 link's connection priority: HIGH for the shot window. */
    private val setLinkPriority: (Boolean) -> Unit,
    /** The library records a completed shot ([LibraryController.captureCompletedShot]). */
    private val captureCompletedShot: (Long, Float?, Float?, Float?, Long, String, ShotDisposition, Float?, UInt, UInt?, ShotStartClaim?) -> Unit,
    /** Keep a completed shot's replayable capture ([LibraryController.saveShotCapture], #645). */
    private val saveShotCapture: (id: String, jsonl: String, atStart: coffee.crema.core.ShotStartContext?, toMs: Long) -> Unit = { _, _, _, _ -> },
    /** Show the core's hot-water target (a hub tells its remotes). */
    private val setHotWaterTarget: (HotWaterTarget?) -> Unit,
    /** Push the hub's config snapshot to its remotes (a no-op elsewhere). */
    private val pushConfig: () -> Unit,
    /** The same, when the snapshot says something new. */
    private val pushConfigIfChanged: () -> Unit = {},
    /** Note the starting shot's first-step guard in the session capture. */
    private val recordFirstStepGuard: (Boolean, Long) -> Unit = { _, _ -> },
    /** Arm the core's one-shot wake tick (`WakeAt`). */
    private val armWake: (Long) -> Unit,
    /** A scale is remembered (so a missing one is reconnecting). */
    private val scaleRemembered: () -> Boolean,
    private val kickScaleReconnect: () -> Unit,
    private val bridge: CremaBridge,
    private val json: Json,
    /** The library's raw profile JSON by id. */
    private val profileJson: (String) -> String?,
    /** What the selection gives an armed recipe's Shots now ([RecipeRunController.startProfiles]). */
    private val startProfiles: () -> String? = { null },
    /** Re-read the core's hot-water target (its ratio follows the target yield). */
    private val refreshHotWaterTarget: () -> Unit,
    /** Presence: the next Sleep report is the app's own request. */
    private val markAppSleepRequest: () -> Unit,
    /** A firmware flash holds the DE1 link (no charger writes). */
    private val firmwareHolds: () -> Boolean,
    /** The connect-time setup has run on this link (the flash may start). */
    private val markSetupDone: () -> Unit,
    /** The DE1 link is READY. */
    private val de1Ready: () -> Boolean,
    /** The connected DE1's address, or null. */
    private val de1Address: () -> String?,
    /** One direct DE1 write, outside the lane (sleep-on-quit). */
    private val writeDe1: suspend (WriteTarget, ByteArray) -> Boolean,
    private val currentDe1Link: () -> coffee.crema.ble.BleLink,
    /** Save the core's learned warm-ups (#671; device-local, not in backups). */
    private val persistWarmupModel: () -> Unit = {},
    /** Save this cup (#662; device-local, not in backups) on each `CupChanged`. */
    private val persistCup: () -> Unit = {},
    /** What Save writes to the armed recipe (#1390), read on the lane. */
    private val recipeToSave: (done: Boolean) -> coffee.crema.core.QuickSaveRecipe? = { null },
    /** This cup's dose for the hand brew on Brew (#1215), and its shot (#1494). */
    private val recipeCup: () -> RecipeCupValues = { RecipeCupValues() },
    /** Post the remote's one "ready" notification (#671 "Tell me when ready"). */
    private val postReadyNotification: () -> Unit = {},
    /** Send a webhook event (#661): the sender decides whether it goes out. */
    private val fireWebhook: (String, JsonObject) -> Unit = { _, _ -> },
    /** The library's profile (id, dose, yield) behind an uploaded title, for its webhook. */
    private val uploadedProfile: () -> Triple<String?, Float?, Float?> = { Triple(null, null, null) },
    /** Store the core's own selection, on Main; false when a pick made since has ended its recipe. */
    private val storeSelection: (coffee.crema.core.StoredBrewSelection) -> Boolean = { false },
) {
    /** Ticker driving [LiveTelemetry.modeElapsedMs] while a service mode runs. */
    private var modeTickerJob: Job? = null

    /** Start the 4 Hz mode-clock ticker when a service mode is running, stop it
     *  when idle. Elapsed is recomputed from the monotonic anchor each tick, so
     *  tick jitter never accumulates into the readout; steam reads the core's
     *  flowing-steam count instead ([modeClockMs], #655). */
    private fun updateModeTicker() {
        val active = uiState().modeStartedAtMs != null
        if (active) {
            if (modeTickerJob?.isActive == true) return
            modeTickerJob = scope.launch {
                while (true) {
                    val ui = uiState()
                    val started = ui.modeStartedAtMs ?: break
                    val elapsed = modeClockMs(ui.machineStateName, started, SystemClock.elapsedRealtime(), bridge)
                    updateLive { it.copy(modeElapsedMs = elapsed) }
                    delay(250)
                }
            }
        } else {
            modeTickerJob?.cancel()
            modeTickerJob = null
        }
    }

    /** Decent's stolen-machine list (fetched at most daily, cached). */
    private val stolenSerials = coffee.crema.decent.StolenSerialsCheck(
        coffee.crema.decent.StolenSerialsFileStore(app),
    )

    /** Last whole-millimetre tank level written to the event log, so an
     *  unchanged reading doesn't flood the diagnostics buffer (#56). */
    private var lastLoggedWaterMm: Int? = null

    /** The core's last-armed stop targets, kept for the shot record's verdict
     *  line. Sourced from `Event.StopTargetsArmed`, i.e. what the core ACTUALLY
     *  armed — not what the Brew card computed from the UI profile. When these
     *  disagree, that discrepancy IS the bug (geota/crema#56). */
    private var lastArmedTargets: String? = null

    /** Whether the CURRENT shot was started from Crema rather than at the
     *  machine. A GHC start runs none of the shell's shot-start path, which is
     *  how geota/crema#56 hid — worth recording per shot. */
    @Volatile
    private var shotStartedByApp: Boolean = false

    // Declared above `init`: a property below it is unset while it runs (P3-2).

    /** Runs [seedMachineSettings] on each ready and [usbChargerTick] every minute while ready. */
    val sweepRunner by lazy {
        ConnectSweepRunner(scope, sweep = ::seedMachineSettings, tick = ::usbChargerTick)
    }

    /** Connect-time machine-info sweep (see [readMachineInfo]); cancelled on reconnect/disconnect. */
    private var machineInfoJob: kotlinx.coroutines.Job? = null

    /** Bumped by a shot start, whose own push supersedes every
     *  [pushDesiredProfile] still queued on the lane: one queued before the
     *  bump does nothing when it runs. */
    private val desiredPushEpoch = java.util.concurrent.atomic.AtomicLong()

    init {
        lane.on<Event.MachineStateChanged> { event ->
            val c = event.content
            // Service-mode clock (steam / hot water / flush): anchor a
            // monotonic start on entry, re-anchor on a direct mode→mode
            // swap, clear on exit. The 4 Hz ticker feeds the Brew timers
            // while a mode runs — mirrors the web BrewDashboard's
            // modeStartedAtMs / modeNowMs pair.
            val mode = c.state == MachineState.Steam ||
                c.state == MachineState.HotWater ||
                c.state == MachineState.HotWaterRinse
            // The screensaver ↔ machine-sleep coupling, before this state is shown.
            onMachineState(uiState().machineStateName, c.state, mode)
            // #671 "Tell me when ready": one notification when the firmware
            // leaves Heating for Ready, then the request clears. Sleep or a
            // mode before then drops it unsent.
            if (uiState().readyNotifyRequested) {
                val idle = c.state == MachineState.Idle || c.state == MachineState.SchedIdle
                val ready = idle && (c.substate == SubState.Ready || c.substate == SubState.Stabilising)
                val heating = idle && (c.substate == SubState.Heating || c.substate == SubState.FinalHeating)
                if (ready) postReadyNotification()
                if (!heating) updateUi { it.copy(readyNotifyRequested = false) }
            }
            updateUi { prev ->
                val started = when {
                    !mode -> null
                    prev.machineStateName != c.state -> SystemClock.elapsedRealtime()
                    else -> prev.modeStartedAtMs
                }
                // #653: a flow began (the late entry, or one at the group
                // head): a "Try again" now would bounce it through Idle.
                val flowBegan = c.state.isAppStartedFlow() && prev.machineStateName != c.state
                // X60: a run ended (into Idle, Sleep or anything not a run).
                val runEnded = prev.machineStateName?.isAppStartedFlow() == true && !c.state.isAppStartedFlow()
                prev.copy(
                    machineState = "${c.state.string} / ${c.substate.string}",
                    machineStateName = c.state,
                    machineSubstate = c.substate.string,
                    modeStartedAtMs = started,
                    runEndedAtMs = if (runEnded) SystemClock.elapsedRealtime() else prev.runEndedAtMs,
                    flowRetryOffer = if (flowBegan) null else prev.flowRetryOffer,
                    // Kept through the Idle a flow is bounced through (from Sleep, or
                    // another flow). Any other state ends it, as does a new link's first.
                    flowStarting = prev.flowStarting && (prev.machineStateName == c.state ||
                        prev.machineStateName != null && (c.state == MachineState.Idle || c.state == MachineState.SchedIdle)),
                )
            }
            // After the state: the mode's card leaves with it, so its timer
            // never shows a zero first.
            if (uiState().modeStartedAtMs == null) updateLive { it.copy(modeElapsedMs = 0L) }
            updateModeTicker()
            appendLog("MachineState -> ${c.state.string} / ${c.substate.string}")
        }
        lane.on<Event.MaintenanceProgress> { event ->
            val c = event.content
            val terminal = isMaintenanceTerminal(c.phase)
            val phaseChanged = uiState().maintenanceRun?.phase != c.phase
            updateUi { it.copy(maintenanceRun = if (terminal) null else c) }
            if (phaseChanged) {
                appendLog(
                    "Maintenance ${c.state.string}: ${c.phase}" +
                        if (c.cold_workaround) " (cold-start workaround)" else "",
                )
            }
            if (c.cold_workaround) {
                // The DE1 holds core's 1 °C profile now, not ours; the
                // core's profile sync puts the real one back once the
                // cycle ends. The cold profile never loaded (or was replaced), so core
                // did not send the request (round-2 V3 #4): say so, and why,
                // instead of going quiet.
                if (c.phase == MaintenancePhase.Failed) notify(maintenanceFailedText(c.state, c.failure))
            }
        }
        lane.on<Event.MachineErrorChanged> { event ->
            // The fault to surface, decided in core so web and Android agree:
            // every Error* substate at once, except ErrorNoAc, which the DE1
            // reports spuriously while waking / heating and core holds until
            // it persists (firmware >= 1337, 6 s — Decenza 98215217 /
            // b8d625ba). A null message clears it.
            val c = event.content
            val prior = uiState().machineError
            updateUi { it.copy(machineError = c.message) }
            // Only the entry into a fault sends (#661); a persistent one doesn't re-send.
            if (c.message != null && c.message != prior) {
                fireWebhook("machineError", coffee.crema.net.machineErrorPayload(c.message, c.state.string, c.substate.string))
            }
            appendLog(
                if (c.message == null) "Machine fault cleared (${c.substate.string})"
                else "Machine fault: ${c.substate.string} — ${c.message}",
            )
        }
        lane.on<Event.ShotStarted> {
            // The capture's span starts here (the notification clock), 15 s
            // early, as web's capture lead (#645).
            val startedAt = SystemClock.elapsedRealtime()
            shotStartedAtElapsed = startedAt
            recordFirstStepGuard(bridge.firstStepGuard(), startedAt)
            // What the capture's context line needs that the stored shot
            // doesn't carry: the profile and the brew params as the shot
            // starts (#872, web's `brewParamsAtShotStart`).
            shotStartContext = shotStartContextOf(uiState())
            // Whether it is a remote's copy of the hub's shot, and the hub's
            // run and step it is for (#860), as it starts.
            shotStartClaim = uiState().shotStartClaim()
            // Entering a shot: flip the resting↔extracting flag and zero the
            // per-shot counters so the Brew timer / phase / volume restart.
            // The readouts first: nothing sees a running shot over the last
            // shot's samples. The next sample lands after both, on this lane.
            updateLive { it.copy(
                shotElapsedMs = 0,
                dispensedVolume = 0f,
                shotVolume = 0f,
                shotTelemetry = emptyList(),
                buttonStopAtMs = null,
                estimatedWeightG = null,
            ) }
            readRecipeShot(poured = true)
            updateUi { it.copy(
                shotInProgress = true,
                // A shot runs (also one started on the machine): the last
                // refused start no longer applies.
                shotStartError = null,
                shotStartConnect = false,
                shotFrame = 0,
                shotSteps = emptyList(),
                // Fresh shot — the previous stop attribution no longer applies.
                lastStopReason = null,
            ) }
            // Fresh shot — clear the previous shot's record markers so a
            // stale "armed" line can never be attributed to this one (#56).
            lastArmedTargets = null
            // Tighten the DE1 link for the shot window (steadier ShotSample
            // cadence + lower-latency SAW stop write); restored to BALANCED
            // on ShotCompleted. Best-effort — see De1BleManager.
            setLinkPriority(true)
            appendLog("Shot started")
        }
        lane.on<Event.ShotPhaseChanged> { event ->
            val phase = event.content.phase.string
            updateUi { it.copy(shotPhase = phase) }
            appendLog("Shot phase -> $phase")
        }
        lane.on<Event.ShotFrameChanged> { event ->
            val steps = runCatching { decodeSteps(bridge.runningShotSteps(stepUnitsJson(uiState()))) }.getOrDefault(emptyList())
            updateUi { it.copy(shotFrame = event.content.frame.toInt(), shotSteps = steps) }
            appendLog("Shot frame -> ${event.content.frame}")
        }
        lane.on<Event.Telemetry> { event ->
            val t = event.content
            // The counted water (`counted_ml`) is [MaintenanceController]'s.
            // Atomic read-modify-write: build the chart buffer from the lambda's
            // `prev` (the live state), so a concurrent Event.ScaleReading update{}
            // landing mid-frame isn't clobbered (issue 11). The shot's state is
            // read in the lambda too, so a retry sees a disconnect's clear.
            updateLive { prev ->
                val shot = uiState()
                // Append a chart sample only during the FLOW window
                // (preinfusion / pouring), like the core's own ShotRecord:
                // the pre-pour heating phase piles zero-elapsed points and
                // the Espresso/Ending tail (pump wind-down after the stop)
                // used to keep the curve growing past the stop point —
                // issue #44's "truncate at the stop" report. Fold in the
                // latest scale weight/flow so the WEIGHT curves track the
                // cup. FIFO-capped.
                val flowing = shot.shotPhase == "Preinfusion" || shot.shotPhase == "Pouring"
                val nextBuffer = if (shot.shotInProgress && flowing) {
                    val sample = TelemetrySample(
                        elapsedMs = t.elapsed.toLong(),
                        pressure = t.group_pressure,
                        flow = t.group_flow,
                        headTemp = t.head_temp,
                        mixTemp = t.mix_temp,
                        weight = prev.scaleWeightG,
                        weightFlow = prev.scaleFlowGPerS,
                        dispensedVolume = t.dispensed_volume,
                        resistance = t.resistance,
                        resistanceWeight = t.resistance_weight,
                        setHeadTemp = t.set_head_temp,
                        setGroupPressure = t.set_group_pressure,
                        setGroupFlow = t.set_group_flow,
                        frameNumber = shot.shotFrame,
                    )
                    val appended = prev.shotTelemetry + sample
                    if (appended.size > SHOT_TELEMETRY_CAP) {
                        appended.takeLast(SHOT_TELEMETRY_CAP)
                    } else {
                        appended
                    }
                } else {
                    prev.shotTelemetry
                }
                // Project the structured channels the Brew dashboard reads.
                // High-rate; no log line.
                prev.copy(
                    pressure = t.group_pressure,
                    flow = t.group_flow,
                    headTemp = t.head_temp,
                    mixTemp = t.mix_temp,
                    steamTemp = t.steam_temp,
                    dispensedVolume = t.dispensed_volume,
                    shotVolume = if (shot.machineStateName == MachineState.Espresso) t.dispensed_volume else prev.shotVolume,
                    resistance = t.resistance,
                    resistanceWeight = t.resistance_weight,
                    shotElapsedMs = t.elapsed.toLong(),
                    shotTelemetry = nextBuffer,
                    // Held between shots, like the last shot's curve.
                    estimatedWeightG = if (shot.shotInProgress) t.estimated_weight else prev.estimatedWeightG,
                )
            }
        }
        lane.on<Event.WaterLevel> { event ->
            // The threshold first: `refillSoon` reads both, and a level never
            // shows without the threshold from its own packet.
            updateUi { it.copy(de1Device = it.de1Device.copy(waterRefillThresholdMm = event.content.refill_threshold)) }
            updateLive { it.copy(waterLevelMm = event.content.level) }
            // Log only when the whole millimetre actually changes. The DE1
            // reports the tank level continuously (~2.4/s), and logging
            // every report drowned the diagnostics buffer: a real report on
            // geota/crema#56 arrived as 299 identical "Water level: 35mm"
            // lines out of 300, covering 124 seconds — the shot being
            // investigated had been evicted hours earlier. Decenza throttles
            // the same channel for the same reason (de1device.cpp: emit only
            // when the level changes).
            val mm = event.content.level.roundToInt()
            if (mm != lastLoggedWaterMm) {
                lastLoggedWaterMm = mm
                appendLog("Water level: ${mm}mm")
            }
        }
        lane.on<Event.WaterLow> { event ->
            // The core's low-water monitor (#33 follow-up, shared with web):
            // once per dip below the user's threshold, re-armed on a refill,
            // a threshold change or a new link. Shown in the user's tank unit.
            val s = uiState()
            val left = formatTankLevel(event.content.level, s.waterLevelUnit, s.volumeUnit)
            notify("Water low — ${left.value} ${left.unit} left, refill soon")
        }
        lane.on<Event.TimeToReady> { event ->
            // #671. A remote's own core is a read-only mirror that never runs
            // the tracker: it shows the hub's, from the snapshot.
            if (uiState().mirror == null) {
                val view = event.content.view
                val from = System.currentTimeMillis()
                updateUi { it.copy(timeToReady = view, timeToReadyFromWallMs = from) }
                // A hub tells its remotes.
                pushConfig()
            }
        }
        lane.on<Event.WarmupModelChanged> { persistWarmupModel() }
        // This cup (#662): saved until it ends, and the next cup read again.
        lane.on<Event.CupChanged> {
            refreshCupOnLane()
            scope.launch { refreshStopTargetProjection() }
            if (uiState().mirror == null) {
                persistCup()
                // A hub tells its remotes (the snapshot's brew fields).
                pushConfig()
            }
        }
        // The dose follow (#667): what the dose card shows, and what a hub
        // sends its remotes. A remote shows the hub's instead.
        lane.on<Event.DoseFollowChanged> { e ->
            if (uiState().mirror == null) updateUi { it.copy(doseFollow = e.content.follow) }
        }
        lane.on<Event.CupEnded> { e ->
            refreshCupOnLane()
            // The core's Undo is of this end now, not the one offered (#1494).
            if (e.content.reason != coffee.crema.core.CupEndReason.Reset) {
                pickUndo = null
                updateUi { if (it.cupPickUndo == null && it.cupResetUndo == null) it else it.copy(cupPickUndo = null, cupResetUndo = null) }
            }
            // Only a pick's own end (a profile this device sent), not a set-aside
            // cup's ended by a later edit (#806 review).
            if (e.content.reason == coffee.crema.core.CupEndReason.ProfileChanged && uiState().mirror == null && sendingProfile) {
                offerPickUndo(pickedName, e.content.ended, PickBack(++pickUndoSeq, profileId = pickedFrom))
            }
            // Leaving a recipe ends what was set for its hand brew (#1215) and
            // its shot (#1494), and picking one ends the profile's.
            recipeLeft?.let { left ->
                offerPickUndo(left.second, e.content.ended, PickBack(++pickUndoSeq, profileId = if (left.first == null) desiredProfileId else null, recipeId = left.first), e.content.brew_g, e.content.steam)
            }
        }
        // A recipe's prepared Shot step (recipes-unified §3.6): the core holds
        // its profile already, so it is stored here and never sent back.
        lane.on<Event.StoreSelection> { event ->
            if (uiState().mirror != null) return@on
            refreshCupOnLane()
            scope.launch { adoptSelection(event.content.stored) }
        }
        lane.on<Event.HotWaterTarget> { event ->
            // A remote's own core is a read-only mirror: not the hub's number.
            if (uiState().mirror == null) setHotWaterTarget(event.content.target)
        }
        lane.on<Event.ShotSettingsForeignChange> { event ->
            appendLog(
                if (event.content.restored) "Steam / hot-water settings changed outside Crema: restoring them"
                else "Steam / hot-water settings changed outside Crema again: left as they are",
            )
        }
        lane.on<Event.ShotSettingsRead> { event ->
            // Project into UI state: the mode chips + steam / hot-water
            // timers read the machine's own targets (web de1ShotSettings parity).
            updateUi { it.copy(de1Device = it.de1Device.copy(de1ShotSettings = event.content)) }
        }
        lane.on<Event.ScaleTimerUnresponsive> { event ->
            // Diagnostic (#654): the scale's timer didn't follow the shot.
            appendLog(
                if (event.content.stage == ScaleTimerStage.AfterReset) "Scale timer did not reset"
                else "Scale timer did not start: restarted it",
            )
        }
        lane.on<Event.SawAutoZeroed> { event ->
            val w = fmt("%.0f", event.content.offset_g)
            appendLog("SAW re-zeroed on the fly ($w g cup)")
            notify("Scale re-zeroed on the fly — $w g was on it")
        }
        lane.on<Event.SawSuppressedUntaredCup> { event ->
            val w = fmt("%.0f", event.content.weight_g)
            appendLog("SAW suppressed — untared cup ($w g)")
            notify("Stop-at-weight off for this shot — the scale wasn\u2019t tared ($w g on it)")
        }
        lane.on<Event.StopTargetsArmed> { event ->
            // The SAW-visibility line (issue #15): what will stop this
            // shot, straight from the core's armed targets — a silent
            // arming failure now reads as "weight —" in the log.
            val c = event.content
            val armed = "weight " + (c.weight?.let { fmt("%.1f g", it) } ?: "\u2014") +
                " · volume " + (c.volume?.let { fmt("%.0f ml", it) } ?: "\u2014") +
                " · max " + (c.max_time?.let { fmt("%.0f s", it) } ?: "\u2014")
            // Kept for the frozen shot record's verdict line (#56).
            lastArmedTargets = armed
            // Mirror into the snapshot so every stop-condition surface
            // renders the core's answer instead of its own (#56).
            updateUi { it.copy(stopTargets = StopTargetsView(
                c.weight, c.volume, c.max_time, c.armed,
                c.weight_configured, c.weight_blocked, c.weight_blocked_note,
                // Not in the event: a shot's end can turn the dot back on (a profile picked during it).
                weightTargetDisabled = coreStopTargets()?.yieldDotOff() ?: false,
            )) }
            appendLog((if (c.armed) "Stop targets armed: " else "Stop targets (next shot): ") + armed)
        }
        lane.on<Event.StopRetried> { event ->
            // The machine hasn't honoured a commanded stop — the core is
            // re-commanding it (issue #15). Loud on purpose.
            appendLog("Stop NOT honoured — re-commanding (attempt ${event.content.attempt}, ${event.content.reason?.string ?: "your Stop"})")
        }
        lane.on<Event.StopNotHonoured> { event ->
            // The machine ignores Crema's stop: the user must press it.
            appendLog("Stop not honoured: ${event.content.message}")
            notify(event.content.message)
        }
        lane.on<Event.CancelledWaterStopped> { event ->
            appendLog(event.content.message)
            notify(event.content.message)
            // One of them may have cancelled it.
            tellRemotes(event.content.message)
        }
        lane.on<Event.DescaleBoilerChanged> { event -> updateUi { it.copy(descaleBoiler = event.content.boiler) } }
        lane.on<Event.WakePending> { event -> updateUi { it.copy(wakePending = event.content.pending) } }
        lane.on<Event.WakeExpired> { event ->
            appendLog(event.content.message)
            notify(event.content.message)
            // One of them may have asked (#1301).
            tellRemotes(event.content.message)
        }
        lane.on<Event.ShotStopTimed> { event -> appendLog(shotStopTimedText(event.content.ahead_ms)) }
        lane.on<Event.StopTriggered> { event ->
            appendLog(
                when (event.content.reason) {
                    StopReason.EstimatedWeight -> "Auto-stop: on estimate, scale lost"
                    StopReason.FlowEstimate -> "Auto-stop: on the flow estimate, no scale"
                    else -> "Auto-stop: ${event.content.reason.string}"
                },
            )
            // Attribute the stop ON the stop-conditions UI (the fired
            // row/card gets a gold highlight) instead of a toast — an
            // unexplained early stop reads as a bug, but a snackbar over
            // the fresh shot was clutter. Espresso only: a hot-water
            // weight stop must not ring the espresso stop cards.
            updateUi {
                if (it.shotInProgress) it.copy(lastStopReason = event.content.reason) else it
            }
        }
        lane.on<Event.ShotCompleted> { event ->
            // A stop still queued was cancelled when the machine wound down
            // (`Command.CancelStop`).
            val c = event.content
            val now = System.currentTimeMillis()
            // One UUID-v7 shot id (core minter), shared by the "Last shot"
            // card and the StoredShot captureCompletedShot persists, so
            // tapping the card opens the stored shot.
            val shotId = newShotId()
            // Leaving a shot: clear the extracting flag and capture the
            // summary for the Brew "Last shot" card.
            updateUi { it.copy(
                shotInProgress = false,
                lastShot = LastShot(
                    durationMs = c.duration.toLong(),
                    yieldG = c.final_weight,
                    peakPressure = c.peak_pressure,
                    peakTemp = c.peak_temp,
                    completedAtMs = now,
                    id = shotId,
                ),
            ) }
            appendLog("Shot completed: ${c.duration}ms, ${c.sample_count} samples")
            // A weight/volume/max-time target was armed, yet the app
            // never triggered its own stop — the DE1's own profile
            // frame timing ended the pour on its own instead (core:
            // Event::ShotCompleted.ended_without_triggering_stop). Most
            // often a Quick Controls yield bump past what the profile's
            // frames can physically produce in their configured
            // duration. Called out distinctly so "why did my shot end
            // short" doesn't require correlating timestamps by hand.
            if (c.ended_without_triggering_stop == true) {
                appendLog(
                    "Shot ended on the profile's own timing, not the app's stop " +
                        "(armed: ${lastArmedTargets ?: "unknown"}) — the profile's frames " +
                        "ran out before the target could be reached",
                )
            }
            // Shot window over — release the HIGH-priority link hint
            // requested on ShotStarted.
            setLinkPriority(false)
            captureCompletedShot(
                c.duration.toLong(), c.final_weight, c.peak_pressure, c.peak_temp, now, shotId,
                // Core-classified (review #40); null only on a version-skewed
                // event stream → record.
                c.disposition ?: ShotDisposition.Record,
                c.peak_weight, // peakWeightG
                c.sample_count,
                // The native identity of the recipe handoff it queued, if any.
                c.recipe_capture,
                shotStartClaim,
            )
            // The shot's replayable capture (#645): the core's slice for its
            // span, kept beside the row once the row's save has run.
            shotStartedAtElapsed?.let { started ->
                if ((c.disposition ?: ShotDisposition.Record) == ShotDisposition.Record) {
                    val from = (started - LEAD_BEFORE_SHOT_MS).coerceAtLeast(0L).toULong()
                    val to = SystemClock.elapsedRealtime()
                    val slice = runCatching { bridge.captureSliceJsonl(from, to.toULong()) }.getOrNull()
                    if (!slice.isNullOrBlank()) saveShotCapture(shotId, slice, shotStartContext, to)
                }
            }
            shotStartedAtElapsed = null
            shotStartContext = null
            shotStartClaim = null
            // The water flush is [MaintenanceController]'s own handler.
            // Freeze this shot's event trail to disk while it is still in
            // the rolling buffer. A "stop at weight didn't work" report
            // reaches us long after the shot, by which time the buffer has
            // scrolled — see [ShotDiag] (geota/crema#56).
            coffee.crema.diag.ShotDiag.finish(app, shotDiagSummary(c))
            // Consumed — the next shot is a machine start until the app
            // says otherwise.
            shotStartedByApp = false
        }
        lane.on<Event.WaterSessionStarted> { event -> appendLog("Water session started: ${event.content.kind.string}") }
        lane.on<Event.WaterSessionCompleted> { event -> appendLog("Water session completed: ${event.content.kind.string}") }
        lane.on<Event.SteamSessionStarted> { appendLog("Steam session started") }
        lane.on<Event.SteamSessionCompleted> { event ->
            // The post-steam purge is the core's (F16, the `steam_purge` setting).
            val c = event.content
            appendLog("Steam session completed: steamed ${c.steaming_duration}ms of ${c.duration}ms")
        }
        lane.on<Event.SteamClogSuspected> { event -> appendLog("Steam clog suspected: ${event.content.reason.string}") }
        lane.on<Event.SteamEcoModeChanged> { event -> appendLog("Steam eco mode: ${event.content.eco}") }
        lane.on<Event.DecodeError> { event -> appendLog("Decode error: ${event.content.message}") }
        lane.on<Event.UnknownMachineByte> { event -> appendLog("Unknown machine substate byte: ${event.content.byte}") }
        // The version / MMR read paths now feed the Settings machine rows.
        // The preformatted firmware label is folded straight in; each MMR
        // value lands raw in de1MachineInfo (the UI applies per-register
        // scaling). Keep a log line so the data stays visible in the debug
        // readout too.
        lane.on<Event.Firmware> { event ->
            updateUi { it.copy(de1Device = it.de1Device.copy(de1Firmware = event.content.firmware_string)) }
            appendLog("Firmware: ${event.content.firmware_string}")
        }
        lane.on<Event.MmrValue> { event ->
            val c = event.content
            val before = uiState().de1MachineInfo[c.register]
            updateUi { it.copy(
                de1Device = it.de1Device.copy(de1MachineInfo = it.de1MachineInfo + (c.register to c.value)),
            ) }
            // Remotes show these registers (A12, A13, A15): push the change.
            // They arrive after the write's reply, and none is relayed, so
            // only the push itself is owed here (§6.1). Built on Main.
            if (c.register in MIRRORED_REGISTERS && before != c.value) {
                scope.launch(Dispatchers.Main) { pushConfig() }
            }
            appendLog("MMR ${c.register}: ${c.value}")
            if (c.register == MmrRegister.SerialNumber) checkStolenSerial(c.value)
        }
        // Calibration value replies (current / factory) fill Settings ›
        // Calibration's rows (#631). Core surfaces only WriteKey-0 replies,
        // never echoes of our own requests; the stored value is `measured`.
        lane.on<Event.Calibration> { event ->
            val c = event.content
            appendLog("Calibration ${c.target} (${c.command}): ${c.measured}")
            val factory = c.command == coffee.crema.core.CalCommand.ReadFactory
            updateUi { st ->
                val was = st.de1Calibration[c.target] ?: CalibrationValues()
                val now = if (factory) was.copy(factory = c.measured) else was.copy(current = c.measured)
                st.copy(de1Device = st.de1Device.copy(de1Calibration = st.de1Calibration + (c.target to now)))
            }
        }
        // The firmware's own refusal (target byte 255) arrives later than the
        // Apply, after its dialog closed: say it in a message, in the core's words.
        lane.on<Event.CalibrationRefused> { event ->
            if (event.content.reason is coffee.crema.core.CalibrationRefusal.FirmwareRejected) {
                notify(calibrationRefusalMessage(event.content.reason))
            }
        }
        lane.on<Event.WakeAt> { event -> armWake(event.content.at_ms.toLong()) }
        // F16: the core runs the shot start.
        lane.on<Event.ShotStartProgress> { event ->
            readRecipeShot()
            updateUi { it.copy(shotStarting = true, flowStarting = false) }
            // Records whether this shot came from Crema or from the
            // machine's GHC — the distinction that hid geota/crema#56.
            if (event.content.phase == StartPhase.Requested) shotStartedByApp = true
        }
        // #653: whether the DE1 starts flows only from its group head (Settings).
        lane.on<Event.StartPolicyChanged> { event ->
            updateUi { it.copy(startPolicy = event.content.policy) }
            appendLog("Start policy: ${event.content.policy}")
        }
        // #864: the hot water after a shot shows differently.
        lane.on<Event.WaterFollowChanged> { waterFollowChanged() }
        // #653: the app's steam / water / flush never began — Try again.
        // A recipe's Start offers none: its retry is the runner's Start.
        lane.on<Event.FlowNotEntered> { event ->
            appendLog("${event.content.state.string}: ${event.content.message}")
            flowNotStarting()
            if (!event.content.retry) {
                notify(event.content.message)
                return@on
            }
            updateUi {
                it.copy(
                    flowRetryOffer = FlowRetryOffer(
                        event.content.state,
                        event.content.message,
                        (it.flowRetryOffer?.seq ?: 0L) + 1,
                    ),
                )
            }
        }
        // #808, #811: the machine may be waiting for its group-head press: a
        // quiet hint, nothing to retry.
        lane.on<Event.StartHint> { event ->
            appendLog("${event.content.state.string}: ${event.content.message}")
            notify(event.content.message)
        }
        // #808: the wait for a group-head press ended with none; nothing failed.
        lane.on<Event.GroupHeadNotPressed> { event ->
            appendLog("${event.content.state.string}: did not begin within 60 s")
            flowNotStarting()
        }
        lane.on<Event.ShotStartEnded> { event ->
            updateUi { it.copy(shotStarting = false) }
            val end = event.content.end
            appendLog("Shot start ended: ${end::class.simpleName}")
            event.content.message?.let {
                notify(it)
                // Lost with the DE1's link; a remote may have asked for it.
                if (end is coffee.crema.core.StartEnd.Cancelled) tellRemotes(it)
            }
        }
        lane.on<Event.StartNotice> { event ->
            // No scale for a shot that stops on weight: non-blocking — the
            // stop-at-weight arms mid-shot if the scale lands.
            val remembered = scaleRemembered()
            if (remembered) kickScaleReconnect()
            notify(
                if (remembered) "Scale not connected \u2014 reconnecting\u2026 stop-at-weight is off until it lands"
                else event.content.notice.message,
            )
        }
        lane.on<Event.GroupHeadStartUnchecked> { event ->
            // A shot started on the machine skipped the app-only steps
            // that applied: one non-blocking notice; it never stops the shot.
            val lines = event.content.notices.map { it.message }
            appendLog("Shot started on the machine: ${lines.joinToString("; ")}")
            notify(lines.joinToString("\n"))
        }
        lane.on<Event.MachineRequestHeld> { event ->
            appendLog("${event.content.state.string} request held until the profile finishes loading")
            notify(REQUEST_HELD_TEXT)
        }
        lane.on<Event.MachineRequestDropped> { event ->
            flowNotStarting()
            val text = machineRequestDropText(event.content.state, event.content.reason)
            appendLog(text)
            notify(text)
            if (event.content.reason is coffee.crema.core.MachineRequestDrop.LinkLost) tellRemotes(text)
        }
        lane.on<Event.MachineRequestRefused> { event ->
            flowNotStarting()
            val text = machineRequestRefusalText(event.content.state, event.content.reason)
            appendLog("Request refused: $text")
            notify(text)
        }
        // v1 stub never fires this in practice.
        lane.on<Event.FirmwareLockoutHit> { event ->
            flowNotStarting()
            appendLog(
                "Write refused (firmware update in progress): " +
                    event.content.method,
            )
        }
        lane.on<Event.ProfileUploadStarted> { event ->
            updateUi { it.copy(profileUploading = true, profileUploadProgress = null) }
            appendLog("Uploading profile: ${event.content.title}")
        }
        lane.on<Event.ProfileUploadWaitingForModel> { event ->
            appendLog("Waiting for the machine model before uploading ${event.content.title}")
        }
        lane.on<Event.ProfileUploadProgress> { event ->
            val c = event.content
            // High-rate (one per frame ack); update the progress hint, no log.
            updateUi { it.copy(
                profileUploadProgress = "${c.acks_received}/${c.total_acks}",
            ) }
        }
        lane.on<Event.ProfileUploadCompleted> { event ->
            updateUi { it.copy(profileUploading = false, profileUploadProgress = null) }
            appendLog("Profile uploaded: ${event.content.title}")
            // Whether the new program has the first-step guard: a remote's
            // steps go by it.
            pushConfigIfChanged()
            val (id, dose, yieldG) = uploadedProfile()
            fireWebhook("profileUploaded", coffee.crema.net.profileUploadedPayload(event.content.title, id, dose, yieldG))
        }
        // The core's shot start waits for its own (F16).
        // ProfileSyncHolds: nothing here — the core's shot start waits for its own (F16).
        lane.on<Event.ProfileUploadFailed> { event ->
            updateUi { it.copy(profileUploading = false, profileUploadProgress = null) }
            appendLog("Profile upload failed: ${uploadFailureLabel(event.content.reason)}")
        }
        lane.on<Event.ProfileSyncWarning> { event ->
            // The core's one non-blocking warning per streak of failed
            // profile uploads; it keeps retrying (3 s, 10 s, then 30 s).
            if (event.content.active) {
                notify("Couldn\u2019t load the profile on the DE1 \u2014 retrying")
                appendLog("Profile upload to the DE1 failed \u2014 the core is retrying")
            } else {
                appendLog("Profile upload to the DE1 recovered")
            }
        }
    }

    /**
     * The one-line verdict at the top of a shot record: what was armed, what
     * actually stopped the shot, and what it yielded. Deliberately answers
     * "why didn't it stop" without anyone reading down the log — an unarmed
     * weight leg shows as `armed=weight — · …` next to `stopped=none`.
     */
    private fun shotDiagSummary(c: coffee.crema.core.EventShotCompletedInner): String {
        val s = effectiveState()
        val yieldG = c.final_weight?.let { fmt("%.1f g", it) } ?: "—"
        val peakG = c.peak_weight?.let { fmt("%.1f g", it) } ?: "—"
        return buildString {
            append("profile=").append(s.profiles.firstOrNull { it.id == s.activeProfileId }?.name ?: "—")
            append(" · armed=").append(lastArmedTargets ?: "NEVER ARMED")
            append(" · stopped=").append(s.lastStopReason?.string ?: "none")
            append(" · yield=").append(yieldG).append(" (peak ").append(peakG).append(")")
            append(" · ").append(c.duration).append("ms")
            append(" · scale=").append(s.scaleName ?: "none")
            append(" · start=").append(if (shotStartedByApp) "app" else "GHC/machine")
        }
    }

    /** Check the DE1's serial against Decent's stolen-machine list (fetched at
     *  most daily, cached, failures silent) and raise the Settings notice. */
    private fun checkStolenSerial(serial: UInt) {
        scope.launch {
            val stolen = stolenSerials.isStolen(serial)
            updateUi {
                if (it.de1MachineInfo[MmrRegister.SerialNumber] == serial) it.copy(de1Device = it.de1Device.copy(serialStolen = stolen)) else it
            }
        }
    }

    // ── The shot start, the desired profile and the stop targets ─────────────

    fun afterFirmwareRelease() {
        if (!de1Ready()) return
        appendLog("Firmware: link released — running the connect setup")
        readMachineInfo()
        sweepRunner.onReady()
    }

    /**
     * Push the profile on screen into the core, which takes the stop targets
     * from it (`DESIGN.md` §3.10): the yield is the Quick-Controls dial's, else
     * the profile's, and the volume limit is the profile's. Safe while
     * disconnected — pure core state, no BLE.
     */
    fun pushStopTargets(s: MainUiState = effectiveState()) {
        // On a remote, a hub's custom profile this library lacks is the overlay.
        val active = s.activeProfile()
        // The active profile itself: the core latches its beverage type (a
        // cleaning run must never be recorded as a shot — review #40) and its
        // per-step weight exits (issue 11). Pushed alongside the stop targets —
        // on select, startup restore, every DE1 (re)connect and every shot
        // start — not only on upload, because activation can skip the upload:
        // after an app restart the DE1 still holds the profile and startShot
        // skips it on the fingerprint match.
        pushActiveProfile(
            activeCremaJson = active?.id?.let { profileJson(it) } ?: s.mirroredProfileJson,
            toWire = ::cremaProfileToWire,
            setActiveProfile = { bridge.setActiveProfile(it) },
            log = { appendLog(it) },
        )
        // The desired profile carries the yield and the volume limit; the
        // projection is re-read now for the settings, and again once the core
        // has the profile.
        pushDesiredProfile(s)
        refreshStopTargetProjection()
    }

    /**
     * Re-read the core's stop-target projection into the snapshot.
     *
     * The core pushes `StopTargetsArmed` on every change, but only from the
     * scale-reading and telemetry paths — so with nothing connected there is no
     * beat to ride. This covers that: called wherever the shell itself changes
     * an input, which is the one moment it knows the picture moved.
     */
    // ── This cup (#659, #662) ────────────────────────────────────────────────

    /** Settings › Brew defaults, as the core's `BrewDefaults`: the level under
     *  a profile, and what Brew shows with none (never 18 g, × 2, 93 °C). */
    private fun brewDefaults(s: MainUiState = uiState()): BrewDefaults = s.brewDefaults()

    private fun nowMs(): ULong = SystemClock.elapsedRealtime().toULong()

    /** When the running shot started, on the notification clock; null between shots. */
    /** The at-start context frozen on ShotStarted for the capture's line (#872). */
    private var shotStartContext: coffee.crema.core.ShotStartContext? = null
    /** What the running shot was as it started ([shotStartClaim]); null when this device didn't see it start. */
    private var shotStartClaim: ShotStartClaim? = null

    private var shotStartedAtElapsed: Long? = null
    private fun wallMs(): ULong = System.currentTimeMillis().toULong()

    /** The last of this cup's changes on its way to the core. */
    private var cupWork: kotlinx.coroutines.Job? = null

    /** A change of this cup is on its way to the core. */
    val cupChangesWait: Boolean get() = cupWork?.isActive == true

    /** The core has this cup's changes so far: a Start tapped after one runs with it. At once with none on its way. */
    suspend fun cupChangesIn() { cupWork?.takeIf { it.isActive }?.join() }

    /** Run a cup call on the lane, apply its output, and read the next cup.
     *  One that [changes] the cup says why, when the core refused it. */
    private fun cupCall(label: String, onOutput: ((String) -> Unit)? = null, applied: () -> Unit = {}, changes: Boolean = false, call: () -> String) {
        val links = lane.currentLinks() // as asked: a later link gets none of it
        cupWork = scope.launch(lane.dispatcher) {
            val raw = runCatching(call).getOrElse {
                appendLog("$label failed: ${it.message}")
                return@launch
            }
            lane.applyJson(raw, links)
            applied()
            refreshCupOnLane()
            if (changes && changedNothing(raw)) cupChangeRefusal()?.let(notify)
            scope.launch {
                refreshStopTargetProjection()
                onOutput?.invoke(raw)
            }
        }
    }

    /** Whether a `CoreOutput` JSON has no event. */
    private fun changedNothing(raw: String): Boolean =
        runCatching { json.parseToJsonElement(raw).jsonObject["events"]?.jsonArray.isNullOrEmpty() }.getOrDefault(false)

    /** Why this cup's dose and yield can't change now (a recipe's shot has started, #1494); null when they can. */
    fun cupChangeRefusal(): String? = bridge.cupChangeRefusal()

    /** This cup's values are a recipe's one shot's, not a profile's (#1494): its Undo is the core's alone. */
    fun cupIsRecipes(): Boolean = bridge.cupIsRecipes()

    /** Why a peer's dial or reset of this cup is refused now ([MachineActions.remoteCupRefusal]). */
    fun remoteCupRefusal(): String? = bridge.remoteCupRefusal()

    /** Set ([value]) or clear (null, ↺) one of this cup's values in the core,
     *  one value at a time. The device holding the machine only. */
    fun setCupValue(field: CupField, value: Double?) =
        cupCall("Set ${field.string}", changes = true) { bridge.setCupValue(field.string, value?.toFloat(), nowMs(), wallMs()) }

    /** Reset all of this cup's changes (with Undo). */
    fun resetCup() = cupCall("Reset this cup", changes = true) { bridge.resetCup(nowMs()) }

    /** Restore all of what the last cup end cleared, or nothing: [onDone] gets
     *  the core's reason then. A Save's Undo passes the profile
     *  body it put back ([restoredProfileJson]), made the desired profile
     *  first, so the restored cup isn't judged against the saved one. */
    fun undoCupEnd(restoredProfileJson: String? = null, onDone: (refused: CupUndoRefusal?) -> Unit = {}) {
        var refused: CupUndoRefusal? = null
        cupCall("Undo the cup end", onOutput = { onDone(refused) }) {
            restoredProfileJson?.let { setDesiredOnLane(it, null) }
            val now = nowMs()
            refused = json.decodeFromString(CupUndoRefusal.serializer().nullable, bridge.cupUndoRefusalJson(now))
            bridge.undoCupEnd(now)
        }
    }

    /** The `g | 1:x` toggle (#662): this cup's yield in [mode], keeping the number. */
    fun setCupYieldMode(mode: coffee.crema.core.YieldMode) = cupCall("Set the yield mode", changes = true) {
        bridge.setCupYieldMode(mode.string, json.encodeToString(BrewDefaults.serializer(), brewDefaults()), nowMs(), wallMs())
    }

    /** The profile last made the desired one, and the one before it (a pick's Undo). */
    private var desiredProfileId: String? = null
    private var pickedFrom: String? = null
    /** A pick of another profile is being sent to the core (on the lane):
     *  the cup end it causes offers the pick's Undo. */
    private var sendingProfile = false
    private var pickedName: String = ""
    private var pickUndoSeq = 0L
    /** The pick whose message offers Undo, and what was picked before it. */
    private class PickBack(val seq: Long, val profileId: String? = null, val recipeId: String? = null)
    private var pickUndo: PickBack? = null

    /** The recipe a pick is leaving (null: a profile) and what was picked, while the core is told (on the lane). */
    private var recipeLeft: Pair<String?, String>? = null
    private var pickedRecipe: String? = null
    /** The core was told what is picked since this launch. */
    private var pickTold = false

    /** The recipe whose typed dose a Save put in a copy: leaving it for that copy loses nothing. */
    @Volatile private var doseSavedFrom: String? = null
    fun brewDoseSavedAway(recipeId: String) { doseSavedFrom = recipeId }

    /**
     * Hand the core Brew's recipe [id], called [name], as [doc]; null for a
     * profile or none. [shotProfiles] is what an arm would freeze for its
     * Shot steps now: a run that hasn't started follows them (#1488). Null
     * before they are known.
     */
    fun pushPickedRecipe(id: String?, name: String, doc: String?, shotProfiles: String? = null) = cupCall("Picked recipe", applied = {
        recipeLeft = null
        updateUi { it.copy(recipeRun = it.recipeRun.copy(pickRev = it.recipeRun.pickRev + 1)) }
    }) {
        val before = pickedRecipe
        val left = pickTold && before != id
        val saved = before != null && doseSavedFrom == before
        if (before != null && before != id) doseSavedFrom = null
        pickedRecipe = id
        pickTold = true
        recipeLeft = if (left && !saved && uiState().mirror == null) before to name else null
        bridge.setPickedRecipe(doc, shotProfiles, nowMs())
    }

    /** Type this cup's dose for the hand brew of [recipeId] (#1215); null ends it. [refused] gets the core's words. */
    fun setBrewDose(recipeId: String, g: Double?, keepWater: Boolean?, refused: (String) -> Unit, done: () -> Unit = {}) {
        val request = kotlinx.serialization.json.buildJsonObject {
            put("recipeId", kotlinx.serialization.json.JsonPrimitive(recipeId))
            g?.let { put("g", kotlinx.serialization.json.JsonPrimitive(it)) }
            keepWater?.let { put("keepWater", kotlinx.serialization.json.JsonPrimitive(it)) }
        }
        cupCall("Set the brew's dose", onOutput = { done() }) {
            try {
                bridge.setBrewDose(request.toString(), nowMs(), wallMs())
            } catch (e: coffee.crema.core.CremaException.Failed) {
                scope.launch { refused(e.message ?: "The dose couldn’t change") }
                throw e
            }
        }
    }

    /** Change Shot step [stepId] of [recipeId] for this cup (#1494). [refused] gets the core's words. */
    fun setRecipeShot(recipeId: String, stepId: String, set: coffee.crema.core.RelayShotStepSet, refused: (String) -> Unit) {
        fun value(field: CupField, v: Double?) = listOf("field" to kotlinx.serialization.json.JsonPrimitive(field.string)) +
            listOfNotNull(v?.let { "value" to kotlinx.serialization.json.JsonPrimitive(it) })
        val change = when (set) {
            is coffee.crema.core.RelayShotStepSet.Dose -> value(CupField.Dose, set.tenthsG?.let { it.toInt() / 10.0 })
            is coffee.crema.core.RelayShotStepSet.Yield -> value(CupField.Yield, set.tenthsG?.let { it.toInt() / 10.0 })
            is coffee.crema.core.RelayShotStepSet.Ratio -> value(CupField.Ratio, set.hundredths.toInt() / 100.0)
            is coffee.crema.core.RelayShotStepSet.KeepYield -> listOf("keepYield" to kotlinx.serialization.json.JsonPrimitive(set.keep))
            coffee.crema.core.RelayShotStepSet.Reset -> return resetCup()
        }
        val request = JsonObject(
            mapOf(
                "recipeId" to kotlinx.serialization.json.JsonPrimitive(recipeId),
                "stepId" to kotlinx.serialization.json.JsonPrimitive(stepId),
            ) + change,
        )
        cupCall("Set the recipe's shot") {
            try {
                bridge.setRecipeShot(request.toString(), nowMs(), wallMs())
            } catch (e: coffee.crema.core.CremaException.Failed) {
                scope.launch { refused(e.message ?: "The shot couldn’t change") }
                throw e
            }
        }
    }

    /** An editor of this cup's values opened (#1494): water that would start by itself waits. */
    fun recipeEditorOpened() = cupCall("Opened an editor") { bridge.recipeEditorOpened(nowMs()) }

    /**
     * A pick that cleared this cup's changes says so, with Undo (#662): the
     * core's line ("Blooming · this cup's 40 g, 94 °C cleared"). On the lane.
     */
    private fun offerPickUndo(name: String, ended: CupChanges, back: PickBack, brewG: Float? = null, steam: JsonElement? = null) {
        val s = uiState()
        val input = coffee.crema.core.CupClearedInput(
            profileName = name,
            ended = ended,
            brewG = brewG,
            steam = steam,
            tempUnit = s.tempUnit,
            weightUnit = s.weightUnit,
        )
        val line = runCatching {
            json.decodeFromString(
                coffee.crema.core.CupClearedLine.serializer(),
                coffee.crema.core.cupClearedLineJson(json.encodeToString(coffee.crema.core.CupClearedInput.serializer(), input)),
            ).line
        }.getOrNull() ?: return
        pickUndo = back
        updateUi { it.copy(cupPickUndo = UndoNotice(line, back.seq)) }
    }

    /** Undo the pick [seq]: put the cleared set back, and pick the profile
     *  ([pick]) or recipe ([pickRecipe]) before it again, where the set applies. */
    fun undoPick(seq: Long, pick: (String) -> Unit, pickRecipe: (String) -> Unit) {
        val back = pickUndo?.takeIf { it.seq == seq } ?: return
        pickUndo = null
        updateUi { st -> if (st.cupPickUndo?.seq == seq) st.copy(cupPickUndo = null) else st }
        // What was picked before comes back only with its cup: past the window,
        // or after a change since, nothing does and the pick stays (#806 review).
        undoCupEnd { refused -> if (refused != null) notify(refused.message) else back.recipeId?.let(pickRecipe) ?: back.profileId?.let(pick) }
    }

    /** A pick is undone by its own message: the cup it cleared comes back with it (#1494). */
    fun undoPickedCup() {
        if (pickUndo == null) return
        pickUndo = null
        updateUi { it.copy(cupPickUndo = null) }
        undoCupEnd()
    }

    /** The pick [seq]'s message went without Undo. */
    fun consumePickUndo(seq: Long) {
        if (pickUndo?.seq == seq) pickUndo = null
        updateUi { st -> if (st.cupPickUndo?.seq == seq) st.copy(cupPickUndo = null) else st }
    }

    /** A Save wrote this cup's changes to [savedJson] (the profile as
     *  written): the core ends the cup and takes the profile in one step. */
    fun cupSaved(savedJson: String?) = cupCall("Save this cup") { bridge.cupSaved(savedJson, nowMs()) }

    /** [cupSaved], keeping what was set after the Save read this cup as [wrote]. */
    fun cupSaved(savedJson: String, wrote: CupChanges) {
        var since: CupChanges? = null
        cupCall("Save this cup", onOutput = { since?.let(::adjustCup) }) {
            since = coreCup()?.let { MainUiState(resolvedCup = it).cupChanges().changedSince(wrote) }
            bridge.cupSaved(savedJson, nowMs())
        }
    }

    /** A paired remote's relayed cup change (`AdjustCup`, #663): the core
     *  sets each value it carries as this device's Brew screen would. */
    fun adjustCup(changes: CupChanges) = cupCall("Apply a remote's cup change") {
        bridge.adjustCup(json.encodeToString(CupChanges.serializer(), changes), nowMs(), wallMs())
    }

    /** Seed this cup from its saved blob at startup (null = none). */
    fun loadCup(blob: String?) = cupCall("Load this cup") { bridge.loadCupJson(blob, nowMs()) }

    /** Resume the session blob at startup (recipes-unified §3.14): the core's
     *  `session_resume`, on both clocks; a blob it can't take changes nothing. */
    fun resumeSession(blob: String) = cupCall("Resume the session") {
        bridge.sessionResume(blob, nowMs(), System.currentTimeMillis().toULong())
    }

    /** This cup as the core's JSON, for saving. */
    fun cupJson(): String = bridge.cupJson()

    /** The next cup with none of this cup's changes (the profile's own, or the
     *  defaults): what a remote's ↺ sends back. A pure core function. */
    /**
     * The "This cup" chip, its list and Brew's ready-card lines (#662), from
     * the core: the device holding the machine reads its own cup; a remote
     * words the hub's cup as mirrored here (no ended set, no day).
     */
    fun cupView(): coffee.crema.core.CupView? {
        val s = effectiveState()
        val view = s.brewGrindView()
        val bag = s.grindBag()
        val grind = if (bag != null && view.saveGrind != null) {
            coffee.crema.core.CupGrindInput(grind = view.display, bagName = bag.name, saved = view.saved, autoSaved = false)
        } else {
            null
        }
        val tz = java.util.TimeZone.getDefault().getOffset(System.currentTimeMillis()) / 60_000
        return runCatching {
            val out = if (uiState().mirror == null) {
                val request = coffee.crema.core.CupViewRequest(
                    defaults = brewDefaults(s), grind = grind, nowMs = System.currentTimeMillis(),
                    tzOffsetMin = tz, tempUnit = s.tempUnit, weightUnit = s.weightUnit,
                )
                bridge.cupView(json.encodeToString(coffee.crema.core.CupViewRequest.serializer(), request))
            } else {
                val cup = s.resolvedCup ?: return null
                // No grind line on a remote: the relay has no grind-only Save.
                val input = coffee.crema.core.CupViewInput(
                    cup = cup, grind = null, nowMs = System.currentTimeMillis(), tzOffsetMin = tz,
                    tempUnit = s.tempUnit, weightUnit = s.weightUnit,
                    brew = s.hubBrewInput(), hubSteam = s.steamMilk.view?.step,
                )
                coffee.crema.core.cupViewJson(json.encodeToString(coffee.crema.core.CupViewInput.serializer(), input))
            }
            json.decodeFromString(coffee.crema.core.CupView.serializer(), out)
        }.getOrNull()
    }

    fun belowCup(): ResolvedCup? {
        val s = effectiveState()
        val defaults = json.encodeToString(BrewDefaults.serializer(), brewDefaults(s))
        val profile = s.mirroredProfileJson?.takeIf { uiState().mirror != null }
            ?: s.activeProfile()?.id?.let { profileJson(it) } ?: s.mirroredProfileJson
        return runCatching {
            json.decodeFromString(
                ResolvedCup.serializer(),
                resolveCupJson("{\"profile\":${profile ?: "null"},\"defaults\":$defaults}"),
            )
        }.getOrNull()
    }

    /** Read the next cup again, on the lane. */
    fun refreshCup() {
        scope.launch(lane.dispatcher) { refreshCupOnLane() }
    }

    /** What a Save writes ([done]: the Done line's, of the cup that was made): read on the lane, after the cup changes queued on it. */
    suspend fun cupToSave(done: Boolean): BrewSaveCup =
        kotlinx.coroutines.withContext(lane.dispatcher) { BrewSaveCup(coreCup(), recipeToSave(done)) }

    private fun coreCup(): ResolvedCup? {
        val defaults = json.encodeToString(BrewDefaults.serializer(), brewDefaults())
        return runCatching { json.decodeFromString(ResolvedCup.serializer(), bridge.resolvedCupJson(defaults)) }.getOrNull()
    }

    /**
     * A shot starts, or with [poured] runs: what the core pulls it to when it
     * is a recipe's (#856), and whose curve the chart now draws. The core took
     * on the Shot step's own profile and targets to start it.
     */
    private fun readRecipeShot(poured: Boolean = false) {
        val run = uiState().recipeRun
        val runId = run.view?.runId?.takeIf { run.armedOrLive && run.pullsShot }
        val cup = if (runId != null && uiState().mirror == null) coreCup() else null
        updateUi { s ->
            val now = s.recipeRun.copy(shotCup = cup)
            s.copy(recipeRun = if (!poured) now else now.copy(
                shotRunId = runId,
                shotStepId = run.view?.takeIf { runId != null }?.activeStep()?.takeIf { it.kind == coffee.crema.core.StepKindName.Shot }?.id,
                discardedShotRunId = null,
            ))
        }
        if (cup != null) readStopTargets()
    }

    /** Read the next cup now: a remote's is worked out here (no core call
     *  waits), so its edit shows before the next tap reads it. */
    fun refreshCupNow() {
        if (uiState().mirror != null) refreshCupOnLane() else refreshCup()
    }

    /**
     * The next cup as the core resolves it, into [MainUiState.resolvedCup].
     * The device holding the machine reads its own core. A remote shows the
     * hub's resolved cup from the snapshot, with its sources (#663); while an
     * edit of its own is unanswered, it resolves the hub's changes with that
     * edit laid over them, over the profile it shows. Must run on the lane, or
     * on a remote on Main too ([refreshCupNow]).
     */
    private fun refreshCupOnLane() {
        readCupOnLane()
        onCupRead?.invoke()
    }

    /** What the next cup is made with was read again: the profile, the recipe or this cup changed. */
    @Volatile var onCupRead: (() -> Unit)? = null

    private fun readCupOnLane() {
        val read = cupReads.incrementAndGet()
        val s = effectiveState()
        val mirror = uiState().mirror
        // An accepted cup edit whose snapshot hasn't come yet: the cup shown stays (#806).
        if (mirror != null && mirror.cupHeld && coffee.crema.settings.Setting.BREW_PARAMS !in mirror.pending) return
        if (mirror != null && coffee.crema.settings.Setting.BREW_PARAMS !in mirror.pending) {
            mirror.snapshot?.cup?.resolved?.let { hub ->
                showCup(read, hub)
                return
            }
        }
        val defaults = json.encodeToString(BrewDefaults.serializer(), brewDefaults(s))
        val raw = runCatching {
            if (mirror == null) {
                bridge.resolvedCupJson(defaults)
            } else {
                val profile = s.mirroredProfileJson?.takeIf { uiState().mirror != null }
                    ?: s.activeProfile()?.id?.let { profileJson(it) } ?: s.mirroredProfileJson
                val changes = s.brewParams?.let { json.encodeToString(coffee.crema.core.CupChanges.serializer(), it) } ?: "{}"
                resolveCupJson("{\"changes\":$changes,\"profile\":${profile ?: "null"},\"defaults\":$defaults}")
            }
        }.getOrElse {
            appendLog("Reading the next cup failed: ${it.message}")
            return
        }
        val cup = runCatching { json.decodeFromString(ResolvedCup.serializer(), raw) }.getOrNull() ?: return
        val save = if (mirror == null) recipeToSave(false)?.let { coffee.crema.core.RecipeSaveTarget(it.name, it.changed, it.copy, it.recipeOnly) } else null
        val own = if (mirror == null) recipeCup() else RecipeCupValues()
        beforeCupShows?.invoke()
        showCup(read, cup, save, own)
    }

    /**
     * A remote reads its cup on the lane and, at a tap, on Main. One begun
     * before the tap can end after the tap's own: it would put the value from
     * before the tap back on screen, and the next tap would step from there.
     */
    private val cupReads = java.util.concurrent.atomic.AtomicLong()
    private var cupShown = 0L

    /** Show [cup], unless a later [read] than its own is shown, and in one step with it the recipe
     *  [save] writes to (none on a remote): Save's button never names the wrong owner for the cup. */
    @Synchronized private fun showCup(read: Long, cup: ResolvedCup, save: coffee.crema.core.RecipeSaveTarget? = null, own: RecipeCupValues = RecipeCupValues()) {
        if (read < cupShown) return
        cupShown = read
        updateUi { it.copy(resolvedCup = cup, recipeRun = it.recipeRun.copy(save = save, dose = own.dose, shot = own.shot, steam = own.steam)) }
    }

    /** Test seam: the cup is worked out and not shown yet, on the reading thread. */
    @androidx.annotation.VisibleForTesting
    @Volatile internal var beforeCupShows: (() -> Unit)? = null

    fun refreshStopTargetProjection() {
        // The target yield is also the hot-water ratio's basis.
        refreshHotWaterTarget()
        readStopTargets()
    }

    /** Quick Controls' yield dot (web's too): the weight target [on], or off until
     *  another profile is picked. Never the Stop on weight setting. The device
     *  holding the machine only. */
    fun setYieldTarget(on: Boolean) {
        if (uiState().mirror != null) return
        scope.launch(lane.dispatcher) {
            runCatching { bridge.setWeightTargetDisabled(!on) }
                .onFailure { appendLog("Set the yield target failed: ${it.message}") }
            scope.launch { refreshStopTargetProjection() }
        }
    }

    private fun coreStopTargets(): kotlinx.serialization.json.JsonObject? =
        runCatching { json.parseToJsonElement(bridge.stopTargetsProjection()).jsonObject }.getOrNull()

    private fun kotlinx.serialization.json.JsonObject.yieldDotOff(): Boolean =
        this["weightTargetDisabled"]?.jsonPrimitive?.booleanOrNull ?: false

    private fun readStopTargets() {
        val o = coreStopTargets() ?: return
        runCatching {
            fun f(k: String) = o[k]?.jsonPrimitive?.floatOrNull
            updateUi { it.copy(stopTargets = StopTargetsView(
                weightG = f("weight"),
                volumeMl = f("volume"),
                maxTimeS = f("maxTime"),
                armed = o["armed"]?.jsonPrimitive?.booleanOrNull ?: false,
                weightConfiguredG = f("weightConfigured"),
                weightBlocked = o["weightBlocked"]?.jsonPrimitive?.contentOrNull,
                weightBlockedNote = o["weightBlockedNote"]?.jsonPrimitive?.contentOrNull,
                weightTargetDisabled = o.yieldDotOff(),
            )) }
        }.onFailure { appendLog("Stop-target projection parse failed: ${it.message}") }
    }

    /** [startShot]'s body on the device holding the machine (also a mirror's
     *  relayed start): the core runs the whole start (F16, `shot_start.rs`) —
     *  the profile sync wait, the firmware's profile-download guard, the
     *  optional pre-flush and Espresso — and refuses one that can't start,
     *  with the reason for whoever asked. A shot not [tappedHere] never leads
     *  to the hot water after it (#864). */
    fun applyStartShot(tappedHere: Boolean): CommandOutcome {
        val s = uiState()
        val cremaJson = s.activeProfileId?.let { profileJson(it) }
            ?: return CommandOutcome.Refused("Can\u2019t start shot \u2014 no profile selected")
        // The core's stop targets and flags are current before the shot arms
        // its AutoStop (a profile restored at startup never went through
        // setActiveProfile; a DE1 reconnect re-created the core).
        pushStopTargets()
        runCatching { bridge.setAutoTare(s.autoTare) }
            .onFailure { appendLog("Re-assert auto-tare failed: ${it.message}") }
        runCatching { bridge.setStopOnWeight(s.stopOnWeight) }
            .onFailure { appendLog("Re-assert stop-on-weight failed: ${it.message}") }
        runCatching { bridge.setVolumeStopWithScale(s.volumeStopWithScale) }
            .onFailure { appendLog("Re-assert volume-stop-with-scale failed: ${it.message}") }
        runCatching { bridge.setFlowEstimateStop(s.flowEstimateStop) }
            .onFailure { appendLog("Re-assert flow-estimate stop failed: ${it.message}") }
        pushStartSettings(s)
        // The start's own push supersedes every push still queued.
        desiredPushEpoch.incrementAndGet()
        val result = runCatching {
            json.decodeFromString(
                StartShotResult.serializer(),
                bridge.startShot(cremaJson, SystemClock.elapsedRealtime().toULong(), tappedHere, startProfiles()),
            )
        }.getOrElse {
            appendLog("Start shot failed: ${it.message}")
            return CommandOutcome.Refused("Can\u2019t start shot \u2014 profile conversion failed")
        }
        lane.deliver(result.output)
        // The start made its profile the desired one: the targets with it.
        refreshStopTargetProjection()
        if (result.accepted) {
            updateUi { it.copy(shotStartConnect = false) }
            return CommandOutcome.Accepted
        }
        if (result.refusal is StartRefusal.ScaleRequired) {
            // One recovery and its words, from the core (#637): reconnect the
            // remembered scale, else offer Connect on the status card.
            val notice = scaleRequiredNotice(scaleRemembered())
            val offer = notice.recovery == coffee.crema.core.ScaleRecovery.OfferConnect
            if (!offer) kickScaleReconnect()
            updateUi { it.copy(shotStartConnect = offer) }
            return CommandOutcome.Refused(notice.message)
        }
        updateUi { it.copy(shotStartConnect = false) }
        return CommandOutcome.Refused(result.message ?: "Shot not started")
    }

    /** Latch the start settings (pre-shot flush, require-scale, post-steam
     *  purge) in the core, which runs the start, the purge and the
     *  group-head banner (F16). */
    fun pushStartSettings(s: MainUiState = uiState()) {
        runCatching { bridge.setStartSettings(s.preFlush, s.requireScale, s.steamPurge) }
            .onFailure { appendLog("Set start settings failed: ${it.message}") }
    }

    /**
     * On the core lane: make the library [cremaJson] (null = no active
     * profile) with the Quick-Controls overrides [qcJson] the core's desired
     * profile (`setDesiredProfile`, this shell's only way to put a profile on
     * the DE1) and apply the output NOW — an upload the core's profile sync
     * started. Returns the sync's status, or null when the core can't read the
     * profile.
     */
    private fun setDesiredOnLane(cremaJson: String?, qcJson: String?): ProfileSyncStatus? {
        val links = lane.currentLinks()
        val sync = runCatching {
            json.decodeFromString(
                ProfileSyncOutput.serializer(),
                bridge.setDesiredProfile(cremaJson, qcJson, SystemClock.elapsedRealtime().toULong()),
            )
        }.getOrElse {
            appendLog("Setting the desired profile failed: ${it.message}")
            return null
        }
        lane.applyOutput(sync.output, links)
        if (sync.output.events.any { it is Event.DecodeError }) return null
        return sync.status
    }

    /**
     * The profile on screen — the active profile and its Quick-Controls
     * override — as the core's desired profile, which the stop targets come
     * from. Pushed on select, override change, startup restore, every DE1
     * connect and every shot start: the core's profile sync decides when to
     * upload. A remote pushes too, the hub's selection: its core is a
     * read-only mirror that never uploads, but it shows the hub's targets.
     */
    private fun pushDesiredProfile(s: MainUiState = effectiveState()) {
        // On a remote the hub's copy of its custom profile wins over this
        // library's (possibly out-of-date) one, as in [MachineConfigController.brewDial].
        val cremaJson = s.mirroredProfileJson?.takeIf { uiState().mirror != null }
            ?: s.activeProfile()?.id?.let { profileJson(it) } ?: s.mirroredProfileJson
        // The device holding the machine runs its own cup, in the core (#662).
        // A remote's read-only mirror shows the hub's changes from the
        // snapshot until the relay carries the cup (#663).
        val qcJson = if (uiState().mirror != null) s.brewParams?.let { json.encodeToString(coffee.crema.core.CupChanges.serializer(), it) } else null
        // Every push runs, in order, on the lane: the core waits for a dial
        // to rest (de1app's 0.5 s) before it uploads, on a WakeAt deadline,
        // so there is nothing to coalesce here. Cancelling a queued push for
        // a later one moved the profile change behind any cup edit queued
        // between them: the edit landed on the profile before, and the pick
        // then ended it (#950).
        val epoch = desiredPushEpoch.get()
        val pickedId = s.activeProfileId
        val pickedName = s.activeProfile()?.name ?: ""
        scope.launch(lane.dispatcher) {
            if (desiredPushEpoch.get() != epoch) return@launch
            pickedFrom = desiredProfileId
            this@MachineSessionController.pickedName = pickedName
            sendingProfile = pickedId != desiredProfileId
            try {
                setDesiredOnLane(cremaJson, qcJson)
            } finally {
                sendingProfile = false
            }
            desiredProfileId = pickedId
            refreshCupOnLane()
            // The targets came with it: re-read them on the UI side. A hub
            // tells its remotes after the cup is read again, so a snapshot
            // never carries the profile before's cup (#751 review).
            scope.launch {
                refreshStopTargetProjection()
                if (uiState().mirror == null) pushConfig()
            }
        }
    }

    /**
     * The core made [stored]'s profile the desired one, its cup read already:
     * the store tells the remotes, whose snapshot has both. On Main, as a
     * person's pick is, so the two never mix.
     */
    private fun adoptSelection(stored: coffee.crema.core.StoredBrewSelection) {
        if (!storeSelection(stored)) return
        // A later pick's Undo goes back to this one.
        lane.post { desiredProfileId = stored.activeProfileId }
        refreshStopTargetProjection()
    }

    /** A DE1 disconnect closed the session: stop the in-flight connect-time
     *  register sweep, drop the pending gated-start, and clear the live
     *  telemetry + machine identity so the Brew/Settings surfaces show "—"
     *  for the next connection rather than freezing on the last machine's
     *  values. Wired as [ConnectionController]'s onDe1SessionClosed. */
    fun clearDe1SessionUi() {
        endMachineInfo()
        // A pending start ends in the core on the drop (Decenza cancels its
        // deferred start on disconnect too).
        updateUi { it.copy(
            machineState = null,
            machineStateName = null,
            machineSubstate = null,
            shotPhase = null,
            shotFrame = 0,
            shotSteps = emptyList(),
            shotInProgress = false,
            flowStarting = false,
            // Drop the machine identity / register readouts so the Settings
            // machine rows clear to "—" for the next connection rather than
            // freezing on the last machine's values. The firmware label and
            // line frequency clear too (line freq is re-read on next connect).
            de1Device = it.de1Device.copy(
                de1Firmware = null,
                de1MachineInfo = emptyMap(),
                serialStolen = false,
                lineFreqHz = null,
            ),
            // The pin stays (#651): it is the user's, and the core keeps it.
            profileUploading = false,
            profileUploadProgress = null,
            // The curve goes below.
            recipeRun = it.recipeRun.copy(shotRunId = null, discardedShotRunId = null),
        ) }
        // Drop the live telemetry so the Brew cards clear to "—" for the next
        // connection rather than freezing on the last machine's values. After
        // the state: a sample landing between the two can't add to a shot
        // that has ended, and this clear still wipes it.
        updateLive { it.copy(
            pressure = null,
            flow = null,
            headTemp = null,
            mixTemp = null,
            steamTemp = null,
            dispensedVolume = null,
            shotVolume = null,
            resistance = null,
            resistanceWeight = null,
            shotElapsedMs = 0,
            shotTelemetry = emptyList(),
            buttonStopAtMs = null,
            waterLevelMm = null,
        ) }
    }

    /** A user's machine request (a control, or one relayed from a peer). The
     *  core cancels a pending shot start with it (05 F2, F16): a Stop, or
     *  another mode, during the sync or the pre-flush never ends in Espresso.
     *  Why the core refused it, or null; its event says so here. */
    fun applyMachineState(state: MachineRequest): String? {
        if (state == MachineRequest.SLEEP) markAppSleepRequest()
        val flow = when (state) {
            MachineRequest.STEAM -> MachineState.Steam
            MachineRequest.HOT_WATER -> MachineState.HotWater
            MachineRequest.FLUSH -> MachineState.HotWaterRinse
            else -> null
        }
        // Before the write: its output may already end the wait. A remote's core watches none.
        updateUi { it.copy(flowStarting = flow != null && it.mirror == null && it.machineStateName != flow) }
        val raw = writeMachineState(state, asked = Asked.STATE) ?: return null
        val refused = runCatching { json.decodeFromString(CoreOutput.serializer(), raw) }
            .getOrNull()?.events?.firstNotNullOfOrNull { it as? Event.MachineRequestRefused }?.content
        return refused?.let { machineRequestRefusalText(it.state, it.reason) }
    }

    /** A user's Wake, here or from a peer: the core's one-way wake (#1301).
     *  False when the DE1 is already awake. */
    fun applyWake(): Boolean {
        val answer = runCatching { bridge.requestWake() }.getOrElse {
            appendLog("requestWake failed: ${it.message}")
            return true
        }
        lane.deliver(answer.output)
        return answer.outcome != coffee.crema.core.HeadlessOutcome.ALREADY_THERE
    }

    /** The asked-for flow never began. One that did, or a new link, ends the wait with its state report. */
    private fun flowNotStarting() = updateUi { it.copy(flowStarting = false) }

    /** The machine write behind [requestMachineState], also used by the shot
     *  start's own steps and the auto-purge, which must not cancel the start.
     *  Never relayed: an automated write on a mirror is not a user's intent,
     *  and the primary would run it as one (a relayed Flush cancels its
     *  pending start). A mirror's read-only core drops the write. */
    private fun writeMachineState(state: MachineRequest, asked: Asked? = null): String? {
        val raw = runCatching { bridge.requestMachineState(state) }.getOrElse {
            appendLog("requestMachineState failed: ${it.message}")
            return null
        }
        lane.deliver(raw, asked = asked)
        return raw
    }

    /**
     * Sleep-on-quit's write. NOT [sleep]: that routes through the core lane
     * and its command path, both on [scope], which is already
     * cancelled when [onCleared] fires the quit. The core output is computed
     * synchronously here and its DE1 writes go out on [ProcessScope], bounded
     * by [QUIT_WRITE_BUDGET_MS]. The result is true only when every write
     * completed on a live link, so [QuitSleep]'s latch re-arms otherwise.
     * The output's events are dropped: the UI they would update is going away.
     * [presence] marks the sleep as the app's before calling this.
     */
    fun launchQuitSleepWrite(): Deferred<Boolean> {
        val writes = runCatching {
            json.decodeFromString(CoreOutput.serializer(), bridge.requestMachineState(MachineRequest.SLEEP))
                .commands.filterIsInstance<Command.WriteCharacteristic>()
        }.getOrElse {
            Log.w("QuitSleep", "sleep request failed", it)
            emptyList()
        }
        if (de1Address() == null) return CompletableDeferred(false)
        return ProcessScope.main.async(currentDe1Link()) {
            sendQuitWrites(
                writes.map { cmd ->
                    suspend {
                        writeDe1(cmd.content.target, cmd.content.data.map { it.toByte() }.toByteArray())
                    }
                },
                QUIT_WRITE_BUDGET_MS,
            ).also { sent -> Log.i("QuitSleep", if (sent) "sleep write sent" else "sleep write did not go out") }
        }
    }

    /**
     * Read the DE1's identity + service registers once a connection is READY.
     * Each [CremaBridge.readMmr] emits a `Command.WriteCharacteristic` read
     * request (the same shared command path the scale/state writes use); the
     * DE1 answers later on its MMR / version notify characteristics, surfacing
     * as `Event.MmrValue` / `Event.Firmware` folded into [MainUiState].
     *
     * Sequencing matters on real hardware: [De1BleManager] flips to READY the
     * moment the notification flows are *launched* (startObserving → launchIn),
     * not when their CCCD writes land — so firing all nine reads the instant we
     * see READY races the subscriptions and the DE1's notify replies get
     * dropped, stranding firmware / heater-voltage on "—". So we mirror the web
     * connect program: let the subscriptions settle, issue the reads serially
     * with a small gap (web uses concurrency:1), and re-read until the
     * user-visible identity (firmware + heater voltage) has answered or the
     * attempt budget is spent. Reads are idempotent — a re-request re-answers.
     *
     * Also folds the two pure (no-BLE) core reads — the firmware build report
     * and the resolved line frequency — straight into the snapshot. Safe to
     * call while disconnected: with no BLE link the read requests write nothing
     * and the pure reads still return; the UI just shows "—" until replies land.
     */
    /** Re-seed the machine registers Crema owns a preference for. The DE1 boots
     *  with its own firmware values and de1app rewrote these each connect, so
     *  without this the machine silently runs the firmware defaults (the
     *  constant-fan report, geota/crema#31). Safe to call any time — the writes
     *  route through [CoreLane.route], a no-op when disconnected. */
    fun seedMachineSettings(onReady: Boolean = true) {
        // One core-owned list (`CremaCore::connect_sweep`, web runs the same):
        // USB charger (Tablet charging setting), the user-presence feature flag
        // (FeatureFlags bit 0 — UserPresent pokes, sent on real activity by the
        // idle-sleep timer, only count with it set), fan threshold, de1app's
        // heater tweaks (phase-1 / phase-2 flow, hot-water idle temp, espresso
        // warm-up timeout, two-tap steam stop), the machine's own refill point
        // (geota/crema#47), the active profile's tank-temperature threshold,
        // the Quick-Controls steam / hot-water packet, steam flow, flush
        // time / temp, and steam eco last. de1app and Decenza re-send these on
        // every connect; the DE1 forgets them across power cycles.
        val ui = uiState()
        val tankTempC = ui.profiles.firstOrNull { it.id == ui.activeProfileId }?.tankTemperatureC ?: 0f
        val settings = ui.connectSweepSettings(tankTempC, batteryPercent())
        lane.route("Connect sweep") {
            // The notification clock (elapsedRealtime), like every core
            // timestamp: wall-clock ms pushed the core's clock decades ahead
            // and every watchdog compared against the wrong epoch.
            val settingsJson = json.encodeToString(ConnectSweepSettings.serializer(), settings)
            val now = SystemClock.elapsedRealtime().toULong()
            // Only the link's ready transition settles the profile sync (its
            // first sweep uploads the desired profile).
            if (onReady) bridge.connectSweep(settingsJson, now) else bridge.reapplyMachineSettings(settingsJson, now)
        }
    }

    /** The once-a-minute USB-charger check (Decenza `BatteryManager`) — see [ConnectSweepRunner]. */
    fun usbChargerTick() {
        if (firmwareHolds()) return // no charger writes into a flash (audit H2)
        lane.route("USB charger check") {
            bridge.usbChargerTick(uiState().usbChargingMode, batteryPercent()?.toUByte())
        }
    }

    /** The tablet battery, %, or null when the platform won't say. */
    private fun batteryPercent(): Int? = runCatching {
        val bm = app.getSystemService(Context.BATTERY_SERVICE) as BatteryManager
        bm.getIntProperty(BatteryManager.BATTERY_PROPERTY_CAPACITY).takeIf { it in 0..100 }
    }.getOrNull()

    /** The link is gone: what is left of its identity reads isn't the next one's. */
    fun endMachineInfo() {
        machineInfoJob?.cancel()
    }

    fun readMachineInfo() {
        // The core's identity table (web reads the same one): firmware build
        // first, then board, model, GHC, refill kit, serial, heater voltage,
        // flush temp and flow multiplier. The passes and pacing below stay
        // this shell's policy.
        val registers = coffee.crema.core.connectIdentityRegisters()
        machineInfoJob?.cancel()
        machineInfoJob = scope.launch {
            // Pacing/retry budget — generous enough for a real DE1's notify
            // round-trips, cheap because it stops as soon as identity lands.
            val settleMs = 400L     // let the just-launched CCCD writes go active
            val readGapMs = 40L     // keep ~one outstanding GATT op at a time
            val retryGapMs = 1_500L // wait for replies before re-reading gaps
            val attempts = 3
            delay(settleMs)
            for (attempt in 0 until attempts) {
                for (reg in registers) {
                    val raw = runCatching { bridge.readMmr(reg) }.getOrElse {
                        appendLog("Read MMR $reg failed: ${it.message}")
                        null
                    }
                    if (raw != null) lane.deliver(raw)
                    delay(readGapMs)
                }
                // Stop once the identity the UI actually shows has answered.
                if (uiState().de1Firmware != null &&
                    MmrRegister.HeaterVoltage in uiState().de1MachineInfo
                ) {
                    break
                }
                delay(retryGapMs)
            }
            // Pure reads — no BLE traffic. Resolved after the sweep so the line
            // frequency reflects whatever the sweep just brought in. The
            // firmware build report is logged; Settings classifies the live
            // build itself (FirmwareBuildCopy).
            runCatching { bridge.firmwareBuildReport() }.onSuccess { report ->
                appendLog("Firmware build: $report")
            }.onFailure { appendLog("Firmware build report failed: ${it.message}") }
            val freq = runCatching { bridge.lineFrequencyHz() }.getOrNull()
            updateUi { it.copy(de1Device = it.de1Device.copy(lineFreqHz = freq)) }
            markSetupDone()
        }
    }

    fun applyCancelMaintenance() {
        val raw = runCatching { bridge.cancelMaintenance() }.getOrElse {
            appendLog("cancelMaintenance failed: ${it.message}")
            return
        }
        lane.deliver(raw)
    }
}

/** What "Require scale to start" refusing a start shows and does (#637):
 *  the core's `scale_required_notice`, as web asks it. A failed call offers
 *  Connect with the core's usual words. */
internal fun scaleRequiredNotice(
    reconnectable: Boolean,
    core: (String) -> String = { coffee.crema.core.scaleRequiredNoticeJson(it) },
): coffee.crema.core.ScaleRequiredNotice = runCatching {
    noticeJson.decodeFromString(
        coffee.crema.core.ScaleRequiredNotice.serializer(),
        core(noticeJson.encodeToString(coffee.crema.core.ScaleRequiredInput.serializer(), coffee.crema.core.ScaleRequiredInput(reconnectable))),
    )
}.getOrElse {
    coffee.crema.core.ScaleRequiredNotice(coffee.crema.core.ScaleRecovery.OfferConnect, "Shot not started \u2014 connect a scale")
}

private val noticeJson = kotlinx.serialization.json.Json { ignoreUnknownKeys = true }

/** How far before a shot's start its capture reaches, as web's capture lead. */
private const val LEAD_BEFORE_SHOT_MS = 15_000L

/**
 * The capture's at-start context (#872) from the device's own state as a
 * shot starts: the active profile's name, the next cup the core resolved
 * (yield, brew temperature, pre-infusion) and the stop-on-weight and
 * auto-tare switches.
 */
internal fun shotStartContextOf(s: MainUiState): coffee.crema.core.ShotStartContext {
    val cup = s.resolvedCup
    return coffee.crema.core.ShotStartContext(
        profileName = s.activeProfile()?.name,
        yieldTarget = cup?.yieldG?.value?.toDouble(),
        brewTemp = cup?.brewTemp?.value?.toDouble(),
        preinfuseTarget = cup?.preinf?.value?.toDouble(),
        stopOnWeight = s.stopOnWeight,
        autoTare = s.autoTare,
    )
}
