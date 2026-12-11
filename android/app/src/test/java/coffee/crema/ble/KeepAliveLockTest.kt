package coffee.crema.ble

import coffee.crema.headless.HeadlessWindow
import org.junit.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** The charging keep-alive's wake lock is held only while it buys something, and always timed (B1-wakelock, #822). */
class KeepAliveLockTest {
    private var now = 1_000_000L
    private val lock = KeepAliveLock { now }
    private val minute = 60_000L
    private fun ceilMinute(ms: Long) = (ms + minute - 1) / minute * minute

    private fun linkedAwake() {
        lock.onLink(false)
        lock.onLink(true)
        lock.onMachineState(asleep = false)
    }

    @Test
    fun `an awake DE1 holds it until the core's sleep time plus the window's slack`() {
        linkedAwake()
        val due = now + 30 * minute
        assertEquals(ceilMinute(due + HeadlessWindow.CEILING_SLACK_MS), lock.until(due))
        // The sleep time moved on with use: so does the lock.
        assertEquals(ceilMinute(due + 10 * minute + HeadlessWindow.CEILING_SLACK_MS), lock.until(due + 10 * minute))
    }

    @Test
    fun `the longest sleep setting including slack and rounding never exceeds two hours`() {
        linkedAwake()
        val maxSleep = 120 * minute
        val end = now + maxSleep
        assertEquals(end, lock.until(now + maxSleep))
        assertEquals(end, lock.until(end - HeadlessWindow.CEILING_SLACK_MS - 1), "rounding cannot cross the cap")
        now += 60 * minute
        assertEquals(end, lock.until(now + maxSleep), "activity cannot move the episode cap")
        now = end
        assertNull(lock.until(now + maxSleep), "activity cannot reacquire past the cap")
    }

    @Test
    fun `an implausible future due time cannot extend the fixed awake episode fallback`() {
        linkedAwake()
        val woke = now
        val end = woke + KeepAliveLock.NO_TIMER_LOCK_MS
        assertEquals(end, lock.until(now + 24 * 60 * minute))
        assertEquals(end, lock.until(Long.MAX_VALUE), "no overflow adding the slack")
        now += 60 * minute
        lock.onMachineState(asleep = false)
        assertEquals(end, lock.until(now + 24 * 60 * minute), "not a moving cap")
        now = woke + KeepAliveLock.NO_TIMER_LOCK_MS
        assertNull(lock.until(Long.MAX_VALUE), "an invalid due time cannot reacquire after expiry")
    }

    @Test
    fun `an asleep DE1 holds none`() {
        linkedAwake()
        lock.onMachineState(asleep = true)
        assertNull(lock.until(now + 30 * minute))
        assertNull(lock.until(null))
    }

    @Test
    fun `with no sleep time it ends a fixed time after the DE1 woke, however long it stays awake`() {
        linkedAwake()
        val woke = now
        assertEquals(woke + 120 * minute, lock.until(null))
        // Another awake report doesn't move it on.
        now += 60 * minute
        lock.onMachineState(asleep = false)
        assertEquals(woke + 120 * minute, lock.until(null))
        now = woke + KeepAliveLock.NO_TIMER_LOCK_MS
        assertNull(lock.until(null), "past it: none")
        // Asleep, then awake again: a new episode.
        lock.onMachineState(asleep = true)
        lock.onMachineState(asleep = false)
        assertEquals(now + 120 * minute, lock.until(null))
    }

    @Test
    fun `a wake holds immediately despite a stale sleep time and refreshes on the first tick`() {
        linkedAwake()
        val staleDue = now + 30 * minute
        lock.onMachineState(asleep = true)
        now = staleDue + 60 * minute
        lock.onMachineState(asleep = false)
        assertEquals(now + 120 * minute, lock.until(staleDue))
        now += 30_000L
        assertTrue(lock.onIdleSleepTick())
        val freshDue = now + 30 * minute
        assertEquals(ceilMinute(freshDue + HeadlessWindow.CEILING_SLACK_MS), lock.until(freshDue))
        assertFalse(lock.onIdleSleepTick(), "only the first tick needs this refresh")
    }

    @Test
    fun `a passed sleep time holds none`() {
        linkedAwake()
        assertNull(lock.until(now - HeadlessWindow.CEILING_SLACK_MS))
    }

    @Test
    fun `a lost link holds it for the reconnect's fast tier from the loss`() {
        linkedAwake()
        now += 5 * minute
        val lost = now
        lock.onLink(false)
        assertEquals(ceilMinute(lost + KeepAliveLock.RECONNECT_LOCK_MS), lock.until(now + 30 * minute))
        // Repeated not-ready reports don't restart it.
        now += 3 * minute
        lock.onLink(false)
        assertEquals(ceilMinute(lost + KeepAliveLock.RECONNECT_LOCK_MS), lock.until(null))
        now = lost + KeepAliveLock.RECONNECT_LOCK_MS
        assertNull(lock.until(null), "then the lurk tier's pending connect waits without it")
    }

    @Test
    fun `the first connect counts as a reconnect`() {
        lock.onLink(false)
        assertEquals(ceilMinute(now + KeepAliveLock.RECONNECT_LOCK_MS), lock.until(null))
    }

    @Test
    fun `a link that comes back asleep holds none, and awake counts from the link`() {
        lock.onLink(false)
        lock.onLink(true)
        lock.onMachineState(asleep = true)
        lock.onLink(false)
        lock.onLink(true)
        assertNull(lock.until(null), "still asleep as last reported")
        lock.onMachineState(asleep = false)
        assertEquals(now + KeepAliveLock.NO_TIMER_LOCK_MS, lock.until(null))
    }
}
