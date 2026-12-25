package coffee.crema.headless

import android.app.AlarmManager
import android.app.Application
import android.content.Intent
import androidx.test.core.app.ApplicationProvider
import coffee.crema.core.MachineSchedule
import coffee.crema.core.ScheduleLatch
import coffee.crema.core.ScheduleTicket
import coffee.crema.core.WakeTime
import coffee.crema.persist.SafeFile
import coffee.crema.settings.AppPrefs
import coffee.crema.settings.SettingsStore
import coffee.crema.ui.coreJson
import kotlinx.coroutines.runBlocking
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
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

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
        WakeAlarms.cancelBackstop(app)
        SafeFile.resetForTest()
    }

    private val wakeAlarms get() = alarms.scheduledAlarms.filter { shadowOf(it.operation).savedIntent.action == WakeAlarms.ACTION_WAKE }
    private val backstops get() = alarms.scheduledAlarms.filter { shadowOf(it.operation).savedIntent.action == WakeAlarms.ACTION_BACKSTOP }

    /** The prefs as committed, with the schedule on, for this DE1. */
    private fun commit(prefs: AppPrefs = AppPrefs(machineSchedule = schedule, de1Address = address)) {
        SafeFile.openAllForTest()
        runBlocking { SettingsStore(app, coreJson).save(prefs) }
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
        val revision = WakeAlarms.revision(app)
        assertEquals(revision.toLong(), intent.getLongExtra(WakeAlarms.EXTRA_REVISION, -1))
        assertEquals(address, intent.getStringExtra(WakeAlarms.EXTRA_MACHINE))
        val ticket = ScheduleTicket(local, sevenAm, revision, address)
        assertEquals(ticket, WakeAlarms.armed(app))
        assertEquals(ticket, WakeAlarms.ticketOf(intent), "the alarm carries its own ticket")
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

    /** Erase all data (#1273): neither alarm stays armed, and nothing of the DE1, the schedule or the latch is kept. */
    @Test
    fun erase_cancels_both_alarms_and_keeps_nothing() {
        WakeAlarms.arm(app, plan())
        WakeAlarms.saveLatch(app, ScheduleLatch(wake = 1L, sleep = 2L))
        WakeAlarms.noteUnattendedWake(app, capMin = 30)
        assertEquals(1, wakeAlarms.size)
        assertEquals(1, backstops.size)

        assertTrue(WakeAlarms.erase(app))

        assertTrue(wakeAlarms.isEmpty(), "the wake")
        assertTrue(backstops.isEmpty(), "the backstop")
        assertEquals(emptyMap(), app.getSharedPreferences(WakeAlarms.FILE, 0).all, "the file")
        assertFalse(WakeAlarms.classic(app, address), "the DE1 it was armed for")
        assertNull(WakeAlarms.armed(app))
        assertNull(WakeAlarms.backstopAt(app))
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
        WakeAlarms.arm(app, plan(schedule = later), force = true)
        assertEquals(1, alarms.scheduledAlarms.size)
    }

    /** B1-4 review 12: the record is not proof the system holds the alarm.
     *  One the system dropped (a force stop, a package replace: the alarm
     *  and its PendingIntent go) is set again by a plain re-arm. */
    @Test
    fun an_alarm_the_system_dropped_is_set_again() {
        WakeAlarms.arm(app, plan())
        val armed = assertNotNull(WakeAlarms.armed(app))
        dropAlarms()
        assertTrue(wakeAlarms.isEmpty())
        assertEquals(armed, WakeAlarms.armed(app), "the record survived")
        WakeAlarms.arm(app, plan())
        assertEquals(sevenAm, wakeAlarms.single().triggerAtTime)
    }

    /** The alarm going off arms the next one first, whatever its window
     *  does (B1-4 review 12: a crash building the session can't break the
     *  chain). */
    @Test
    fun the_alarm_going_off_arms_the_next_first() {
        commit()
        val armed = assertNotNull(WakeAlarms.armed(app))
        WakeAlarms.wallNow = { sevenAm + 1_000 }
        WakeAlarmReceiver().onReceive(
            app,
            Intent(app, WakeAlarmReceiver::class.java)
                .setAction(WakeAlarms.ACTION_WAKE)
                .putExtra(WakeAlarms.EXTRA_OCCURRENCE, armed.occurrenceMs)
                .putExtra(WakeAlarms.EXTRA_DUE, armed.dueUtcMs)
                .putExtra(WakeAlarms.EXTRA_REVISION, armed.revision.toLong())
                .putExtra(WakeAlarms.EXTRA_MACHINE, armed.machine),
        )
        assertEquals(sevenAm + 86_400_000, wakeAlarms.single().triggerAtTime)
        assertEquals(armed.occurrenceMs + 86_400_000, WakeAlarms.armed(app)?.occurrenceMs)
    }

    /** The other way round (a crash between setting the alarm and its
     *  record): an alarm the record doesn't know is still cancelled. */
    @Test
    fun an_alarm_with_no_record_is_cancelled() {
        WakeAlarms.arm(app, plan())
        app.getSharedPreferences(WakeAlarms.FILE, android.content.Context.MODE_PRIVATE).edit()
            .remove("armedOccurrence").remove("armedAt").remove("armedRevision").remove("armedMachine").commit()
        WakeAlarms.arm(app, plan(schedule = schedule.copy(enabled = false)))
        assertTrue(wakeAlarms.isEmpty())
    }

    /** What the system does to Crema's alarms on a force stop or a package
     *  replace: the alarms and their PendingIntents go. */
    private fun dropAlarms() {
        val manager = app.getSystemService(AlarmManager::class.java)
        alarms.scheduledAlarms.toList().forEach { a ->
            a.operation?.let {
                manager.cancel(it)
                it.cancel()
            }
        }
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

    /** B1-4 review 13: every committed change to the schedule moves the
     *  revision on, even one back to what it was; re-arming the same doesn't. */
    @Test
    fun the_revision_moves_on_with_every_schedule_change() {
        WakeAlarms.arm(app, plan())
        val first = WakeAlarms.revision(app)
        WakeAlarms.arm(app, plan())
        assertEquals(first, WakeAlarms.revision(app))
        val later = schedule.copy(wakes = listOf(WakeTime(hour = 8u, minute = 0u, enabled = true)))
        WakeAlarms.arm(app, plan(schedule = later))
        val second = WakeAlarms.revision(app)
        assertTrue(second > first)
        WakeAlarms.arm(app, plan())
        assertTrue(WakeAlarms.revision(app) > second, "back again is a new revision")
        assertEquals(WakeAlarms.revision(app), WakeAlarms.armed(app)?.revision)
    }

    /** B1-4 review 13: only the alarm armed now, with the committed prefs
     *  still arming it, is claimed; a stale one leaves the armed record. */
    @Test
    fun only_the_armed_alarm_is_claimed() {
        commit()
        val armed = assertNotNull(WakeAlarms.armed(app))
        for (stale in listOf(
            armed.copy(occurrenceMs = armed.occurrenceMs - 86_400_000),
            armed.copy(revision = armed.revision - 1uL),
            armed.copy(machine = "02:00:00:00:00:02"),
        )) {
            assertFalse(WakeAlarms.claim(app, stale), "$stale")
            assertEquals(armed, WakeAlarms.armed(app), "a stale alarm leaves the armed one")
        }
        assertTrue(WakeAlarms.claim(app, armed))
        assertNull(WakeAlarms.armed(app))
        assertFalse(WakeAlarms.claim(app, armed), "claimed once")
    }

    /** An alarm armed before the committed prefs changed is not claimed. */
    @Test
    fun an_alarm_the_prefs_no_longer_arm_is_not_claimed() {
        // The committed prefs moved to another DE1, while the record is
        // still the old one's (the re-arm hadn't landed).
        commit(AppPrefs(machineSchedule = schedule, de1Address = "02:00:00:00:00:02"))
        WakeAlarms.arm(app, plan())
        assertFalse(WakeAlarms.claim(app, assertNotNull(WakeAlarms.armed(app))))
    }

    /** B1-4 review 7: the committed schedule changed with the alarm's
     *  re-arm not yet landed: the alarm's revision is stale. */
    @Test
    fun an_alarm_from_an_older_schedule_is_not_claimed() {
        commit()
        val armed = assertNotNull(WakeAlarms.armed(app))
        // Another wake time lands in the file, its re-arm still on its way.
        val prefsFile = java.io.File(app.filesDir, SettingsStore.FILE_NAME)
        val original = prefsFile.readText()
        val edited = original.replace("\"hour\":7", "\"hour\":9")
        assertTrue(edited != original, original)
        SafeFile.write(prefsFile, edited)
        assertEquals(armed, WakeAlarms.armed(app))
        assertFalse(WakeAlarms.claim(app, armed))
    }

    /** B1-4 review 8: Turn off schedule works on the prefs as committed,
     *  before any session loaded them: the switch off, the alarm gone, the
     *  revision moved on (an alarm on its way is refused). */
    @Test
    fun turn_off_schedule_works_before_the_prefs_load() {
        commit()
        val armed = assertNotNull(WakeAlarms.armed(app))
        val before = runBlocking { SettingsStore(app, coreJson).load() }
        SafeFile.resetForTest() // a new process: nothing loaded
        assertTrue(runBlocking { SettingsStore(app, coreJson).turnOffSchedule() })
        assertTrue(wakeAlarms.isEmpty())
        assertNull(WakeAlarms.armed(app))
        assertTrue(WakeAlarms.revision(app) > armed.revision)
        assertFalse(WakeAlarms.claim(app, armed))
        SafeFile.openAllForTest()
        val stored = runBlocking { SettingsStore(app, coreJson).load() }
        assertEquals(before.machineSchedule?.copy(enabled = false), stored.machineSchedule, "only the switch")
        assertEquals(address, stored.de1Address)
    }

    /** B1-4 review 3: the occurrence latch outlives the process, never moving back. */
    @Test
    fun the_latch_is_kept() {
        assertEquals(ScheduleLatch(null, null), WakeAlarms.latch(app))
        WakeAlarms.saveLatch(app, ScheduleLatch(5L, null))
        WakeAlarms.saveLatch(app, ScheduleLatch(null, 9L))
        assertEquals(ScheduleLatch(5L, 9L), WakeAlarms.latch(app))
    }

    /** B1-4 review 4: an unattended wake arms the sleep backstop past its
     *  cap; the user taking over or the machine seen asleep cancels it; the
     *  system dropping it arms it again, at once if its time passed. */
    @Test
    fun the_sleep_backstop_follows_the_unattended_wake() {
        WakeAlarms.noteUnattendedWake(app, 120)
        val at = now + 120 * 60_000L + WakeAlarms.BACKSTOP_MARGIN_MS
        val armed = backstops.single()
        assertEquals(AlarmManager.RTC_WAKEUP, armed.type)
        assertEquals(at, armed.triggerAtTime)
        assertTrue(armed.isAllowWhileIdle)
        assertEquals(at, WakeAlarms.backstopAt(app))
        WakeAlarms.cancelBackstop(app)
        assertTrue(backstops.isEmpty())
        assertNull(WakeAlarms.backstopAt(app))

        // Inexact without exact-alarm access: late beats never.
        ShadowAlarmManager.setCanScheduleExactAlarms(false)
        WakeAlarms.noteUnattendedWake(app, 120)
        assertEquals(at, backstops.single().triggerAtTime)
        ShadowAlarmManager.setCanScheduleExactAlarms(true)

        // A reboot drops it; past its time it goes off at once.
        dropAlarms()
        WakeAlarms.wallNow = { at + 60_000 }
        WakeAlarms.rearmBackstop(app)
        assertEquals(at + 60_000, backstops.single().triggerAtTime)
        WakeAlarms.backstopFired(app)
        assertNull(WakeAlarms.backstopAt(app))
    }
}
