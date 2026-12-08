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
        if (row == "Notifications") coffee.crema.ui.components.TAG_MASTER else coffee.crema.ui.components.TAG_BACKGROUND_WAKE,
    )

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
