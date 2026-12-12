package coffee.crema.ble

import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.currentTime
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue

/**
 * The one shared scan stays within Android's scan-start limit (#1055 review,
 * R3): a burst of restarts waits instead of being silently answered with no
 * results for the rest of the 30 s window.
 */
@OptIn(ExperimentalCoroutinesApi::class)
class ScanStartBudgetTest {

    @Test
    fun `starts past the budget wait for the oldest to age out`() = runTest {
        val deferred = mutableListOf<Long>()
        val budget = ScanStartBudget(nowMs = { currentTime }, onDeferred = { deferred += it })
        val startedAt = mutableListOf<Long>()
        repeat(6) { launch { budget.awaitStart(); startedAt += currentTime } }
        runCurrent()
        assertEquals(List(ScanStartBudget.MAX_STARTS) { 0L }, startedAt, "four start at once")
        advanceTimeBy(ScanStartBudget.WINDOW_MS + 200)
        assertEquals(6, startedAt.size)
        assertTrue(startedAt.drop(4).all { it >= ScanStartBudget.WINDOW_MS }, "$startedAt")
        assertTrue(deferred.isNotEmpty())
    }

    @Test
    fun `no more than the budget in any window, however the starts are spread`() = runTest {
        val budget = ScanStartBudget(nowMs = { currentTime })
        val startedAt = mutableListOf<Long>()
        launch {
            repeat(20) {
                budget.awaitStart()
                startedAt += currentTime
                kotlinx.coroutines.delay(3_000) // a restart every 3 s, wanted
            }
        }
        advanceTimeBy(10 * 60_000)
        assertEquals(20, startedAt.size)
        for (i in startedAt.indices) {
            val inWindow = startedAt.count { it >= startedAt[i] && it < startedAt[i] + ScanStartBudget.WINDOW_MS }
            assertTrue(inWindow <= ScanStartBudget.MAX_STARTS, "window from ${startedAt[i]}: $startedAt")
        }
    }
}
