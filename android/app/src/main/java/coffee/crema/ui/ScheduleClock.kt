package coffee.crema.ui

import java.time.Instant
import java.time.ZoneId

/**
 * The scheduled wake / sleep's clock (`de1_domain::wake_schedule`): local
 * wall-clock ms, Unix ms plus the zone's offset now. The core's runner
 * handles a clock that jumps (DST, a zone change) itself.
 *
 * On a classic DE1 the schedule runs on the 30 s tick while Crema is running:
 * open, or kept connected in the background while plugged in (the charging
 * keep-alive). With exact-alarm access, a classic DE1's due wake starts the
 * same session through a headless window. A Bengle keeps its wake windows in its firmware,
 * so it wakes with Crema closed.
 */
object ScheduleClock {
    fun localNowMs(nowUtcMs: Long = System.currentTimeMillis(), zone: ZoneId = ZoneId.systemDefault()): Long =
        nowUtcMs + zone.rules.getOffset(Instant.ofEpochMilli(nowUtcMs)).totalSeconds * 1000L
}
