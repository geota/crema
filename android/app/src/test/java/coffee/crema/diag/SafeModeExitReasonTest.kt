package coffee.crema.diag

import android.app.ActivityManager
import android.app.ApplicationExitInfo
import android.os.Process
import android.system.OsConstants
import androidx.test.core.app.ApplicationProvider
import coffee.crema.SessionEnd
import coffee.crema.ui.MainActivity
import coffee.crema.ui.QuitSleep
import coffee.crema.ui.SessionTestApp
import coffee.crema.ui.VmHarness
import org.junit.After
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.android.controller.ActivityController
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowActivityManager.ApplicationExitInfoBuilder
import org.robolectric.shadows.ShadowSystemProperties
import java.io.File
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** A leftover boot marker is a crash only if Android's exit record doesn't say otherwise. */
@RunWith(RobolectricTestRunner::class)
@Config(application = SessionTestApp::class, sdk = [35])
class SafeModeExitReasonTest {

    private val app: SessionTestApp get() = ApplicationProvider.getApplicationContext()
    private val diag: File get() = File(app.filesDir, "diag").apply { mkdirs() }
    private val marker: File get() = File(diag, "boot-in-progress")

    @Before
    fun freshProcess() = SafeMode.resetForTest()

    @After
    fun tearDown() {
        app.endSession(SessionEnd.HeadlessDone)
        VmHarness.idle()
        VmHarness.settleEnded()
        QuitSleep.reset()
        marker.delete()
        File(diag, "last-crash.txt").delete()
        SafeMode.resetForTest()
    }

    private fun exit(
        reason: Int,
        at: Long = START + 3_000,
        pid: Int = PID,
        status: Int = 0,
        description: String? = null,
        process: String = app.packageName,
    ) = shadowOf(app.getSystemService(ActivityManager::class.java)).addApplicationExitInfo(
        ApplicationExitInfoBuilder.newBuilder().setReason(reason).setTimestamp(at).setPid(pid).setStatus(status)
            .setDescription(description).setProcessName(process).build(),
    )

    /** What the next process decides about the marker [PID] left at [START]. */
    private fun stalled(markerText: String = "$START $PID"): Boolean {
        SafeMode.resetForTest()
        marker.writeText(markerText)
        return SafeMode.beginBoot(app)
    }

    private fun assertReasons(reasons: List<Int>, stalled: Boolean) = reasons.forEachIndexed { i, reason ->
        val pid = PID + i
        exit(reason, pid = pid)
        assertEquals(stalled, stalled("$START $pid"), "reason $reason")
    }

    @Test
    fun aFailedProcessIsACrash() = assertReasons(
        listOf(
            ApplicationExitInfo.REASON_CRASH,
            ApplicationExitInfo.REASON_CRASH_NATIVE,
            ApplicationExitInfo.REASON_ANR,
            ApplicationExitInfo.REASON_INITIALIZATION_FAILURE,
            ApplicationExitInfo.REASON_EXCESSIVE_RESOURCE_USAGE,
            ApplicationExitInfo.REASON_EXIT_SELF,
            ApplicationExitInfo.REASON_UNKNOWN,
            17, // REASON_MEMORY_LIMITER, API 37.2
            99, // one this version doesn't know
        ),
        stalled = true,
    )

    @Test
    fun aProcessTheUserOrTheSystemEndedIsNot() = assertReasons(
        listOf(
            ApplicationExitInfo.REASON_USER_REQUESTED,
            ApplicationExitInfo.REASON_USER_STOPPED,
            ApplicationExitInfo.REASON_PACKAGE_UPDATED,
            ApplicationExitInfo.REASON_PACKAGE_STATE_CHANGE,
            ApplicationExitInfo.REASON_PERMISSION_CHANGE,
            ApplicationExitInfo.REASON_LOW_MEMORY,
            ApplicationExitInfo.REASON_FREEZER,
            ApplicationExitInfo.REASON_DEPENDENCY_DIED,
            ApplicationExitInfo.REASON_OTHER,
        ),
        stalled = false,
    )

    @Test
    fun aMemoryLimitKillReportedAsOtherIsACrash() {
        exit(ApplicationExitInfo.REASON_OTHER, description = "MemoryLimiter:AnonSwap 900MB")
        assertTrue(stalled())
    }

    @Test
    fun aKillSignalIsLowMemoryOnlyWhereAndroidCantSaySo() {
        exit(ApplicationExitInfo.REASON_SIGNALED, status = OsConstants.SIGKILL)
        exit(ApplicationExitInfo.REASON_SIGNALED, status = OsConstants.SIGSEGV, pid = PID + 1)
        ShadowSystemProperties.override("persist.sys.lmk.reportkills", "true")
        assertTrue(stalled())
        ShadowSystemProperties.override("persist.sys.lmk.reportkills", "false")
        assertFalse(stalled())
        assertTrue(stalled("$START ${PID + 1}"), "a segfault is a crash on any device")
    }

    @Test
    fun withoutItsOwnRecordItIsACrash() {
        assertTrue(stalled(), "no record at all")
        exit(ApplicationExitInfo.REASON_USER_REQUESTED, pid = PID + 1)
        assertTrue(stalled(), "another process's")
        exit(ApplicationExitInfo.REASON_USER_REQUESTED, at = START - 1)
        assertTrue(stalled(), "an older start's, with the same pid")
        exit(ApplicationExitInfo.REASON_USER_REQUESTED, process = "${app.packageName}:other")
        assertTrue(stalled(), "not the main process's")
        assertTrue(stalled("garbage"))
        assertTrue(stalled("$START garbage"))
        assertTrue(stalled(""))
    }

    @Test
    fun aMarkerOfAnOlderVersionTakesTheFirstEndAfterIt() {
        exit(ApplicationExitInfo.REASON_CRASH_NATIVE, at = START - 1, pid = 1)
        exit(ApplicationExitInfo.REASON_PACKAGE_UPDATED, at = START + 1, pid = 2)
        exit(ApplicationExitInfo.REASON_CRASH_NATIVE, at = START + 2, pid = 3)
        assertFalse(stalled("$START"))
        assertTrue(stalled("${START + 2}"))
    }

    /** A phone's record behind a false recovery screen (2026-12-28): updated, then swiped away, then opened. */
    @Test
    fun anUpdateThenASwipeThenOpensNormally() {
        exit(
            ApplicationExitInfo.REASON_PACKAGE_UPDATED, pid = 21591,
            description = "stop dev.maceiras.crema due to killDueToPackageUpdate",
        )
        assertFalse(stalled("$START"), "the start after the update; the older version's marker has no pid")
        assertTrue(marker.readText().endsWith(" ${Process.myPid()}"), "it marks its own start")

        exit(
            ApplicationExitInfo.REASON_USER_REQUESTED, at = System.currentTimeMillis() + 1_000, pid = Process.myPid(),
            description = "remove-by-pid#14344",
        )
        SafeMode.resetForTest() // the next process
        assertFalse(SafeMode.beginBoot(app), "the start after the swipe")
    }

    /** Android ending a frozen background process, as seen on the same phone. */
    @Test
    fun aFrozenProcessOutOfBinderSpaceIsNotACrash() {
        exit(ApplicationExitInfo.REASON_FREEZER, description = "Async binder space running out while frozen")
        assertFalse(stalled())
    }

    /** The failure stays until the user answers, however the held-back processes end. */
    @Test
    fun closingTheRecoveryScreenDoesNotHideTheCrash() {
        exit(ApplicationExitInfo.REASON_CRASH_NATIVE)
        assertTrue(stalled())
        exit(ApplicationExitInfo.REASON_USER_REQUESTED, at = System.currentTimeMillis() + 1_000, pid = Process.myPid())
        SafeMode.resetForTest() // the next process
        assertTrue(SafeMode.beginBoot(app))

        SafeMode.gatePassed(app)
        assertFalse(SafeMode.beginBoot(app), "answered")
        SafeMode.resetForTest()
        assertFalse(SafeMode.beginBoot(app), "the marker is now of the process that was swiped away")
    }

    @Test
    fun aNativeCrashHoldsBothGates() {
        exit(ApplicationExitInfo.REASON_CRASH_NATIVE)
        marker.writeText("$START $PID")
        assertNull(app.startHeadless())
        SafeMode.resetForTest()
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        VmHarness.idle()
        assertNull(app.liveSession(), "nothing built behind the recovery screen")
        VmHarness.buildWith {
            controller.get().passGate()
            assertNotNull(app.liveSession())
        }
        VmHarness.idle()
        assertTrue(marker.readText().endsWith(" ${Process.myPid()}"), "Continue marks this process's start")
        controller.pause().stop()
        VmHarness.idle()
    }

    @Test
    fun anUpdateDuringTheStartHoldsNeitherGate() {
        exit(ApplicationExitInfo.REASON_PACKAGE_UPDATED)
        marker.writeText("$START $PID")
        VmHarness.buildWith { assertNotNull(app.startHeadless()) }
        VmHarness.idle()
        app.endSession(SessionEnd.HeadlessDone)
        VmHarness.idle()

        SafeMode.resetForTest()
        marker.writeText("$START $PID")
        lateinit var controller: ActivityController<MainActivity>
        VmHarness.buildWith {
            controller = Robolectric.buildActivity(MainActivity::class.java).setup()
            assertNotNull(app.liveSession(), "no recovery screen")
        }
        VmHarness.idle()
        controller.pause().stop()
        VmHarness.idle()
    }

    /** A JVM crash leaves a report, which holds the gates whatever the marker says. */
    @Test
    fun aPendingReportHoldsBothGatesAsBefore() {
        exit(ApplicationExitInfo.REASON_USER_REQUESTED)
        marker.writeText("$START $PID")
        File(diag, "last-crash.txt").writeText("boom")
        assertNull(app.startHeadless())
        Robolectric.buildActivity(MainActivity::class.java).setup().pause().stop()
        VmHarness.idle()
        assertNull(app.liveSession())
    }

    @Test
    fun theDiagnosticsListTheLastExits() {
        assertFalse("process exits" in CrashReporter.diagnostics(app))
        repeat(7) { exit(ApplicationExitInfo.REASON_CRASH_NATIVE, at = START + it * 1_000L, status = 11, description = "native\ncrash") }
        val lines = CrashReporter.diagnostics(app).lines()
            .dropWhile { it != "-- process exits (newest first) --" }.drop(1).takeWhile { it.isNotBlank() }
        assertEquals(5, lines.size)
        assertEquals("2023-11-14T22:13:26Z pid 4242 · native crash · status 11 · importance 0 · native crash", lines.first())
    }

    private companion object {
        const val START = 1_700_000_000_000L
        const val PID = 4242
    }
}
