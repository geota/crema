package coffee.crema.ui

import android.app.Application
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.lifecycle.ViewModelStore
import coffee.crema.ble.ScaleBleManager
import coffee.crema.core.ContainerDraft
import coffee.crema.core.ContainerShape
import coffee.crema.ui.components.ScaleTabContent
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

/**
 * The screens a vessel shows on (#670), over the real ViewModel and core:
 * tablet Brew's Weight card, phone Brew's Scale tile and Devices › Scale have
 * the chip, the net weight, the picker on a long press, and a tap to tare that
 * a shot refuses.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35], qualifiers = "w1280dp-h800dp-land")
class VesselScreensTest {
    @get:Rule val compose = createComposeRule()

    private val store = ViewModelStore()

    @After fun tearDown() = VmHarness.end(store)

    private fun edit(vm: MainViewModel, f: (MainUiState) -> MainUiState) {
        val field = MainViewModel::class.java.getDeclaredField("_ui").apply { isAccessible = true }
        (field.get(vm) as UiStore).update(f)
    }

    /** A glass holding 102 g on a connected cup scale. */
    private fun build(): MainViewModel {
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitStartupLoaded(vm)
        vm.saveContainer(null, ContainerDraft(name = "Example glass", emptyG = 350f, shape = ContainerShape.Glass, capacityG = 400f))
        VmHarness.settleCup(vm)
        val scale = VesselScale(vm)
        edit(vm) { it.copy(cupScale = it.cupScale.copy(state = ScaleBleManager.State.READY)) }
        VmHarness.settleCup(vm)
        scale.hold(0.0)
        scale.hold(350.0)
        scale.hold(452.0)
        return vm
    }

    private fun show(content: @Composable () -> Unit) {
        compose.setContent { CremaTheme { content() } }
        compose.waitForIdle()
    }

    private fun tareRefusals(vm: MainViewModel) = vm.ui.value.userMessages.count { it.startsWith("Tare ignored") }

    /** The net and the chip, the picker by a long press on the number, and a pick of none. */
    private fun chipNetAndPicker(vm: MainViewModel) {
        compose.onNodeWithText("Example glass").assertExists()
        compose.onNodeWithText("102.0", substring = true).performTouchInput { longClick() }
        compose.onNodeWithText("Which container?").assertExists()
        compose.onNodeWithText("No container").performClick()
        VmHarness.settleCup(vm)
        compose.waitForIdle()
        assertEquals(null, vm.live.value.cupVessel.source)
        compose.onAllNodesWithText("Example glass").assertCountEquals(0)
        // The plain readout again: the gross weight, with no net beside it.
        compose.onAllNodesWithText("102.0", substring = true).assertCountEquals(0)
    }

    private fun tapDuringAShot(vm: MainViewModel) {
        edit(vm) { it.copy(machineStateName = coffee.crema.core.MachineState.Espresso) }
        compose.waitForIdle()
        compose.onNodeWithText("102.0", substring = true).performClick()
        assertEquals(1, tareRefusals(vm))
        // Nor does a long press open a sheet over Stop.
        compose.onNodeWithText("102.0", substring = true).performTouchInput { longClick() }
        compose.onAllNodesWithText("Which container?").assertCountEquals(0)
    }

    @Test
    fun `tablet Brew shows the vessel and its line, and a long press picks`() {
        val vm = build()
        show { BrewScreen(vm, onNav = {}, onConnect = {}) }
        compose.onNodeWithText("gross 452.0 g · tap to tare", substring = true).assertExists()
        chipNetAndPicker(vm)
    }

    @Test
    fun `tablet Brew refuses a tap to tare during a shot`() {
        val vm = build()
        show { BrewScreen(vm, onNav = {}, onConnect = {}) }
        tapDuringAShot(vm)
    }

    @Test
    @Config(qualifiers = "w400dp-h860dp")
    fun `phone Brew shows the vessel's chip, and a long press picks`() {
        val vm = build()
        show { PhoneBrewScreen(vm, onNav = {}, onConnect = {}) }
        chipNetAndPicker(vm)
    }

    @Test
    @Config(qualifiers = "w400dp-h860dp")
    fun `phone Brew refuses a tap to tare during a shot`() {
        val vm = build()
        show { PhoneBrewScreen(vm, onNav = {}, onConnect = {}) }
        tapDuringAShot(vm)
    }

    private fun scalePage(vm: MainViewModel) = show {
        val ui = vm.ui.collectAsState().value
        ScaleTabContent(vm, ui, wide = false, onConnect = {})
    }

    @Test
    @Config(qualifiers = "w400dp-h1200dp")
    fun `Devices shows the vessel and the containers, and the sheet closes when a shot starts`() {
        val vm = build()
        scalePage(vm)
        compose.onNodeWithText("gross 452.0 g · tap to tare").assertExists()
        compose.onNodeWithText("Containers · 1").assertExists()
        compose.onNodeWithText("Add container").performClick()
        compose.onNodeWithText("Usually holds").assertExists()
        edit(vm) { it.copy(machineStateName = coffee.crema.core.MachineState.Espresso, shotInProgress = true) }
        compose.waitForIdle()
        compose.onAllNodesWithText("Usually holds").assertCountEquals(0)
    }

    @Test
    @Config(qualifiers = "w400dp-h1200dp")
    fun `a remote keeps the plain readout and has no Containers card`() {
        val vm = build()
        edit(vm) { it.copy(multiDevice = it.multiDevice.copy(proxyRole = "secondary")) }
        show { ScaleTabContent(vm, VmHarness.ownState(vm), wide = false, onConnect = {}) }
        compose.onAllNodesWithText("Containers", substring = true).assertCountEquals(0)
        compose.onAllNodesWithText("Example glass").assertCountEquals(0)
    }
}
