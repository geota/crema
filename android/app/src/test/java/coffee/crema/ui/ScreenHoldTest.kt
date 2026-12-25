package coffee.crema.ui

import coffee.crema.core.BrewRecipe
import coffee.crema.core.BrewStep
import coffee.crema.core.BrewStepKind
import coffee.crema.core.KeepAwakeMode
import coffee.crema.core.KeepScreenAwake
import coffee.crema.core.MachineState
import coffee.crema.core.StepAdvance
import org.junit.Test
import kotlin.test.assertFalse
import kotlin.test.assertTrue
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.launch
import kotlinx.coroutines.flow.MutableStateFlow
import kotlin.test.assertEquals

/**
 * "Keep screen on" (#615): MainActivity's FLAG_KEEP_SCREEN_ON is the core's
 * holds_screen over the state on screen. The rule's vectors run in
 * ConformanceTest; this checks the inputs Android collects.
 */
class ScreenHoldTest {
    private fun holds(ui: MainUiState, firmwareFlashing: Boolean = false) = holdsScreen(ui.screenHoldInput(firmwareFlashing))

    private fun recipe(stepS: Long) = BrewRecipe(
        id = "r", name = "Cold brew", method = "coldbrew", doseG = 60f, waterG = 600f,
        steps = listOf(BrewStep(kind = BrewStepKind.Steep, durationS = stepS, advance = StepAdvance.Manual)),
        createdAt = 1, updatedAt = 1,
    )

    @Test
    fun `the setting no longer holds an idle screen`() {
        assertFalse(holds(MainUiState(deviceSettings = DeviceSettingsUi(keepScreenOnBrew = true), machineStateName = MachineState.Idle)))
    }

    @Test
    fun `the setting holds the screen while the machine runs water`() {
        assertTrue(holds(MainUiState(deviceSettings = DeviceSettingsUi(keepScreenOnBrew = true), shotInProgress = true)))
        assertFalse(holds(MainUiState(deviceSettings = DeviceSettingsUi(keepScreenOnBrew = false), shotInProgress = true)))
        for (state in listOf(MachineState.Steam, MachineState.HotWater, MachineState.HotWaterRinse)) {
            assertTrue(holds(MainUiState(deviceSettings = DeviceSettingsUi(keepScreenOnBrew = true), machineStateName = state)), "$state")
            assertFalse(holds(MainUiState(deviceSettings = DeviceSettingsUi(keepScreenOnBrew = false), machineStateName = state)), "$state off")
        }
    }

    @Test
    fun `a live guided step and a flash hold it whatever the setting`() {
        val running = GuidedBrewUi(phase = "running", recipe = recipe(60))
        assertTrue(holds(MainUiState(guidedBrew = running)))
        assertFalse(holds(MainUiState(guidedBrew = running.copy(recipe = recipe(12 * 3600)))), "a long steep releases it")
        assertFalse(holds(MainUiState(guidedBrew = running.copy(phase = "done"))), "a finished brew releases it")
        assertTrue(holds(MainUiState(), firmwareFlashing = true))
        assertFalse(holds(MainUiState(saverVisible = true)))
        assertTrue(holdsScreen(MainUiState().screenHoldInput(false, idleHoldsScreen = true)))
        assertFalse(holds(MainUiState()))
    }
    private val minutes1 = IdleHoldPrefs(0, KeepScreenAwake(KeepAwakeMode.Minutes, 1u), false)

    @OptIn(kotlinx.coroutines.ExperimentalCoroutinesApi::class)
    @Test
    fun `a timed hold releases on the original deadline and renews on activity`() = runTest {
        val applied = mutableListOf<Boolean>()
        val input = MainUiState().screenHoldInput(false)
        val lastActivity = MutableStateFlow(0L)
        val job = launch { followIdleScreenHold(lastActivity, minutes1, input, { testScheduler.currentTime }, { applied.add(it) }) }
        runCurrent()
        // A burst of pointer events extends the deadline without reapplying.
        repeat(45) {
            advanceTimeBy(1_000)
            lastActivity.value = testScheduler.currentTime
            runCurrent()
        }
        advanceTimeBy(59_999)
        assertEquals(listOf(true), applied)
        advanceTimeBy(1)
        runCurrent()
        assertEquals(listOf(true, false), applied)

        // Once the timed hold ends, activity renews it immediately.
        lastActivity.value = testScheduler.currentTime
        runCurrent()
        assertEquals(listOf(true, false, true), applied)
        advanceTimeBy(60_000)
        runCurrent()
        assertEquals(listOf(true, false, true, false), applied)
        job.cancel()
    }

    @OptIn(kotlinx.coroutines.ExperimentalCoroutinesApi::class)
    @Test
    fun `until the saver, always and the device setting do not follow activity`() = runTest {
        val input = MainUiState().screenHoldInput(false)
        val untilSaver = KeepScreenAwake(KeepAwakeMode.UntilSaver, 30u)
        for ((prefs, expected) in listOf(
            IdleHoldPrefs(1, untilSaver, saverShowing = false) to true,
            IdleHoldPrefs(1, untilSaver, saverShowing = true) to false,
            IdleHoldPrefs(0, untilSaver, saverShowing = false) to false,
            IdleHoldPrefs(0, KeepScreenAwake(KeepAwakeMode.Always, 30u), false) to true,
            IdleHoldPrefs(1, KeepScreenAwake(KeepAwakeMode.Device, 30u), false) to false,
        )) {
            val applied = mutableListOf<Boolean>()
            val lastActivity = MutableStateFlow(testScheduler.currentTime)
            val job = launch { followIdleScreenHold(lastActivity, prefs, input, { testScheduler.currentTime }, { applied.add(it) }) }
            job.join()
            lastActivity.value += 1_000
            runCurrent()
            assertEquals(listOf(expected), applied, "$prefs")
        }
    }

    @OptIn(kotlinx.coroutines.ExperimentalCoroutinesApi::class)
    @Test
    fun `a timed hold shorter than the saver holds until the saver shows`() = runTest {
        val input = MainUiState().screenHoldInput(false)
        val prefs = IdleHoldPrefs(2, KeepScreenAwake(KeepAwakeMode.Minutes, 1u), saverShowing = false)
        val applied = mutableListOf<Boolean>()
        val lastActivity = MutableStateFlow(0L)
        val held = launch { followIdleScreenHold(lastActivity, prefs, input, { testScheduler.currentTime }, { applied.add(it) }) }
        // Past both the minute and the saver deadline, a busy guard keeps
        // the saver away: still held.
        advanceTimeBy(180_000)
        runCurrent()
        assertEquals(listOf(true), applied)
        held.cancel()
        // The saver shows (MainActivity re-runs with the new prefs): released.
        val released = launch { followIdleScreenHold(lastActivity, prefs.copy(saverShowing = true), input, { testScheduler.currentTime }, { applied.add(it) }) }
        runCurrent()
        assertEquals(listOf(true, false), applied)
        released.cancel()
    }

    @OptIn(kotlinx.coroutines.ExperimentalCoroutinesApi::class)
    @Test
    fun `the saver waits exactly until the most recent activity deadline`() = runTest {
        var shown = 0
        val first = launch { followIdleScreensaver(0, 1, { testScheduler.currentTime }, { false }) { shown++ } }
        runCurrent()
        advanceTimeBy(45_000)
        first.cancel()
        val last = testScheduler.currentTime
        launch { followIdleScreensaver(last, 1, { testScheduler.currentTime }, { false }) { shown++ } }
        runCurrent()
        advanceTimeBy(59_999)
        assertEquals(0, shown)
        advanceTimeBy(1)
        runCurrent()
        assertEquals(1, shown)
    }

    @Test
    fun `a saver set to Never does not start`() = runTest {
        var shown = false
        launch { followIdleScreensaver(testScheduler.currentTime, 0, { testScheduler.currentTime }, { false }) { shown = true } }.join()
        assertFalse(shown)
    }

    @OptIn(kotlinx.coroutines.ExperimentalCoroutinesApi::class)
    @Test
    fun `a busy guard retries without moving the deadline`() = runTest {
        var blocked = true
        var shown = 0
        launch { followIdleScreensaver(0, 1, { testScheduler.currentTime }, { blocked }) { shown++ } }
        runCurrent()
        advanceTimeBy(65_000)
        runCurrent()
        assertEquals(0, shown)
        blocked = false
        advanceTimeBy(1_000)
        runCurrent()
        assertEquals(1, shown)
        // However long the guard holds it back, the saver still comes:
        // "Keep screen awake" never cancels it (X41).
        blocked = true
        val last = testScheduler.currentTime
        val second = launch { followIdleScreensaver(last, 1, { testScheduler.currentTime }, { blocked }) { shown++ } }
        advanceTimeBy(120_000)
        assertEquals(1, shown)
        blocked = false
        advanceTimeBy(1_000)
        runCurrent()
        second.join()
        assertEquals(2, shown)
    }
}
