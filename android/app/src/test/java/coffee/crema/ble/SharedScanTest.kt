package coffee.crema.ble

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.onCompletion
import kotlinx.coroutines.flow.onStart
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.currentTime
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * The one shared scan (#1055 review, round 2): it follows the adapter, starts
 * again when silent, lingers between waiters, and a waiter's deadline runs
 * from when a physical scan is up.
 */
@OptIn(ExperimentalCoroutinesApi::class)
class SharedScanTest {

    /** A physical scan the test drives: [ads] are its results. */
    private class Radio {
        val ads = MutableSharedFlow<String>(extraBufferCapacity = 16)
        var starts = 0
        var active = 0
        /** The speed of each start, in order: true = low latency. */
        val modes = mutableListOf<Boolean>()
        fun scan(lowLatency: Boolean = true): Flow<String> = ads
            .onStart { starts++; active++; modes += lowLatency }
            .onCompletion { active-- }
    }

    private fun TestScope.shared(
        radio: Radio,
        adapter: MutableStateFlow<Boolean> = MutableStateFlow(true),
        budget: ScanStartBudget = ScanStartBudget(nowMs = { currentTime }),
        scope: CoroutineScope = backgroundScope,
        paused: MutableStateFlow<Boolean> = MutableStateFlow(false),
        lowLatency: MutableStateFlow<Boolean> = MutableStateFlow(true),
    ) = SharedScan(
        scope = scope,
        adapterOn = adapter,
        budget = budget,
        nowMs = { currentTime },
        physicalScan = { fast -> radio.scan(fast) },
        paused = paused,
        lowLatency = lowLatency,
    )

    @Test
    fun `Bluetooth off stops the scan and on starts it again, keeping the waiter`() = runTest {
        val radio = Radio()
        val adapter = MutableStateFlow(true)
        val scan = shared(radio, adapter)
        val waiter = async { scan.results.first { it == "DE1" } }
        advanceTimeBy(SharedScan.SETTLE_MS + 1)
        assertEquals(1 to 1, radio.starts to radio.active)
        adapter.value = false
        runCurrent()
        assertEquals(0, radio.active, "no scan while Bluetooth is off")
        assertTrue(waiter.isActive, "the waiter stays registered")
        adapter.value = true
        advanceTimeBy(SharedScan.SETTLE_MS + 1)
        assertEquals(2 to 1, radio.starts to radio.active)
        radio.ads.emit("DE1")
        runCurrent()
        assertEquals("DE1", waiter.await())
    }

    @Test
    fun `a scan that hears nothing starts again, less often each time`() = runTest {
        val radio = Radio()
        val scan = shared(radio)
        val waiter = launch { scan.results.first { it == "never" } }
        advanceTimeBy(SharedScan.SETTLE_MS + 1)
        assertEquals(1, radio.starts)
        advanceTimeBy(SharedScan.SILENT_MS + 1_000)
        assertEquals(2, radio.starts, "restarted after ${SharedScan.SILENT_MS} ms of silence, not the 4 min recycle")
        advanceTimeBy(SharedScan.SILENT_MS + 1_000)
        assertEquals(2, radio.starts, "the next silent round waits twice as long")
        advanceTimeBy(SharedScan.SILENT_MS + 1_000)
        assertEquals(3, radio.starts)
        waiter.cancel()
    }

    @Test
    fun `a waiter's deadline starts when the scan is up, not while a start waits for the budget`() = runTest {
        val radio = Radio()
        val budget = ScanStartBudget(nowMs = { currentTime })
        repeat(ScanStartBudget.MAX_STARTS) { budget.awaitStart() } // four quick restarts just happened
        val scan = shared(radio, budget = budget)
        val sighting = async { scan.awaitResult(timeoutMs = 12_000) { it == "DE1" } }
        advanceTimeBy(ScanStartBudget.WINDOW_MS + SharedScan.SETTLE_MS + 1_000)
        assertEquals(1, radio.starts, "started once the budget allowed")
        radio.ads.emit("DE1") // well past 12 s since the call, within 12 s of the start
        runCurrent()
        assertEquals("DE1", sighting.await())
    }

    @Test
    fun `a waiter with no sighting within its deadline gets null`() = runTest {
        val radio = Radio()
        val scan = shared(radio)
        val sighting = async { scan.awaitResult(timeoutMs = 12_000) { it == "DE1" } }
        advanceTimeBy(SharedScan.SETTLE_MS + 12_001)
        assertNull(sighting.await())
    }

    @Test
    fun `waiters coming and going within the linger share one start`() = runTest {
        val radio = Radio()
        val scan = shared(radio)
        val first = async { scan.awaitResult(timeoutMs = 12_000) { it == "scale" } }
        advanceTimeBy(SharedScan.SETTLE_MS + 1)
        radio.ads.emit("scale")
        runCurrent()
        assertNotNull(first.await())
        advanceTimeBy(SharedScan.LINGER_MS / 2)
        val second = async { scan.awaitResult(timeoutMs = 12_000) { it == "DE1" } }
        runCurrent()
        radio.ads.emit("DE1")
        runCurrent()
        assertNotNull(second.await())
        assertEquals(1, radio.starts)
        advanceTimeBy(SharedScan.LINGER_MS + 1)
        assertEquals(0, radio.active, "stopped once nobody waits")
    }

    @Test
    fun `a pause stops the scan without a settle, and a speed change restarts it`() = runTest {
        val radio = Radio()
        val paused = MutableStateFlow(false)
        val fast = MutableStateFlow(true)
        val scan = shared(radio, paused = paused, lowLatency = fast)
        val waiter = async { scan.results.first { it == "scale" } }
        advanceTimeBy(SharedScan.SETTLE_MS + 1)
        assertEquals(1, radio.active)
        paused.value = true
        runCurrent()
        assertEquals(0, radio.active, "a link attempt holds the radio")
        assertTrue(!scan.running.value)
        paused.value = false
        runCurrent()
        assertEquals(1, radio.active, "back at once: no Bluetooth settle after a pause")
        fast.value = false
        runCurrent()
        assertEquals(listOf(true, true, false), radio.modes, "restarted balanced")
        radio.ads.emit("scale")
        runCurrent()
        assertEquals("scale", waiter.await())
    }
}
