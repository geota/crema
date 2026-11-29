package coffee.crema.ui

import coffee.crema.ui.components.toggleScheduleDay
import java.util.TimeZone
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals

/** The schedule's local clock and the day chips' "every day" rule. */
class ScheduleAlarmTest {
    private val saved = TimeZone.getDefault()

    @AfterTest fun restore() = TimeZone.setDefault(saved)

    @Test
    fun `local time is the zone's offset on Unix time, and back`() {
        TimeZone.setDefault(TimeZone.getTimeZone("America/Los_Angeles"))
        // 2026-11-30 15:00 UTC is 07:00 PST (UTC-8).
        val utc = 1_796_050_800_000L
        val local = ScheduleAlarm.localNowMs(utc)
        assertEquals(utc - 8 * 3_600_000L, local)
        assertEquals(utc, ScheduleAlarm.utcOf(local))
        // Summer (PDT, UTC-7): 2026-07-01 14:00 UTC is 07:00 local.
        val summer = 1_782_914_400_000L
        assertEquals(summer, ScheduleAlarm.utcOf(ScheduleAlarm.localNowMs(summer)))
    }

    @Test
    fun `every day is an empty list, and a toggle off every day leaves six`() {
        assertEquals((2..7).map { it.toUByte() }, toggleScheduleDay(emptyList(), 1))
        assertEquals(emptyList(), toggleScheduleDay((2..7).map { it.toUByte() }, 1))
        assertEquals(listOf(1u.toUByte(), 3u.toUByte()), toggleScheduleDay(listOf(3u.toUByte()), 1))
    }
}
