package coffee.crema.ble

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.channelFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.shareIn
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

/**
 * The one physical BLE scan every search in the app listens on (#1055 review
 * R3): the DE1's and each scale's name search, and a reconnect waiting for a
 * device to advertise again. It runs while anyone is waiting, plus [lingerMs],
 * so waiters coming and going in quick succession share one scan start.
 *
 * The physical scan follows the adapter and recovers on its own:
 *  - **Bluetooth off:** it is cancelled when the adapter leaves powered-on and
 *    started again when it returns. The waiters stay registered. (Android may
 *    drop scan clients when Bluetooth goes down without telling the app.)
 *  - **Recycled** every [recycleMs]: Android demotes a long unfiltered scan to
 *    opportunistic (results only while another app scans).
 *  - **Silent:** no result at all for [silentMs] means the start was quietly
 *    refused (Android answers a scan over its start quota with nothing) or
 *    the scan died; it starts again. The wait doubles each silent round, up
 *    to [recycleMs], so a quiet room or a blocked screen-off scan doesn't
 *    spend the start budget.
 *  - **Failed** (an exception): it starts again after [retryBackoffMs].
 *  - **Paused** while [paused] says so ([LinkScheduler]: a link attempt holds
 *    the radio), and restarted at the speed [lowLatency] asks for when it
 *    changes.
 *
 * Every start waits for [budget]. [running] says whether a physical scan is
 * up now, so a waiter's deadline can start then, not while a start waits for
 * the budget or for Bluetooth ([awaitResult]).
 */
internal class SharedScan<R>(
    scope: CoroutineScope,
    /** Whether the adapter is powered on, as it changes. */
    adapterOn: Flow<Boolean>,
    private val budget: ScanStartBudget,
    private val nowMs: () -> Long,
    /** Start one physical scan, low-latency or balanced; it runs until the
     *  flow is cancelled. */
    private val physicalScan: (lowLatency: Boolean) -> Flow<R>,
    private val recycleMs: Long = RECYCLE_MS,
    private val silentMs: Long = SILENT_MS,
    lingerMs: Long = LINGER_MS,
    private val settleMs: Long = SETTLE_MS,
    private val retryBackoffMs: (attempt: Int) -> Long = { 1_000L shl it.coerceIn(0, 5) },
    private val log: (String) -> Unit = {},
    /** The scan must stop for now (a link attempt holds the radio). */
    private val paused: Flow<Boolean> = flowOf(false),
    /** Scan in low-latency mode, else balanced. */
    private val lowLatency: Flow<Boolean> = flowOf(true),
) {
    private val _running = MutableStateFlow(false)

    /** A physical scan is up right now. */
    val running: StateFlow<Boolean> = _running.asStateFlow()

    /** Every result of the physical scan, while anyone collects (+ linger). */
    val results: SharedFlow<R> = channelFlow {
        try {
            scanWhileOn(adapterOn)
        } finally {
            // The last waiter left (after the linger): no scan is up.
            _running.value = false
        }
    }.shareIn(scope, SharingStarted.WhileSubscribed(stopTimeoutMillis = lingerMs), replay = 0)

    private class Conditions(val on: Boolean, val paused: Boolean, val lowLatency: Boolean) {
        override fun equals(other: Any?) =
            other is Conditions && other.on == on && other.paused == paused && other.lowLatency == lowLatency
        override fun hashCode() = listOf(on, paused, lowLatency).hashCode()
    }

    private suspend fun kotlinx.coroutines.channels.ProducerScope<R>.scanWhileOn(adapterOn: Flow<Boolean>) {
        // Whether Bluetooth has been on since the last settle.
        var settled = false
        combine(adapterOn, paused, lowLatency) { on, p, fast -> Conditions(on, p, fast) }
            .distinctUntilChanged()
            .collectLatest { c ->
                if (!c.on) {
                    _running.value = false
                    settled = false
                    log("BLE scan paused: Bluetooth is off")
                    return@collectLatest
                }
                if (c.paused) {
                    _running.value = false
                    return@collectLatest
                }
                // Right after power-on the stack can still refuse a scan for a beat.
                if (!settled) {
                    delay(settleMs)
                    settled = true
                }
                scanRounds(c.lowLatency)
            }
    }

    private suspend fun kotlinx.coroutines.channels.ProducerScope<R>.scanRounds(lowLatency: Boolean) {
        coroutineScope {
            var silentWait = silentMs
            var failures = 0
            while (true) {
                budget.awaitStart()
                // One physical scan, watched until it recycles, goes silent
                // or fails; a child of this adapter round, so Bluetooth going
                // off cancels it.
                val round = coroutineScope {
                    val startedAt = nowMs()
                    var lastResultAt = startedAt
                    var heard = false
                    var failure: Throwable? = null
                    _running.value = true
                    val scan = launch {
                        try {
                            physicalScan(lowLatency).collect {
                                lastResultAt = nowMs()
                                heard = true
                                send(it)
                            }
                        } catch (c: CancellationException) {
                            throw c
                        } catch (t: Throwable) {
                            failure = t
                        }
                    }
                    var silent = false
                    while (scan.isActive) {
                        val now = nowMs()
                        if (now - startedAt >= recycleMs) break
                        if (now - lastResultAt >= silentWait) {
                            silent = true
                            break
                        }
                        delay(minOf(CHECK_MS, recycleMs - (now - startedAt), silentWait - (now - lastResultAt)).coerceAtLeast(1))
                    }
                    scan.cancel()
                    scan.join()
                    _running.value = false
                    Round(failure, silent, heard)
                }
                val error = round.failure
                when {
                    error != null -> {
                        val wait = retryBackoffMs(failures++)
                        log("BLE scan failed (${error.message}); starting again in ${wait}ms")
                        delay(wait)
                    }
                    round.silent -> {
                        log("BLE scan heard nothing for ${silentWait}ms; starting it again")
                        silentWait = (silentWait * 2).coerceAtMost(recycleMs)
                    }
                    else -> failures = 0
                }
                if (round.heard) silentWait = silentMs
            }
        }
    }

    /**
     * The first result matching [predicate] within [timeoutMs] of a physical
     * scan being up, or null. Waiting for the scan to start (the budget, the
     * adapter) doesn't count against [timeoutMs]; that wait is bounded by
     * [startWaitMs].
     */
    suspend fun awaitResult(timeoutMs: Long, startWaitMs: Long = START_WAIT_MS, predicate: (R) -> Boolean): R? =
        coroutineScope {
            val sighting = async(start = CoroutineStart.UNDISPATCHED) {
                results.first(predicate)
            }
            val started = withTimeoutOrNull(startWaitMs) { running.first { it } } != null
            val found = if (started) withTimeoutOrNull(timeoutMs) { sighting.await() } else null
            sighting.cancel()
            found
        }

    private class Round(val failure: Throwable?, val silent: Boolean, val heard: Boolean)

    companion object {
        /** Android demotes a long unfiltered scan (5 min on a Pixel 7, Android
         *  17); decaid recycles every 4 min. */
        const val RECYCLE_MS = 4 * 60_000L

        /** No result at all for this long: the scan is presumed not running. */
        const val SILENT_MS = 15_000L

        /** Wait after Bluetooth comes on before starting the scan. */
        const val SETTLE_MS = 500L

        /** The scan stays up this long after its last waiter leaves. */
        const val LINGER_MS = 3_000L

        /** A waiter gives up waiting for the scan to start after this long
         *  (past a whole budget window). */
        const val START_WAIT_MS = 35_000L

        private const val CHECK_MS = 1_000L
    }
}
