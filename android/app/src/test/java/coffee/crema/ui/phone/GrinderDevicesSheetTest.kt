package coffee.crema.ui.phone

import android.app.Application
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.height
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.material3.Button
import androidx.compose.material3.Text
import androidx.compose.foundation.layout.Column
import coffee.crema.core.MachineState
import coffee.crema.core.ScaleRole
import coffee.crema.ui.ScalePairing
import coffee.crema.ui.components.ScalePairingDialog
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.unit.dp
import coffee.crema.ble.ScaleBleManager
import coffee.crema.core.FollowStatus
import coffee.crema.core.GrindScale
import coffee.crema.core.Grinder
import coffee.crema.core.GrinderFollowView
import coffee.crema.core.GrinderReading
import coffee.crema.core.GrinderSettings
import coffee.crema.core.GrinderState
import coffee.crema.core.ObservedSetting
import coffee.crema.ui.ConnectedGrinderUi
import coffee.crema.ui.GrinderDeviceUi
import coffee.crema.ui.GrinderLinkStatus
import coffee.crema.ui.LiveTelemetry
import coffee.crema.ui.MainUiState
import coffee.crema.ui.MultiDeviceUi
import coffee.crema.ui.ScalesUi
import coffee.crema.ui.components.CremaNavigationRail
import coffee.crema.ui.grinderRailDot
import coffee.crema.ui.rowViewOf
import coffee.crema.ui.theme.CremaTheme
import kotlinx.coroutines.flow.MutableStateFlow
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals

/**
 * The opt-in grinder row in the Devices sheet (phone and tablet) and its dot
 * on the rail: absent with the switch off or no Bluetooth grinder, and while
 * connected it says the grind.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35], qualifiers = "w1280dp-h900dp")
class GrinderDevicesSheetTest {

    @get:Rule val compose = createComposeRule()

    private val motto = Grinder(id = "grinder:motto", name = "Motto 80", scale = GrindScale(0f, 999f, 1f, "μm"), presetId = "bookoo-motto-80", updatedAt = 1L)
    private val niche = Grinder(id = "grinder:niche", name = "Niche Zero", scale = GrindScale(0f, 50f, 1f, ""), presetId = "niche-zero", updatedAt = 1L)
    private val live = MutableStateFlow(LiveTelemetry())
    private val calls = mutableListOf<String>()
    private val hooks = GrinderDeviceHooks(
        live = live,
        onConnect = { calls += "connect" },
        onReconnect = { calls += "reconnect" },
        onDisconnect = { calls += "disconnect" },
        onRetry = { calls += "retry" },
        onForget = { calls += "forget" },
    )

    private fun state(on: Boolean, vararg grinders: Grinder, status: GrinderLinkStatus = GrinderLinkStatus.OFF, grind: String? = null) = MainUiState(
        grinders = rowViewOf(grinders.toList()),
        grinderDevice = GrinderDeviceUi(
            grinderInDevices = on,
            connectedGrinder = ConnectedGrinderUi(status = status),
            connectedGrinderAddress = if (status == GrinderLinkStatus.LIVE) "AA:BB:CC:DD:EE:01" else null,
            grinderFollow = GrinderFollowView(status = if (grind != null) FollowStatus.Following else FollowStatus.Off, grind = grind),
        ),
    )

    private fun reading(dial: String) = GrinderReading(
        at_ms = 1L, state = GrinderState.Idle, raw_state = "idle", setting = ObservedSetting(dial), settings = GrinderSettings(),
    )

    @Composable
    private fun Panel(ui: MainUiState, wide: Boolean) {
        CremaTheme {
            if (wide) {
                DevicesPanelWide(
                    ui = ui, connected = false, scaleConnected = false, onConnect = {}, onForgetDe1 = {}, onForgetScale = {}, onForgetDoseScale = {},
                    onMirrorFrom = { _, _ -> }, onStopMirroring = {}, onConnectDirectly = {}, onPairAgain = {}, onAllowLocalNetwork = {}, grinder = hooks,
                )
            } else {
                DevicesPanel(
                    ui = ui, connected = false, scaleConnected = ui.scaleState == ScaleBleManager.State.READY,
                    onConnect = { calls += it }, onForgetDe1 = {}, onForgetScale = {}, onForgetDoseScale = { calls += "forget-dose" },
                    onMirrorFrom = { _, _ -> }, onStopMirroring = {}, onConnectDirectly = {}, onPairAgain = {}, onAllowLocalNetwork = {}, grinder = hooks,
                )
            }
        }
    }

    private var wideNow by mutableStateOf(false)

    private fun show(ui: MainUiState, wide: Boolean) {
        wideNow = wide
        compose.setContent { Panel(ui, wideNow) }
        compose.waitForIdle()
    }

    @Test
    fun `configured grinder remains discoverable without rail switch`() {
        show(state(false, motto, status = GrinderLinkStatus.LIVE, grind = "2.4"), wide = false)
        for (wide in listOf(false, true)) {
            wideNow = wide
            compose.waitForIdle()
            compose.onNodeWithText("Motto 80").assertExists()
            compose.onNodeWithText("Connected · Grind 2.4").assertExists()
        }
    }

    @Test
    fun `switch on without a Bluetooth grinder, no grinder row`() {
        show(state(true, niche), wide = false)
        for (wide in listOf(false, true)) {
            wideNow = wide
            compose.waitForIdle()
            compose.onNodeWithText("Niche Zero").assertDoesNotExist()
            compose.onNodeWithText("GRINDER").assertDoesNotExist()
            compose.onNodeWithText("BETA").assertDoesNotExist()
        }
    }

    @Test
    fun `switch on with a Bluetooth grinder, the phone row says the grind and Beta and disconnects`() {
        show(state(true, niche, motto, status = GrinderLinkStatus.LIVE, grind = "2.4"), wide = false)
        compose.onNodeWithText("GRINDER").assertExists()
        compose.onNodeWithText("BETA").assertExists()
        compose.onNodeWithText("Motto 80").assertExists()
        compose.onNodeWithText("Connected · Grind 2.4").assertExists()
        compose.onNodeWithText("Disconnect").performClick()
        assertEquals(listOf("disconnect"), calls)
    }

    @Test
    fun `the tablet tile follows the live dial when nothing is followed`() {
        live.value = LiveTelemetry(grinderReading = reading("480"))
        show(state(true, motto, status = GrinderLinkStatus.LIVE), wide = true)
        compose.onNodeWithText("Motto 80").assertExists()
        compose.onNodeWithText("Connected · Grind 480").assertExists()
        live.value = LiveTelemetry(grinderReading = reading("482"))
        compose.waitForIdle()
        compose.onNodeWithText("Connected · Grind 482").assertExists()
    }

    @Test
    fun `not connected, the row connects`() {
        show(state(true, motto), wide = false)
        compose.onAllNodesWithText("Not connected").assertCountEquals(4) // the DE1, both scales and grinder
        compose.onNodeWithText("Connect").performClick()
        assertEquals(listOf("connect"), calls)
    }

    @Test
    fun `phone devices exposes both scale roles and pairing invokes the chosen role`() {
        show(MainUiState(), wide = false)
        compose.onNodeWithText("Brew scale").assertExists()
        compose.onNodeWithText("Dose scale").assertExists()
        val pairs = compose.onAllNodesWithText("Pair").assertCountEquals(3)
        pairs[1].performClick()
        pairs[2].performClick()
        assertEquals(listOf("scale", "dose-scale"), calls)
    }

    @Test
    fun `phone devices offers exact reconnect and cancelling an in-flight connection`() {
        val state = MainUiState(scales = ScalesUi(rememberedScaleAddress = "AA:BB:CC:DD:EE:01", rememberedScaleName = "BOOKOO_SC"))
        show(state.copy(scales = state.scales.copy(doseScale = state.doseScale.copy(link = ScaleBleManager.State.CONNECTING))), wide = false)
        compose.onNodeWithText("BOOKOO_SC · …EE01").assertExists()
        compose.onNodeWithText("Connecting…").assertExists()
        compose.onNodeWithText("Reconnect").assertExists()
        compose.onNodeWithText("Choose another").assertExists()
        compose.onNodeWithText("Use as dose scale").assertDoesNotExist()
        compose.onNodeWithText("Cancel").performClick()
        assertEquals(listOf("dose-scale"), calls)
    }

    @Test
    fun `remote displays assigned hub roles and never exposes local assignment actions`() {
        val hub = coffee.crema.settings.DoseScaleSnapshot(connected = false, name = "Hub dose", shortId = "…1234")
        val brew = coffee.crema.settings.DoseScaleSnapshot(connected = true, name = "Hub brew", shortId = "…5678")
        val ui = MainUiState(
multiDevice = MultiDeviceUi(
proxyRole = "secondary",
), scales = ScalesUi(rememberedScaleAddress = "AA:BB:CC:DD:EE:01", rememberedScaleName = "Local brew"),
            mirror = coffee.crema.settings.MirroredSettings(snapshot = coffee.crema.ui.RemoteFixture.S.copy(brewScale = brew, doseScale = hub), doseScale = hub))
        show(ui, wide = false)
        for (wide in listOf(false, true)) {
            wideNow = wide
            compose.waitForIdle()
            compose.onNodeWithText("Hub brew · …5678").assertExists()
            compose.onNodeWithText("Hub dose · …1234").assertExists()
            compose.onNodeWithText("Local brew", substring = true).assertDoesNotExist()
            compose.onNodeWithText("Choose another").assertDoesNotExist()
            compose.onNodeWithText("Forget").assertDoesNotExist()
        }
    }

    @Test
    fun `the rail gets a grinder dot under Scale only when the row shows`() {
        var ui by mutableStateOf(state(false, motto, status = GrinderLinkStatus.LIVE))
        val taps = mutableListOf<String>()
        compose.setContent {
            CremaTheme {
                Box(Modifier.height(900.dp)) {
                    CremaNavigationRail(
                        active = "brew", onNav = {}, machineConnected = false, scaleConnected = false,
                        onConnect = { taps += it }, grinderDot = ui.grinderRailDot(),
                    )
                }
            }
        }
        compose.waitForIdle()
        compose.onNodeWithText("SCALE").assertExists()
        compose.onNodeWithText("GRINDER").assertDoesNotExist()
        ui = state(true, niche)
        compose.waitForIdle()
        compose.onNodeWithText("GRINDER").assertDoesNotExist()
        ui = state(true, motto, status = GrinderLinkStatus.LIVE)
        compose.waitForIdle()
        compose.onNodeWithText("GRINDER").performClick()
        assertEquals(listOf("grinder"), taps)
    }
    @Test
    fun `open devices layers disappear at machine start and do not reopen on idle`() {
        var ui by mutableStateOf(MainUiState(machineStateName = MachineState.Idle))
        compose.setContent {
            val devicesSheet = rememberDevicesSheetOpen(ui)
            var open by devicesSheet
            val latest by rememberUpdatedState(devicesSheet)
            // Model a retained rail callback, including the tablet's retained NavHost destinations.
            val onOpen = remember { { latest.value = true } }
            Column {
                Button(onClick = onOpen) { Text("Open devices") }
                if (open) Text("Devices overlay")
                if (ui.machineStateName == MachineState.Espresso) Text("Stop")
            }
        }
        compose.onNodeWithText("Open devices").performClick()
        compose.onNodeWithText("Devices overlay").assertExists()
        // Waiting for the shot also dismisses the old layer; the group head
        // can then enter Espresso even though the UI was already busy.
        compose.runOnIdle { ui = ui.copy(shotStarting = true) }
        compose.onNodeWithText("Devices overlay").assertDoesNotExist()
        compose.onNodeWithText("Open devices").performClick()
        compose.onNodeWithText("Devices overlay").assertExists()
        compose.runOnIdle { ui = ui.copy(machineStateName = MachineState.Espresso, shotStarting = false) }
        compose.onNodeWithText("Devices overlay").assertDoesNotExist()
        compose.onNodeWithText("Stop").assertExists()
        // Reconnect operations remain reachable on intentional reopen.
        compose.onNodeWithText("Open devices").performClick()
        compose.onNodeWithText("Devices overlay").assertExists()
        compose.runOnIdle { ui = ui.copy(machineStateName = MachineState.Idle) }
        compose.onNodeWithText("Devices overlay").assertDoesNotExist()
        compose.onNodeWithText("Open devices").performClick()
        compose.onNodeWithText("Devices overlay").assertExists()
    }
    @Test
    fun `same model chooser shows the occupied identity and one selection closes it`() {
        var picker by mutableStateOf<ScalePairing.State?>(ScalePairing.State(
            role = ScaleRole.Dose,
            session = 1,
            scanning = false,
            candidates = listOf(
                ScalePairing.Candidate("AA:BB:CC:DD:EE:01", "BOOKOO_SC", false, "Assigned to Brew scale"),
                ScalePairing.Candidate("AA:BB:CC:DD:EE:02", "BOOKOO_SC"),
            ),
        ))
        compose.setContent {
            CremaTheme {
                picker?.let { state ->
                    ScalePairingDialog(state, onChoose = { address -> calls += address; picker = null }, onRetry = {}, onCancel = { picker = null })
                }
            }
        }
        compose.onNodeWithText("Pair dose scale").assertExists()
        compose.onNodeWithText("Assigned to Brew scale").assertExists()
        compose.onNodeWithText("BOOKOO_SC · …EE01").assertIsNotEnabled()
        compose.onNodeWithText("BOOKOO_SC · …EE02").performClick()
        assertEquals(listOf("AA:BB:CC:DD:EE:02"), calls)
        compose.onNodeWithText("Pair dose scale").assertDoesNotExist()
    }
}
