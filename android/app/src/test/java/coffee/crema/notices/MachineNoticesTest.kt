package coffee.crema.notices

import android.Manifest
import android.app.Application
import android.app.KeyguardManager
import android.app.Notification
import android.app.NotificationManager
import android.content.Intent
import androidx.lifecycle.ViewModelStore
import androidx.test.core.app.ApplicationProvider
import coffee.crema.MachineNotices
import coffee.crema.NoticeMachine
import coffee.crema.settings.AppPrefs
import coffee.crema.settings.SettingsStore
import coffee.crema.ui.coreJson
import kotlinx.coroutines.runBlocking
import coffee.crema.NotificationActionReceiver
import coffee.crema.NotificationSwitches
import coffee.crema.SessionEnd
import coffee.crema.SessionMode
import coffee.crema.SessionOwner
import coffee.crema.descaleDueText
import coffee.crema.descaleNoticeDue
import coffee.crema.headless.WindowReason
import coffee.crema.shotDoneText
import coffee.crema.ui.MainViewModel
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** An Application that only records the windows it is asked for. */
class RecordingOwner : Application(), SessionOwner {
    val windows = mutableListOf<WindowReason>()
    override val viewModelStore = ViewModelStore()
    override fun session(mode: SessionMode): MainViewModel = error("not in this test")
    override fun liveSession(): MainViewModel? = null
    override fun startHeadless(): MainViewModel? = null
    override fun endSession(reason: SessionEnd) = Unit
    override fun startWindow(reason: WindowReason): Boolean = windows.add(reason)
    override fun taskRemoved(): Boolean = true
}

/** Shot done and Descale due (#825): their text, their gates, their taps and Sleep now. */
@RunWith(RobolectricTestRunner::class)
@Config(application = RecordingOwner::class, sdk = [35])
class MachineNoticesTest {
    private val app: RecordingOwner get() = ApplicationProvider.getApplicationContext()
    private val manager get() = app.getSystemService(NotificationManager::class.java)
    private val keyguard get() = app.getSystemService(KeyguardManager::class.java)
    private val address = "02:00:00:00:00:01"
    private val otherAddress = "02:00:00:00:00:02"
    private val machine = NoticeMachine(address, "normal")
    private val firstId = "shot:01919999-0000-7000-8000-000000000001"
    private val nextId = "shot:01919999-0000-7000-8000-000000000002"

    @Before
    fun grant() {
        shadowOf(app).grantPermissions(Manifest.permission.POST_NOTIFICATIONS)
        MachineNotices.clearShotDone(app)
        shadowOf(keyguard).setIsDeviceLocked(false)
        shadowOf(keyguard).setKeyguardLocked(false)
        saveAssociation(address)
    }

    private fun saveAssociation(address: String?) = runBlocking {
        val store = SettingsStore(app, coreJson)
        store.load()
        assertTrue(store.save(AppPrefs(de1Address = address)))
    }

    private fun post(id: String = firstId): Notification {
        MachineNotices.shotDone(app, id, "x", machine)
        return shadowOf(manager).getNotification(MachineNotices.SHOT_DONE_ID)
    }

    private fun action(notice: Notification): Intent = shadowOf(notice.actions.single().actionIntent).savedIntent
    private fun deliver(intent: Intent) = NotificationActionReceiver().onReceive(app, intent)

    @Test
    fun `shot done reads weight, time and profile`() {
        assertEquals("36.4 g in 29 s · Adaptive v2", shotDoneText(36.4f, 29_400, "Adaptive v2", "g"))
        assertEquals("29 s · Adaptive v2", shotDoneText(null, 28_600, "Adaptive v2", "g"), "no scale: no yield, as History")
        assertEquals("36.4 g in 29 s", shotDoneText(36.4f, 29_000, " ", "g"))
        assertTrue(shotDoneText(36.4f, 29_000, null, "oz").contains("oz"), "the user's weight unit")
    }

    @Test
    fun `descale due reads the litres since the last descale`() {
        assertEquals("Descale due · 121 L since the last descale", descaleDueText(120.6))
    }

    @Test
    fun `descale due posts once per cycle, only past the interval with the reminder on`() {
        assertTrue(descaleNoticeDue(reminderOn = true, ok = false, cycle = 5L, notifiedFor = null))
        assertFalse(descaleNoticeDue(reminderOn = true, ok = false, cycle = 5L, notifiedFor = 5L), "this cycle had it")
        assertTrue(descaleNoticeDue(reminderOn = true, ok = false, cycle = 9L, notifiedFor = 5L), "a new cycle")
        assertFalse(descaleNoticeDue(reminderOn = true, ok = true, cycle = 9L, notifiedFor = 5L), "not past the interval")
        assertFalse(descaleNoticeDue(reminderOn = false, ok = false, cycle = 9L, notifiedFor = 5L), "the reminder is off")
    }

    @Test
    fun `shot done opens the shot, offers Sleep now, and a newer one replaces it`() {
        MachineNotices.shotDone(app, firstId, "36.4 g in 29 s", machine)
        MachineNotices.shotDone(app, nextId, "40.0 g in 31 s", machine)
        val posted = shadowOf(manager).allNotifications
        assertEquals(1, posted.size, "one at a time")
        val n = posted.single()
        assertEquals(NotificationSwitches.SHOT_DONE_CHANNEL, n.channelId)
        assertEquals("Shot done", n.extras.getString("android.title"))
        assertEquals("40.0 g in 31 s", n.extras.getString("android.text"))
        assertEquals(listOf("Sleep now"), n.actions.map { it.title.toString() })
        assertTrue(n.actions.single().isAuthenticationRequired)
        assertTrue(n.actions.single().actionIntent.isImmutable)
        val open = shadowOf(n.contentIntent).savedIntent
        assertEquals(nextId, open.getStringExtra(MachineNotices.EXTRA_OPEN_SHOT))
        assertEquals("coffee.crema.ui.MainActivity", open.component?.className)
    }

    @Test
    fun `descale due opens Settings › Water & maintenance`() {
        MachineNotices.descaleDue(app, 121.0)
        val n = shadowOf(manager).getNotification(MachineNotices.DESCALE_DUE_ID)
        assertEquals(NotificationSwitches.DESCALE_DUE_CHANNEL, n.channelId)
        assertEquals("Descale due", n.extras.getString("android.title"))
        assertEquals(0, n.actions?.size ?: 0, "no machine action, no reset from the shade")
        assertEquals(MachineNotices.MAINTENANCE_SECTION, shadowOf(n.contentIntent).savedIntent.getStringExtra(MachineNotices.EXTRA_OPEN_SETTINGS))
    }

    @Test
    fun `each switch and the master silence their kind`() {
        NotificationSwitches.setShotDone(app, false)
        MachineNotices.shotDone(app, "shot:a", "x")
        assertNull(shadowOf(manager).getNotification(MachineNotices.SHOT_DONE_ID))
        NotificationSwitches.setShotDone(app, true)
        NotificationSwitches.setMaster(app, false)
        MachineNotices.shotDone(app, "shot:a", "x")
        MachineNotices.descaleDue(app, 121.0)
        assertTrue(shadowOf(manager).allNotifications.isEmpty())
        NotificationSwitches.setMaster(app, true)
        NotificationSwitches.setDescaleDue(app, false)
        MachineNotices.descaleDue(app, 121.0)
        assertTrue(shadowOf(manager).allNotifications.isEmpty())
    }

    @Test
    fun `without the permission nothing posts`() {
        shadowOf(app).denyPermissions(Manifest.permission.POST_NOTIFICATIONS)
        MachineNotices.shotDone(app, "shot:a", "x")
        assertTrue(shadowOf(manager).allNotifications.isEmpty())
    }

    /** Sleep now is a headless sleep window: the core's gated headless_sleep, never a write of its own. */
    @Test
    fun `sleep now starts a headless sleep and takes the notice down`() {
        val intent = action(post())
        deliver(intent)
        val reason = app.windows.single() as WindowReason.NotificationAction
        assertTrue(reason.sleep)
        assertEquals(machine, reason.receipt.machine)
        assertEquals(firstId, reason.receipt.shotId)
        assertTrue(shadowOf(manager).allNotifications.isEmpty())
        assertEquals(NotificationActionReceiver.ACTION_SHOT_SLEEP_NOW, intent.action)
        assertEquals(NotificationActionReceiver::class.java.name, intent.component?.className)
        deliver(intent)
        assertEquals(1, app.windows.size, "only one admission per notice")
        assertTrue(MachineNotices.acceptedSleep(app, reason.receipt, machine))
        MachineNotices.revokeIfMachineChanged(app, NoticeMachine(otherAddress, "normal"))
        assertFalse(MachineNotices.acceptedSleep(app, reason.receipt, machine), "reassignment revokes an accepted wait")
    }

    @Test
    fun `replacing a notice revokes its old action and dismissal`() {
        val old = post()
        val next = post(nextId)
        assertTrue(action(old).data != action(next).data)
        deliver(shadowOf(old.deleteIntent).savedIntent)
        deliver(action(old))
        assertTrue(app.windows.isEmpty())
        deliver(action(next))
        assertEquals(nextId, (app.windows.single() as WindowReason.NotificationAction).receipt.shotId)
    }

    @Test
    fun `dismissed or disabled notices no longer authorize sleep`() {
        val dismissed = post()
        deliver(shadowOf(dismissed.deleteIntent).savedIntent)
        deliver(action(dismissed))
        val disabled = post()
        NotificationSwitches.setShotDone(app, false)
        NotificationSwitches.setShotDone(app, true)
        deliver(action(disabled))
        val master = post()
        NotificationSwitches.setMaster(app, false)
        NotificationSwitches.setMaster(app, true)
        deliver(action(master))
        val removed = post()
        manager.cancel(MachineNotices.SHOT_DONE_ID)
        deliver(action(removed))
        assertTrue(app.windows.isEmpty())
    }

    @Test
    fun `locked device and a different committed association refuse sleep`() {
        val locked = post()
        shadowOf(keyguard).setIsDeviceLocked(true)
        deliver(action(locked))
        shadowOf(keyguard).setIsDeviceLocked(false)
        val shade = post()
        shadowOf(keyguard).setKeyguardLocked(true)
        deliver(action(shade))
        shadowOf(keyguard).setKeyguardLocked(false)
        val associated = post()
        saveAssociation(otherAddress)
        deliver(action(associated))
        assertTrue(app.windows.isEmpty())
    }

    @Test
    fun `OS notification permission and channel gates are checked again on action`() {
        val posted = post()
        shadowOf(manager).setNotificationsEnabled(false)
        deliver(action(posted))
        shadowOf(manager).setNotificationsEnabled(true)
        val permission = post()
        shadowOf(app).denyPermissions(Manifest.permission.POST_NOTIFICATIONS)
        deliver(action(permission))
        shadowOf(app).grantPermissions(Manifest.permission.POST_NOTIFICATIONS)
        val channel = post()
        manager.createNotificationChannel(android.app.NotificationChannel(
            NotificationSwitches.SHOT_DONE_CHANNEL, "Shot done", NotificationManager.IMPORTANCE_NONE,
        ))
        assertEquals(NotificationManager.IMPORTANCE_NONE, manager.getNotificationChannel(NotificationSwitches.SHOT_DONE_CHANNEL).importance)
        deliver(action(channel))
        assertTrue(app.windows.isEmpty())
    }

    @Test
    fun `unbound or replayed notices have no machine action`() {
        assertNull(NoticeMachine.of(address, "secondary", false))
        assertNull(NoticeMachine.of(address, "primary", true))
        assertNull(NoticeMachine.of(null, "normal", false))
        MachineNotices.shotDone(app, firstId, "x")
        assertEquals(0, shadowOf(manager).getNotification(MachineNotices.SHOT_DONE_ID).actions?.size ?: 0)
    }

    @Test
    fun `notification navigation accepts only the local shot identity or maintenance`() {
        val valid = Intent().putExtra(MachineNotices.EXTRA_OPEN_SHOT, firstId)
        assertEquals(MachineNotices.Destination.History(firstId), MachineNotices.takeDestination(valid))
        assertNull(MachineNotices.takeDestination(valid), "extras are consumed")
        assertEquals(MachineNotices.Destination.Maintenance, MachineNotices.takeDestination(
            Intent().putExtra(MachineNotices.EXTRA_OPEN_SETTINGS, MachineNotices.MAINTENANCE_SECTION)))
        assertNull(MachineNotices.takeDestination(Intent().putExtra(MachineNotices.EXTRA_OPEN_SHOT, "not-a-shot")))
        assertNull(MachineNotices.takeDestination(Intent().putExtra(MachineNotices.EXTRA_OPEN_SETTINGS, "display")))
        assertNull(MachineNotices.takeDestination(Intent().putExtra(MachineNotices.EXTRA_OPEN_SHOT, firstId)
            .putExtra(MachineNotices.EXTRA_OPEN_SETTINGS, MachineNotices.MAINTENANCE_SECTION)))
    }

    @Test
    fun `an unknown action does nothing`() {
        NotificationActionReceiver().onReceive(app, Intent("coffee.crema.notice.OTHER"))
        assertTrue(app.windows.isEmpty())
    }
}
