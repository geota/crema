package coffee.crema.ui

import coffee.crema.core.ScreenHoldInput
import coffee.crema.core.IdleDisplayInput
import coffee.crema.core.IdleDisplayDecision
import coffee.crema.core.KeepAwakeMode
import coffee.crema.core.KeepScreenAwake
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.first
import kotlinx.serialization.builtins.serializer

/*
 * "Keep screen on" (#615): whether Crema holds FLAG_KEEP_SCREEN_ON is the
 * core's `holds_screen`, the same rule web maps to its Screen Wake Lock. The
 * setting holds the screen while a shot, steam, hot water or a flush runs; a
 * live guided step, a firmware flash and "Keep screen awake" (X41) hold it
 * independently of that setting.
 */

/** The core's answer for [input]; a failed core call (never expected: the input is this app's own type) holds nothing. */
fun holdsScreen(input: ScreenHoldInput): Boolean = runCatching {
    coreJson.decodeFromString(
        Boolean.serializer(),
        coffee.crema.core.holdsScreenJson(coreJson.encodeToString(ScreenHoldInput.serializer(), input)),
    )
}.getOrDefault(false)

/**
 * The input for the state on screen. [firmwareFlashing] comes from the
 * firmware controller. Until recipes-unified's `run_holds().screen` lands, the
 * run's part is the guided brew's answer (#636).
 */
fun MainUiState.screenHoldInput(firmwareFlashing: Boolean, idleHoldsScreen: Boolean = false): ScreenHoldInput = ScreenHoldInput(
    settingOn = keepScreenOnBrew,
    shotRunning = shotInProgress,
    machineState = machineStateName,
    runHoldsScreen = guidedBrew.live &&
        coffee.crema.ui.brewlog.GuidedSetupRules.holdsScreenOn(guidedBrew.recipe, guidedBrew.stepIndex),
    firmwareFlashing = firmwareFlashing,
    idleHoldsScreen = idleHoldsScreen,
)

/** The saver and the "Keep screen awake" hold use elapsed time, never
 * wall-clock or saver frames (X41). */
fun idleDisplay(idleMs: Long, saverMin: Int, keepAwake: KeepScreenAwake, saverShowing: Boolean): IdleDisplayDecision = runCatching {
    val input = IdleDisplayInput(idleMs.coerceAtLeast(0), saverMin.coerceAtLeast(0).toUInt(), keepAwake, saverShowing)
    coreJson.decodeFromString(
        IdleDisplayDecision.serializer(),
        coffee.crema.core.idleDisplayJson(coreJson.encodeToString(IdleDisplayInput.serializer(), input)),
    )
}.getOrDefault(IdleDisplayDecision(false, false, null))

/** What the idle hold reads besides the activity clock. A change re-runs
 * [followIdleScreenHold]; the saver showing is how "Until the screensaver
 * starts" ends. */
data class IdleHoldPrefs(val saverMin: Int, val keepAwake: KeepScreenAwake, val saverShowing: Boolean)

/**
 * Follow the "Keep screen awake" hold without restarting on every touch.
 * While a timed hold runs, wait until its end, then read the latest activity:
 * it may have extended the hold. Once a timed hold ended, new activity renews
 * it immediately. The other choices change only with [prefs].
 */
internal suspend fun followIdleScreenHold(
    lastActivity: StateFlow<Long>,
    prefs: IdleHoldPrefs,
    input: ScreenHoldInput,
    clock: () -> Long,
    apply: (Boolean) -> Unit,
) {
    var applied: Boolean? = null
    while (true) {
        val activity = lastActivity.value
        val decision = idleDisplay(clock() - activity, prefs.saverMin, prefs.keepAwake, prefs.saverShowing)
        val keepOn = holdsScreen(input.copy(idleHoldsScreen = decision.idleHoldsScreen))
        if (keepOn != applied) {
            apply(keepOn)
            applied = keepOn
        }
        val remaining = decision.holdEndsInMs
        if (remaining != null) {
            delay(remaining)
        } else if (prefs.keepAwake.mode == KeepAwakeMode.Minutes) {
            // The time passed. StateFlow also catches an activity update
            // between our snapshot above and subscribing here.
            lastActivity.first { it != activity }
        } else {
            // Until the saver, Always or the device setting: activity cannot
            // change this decision, only [prefs] can.
            return
        }
    }
}

/** Wait for the saver deadline. Activity or changed settings cancel this
 * job; "Keep screen awake" never holds the saver back (X41: app, then saver,
 * then dark). Only a busy guard is retried, without restarting the idle clock. */
internal suspend fun followIdleScreensaver(
    lastActivity: Long,
    saverMin: Int,
    clock: () -> Long,
    busy: () -> Boolean,
    show: () -> Unit,
) {
    if (saverMin <= 0) return
    val deadline = lastActivity + saverMin.toLong() * 60_000L
    while (true) {
        val now = clock()
        if (now < deadline) {
            delay(deadline - now)
            continue
        }
        if (!busy()) {
            show()
            return
        }
        delay(1_000L)
    }
}
