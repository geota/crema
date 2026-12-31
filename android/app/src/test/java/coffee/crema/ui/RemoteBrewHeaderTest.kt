package coffee.crema.ui

import android.app.Application
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.height
import androidx.compose.ui.unit.width
import androidx.lifecycle.ViewModelStore
import coffee.crema.ble.De1BleManager
import coffee.crema.core.MachineState
import coffee.crema.ui.components.RemoteStatusChip
import coffee.crema.ui.phone.PhoneBrewScreen
import coffee.crema.ui.theme.CremaTheme
import org.junit.After
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import kotlin.test.assertTrue

/** Brew's status row on a remote: the group reading keeps one line, and the hub's name gives way. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(application = Application::class, sdk = [35], qualifiers = "w400dp-h860dp-xhdpi")
class RemoteBrewHeaderTest {
    @get:Rule val compose = createComposeRule()
    private val store = ViewModelStore()
    private val fixture = RemoteFixture(store)

    @After fun tearDown() {
        VmHarness.end(store)
        fixture.kill()
    }

    private fun edit(vm: MainViewModel, f: (MainUiState) -> MainUiState) {
        (MainViewModel::class.java.getDeclaredField("_ui").apply { isAccessible = true }.get(vm) as UiStore).update(f)
        compose.waitForIdle()
    }

    private fun MainUiState.on(ble: De1BleManager.State, machine: MachineState?, hubHasMachine: Boolean = true) = copy(
        bleState = ble,
        machineStateName = machine,
        multiDevice = multiDevice.copy(remoteHubHasMachine = hubHasMachine),
    )

    /** One line of the 12 sp reading ("Group —", 7 characters of 7.2 dp), whole, at the row's end. */
    private fun groupKeepsOneLine() {
        val group = compose.onNodeWithText("Group", substring = true).getUnclippedBoundsInRoot()
        assertTrue(group.height < 24.dp, "the group reading wraps: ${group.height}")
        assertTrue(group.width > 48.dp, "the group reading is squeezed: ${group.width}")
        assertTrue(group.right <= 400.dp, "the group reading leaves the card: $group")
    }

    @Test
    fun `the group reading keeps one line on a remote`() {
        val vm = fixture.start()
        // Attached first: a link still on its way would write its state over the edits below.
        VmHarness.idleUntil("the hub's DE1") { vm.ui.value.bleState == De1BleManager.State.READY }
        compose.setContent { CremaTheme { PhoneBrewScreen(vm, onNav = {}, onConnect = {}) } }

        edit(vm) { it.on(De1BleManager.State.READY, MachineState.Idle) }
        compose.onNodeWithText("· Connected through", substring = true).assertExists()
        groupKeepsOneLine()

        edit(vm) { it.on(De1BleManager.State.READY, MachineState.Sleep) }
        compose.onNodeWithText("Asleep — tap Coffee to wake").assertExists()
        groupKeepsOneLine()

        edit(vm) { it.on(De1BleManager.State.SCANNING, null, hubHasMachine = false) }
        compose.onNodeWithText("isn't connected to the machine", substring = true).assertExists()
        groupKeepsOneLine()

        edit(vm) { it.on(De1BleManager.State.DISCONNECTED, null) }
        compose.onNodeWithText("Not connected").assertExists()
        compose.onAllNodesWithText("· Connected through", substring = true).assertCountEquals(0)
    }

    /** The tablet's chip: a long status gives way to the chip's arrow. */
    @Test
    @Config(qualifiers = "w800dp-h1280dp-xhdpi")
    fun `the tablet's chip stays on one line`() {
        val long = hubUnverified("A tablet with quite a long name in the kitchen")
        compose.setContent { CremaTheme { RemoteStatusChip(long, onClick = {}) } }
        val chip = compose.onNodeWithText(long, useUnmergedTree = true).getUnclippedBoundsInRoot()
        assertTrue(chip.height < 24.dp, "the chip wraps: ${chip.height}")
        // Room for the arrow (14 dp), its gap and the paddings.
        assertTrue(chip.right <= (800 - 16 - 12 - 14 - 8).dp, "the status pushes the arrow out: $chip")
    }
}
