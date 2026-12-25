package coffee.crema.ble

import coffee.crema.headless.HeadlessWindow
import kotlin.time.Duration.Companion.minutes

/**
 * When the charging keep-alive holds its partial wake lock (B1-wakelock,
 * #822): only while it buys something, and always timed, so a wall tablet
 * stays clear of Android vitals' 2 h excessive-wake-lock line (session-holder
 * deep dive §2, §7.7). Bounded the way the headless window bounds its own.
 *
 * - **Link down** (connecting, reconnecting): for [RECONNECT_LOCK_MS] from
 *   the loss, the reconnect's fast tier. After that the lurk tier's pending
 *   connect waits in the Bluetooth controller, which wakes the CPU when the
 *   DE1 comes back; no lock needed.
 * - **DE1 awake:** until the core's idle-sleep time plus the window's slack
 *   ([HeadlessWindow.CEILING_SLACK_MS]), so the timer's Sleep goes out on
 *   time, capped at [NO_TIMER_LOCK_MS] after it woke, including slack.
 *   With no sleep time (Never), hold until that same fixed cap.
 * - **DE1 asleep:** none. The foreground service keeps the process, a
 *   charging device isn't in Doze, and any Bluetooth packet wakes the CPU.
 *
 * Deadlines are on `elapsedRealtime` and rounded up to the minute, so a
 * moving sleep time re-arms the lock at most once a minute. Pure: the view
 * model feeds it and hands [until] to [BackgroundConnectionController].
 */
class KeepAliveLock(private val now: () -> Long) {
    private var linkReady = false
    private var asleep = false

    /** When the link went down (the reconnect began); null while it's up. */
    private var linkLostAt: Long? = null

    /** When the DE1 was last seen waking (or the link came up awake). */
    private var awakeSince: Long? = null
    /** A wake's idle-sleep deadline is stale until the core's next tick. */
    private var awaitingWakeTick = false

    /** The DE1 link is READY, or isn't. Only changes count. */
    fun onLink(ready: Boolean) {
        if (ready == linkReady && (ready || linkLostAt != null)) return
        linkReady = ready
        if (ready) {
            linkLostAt = null
            if (!asleep && awakeSince == null) awakeSince = now()
        } else {
            linkLostAt = now()
        }
    }

    /** The DE1 reported a state: [asleep] for Sleep and GoingToSleep. */
    fun onMachineState(asleep: Boolean) {
        if (asleep) {
            awakeSince = null
            awaitingWakeTick = false
        } else if (this.asleep || awakeSince == null) {
            awakeSince = now()
            awaitingWakeTick = this.asleep
        }
        this.asleep = asleep
    }

    /** True when the idle-sleep tick has refreshed a newly awake DE1's deadline. */
    fun onIdleSleepTick(): Boolean {
        val refresh = awaitingWakeTick
        awaitingWakeTick = false
        return refresh
    }

    /**
     * Hold the lock until this monotonic time; null: no lock. [sleepDueMs] is
     * the core's idle-sleep time (`idle_sleep_due_ms`), null when none.
     */
    fun until(sleepDueMs: Long?): Long? {
        val at = now()
        // The normal maximum Sleep after is 120 min, but stored prefs can
        // contain off-list values. An implausible future deadline must not
        // turn into an effectively untimed lock (or overflow when adding
        // slack). Use the fixed awake-episode fallback, not a sliding cap.
        val due = sleepDueMs?.takeIf {
            !awaitingWakeTick && it <= at + NO_TIMER_LOCK_MS
        }
        val cap = awakeSince?.plus(NO_TIMER_LOCK_MS)
        val end = when {
            !linkReady -> linkLostAt?.plus(RECONNECT_LOCK_MS)
            asleep -> null
            due != null -> due + HeadlessWindow.CEILING_SLACK_MS
            else -> cap
        } ?: return null
        if (end <= at) return null
        val minuteMs = 1.minutes.inWholeMilliseconds
        val rounded = (end + minuteMs - 1) / minuteMs * minuteMs
        // Round for re-arm coalescing, but never round past the episode cap.
        return (if (linkReady && cap != null) minOf(rounded, cap) else rounded)
            .takeIf { it > at }
    }

    companion object {
        /** The reconnect's fast tier, with the lock: as long as the window's
         *  connect timeout. */
        const val RECONNECT_LOCK_MS = HeadlessWindow.CONNECT_TIMEOUT_MS

        /** Maximum hold per awake episode, including any sleep-timer slack. */
        const val NO_TIMER_LOCK_MS = 120 * 60_000L
    }
}
