package coffee.crema.ui

import android.app.Application
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.lifecycle.ViewModelStore
import coffee.crema.core.MachineState
import coffee.crema.core.NotificationSource
import coffee.crema.core.StartPolicy
import coffee.crema.ui.components.PRESS_PROMPT_TAG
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
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * The start policy on Android (#653, #808, #811), through the view model and
 * the real host core: the policy follows the core's GhcInfo read and changes
 * only what Brew shows. Every tap sends, as de1app's do. On a machine that
 * starts flows only from its group head the buttons read Ready, and a tap
 * lights the group-head button: Brew draws "Press … on the group head" for
 * it until the press, a cancel, or 60 s. Before the read Brew is as on any
 * machine. With GhcInfo 0 a steam the machine never reports offers Try again.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35], qualifiers = "w1280dp-h800dp-land")
class StartPolicyVmTest {
    @get:Rule val compose = createComposeRule()

    private val store = ViewModelStore()

    @After fun tearDown() { store.clear(); VmHarness.idle() }

    private var clock = 1_000uL

    private fun build(): MainViewModel {
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitPrefsLoaded(vm)
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.idle()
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

    @Test
    fun `the policy follows the core's GhcInfo read, and Unknown shows as any machine`() {
        val vm = build()
        assertEquals(StartPolicy.Unknown, vm.ui.value.startPolicy)
        assertFalse(vm.ui.value.groupHeadOnly)
        ghcInfo(vm, 3)
        assertEquals(StartPolicy.GroupHeadOnly, vm.ui.value.startPolicy)
        assertTrue(vm.ui.value.groupHeadOnly)
        ghcInfo(vm, 0)
        assertEquals(StartPolicy.AppStart, vm.ui.value.startPolicy)
        assertFalse(vm.ui.value.groupHeadOnly)
        // A reset (the BLE managers' disconnect) forgets it.
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).reset())
        settle(vm)
        assertEquals(StartPolicy.Unknown, vm.ui.value.startPolicy)
    }

    @Test
    fun `GhcInfo 3 - the buttons read Ready, and a tap lights the button and shows the prompt`() {
        val vm = build()
        idle(vm)
        ghcInfo(vm, 3)
        compose.setContent { CremaTheme { BrewScreen(vm, onNav = {}, onConnect = {}) } }
        compose.waitForIdle()
        compose.onAllNodesWithTag(PRESS_PROMPT_TAG, useUnmergedTree = true).assertCountEquals(0)
        compose.onAllNodesWithText("Ready").assertCountEquals(1)
        compose.onAllNodesWithText("Ready \u00b7", substring = true).assertCountEquals(3)
        vm.steam()
        settle(vm)
        compose.waitForIdle()
        assertEquals(MachineState.Steam, vm.ui.value.groupHeadArmed)
        compose.onAllNodesWithTag(PRESS_PROMPT_TAG, useUnmergedTree = true).assertCountEquals(1)
        compose.onNodeWithContentDescription("Press Steam on the group head", useUnmergedTree = true).assertExists()
        assertEquals(emptyList(), refusals(vm), "nothing refused")
        // No 5 s "didn't start": the walk to the machine takes longer.
        tick(vm, clock + 10_000uL)
        assertNull(vm.ui.value.flowRetryOffer)
        assertEquals(MachineState.Steam, vm.ui.value.groupHeadArmed)
        // Unpressed for 60 s: the core, which sent the request, ends it quietly.
        tick(vm, clock + 61_000uL)
        assertNull(vm.ui.value.groupHeadArmed)
        assertNull(vm.ui.value.flowRetryOffer)
        assertTrue(VmHarness.log(vm).any { it.contains("Steam: not pressed on the group head") }, "${VmHarness.log(vm).takeLast(5)}")
    }

    @Test
    fun `GhcInfo 3 - a second tap cancels, and Coffee starts`() {
        val vm = build()
        idle(vm)
        ghcInfo(vm, 3)
        vm.flush()
        settle(vm)
        assertEquals(MachineState.HotWaterRinse, vm.ui.value.groupHeadArmed)
        vm.flush()
        settle(vm)
        assertNull(vm.ui.value.groupHeadArmed, "the tap on the prompt cancelled")
        vm.startShot()
        settle(vm)
        assertTrue(VmHarness.bridge(vm).shotStarting(), "Coffee starts on a group-head machine (#808)")
    }

    @Test
    fun `before the GhcInfo read Brew is as on any machine (#811)`() {
        val vm = build()
        idle(vm)
        compose.setContent { CremaTheme { BrewScreen(vm, onNav = {}, onConnect = {}) } }
        compose.waitForIdle()
        compose.onAllNodesWithTag(PRESS_PROMPT_TAG, useUnmergedTree = true).assertCountEquals(0)
        compose.onAllNodesWithText("Coffee").onFirst()
        compose.onAllNodesWithText("Checking the machine", substring = true, useUnmergedTree = true).assertCountEquals(0)
        vm.steam()
        settle(vm)
        assertNull(vm.ui.value.groupHeadArmed)
        // The request went out: the core's 5 s watch offers Try again.
        tick(vm, clock + 6_000uL)
        assertEquals(MachineState.Steam, vm.ui.value.flowRetryOffer?.state)
    }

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
    fun `GhcInfo 0 - Coffee shows and a steam request goes to the machine`() {
        val vm = build()
        idle(vm)
        ghcInfo(vm, 0)
        compose.setContent { CremaTheme { BrewScreen(vm, onNav = {}, onConnect = {}) } }
        compose.waitForIdle()
        compose.onAllNodesWithTag(PRESS_PROMPT_TAG, useUnmergedTree = true).assertCountEquals(0)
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

    @Test
    fun `the phone Brew reads Ready on a group-head-only machine and draws the prompt after a tap`() {
        val vm = build()
        idle(vm)
        ghcInfo(vm, 3)
        compose.setContent { CremaTheme { PhoneBrewScreen(vm, onNav = {}, onConnect = {}) } }
        compose.waitForIdle()
        compose.onAllNodesWithTag(PRESS_PROMPT_TAG, useUnmergedTree = true).assertCountEquals(0)
        compose.onAllNodesWithText("Coffee").assertCountEquals(0)
        compose.onAllNodesWithText("Ready").assertCountEquals(1)
        vm.hotWater()
        settle(vm)
        compose.waitForIdle()
        compose.onAllNodesWithTag(PRESS_PROMPT_TAG, useUnmergedTree = true).assertCountEquals(1)
    }
}
