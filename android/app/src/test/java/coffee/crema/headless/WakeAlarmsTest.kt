package coffee.crema.headless

import android.app.AlarmManager
import android.app.Application
import androidx.test.core.app.ApplicationProvider
import coffee.crema.core.MachineSchedule
import coffee.crema.core.SleepTime
import coffee.crema.core.WakeTime
import coffee.crema.settings.AppPrefs
import coffee.crema.settings.SettingsStore
import coffee.crema.ui.coreJson
import java.time.Instant
import java.util.TimeZone
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowAlarmManager
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class WakeAlarmsTest {
    private val app: Application get() = ApplicationProvider.getApplicationContext()
    private val alarms get() = shadowOf(app.getSystemService(AlarmManager::class.java))
    private val oldZone = TimeZone.getDefault()
    private val oldProcess = WakeAlarms.processId
    private val address = "02:00:00:00:00:01"
    private val schedule = MachineSchedule(true, listOf(WakeTime(7u, 0u, enabled = true)))
    private val config = assertNotNull(WakeAlarmConfig.of(address, "normal", false, schedule))
    private val due = Instant.parse("2026-12-08T07:00:00Z").toEpochMilli()

    @Before fun before() {
        TimeZone.setDefault(TimeZone.getTimeZone("UTC"))
        ShadowAlarmManager.setCanScheduleExactAlarms(true)
        setTime(due - 60_000)
    }

    @After fun after() {
        TimeZone.setDefault(oldZone)
        WakeAlarms.wallNow = System::currentTimeMillis
        WakeAlarms.processId = oldProcess
    }

    private fun setTime(at: Long) { WakeAlarms.wallNow = { at } }
    private fun arm(cfg: WakeAlarmConfig = config, model: UInt = 1u): ShadowAlarmManager.ScheduledAlarm {
        WakeAlarms.committed(app, cfg)
        WakeAlarms.observeModel(app, cfg, cfg.address, model)
        return assertNotNull(alarms.peekNextScheduledAlarm())
    }
    private fun id(alarm: ShadowAlarmManager.ScheduledAlarm) = shadowOf(alarm.operation).savedIntent.data!!.schemeSpecificPart!!

    @Test fun foregroundClaimPersistsAcrossColdHydrationAndRefusesDelayedAlarm() {
        val first = arm()
        assertEquals(due, first.triggerAtTime)
        assertEquals(AlarmManager.RTC_WAKEUP, first.type)
        assertEquals(ShadowAlarmManager.WINDOW_EXACT, first.windowLengthMs)
        assertTrue(first.allowWhileIdle)
        assertTrue(assertNotNull(first.operation).isImmutable)
        setTime(due)
        val receipt = assertNotNull(WakeAlarms.candidate(app, config))
        assertTrue(WakeAlarms.claim(app, config, receipt))
        assertTrue(WakeAlarms.claimed(app, config, receipt))
        assertNull(WakeAlarms.receive(app, id(first), config))
        assertNull(WakeAlarms.candidate(app, config))
        // No VM state was needed: the persisted record is read again on every
        // admission. Cold hydration of the identical committed prefs is not an edit.
        WakeAlarms.committed(app, config)
        assertFalse(WakeAlarms.claim(app, config, receipt))
        assertTrue(WakeAlarms.claimed(app, config, receipt))
        setTime(due - 1)
        WakeAlarms.committed(app, config, force = true)
        setTime(due)
        assertNull(WakeAlarms.candidate(app, config))
        assertEquals(due + 86_400_000, assertNotNull(alarms.peekNextScheduledAlarm()).triggerAtTime)
    }

    @Test fun earlyAndDuplicateDeliveriesCannotRelabelOrConsumeAnotherOccurrence() {
        val first = arm()
        val firstId = id(first)
        assertNull(WakeAlarms.receive(app, firstId, config), "early")
        val replacement = assertNotNull(alarms.peekNextScheduledAlarm())
        assertTrue(id(replacement) != firstId)
        assertEquals(due, replacement.triggerAtTime)
        setTime(due)
        assertNull(WakeAlarms.receive(app, firstId, config), "stale immutable PI")
        val receipt = assertNotNull(WakeAlarms.receive(app, id(replacement), config))
        assertNull(WakeAlarms.receive(app, id(replacement), config), "receipt already consumed")
        assertEquals(receipt, WakeAlarms.candidate(app, config), "both paths share the same occurrence")
        assertTrue(WakeAlarms.claim(app, config, receipt))
        assertFalse(WakeAlarms.claim(app, config, receipt))
    }

    @Test fun connectionWaitHasNoRollingGraceAndNewerSleepSupersedes() {
        val cfg = config.copy(schedule = schedule.copy(sleeps = listOf(SleepTime(7u, 5u, enabled = true))))
        val first = arm(cfg)
        setTime(due)
        val receipt = assertNotNull(WakeAlarms.receive(app, id(first), cfg))
        assertTrue(WakeAlarms.pending(app, cfg, receipt))
        setTime(due + 300_000)
        assertFalse(WakeAlarms.pending(app, cfg, receipt))
        assertFalse(WakeAlarms.claim(app, cfg, receipt))
        setTime(due + WakeAlarmTimes.grace + 1)
        assertFalse(WakeAlarms.claim(app, cfg, receipt))
    }

    @Test fun configEditDisarmsImmediatelyAndCommittedRearmUsesNewIdentity() {
        val first = arm()
        setTime(due)
        val receipt = assertNotNull(WakeAlarms.candidate(app, config))
        val new = config.copy(schedule = schedule.copy(wakes = listOf(WakeTime(8u, 0u, enabled = true))))
        val revision = WakeAlarms.beforePrefsSave(app, new)
        assertNull(alarms.peekNextScheduledAlarm())
        assertFalse(WakeAlarms.claim(app, config, receipt))
        WakeAlarms.committed(app, new, revision = revision)
        assertEquals(due + 3_600_000, assertNotNull(alarms.peekNextScheduledAlarm()).triggerAtTime)
        assertNull(WakeAlarms.receive(app, id(first), config))
        assertFalse(WakeAlarms.sameRevision(app, new, receipt))
    }

    @Test fun earlierPrefsCommitAndSystemRearmCannotClearTheLatestDesiredRevision(): Unit = runBlocking {
        val store = SettingsStore(app, coreJson)
        store.load()
        val on = AppPrefs(de1Address = address, machineSchedule = schedule)
        assertTrue(store.save(on))
        val first = arm()
        val oldRevision = store.prepareWakeConfig(on)
        val off = on.copy(machineSchedule = schedule.copy(enabled = false))
        val offRevision = store.prepareWakeConfig(off)
        val onRevision = store.prepareWakeConfig(on)
        assertTrue(onRevision != oldRevision && onRevision != offRevision)
        // A -> Off -> A: an older commit even with the same contents is not
        // the latest edit. Neither is a system rearm reading that old disk value.
        assertTrue(store.save(on, generation = 1, wakeRevision = oldRevision))
        WakeAlarms.committed(app, store.committedWakeConfig(), force = true, clockChanged = true)
        assertNull(alarms.peekNextScheduledAlarm())
        assertTrue(store.save(off, generation = 2, wakeRevision = offRevision))
        assertNull(alarms.peekNextScheduledAlarm())
        setTime(due)
        assertNull(WakeAlarms.receive(app, id(first), config))
        assertNull(WakeAlarms.candidate(app, config))
        assertTrue(store.save(on, generation = 3, wakeRevision = onRevision))
        assertEquals(due + 86_400_000, assertNotNull(alarms.peekNextScheduledAlarm()).triggerAtTime)
    }

    @Test fun restartWithAnOlderCommittedConfigStaysDisarmedUntilExplicitEdit(): Unit = runBlocking {
        val store = SettingsStore(app, coreJson)
        store.load()
        val on = AppPrefs(de1Address = address, machineSchedule = schedule)
        assertTrue(store.save(on))
        val first = arm()
        val oldRevision = store.prepareWakeConfig(on)
        val off = on.copy(machineSchedule = schedule.copy(enabled = false))
        assertNotNull(store.prepareWakeConfig(off))
        assertTrue(store.save(on, generation = 1, wakeRevision = oldRevision))
        // Kill before the latest save. A new process sees the older file,
        // but the private journal still remembers the user's disable intent.
        WakeAlarms.processId = "restarted"
        val restarted = SettingsStore(app, coreJson)
        assertEquals(config, WakeAlarmConfig.of(restarted.load()))
        WakeAlarms.committed(app, restarted.committedWakeConfig(), force = true, clockChanged = true)
        assertTrue(WakeAlarms.savePending(app))
        assertNull(alarms.peekNextScheduledAlarm())
        // An unrelated numbered save cannot settle the abandoned edit.
        val unrelated = on.copy(themeMode = "dark")
        assertNull(restarted.prepareWakeConfig(unrelated))
        assertTrue(restarted.save(unrelated, generation = 1))
        assertTrue(WakeAlarms.savePending(app))
        // Neither a later bare commit of the desired config nor a second
        // cold boot silently abandons the persisted recovery hold.
        assertTrue(restarted.save(off, generation = 2))
        WakeAlarms.processId = "restarted-again"
        WakeAlarms.committed(app, restarted.committedWakeConfig(), force = true)
        assertTrue(WakeAlarms.savePending(app))
        setTime(due)
        assertNull(WakeAlarms.receive(app, id(first), config))
        assertNull(WakeAlarms.candidate(app, config))
        val revision = assertNotNull(restarted.prepareWakeConfig(on, settleRecovery = true))
        assertTrue(restarted.save(on, generation = 3, wakeRevision = revision))
        assertFalse(WakeAlarms.savePending(app))
        assertEquals(due + 86_400_000, assertNotNull(alarms.peekNextScheduledAlarm()).triggerAtTime)
    }

    @Test fun restartRecoversAnEditThatActuallyReachedCommittedDisk(): Unit = runBlocking {
        val store = SettingsStore(app, coreJson)
        store.load()
        val on = AppPrefs(de1Address = address, machineSchedule = schedule)
        assertTrue(store.save(on))
        arm()
        val changed = on.copy(machineSchedule = schedule.copy(wakes = listOf(WakeTime(8u, 0u, enabled = true))))
        assertNotNull(store.prepareWakeConfig(changed))
        // Write the desired file but omit settlement, modeling a kill between
        // the successful write and the journal callback.
        assertTrue(store.save(changed))
        assertTrue(WakeAlarms.savePending(app))
        WakeAlarms.processId = "restarted"
        WakeAlarms.committed(app, store.committedWakeConfig(), force = true)
        assertFalse(WakeAlarms.savePending(app))
        assertEquals(due + 3_600_000, assertNotNull(alarms.peekNextScheduledAlarm()).triggerAtTime)
    }

    @Test fun rearmOnlyForRememberedClassicAndExactPermission() {
        WakeAlarms.committed(app, config)
        assertNull(alarms.peekNextScheduledAlarm(), "unknown model")
        WakeAlarms.observeModel(app, config, "02:00:00:00:00:02", 1u)
        assertNull(alarms.peekNextScheduledAlarm(), "wrong target")
        WakeAlarms.observeModel(app, config, address, 128u)
        assertNull(alarms.peekNextScheduledAlarm(), "Bengle")
        WakeAlarms.observeModel(app, config, address, 8u)
        assertNull(alarms.peekNextScheduledAlarm(), "unrecognized model")
        ShadowAlarmManager.setCanScheduleExactAlarms(false)
        WakeAlarms.observeModel(app, config, address, 1u)
        assertNull(alarms.peekNextScheduledAlarm(), "no inexact fallback")
        setTime(due)
        assertNotNull(WakeAlarms.candidate(app, config), "open Crema may still wake")
        WakeAlarms.committed(app, null)
        assertNull(WakeAlarms.candidate(app, config), "remote/unpaired")
        ShadowAlarmManager.setCanScheduleExactAlarms(true)
        WakeAlarms.committed(app, config)
        assertNull(alarms.peekNextScheduledAlarm(), "learn the current target again")
    }

    @Test fun committedPrefsTurnOffDisarmsAndDoesNotResetTheClaim(): Unit = runBlocking {
        val store = SettingsStore(app, coreJson)
        store.load()
        val prefs = AppPrefs(de1Address = address, machineSchedule = schedule)
        assertTrue(store.save(prefs))
        assertEquals(config, store.committedWakeConfig())
        val first = arm()
        setTime(due)
        val receipt = assertNotNull(WakeAlarms.candidate(app, config))
        assertTrue(WakeAlarms.claim(app, config, receipt))
        val off = prefs.copy(machineSchedule = schedule.copy(enabled = false))
        val offRevision = store.prepareWakeConfig(off)
        assertNull(alarms.peekNextScheduledAlarm())
        assertTrue(store.save(off, wakeRevision = offRevision))
        assertEquals(false, store.committedWakeConfig()?.schedule?.enabled)
        assertNull(WakeAlarms.receive(app, id(first), config))
        assertFalse(WakeAlarms.claimed(app, config, receipt))
        // Re-enable while the old occurrence is still due: this is an edit,
        // not a new occurrence and never a reset of the monotonic claim.
        val onRevision = store.prepareWakeConfig(prefs)
        assertTrue(store.save(prefs, wakeRevision = onRevision))
        assertNull(WakeAlarms.candidate(app, config))
        assertNotNull(alarms.peekNextScheduledAlarm())
    }
}
