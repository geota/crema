package coffee.crema.ui

import android.Manifest
import android.app.NotificationManager
import android.bluetooth.BluetoothManager
import androidx.lifecycle.viewModelScope
import androidx.test.core.app.ApplicationProvider
import coffee.crema.NotificationSwitches
import coffee.crema.SessionEnd
import coffee.crema.SessionMode
import coffee.crema.ble.De1ConnectionService
import coffee.crema.headless.HeadlessWindow
import coffee.crema.headless.WindowActionReceiver
import coffee.crema.headless.WindowReason
import coffee.crema.headless.WakeAlarms
import coffee.crema.headless.WakeAlarmReceiver
import coffee.crema.core.MachineSchedule
import coffee.crema.core.WakeTime
import coffee.crema.settings.AppPrefs
import coffee.crema.settings.SettingsStore
import android.app.AlarmManager
import java.time.Instant
import java.time.ZoneId
import org.robolectric.shadows.ShadowAlarmManager
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.isActive
import org.junit.After
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowPowerManager
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertSame
import kotlin.test.assertTrue

/**
 * The headless window in a real session (#821; session-holder deep dive §7.3
 * and §7.6 rows 18 and 20, review-b13's changes 5, 7, 8 and 11): started
 * through the session owner, with the keep-alive service driven by
 * Robolectric. The window's own state machine is [HeadlessWindowTest]'s.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = SessionTestApp::class, sdk = [35])
class HeadlessWindowSessionTest {

    private val app: SessionTestApp get() = ApplicationProvider.getApplicationContext()
    private var quitFires = 0

    @Before
    fun setUp() {
        shadowOf(app).grantPermissions(Manifest.permission.BLUETOOTH_CONNECT, Manifest.permission.POST_NOTIFICATIONS)
        shadowOf(app.getSystemService(BluetoothManager::class.java).adapter).setEnabled(true)
    }

    @After
    fun tearDown() {
        app.endSession(SessionEnd.HeadlessDone)
        VmHarness.idle()
        VmHarness.settleEnded()
        QuitSleep.reset()
        De1ConnectionService.goForeground = DEFAULT_GO_FOREGROUND
        De1ConnectionService.onForeground = null
        // The service's statics outlive a Robolectric service that never got onDestroy.
        De1ConnectionService.inForeground = false
        De1ConnectionService.wanted = false
        WakeAlarms.wallNow = System::currentTimeMillis
        NotificationSwitches.setMaster(app, true)
        NotificationSwitches.setBackgroundWake(app, true)
    }

    /** Start through the owner before the remembered devices hydrate. With no
     *  DE1 paired, a fast load could otherwise refuse the start before the
     *  test can run the service. [beforeHydration] can exercise that held state. */
    private fun startWindow(
        reason: WindowReason = WindowReason.WidgetWake,
        beforeHydration: (MainViewModel) -> Unit = {},
    ): MainViewModel {
        lateinit var vm: MainViewModel
        VmHarness.holdingStartupLoad {
            vm = VmHarness.buildWith {
                assertTrue(app.startWindow(reason))
                assertNotNull(app.liveSession())
            }
            VmHarness.idle()
            QuitSleep.install { quitFires++; null }
            beforeHydration(vm)
        }
        return vm
    }

    /**
     * Wait for [vm]'s window to end. With no DE1 paired it ends once the
     * startup load has hydrated the remembered devices: until then its
     * preflight says Wait, and that load reads on IO, so one idle() can
     * return before it (the CI failure in review-952's finding 1).
     */
    private fun awaitWindowEnded(vm: MainViewModel) {
        VmHarness.idleUntil("the window ended") { !vm.windowForTest.live }
    }

    /** The keep-alive service's start, as the platform runs it. */
    private fun runService() = Robolectric.buildService(De1ConnectionService::class.java).create().startCommand(0, 1)

    private fun notices(): List<String> =
        shadowOf(app.getSystemService(NotificationManager::class.java)).allNotifications
            .filter { it.channelId == coffee.crema.WakeNotices.CHANNEL_ID }
            .map { "${it.extras.getCharSequence("android.title")}: ${it.extras.getCharSequence("android.text")}" }

    @Test
    fun aWindowBuildsAHeadlessSessionAndStartsTheKeepAliveInsideTheCall() {
        val vm = startWindow()
        assertEquals(SessionMode.Headless, app.sessions.mode)
        assertEquals(HeadlessWindow.Phase.Starting, vm.windowForTest.phase, "waits for the service")
        val started = shadowOf(app).nextStartedService
        assertEquals(De1ConnectionService::class.java.name, started?.component?.className)
    }

    @Test
    fun noPairedDe1EndsTheWindowWithANoticeAndNoSleepOnQuit() {
        val vm = startWindow()
        runService()
        awaitWindowEnded(vm)
        assertNull(app.liveSession(), "the window ended the session it built")
        assertEquals(0, quitFires, "HeadlessDone skips sleep-on-quit")
        assertEquals(listOf("Crema couldn't wake your DE1: No DE1 is paired with Crema."), notices())
    }

    @Test
    fun backgroundWakeUpdatesOffMeansNoNotice() {
        NotificationSwitches.setBackgroundWake(app, false)
        val vm = startWindow()
        runService()
        awaitWindowEnded(vm)
        assertNull(app.liveSession())
        assertTrue(notices().isEmpty())
    }

    @Test
    fun theMasterSwitchOffMeansNoNoticeEither() {
        NotificationSwitches.setMaster(app, false)
        val vm = startWindow()
        runService()
        awaitWindowEnded(vm)
        assertTrue(notices().isEmpty())
    }

    @Test
    fun row18_aRefusedStartForegroundEndsWithANotice() {
        De1ConnectionService.goForeground = { _, _, _ -> throw SecurityException("Nearby devices revoked") }
        startWindow()
        val service = runService().get()
        VmHarness.idle()
        assertTrue(shadowOf(service).isStoppedBySelf)
        assertNull(app.liveSession())
        assertEquals(
            listOf("Crema couldn't wake your DE1: Android didn't let Crema start in the background."),
            notices(),
        )
    }

    @Test
    fun bluetoothOffFailsBeforeTheServiceStarts() {
        shadowOf(app.getSystemService(BluetoothManager::class.java).adapter).setEnabled(false)
        startWindow()
        VmHarness.idle()
        assertNull(shadowOf(app).nextStartedService)
        assertNull(app.liveSession())
        assertEquals(listOf("Crema couldn't wake your DE1: Bluetooth is off."), notices())
    }

    /** A window held in Starting: the service runs (wake lock held) but the
     *  window never hears back, so it stays unattended. */
    private fun unattendedWindow(): Pair<MainViewModel, De1ConnectionService> {
        val vm = startWindow()
        De1ConnectionService.onForeground = null
        val service = runService().get()
        VmHarness.awaitJob("startup with no paired DE1", vm.startupLoad)
        assertEquals(HeadlessWindow.Phase.Starting, vm.windowForTest.phase)
        assertTrue(vm.windowUnattended)
        return vm to service
    }

    @Test
    fun aSwipeDuringAnUnattendedWindowLeavesTheServiceTheWakeLockAndTheSession() {
        val (vm, service) = unattendedWindow()
        service.onTaskRemoved(null)
        Robolectric.buildService(QuitSleepService::class.java).create().get().onTaskRemoved(null)
        VmHarness.idle()
        assertFalse(shadowOf(service).isStoppedBySelf, "the service carries on")
        assertTrue(ShadowPowerManager.getLatestWakeLock()?.isHeld == true, "the wake lock is held")
        assertSame(vm, app.liveSession())
        assertTrue(vm.viewModelScope.isActive)
        assertEquals(0, quitFires, "nothing slept")
    }

    @Test
    fun row20_openingCremaAttachesAndALaterSwipeIsAQuit() {
        val (vm, service) = unattendedWindow()
        val activity = Robolectric.buildActivity(MainActivity::class.java).setup().get()
        VmHarness.idle()
        assertSame(vm, activity.viewModel, "no new session, no reconnect")
        assertFalse(vm.windowUnattended, "the window detached")
        assertFalse(vm.uiStartupWaitingForTest, "the deferred startup ran")
        service.onTaskRemoved(null)
        VmHarness.idle()
        assertTrue(shadowOf(service).isStoppedBySelf)
        assertNull(app.liveSession(), "a swipe after opening is a quit")
        assertEquals(1, quitFires)
    }

    @Test
    fun withCremaOpenThereIsNoWindow() {
        val vm = VmHarness.buildWith { app.session(SessionMode.Activity) }
        VmHarness.idle()
        assertTrue(app.startWindow(WindowReason.WidgetWake))
        VmHarness.idle()
        assertFalse(vm.windowForTest.live)
        assertNull(shadowOf(app).nextStartedService, "no keep-alive for it")
    }

    @Test
    fun aStaleActionWithNoSessionNeverBuildsOne() {
        val binding = coffee.crema.headless.WindowActionBinding(1, "closed-window", null)
        for (action in listOf(
            WindowActionReceiver.ACTION_BACKSTOP,
            WindowActionReceiver.ACTION_SLEEP_NOW,
            WindowActionReceiver.ACTION_KEEP_AWAKE,
        )) {
            val pi = WindowActionReceiver.pending(app, action, binding)
            WindowActionReceiver().onReceive(app, shadowOf(pi).savedIntent)
        }
        WindowActionReceiver.cancelActions(app, binding)
        VmHarness.idle()
        assertNull(app.liveSession())
    }

    /** The 15 s ticker checks the deadlines with no input at all: a service
     *  that never comes to the foreground ends the window at the next tick. */
    @Test
    fun theTickerEndsAWindowWhoseDeadlinePassedWithNoInput() {
        val vm = startWindow() // no runService(): Starting waits for the service
        assertEquals(HeadlessWindow.Phase.Starting, vm.windowForTest.phase)
        val looper = shadowOf(android.os.Looper.getMainLooper())
        looper.idleFor(java.time.Duration.ofMillis(HeadlessWindow.FOREGROUND_TIMEOUT_MS + 1_000))
        assertTrue(vm.windowForTest.live, "past the deadline, but nothing has checked it yet")
        looper.idleFor(java.time.Duration.ofSeconds(15))
        assertFalse(vm.windowForTest.live, "the tick checked the deadline")
    }

    /** Root cause of the CI failure (review-952 finding 1): before the
     *  startup load hydrates the devices the preflight says Wait, and the
     *  window ends at the hydration, not before. */
    @Test
    fun aWindowStartedBeforeTheDevicesHydrateWaitsThenEndsAtTheHydration() {
        val vm = startWindow { held ->
            runService()
            VmHarness.idle()
            assertEquals(HeadlessWindow.Phase.Connecting, held.windowForTest.phase, "preflight waits for hydration")
        }
        awaitWindowEnded(vm)
        assertEquals(listOf("Crema couldn't wake your DE1: No DE1 is paired with Crema."), notices())
    }

    @Test
    fun theBackstopIsArmedForTheWindowAndCancelledAtItsEnd() {
        val vm = startWindow()
        val alarms = shadowOf(app.getSystemService(android.app.AlarmManager::class.java))
        val armed = assertNotNull(alarms.nextScheduledAlarm, "armed while the window runs")
        assertEquals(android.app.AlarmManager.ELAPSED_REALTIME_WAKEUP, armed.type)
        assertEquals(vm.windowForTest.windowId, shadowOf(armed.operation).savedIntent.getIntExtra(WindowActionReceiver.EXTRA_WINDOW_ID, 0))
        val binding = assertNotNull(vm.windowForTest.actionBinding)
        val actions = listOf(WindowActionReceiver.ACTION_SLEEP_NOW, WindowActionReceiver.ACTION_KEEP_AWAKE)
            .map { WindowActionReceiver.pending(app, it, binding) }
        runService() // no paired DE1: the window ends
        awaitWindowEnded(vm)
        assertNull(alarms.nextScheduledAlarm, "cancelled at the end")
        assertTrue(shadowOf(armed.operation).isCanceled)
        assertTrue(actions.all { shadowOf(it).isCanceled }, "all outstanding window actions revoked")
    }

    @Test
    fun exactAlarmStartsOneWindowBeforeHydrationAndTurnOffPersistsWithoutSleeping() {
        ShadowAlarmManager.setCanScheduleExactAlarms(true)
        val now = System.currentTimeMillis()
        val next = Instant.ofEpochMilli(now).atZone(ZoneId.systemDefault()).plusMinutes(2).withSecond(0).withNano(0)
        val due = next.toInstant().toEpochMilli()
        WakeAlarms.wallNow = { now }
        val address = "02:00:00:00:00:01"
        val settings = SettingsStore(app, coreJson)
        runBlocking {
            settings.load()
            assertTrue(settings.save(AppPrefs(de1Address = address,
                machineSchedule = MachineSchedule(true, listOf(WakeTime(next.hour.toUByte(), next.minute.toUByte(), enabled = true))))))
        }
        val config = assertNotNull(settings.committedWakeConfig())
        WakeAlarms.observeModel(app, config, address, 1u)
        val alarms = shadowOf(app.getSystemService(AlarmManager::class.java))
        val armed = assertNotNull(alarms.peekNextScheduledAlarm())
        assertEquals(due, armed.triggerAtTime)
        val intent = shadowOf(armed.operation).savedIntent
        WakeAlarms.wallNow = { due }
        lateinit var vm: MainViewModel
        VmHarness.holdingStartupLoad {
            vm = VmHarness.buildWith {
                WakeAlarmReceiver().onReceive(app, intent)
                assertNotNull(app.liveSession())
            }
            assertEquals(HeadlessWindow.Phase.Starting, vm.windowForTest.phase)
            assertNotNull(vm.windowForTest.scheduledReceipt)
            assertFalse(vm.windowForTest.scheduleReady)
            val id = vm.windowForTest.windowId
            WakeAlarmReceiver().onReceive(app, intent)
            assertEquals(id, vm.windowForTest.windowId, "the consumed immutable alarm cannot start another window")
            runService()
            VmHarness.idle()
            assertEquals(HeadlessWindow.Phase.Connecting, vm.windowForTest.phase)
            assertFalse(vm.windowForTest.scheduleReady, "service alone is not enough")
        }
        VmHarness.awaitStartupLoaded(vm)
        assertTrue(vm.windowForTest.live)
        assertFalse(vm.windowForTest.scheduleReady, "no READY link")
        val binding = assertNotNull(vm.windowForTest.actionBinding)
        val receipt = assertNotNull(vm.windowForTest.scheduledReceipt)
        assertTrue(vm.windowForTest.canTurnOffSchedule(binding))
        assertTrue(WakeAlarms.sameRevision(app, settings.committedWakeConfig(), receipt))
        val notification = De1ConnectionService.buildNotification(app, De1ConnectionService.mode)
        val turnOff = notification.actions.single { it.title == "Turn off schedule" }.actionIntent
        assertTrue(shadowOf(turnOff).isImmutable)
        WindowActionReceiver().onReceive(app, shadowOf(turnOff).savedIntent)
        VmHarness.idleUntil("schedule disabled in committed prefs") { settings.committedWakeConfig()?.schedule?.enabled == false }
        assertFalse(WakeAlarms.sameRevision(app, settings.committedWakeConfig(), receipt))
        assertEquals(HeadlessWindow.Phase.Connecting, vm.windowForTest.phase, "turn off is not Sleep now")
        assertFalse(alarms.scheduledAlarms.any { it.type == AlarmManager.RTC_WAKEUP }, "future wake cancelled")
        app.endSession(SessionEnd.HeadlessDone)
        VmHarness.idle()
        assertTrue(shadowOf(turnOff).isCanceled, "window teardown revokes its notification action")
        assertFalse(vm.windowForTest.live)
        assertFalse(vm.windowForTest.matchesAction(binding))
    }

    @Test
    fun failedScheduleSaveDisarmsAndSurfacesTheFailure() {
        ShadowAlarmManager.setCanScheduleExactAlarms(true)
        val now = System.currentTimeMillis()
        val next = Instant.ofEpochMilli(now).atZone(ZoneId.systemDefault()).plusMinutes(2)
        WakeAlarms.wallNow = { now }
        val address = "02:00:00:00:00:01"
        val schedule = MachineSchedule(true, listOf(WakeTime(next.hour.toUByte(), next.minute.toUByte(), enabled = true)))
        val store = SettingsStore(app, coreJson)
        runBlocking {
            store.load()
            assertTrue(store.save(AppPrefs(de1Address = address, machineSchedule = schedule)))
        }
        val config = assertNotNull(store.committedWakeConfig())
        WakeAlarms.observeModel(app, config, address, 1u)
        val alarms = shadowOf(app.getSystemService(AlarmManager::class.java))
        assertNotNull(alarms.peekNextScheduledAlarm())
        val vm = VmHarness.buildWith { app.session(SessionMode.Activity) }
        VmHarness.awaitStartupLoaded(vm)
        val file = java.io.File(app.filesDir, SettingsStore.FILE_NAME)
        coffee.crema.persist.SafeFile.closeSaves(file)
        try {
            vm.setMachineSchedule(schedule.copy(enabled = false))
            VmHarness.idleUntil("schedule save failure surfaced") {
                vm.ui.value.userMessages.any { it.contains("Couldn't save your wake schedule") }
            }
            assertEquals(true, store.committedWakeConfig()?.schedule?.enabled)
            assertTrue(WakeAlarms.savePending(app))
            assertFalse(alarms.scheduledAlarms.any { it.type == AlarmManager.RTC_WAKEUP })
        } finally {
            coffee.crema.persist.SafeFile.openSaves(file)
        }
    }

    private companion object {
        val DEFAULT_GO_FOREGROUND = De1ConnectionService.goForeground
    }
}
