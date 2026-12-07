package coffee.crema.ui

import android.Manifest
import android.app.NotificationManager
import androidx.test.core.app.ApplicationProvider
import coffee.crema.SessionEnd
import coffee.crema.SessionMode
import coffee.crema.WakeNotices
import coffee.crema.diag.SafeMode
import org.junit.After
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.io.File
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertSame
import kotlin.test.assertTrue

/**
 * Start modes (#820, session-holder deep dive §7.2 and the PR 2 rows of the
 * §7.6 matrix): a headless session starts in the background and holds its
 * UI-only startup until the first foreground; an activity session is today's
 * launch; the safe-mode gate holds a headless start back, and the activity's
 * crash-recovery screen no longer builds the session behind it.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = SessionTestApp::class, sdk = [35])
class StartModesTest {

    private val app: SessionTestApp get() = ApplicationProvider.getApplicationContext()
    private val diag: File get() = File(app.filesDir, "diag").apply { mkdirs() }

    @After
    fun tearDown() {
        app.endSession(SessionEnd.HeadlessDone)
        VmHarness.idle()
        VmHarness.settleEnded()
        QuitSleep.reset()
        File(diag, "last-crash.txt").delete()
        File(diag, "boot-in-progress").delete()
        SafeMode.resetForTest()
    }

    private fun idleSession(make: () -> MainViewModel): MainViewModel =
        VmHarness.buildWith(make).also { VmHarness.idle() }

    @Test
    fun anActivitySessionStartsInFrontAndRunsItsStartupInPlace() {
        val vm = idleSession { app.session(SessionMode.Activity) }
        assertEquals(true to true, vm.foregroundFlagsForTest, "presence and keep-alive start foreground")
        assertFalse(vm.uiStartupWaitingForTest)
    }

    @Test
    fun aHeadlessSessionStartsInTheBackgroundUntilTheActivityComes() {
        val vm = idleSession { assertNotNull(app.startHeadless()) }
        assertEquals(SessionMode.Headless, app.sessions.mode)
        assertEquals(false to false, vm.foregroundFlagsForTest, "presence and keep-alive start background")
        assertTrue(vm.uiStartupWaitingForTest, "UI-only startup waits for the first foreground")

        vm.setAppForeground(true)
        VmHarness.idle()
        assertFalse(vm.uiStartupWaitingForTest, "the first foreground runs it")
        assertEquals(true to true, vm.foregroundFlagsForTest)

        // Leaving again doesn't bring the wait back.
        vm.setAppForeground(false)
        assertFalse(vm.uiStartupWaitingForTest)
    }

    @Test
    fun aHeadlessStartAttachesToALiveSession() {
        val vm = idleSession { app.session(SessionMode.Activity) }
        assertSame(vm, app.startHeadless())
        assertEquals(SessionMode.Activity, app.sessions.mode)
        assertFalse(vm.uiStartupWaitingForTest)
    }

    /** Row 19: a pending crash report holds a headless start back. */
    @Test
    fun aPendingCrashReportHoldsAHeadlessStartBackWithANotification() {
        shadowOf(app).grantPermissions(Manifest.permission.POST_NOTIFICATIONS)
        File(diag, "last-crash.txt").writeText("boom")

        assertNull(app.startHeadless())
        assertNull(app.liveSession(), "no session was built")
        val posted = shadowOf(app.getSystemService(NotificationManager::class.java))
            .getNotification(WakeNotices.COULD_NOT_WAKE_ID)
        assertNotNull(posted, "the user is told to open Crema")
        assertEquals("Crema couldn't wake your DE1", shadowOf(posted).contentTitle)
    }

    /** Row 19: so does a boot that didn't stabilise (a native crash leaves no report). */
    @Test
    fun aStalledBootHoldsAHeadlessStartBack() {
        SafeMode.resetForTest()
        File(diag, "boot-in-progress").writeText("1")

        assertNull(app.startHeadless())
        assertNull(app.liveSession())
    }

    /** A window that ends inside the 8 s didn't crash: the next start isn't
     *  read as a stalled boot (found on the emulator, #821). */
    @Test
    fun aHeadlessSessionEndingCleanlyClearsTheBootMarker() {
        SafeMode.resetForTest()
        idleSession { assertNotNull(app.startHeadless()) }
        assertTrue(File(diag, "boot-in-progress").exists(), "the start marks its boot")
        app.endSession(SessionEnd.HeadlessDone)
        VmHarness.idle()
        assertFalse(File(diag, "boot-in-progress").exists())

        SafeMode.resetForTest() // the next process
        assertNotNull(idleSession { assertNotNull(app.startHeadless()) })
    }

    /** Row 20: a headless session running, the user opens Crema. */
    @Test
    fun openingCremaDuringAHeadlessSessionAttachesAndRunsTheHeldStartup() {
        val vm = idleSession { assertNotNull(app.startHeadless()) }
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        VmHarness.idle()

        assertSame(vm, controller.get().viewModel, "the activity attaches to the live session")
        assertFalse(vm.uiStartupWaitingForTest)
        assertEquals(true to true, vm.foregroundFlagsForTest)
        controller.pause().stop()
        VmHarness.idle()
        assertEquals(false to false, vm.foregroundFlagsForTest)
    }

    /** The crash-recovery screen builds no session behind it; leaving it does. */
    @Test
    fun theCrashRecoveryScreenBuildsNoSessionUntilTheUserLeavesIt() {
        File(diag, "last-crash.txt").writeText("boom")
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        VmHarness.idle()
        assertNull(app.liveSession(), "nothing built behind the recovery screen")

        // What Continue does after clearing the report.
        File(diag, "last-crash.txt").delete()
        val vm = VmHarness.buildWith {
            controller.get().passGate()
            assertNotNull(app.liveSession())
        }
        VmHarness.idle()
        assertEquals(SessionMode.Activity, app.sessions.mode)
        assertSame(vm, controller.get().viewModel)
        assertEquals(true to true, vm.foregroundFlagsForTest, "the started activity entered the foreground")
        controller.pause().stop()
        VmHarness.idle()
    }
}
