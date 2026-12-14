package coffee.crema.ui

import coffee.crema.core.MachineState
import kotlin.test.Test
import kotlin.test.assertFalse
import kotlin.test.assertTrue

/**
 * Pure-JVM tests for the saver tap's wake: only a sleep the app's own idle
 * timer sent is undone by a tap, and only with "Wake machine with
 * screensaver" on. A sleep someone chose (a GHC tap, the power button, the
 * schedule) or one already in place at connect stays asleep.
 */
class SaverTapWakeTest {
    @Test fun `a tap wakes only the idle timer's sleep, with the setting on and the link up`() {
        assertTrue(saverTapWakes(wakeWithSaver = true, de1Ready = true, state = MachineState.Sleep, idleTimerSleep = true))
        assertFalse(saverTapWakes(true, true, MachineState.Sleep, idleTimerSleep = false), "a GHC or app sleep stays")
        assertFalse(saverTapWakes(wakeWithSaver = false, de1Ready = true, state = MachineState.Sleep, idleTimerSleep = true), "the setting off")
        assertFalse(saverTapWakes(true, de1Ready = false, state = MachineState.Sleep, idleTimerSleep = true), "no link")
        assertFalse(saverTapWakes(true, true, MachineState.Idle, idleTimerSleep = true), "already awake")
        assertFalse(saverTapWakes(true, true, MachineState.GoingToSleep, idleTimerSleep = true), "still going to sleep")
        assertFalse(saverTapWakes(true, true, null, idleTimerSleep = true))
    }

    @Test fun `a sleep is the idle timer's only within the window after its Sleep`() {
        val window = 15_000L
        assertFalse(sleptByIdleTimer(lastIdleSleepAtMs = 0L, nowMs = 5_000L, windowMs = window), "the timer never sent one")
        assertTrue(sleptByIdleTimer(lastIdleSleepAtMs = 100_000L, nowMs = 100_000L, windowMs = window))
        assertTrue(sleptByIdleTimer(100_000L, 114_999L, window))
        assertFalse(sleptByIdleTimer(100_000L, 115_000L, window), "too long after: someone else's sleep")
        assertFalse(sleptByIdleTimer(100_000L, 99_000L, window), "a clock that went backwards")
    }
}
