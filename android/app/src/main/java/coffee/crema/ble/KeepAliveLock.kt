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
 *   time. With no sleep time (Never), until [NO_TIMER_LOCK_MS] after it woke.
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
        } else if (this.asleep || awakeSince == null) {
            awakeSince = now()
        }
        this.asleep = asleep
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
            it <= at + NO_TIMER_LOCK_MS - HeadlessWindow.CEILING_SLACK_MS
        }
        val end = when {
            !linkReady -> linkLostAt?.plus(RECONNECT_LOCK_MS)
            asleep -> null
            due != null -> due + HeadlessWindow.CEILING_SLACK_MS
            else -> awakeSince?.plus(NO_TIMER_LOCK_MS)
        }
        val minuteMs = 1.minutes.inWholeMilliseconds
        return end?.takeIf { it > at }?.let { (it + minuteMs - 1) / minuteMs * minuteMs }
    }

    companion object {
        /** The reconnect's fast tier, with the lock: as long as the window's
         *  connect timeout. */
        const val RECONNECT_LOCK_MS = HeadlessWindow.CONNECT_TIMEOUT_MS

        /** An awake DE1 with no sleep time: the unattended cap plus the
         *  slack, as the window's fallback. */
        const val NO_TIMER_LOCK_MS = HeadlessWindow.UNATTENDED_FALLBACK_MS
    }
}
