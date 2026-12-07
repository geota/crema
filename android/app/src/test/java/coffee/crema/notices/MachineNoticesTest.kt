package coffee.crema.notices

import android.Manifest
import android.app.Application
import android.app.NotificationManager
import android.content.Intent
import androidx.lifecycle.ViewModelStore
import androidx.test.core.app.ApplicationProvider
import coffee.crema.MachineNotices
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

    @Before
    fun grant() = shadowOf(app).grantPermissions(Manifest.permission.POST_NOTIFICATIONS)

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
        MachineNotices.shotDone(app, "shot:a", "36.4 g in 29 s")
        MachineNotices.shotDone(app, "shot:b", "40.0 g in 31 s")
        val posted = shadowOf(manager).allNotifications
        assertEquals(1, posted.size, "one at a time")
        val n = posted.single()
        assertEquals(NotificationSwitches.SHOT_DONE_CHANNEL, n.channelId)
        assertEquals("Shot done", n.extras.getString("android.title"))
        assertEquals("40.0 g in 31 s", n.extras.getString("android.text"))
        assertEquals(listOf("Sleep now"), n.actions.map { it.title.toString() })
        val open = shadowOf(n.contentIntent).savedIntent
        assertEquals("shot:b", open.getStringExtra(MachineNotices.EXTRA_OPEN_SHOT))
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
        MachineNotices.shotDone(app, "shot:a", "x")
        NotificationActionReceiver().onReceive(app, Intent(NotificationActionReceiver.ACTION_SHOT_SLEEP_NOW))
        assertEquals(listOf<WindowReason>(WindowReason.NotificationAction(sleep = true)), app.windows)
        assertTrue(shadowOf(manager).allNotifications.isEmpty())
        // Its pending intent targets that receiver with that action.
        val action = shadowOf(NotificationActionReceiver.pending(app, NotificationActionReceiver.ACTION_SHOT_SLEEP_NOW)).savedIntent
        assertEquals(NotificationActionReceiver.ACTION_SHOT_SLEEP_NOW, action.action)
        assertEquals(NotificationActionReceiver::class.java.name, action.component?.className)
    }

    @Test
    fun `an unknown action does nothing`() {
        NotificationActionReceiver().onReceive(app, Intent("coffee.crema.notice.OTHER"))
        assertTrue(app.windows.isEmpty())
    }
}
