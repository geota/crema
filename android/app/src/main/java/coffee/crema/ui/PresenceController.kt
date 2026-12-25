package coffee.crema.ui

import android.os.SystemClock
import android.util.Log
import coffee.crema.ble.De1BleManager
import coffee.crema.ble.companion.CompanionCoordinator
import coffee.crema.core.CremaBridge
import coffee.crema.core.Event
import coffee.crema.core.IdleActivity
import coffee.crema.core.MachineState
import coffee.crema.core.SaverBusyInput
import coffee.crema.core.SaverChange
import coffee.crema.core.SaverPresence
import coffee.crema.saver.saverBusy
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch

/** How long after a DE1 connects the one-time "nearby" setup waits — long
 *  enough for the machine state to arrive (it only runs on an idle machine). */
private const val NEARBY_SETUP_DELAY_MS = 5_000L

/** How long after the idle timer's Sleep a quit doesn't send another
 *  (BLE write → firmware → notify, plus a GoingToSleep dwell). */
private const val APP_SLEEP_WINDOW_MS = 15_000L

/**
 * Presence (MainViewModel breakup step 5): whether someone is at the machine
 * and what follows from it — the screensaver and its coupling to machine
 * sleep, the core's idle-sleep timer, sleep-on-quit, the app's foreground
 * state, and the companion "nearby" setup that lets the keep-alive restart
 * from the background.
 *
 * Registers its core-event handlers on [lane] as it is built. The saver half
 * of `MachineStateChanged` is [onMachineState], called from the VM's handler
 * before the new state is shown.
 */
internal class PresenceController(
    private val lane: CoreLane,
    private val bridge: CremaBridge,
    private val scope: CoroutineScope,
    private val uiState: () -> MainUiState,
    private val updateUi: ((MainUiState) -> MainUiState) -> Unit,
    private val appendLog: (String) -> Unit,
    private val notify: (String) -> Unit,
    private val persistPrefs: () -> Unit,
    /** A firmware flash holds the DE1 (no saver, no nearby setup, its Sleep isn't idleness). */
    private val firmwareHolds: () -> Boolean,
    /** The DE1 link is READY. */
    private val de1Ready: () -> Boolean,
    /** Wake the DE1 (the saver's coupled wake). */
    private val wake: () -> Unit,
    /** Sleep-on-quit's machine write, on the process scope. */
    private val quitSleepWrite: () -> Deferred<Boolean>,
    private val companion: CompanionCoordinator,
    private val connectionState: () -> ConnectionController.State,
    private val connectTo: (String) -> Unit,
    private val disconnect: () -> Unit,
    /** The keep-alive's CDM background-start exemption. */
    private val setBackgroundStartAllowed: (Boolean) -> Unit,
    /** Whether the session starts with the activity in front: false for a
     *  headless start (session-holder deep dive §7.2). */
    appInForeground: Boolean = true,
    /** The user's wake / sleep schedule as the core's `MachineSchedule` JSON. */
    private val scheduleJson: () -> String = { """{"enabled":false}""" },
    /** The keep-alive may need the fresh deadline on the first tick after a wake. */
    private val onIdleSleepTick: () -> Unit = {},
) {
    /** The idle-sleep timer's feed (see [IdleSleepRunner]): every input goes to
     *  the core with `elapsedRealtime`, and the output (the Sleep write, a
     *  throttled UserPresent poke on activity, events) routes like any other.
     *  Its tick is the core's one presence tick: the schedule (local and UTC
     *  time of the same instant, whose difference the core watches for DST),
     *  then the idle sleep, in the core's order (#1026 review 7). */
    private val idleSleep by lazy {
        IdleSleepRunner(
            scope = scope,
            clock = { SystemClock.elapsedRealtime() },
            feed = { input, now ->
                lane.route("Idle sleep") { bridge.idleSleep(idleSleepInputJson(input), now.toULong()) }
            },
            onTick = { now ->
                lane.route("Presence tick") {
                    val utc = System.currentTimeMillis()
                    bridge.presenceTick(ScheduleClock.localNowMs(utc), utc, now.toULong(), now.toULong())
                }
                onIdleSleepTick()
            },
        )
    }

    /** Monotonic ms of the idle timer's last Sleep send (0 = none) — so
     *  sleep-on-quit never doubles it ([quitSleepAllowed]). */
    @Volatile
    private var lastIdleSleepAtMs: Long = 0L


    /** Monotonic ms of the last user interaction (the screensaver's idle
     *  clock) — bumped by the activity's root touch interceptor and by machine
     *  transitions into active modes. */
    private val lastInteractionAtMs = MutableStateFlow(SystemClock.elapsedRealtime())
    val displayLastActivity = lastInteractionAtMs.asStateFlow()

    /** Whether the activity is started (visible). */
    @Volatile
    var appInForeground = appInForeground

    /** The core's saver rules (`de1_domain::SaverPresence`, #1088): which
     *  sleep raises the saver, which wake dismisses it, and whether a tap
     *  wakes the DE1 (#1077). It keeps the marks — the app's own sleep, the
     *  idle timer's Sleep, the schedule's wake — on the monotonic clock. */
    private val saver = SaverPresence()

    /** Test seam: the sleep the machine is in now is one the idle timer sent
     *  (only that one a saver tap undoes). */
    @androidx.annotation.VisibleForTesting
    internal val sleepIsIdleTimers: Boolean get() = saver.sleepIsIdleTimers()

    /** This instance's sleep-on-quit registration ([installQuitSleep]). */
    private var quitSleepRegistration: Any? = null

    /** The pending "nearby" setup after a DE1 connects (see [setUpNearby]). */
    private var nearbySetupJob: kotlinx.coroutines.Job? = null

    /** The address of a DE1 link the setup paused, to reconnect afterwards. */
    private var nearbyPausedAddress: String? = null

    init {
        lane.on<Event.IdleSleepRequested> {
            lastIdleSleepAtMs = SystemClock.elapsedRealtime()
            saver.idleSleepSent(lastIdleSleepAtMs.toULong())
            appendLog("Idle for ${uiState().idleSleepMin} min — putting the DE1 to sleep")
        }
        lane.on<Event.IdleSleepBlocked> { event ->
            appendLog(
                "Idle sleep due but waiting: ${event.content.reason}" +
                    (event.content.state?.let { " (${it.string})" } ?: ""),
            )
        }
        lane.on<Event.ScheduleDue> { event ->
            appendLog(if (event.content.action == coffee.crema.core.ScheduleAction.Wake) "Schedule — wake time" else "Schedule — sleep time")
        }
        lane.on<Event.ScheduleWoke> {
            // de1app `sent_scheduled_idle` (`machine.tcl:1255-1257`): the wake
            // that follows isn't someone at the machine.
            saver.scheduleWoke(SystemClock.elapsedRealtime().toULong())
            appendLog("Schedule — waking the DE1")
        }
        lane.on<Event.ScheduleSlept> {
            // An app sleep, like the power button: not idleness for the saver.
            markAppSleepRequest()
            appendLog("Schedule — putting the DE1 to sleep")
        }
    }

    // ── The scheduled wake / sleep ───────────────────────────────────────────

    /**
     * Hand the core the user's schedule (a no-op there when unchanged). Runs
     * with every settings push and on every schedule edit.
     */
    fun pushSchedule() {
        val schedule = scheduleJson()
        lane.route("Schedule") { bridge.setMachineSchedule(schedule, ScheduleClock.localNowMs()) }
    }

    // ── The idle-sleep timer ─────────────────────────────────────────────────

    /** The DE1 link came up or went. */
    fun linkIdleSleep(up: Boolean) = idleSleep.link(up)

    /** "Sleep after" changed (minutes, 0 = never): the timer restarts from now. */
    fun configureIdleSleep(minutes: Int) = idleSleep.configure(minutes)

    /** Activity for the idle-sleep timer (throttled, see [IdleSleepRunner.activity]). */
    fun idleActivity(activity: IdleActivity) = idleSleep.activity(activity)

    /** A screen / route change — activity for the idle-sleep timer. */
    fun noteNavigation() {
        noteDisplayActivity()
        idleSleep.activity(IdleActivity.Navigation)
    }

    /** Display-only activity, distinct from the DE1 sleep clock. */
    fun noteDisplayActivity() {
        lastInteractionAtMs.value = SystemClock.elapsedRealtime()
    }

    /** Bump the saver's idle clock and tell the idle-sleep timer (throttled to
     *  one a second, see [IdleSleepRunner.activity]). Called on every touch
     *  (MainActivity's root interceptor, Initial pass, never consumes). */
    fun noteUserInteraction() {
        noteDisplayActivity()
        idleSleep.activity(IdleActivity.Touch)
    }

    /** Back in the foreground: user presence. The saver's idle clock is bumped
     *  (so it doesn't fire seconds after a long absence) and the idle-sleep
     *  timer restarts. */
    fun noteForegroundReturn() {
        noteDisplayActivity()
        idleSleep.activity(IdleActivity.Foreground)
        // A foreground return is when a throttled tick catches up.
        idleSleep.tick()
    }

    // ── Sleep & screensaver ───────────────────────────────────────────────────

    /** A sleep the app asked for is deliberate, not idle: mark it so the
     *  Sleep state report that follows doesn't raise the screensaver. The
     *  core takes a sleep within 15 s of the mark for it, and spends the
     *  mark on the next awake→asleep transition only, so a write that never
     *  lands can't swallow a later external sleep. Both ends of a mirrored
     *  session (the secondary that tapped, the primary that writes) mark it. */
    fun markAppSleepRequest() {
        saver.appSleepRequested(SystemClock.elapsedRealtime().toULong())
    }

    /**
     * A machine state report, before it is shown ([prevState] is the state on
     * screen until now; [mode] = a steam / hot-water / flush mode).
     * Called from the VM's `MachineStateChanged` handler, on the core lane.
     */
    fun onMachineState(prevState: MachineState?, state: MachineState, mode: Boolean) {
        // Screensaver ↔ machine-sleep coupling, both directions, by the
        // core's rules (de1app gui.tcl:60-64; Decenza main.qml:3019-3027):
        //  • a LIVE *external* transition into Sleep/GoingToSleep (GHC
        //    tap or the machine's own timer) shows the saver — but not
        //    during a recipe run (#1400), not
        //    a sleep the app asked for ([markAppSleepRequest]: the power
        //    button is a deliberate act, not an idle one), not the first
        //    state report after connect (Decenza's startup grace), and not
        //    a firmware flash's own Sleep (audit L8);
        //  • the machine waking EXTERNALLY while the saver is up
        //    dismisses it (no wake() needed — it's already awake), unless
        //    the schedule woke it, and so does a shot, steam, hot water or a
        //    flush beginning, at the DE1 or from any app;
        //  • entering any active mode counts as user presence.
        // The core also notes whose sleep this is, for the saver tap ([dismissSaver]).
        val change = saver.machineState(
            prevState?.string,
            state.string,
            SystemClock.elapsedRealtime().toULong(),
            firmwareHolds(),
            uiState().runHoldsSaver(),
            uiState().saverVisible,
        )
        when (SaverChange.entries.firstOrNull { it.string == change }) {
            SaverChange.Raise -> updateUi { it.copy(saverVisible = true) }
            SaverChange.Dismiss -> {
                updateUi { it.copy(saverVisible = false) }
                noteDisplayActivity()
            }
            SaverChange.Keep, null -> Unit
        }
        // The saver's idle clock only — the core's idle-sleep timer sees
        // every machine state itself.
        if (mode || state == MachineState.Espresso) noteDisplayActivity()
    }

    /** Start the display-only saver on its idle deadline, never while the
     *  existing operation guards block it (de1app + Decenza). The independent
     *  machine sleep and schedule clocks retain their own cadences. */
    fun startScreensaverClock(ui: StateFlow<MainUiState>) {
        // The schedule and the idle sleep, one tick while Crema runs.
        idleSleep.start()
        // A recipe run that starts under the saver takes it down: on its first
        // pour, or on the hub this remote shows (#1400).
        scope.launch {
            ui.map { it.saverVisible && it.runHoldsSaver() }.distinctUntilChanged().filter { it }.collect {
                updateUi { it.copy(saverVisible = false) }
                noteDisplayActivity()
            }
        }
        scope.launch {
            val prefs = ui.map { it.screensaverAfterMin to it.saverVisible }
                .distinctUntilChanged()
            combine(lastInteractionAtMs, prefs) { last, settings -> last to settings }
                .collectLatest { (last, settings) ->
                    val (afterMin, visible) = settings
                    if (visible) return@collectLatest
                    followIdleScreensaver(
                        last, afterMin, SystemClock::elapsedRealtime,
                        busy = { machineBusyForSaver(uiState()) },
                        show = {
                            // A fresh touch or preference change may already
                            // have landed before the flow cancels this job.
                            val s = uiState()
                            if (lastInteractionAtMs.value == last &&
                                (s.screensaverAfterMin to s.saverVisible) == settings
                            ) showSaver()
                        },
                    )
                }
        }
    }

    /** Machine states / app work that must never be interrupted by the saver
     *  (the core's `saver_busy`). */
    private fun machineBusyForSaver(s: MainUiState): Boolean = saverBusy(
        SaverBusyInput(
            flashHolds = firmwareHolds(),
            shotRunning = s.shotInProgress,
            profileUploading = s.profileUploading,
            runHoldsSaver = s.runHoldsSaver(),
            machineState = s.machineStateName,
        ),
    )

    /** Show the saver. Display only: the machine sleeps on the idle-sleep
     *  timer ("Sleep after"), whatever the saver does. */
    private fun showSaver() {
        updateUi { it.copy(saverVisible = true) }
    }

    /** Tap-to-wake: dismiss the saver, re-arm the idle clock, and — when
     *  [MainUiState.wakeMachineWithSaver] is on — wake the DE1 if the app's
     *  own idle timer put it to sleep, so one tap undoes what the app did
     *  (the core's `SaverPresence::tap_wakes`). A sleep someone chose (a GHC
     *  tap, the power button, the schedule) stays: the tap only clears the
     *  overlay, and the power button wakes it when you mean to. With the
     *  setting off the tap never wakes. */
    fun dismissSaver() {
        noteUserInteraction()
        if (!uiState().saverVisible) return
        updateUi { it.copy(saverVisible = false) }
        val s = uiState()
        if (saver.tapWakes(s.wakeMachineWithSaver, de1Ready(), s.machineStateName?.string)) wake()
    }

    /** Install sleep-on-quit, once, from the VM's `init`; [clearQuitSleep]
     *  releases it in the VM's deferred teardown. */
    fun installQuitSleep() {
        // Sleep-on-quit (see [QuitSleep]): swiping the task from recents is
        // the one "I'm done" signal mere backgrounding never sends. Fired
        // from [QuitSleepService.onTaskRemoved]; every gate re-checks at
        // fire time — never mid-shot (idle only), and never from a
        // secondary (its sleep() would relay to the machine the primary is
        // still using).
        quitSleepRegistration = QuitSleep.install {
            val s = uiState()
            // "Not busy", not "exactly Idle": a machine that is heating,
            // running a calibration or simply hasn't reported a state yet is
            // still safe to sleep, and requiring MachineState.Idle silently
            // skipped those quits. The exclusions are the ones that must never
            // be cut off mid-way — the same set the screensaver refuses to
            // interrupt — plus an already-asleep machine (nothing to do).
            // ...and never a sleep the firmware would latch in Refill and
            // honour right after the next refill (firmware < 1357).
            val sleepable = !machineBusyForSaver(s) &&
                s.machineStateName != MachineState.Sleep &&
                s.machineStateName != MachineState.GoingToSleep &&
                !sleepLatchesInRefill(s)
            val primary = s.multiDevice.proxyRole != "secondary"
            // The idle timer may have sent Sleep moments ago (not yet
            // confirmed): don't send a second one.
            val notDoubled = quitSleepAllowed(lastIdleSleepAtMs, SystemClock.elapsedRealtime(), APP_SLEEP_WINDOW_MS)
            // Logcat, not appendLog: the in-app event log dies with the task.
            if (s.sleepOnQuit && sleepable && primary && notDoubled) {
                Log.i("QuitSleep", "quit while idle — putting the DE1 to sleep")
                markAppSleepRequest()
                quitSleepWrite()
            } else {
                Log.i(
                    "QuitSleep",
                    "quit — sleep skipped (on=${s.sleepOnQuit} state=${s.machineStateName} role=${s.multiDevice.proxyRole} idleSleepPending=${!notDoubled})",
                )
                null
            }
        }
    }

    /** Release this instance's sleep-on-quit registration. */
    fun clearQuitSleep() = QuitSleep.clear(quitSleepRegistration)

    // ── Companion-device presence (Android CDM) ─────────────────────────────

    /** The stored association id for a remembered address (see [coffee.crema.settings.COMPANION_ID_UNKNOWN]). */
    fun companionIdFor(address: String?): Int? {
        if (address == null || !companion.isAssociated(address)) return null
        return companion.associationId(address) ?: coffee.crema.settings.COMPANION_ID_UNKNOWN
    }

    /** Re-read the associations, restart presence observation, mirror into the UI. */
    fun refreshCompanion() {
        val cs = connectionState()
        val before = companion.associated.value
        runCatching { companion.refresh(listOf(cs.rememberedDe1Address, cs.rememberedScaleAddress)) }
        val associatedAny = companion.associated.value.isNotEmpty()
        updateUi {
            it.copy(
                de1Device = it.de1Device.copy(
                    companionSupported = companion.isSupported,
                    de1Companion = companion.isAssociated(cs.rememberedDe1Address),
                ),
                scales = it.scales.copy(cupScale = it.cupScale.copy(companion = companion.isAssociated(cs.rememberedScaleAddress))),
            )
        }
        // The CDM background-FGS-start exemption applies once an association exists.
        setBackgroundStartAllowed(associatedAny)
        if (companion.associated.value != before) persistPrefs()
    }

    /** Try the one-time "nearby" setup a few seconds after a DE1 connects. */
    fun scheduleNearbySetup() {
        if (!companion.isSupported) return
        nearbySetupJob?.cancel()
        nearbySetupJob = scope.launch {
            kotlinx.coroutines.delay(NEARBY_SETUP_DELAY_MS)
            setUpNearby(explicit = false)
        }
    }

    /**
     * Part of "Keep connected in the background": set up Android's "nearby"
     * association for the remembered DE1 once, so the keep-alive service can
     * restart from the background (after a power cut) and Crema hears when the
     * DE1 is back in range. Runs when the setting is turned on ([explicit]) and
     * a few seconds after a DE1 connects while it's on, until it's set up or
     * declined (an explicit turn-on tries again after a decline).
     *
     * Android finds the DE1 by its advertisement, which a connected DE1
     * doesn't send — the old "Set up" button searched forever for that reason —
     * so a live link is paused while the system's confirm is up and resumed
     * after. Only on an idle machine, on the primary device, and never while a
     * firmware flash holds the DE1.
     */
    fun setUpNearby(explicit: Boolean) {
        if (!companion.isSupported) return
        val s = uiState()
        if (!s.keepConnectedScreenOff || s.multiDevice.proxyRole == "secondary" || s.companionRequest != null) return
        val address = connectionState().rememberedDe1Address ?: return
        if (companion.isAssociated(address)) return
        if (!explicit && coffee.crema.ble.companion.normalizeAddress(address) in s.companionDeclined) return
        if (firmwareHolds()) return
        if (s.bleState == De1BleManager.State.READY) {
            val idle = s.machineStateName == MachineState.Idle || s.machineStateName == MachineState.Sleep
            if (!idle) return
            appendLog("Nearby: pausing the DE1 link so Android can find it")
            nearbyPausedAddress = address
            disconnect()
        }
        notify("Android will ask to confirm the DE1 once, so Crema can reconnect in the background")
        updateUi { it.copy(de1Device = it.de1Device.copy(companionRequest = coffee.crema.ble.companion.CompanionDevice.DE1)) }
    }

    /** Erase forgot the DE1: no "nearby" setup starts for it, and one already
     *  open neither reconnects it nor keeps its association ([onCompanionAssociated]). */
    fun cancelNearbySetup() {
        nearbySetupJob?.cancel()
        nearbySetupJob = null
        nearbyPausedAddress = null
        updateUi { it.copy(de1Device = it.de1Device.copy(companionRequest = null)) }
    }

    /** Reconnect the DE1 link the setup paused, if it paused one. */
    private fun resumeAfterNearby() {
        val address = nearbyPausedAddress ?: return
        nearbyPausedAddress = null
        connectTo(address)
    }

    /** The remembered address to associate for [device], or null. */
    fun companionTargetAddress(device: coffee.crema.ble.companion.CompanionDevice): String? {
        val cs = connectionState()
        return when (device) {
            coffee.crema.ble.companion.CompanionDevice.DE1 -> cs.rememberedDe1Address
            coffee.crema.ble.companion.CompanionDevice.SCALE -> cs.rememberedScaleAddress
        }
    }

    /** The system dialog created the association. */
    fun onCompanionAssociated(device: coffee.crema.ble.companion.CompanionDevice, address: String, id: Int?) {
        if (companionTargetAddress(device) == null) {
            // Forgotten while the system's dialog was open.
            companion.discard(address, id)
            updateUi { it.copy(de1Device = it.de1Device.copy(companionRequest = null)) }
            appendLog("Companion setup: the device was forgotten meanwhile")
            return
        }
        val observing = companion.onAssociated(address, id)
        updateUi { it.copy(de1Device = it.de1Device.copy(companionRequest = null)) }
        refreshCompanion()
        resumeAfterNearby()
        val name = if (device == coffee.crema.ble.companion.CompanionDevice.DE1) "the DE1" else "the scale"
        notify(
            if (observing) "Crema can now reconnect to $name in the background"
            else "Associated $name, but Android wouldn't watch for it — reconnecting as before",
        )
    }

    /** The association didn't happen (cancelled, not found, unsupported):
     *  reconnect a paused link, and don't ask again on connect (turning
     *  "Keep connected in the background" on again retries). */
    fun onCompanionSetupEnded(reason: String?) {
        val address = connectionState().rememberedDe1Address?.let { coffee.crema.ble.companion.normalizeAddress(it) }
        updateUi {
            it.copy(
                de1Device = it.de1Device.copy(
                    companionRequest = null,
                    companionDeclined = if (address == null) it.companionDeclined else (it.companionDeclined + address).distinct(),
                ),
            )
        }
        persistPrefs()
        resumeAfterNearby()
        reason?.let { appendLog("Companion setup: $it") }
    }

    /** Settings → "Remove": stop watching for the device and drop the association. */
    fun removeCompanion(device: coffee.crema.ble.companion.CompanionDevice) {
        companionTargetAddress(device)?.let { companion.remove(it) }
        refreshCompanion()
    }
}
