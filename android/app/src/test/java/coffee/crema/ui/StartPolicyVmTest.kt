package coffee.crema.ui

import android.app.Application
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onFirst
import androidx.lifecycle.ViewModelStore
import coffee.crema.core.MachineState
import coffee.crema.core.NotificationSource
import coffee.crema.core.StartPolicy
import coffee.crema.ui.phone.PhoneBrewScreen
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
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * The start policy on Android (#653, #808, #811), through the view model and
 * the real host core: one experience on every machine. Brew draws the same
 * Coffee and chips whatever the GhcInfo says, read or not, and every tap
 * sends (a group-head machine lights the matching button and waits for the
 * press). Only the wording of a slow start follows the policy: a known
 * app-start machine offers Try again at 5 s; any other gets one quiet hint
 * and an ending with nothing to retry. The ticks are the test's own, so
 * nothing waits on wall time, but they count on from the device's clock
 * ([build]): the VM feeds the core that clock too.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35], qualifiers = "w1280dp-h800dp-land")
class StartPolicyVmTest {
    @get:Rule val compose = createComposeRule()

    private val store = ViewModelStore()

    @After fun tearDown() = VmHarness.end(store)

    private var clock = 0uL

    /**
     * The VM, and [clock] a second past the device's clock (Robolectric's
     * `elapsedRealtime`, which the VM gives the core too). A fixed start fell
     * behind it once the main looper's clock had moved, as a wait in
     * [VmHarness.build] moves it: the core then counted the 5 s watch from
     * its own later time, and no Try again came (CI on #926).
     */
    private fun build(): MainViewModel {
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitPrefsLoaded(vm)
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.idle()
        clock = android.os.SystemClock.elapsedRealtime().toULong() + 1_000uL
        return vm
    }

    private fun settle(vm: MainViewModel) {
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
    }

    private fun ghcInfo(vm: MainViewModel, value: Int) {
        val reply = ByteArray(20).also {
            it[1] = 0x80.toByte(); it[2] = 0x38; it[3] = 0x1C
            it[4] = value.toByte(); it[5] = (value shr 8).toByte()
        }
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onNotification(NotificationSource.DE1_MMR_READ, reply, clock))
        settle(vm)
    }

    private fun idle(vm: MainViewModel) {
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onNotification(NotificationSource.DE1_STATE, byteArrayOf(2, 0), clock))
        settle(vm)
    }

    private fun tick(vm: MainViewModel, atMs: ULong) {
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onTick(atMs))
        settle(vm)
    }

    private fun refusals(vm: MainViewModel) = VmHarness.log(vm).filter { it.startsWith("Request refused") }

    /** The core's hint lines in the log ("<flow>: <hint>"; the notice itself
     *  logs once more without the flow). */
    private fun hints(vm: MainViewModel) = VmHarness.log(vm).filter {
        it.contains("Steam: ") && (it.contains("group head controller") || it.contains("on the group head"))
    }

    @Test
    fun `the policy follows the core's GhcInfo read`() {
        val vm = build()
        assertEquals(StartPolicy.Unknown, vm.ui.value.startPolicy)
        ghcInfo(vm, 3)
        assertEquals(StartPolicy.GroupHeadOnly, vm.ui.value.startPolicy)
        ghcInfo(vm, 0)
        assertEquals(StartPolicy.AppStart, vm.ui.value.startPolicy)
        // A reset (the BLE managers' disconnect) forgets it.
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).reset())
        settle(vm)
        assertEquals(StartPolicy.Unknown, vm.ui.value.startPolicy)
    }

    /** The tablet Brew under one policy: Coffee and the three chips, no
     *  prompt, no relabel, nothing about checking the machine. */
    private fun tabletBrewIsTheSame(ghc: Int?) {
        val vm = build()
        idle(vm)
        ghc?.let { ghcInfo(vm, it) }
        compose.setContent { CremaTheme { BrewScreen(vm, onNav = {}, onConnect = {}) } }
        compose.waitForIdle()
        for (label in listOf("Coffee", "Steam", "Hot water", "Flush")) compose.onAllNodesWithText(label).onFirst()
        compose.onAllNodesWithText("Press", substring = true).assertCountEquals(0)
        compose.onAllNodesWithText("Ready").assertCountEquals(0)
        compose.onAllNodesWithText("Checking the machine", substring = true).assertCountEquals(0)
    }

    @Test
    fun `the tablet Brew is the same on an app-start machine`() = tabletBrewIsTheSame(0)

    @Test
    fun `the tablet Brew is the same on a group-head machine`() = tabletBrewIsTheSame(3)

    @Test
    fun `the tablet Brew is the same before the GhcInfo read`() = tabletBrewIsTheSame(null)

    @Test
    fun `the phone Brew is the same on a group-head machine`() {
        val vm = build()
        idle(vm)
        ghcInfo(vm, 3)
        compose.setContent { CremaTheme { PhoneBrewScreen(vm, onNav = {}, onConnect = {}) } }
        compose.waitForIdle()
        compose.onAllNodesWithText("Coffee").onFirst()
        compose.onAllNodesWithText("Press", substring = true).assertCountEquals(0)
    }

    /**
     * GhcInfo 3, and before the read (#811's machine): Coffee and each flow
     * go out; a flow that hasn't begun at 5 s gets one quiet hint and no Try
     * again, and the wait ends at 60 s with nothing to show.
     */
    private fun tapsWaitForThePress(ghc: Int?, hint: String) {
        val vm = build()
        idle(vm)
        ghc?.let { ghcInfo(vm, it) }
        vm.steam()
        settle(vm)
        assertEquals(emptyList(), refusals(vm), "nothing refused")
        tick(vm, clock + 4_000uL)
        assertEquals(emptyList(), hints(vm))
        tick(vm, clock + 6_000uL)
        assertEquals(1, hints(vm).size, "one hint: ${hints(vm)}")
        assertTrue(hints(vm).single().contains("Steam: $hint"), hints(vm).single())
        assertNull(vm.ui.value.flowRetryOffer, "no Try again")
        tick(vm, clock + 61_000uL)
        assertNull(vm.ui.value.flowRetryOffer)
        assertTrue(VmHarness.log(vm).any { it.contains("Steam: did not begin within 60 s") })
        vm.startShot()
        settle(vm)
        assertTrue(VmHarness.bridge(vm).shotStarting(), "Coffee starts (#808)")
    }

    @Test
    fun `GhcInfo 3 - a tap goes out, hints quietly and ends quietly`() =
        tapsWaitForThePress(3, "Confirm Steam on the group head")

    @Test
    fun `before the read - a tap goes out, hints quietly and ends quietly`() =
        tapsWaitForThePress(null, "Not started yet \u00b7 if your DE1 has a group head controller, confirm Steam there")

    /** A steam the machine didn't begin in 5 s, with its Try again offered. */
    private fun offered(vm: MainViewModel): FlowRetryOffer {
        idle(vm)
        ghcInfo(vm, 0)
        vm.steam()
        settle(vm)
        tick(vm, clock + 6_000uL)
        return assertNotNull(vm.ui.value.flowRetryOffer, "offered")
    }

    private fun report(vm: MainViewModel, state: Byte, sub: Byte, atMs: ULong) {
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onNotification(NotificationSource.DE1_STATE, byteArrayOf(state, sub), atMs))
        settle(vm)
    }

    /**
     * #653 review: a flow that begins after the offer (the steam entering
     * late, a shot started at the group head) takes the offer down, and a tap
     * that raced it asks for nothing. Had Steam gone out, the core would time
     * it once the flow ended in Idle and offer again.
     */
    private fun tryAgainNeverStops(late: Byte) {
        val vm = build()
        val offer = offered(vm)
        report(vm, late, 4, clock + 6_500uL)
        assertNull(vm.ui.value.flowRetryOffer, "the offer went with the flow")
        vm.retryFlow(offer.seq)
        settle(vm)
        report(vm, 2, 0, clock + 7_000uL)
        tick(vm, clock + 20_000uL)
        assertNull(vm.ui.value.flowRetryOffer, "nothing was asked for")
    }

    @Test
    fun `Try again never stops a steam that entered late`() = tryAgainNeverStops(5)

    @Test
    fun `Try again never stops a shot started at the group head`() = tryAgainNeverStops(4)

    /** Outside Idle and Sleep the retry sends nothing, even with the offer up
     *  (the machine refilling, say). */
    @Test
    fun `a retry outside Idle or Sleep sends nothing`() {
        val vm = build()
        val offer = offered(vm)
        report(vm, 17, 0, clock + 6_500uL) // Refill: not a flow, the offer stays
        assertNotNull(vm.ui.value.flowRetryOffer)
        vm.retryFlow(offer.seq)
        settle(vm)
        assertNull(vm.ui.value.flowRetryOffer, "consumed")
        // Had Steam gone out, the machine still in Refill would time it.
        tick(vm, clock + 20_000uL)
        assertNull(vm.ui.value.flowRetryOffer, "no steam was asked for")
    }

    @Test
    fun `Try again is offered whatever the device's clock reads`() {
        // The main looper's clock a minute on, as a long wait before the VM leaves it.
        VmHarness.advance(60_000)
        val vm = build()
        assertEquals(MachineState.Steam, offered(vm).state)
    }

    @Test
    fun `GhcInfo 0 - Coffee shows and a steam request goes to the machine`() {
        val vm = build()
        idle(vm)
        ghcInfo(vm, 0)
        compose.setContent { CremaTheme { BrewScreen(vm, onNav = {}, onConnect = {}) } }
        compose.waitForIdle()
        compose.onAllNodesWithText("Coffee").onFirst()
        vm.steam()
        settle(vm)
        // The machine never reports Steam: the core's 5 s watch offers Try again.
        tick(vm, clock + 4_000uL)
        assertNull(vm.ui.value.flowRetryOffer)
        tick(vm, clock + 6_000uL)
        val offer = assertNotNull(vm.ui.value.flowRetryOffer)
        assertEquals(MachineState.Steam, offer.state)
        assertEquals("Didn\u2019t start \u00b7 press it on the machine", offer.message)
        // Try again (from Idle) asks again (a fresh watch), and the offer is consumed.
        vm.retryFlow(offer.seq)
        settle(vm)
        assertNull(vm.ui.value.flowRetryOffer)
        tick(vm, clock + 12_000uL)
        assertEquals(MachineState.Steam, vm.ui.value.flowRetryOffer?.state, "the retry was sent and timed too")
    }

}
