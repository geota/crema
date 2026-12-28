package coffee.crema.ui.brewlog

import coffee.crema.core.ClockCounts
import coffee.crema.core.RunClock
import coffee.crema.core.StepClock
import kotlin.test.Test
import kotlin.test.assertEquals

/** The runner's clocks (web's `recipe-run.svelte.vitest.ts`, 45cea57df). */
class RecipeRunnerClockTest {
    private val run = RunClock(elapsedMs = 1_600, atMs = 10_000, running = true)
    private val step = StepClock(remainingMs = 38_400, atMs = 10_000, running = true, counts = ClockCounts.Down)

    @Test fun `the run clock and the step clock move together, even on a view newer than the ticker`() {
        // A stale now (before the anchor) holds both at the view's values.
        assertEquals(1_600, runClockAt(run, 8_000))
        assertEquals(38_400, stepClockAt(step, 8_000))
        assertEquals(runClockAt(run, 11_000) - 1_600, 38_400 - stepClockAt(step, 11_000))
        assertEquals(3_000, stepClockAt(step.copy(counts = ClockCounts.Up, remainingMs = 2_000), 11_000))
        assertEquals(0, stepClockAt(step, 60_000))
        assertEquals(1_600, runClockAt(run.copy(running = false), 60_000))
    }
}
