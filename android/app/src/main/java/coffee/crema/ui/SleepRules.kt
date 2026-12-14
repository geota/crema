package coffee.crema.ui

import coffee.crema.core.MmrRegister
import coffee.crema.core.MachineState

/** Sleep and its GoingToSleep run-up both count as "the machine is down". */
internal fun MachineState?.isAsleep(): Boolean =
    this == MachineState.Sleep || this == MachineState.GoingToSleep

/**
 * Does this machine-state report raise the screensaver?
 *
 * Only an *external* sleep does — a GHC tap, or the DE1's own sleep timer.
 * Three things must not:
 *  • a sleep the app itself asked for ([appAskedForSleep], the power button):
 *    it's a deliberate act, not an idle one. Raising the saver over it made
 *    manual sleep near-unusable — the next tap dismissed the saver and woke
 *    the machine straight back up;
 *  • the first report after connect ([prev] == null): connecting to an
 *    already-asleep DE1 must not hijack the UI (Decenza's startup grace);
 *  • a report that only re-states a sleep we're already in.
 *
 * [appAskedForSleep] is a lambda, and called last, because it *consumes* the
 * marker: it may only be spent on a real awake→asleep transition, never on
 * the unrelated state reports that can land between the write and the sleep.
 * Top-level + `internal` so the decision is pure and unit-testable without a
 * DE1 (the BLE round-trip that drives it isn't).
 */
internal fun shouldRaiseSaver(
    prev: MachineState?,
    next: MachineState,
    appAskedForSleep: () -> Boolean,
): Boolean {
    if (prev == null || !next.isAsleep() || prev.isAsleep()) return false
    return !appAskedForSleep()
}

/**
 * Whether this machine's sleep is one the app's idle timer sent: it went to
 * sleep within [windowMs] of the timer's Sleep ([lastIdleSleepAtMs], 0 =
 * none). Any other sleep (a GHC tap, the power button, the schedule, a quit,
 * one that was already in place at connect) is not, and a saver tap leaves
 * it alone ([saverTapWakes]).
 */
internal fun sleptByIdleTimer(lastIdleSleepAtMs: Long, nowMs: Long, windowMs: Long): Boolean =
    lastIdleSleepAtMs != 0L && nowMs - lastIdleSleepAtMs in 0 until windowMs

/**
 * Whether a tap on the screensaver also wakes the DE1: only with "Wake
 * machine with screensaver" on, the link up, the machine asleep, and the
 * sleep one the app's own idle timer sent ([sleptByIdleTimer]). A sleep
 * someone chose at the machine or in the app stays: dismissing the saver
 * only clears the screen.
 */
internal fun saverTapWakes(wakeWithSaver: Boolean, de1Ready: Boolean, state: MachineState?, idleTimerSleep: Boolean): Boolean =
    wakeWithSaver && de1Ready && state == MachineState.Sleep && idleTimerSleep

/**
 * Whether an AUTOMATIC sleep request (screensaver coupling, sleep-on-quit)
 * would be latched by the DE1 and fire right after the user refills the tank
 * instead of sleeping the machine now — firmware < 1357 (or unknown) in
 * Refill, or any Bengle in Refill (decaid 7a0b0c28 / f8cd9553). The rule
 * lives in core ([coffee.crema.core.sleepRequestLatchesInRefill]); [latches]
 * is injectable so the wiring is testable on the JVM without the native lib.
 */
internal fun sleepLatchesInRefill(s: MainUiState): Boolean =
    sleepLatchesInRefill(s.machineStateName, s.machineSubstate, s.de1MachineInfo)

/** [sleepLatchesInRefill] over the raw UI fields — the testable seam. */
internal fun sleepLatchesInRefill(
    state: MachineState?,
    substate: String?,
    machineInfo: Map<MmrRegister, UInt>,
    latches: (String, String, UInt?, UInt?) -> Boolean = { st, sub, fw, model ->
        coffee.crema.core.sleepRequestLatchesInRefill(st, sub, fw, model)
    },
): Boolean {
    if (state == null) return false
    return latches(
        state.string,
        substate ?: "",
        machineInfo[MmrRegister.FirmwareVersion],
        machineInfo[MmrRegister.MachineModel],
    )
}
