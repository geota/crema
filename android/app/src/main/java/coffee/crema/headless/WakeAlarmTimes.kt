package coffee.crema.headless

import coffee.crema.core.MachineSchedule
import coffee.crema.core.scheduleNextDueJson
import coffee.crema.ui.ScheduleClock
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import java.time.Instant
import java.time.LocalDateTime
import java.time.ZoneId
import java.time.ZoneOffset

/** One scheduled wake to arm: occurrence [occurrenceLocalMs] (local
 *  wall-clock ms, its identity in the core) at UTC [atUtcMs]. */
data class WakeInstant(val occurrenceLocalMs: Long, val atUtcMs: Long)

/**
 * When the scheduled wake's alarm goes off (B1-4). Which wake comes next is
 * the core's (`schedule_next_due`); this only places a local time on the
 * zone's timeline, the one thing the core can't know.
 */
internal object WakeAlarmTimes {
    @Serializable
    private data class Query(val schedule: MachineSchedule, val nowLocalMs: Long)

    /** The core's spelling: absent, not null, for a list left unset. */
    private val json = Json { ignoreUnknownKeys = true; explicitNulls = false }

    /** The most occurrences [next] steps over: a fall-back's repeated hour
     *  holds at most a day's distinct minutes. Fails closed past it. */
    private const val MAX_STEPS = 1_441

    /** The core's next wake occurrence strictly after local [localMs], or null. */
    fun nextDue(schedule: MachineSchedule, localMs: Long): Long? = json.decodeFromString<Long?>(
        scheduleNextDueJson(json.encodeToString(Query.serializer(), Query(schedule, localMs))),
    )

    /**
     * Local wall-clock [localMs] as an instant in [zone]: the first of the
     * two in a fall-back's repeated hour (the in-process tick fires it
     * there too, and latches it), the end of the gap for a time a
     * spring-forward skips (the tick's first after the jump).
     */
    fun resolve(localMs: Long, zone: ZoneId): Long {
        val local = LocalDateTime.ofInstant(Instant.ofEpochMilli(localMs), ZoneOffset.UTC)
        val offset = zone.rules.getValidOffsets(local).firstOrNull()
        return offset?.let { local.toInstant(it).toEpochMilli() }
            ?: zone.rules.getTransition(local).instant.toEpochMilli()
    }

    /**
     * The next wake to arm after UTC [utcMs] in [zone]: the first
     * occurrence after the local time now whose instant is still ahead. In a
     * fall-back's second pass the repeated times already had theirs, so it
     * steps over them instead of arming one in the past.
     */
    fun next(schedule: MachineSchedule, utcMs: Long, zone: ZoneId): WakeInstant? {
        var cursor = ScheduleClock.localNowMs(utcMs, zone)
        repeat(MAX_STEPS) {
            val occurrence = nextDue(schedule, cursor) ?: return null
            val at = resolve(occurrence, zone)
            if (at > utcMs) return WakeInstant(occurrence, at)
            cursor = occurrence
        }
        return null
    }
}
