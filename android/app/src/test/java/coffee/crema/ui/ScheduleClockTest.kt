package coffee.crema.ui

import coffee.crema.ui.components.canToggleScheduleDay
import coffee.crema.ui.components.toggleScheduleDay
import java.time.ZoneId
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse

/** The schedule's local clock and the day chips' "every day" rule. */
class ScheduleClockTest {
    private val la = ZoneId.of("America/Los_Angeles")
    private val h = 3_600_000L

    @Test
    fun `local time is the zone's offset on Unix time`() {
        // 2026-11-30 15:00 UTC is 07:00 PST (UTC-8); 2026-07-01 14:00 UTC is 07:00 PDT.
        assertEquals(1_796_050_800_000L - 8 * h, ScheduleClock.localNowMs(1_796_050_800_000L, la))
        assertEquals(1_782_914_400_000L - 7 * h, ScheduleClock.localNowMs(1_782_914_400_000L, la))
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
