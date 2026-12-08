package coffee.crema.headless

import coffee.crema.core.MachineSchedule
import coffee.crema.core.SleepTime
import coffee.crema.core.WakeTime
import coffee.crema.core.scheduleGraceMs
import java.time.Instant
import java.time.ZoneId
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull

class WakeAlarmTimesTest {
    private val zone = ZoneId.of("America/Los_Angeles")
    private fun ms(value: String) = Instant.parse(value).toEpochMilli()
    private fun wake(hour: Int, minute: Int) = WakeTime(hour.toUByte(), minute.toUByte(), enabled = true)
    private fun sleep(hour: Int, minute: Int) = SleepTime(hour.toUByte(), minute.toUByte(), enabled = true)
    private fun schedule(vararg wakes: WakeTime, sleeps: List<SleepTime> = emptyList()) = MachineSchedule(true, wakes.toList(), sleeps)
    private fun next(schedule: MachineSchedule, at: String, floor: Long = Long.MIN_VALUE) = WakeAlarmTimes.next(schedule, ms(at), zone, floor)
    private fun current(schedule: MachineSchedule, at: String) = WakeAlarmTimes.current(schedule, ms(at), zone)

    @Test fun overlapUsesEarlierInstantAndNeverPlansTheRepeatedHour() {
        val s = schedule(wake(1, 30))
        val first = WakeInstant(ms("2026-11-01T01:30:00Z"), ms("2026-11-01T08:30:00Z"))
        val tomorrow = WakeInstant(ms("2026-11-02T01:30:00Z"), ms("2026-11-02T09:30:00Z"))
        assertEquals(first, next(s, "2026-11-01T08:00:00Z"))
        assertEquals(tomorrow, next(s, "2026-11-01T09:05:00Z"))
        assertEquals(tomorrow, next(s, "2026-11-01T08:00:00Z", first.occurrenceLocalMs))
        assertNull(current(s, "2026-11-01T09:30:00Z"))
    }

    @Test fun overlapDelayedFirstOccurrenceKeepsItsFixedGraceAndNewerSleepWins() {
        val s = schedule(wake(1, 58))
        val first = WakeInstant(ms("2026-11-01T01:58:00Z"), ms("2026-11-01T08:58:00Z"))
        assertEquals(first, current(s, "2026-11-01T09:03:00Z"))
        assertNull(current(s.copy(sleeps = listOf(sleep(1, 59))), "2026-11-01T09:03:00Z"))
        assertNull(WakeAlarmTimes.current(s, first.atUtcMs + scheduleGraceMs() + 1, zone))
        assertNull(WakeAlarmTimes.current(s, first.atUtcMs - 1, zone))
    }

    @Test fun gapCoalescesAllSkippedMinutesAtTransitionAndKeepsLatestWake() {
        val s = schedule(wake(2, 10), wake(2, 50), sleeps = listOf(sleep(2, 30)))
        val resolved = WakeInstant(ms("2026-03-08T02:50:00Z"), ms("2026-03-08T10:00:00Z"))
        assertEquals(resolved, next(s, "2026-03-08T09:30:00Z"))
        assertEquals(resolved, current(s, "2026-03-08T10:09:00Z"))
        assertNull(WakeAlarmTimes.current(s, resolved.atUtcMs + scheduleGraceMs() + 1, zone))
    }

    @Test fun gapEndSleepSuppressesAlarmButTiedWakeWins() {
        val s = schedule(wake(2, 15), sleeps = listOf(sleep(3, 0)))
        assertEquals(ms("2026-03-09T09:15:00Z"), next(s, "2026-03-08T09:30:00Z")?.atUtcMs)
        assertNull(current(s, "2026-03-08T10:00:00Z"))
        val tied = s.copy(wakes = s.wakes.orEmpty() + wake(3, 0))
        val resolved = WakeInstant(ms("2026-03-08T03:00:00Z"), ms("2026-03-08T10:00:00Z"))
        assertEquals(resolved, next(tied, "2026-03-08T09:30:00Z"))
        assertEquals(resolved, current(tied, "2026-03-08T10:00:00Z"))
    }
}
