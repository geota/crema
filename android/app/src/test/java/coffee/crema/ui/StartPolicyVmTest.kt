package coffee.crema.ui

import android.app.Application
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.performClick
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
 * The start policy on Android (#653), through the view model and the real
 * host core: the policy follows the core's GhcInfo read; on a machine that
 * starts flows only from its group head (or before the read) Brew draws
 * "Press … on the group head" where Coffee and the mode chips were, and a tap
 * sends nothing; with GhcInfo 0 Coffee and the chips send; a steam the
 * machine never reports offers Try again.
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
    fun `the policy follows the core's GhcInfo read and fails closed before it`() {
        val vm = build()
        assertEquals(StartPolicy.Unknown, vm.ui.value.startPolicy)
        assertFalse(vm.ui.value.appMayStart)
        ghcInfo(vm, 3)
        assertEquals(StartPolicy.GroupHeadOnly, vm.ui.value.startPolicy)
        ghcInfo(vm, 0)
        assertEquals(StartPolicy.AppStart, vm.ui.value.startPolicy)
        assertTrue(vm.ui.value.appMayStart)
        // A reset (the BLE managers' disconnect) forgets it.
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).reset())
        settle(vm)
        assertEquals(StartPolicy.Unknown, vm.ui.value.startPolicy)
    }

    @Test
    fun `GhcInfo 3 - Brew shows the prompt and tapping sends nothing`() {
        val vm = build()
        idle(vm)
        ghcInfo(vm, 3)
        compose.setContent { CremaTheme { BrewScreen(vm, onNav = {}, onConnect = {}) } }
        compose.waitForIdle()
        // Coffee, Steam, Hot water and Flush all draw the prompt.
        compose.onAllNodesWithTag(PRESS_PROMPT_TAG, useUnmergedTree = true).assertCountEquals(4)
        compose.onAllNodesWithText("Coffee").assertCountEquals(0)
        for (button in listOf("Espresso", "Steam", "Water", "Flush")) {
            compose.onNodeWithContentDescription("Press $button on the group head", useUnmergedTree = true).performClick()
        }
        compose.waitForIdle()
        // The verbs themselves send nothing either.
        vm.startShot()
        vm.steam()
        vm.hotWater()
        vm.flush()
        settle(vm)
        assertFalse(VmHarness.bridge(vm).shotStarting(), "no shot start")
        assertEquals(emptyList(), refusals(vm), "nothing reached the core to refuse")
        tick(vm, clock + 10_000uL)
        assertNull(vm.ui.value.flowRetryOffer, "no flow was requested")
    }

    @Test
    fun `before the GhcInfo read Brew says it is checking the machine`() {
        val vm = build()
        idle(vm)
        compose.setContent { CremaTheme { BrewScreen(vm, onNav = {}, onConnect = {}) } }
        compose.waitForIdle()
        compose.onAllNodesWithTag(PRESS_PROMPT_TAG, useUnmergedTree = true).assertCountEquals(4)
        compose.onAllNodesWithContentDescription("Checking the machine\u2026", useUnmergedTree = true).assertCountEquals(4)
        compose.onAllNodesWithText("Coffee").assertCountEquals(0)
        compose.onAllNodesWithText("Press Espresso on the group head", substring = true, useUnmergedTree = true).assertCountEquals(0)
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
    fun `the phone Brew draws the prompt on a group-head-only machine`() {
        val vm = build()
        idle(vm)
        ghcInfo(vm, 3)
        compose.setContent { CremaTheme { PhoneBrewScreen(vm, onNav = {}, onConnect = {}) } }
        compose.waitForIdle()
        compose.onAllNodesWithTag(PRESS_PROMPT_TAG, useUnmergedTree = true).assertCountEquals(4)
        compose.onAllNodesWithText("Coffee").assertCountEquals(0)
    }

    @Test
    fun `a refused request reads as the press prompt`() {
        assertEquals(
            "Press Steam on the group head",
            machineRequestRefusalText(
                MachineState.Steam,
                coffee.crema.core.MachineRequestRefusal.PressOnGroupHead(
                    coffee.crema.core.MachineRequestRefusalPressOnGroupHeadInner(StartPolicy.GroupHeadOnly),
                ),
            ),
        )
    }
}
