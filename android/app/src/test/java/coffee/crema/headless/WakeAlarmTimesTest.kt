package coffee.crema.headless

import coffee.crema.core.MachineSchedule
import coffee.crema.core.SleepTime
import coffee.crema.core.WakeTime
import org.junit.Test
import java.time.LocalDateTime
import java.time.ZoneId
import java.time.ZoneOffset
import kotlin.test.assertEquals
import kotlin.test.assertNull

/**
 * When the scheduled wake's alarm goes off (B1-4; session-holder deep dive
 * §7.6 row 11): the core's next occurrence placed on the zone's timeline,
 * including the DST nights.
 */
class WakeAlarmTimesTest {
    private val zone = ZoneId.of("America/Los_Angeles")

    private fun wakes(vararg at: Pair<Int, Int>) = MachineSchedule(
        enabled = true,
        wakes = at.map { (h, m) -> WakeTime(hour = h.toUByte(), minute = m.toUByte(), enabled = true) },
    )

    /** Local wall-clock ms of a local date-time (the core's clock). */
    private fun local(text: String) = LocalDateTime.parse(text).toInstant(ZoneOffset.UTC).toEpochMilli()

    /** The UTC instant of a local date-time with an explicit offset. */
    private fun utc(text: String, offsetHours: Int) =
        LocalDateTime.parse(text).toInstant(ZoneOffset.ofHours(offsetHours)).toEpochMilli()

    @Test
    fun the_next_wake_is_the_cores_at_its_local_time() {
        val now = utc("2026-12-07T06:00", -8)
        assertEquals(
            WakeInstant(local("2026-12-07T07:00"), utc("2026-12-07T07:00", -8)),
            WakeAlarmTimes.next(wakes(7 to 0), now, zone),
        )
        // At the minute itself, tomorrow's (strictly after).
        assertEquals(
            local("2026-12-08T07:00"),
            WakeAlarmTimes.next(wakes(7 to 0), utc("2026-12-07T07:00", -8), zone)?.occurrenceLocalMs,
        )
    }

    @Test
    fun nothing_to_arm_without_an_enabled_wake() {
        val now = utc("2026-12-07T06:00", -8)
        assertNull(WakeAlarmTimes.next(wakes(7 to 0).copy(enabled = false), now, zone))
        assertNull(
            WakeAlarmTimes.next(
                MachineSchedule(enabled = true, sleeps = listOf(SleepTime(hour = 7u, minute = 0u, enabled = true))),
                now,
                zone,
            ),
        )
    }

    /** Spring forward (2026-03-08, 02:00 → 03:00): 02:30 doesn't exist and
     *  is armed for the gap's end, 03:00 PDT; the occurrence keeps its local
     *  identity for the core. */
    @Test
    fun a_wake_the_clock_skips_is_armed_for_the_gap_end() {
        val now = utc("2026-03-08T01:00", -8)
        val armed = WakeAlarmTimes.next(wakes(2 to 30), now, zone)
        assertEquals(WakeInstant(local("2026-03-08T02:30"), utc("2026-03-08T03:00", -7)), armed)
    }

    /** Fall back (2026-11-01, 02:00 PDT → 01:00 PST): 01:30 comes twice and
     *  is armed for the first. In the second pass it is not armed again in
     *  the past: the next is tomorrow's. */
    @Test
    fun a_wake_the_clock_repeats_is_armed_once_for_the_first_pass() {
        val before = utc("2026-11-01T00:30", -7)
        assertEquals(
            WakeInstant(local("2026-11-01T01:30"), utc("2026-11-01T01:30", -7)),
            WakeAlarmTimes.next(wakes(1 to 30), before, zone),
        )
        val secondPass = utc("2026-11-01T01:10", -8)
        assertEquals(
            WakeInstant(local("2026-11-02T01:30"), utc("2026-11-02T01:30", -8)),
            WakeAlarmTimes.next(wakes(1 to 30), secondPass, zone),
        )
    }

    /** A zone change re-arms in the new zone's local time. */
    @Test
    fun the_same_wake_in_another_zone_is_another_instant() {
        val now = utc("2026-12-06T20:00", 0) // 05:00 in Tokyo
        val tokyo = WakeAlarmTimes.next(wakes(7 to 0), now, ZoneId.of("Asia/Tokyo"))
        assertEquals(utc("2026-12-07T07:00", 9), tokyo?.atUtcMs)
    }
}
