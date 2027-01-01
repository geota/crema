package coffee.crema.ui

import android.app.Application
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasText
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
import coffee.crema.core.DoseFollowStatus
import coffee.crema.core.DoseFollowView
import coffee.crema.core.MachineState
import coffee.crema.core.ScaleRole
import coffee.crema.core.WeightChipShows
import coffee.crema.ui.components.ScaleTabContent
import coffee.crema.ui.phone.PhoneBrewScreen
import coffee.crema.ui.screens.BrewScreen
import coffee.crema.ui.theme.CremaTheme
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.update
import org.junit.After
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotEquals
import kotlin.test.assertNotNull
import kotlin.test.assertTrue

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
    private var scale: VesselScale? = null

    @After fun tearDown() = VmHarness.end(store)

    private fun edit(vm: MainViewModel, f: (MainUiState) -> MainUiState) {
        val field = MainViewModel::class.java.getDeclaredField("_ui").apply { isAccessible = true }
        (field.get(vm) as UiStore).update(f)
    }

    /** A glass holding 102 g on a connected cup scale. */
    private fun build(contents: String? = null): MainViewModel {
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitStartupLoaded(vm)
        vm.saveContainer(null, ContainerDraft(name = "Example glass", emptyG = 350f, shape = ContainerShape.Glass, capacityG = 400f, usualContents = contents))
        VmHarness.settleCup(vm)
        val scale = VesselScale(vm).also { scale = it }
        edit(vm) { it.copy(scales = it.scales.copy(cupScale = it.cupScale.copy(state = ScaleBleManager.State.READY))) }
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
        tile("102.0").performTouchInput { longClick() }
        compose.onNodeWithText("Which container?").assertExists()
        compose.onNodeWithText("No container").performClick()
        VmHarness.settleCup(vm)
        compose.waitForIdle()
        assertEquals(null, vm.live.value.cupVessel.source)
        compose.onAllNodesWithText("Example glass").assertCountEquals(0)
        // The plain readout again: the gross weight, with no net beside it.
        compose.onAllNodesWithText("102.0", substring = true).assertCountEquals(0)
    }

    /** The weight tile: the tappable node with [number] on it (Yield has the same weight). */
    private fun tile(number: String) = compose.onNode(hasText(number, substring = true) and hasClickAction())

    private fun machine(vm: MainViewModel, state: MachineState, shot: Boolean = state == MachineState.Espresso) {
        edit(vm) { it.copy(machineStateName = state, shotInProgress = shot) }
        compose.waitForIdle()
    }

    private fun pickerIsOpen() = compose.onAllNodesWithText("Which container?").fetchSemanticsNodes().isNotEmpty()

    /** The shot's own weight until it completes; a tap then says why, and no sheet opens over Stop. */
    private fun duringAShot(vm: MainViewModel, tileStays: Boolean) {
        // Only the shell hears the shot, so a refusal is its own and not the core's.
        tile("102.0").assertExists()
        // The phone's live view takes the tile's place once the shot itself starts.
        machine(vm, MachineState.Espresso, shot = tileStays)
        tile("102.0").assertDoesNotExist()
        tile("452.0").performClick()
        VmHarness.settleCup(vm)
        assertEquals(1, tareRefusals(vm))
        assertEquals(emptyList(), scale!!.tares.toList())
        tile("452.0").performTouchInput { longClick() }
        assertFalse(pickerIsOpen())
        if (tileStays) {
            machine(vm, MachineState.Idle, shot = true)
            tile("452.0").assertExists()
        } else {
            machine(vm, MachineState.Espresso)
            tile("452.0").assertDoesNotExist() // The live view's weight has nothing to tap.
        }
        machine(vm, MachineState.Idle)
        tile("102.0").performTouchInput { longClick() }
        assertTrue(pickerIsOpen(), "idle again")
    }

    /** The open picker closes on [ends], and doesn't come back on [after]. */
    private fun pickerCloses(vm: MainViewModel, ends: (MainUiState) -> MainUiState, after: (MainUiState) -> MainUiState) {
        tile("102.0").performTouchInput { longClick() }
        assertTrue(pickerIsOpen())
        edit(vm, ends)
        compose.waitForIdle()
        assertFalse(pickerIsOpen())
        edit(vm, after)
        compose.waitForIdle()
        assertFalse(pickerIsOpen())
    }

    private fun pickerClosesOnEach(vm: MainViewModel) {
        fun state(m: MachineState) = { s: MainUiState -> s.copy(machineStateName = m) }
        fun link(l: ScaleBleManager.State) = { s: MainUiState -> s.copy(scales = s.scales.copy(cupScale = s.cupScale.copy(state = l))) }
        pickerCloses(vm, state(MachineState.Espresso), state(MachineState.Idle))
        pickerCloses(vm, state(MachineState.HotWater), state(MachineState.Idle))
        pickerCloses(vm, link(ScaleBleManager.State.SCANNING), link(ScaleBleManager.State.READY))
    }

    @Test
    fun `tablet Brew shows the vessel and its line, and a long press picks`() {
        val vm = build()
        show { BrewScreen(vm, onNav = {}, onConnect = {}) }
        compose.onNodeWithText("gross 452.0 g · tap to tare", substring = true).assertExists()
        chipNetAndPicker(vm)
    }

    @Test
    fun `tablet Brew shows the shot's own weight and refuses a tare during one`() {
        val vm = build()
        show { BrewScreen(vm, onNav = {}, onConnect = {}) }
        duringAShot(vm, tileStays = true)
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
    fun `phone Brew shows the shot's own weight and refuses a tare during one`() {
        val vm = build()
        show { PhoneBrewScreen(vm, onNav = {}, onConnect = {}) }
        duringAShot(vm, tileStays = false)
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
        edit(vm) { it.copy(machineStateName = MachineState.Espresso, shotInProgress = true) }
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

    @Test
    fun `tablet Brew's picker closes for a shot, hot water or a dropped scale`() {
        val vm = build()
        show { BrewScreen(vm, onNav = {}, onConnect = {}) }
        pickerClosesOnEach(vm)
    }

    @Test
    @Config(qualifiers = "w400dp-h1200dp")
    fun `Devices' picker closes for a shot, hot water or a dropped scale`() {
        val vm = build()
        scalePage(vm)
        pickerClosesOnEach(vm)
    }

    @Test
    fun `Tare now tares the picker's scale, though the tile moved to the dose scale`() {
        val vm = build()
        assertNotNull(VmHarness.bridge(vm).connectDoseScale("BOOKOO_SC", emptyList()))
        show { BrewScreen(vm, onNav = {}, onConnect = {}) }
        tile("102.0").performTouchInput { longClick() }
        edit(vm) { it.copy(scales = it.scales.copy(doseScale = it.doseScale.copy(link = ScaleBleManager.State.READY))) }
        val live = MainViewModel::class.java.getDeclaredField("_live").apply { isAccessible = true }
        @Suppress("UNCHECKED_CAST")
        (live.get(vm) as MutableStateFlow<LiveTelemetry>).update { it.copy(weightChip = WeightChipShows.Dose, doseScaleWeightG = 5f) }
        compose.waitForIdle()
        tile("102.0").assertDoesNotExist() // The tile moved.
        compose.onNodeWithText("Tare now").performClick()
        VmHarness.settleCup(vm)
        assertEquals(listOf(ScaleRole.Cup), scale!!.tares.toList())
    }

    /** Beans in a known cup nobody tared: their weight, not the cup's too, whatever the follow is doing. */
    private fun doseTileIsNet(vm: MainViewModel) {
        val live = MainViewModel::class.java.getDeclaredField("_live").apply { isAccessible = true }
        @Suppress("UNCHECKED_CAST")
        (live.get(vm) as MutableStateFlow<LiveTelemetry>).update {
            it.copy(weightChip = WeightChipShows.Dose, doseScaleWeightG = 60.6f, doseScaleNetG = 18f)
        }
        for (status in DoseFollowStatus.entries) {
            val captured = status == DoseFollowStatus.Captured
            edit(vm) {
                it.copy(
                    doseFollow = DoseFollowView(status = status, doseG = 17.5f.takeIf { captured }, liveG = 18f),
                    scales = it.scales.copy(doseScale = it.doseScale.copy(link = ScaleBleManager.State.READY)),
                )
            }
            compose.waitForIdle()
            assertTrue(compose.onAllNodes(hasText(if (captured) "17.5" else "18.0", substring = true) and hasClickAction()).fetchSemanticsNodes().isNotEmpty(), "$status")
            compose.onAllNodesWithText("60.6", substring = true).assertCountEquals(0)
        }
    }

    @Test
    fun `tablet Brew's dose tile leaves out the container's weight`() {
        val vm = build()
        show { BrewScreen(vm, onNav = {}, onConnect = {}) }
        doseTileIsNet(vm)
    }

    @Test
    @Config(qualifiers = "w400dp-h860dp")
    fun `phone Brew's dose tile leaves out the container's weight`() {
        val vm = build()
        show { PhoneBrewScreen(vm, onNav = {}, onConnect = {}) }
        doseTileIsNet(vm)
    }

    @Test
    fun `Yield and Ratio leave out the container between shots, and read the scale during one`() {
        val vm = build()
        edit(vm) { it.copy(stopTargets = StopTargetsView(weightG = 36f)) }
        show { BrewScreen(vm, onNav = {}, onConnect = {}) }
        val dose = vm.ui.value.activeProfile()!!.dose
        compose.onNodeWithText(formatRatio(dose, 102f)).assertExists()
        compose.onNodeWithText("102.0 / 36.0").assertExists()
        machine(vm, MachineState.Espresso)
        compose.onNodeWithText(formatRatio(dose, 452f)).assertExists()
        compose.onNodeWithText("452.0 / 36.0").assertExists()
    }

    /** #1131: between shots it counts as an empty scale; the tile still shows it. */
    @Test
    fun `milk is no yield and no ratio between shots`() {
        val vm = build(contents = "milk")
        edit(vm) { it.copy(stopTargets = StopTargetsView(weightG = 36f)) }
        show { BrewScreen(vm, onNav = {}, onConnect = {}) }
        val dose = vm.ui.value.activeProfile()!!.dose
        tile("102.0").assertExists()
        compose.onNodeWithText(formatRatio(dose, 0f)).assertExists()
        compose.onNodeWithText("0.0 / 36.0").assertExists()
        // A shot into it still shows its own yield.
        machine(vm, MachineState.Espresso)
        compose.onNodeWithText(formatRatio(dose, 452f)).assertExists()
        compose.onNodeWithText("452.0 / 36.0").assertExists()
    }

    /** The card lists what ends a shot; a flow's water counted toward the shot's volume. */
    @Test
    fun `Stop conditions leave the page while steam, hot water or a flush runs`() {
        val vm = build()
        edit(vm) { it.copy(stopTargets = StopTargetsView(volumeMl = 36f)) }
        show { BrewScreen(vm, onNav = {}, onConnect = {}) }
        fun card() = compose.onAllNodesWithText("Stop conditions", ignoreCase = true).fetchSemanticsNodes().size
        assertEquals(1, card(), "at rest")
        for (flow in listOf(MachineState.Steam, MachineState.HotWater, MachineState.HotWaterRinse)) {
            machine(vm, flow)
            assertEquals(0, card(), "$flow")
            // Nor the "None" warning: nothing of the shot's is at stake.
            edit(vm) { it.copy(stopTargets = StopTargetsView()) }
            compose.waitForIdle()
            assertEquals(0, card(), "$flow with no stop set")
            edit(vm) { it.copy(stopTargets = StopTargetsView(volumeMl = 36f)) }
        }
        machine(vm, MachineState.Espresso)
        assertEquals(1, card(), "during a shot")
    }

    @Test
    fun `at rest after a flow, the volume row is still the last shot's`() {
        val vm = build()
        edit(vm) { it.copy(stopTargets = StopTargetsView(volumeMl = 36f)) }
        show { BrewScreen(vm, onNav = {}, onConnect = {}) }
        fun state(name: String, substate: String) = """{"type":"MachineStateChanged","content":{"state":"$name","substate":"$substate"}}"""
        fun telemetry(ml: Float) = telemetrySample(pressure = 1f).replace("\"dispensed_volume\":12.0", "\"dispensed_volume\":$ml")
        fun events(vararg events: String) {
            VmHarness.deliverCoreOutput(vm, """{"events":[${events.joinToString(",")}],"commands":[]}""")
            VmHarness.drainCoreLane(vm)
            VmHarness.idle()
            compose.waitForIdle()
        }
        // The core counts the flow's water from 0, or on top of the shot's: neither shows.
        fun flowRuns(name: String, substate: String) {
            events(state(name, substate), telemetry(41f))
            compose.onNodeWithText("/ 36", substring = true).assertDoesNotExist()
            events(state("Idle", "Ready"), telemetry(41f))
            assertEquals(41f, vm.live.value.dispensedVolume, "the water readout keeps the flow's")
        }
        val flows = listOf("Steam" to "Steaming", "HotWater" to "Pouring", "HotWaterRinse" to "Pouring")
        for ((name, substate) in flows) {
            flowRuns(name, substate)
            compose.onNodeWithText("0 / 36").assertExists()
        }
        events(state("Espresso", "Heating"), """{"type":"ShotStarted"}""", state("Espresso", "Pouring"), telemetry(18f))
        compose.onNodeWithText("18 / 36").assertExists()
        for ((name, substate) in flows) {
            // The shot still counts as running here: its drips settle after Idle.
            assertEquals(true, vm.ui.value.shotInProgress)
            flowRuns(name, substate)
            compose.onNodeWithText("18 / 36").assertExists()
        }
    }

    @Test
    fun `the chip picks nothing while its scale is away`() {
        val vm = build()
        vm.saveContainer(null, ContainerDraft(name = "Example mug", emptyG = 351f, shape = ContainerShape.Mug))
        VmHarness.settleCup(vm)
        val scale = scale!!
        scale.hold(-500.0)
        scale.hold(0.0)
        scale.hold(350.2)
        val glass = vm.live.value.cupVessel.containerId
        show { BrewScreen(vm, onNav = {}, onConnect = {}) }
        edit(vm) { it.copy(scales = it.scales.copy(cupScale = it.cupScale.copy(state = ScaleBleManager.State.SCANNING))) }
        compose.waitForIdle()
        compose.onNodeWithText("or Example mug?", substring = true).performClick()
        VmHarness.settleCup(vm)
        assertEquals(glass, vm.live.value.cupVessel.containerId)
        edit(vm) { it.copy(scales = it.scales.copy(cupScale = it.cupScale.copy(state = ScaleBleManager.State.READY))) }
        compose.waitForIdle()
        compose.onNodeWithText("or Example mug?", substring = true).performClick()
        VmHarness.settleCup(vm)
        assertNotEquals(glass, vm.live.value.cupVessel.containerId, "back: the tap switches")
    }

    @Test
    @Config(qualifiers = "w400dp-h1200dp")
    fun `a tap on Devices' weight tares, but not during a shot or hot water`() {
        val vm = build()
        scalePage(vm)
        machine(vm, MachineState.HotWater)
        tile("102.0").performClick()
        machine(vm, MachineState.Espresso)
        tile("102.0").performClick()
        VmHarness.settleCup(vm)
        assertEquals(emptyList(), scale!!.tares.toList())
        assertEquals(
            listOf("Tare ignored — hot water is pouring", "Tare ignored — a shot is running"),
            vm.ui.value.userMessages.filter { it.startsWith("Tare ignored") }.map { it.substringBefore(".") },
        )
        machine(vm, MachineState.Idle)
        tile("102.0").performClick()
        VmHarness.settleCup(vm)
        assertEquals(listOf(ScaleRole.Cup), scale!!.tares.toList())
        assertEquals(2, tareRefusals(vm))
    }
}
