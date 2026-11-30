package coffee.crema.ui

import coffee.crema.ui.components.canToggleScheduleDay
import coffee.crema.ui.components.toggleScheduleDay
import java.time.ZoneId
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse

/** The schedule's local clock and the day chips' "every day" rule. */
class ScheduleAlarmTest {
    private val la = ZoneId.of("America/Los_Angeles")
    private val h = 3_600_000L

    @Test
    fun `local time is the zone's offset on Unix time, and back`() {
        // 2026-11-30 15:00 UTC is 07:00 PST (UTC-8).
        val utc = 1_796_050_800_000L
        val local = ScheduleAlarm.localNowMs(utc, la)
        assertEquals(utc - 8 * h, local)
        assertEquals(utc, ScheduleAlarm.utcOf(local, utc - h, la))
        // Summer (PDT, UTC-7): 2026-07-01 14:00 UTC is 07:00 local.
        val summer = 1_782_914_400_000L
        assertEquals(summer, ScheduleAlarm.utcOf(ScheduleAlarm.localNowMs(summer, la), summer - h, la))
    }

    /** 2026-03-08 the clock skips 02:00-03:00 in Los Angeles: 02:30 is the
     *  jump itself (10:00 UTC), not an hour early. */
    @Test
    fun `a skipped time is the instant the clock jumps`() {
        val jump = 1_772_964_000_000L // 2026-03-08 10:00 UTC = 03:00 PDT
        val local0230 = jump - 8 * h - h / 2 + h // 02:30 local on the old offset's scale
        assertEquals(jump, ScheduleAlarm.utcOf(local0230, jump - 2 * h, la))
    }

    /** 2026-11-01 01:00-02:00 repeats: 01:30 is its first instance until that
     *  has passed, then its second, never a time already gone. */
    @Test
    fun `a repeated time is its next instance`() {
        val first = 1_793_521_800_000L // 2026-11-01 08:30 UTC = 01:30 PDT
        val second = first + h // 09:30 UTC = 01:30 PST
        val local0130 = first - 7 * h
        assertEquals(first, ScheduleAlarm.utcOf(local0130, first - h, la))
        assertEquals(second, ScheduleAlarm.utcOf(local0130, first + 60_000, la))
    }

    @Test
    fun `the last day left stays`() {
        val one = listOf(3u.toUByte())
        assertFalse(canToggleScheduleDay(one, 3))
        assertEquals(one, toggleScheduleDay(one, 3))
    }

    @Test
    fun `every day is an empty list, and a toggle off every day leaves six`() {
        assertEquals((2..7).map { it.toUByte() }, toggleScheduleDay(emptyList(), 1))
        assertEquals(emptyList(), toggleScheduleDay((2..7).map { it.toUByte() }, 1))
        assertEquals(listOf(1u.toUByte(), 3u.toUByte()), toggleScheduleDay(listOf(3u.toUByte()), 1))
    }
}
