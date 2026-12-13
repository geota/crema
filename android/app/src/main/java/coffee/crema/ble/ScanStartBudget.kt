package coffee.crema.ble

import kotlinx.coroutines.delay
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

/**
 * Android's scan-start limit, kept on our side: at most [maxStarts] scan
 * starts in any [windowMs]. Android allows an app five starts in 30 s and
 * silently answers the sixth with no results ("scanning too frequently"),
 * so a burst of restarts would leave every device's search blind for the
 * rest of the window — the DE1's included. A start over the budget waits
 * for the oldest one to age out instead. (decaid's universal_ble fork keeps
 * the same budget, SafeScanner.)
 *
 * The one shared scan ([NordicBleTransport]) is the only caller, so every
 * start goes through here.
 */
internal class ScanStartBudget(
    private val nowMs: () -> Long,
    private val maxStarts: Int = MAX_STARTS,
    private val windowMs: Long = WINDOW_MS,
    /** Told how long a start waits, when it has to. */
    private val onDeferred: (waitMs: Long) -> Unit = {},
) {
    private val starts = ArrayDeque<Long>()
    private val mutex = Mutex()

    /** Wait until a scan may start within the budget, and count it. */
    suspend fun awaitStart() = mutex.withLock {
        while (true) {
            val now = nowMs()
            while (starts.isNotEmpty() && now - starts.first() >= windowMs) starts.removeFirst()
            if (starts.size < maxStarts) {
                starts.addLast(now)
                return@withLock
            }
            val waitMs = windowMs - (now - starts.first()) + SLACK_MS
            onDeferred(waitMs)
            delay(waitMs)
        }
    }

    companion object {
        /** One under Android's five, as margin for the stack's own counting. */
        const val MAX_STARTS = 4
        const val WINDOW_MS = 30_000L
        private const val SLACK_MS = 100L
    }
}
