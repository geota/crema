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
import android.content.Intent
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
            // The DE1 link: each write is checked at its entry, as the BLE
            // manager does (the core's power admission).
            vm.de1TransportForTest = { guard -> guard?.invoke() ?: true }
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

    /** #1029 (1027-11): a window's end posts the session's end; an action
     *  queued ahead of that post starts a new window on the same session.
     *  The post doesn't end it: the new window owns the session, and its
     *  own end ends it. A DE1 is paired and loaded: without one the new
     *  window's own preflight ends it, and the session, once the devices
     *  hydrate (the CI failure on #1118, #1015). */
    @Test
    fun aWindowStartedBeforeTheLastOnesDeferredEndKeepsTheSession() {
        coffee.crema.persist.SafeFile.openAllForTest()
        kotlinx.coroutines.runBlocking {
            val prefs = coffee.crema.settings.SettingsStore(app, coreJson)
            prefs.load()
            assertTrue(prefs.save(coffee.crema.settings.AppPrefs(de1Address = "02:00:00:00:00:01")))
        }
        val vm = startWindow()
        VmHarness.awaitStartupLoaded(vm)
        var restarted = 0
        vm.afterWindowEndPostedForTest = {
            vm.afterWindowEndPostedForTest = null
            android.os.Handler(android.os.Looper.getMainLooper()).postAtFrontOfQueue {
                restarted++
                assertTrue(app.startWindow(WindowReason.WidgetWake))
            }
        }
        val first = vm.windowForTest.windowId
        // No keep-alive service: the first window ends at its start deadline
        // (checked on the window's 15 s tick).
        VmHarness.advance(16_000)
        VmHarness.idle()
        assertEquals(1, restarted)
        assertSame(vm, app.liveSession(), "the first window's late end kept the session")
        assertTrue(vm.windowForTest.live && vm.windowForTest.windowId != first, "the new window runs")
        // The new window ends the same way, and its end ends the session.
        VmHarness.advance(16_000)
        VmHarness.idle()
        assertFalse(vm.windowForTest.live)
        assertNull(app.liveSession(), "the new window's end ended the session it took over")
    }

    /** Crema opened between a window's end and the session's posted end:
     *  the open screen keeps its session, and a later swipe still quits it. */
    @Test
    fun openingCremaBeforeAWindowsDeferredEndKeepsTheSession() {
        val vm = startWindow()
        lateinit var activity: MainActivity
        vm.afterWindowEndPostedForTest = {
            vm.afterWindowEndPostedForTest = null
            android.os.Handler(android.os.Looper.getMainLooper()).postAtFrontOfQueue {
                activity = Robolectric.buildActivity(MainActivity::class.java).setup().get()
            }
        }
        // The window ends at its start deadline, with the load done or not.
        VmHarness.advance(16_000)
        VmHarness.idle()
        assertFalse(vm.windowForTest.live)
        assertSame(vm, activity.viewModel)
        assertSame(vm, app.liveSession(), "the window's late end kept the screen's session")
        assertTrue(vm.viewModelScope.isActive, "the open screen's session runs")
        val keepAlive = MainViewModel::class.java.getDeclaredField("bgConnection").apply { isAccessible = true }.get(vm)
        val leg = keepAlive.javaClass.getDeclaredField("headlessActive").apply { isAccessible = true }
        assertFalse(leg.getBoolean(keepAlive), "the window's own hold on the keep-alive is gone")
        assertTrue(app.taskRemoved(), "a swipe is a quit")
        assertNull(app.liveSession())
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

    /** B1-4: the scheduled wake's alarm starts a window for its occurrence
     *  inside the receiver's call (its background-start exemption), and the
     *  window offers Turn off schedule. With no DE1 paired it ends as any
     *  window does. */
    @Test
    fun theScheduledAlarmStartsAWindowForItsOccurrence() {
        val vm = startWindow(WindowReason.ScheduledWake(coffee.crema.core.ScheduleTicket(1L, 1L, 1uL, "02:00:00:00:00:01")))
        assertTrue(vm.windowForTest.scheduledWindow)
        assertEquals(De1ConnectionService::class.java.name, shadowOf(app).nextStartedService?.component?.className)
        runService()
        awaitWindowEnded(vm)
        assertEquals(listOf("Crema couldn't wake your DE1: No DE1 is paired with Crema."), notices())
    }

    /** B1-4 review 8: Turn off schedule from the scheduled window's
     *  notification, while the session's prefs are still loading: the
     *  committed prefs get the switch off at once, and the session's own
     *  schedule once its load lands. */
    @Test
    fun turnOffScheduleWorksBeforeThePrefsLoad() {
        val schedule = coffee.crema.core.MachineSchedule(
            enabled = true,
            wakes = listOf(coffee.crema.core.WakeTime(hour = 7u, minute = 0u, enabled = true)),
        )
        coffee.crema.persist.SafeFile.openAllForTest()
        kotlinx.coroutines.runBlocking {
            assertTrue(
                coffee.crema.settings.SettingsStore(app, coreJson)
                    .save(coffee.crema.settings.AppPrefs(de1Address = "02:00:00:00:00:01", machineSchedule = schedule)),
            )
        }
        val ticket = coffee.crema.core.ScheduleTicket(1L, 1L, 1uL, "02:00:00:00:00:01")
        val committed = {
            // As the app reads it: a save replaces the file in two renames.
            val read = coffee.crema.persist.SafeFile.peek(java.io.File(app.filesDir, "prefs.json")) { coffee.crema.settings.decodePrefs(coreJson, it) }
            (read as? coffee.crema.persist.SafeLoad.Loaded)?.value?.machineSchedule?.enabled
        }
        val vm = startWindow(WindowReason.ScheduledWake(ticket)) { vm ->
            assertFalse(vm.settingsLoadedForTest, "the load is held")
            vm.onWindowAction(coffee.crema.headless.WindowActionReceiver.ACTION_TURN_OFF_SCHEDULE, vm.windowForTest.windowId)
            VmHarness.idleUntil("the committed switch off") { committed() == false }
            assertFalse(vm.settingsLoadedForTest)
        }
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.idleUntil("the session's schedule off") { vm.ui.value.machineSchedule?.enabled == false }
        assertEquals(false, committed())
    }

    /** B1-4 review 13: an alarm that isn't the one armed now (or that the
     *  committed prefs no longer arm) starts nothing. */
    @Test
    fun aStaleScheduledAlarmStartsNothing() {
        coffee.crema.headless.WakeAlarmReceiver().onReceive(
            app,
            Intent(app, coffee.crema.headless.WakeAlarmReceiver::class.java)
                .setAction(coffee.crema.headless.WakeAlarms.ACTION_WAKE)
                .putExtra(coffee.crema.headless.WakeAlarms.EXTRA_OCCURRENCE, 1L)
                .putExtra(coffee.crema.headless.WakeAlarms.EXTRA_DUE, 1L)
                .putExtra(coffee.crema.headless.WakeAlarms.EXTRA_REVISION, 1L)
                .putExtra(coffee.crema.headless.WakeAlarms.EXTRA_MACHINE, "02:00:00:00:00:01"),
        )
        assertNull(app.liveSession())
        assertNull(shadowOf(app).nextStartedService)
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
        for (action in listOf(
            WindowActionReceiver.ACTION_BACKSTOP,
            WindowActionReceiver.ACTION_SLEEP_NOW,
            WindowActionReceiver.ACTION_KEEP_AWAKE,
        )) {
            WindowActionReceiver().onReceive(
                app,
                Intent(action).putExtra(WindowActionReceiver.EXTRA_WINDOW_ID, 1),
            )
        }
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
        runService() // no paired DE1: the window ends
        awaitWindowEnded(vm)
        assertNull(alarms.nextScheduledAlarm, "cancelled at the end")
    }

    // ── Row 27 (#968 item 5) ───────────────────────────────────────────

    private var clock = 1_000uL

    /** The core's own test `ShotSample`; byte 17 is the frame number. */
    private fun sampleIn(frame: Int): ByteArray = intArrayOf(
        0x12, 0x34, 0x90, 0x00, 0x28, 0x00, 0x5C, 0x80, 0x00, 0x58, 0x00, 0x5A, 0x00, 0x5D, 0x00,
        0x60, 0x40, frame, 0x96,
    ).map { it.toByte() }.toByteArray()

    private fun notify(vm: MainViewModel, source: coffee.crema.core.NotificationSource, bytes: ByteArray) {
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onNotification(source, bytes, clock))
        clock += 250uL
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
    }

    private fun state(vm: MainViewModel, state: Int, substate: Int = 0) {
        VmHarness.linkState(vm, state)
        notify(vm, coffee.crema.core.NotificationSource.DE1_STATE, byteArrayOf(state.toByte(), substate.toByte()))
    }

    /**
     * Session-holder deep dive §7.6 row 27: a shot pulled at the group head
     * during a window is recorded, debits its bag and is offered for upload,
     * as if Crema were open. The window stays Awake through the shot (only a
     * Sleep report ends it) and then ends the session it built.
     */
    @Test
    fun row27_aGroupHeadShotDuringAWindowIsRecordedAsIfTheAppWereOpen() {
        val offered = mutableListOf<String>()
        val vm = windowMidShot(offered)
        state(vm, IDLE)
        VmHarness.idleUntil("the shot to be recorded", 5_000) { VmHarness.rows(vm).isNotEmpty() }
        val shot = VmHarness.whole(vm, VmHarness.rows(vm).first().id)
        assertEquals("a", shot.bean?.beanId)
        // The bag pays in the row's own write (X70), not as the row shows.
        VmHarness.settleBags(vm)
        assertTrue(VmHarness.ownState(vm).beans.single().remaining!! < 200f, "the bag is debited")
        assertEquals(listOf(shot.id), offered, "offered for upload")
        assertEquals(HeadlessWindow.Phase.Awake, vm.windowForTest.phase)
        assertSame(vm, app.liveSession())

        // The core's idle timer (or anyone) sleeps it: the window ends the session.
        state(vm, SLEEP)
        awaitWindowEnded(vm)
        VmHarness.idleUntil("the session ended") { app.liveSession() == null }
        assertEquals(0, quitFires, "HeadlessDone skips sleep-on-quit")
    }

    /** The next session's own reading of the shot and its bag: paid together, once. */
    private fun assertPaidAtTheNextStart() {
        val next = androidx.lifecycle.ViewModelStore()
        try {
            val vm = VmHarness.build(next).also { VmHarness.idle(); VmHarness.awaitStartupLoaded(it) }
            VmHarness.settleBags(vm)
            val took = assertNotNull(VmHarness.rows(vm).singleOrNull(), "the shot is kept").bagDebitG
            assertTrue(took != null && took > 0f, "it took $took")
            assertEquals(200f - took, VmHarness.ownState(vm).beans.single().remaining)
        } finally {
            VmHarness.end(next)
        }
    }

    @Test
    fun aWindowThatEndsWhileItsShotIsBeingWrittenStillDebitsTheBag() {
        val vm = windowMidShot()
        VmHarness.closeRoute(vm)
        val writing = java.util.concurrent.CountDownLatch(1)
        val ended = java.util.concurrent.CountDownLatch(1)
        coffee.crema.history.HistoryAuthority.afterUpsert = { _, _ ->
            writing.countDown()
            ended.await(20, java.util.concurrent.TimeUnit.SECONDS)
        }
        try {
            state(vm, IDLE)
            VmHarness.idleUntil("the shot's write") { writing.count == 0L }
            assertEquals(200f, VmHarness.ownState(vm).beans.single().remaining, "not yet")
            state(vm, SLEEP)
            awaitWindowEnded(vm)
            VmHarness.idleUntil("the session ended") { app.liveSession() == null }
        } finally {
            coffee.crema.history.HistoryAuthority.afterUpsert = { _, _ -> }
            ended.countDown()
        }
        assertPaidAtTheNextStart()
    }

    @Test
    fun aSessionThatEndsBeforeItsShotsWriteWasPostedStillWritesIt() {
        val vm = windowMidShot()
        VmHarness.linkState(vm, IDLE)
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onNotification(coffee.crema.core.NotificationSource.DE1_STATE, byteArrayOf(IDLE.toByte(), 0), clock))
        // The core lane has the shot; what it posted to Main hasn't run.
        VmHarness.drainCoreLane(vm)
        app.endSession(SessionEnd.HeadlessDone)
        VmHarness.idle()
        VmHarness.settleEnded()
        assertPaidAtTheNextStart()
    }

    /** A window that woke the DE1, 12 s into a pour at the group head, on a 200 g bag. */
    private fun windowMidShot(offered: MutableList<String> = mutableListOf()): MainViewModel {
        coffee.crema.persist.SafeFile.openAllForTest()
        kotlinx.coroutines.runBlocking {
            val prefs = coffee.crema.settings.SettingsStore(app, coreJson)
            prefs.load()
            assertTrue(prefs.save(coffee.crema.settings.AppPrefs(de1Address = "02:00:00:00:00:01")))
        }
        val bag = coffee.crema.beans.newBean("a", null, null, null, 0L)
            .copy(id = "a", name = "Bag a", remaining = 200f, bagSize = 250f, updatedAt = 1L)
        java.io.File(app.filesDir, "beanLibrary.json").writeText(
            coreJson.encodeToString(coffee.crema.beans.BeanLibrary.serializer(), coffee.crema.beans.BeanLibrary(listOf(bag), emptyList(), "a")),
        )
        val vm = startWindow()
        runService()
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.idleUntil("connecting") { vm.windowForTest.phase == HeadlessWindow.Phase.Connecting }
        VmHarness.library(vm).offeredForUpload = { offered += it.id }

        // The DE1 link comes up, as the BLE manager reports it, asleep.
        val now = android.os.SystemClock.elapsedRealtime().toULong()
        VmHarness.deliverCoreOutput(
            vm,
            VmHarness.bridge(vm).idleSleep(idleSleepInputJson(linkInput(true)), now),
        )
        state(vm, SLEEP)
        vm.windowForTest.onLink(true)
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
        assertEquals(HeadlessWindow.Phase.Waking, vm.windowForTest.phase, "the one wake went out")
        state(vm, IDLE)
        assertEquals(HeadlessWindow.Phase.Awake, vm.windowForTest.phase)

        // A 12 s pour at the group head (frames 0 → 2 → 3), then Idle.
        state(vm, ESPRESSO, POURING)
        for (i in 1..48) {
            notify(vm, coffee.crema.core.NotificationSource.DE1_SHOT_SAMPLE, sampleIn(listOf(0, 2, 2, 3)[minOf(i - 1, 3)]))
            assertEquals(HeadlessWindow.Phase.Awake, vm.windowForTest.phase, "a flow state never ends the window")
        }
        return vm
    }

    /** A notification at the core's own clock (`elapsedRealtime`), as the
     *  BLE manager stamps it. */
    private fun notifyNow(vm: MainViewModel, source: coffee.crema.core.NotificationSource, bytes: ByteArray) {
        val now = android.os.SystemClock.elapsedRealtime().toULong()
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onNotification(source, bytes, now))
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
    }

    private fun stateNow(vm: MainViewModel, state: Int, substate: Int = 0) {
        VmHarness.linkState(vm, state)
        notifyNow(vm, coffee.crema.core.NotificationSource.DE1_STATE, byteArrayOf(state.toByte(), substate.toByte()))
    }

    /**
     * Row 27's companion (#1027 review): the core's idle deadline ("Sleep
     * after" 15 min) passes during a group-head shot in a window. Captured at
     * the lane's DE1 write, on one clock: no Sleep and no Idle goes out while
     * the DE1 pours (only the shot's own volume Stop, on its urgent lane;
     * the test machine never honours it). After it, the timer sleeps the DE1
     * as ever, and the capture sees that Sleep.
     */
    @Test
    fun row27_noSleepOrIdleWriteWhileAGroupHeadShotOutlastsTheIdleDeadline() {
        coffee.crema.persist.SafeFile.openAllForTest()
        kotlinx.coroutines.runBlocking {
            val prefs = coffee.crema.settings.SettingsStore(app, coreJson)
            prefs.load()
            assertTrue(prefs.save(coffee.crema.settings.AppPrefs(de1Address = "02:00:00:00:00:01", idleSleepMin = 15)))
        }
        val vm = startWindow()
        runService()
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.idleUntil("connecting") { vm.windowForTest.phase == HeadlessWindow.Phase.Connecting }
        // Requested states, apart from the shot's own Stop (its urgent lane).
        val states = java.util.Collections.synchronizedList(mutableListOf<Int>())
        val stops = java.util.concurrent.atomic.AtomicInteger()
        vm.de1WritesForTest = { target, bytes, urgent ->
            if (target == coffee.crema.core.WriteTarget.De1RequestedState) {
                if (urgent) stops.incrementAndGet() else states += bytes[0].toInt()
            }
        }

        val now = android.os.SystemClock.elapsedRealtime().toULong()
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).idleSleep(idleSleepInputJson(linkInput(true)), now))
        stateNow(vm, SLEEP)
        vm.windowForTest.onLink(true)
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
        assertEquals(listOf(IDLE), states.toList(), "the window's one wake")
        stateNow(vm, IDLE)
        assertEquals(HeadlessWindow.Phase.Awake, vm.windowForTest.phase)
        states.clear()

        // 14 min 40 s idle, then a minute's pour, a sample every 5 s, the
        // clocks running: the 15 min deadline and idle ticks pass mid-shot.
        VmHarness.advance(14 * 60_000L + 40_000L)
        VmHarness.drainCoreLane(vm)
        assertEquals(emptyList(), states.toList(), "nothing before the deadline")
        stateNow(vm, ESPRESSO, POURING)
        repeat(12) { i ->
            VmHarness.advance(5_000)
            notifyNow(vm, coffee.crema.core.NotificationSource.DE1_SHOT_SAMPLE, sampleIn(listOf(0, 2, 2, 3)[minOf(i, 3)]))
        }
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
        assertEquals(emptyList(), states.toList(), "no Sleep and no Idle during the shot")
        assertTrue(stops.get() > 0, "the shot's own volume stop still goes out")
        assertEquals(HeadlessWindow.Phase.Awake, vm.windowForTest.phase)

        // The shot ends: the countdown runs from here, and sleeps it.
        stateNow(vm, IDLE)
        VmHarness.advance(14 * 60_000L)
        VmHarness.drainCoreLane(vm)
        assertEquals(emptyList(), states.toList(), "not before 15 min idle")
        VmHarness.advance(2 * 60_000L)
        VmHarness.drainCoreLane(vm)
        VmHarness.idleUntil("the idle timer's Sleep write") { states.isNotEmpty() }
        assertEquals(listOf(SLEEP), states.toList(), "the idle timer's Sleep")
    }

    private companion object {
        val DEFAULT_GO_FOREGROUND = De1ConnectionService.goForeground
        const val SLEEP = 0
        const val IDLE = 2
        const val ESPRESSO = 4
        const val POURING = 5
    }
}
