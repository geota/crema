package coffee.crema.ui

import coffee.crema.core.ScreenHoldInput
import coffee.crema.core.IdleDisplayInput
import coffee.crema.core.IdleDisplayDecision
import kotlinx.coroutines.delay
import kotlinx.serialization.builtins.serializer

/*
 * "Keep screen on" (#615): whether Crema holds FLAG_KEEP_SCREEN_ON is the
 * core's `holds_screen`, the same rule web maps to its Screen Wake Lock. The
 * setting holds the screen while a shot, steam, hot water or a flush runs; a
 * live guided step, a firmware flash and the idle display policy hold it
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

/** Both display deadlines use elapsed time, never wall-clock or saver frames. */
fun idleDisplay(idleMs: Long, saverMin: Int, screenOffMin: Int?): IdleDisplayDecision = runCatching {
    val input = IdleDisplayInput(idleMs.coerceAtLeast(0), saverMin.coerceAtLeast(0).toUInt(), screenOffMin?.takeIf { it >= 0 }?.toUInt())
    coreJson.decodeFromString(
        IdleDisplayDecision.serializer(),
        coffee.crema.core.idleDisplayJson(coreJson.encodeToString(IdleDisplayInput.serializer(), input)),
    )
}.getOrDefault(IdleDisplayDecision(false, false, null))

/** Runs until the finite hold expires, or until new activity/settings cancel this job. */
internal suspend fun followIdleScreenHold(
    lastActivity: Long,
    screenOffMin: Int?,
    input: ScreenHoldInput,
    clock: () -> Long,
    apply: (Boolean) -> Unit,
) {
    while (true) {
        val decision = idleDisplay(clock() - lastActivity, 0, screenOffMin)
        apply(holdsScreen(input.copy(idleHoldsScreen = decision.idleHoldsScreen)))
        delay(decision.screenOffInMs ?: return)
    }
}

/** Wait for the original saver deadline. Activity or changed settings cancel
 * this job; the core still decides whether the screen-off deadline won.
 * Only a busy guard is retried, without restarting either idle clock. */
internal suspend fun followIdleScreensaver(
    lastActivity: Long,
    saverMin: Int,
    screenOffMin: Int?,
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
        if (!idleDisplay(now - lastActivity, saverMin, screenOffMin).saverDue) return
        if (!busy()) {
            show()
            return
        }
        delay(1_000L)
    }
}
