package coffee.crema.headless

import android.app.AlarmManager
import android.app.Application
import android.content.Intent
import androidx.test.core.app.ApplicationProvider
import coffee.crema.core.MachineSchedule
import coffee.crema.core.WakeTime
import org.junit.After
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowAlarmManager
import java.time.LocalDateTime
import java.time.ZoneId
import java.time.ZoneOffset
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull

/**
 * The scheduled wake's alarm (B1-4; session-holder deep dive §7.4 and §7.6
 * rows 10-12, 16, 24): what arms it, for when, and what never does.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class WakeAlarmsTest {
    private val app: Application get() = ApplicationProvider.getApplicationContext()
    private val alarms get() = shadowOf(app.getSystemService(AlarmManager::class.java))
    private val address = "02:00:00:00:00:01"
    private val zone = ZoneId.of("America/Los_Angeles")
    private val now = LocalDateTime.parse("2026-12-07T06:00").toInstant(ZoneOffset.ofHours(-8)).toEpochMilli()
    private val sevenAm = LocalDateTime.parse("2026-12-07T07:00").toInstant(ZoneOffset.ofHours(-8)).toEpochMilli()

    private val schedule = MachineSchedule(
        enabled = true,
        wakes = listOf(WakeTime(hour = 7u, minute = 0u, enabled = true)),
    )

    private fun plan(
        schedule: MachineSchedule? = this.schedule,
        address: String? = this.address,
        role: String = "normal",
        replay: Boolean = false,
    ) = WakeAlarms.Plan(schedule, address, role, replay)

    @Before
    fun setUp() {
        WakeAlarms.wallNow = { now }
        WakeAlarms.zone = { zone }
        ShadowAlarmManager.setCanScheduleExactAlarms(true)
        WakeAlarms.noteModel(app, address.lowercase(), 1u) // a classic DE1, seen on a link
    }

    @After
    fun tearDown() {
        WakeAlarms.wallNow = System::currentTimeMillis
        WakeAlarms.zone = ZoneId::systemDefault
        WakeAlarms.arm(app, null)
    }

    @Test
    fun the_next_wake_is_armed_exact_for_its_occurrence() {
        WakeAlarms.arm(app, plan())
        val armed = assertNotNull(alarms.nextScheduledAlarm)
        assertEquals(AlarmManager.RTC_WAKEUP, armed.type)
        assertEquals(sevenAm, armed.triggerAtTime)
        assertEquals(true, armed.isAllowWhileIdle)
        val intent: Intent = shadowOf(armed.operation).savedIntent
        assertEquals(WakeAlarms.ACTION_WAKE, intent.action)
        assertEquals(sevenAm, intent.getLongExtra(WakeAlarms.EXTRA_DUE, 0))
        val local = LocalDateTime.parse("2026-12-07T07:00").toInstant(ZoneOffset.UTC).toEpochMilli()
        assertEquals(local, intent.getLongExtra(WakeAlarms.EXTRA_OCCURRENCE, 0))
        assertEquals(WakeInstant(local, sevenAm), WakeAlarms.armed(app))
    }

    /** Remotes never arm (B1-remote), nor a replay, a device with no DE1,
     *  a schedule that's off, a Bengle or a DE1 never seen, or without
     *  exact alarms (B1-alarm: no inexact one). Each disarms what stood. */
    @Test
    fun what_never_arms() {
        val cases = listOf<Pair<String, () -> Unit>>(
            "remote" to { WakeAlarms.arm(app, plan(role = "secondary")) },
            "replay" to { WakeAlarms.arm(app, plan(replay = true)) },
            "no DE1" to { WakeAlarms.arm(app, plan(address = null)) },
            "off" to { WakeAlarms.arm(app, plan(schedule = schedule.copy(enabled = false))) },
            "no prefs" to { WakeAlarms.arm(app, null) },
            "another DE1" to { WakeAlarms.arm(app, plan(address = "02:00:00:00:00:02")) },
            "Bengle" to {
                WakeAlarms.noteModel(app, address, 128u)
                WakeAlarms.arm(app, plan())
            },
            "no exact alarms" to {
                ShadowAlarmManager.setCanScheduleExactAlarms(false)
                WakeAlarms.arm(app, plan())
            },
        )
        for ((name, disarm) in cases) {
            ShadowAlarmManager.setCanScheduleExactAlarms(true)
            WakeAlarms.noteModel(app, address, 1u)
            WakeAlarms.arm(app, plan())
            assertNotNull(alarms.nextScheduledAlarm, name)
            disarm()
            assertNull(alarms.nextScheduledAlarm, name)
            assertNull(WakeAlarms.armed(app), name)
        }
    }

    /** A hub arms as a normal device does. */
    @Test
    fun a_hub_arms() {
        WakeAlarms.arm(app, plan(role = "primary"))
        assertNotNull(alarms.nextScheduledAlarm)
    }

    /** Re-arming is idempotent; an edit moves the one alarm; a forced re-arm
     *  (boot, a package replace) sets it again. */
    @Test
    fun one_alarm_follows_the_schedule() {
        WakeAlarms.arm(app, plan())
        WakeAlarms.arm(app, plan())
        assertEquals(1, alarms.scheduledAlarms.size)
        val later = schedule.copy(wakes = listOf(WakeTime(hour = 8u, minute = 0u, enabled = true)))
        WakeAlarms.arm(app, plan(schedule = later))
        assertEquals(1, alarms.scheduledAlarms.size)
        assertEquals(sevenAm + 3_600_000, alarms.nextScheduledAlarm?.triggerAtTime)
        alarms.scheduledAlarms.toList().forEach { a -> a.operation?.let { app.getSystemService(AlarmManager::class.java).cancel(it) } }
        WakeAlarms.arm(app, plan(schedule = later))
        assertNull(alarms.nextScheduledAlarm, "the same wake: not re-set")
        WakeAlarms.arm(app, plan(schedule = later), force = true)
        assertNotNull(alarms.nextScheduledAlarm)
    }

    /** Row 11: a zone change re-arms for the new zone's local time. */
    @Test
    fun a_zone_change_moves_the_alarm() {
        WakeAlarms.arm(app, plan())
        WakeAlarms.zone = { ZoneId.of("America/New_York") }
        WakeAlarms.arm(app, plan(), force = true)
        val eastern = LocalDateTime.parse("2026-12-07T07:00").toInstant(ZoneOffset.ofHours(-5)).toEpochMilli()
        // 07:00 Eastern is 04:00 Pacific, already past at 06:00 Pacific: tomorrow's.
        assertEquals(eastern + 86_400_000, alarms.nextScheduledAlarm?.triggerAtTime)
    }
}
