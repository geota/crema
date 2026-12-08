package coffee.crema.headless

import coffee.crema.core.MachineSchedule
import coffee.crema.core.ScheduleAction
import coffee.crema.core.ScheduleOccurrence
import coffee.crema.core.scheduleGraceMs
import coffee.crema.core.scheduleLatestDueJson
import coffee.crema.core.scheduleNextDueJson
import coffee.crema.ui.ScheduleClock
import coffee.crema.ui.coreJson
import kotlinx.serialization.Serializable
import java.time.Instant
import java.time.LocalDateTime
import java.time.ZoneId
import java.time.ZoneOffset

/** A local schedule occurrence has exactly one real instant in the current zone. */
@Serializable
data class WakeInstant(val occurrenceLocalMs: Long, val atUtcMs: Long)

/** The calendar rules belong to the core. Only zone resolution is platform work. */
internal object WakeAlarmTimes {
    @Serializable
    private data class Query(val schedule: MachineSchedule, val nowLocalMs: Long)

    private val json = coreJson
    internal val grace by lazy { scheduleGraceMs() }

    private fun next(schedule: MachineSchedule, after: Long): Long? =
        json.decodeFromString<Long?>(scheduleNextDueJson(json.encodeToString(Query.serializer(), Query(schedule, after))))

    private fun latest(schedule: MachineSchedule, at: Long): ScheduleOccurrence? =
        json.decodeFromString<ScheduleOccurrence?>(scheduleLatestDueJson(json.encodeToString(Query.serializer(), Query(schedule, at))))

    /** The earlier real instant in an overlap; all skipped minutes coalesce at the gap end. */
    fun resolve(localMs: Long, zone: ZoneId): Long {
        val local = LocalDateTime.ofInstant(Instant.ofEpochMilli(localMs), ZoneOffset.UTC)
        val offset = zone.rules.getValidOffsets(local).firstOrNull()
        return if (offset != null) local.toInstant(offset).toEpochMilli()
        else requireNotNull(zone.rules.getTransition(local)).instant.toEpochMilli()
    }

    fun inGrace(instant: WakeInstant, utcMs: Long): Boolean =
        utcMs >= instant.atUtcMs && utcMs - instant.atUtcMs in 0..grace

    /** In the second half of an overlap all repeated minutes have already
     *  had their (earlier) resolved instant. Compare against the last nominal
     *  minute reached, not the rewound wall clock. */
    fun latestLocalMs(utcMs: Long, zone: ZoneId): Long {
        val localMs = ScheduleClock.localNowMs(utcMs, zone)
        val wall = LocalDateTime.ofInstant(Instant.ofEpochMilli(localMs), ZoneOffset.UTC)
        val transition = zone.rules.getTransition(wall)
        return if (transition?.isOverlap == true && utcMs >= transition.instant.toEpochMilli()) {
            transition.dateTimeBefore.toInstant(ZoneOffset.UTC).toEpochMilli() - 1
        } else localMs
    }

    /** The only current eligible candidate: later sleeps or wakes supersede it. */
    fun current(schedule: MachineSchedule, utcMs: Long, zone: ZoneId): WakeInstant? {
        val occurrence = latest(schedule, latestLocalMs(utcMs, zone)) ?: return null
        if (occurrence.action != ScheduleAction.Wake) return null
        val instant = WakeInstant(occurrence.atLocalMs, resolve(occurrence.atLocalMs, zone))
        return instant.takeIf { inGrace(it, utcMs) }
    }

    /** Future UTC instant, not merely a future-looking wall time during an overlap.
     * At a gap's end choose the last due action, including clock sleeps. */
    fun next(schedule: MachineSchedule, utcMs: Long, zone: ZoneId, highWater: Long): WakeInstant? {
        var cursor = maxOf(ScheduleClock.localNowMs(utcMs, zone), highWater)
        // At most a day's distinct local minutes can be skipped by an overlap.
        // A gap is skipped in one step. Fail closed for a malformed clock.
        repeat(1_441) {
            val occurrence = next(schedule, cursor) ?: return null
            val at = resolve(occurrence, zone)
            val atLocal = ScheduleClock.localNowMs(at, zone)
            val canonical = latest(schedule, atLocal)
            if (at > utcMs && canonical?.action == ScheduleAction.Wake &&
                canonical.atLocalMs > highWater && resolve(canonical.atLocalMs, zone) == at
            ) {
                return WakeInstant(canonical.atLocalMs, at)
            }
            cursor = maxOf(occurrence, atLocal)
        }
        return null
    }
}
