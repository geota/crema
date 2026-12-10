package coffee.crema.ui

import android.Manifest
import android.app.Application
import android.app.NotificationChannel
import android.app.NotificationManager
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertIsOff
import androidx.compose.ui.test.assertIsOn
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.lifecycle.ViewModelStore
import androidx.compose.runtime.getValue
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.test.core.app.ApplicationProvider
import coffee.crema.NotificationSwitches
import coffee.crema.ui.components.NotificationSettingsRows
import coffee.crema.ui.phone.PhoneSettingsScreen
import coffee.crema.ui.theme.CremaTheme
import androidx.compose.foundation.layout.Column
import org.junit.After
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

/**
 * Settings › Notifications (X37, #821): the switches, Android's say folded
 * in (the app's notifications off, a blocked channel), and the notices they
 * gate. The window's own notices behind them are HeadlessWindowSessionTest's.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class NotificationSettingsTest {
    @get:Rule val compose = createComposeRule()

    private val app: Application get() = ApplicationProvider.getApplicationContext()
    private val manager get() = app.getSystemService(NotificationManager::class.java)
    private val store = ViewModelStore()

    @Before
    fun setUp() {
        shadowOf(app).grantPermissions(Manifest.permission.POST_NOTIFICATIONS)
    }

    @After
    fun tearDown() {
        VmHarness.end(store)
        NotificationSwitches.setMaster(app, true)
        NotificationSwitches.setBackgroundWake(app, true)
        NotificationSwitches.setShotDone(app, true)
        NotificationSwitches.setDescaleDue(app, true)
        shadowOf(manager).setNotificationsEnabled(true)
    }

    private fun show(): MainViewModel {
        val vm = VmHarness.build(store)
        VmHarness.idle()
        compose.setContent {
            CremaTheme {
                val ui by vm.ui.collectAsStateWithLifecycle()
                NotificationSettingsRows(vm, ui.notifications) { _, content -> Column { content() } }
            }
        }
        compose.waitForIdle()
        return vm
    }

    private fun switch(row: String) = compose.onNodeWithTag(
        when (row) {
            "Notifications" -> coffee.crema.ui.components.TAG_MASTER
            "Shot done" -> coffee.crema.ui.components.TAG_SHOT_DONE
            "Descale due" -> coffee.crema.ui.components.TAG_DESCALE_DUE
            else -> coffee.crema.ui.components.TAG_BACKGROUND_WAKE
        },
    )

    @Test
    fun phoneListReadsDeniedPermissionWithoutOpeningNotifications() {
        shadowOf(app).denyPermissions(Manifest.permission.POST_NOTIFICATIONS)
        val vm = VmHarness.build(store)
        VmHarness.idle()
        compose.setContent {
            CremaTheme { PhoneSettingsScreen(vm, onNav = {}, onConnect = {}) }
        }
        compose.onNodeWithText("Off").assertExists()
        compose.onNodeWithText("Background wake updates").assertDoesNotExist()
        assertFalse(vm.ui.value.notifications.allowed)
    }

    @Test
    fun phoneListReflectsTheBackgroundWakeSwitchAndChannel() {
        NotificationSwitches.setBackgroundWake(app, false)
        val vm = VmHarness.build(store)
        VmHarness.idle()
        compose.setContent {
            CremaTheme { PhoneSettingsScreen(vm, onNav = {}, onConnect = {}) }
        }
        compose.onNodeWithText("Background wake updates off").assertExists()
        compose.runOnIdle { vm.setBackgroundWakeUpdates(true) }
        compose.onNodeWithText("Background wake updates").assertExists()
        compose.runOnIdle {
            manager.createNotificationChannel(
                NotificationChannel(NotificationSwitches.BACKGROUND_WAKE_CHANNEL, "Background wake updates", NotificationManager.IMPORTANCE_NONE),
            )
            vm.refreshNotifications()
        }
        compose.onNodeWithText("Background wake updates off").assertExists()
        compose.runOnIdle { vm.setNotificationsOn(false) }
        compose.onNodeWithText("Off").assertExists()
    }

    /** #825: Shot done and Descale due, each its own channel, on by default, dimmed with the master off. */
    @Test
    fun shotDoneAndDescaleDueHaveTheirOwnSwitchesAndChannels() {
        show()
        switch("Shot done").assertIsOn().assertIsEnabled()
        switch("Descale due").assertIsOn().assertIsEnabled()
        assertEquals("Shot done", manager.getNotificationChannel(NotificationSwitches.SHOT_DONE_CHANNEL)?.name)
        assertEquals("Descale due", manager.getNotificationChannel(NotificationSwitches.DESCALE_DUE_CHANNEL)?.name)
        switch("Shot done").performClick()
        compose.waitForIdle()
        assertFalse(NotificationSwitches.shotDone(app))
        assertTrue(NotificationSwitches.descaleDue(app), "one kind's switch leaves the other")
        switch("Shot done").assertIsOff()
        switch("Descale due").performClick()
        compose.waitForIdle()
        assertFalse(NotificationSwitches.descaleDueNotices(app))
        switch("Notifications").performClick()
        compose.waitForIdle()
        switch("Shot done").assertIsNotEnabled()
        switch("Descale due").assertIsNotEnabled()
        // A channel blocked in Android's settings reads as off.
        manager.createNotificationChannel(
            NotificationChannel(NotificationSwitches.DESCALE_DUE_CHANNEL, "Descale due", NotificationManager.IMPORTANCE_NONE),
        )
        NotificationSwitches.setDescaleDue(app, true)
        val n = NotificationSwitches.state(app)
        assertTrue(n.descaleDue && n.descaleDueBlocked)
    }

    @Test
    fun allOnByDefault() {
        val n = NotificationSwitches.state(app)
        assertTrue(n.allowed && n.master && n.backgroundWakeShown && n.backgroundWakeEnabled)
        assertEquals("Background wake updates", manager.getNotificationChannel(NotificationSwitches.BACKGROUND_WAKE_CHANNEL)?.name)
    }

    @Test
    fun aChannelBlockedInAndroidsSettingsReadsAsOff() {
        manager.createNotificationChannel(
            NotificationChannel(NotificationSwitches.BACKGROUND_WAKE_CHANNEL, "Background wake updates", NotificationManager.IMPORTANCE_NONE),
        )
        val n = NotificationSwitches.state(app)
        assertTrue(n.backgroundWake, "the in-app switch is untouched")
        assertTrue(n.backgroundWakeBlocked)
        assertFalse(n.backgroundWakeShown)
        show()
        switch("Background wake updates").assertIsOff().assertIsEnabled()
        compose.onNodeWithText("Blocked in Android settings. Turn on to open settings.", substring = true).assertExists()
        switch("Notifications").performClick()
        compose.waitForIdle()
        switch("Background wake updates").assertIsOff().assertIsNotEnabled()
        compose.onNodeWithText("Blocked in Android settings.", substring = true).assertExists()
        compose.onNodeWithText("Turn on to open settings.", substring = true).assertDoesNotExist()
    }

    @Test
    fun theMasterOffDimsBackgroundWakeUpdates() {
        show()
        switch("Background wake updates").assertIsOn().assertIsEnabled()
        switch("Notifications").performClick()
        compose.waitForIdle()
        assertFalse(NotificationSwitches.master(app))
        switch("Notifications").assertIsOff()
        switch("Background wake updates").assertIsNotEnabled()
    }

    @Test
    fun backgroundWakeUpdatesOffIsStored() {
        show()
        switch("Background wake updates").performClick()
        compose.waitForIdle()
        assertFalse(NotificationSwitches.backgroundWake(app))
        assertFalse(NotificationSwitches.backgroundWakeNotices(app))
        switch("Background wake updates").assertIsOff()
    }

    @Test
    fun withNotificationsOffInAndroidTheSwitchesAreGreyedAndAllowShows() {
        shadowOf(manager).setNotificationsEnabled(false)
        show()
        compose.onNodeWithText("Notifications are off for Crema").assertExists()
        compose.onNodeWithText("Allow").assertExists()
        switch("Notifications").assertIsNotEnabled()
        switch("Background wake updates").assertIsNotEnabled()
    }

    @Test
    fun theMasterOffSilencesTheReadyNotice() {
        NotificationSwitches.setMaster(app, false)
        ReadyNotifier.post(app)
        assertTrue(shadowOf(manager).allNotifications.isEmpty())
        NotificationSwitches.setMaster(app, true)
        ReadyNotifier.post(app)
        assertEquals(1, shadowOf(manager).allNotifications.size)
    }
}
