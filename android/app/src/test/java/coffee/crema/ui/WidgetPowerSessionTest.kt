package coffee.crema.ui

import android.Manifest
import android.app.NotificationManager
import android.appwidget.AppWidgetManager
import android.bluetooth.BluetoothManager
import android.content.ComponentName
import android.content.Intent
import androidx.test.core.app.ApplicationProvider
import coffee.crema.MachineNotices
import coffee.crema.NoticeMachine
import coffee.crema.NotificationActionReceiver
import coffee.crema.SessionEnd
import coffee.crema.SessionMode
import coffee.crema.ble.De1ConnectionService
import coffee.crema.core.MachineSchedule
import coffee.crema.core.NotificationSource
import coffee.crema.core.WakeTime
import coffee.crema.core.WidgetAction
import coffee.crema.core.WriteTarget
import coffee.crema.headless.HeadlessWindow
import coffee.crema.headless.WakeAlarmReceiver
import coffee.crema.headless.WakeAlarms
import coffee.crema.settings.AppPrefs
import coffee.crema.settings.SettingsStore
import coffee.crema.widget.CremaWidgetReceiver
import coffee.crema.widget.WidgetPowerReceiver
import coffee.crema.widget.WidgetStore
import coffee.crema.widget.powerIntent
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowAlarmManager
import java.time.Instant
import java.time.ZoneId
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertSame
import kotlin.test.assertTrue

/**
 * The widget's Wake and Sleep end to end (#824): its own receiver, the real
 * session owner, window and core, and a DE1 link whose state writes are
 * captured where they enter the transport. No radio.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = SessionTestApp::class, sdk = [35])
class WidgetPowerSessionTest {
    private val app: SessionTestApp get() = ApplicationProvider.getApplicationContext()
    private val address = "02:00:00:00:00:01"
    private val title get() = WidgetStore.drawing.value.view.medium.title

    /** The machine states written, in order. */
    private val writes = java.util.Collections.synchronizedList(mutableListOf<Int>())

    @Before
    fun setUp() {
        shadowOf(app).grantPermissions(Manifest.permission.BLUETOOTH_CONNECT, Manifest.permission.POST_NOTIFICATIONS)
        shadowOf(app.getSystemService(BluetoothManager::class.java).adapter).setEnabled(true)
        ShadowAlarmManager.setCanScheduleExactAlarms(true)
        WidgetStore.resetForTest(placed = false)
        val widgets = AppWidgetManager.getInstance(app)
        shadowOf(widgets).setAllowedToBindAppWidgets(true)
        assertTrue(widgets.bindAppWidgetIdIfAllowed(7, ComponentName(app, CremaWidgetReceiver::class.java)))
    }

    @After
    fun tearDown() {
        app.endSession(SessionEnd.HeadlessDone)
        VmHarness.idle()
        VmHarness.settleEnded()
        QuitSleep.reset()
        MachineNotices.clearShotDone(app)
        WakeAlarms.wallNow = System::currentTimeMillis
        WakeAlarms.arm(app, null)
        De1ConnectionService.goForeground = DEFAULT_GO_FOREGROUND
        De1ConnectionService.onForeground = null
        De1ConnectionService.inForeground = false
        De1ConnectionService.wanted = false
        WidgetStore.resetForTest(placed = false)
    }

    private fun pair(prefs: AppPrefs = AppPrefs(de1Address = address)) {
        coffee.crema.persist.SafeFile.openAllForTest()
        runBlocking {
            val store = SettingsStore(app, coreJson)
            store.load()
            assertTrue(store.save(prefs))
        }
    }

    private fun tap(action: WidgetAction) = WidgetPowerReceiver().onReceive(app, assertNotNull(powerIntent(app, action)))

    /** [start] builds the session, whose keep-alive comes up; then it waits for the link. */
    private fun started(start: () -> Unit): MainViewModel {
        val vm = VmHarness.buildWith {
            start()
            assertNotNull(app.liveSession())
        }
        vm.de1TransportForTest = { guard -> guard?.invoke() ?: true }
        vm.de1WritesForTest = { target, bytes, _ -> if (target == WriteTarget.De1RequestedState) writes += bytes[0].toInt() }
        Robolectric.buildService(De1ConnectionService::class.java).create().startCommand(0, 1)
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.idleUntil("connecting") { vm.windowForTest.phase == HeadlessWindow.Phase.Connecting }
        return vm
    }

    private fun state(vm: MainViewModel, state: Int, substate: Int = 0) {
        VmHarness.linkState(vm, state)
        val now = android.os.SystemClock.elapsedRealtime().toULong()
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onNotification(NotificationSource.DE1_STATE, byteArrayOf(state.toByte(), substate.toByte()), now))
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
    }

    /** The DE1's link comes up with it in [state]. */
    private fun link(vm: MainViewModel, state: Int) {
        val now = android.os.SystemClock.elapsedRealtime().toULong()
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).idleSleep(idleSleepInputJson(linkInput(true)), now))
        state(vm, state)
        vm.windowForTest.onLink(true)
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
    }

    /** The DE1's own manager reports a READY link to [address], asleep. */
    private fun readyLink(vm: MainViewModel, address: String) {
        val type = coffee.crema.ble.De1BleManager::class.java
        val ble = MainViewModel::class.java.declaredFields.single { it.type == type }.apply { isAccessible = true }.get(vm)
        fun field(name: String) = type.getDeclaredField(name).apply { isAccessible = true }
        // The transport's own handle, with no peripheral behind it: what the
        // connect sets off in the background finds nothing to talk to.
        val handle = Class.forName("coffee.crema.ble.NordicBleTransport\$NordicDeviceHandle")
            .getDeclaredConstructor(String::class.java, String::class.java).apply { isAccessible = true }
        field("device").set(ble, handle.newInstance("DE1", address))
        @Suppress("UNCHECKED_CAST")
        (field("_state").get(ble) as kotlinx.coroutines.flow.MutableStateFlow<coffee.crema.ble.De1BleManager.State>).value =
            coffee.crema.ble.De1BleManager.State.READY
        VmHarness.idleUntil("linked to $address") { vm.ui.value.rememberedDe1Address == address }
        VmHarness.drainCoreLane(vm)
        state(vm, SLEEP)
    }

    /**
     * A Wake waiting for the paired DE1 never reaches another: not once that
     * one is forgotten, nor when another takes its place. The same one gets it.
     */
    @Test
    fun aWaitingWakeIsOnlyForThePairedDe1() {
        val other = "02:00:00:00:00:02"
        for ((forget, to, wakes) in listOf(Triple(false, address, 1), Triple(false, other, 0), Triple(true, other, 0))) {
            writes.clear()
            pair()
            val vm = started { tap(WidgetAction.Wake) }
            app.session(SessionMode.Activity)
            vm.setAppForeground(true)
            VmHarness.idle()
            assertTrue(vm.windowForTest.live)
            if (forget) {
                vm.forgetDe1()
                vm.answerForget(true)
                VmHarness.idle()
                assertFalse(vm.windowForTest.live, "nothing left to wait for")
            }
            readyLink(vm, to)
            assertEquals(List(wakes) { IDLE }, writes.toList(), "forget=$forget to $to")
            assertEquals(wakes == 1, vm.windowForTest.live, "forget=$forget to $to")
            app.endSession(SessionEnd.HeadlessDone)
            VmHarness.idle()
            VmHarness.settleEnded()
        }
    }

    /** A Sleep the DE1 never reports is said as that, not as "Not connected". */
    @Test
    fun aSleepNeverConfirmedIsSaid() {
        pair()
        val vm = started { tap(WidgetAction.Sleep) }
        link(vm, IDLE)
        assertEquals(listOf(SLEEP), writes.toList())
        shadowOf(android.os.Looper.getMainLooper()).idleFor(java.time.Duration.ofMillis(HeadlessWindow.SLEEP_CONFIRM_MS + 5_000))
        VmHarness.idleUntil("the session ended") { app.liveSession() == null }
        awaitTitle("Sleep not confirmed")
        assertEquals(listOf(SLEEP), writes.toList())
    }

    private fun awaitTitle(text: String) = VmHarness.idleUntil("the widget says $text, not $title") { title == text }

    @Test
    fun aWakeTapWakesTheDe1InPlace() {
        pair()
        val vm = started {
            tap(WidgetAction.Wake)
            assertEquals(De1ConnectionService::class.java.name, shadowOf(app).nextStartedService?.component?.className, "inside the tap's call")
        }
        assertEquals(SessionMode.Headless, app.sessions.mode)
        awaitTitle("Waking…")
        assertEquals(emptyList(), writes.toList())
        link(vm, SLEEP)
        assertEquals(listOf(IDLE), writes.toList(), "one wake")
        state(vm, IDLE)
        assertEquals(HeadlessWindow.Phase.Awake, vm.windowForTest.phase)
        assertNull(shadowOf(app).nextStartedActivity, "Crema never opened")
    }

    @Test
    fun aSleepTapSleepsItAndEnds() {
        pair()
        val vm = started { tap(WidgetAction.Sleep) }
        awaitTitle("Going to sleep…")
        link(vm, IDLE)
        assertEquals(listOf(SLEEP), writes.toList())
        state(vm, SLEEP)
        VmHarness.idleUntil("the session ended") { app.liveSession() == null }
        assertEquals(listOf(SLEEP), writes.toList())
        awaitTitle("Not connected")
    }

    /** An old widget's button does what it says, or nothing: never the other. */
    @Test
    fun aTapThatIsAlreadyTrueWritesNothing() {
        for ((action, there) in listOf(WidgetAction.Wake to IDLE, WidgetAction.Sleep to SLEEP)) {
            pair()
            val vm = started { tap(action) }
            link(vm, there)
            VmHarness.idleUntil("the session ended") { app.liveSession() == null }
            assertEquals(emptyList(), writes.toList(), "$action")
        }
    }

    @Test
    fun aSleepTapDuringAShotIsRefused() {
        pair()
        val vm = started { tap(WidgetAction.Sleep) }
        link(vm, ESPRESSO)
        VmHarness.idleUntil("the session ended") { app.liveSession() == null }
        assertEquals(emptyList(), writes.toList())
        awaitTitle("The DE1 is busy")
    }

    /** What went wrong outlives the session, with no notification permission needed. */
    @Test
    fun aTapThatCannotRunSaysWhy() {
        shadowOf(app.getSystemService(BluetoothManager::class.java).adapter).setEnabled(false)
        shadowOf(app).denyPermissions(Manifest.permission.POST_NOTIFICATIONS)
        VmHarness.buildWith {
            val vm = { app.liveSession() }
            app.session(SessionMode.Headless)
            tap(WidgetAction.Wake)
            assertNotNull(vm())
        }
        awaitTitle("Couldn't wake the DE1")
        assertEquals(listOf("Bluetooth is off."), WidgetStore.drawing.value.view.medium.lines)
        app.endSession(SessionEnd.HeadlessDone)
        VmHarness.settleEnded()
        runBlocking { WidgetStore.post {}.join() }
        assertEquals("Couldn't wake the DE1", title)
    }

    /**
     * #1029 1027-6: the notification's Sleep now waits for the link under its
     * receipt; then the widget's Sleep, and the receipt is revoked. The
     * newest ask is the widget's, with its own authority: it goes out.
     */
    @Test
    fun aWidgetSleepOutlivesTheNotificationsRevokedReceipt() {
        for (widgetToo in listOf(false, true)) {
            writes.clear()
            pair()
            MachineNotices.shotDone(app, coffee.crema.core.newShotId(), "Example shot", assertNotNull(NoticeMachine.of(address, "normal", false)))
            val notice = shadowOf(app.getSystemService(NotificationManager::class.java)).getNotification(MachineNotices.SHOT_DONE_ID)
            val vm = started {
                NotificationActionReceiver().onReceive(app, shadowOf(notice.actions.single().actionIntent).savedIntent)
            }
            assertNotNull(vm.windowForTest.notificationReceipt)
            if (widgetToo) tap(WidgetAction.Sleep)
            MachineNotices.clearShotDone(app)
            link(vm, IDLE)
            assertEquals(if (widgetToo) listOf(SLEEP) else emptyList(), writes.toList(), "widget Sleep tapped: $widgetToo")
            app.endSession(SessionEnd.HeadlessDone)
            VmHarness.idle()
            VmHarness.settleEnded()
        }
    }

    /**
     * #1029 1027-7: the schedule's alarm starts the window; the widget's Wake
     * joins it: the same session and window, one wake, and the schedule's
     * switch still offered.
     */
    @Test
    fun aWidgetWakeJoinsTheSchedulesWindow() {
        val now = System.currentTimeMillis()
        val due = Instant.ofEpochMilli(now).atZone(ZoneId.systemDefault())
        val schedule = MachineSchedule(enabled = true, wakes = listOf(WakeTime(hour = due.hour.toUByte(), minute = due.minute.toUByte(), enabled = true)))
        WakeAlarms.noteModel(app, address, 1u)
        WakeAlarms.wallNow = { now - 120_000 }
        pair(AppPrefs(de1Address = address, machineSchedule = schedule))
        WakeAlarms.rearm(app, force = true)
        val alarm = shadowOf(app.getSystemService(android.app.AlarmManager::class.java)).scheduledAlarms
            .map { shadowOf(it.operation).savedIntent }.single { it.action == WakeAlarms.ACTION_WAKE }
        WakeAlarms.wallNow = System::currentTimeMillis
        val vm = started { WakeAlarmReceiver().onReceive(app, Intent(alarm)) }
        assertTrue(vm.windowForTest.scheduledWindow)
        val id = vm.windowForTest.windowId

        tap(WidgetAction.Wake)
        VmHarness.idle()
        assertSame(vm, app.liveSession())
        assertEquals(id, vm.windowForTest.windowId, "no second window")
        assertTrue(vm.windowForTest.scheduledWindow, "Turn off schedule stays")
        link(vm, SLEEP)
        assertEquals(listOf(IDLE), writes.toList(), "one wake for both")
        state(vm, IDLE)
        assertEquals(HeadlessWindow.Phase.Awake, vm.windowForTest.phase)
        assertEquals(listOf(IDLE), writes.toList())
    }

    private companion object {
        val DEFAULT_GO_FOREGROUND = De1ConnectionService.goForeground
        const val SLEEP = 0
        const val IDLE = 2
        const val ESPRESSO = 4
    }
}
