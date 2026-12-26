package coffee.crema.ui

import android.app.Application
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.runtime.getValue
import androidx.compose.runtime.setValue
import androidx.lifecycle.ViewModelStore
import coffee.crema.core.NotificationSource
import coffee.crema.core.TimeToReadyView
import coffee.crema.core.TtrSource
import coffee.crema.core.TtrStatus
import coffee.crema.ui.screens.BrewScreen
import coffee.crema.ui.theme.CremaTheme
import org.junit.After
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertTrue

/**
 * Time to ready on Android (#671), through the view model and the real host
 * core: a wake into Heating with the group target read gives an estimate the
 * tablet timer card shows in the core's words with its bar; a flat head is
 * "Heating" with the temperatures; Ready is "Warmed up in m:ss". The phone's
 * badge and extras show each status; a remote's button only on a remote.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35], qualifiers = "w1280dp-h800dp-land")
class TimeToReadyVmTest {
    @get:Rule val compose = createComposeRule()

    private val store = ViewModelStore()

    @After fun tearDown() = VmHarness.end(store)

    private fun build(): MainViewModel {
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitPrefsLoaded(vm)
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.idle()
        return vm
    }

    private fun feed(vm: MainViewModel, source: NotificationSource, bytes: ByteArray, atMs: Long) {
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onNotification(source, bytes, atMs.toULong()))
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
    }

    /** A DE1 ShotSample at rest with the group head at [headC] (cuuid_0D layout). */
    private fun sample(headC: Float): ByteArray {
        val whole = headC.toInt()
        val frac = ((headC - whole) * 65_536f).toInt()
        return byteArrayOf(
            0, 0, 0, 0, 0, 0, 0x48, 0x7d,
            whole.toByte(), (frac shr 8).toByte(), (frac and 0xff).toByte(),
            0x1e, 0, 0x58, 0, 0, 1, 0, 0x94.toByte(),
        )
    }

    /** Asleep, the 88 °C group target read, then woken into Idle + Heating at t = 10 s. */
    private fun wake(vm: MainViewModel) {
        feed(vm, NotificationSource.DE1_STATE, byteArrayOf(0, 0), 1_000)
        feed(vm, NotificationSource.DE1_SHOT_SETTINGS, byteArrayOf(0, 150.toByte(), 120, 85, 100, 60, 200.toByte(), 0x58, 0), 1_000)
        feed(vm, NotificationSource.DE1_STATE, byteArrayOf(2, 1), 10_000)
    }

    /** Samples every 500 ms for [seconds] s from t = 10 s, the head following [head] (s → °C). */
    private fun heat(vm: MainViewModel, seconds: Int, head: (Float) -> Float) {
        for (i in 0..seconds * 2) {
            val s = i / 2f
            feed(vm, NotificationSource.DE1_SHOT_SAMPLE, sample(head(s)), 10_000L + i * 500L)
        }
    }

    @Test
    fun `the tablet timer card shows the estimate, then Warmed up`() {
        val vm = build()
        wake(vm)
        // 5 °C in 10 s from 60 °C: under a minute to 78, where a DE1 with an 88 °C target is ready.
        heat(vm, 10) { 60f + 0.5f * it }
        val view = assertNotNull(vm.ui.value.timeToReady)
        assertEquals(TtrStatus.Estimating, view.status)
        assertEquals(TtrSource.Live, view.source)
        assertEquals(78f, view.readyC)
        val coarse = assertNotNull(timeToReadyCopy(view)).foot
        compose.setContent { CremaTheme { BrewScreen(vm, onNav = {}, onConnect = {}) } }
        compose.waitForIdle()
        compose.onNodeWithTag(TTR_CARD_TAG).assertIsDisplayed()
        compose.onAllNodesWithText("HEATING · READY IN", useUnmergedTree = true).assertCountEquals(1)
        // The seconds on screen, the coarse words to a screen reader.
        compose.onAllNodes(
            hasContentDescription(coarse) and SemanticsMatcher("shows m:ss") { node ->
                node.config.getOrNull(SemanticsProperties.Text).orEmpty().any { Regex("\\d:\\d\\d").matches(it.text) }
            },
            useUnmergedTree = true,
        ).assertCountEquals(1)
        compose.onAllNodesWithTag(TTR_BAR_TAG, useUnmergedTree = true).assertCountEquals(1)
        compose.onAllNodesWithTag(WARMUP_CHART_TAG, useUnmergedTree = true).assertCountEquals(1)
        // The firmware says Ready with the group at 87.5 °C: "Warmed up in 0:11" in place of the bar.
        feed(vm, NotificationSource.DE1_SHOT_SAMPLE, sample(87.5f), 20_500)
        feed(vm, NotificationSource.DE1_STATE, byteArrayOf(2, 0), 21_000)
        compose.waitForIdle()
        assertEquals(TtrStatus.Ready, vm.ui.value.timeToReady?.status)
        compose.onAllNodesWithText("Warmed up in 0:11", useUnmergedTree = true).assertCountEquals(1)
        compose.onAllNodesWithTag(TTR_BAR_TAG, useUnmergedTree = true).assertCountEquals(0)
        compose.onAllNodesWithTag(WARMUP_CHART_TAG, useUnmergedTree = true).assertCountEquals(0)
    }

    /** #1486: Ready with the group 10 °C short of its target. */
    @Test
    fun `the timer card says the group is still warming until a shot starts`() {
        val vm = build()
        wake(vm)
        heat(vm, 10) { 67.5f + it }
        feed(vm, NotificationSource.DE1_STATE, byteArrayOf(2, 0), 21_000)
        compose.setContent { CremaTheme { BrewScreen(vm, onNav = {}, onConnect = {}) } }
        fun line(text: String, count: Int = 1) {
            compose.waitForIdle()
            compose.onAllNodesWithText(text, useUnmergedTree = true).assertCountEquals(count)
        }
        line("Group still warming · 78° → 88°")
        line("READY")
        feed(vm, NotificationSource.DE1_SHOT_SAMPLE, sample(79f), 22_000)
        line("Group still warming · 79° → 88°")
        // Past the minute "Warmed up in" has.
        feed(vm, NotificationSource.DE1_SHOT_SAMPLE, sample(80f), 90_000)
        line("Group still warming · 80° → 88°")
        vm.setTempUnit("F")
        VmHarness.idle()
        line("Group still warming · 176° → 190°")
        // A shot, and Ready again after it.
        feed(vm, NotificationSource.DE1_STATE, byteArrayOf(4, 1), 91_000)
        feed(vm, NotificationSource.DE1_STATE, byteArrayOf(2, 0), 92_000)
        feed(vm, NotificationSource.DE1_SHOT_SAMPLE, sample(80f), 93_000)
        assertEquals(TtrStatus.Inactive, vm.ui.value.timeToReady?.status)
        compose.waitForIdle()
        compose.onAllNodesWithText("Group still warming", substring = true, useUnmergedTree = true).assertCountEquals(0)
    }

    @Test
    fun `a flat head is Heating with the temperatures`() {
        val vm = build()
        wake(vm)
        // Half a minute without a rise: the heating stalled.
        heat(vm, 31) { 72f }
        assertEquals(TtrStatus.NoEstimate, vm.ui.value.timeToReady?.status)
        compose.setContent { CremaTheme { BrewScreen(vm, onNav = {}, onConnect = {}) } }
        compose.waitForIdle()
        compose.onNodeWithTag(TTR_CARD_TAG).assertIsDisplayed()
        compose.onAllNodesWithText("72° → 88°", substring = true, useUnmergedTree = true).assertCountEquals(1)
        compose.onAllNodesWithTag(TTR_BAR_TAG, useUnmergedTree = true).assertCountEquals(0)
    }

    private fun view(status: TtrStatus, secs: UInt? = null, progress: Float? = null, warmed: UInt? = null) =
        TimeToReadyView(
            status = status, secs = secs, headC = 80f, targetC = 88f, progress = progress,
            source = if (secs != null) TtrSource.Live else null, priorRows = 0u, warmedUpInS = warmed,
        )

    @Test
    fun `the phone badge reads each status`() {
        assertEquals("Heating…", phoneHeatingBadge(null))
        assertEquals("Heating", phoneHeatingBadge(view(TtrStatus.Learning)))
        assertEquals("Heating", phoneHeatingBadge(view(TtrStatus.NoEstimate)))
        assertEquals("Heating · ready in 1:45", phoneHeatingBadge(view(TtrStatus.Estimating, 105u, 0.5f)))
        assertEquals("Heating · ready in 3:50", phoneHeatingBadge(view(TtrStatus.Estimating, 230u, 0.2f)))
        assertEquals("Almost ready", phoneHeatingBadge(view(TtrStatus.AlmostReady, 5u, 0.98f)))
        // Ready and Inactive aren't heating: the plain badge.
        assertEquals("Heating…", phoneHeatingBadge(view(TtrStatus.Ready, warmed = 30u)))
    }

    /** A host whose lifecycle the test moves. */
    private class Host : androidx.lifecycle.LifecycleOwner {
        override val lifecycle = androidx.lifecycle.LifecycleRegistry(this)
    }

    @Test
    fun `the countdown moves every second, only while it is on screen`() {
        val host = Host()
        compose.runOnUiThread { host.lifecycle.currentState = androidx.lifecycle.Lifecycle.State.RESUMED }
        var shown by androidx.compose.runtime.mutableStateOf(true)
        var latest by androidx.compose.runtime.mutableStateOf(view(TtrStatus.Estimating, 20u, 0.5f) to 0L)
        var reads = 0
        compose.mainClock.autoAdvance = false
        val start = compose.mainClock.currentTime
        val now = { reads++; compose.mainClock.currentTime - start }
        compose.setContent {
            androidx.compose.runtime.CompositionLocalProvider(androidx.lifecycle.compose.LocalLifecycleOwner provides host) {
                if (shown) PhoneHeatingBadge(latest.first, latest.second, androidx.compose.ui.text.TextStyle.Default, now)
            }
        }
        /** Set a state and let the composition hear of it: the clock stands still. */
        fun change(set: () -> Unit) {
            compose.runOnUiThread { set(); androidx.compose.runtime.snapshots.Snapshot.sendApplyNotifications() }
        }
        /** The seconds the badge says [ms] further on. */
        fun after(ms: Long): String {
            compose.mainClock.advanceTimeBy(ms)
            return compose.onNode(SemanticsMatcher.keyIsDefined(SemanticsProperties.Text)).fetchSemanticsNode()
                .config[SemanticsProperties.Text].single().text.removePrefix("Heating · ready in ")
        }
        assertEquals("0:20", after(500))
        // Twelve seconds, one at a time.
        for (left in 19 downTo 8) assertEquals("0:%02d".format(left), after(1_000))
        // The screen reader's words haven't followed each of them.
        compose.onAllNodes(hasContentDescription("Heating · 0:15")).assertCountEquals(1)
        // A new view at a slower rate goes on from there: 1 s takes 2.
        change { latest = view(TtrStatus.Estimating, 8u, 0.6f).copy(countdownRate = 0.5f) to compose.mainClock.currentTime - start }
        assertEquals("0:08", after(1_000))
        assertEquals("0:07", after(1_500))
        // In the background nothing runs; back on screen it's right at once.
        compose.runOnUiThread { host.lifecycle.currentState = androidx.lifecycle.Lifecycle.State.CREATED }
        compose.mainClock.advanceTimeBy(100)
        val paused = reads
        compose.mainClock.advanceTimeBy(2_000)
        assertEquals(paused, reads)
        compose.runOnUiThread { host.lifecycle.currentState = androidx.lifecycle.Lifecycle.State.RESUMED }
        assertEquals("0:06", after(100))
        // The last seconds are words, and the ticking is over.
        assertEquals("Almost ready", after(5_000))
        val done = reads
        compose.mainClock.advanceTimeBy(5_000)
        assertEquals(done, reads)
        // Nor does it run with the card gone.
        change { latest = view(TtrStatus.Estimating, 60u, 0.6f) to compose.mainClock.currentTime - start }
        assertEquals("0:59", after(1_100))
        change { shown = false }
        compose.mainClock.advanceTimeBy(100)
        val gone = reads
        compose.mainClock.advanceTimeBy(5_000)
        assertEquals(gone, reads)
    }

    @Test
    fun `the phone extras show the bar, Warmed up, and a remote's button`() {
        var shown by androidx.compose.runtime.mutableStateOf(view(TtrStatus.Estimating, 105u, 0.5f))
        var heating by androidx.compose.runtime.mutableStateOf(true)
        var remote by androidx.compose.runtime.mutableStateOf(false)
        compose.setContent {
            CremaTheme {
                androidx.compose.foundation.layout.Column {
                    PhoneTtrExtras(shown, heating = heating, remote = remote, requested = false, onRequestReady = {}, tempUnit = "C")
                }
            }
        }
        compose.onAllNodesWithTag(TTR_BAR_TAG).assertCountEquals(1)
        compose.onAllNodesWithTag(READY_NOTIFY_TAG).assertCountEquals(0)
        remote = true
        compose.waitForIdle()
        compose.onAllNodesWithTag(READY_NOTIFY_TAG).assertCountEquals(1)
        compose.onAllNodesWithText("Tell me when ready").assertCountEquals(1)
        shown = view(TtrStatus.NoEstimate)
        compose.waitForIdle()
        compose.onAllNodesWithTag(TTR_BAR_TAG).assertCountEquals(0)
        shown = view(TtrStatus.Ready, warmed = 93u)
        heating = false
        compose.waitForIdle()
        compose.onAllNodesWithText("Warmed up in 1:33").assertCountEquals(1)
        shown = shown.copy(stillWarming = true)
        compose.waitForIdle()
        compose.onAllNodesWithText("Group still warming · 80° → 88°").assertCountEquals(1)
        compose.onAllNodesWithText("Warmed up", substring = true).assertCountEquals(0)
        compose.onAllNodesWithTag(READY_NOTIFY_TAG).assertCountEquals(0)
    }

    @Test
    fun `a remote's request posts on Ready and then clears`() {
        val app = androidx.test.core.app.ApplicationProvider.getApplicationContext<Application>()
        org.robolectric.Shadows.shadowOf(app).grantPermissions(android.Manifest.permission.POST_NOTIFICATIONS)
        val notifications = org.robolectric.Shadows.shadowOf(
            app.getSystemService(android.app.NotificationManager::class.java),
        )
        val vm = build()
        wake(vm)
        vm.requestReadyNotification()
        VmHarness.idle()
        assertTrue(vm.ui.value.readyNotifyRequested)
        // Still heating: nothing yet.
        feed(vm, NotificationSource.DE1_SHOT_SAMPLE, sample(70f), 10_500)
        assertEquals(0, notifications.allNotifications.size)
        feed(vm, NotificationSource.DE1_STATE, byteArrayOf(2, 0), 30_000)
        assertEquals(false, vm.ui.value.readyNotifyRequested)
        assertEquals(1, notifications.allNotifications.size)
        // The group warms on (#1486): more views, no more notifications.
        for (i in 1..5) feed(vm, NotificationSource.DE1_SHOT_SAMPLE, sample(70f + i), 30_000L + i * 1_000)
        assertEquals(75f, vm.ui.value.timeToReady?.headC)
        assertEquals(1, notifications.allNotifications.size)
        // Cleared: the next Ready posts nothing more.
        feed(vm, NotificationSource.DE1_STATE, byteArrayOf(2, 1), 40_000)
        feed(vm, NotificationSource.DE1_STATE, byteArrayOf(2, 0), 50_000)
        assertEquals(1, notifications.allNotifications.size)
    }
}
