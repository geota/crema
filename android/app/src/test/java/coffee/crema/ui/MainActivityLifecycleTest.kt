package coffee.crema.ui

import android.content.res.Configuration
import androidx.lifecycle.viewModelScope
import androidx.test.core.app.ApplicationProvider
import coffee.crema.SessionEnd
import coffee.crema.SessionMode
import kotlinx.coroutines.isActive
import org.junit.After
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.android.controller.ActivityController
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotSame
import kotlin.test.assertNull
import kotlin.test.assertSame
import kotlin.test.assertTrue

/**
 * The PR 1 rows of the session-holder lifecycle matrix (deep dive §7.6, #819):
 * the session belongs to the Application, so only a real finish of
 * [MainActivity] (a swipe from recents) ends it and runs sleep-on-quit. Every
 * other lifecycle edge keeps the same [MainViewModel] and sends nothing.
 *
 * The session is built through the owner before the activity starts (so the
 * harness tracks it for teardown); the activity attaches to it exactly as on a
 * cold start. Sleep-on-quit is observed by a counting [QuitSleep] handler
 * installed after the VM's own (the newer registration wins).
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = SessionTestApp::class, sdk = [35])
class MainActivityLifecycleTest {

    private val app: SessionTestApp get() = ApplicationProvider.getApplicationContext()
    private lateinit var vm: MainViewModel
    private var quitFires = 0

    @Before
    fun buildSession() {
        vm = VmHarness.buildWith { app.session(SessionMode.Activity) }
        VmHarness.idle()
        QuitSleep.install { quitFires++; null }
    }

    @After
    fun tearDown() {
        app.endSession(SessionEnd.HeadlessDone)
        VmHarness.idle()
        VmHarness.settleEnded()
        QuitSleep.reset()
    }

    private fun launch(): ActivityController<MainActivity> =
        Robolectric.buildActivity(MainActivity::class.java).setup().also { VmHarness.idle() }

    private fun assertSessionKept(why: String, activity: MainActivity) {
        assertSame(vm, activity.viewModel, "$why: the activity's view model is the session")
        assertSame(vm, app.session(SessionMode.Activity), "$why: same session")
        assertTrue(vm.viewModelScope.isActive, "$why: the session is still running")
        assertEquals(0, quitFires, "$why: no sleep-on-quit")
    }

    private fun Configuration.changed(edit: Configuration.() -> Unit) = Configuration(this).apply(edit)

    /** Row 1: rotation and uiMode are handled in place (manifest configChanges). */
    @Test
    fun rotatingOrChangingUiModeKeepsTheActivityAndTheSession() {
        val controller = launch()
        val activity = controller.get()
        val config = activity.resources.configuration

        controller.configurationChange(config.changed { orientation = Configuration.ORIENTATION_LANDSCAPE })
        VmHarness.idle()
        controller.configurationChange(
            activity.resources.configuration.changed {
                uiMode = (uiMode and Configuration.UI_MODE_NIGHT_MASK.inv()) or Configuration.UI_MODE_NIGHT_YES
            },
        )
        VmHarness.idle()

        assertSame(activity, controller.get(), "no recreate")
        assertSessionKept("rotate and uiMode", activity)
    }

    /** Row 2: a font scale or locale change recreates the activity, not finishing. */
    @Test
    fun aFontScaleOrLocaleChangeRecreatesTheActivityButKeepsTheSession() {
        val controller = launch()
        val first = controller.get()

        controller.configurationChange(first.resources.configuration.changed { fontScale = 1.3f })
        VmHarness.idle()
        val second = controller.get()
        assertNotSame(first, second, "the activity was recreated")
        controller.configurationChange(
            second.resources.configuration.changed { setLocale(java.util.Locale.GERMANY) },
        )
        VmHarness.idle()

        assertTrue(first.isDestroyed)
        assertSessionKept("font scale and locale", controller.get())
    }

    /** Row 3: Home, then back to Crema. */
    @Test
    fun homeThenBackKeepsTheSession() {
        val controller = launch()
        controller.pause().stop()
        VmHarness.idle()
        controller.restart().start().resume()
        VmHarness.idle()

        assertSessionKept("home and back", controller.get())
    }

    /** Row 4: back on the root activity. On API 31+ (our minimum) the system
     *  moves the task back instead of finishing it ("Back navigation" in the
     *  Android 12 behaviour changes), so the activity is stopped, not
     *  destroyed. Robolectric doesn't model that (its back press finishes the
     *  activity), so this drives the lifecycle the platform produces; the
     *  device check covers the real back gesture. */
    @Test
    fun backOnTheRootActivityKeepsTheSession() {
        val controller = launch()
        controller.get().moveTaskToBack(true)
        controller.pause().stop()
        VmHarness.idle()

        assertFalse(controller.get().isFinishing)
        assertSessionKept("back on the root", controller.get())

        controller.restart().start().resume()
        VmHarness.idle()
        assertSessionKept("back to Crema", controller.get())
    }

    /** Row 5: a swipe from recents finishes the activity: a real quit. */
    @Test
    fun aSwipeFromRecentsEndsTheSessionAndRunsSleepOnQuitOnce() {
        val controller = launch()
        assertSame(vm, controller.get().viewModel, "the activity's view model is the session")
        controller.get().finish()
        controller.pause().stop().destroy()
        VmHarness.idle()

        assertEquals(1, quitFires, "sleep-on-quit fires once")
        assertFalse(vm.viewModelScope.isActive, "the session was cleared")

        // Opening Crema again in the same process starts a new session.
        val nextVm = VmHarness.buildWith { app.session(SessionMode.Activity) }
        assertNotSame(vm, nextVm)
        assertTrue(nextVm.viewModelScope.isActive)
        val next = launch()
        assertSame(nextVm, app.session(SessionMode.Activity))
        next.pause().stop()
        VmHarness.idle()
        assertEquals(1, quitFires)
    }

    /** Row 6: "Don't keep activities" (or a system reclaim) destroys the
     *  activity without finishing it: nothing quits. */
    @Test
    fun aDestroyWithoutFinishingKeepsTheSession() {
        val controller = launch()
        controller.pause().stop().destroy()
        VmHarness.idle()

        assertFalse(controller.get().isFinishing)
        assertSessionKept("destroyed without finishing", controller.get())

        // Coming back builds a new activity on the same session.
        val back = launch()
        assertSessionKept("the next activity", back.get())
        back.pause().stop()
        VmHarness.idle()
    }

    /** Row 6, then a swipe: no activity is left to finish, so the task removal
     *  itself ends the session (review F1). Through the sleep-on-quit watcher. */
    @Test
    fun aSwipeAfterADestroyWithoutFinishingEndsTheSessionThroughTheQuitWatcher() {
        launch().pause().stop().destroy()
        VmHarness.idle()
        assertEquals(0, quitFires)

        Robolectric.buildService(QuitSleepService::class.java).create().get().onTaskRemoved(null)
        VmHarness.idle()

        assertEquals(1, quitFires, "sleep-on-quit fires once")
        assertFalse(vm.viewModelScope.isActive, "the session was cleared")
    }

    /** The same through the keep-alive, the service that is sure to be running
     *  when the process outlives the swipe (Keep connected on a charger). */
    @Test
    fun aSwipeAfterADestroyWithoutFinishingEndsTheSessionThroughTheKeepAlive() {
        launch().pause().stop().destroy()
        VmHarness.idle()

        Robolectric.buildService(coffee.crema.ble.De1ConnectionService::class.java).create().get().onTaskRemoved(null)
        VmHarness.idle()

        assertEquals(1, quitFires, "sleep-on-quit fires once")
        assertFalse(vm.viewModelScope.isActive, "the session was cleared")
    }

    /** A normal swipe: the finish ends the session first, and the task removal
     *  that follows changes nothing. */
    @Test
    fun theTaskRemovalAfterANormalSwipeIsANoOp() {
        val controller = launch()
        controller.get().finish()
        controller.pause().stop().destroy()
        VmHarness.idle()
        assertEquals(1, quitFires)

        Robolectric.buildService(QuitSleepService::class.java).create().get().onTaskRemoved(null)
        Robolectric.buildService(coffee.crema.ble.De1ConnectionService::class.java).create().get().onTaskRemoved(null)
        VmHarness.idle()

        assertEquals(1, quitFires, "still once")
        assertNull(app.sessions.mode, "no session was built by the removal")
    }
}
