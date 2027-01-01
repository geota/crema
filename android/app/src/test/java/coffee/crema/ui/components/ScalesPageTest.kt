package coffee.crema.ui.components

import android.app.Application
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertIsNotSelected
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.getBoundsInRoot
import androidx.lifecycle.ViewModelStore
import coffee.crema.ble.ScaleBleManager
import coffee.crema.core.ScaleRole
import coffee.crema.ui.CupScaleUi
import coffee.crema.ui.DoseScaleUi
import coffee.crema.ui.MainUiState
import coffee.crema.ui.ScalePairing
import coffee.crema.ui.ScaleRowRole
import coffee.crema.ui.ScalesUi
import coffee.crema.ui.VmHarness
import coffee.crema.ui.theme.CremaTheme
import org.junit.After
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

/**
 * Devices › Scale, direction C (#988): the empty card, the hero row for one
 * scale, two rows Dose before Brew, the brew-away notice, and the Scales
 * sheet's chooser inside its row.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class ScalesPageTest {

    @get:Rule val compose = createComposeRule()

    private val store = ViewModelStore()

    @After
    fun tearDown() {
        VmHarness.end(store)
    }

    /**
     * A VM for a test that edits a setting: past the startup load, which would
     * put the stored one back over it. The edit then shows in `vm.ui`, the
     * screens' copy, once Main has run: at once only when no other thread
     * wrote the state just before.
     */
    private fun loaded() = VmHarness.build(store).also(VmHarness::awaitStartupLoaded)

    private val brewReady = MainUiState(
        scales = ScalesUi(
            rememberedScaleAddress = "AA:BB:CC:DD:4F:21",
            rememberedScaleName = "Acaia Lunar",
            cupScale = CupScaleUi(state = ScaleBleManager.State.READY),
        ),
    )

    private fun show(ui: MainUiState, wide: Boolean = false, live: ScaleLiveValues = ScaleLiveValues(12.6f, 18.1f, null, null)) {
        val vm = VmHarness.build(store)
        VmHarness.idle()
        compose.setContent {
            CremaTheme {
                ScalesTab(
                    vm = vm, ui = ui, live = live, wide = wide, selected = null, pulse = null,
                    onTare = {}, onSettings = {}, onOpenScales = {}, onConnect = {},
                )
            }
        }
    }

    @Test
    fun `no scale shows what each role does and one Connect`() {
        show(MainUiState())
        compose.onNodeWithText("No scales connected").assertExists()
        compose.onNodeWithText("Under the cup. Stops shots by weight.").assertExists()
        compose.onAllNodesWithText("Connect").assertCountEquals(1)
        compose.onAllNodesWithText("Tare").assertCountEquals(0)
    }

    @Test
    fun `one brew scale is the hero, with the dose bar`() {
        show(brewReady)
        compose.onNodeWithText("Brew scale").assertExists()
        compose.onNodeWithText("Acaia Lunar · …4F21").assertExists()
        compose.onNodeWithText("12.6").assertExists()
        compose.onNodeWithText("Live").assertExists()
        compose.onNodeWithText("Tare").assertExists()
        compose.onNodeWithText("Dose", substring = true, useUnmergedTree = true).assertExists()
        compose.onAllNodesWithText("Dose scale").assertCountEquals(0)
    }

    @Test
    fun `a scale that reports a timer gets a start-stop toggle and a reset`() {
        val caps = coffee.crema.core.ScaleCapabilities(
            reports_flow = false, reports_timer = true, flow_smoothing = false, anti_mistouch = false,
            auto_stop = false, auto_stop_targets = emptyList(), auto_stop_modes = emptyList(), modes = emptyList(),
            can_lcd = false, can_power_off = false, can_beep = false, can_set_unit_grams = false, can_toggle_unit = false, can_choose_unit = false,
            buttons = null,
        )
        show(brewReady.copy(scales = brewReady.scales.copy(cupScale = brewReady.cupScale.copy(capabilities = caps))))
        compose.onNodeWithContentDescription("Start scale timer").assertIsNotSelected().performClick()
        compose.onNodeWithContentDescription("Stop scale timer").assertIsSelected().performClick()
        compose.onNodeWithContentDescription("Start scale timer").performClick()
        compose.onNodeWithContentDescription("Reset scale timer").performClick()
        compose.onNodeWithContentDescription("Start scale timer").assertIsNotSelected()
    }

    @Test
    fun `no timer for a scale that doesn't report one`() {
        show(brewReady)
        compose.onNodeWithContentDescription("Start scale timer").assertDoesNotExist()
        compose.onNodeWithContentDescription("Reset scale timer").assertDoesNotExist()
    }

    @Test
    fun `two scales are two rows, Dose before Brew, and a brew drop says so`() {
        val both = brewReady.copy(
            scales = brewReady.scales.copy(
                cupScale = CupScaleUi(state = ScaleBleManager.State.SCANNING, reconnecting = true),
                doseScale = DoseScaleUi(link = ScaleBleManager.State.READY, rememberedAddress = "AA:BB:CC:DD:9C:07", rememberedName = "Bookoo Mini"),
            ),
        )
        show(both)
        compose.onNodeWithText("Brew scale is reconnecting. Shots stop by volume and time until it's back.").assertExists()
        val dose = compose.onNodeWithText("Dose scale").getBoundsInRoot()
        val brew = compose.onNodeWithText("Brew scale").getBoundsInRoot()
        assertTrue(dose.top < brew.top, "Dose comes first on the phone")
        compose.onNodeWithText("Retry now").assertExists()
        compose.onNodeWithText("--.-").assertExists()
        // The dropped brew scale's Tare is off; the dose scale's isn't.
        compose.onAllNodesWithText("Tare")[1].assertIsNotEnabled()
        compose.onNodeWithText("Dose for", substring = true).assertDoesNotExist()
    }

    @Test
    fun `on the tablet two scales sit side by side, Dose on the left`() {
        val both = brewReady.copy(
            scales = brewReady.scales.copy(doseScale = DoseScaleUi(link = ScaleBleManager.State.READY, rememberedAddress = "AA:BB:CC:DD:9C:07", rememberedName = "Bookoo Mini")),
        )
        show(both, wide = true)
        val dose = compose.onNodeWithText("Dose scale").getBoundsInRoot()
        val brew = compose.onNodeWithText("Brew scale").getBoundsInRoot()
        assertEquals(dose.top, brew.top)
        assertTrue(dose.left < brew.left)
    }

    /** #1526: beside "Fill Brew's dose", so not on the brew scale or a remote. */
    @Test
    fun `Tare a dosing cup is the dose scale's, off by default`() {
        val vm = loaded()
        var role by mutableStateOf(ScaleRowRole.DOSE)
        var proxyRole by mutableStateOf("off")
        compose.setContent {
            val ui by vm.ui.collectAsState()
            CremaTheme {
                ScaleSettingsBody(
                    vm, ui.copy(multiDevice = ui.multiDevice.copy(proxyRole = proxyRole)), role,
                    phone = true, onConnect = {},
                )
            }
        }
        fun rows() = compose.onAllNodesWithText("Tare a dosing cup").fetchSemanticsNodes().size
        assertEquals(1, rows())
        assertFalse(vm.ui.value.doseScale.tareCup)
        vm.setDoseScaleTareCup(true)
        VmHarness.idle() // to the screens' copy
        assertTrue(vm.ui.value.doseScale.tareCup)
        role = ScaleRowRole.BREW
        compose.waitForIdle()
        assertEquals(0, rows())
        role = ScaleRowRole.DOSE
        proxyRole = "secondary"
        compose.waitForIdle()
        assertEquals(0, rows())
    }

    private val doseCaps = coffee.crema.core.ScaleCapabilities(
        reports_flow = true, reports_timer = true, flow_smoothing = false, anti_mistouch = true,
        volume = coffee.crema.core.RangeCapability(0u, 3u), standby = coffee.crema.core.RangeCapability(5u, 30u),
        auto_stop = false, auto_stop_targets = emptyList(), auto_stop_modes = emptyList(),
        modes = listOf(coffee.crema.core.ModeInfo(1u, "Timer"), coffee.crema.core.ModeInfo(2u, "Auto")),
        mode_warning = coffee.crema.core.ScaleModeWarning(2u, "In Auto, the scale may zero your beans."),
        avoid_auto = "Crema switches it to another mode.",
        can_lcd = false, can_power_off = false, can_beep = false, can_set_unit_grams = false, can_toggle_unit = false, can_choose_unit = false,
        buttons = null,
    )

    /** A connected dose scale shows its own settings, a dash for one it hasn't
     *  said, and the line on Auto while it is in it. */
    @Test
    fun `the dose scale shows its own settings`() {
        val vm = VmHarness.build(store)
        VmHarness.idle()
        val base = DoseScaleUi(link = ScaleBleManager.State.READY, caps = doseCaps)
        var dose by mutableStateOf(base)
        var proxyRole by mutableStateOf("off")
        compose.setContent {
            CremaTheme {
                ScaleSettingsBody(
                    vm, MainUiState(scales = ScalesUi(doseScale = dose)).let { it.copy(multiDevice = it.multiDevice.copy(proxyRole = proxyRole)) },
                    ScaleRowRole.DOSE, phone = true, onConnect = {},
                )
            }
        }
        fun count(text: String) = compose.onAllNodesWithText(text).fetchSemanticsNodes().size
        val rows = listOf("On the scale", "Anti-mistouch", "Display mode", "Auto-sleep", "Beeper volume", "Avoid Auto when dosing")
        for (row in rows) assertEquals(1, count(row), row)
        assertEquals(4, count("—"), "nothing said yet")
        assertEquals(0, count(doseCaps.mode_warning!!.text))
        dose = base.copy(settings = coffee.crema.ui.DoseScaleSettings(volume = 1, standbyMinutes = 10, antiMistouch = true, activeMode = 2))
        compose.waitForIdle()
        assertEquals(0, count("—"))
        compose.onNodeWithText("Auto").assertIsSelected()
        assertEquals(1, count(doseCaps.mode_warning!!.text))
        dose = dose.copy(settings = dose.settings.copy(activeMode = 1))
        compose.waitForIdle()
        assertEquals(0, count(doseCaps.mode_warning!!.text))
        // On a remote, and with the scale away, none of them.
        proxyRole = "secondary"
        compose.waitForIdle()
        for (row in rows) assertEquals(0, count(row), row)
        proxyRole = "off"
        dose = dose.copy(link = ScaleBleManager.State.IDLE)
        compose.waitForIdle()
        for (row in rows) assertEquals(0, count(row), row)
    }

    /** By what the model can do, in either role (X105); never on a remote for the dose scale. */
    @Test
    fun `beep, power off and display unit show where the scale has them`() {
        val vm = VmHarness.build(store)
        VmHarness.idle()
        var caps by mutableStateOf(doseCaps.copy(can_beep = true, can_power_off = true))
        var role by mutableStateOf(ScaleRowRole.DOSE)
        var proxyRole by mutableStateOf("off")
        compose.setContent {
            CremaTheme {
                val scales = ScalesUi(
                    cupScale = CupScaleUi(state = ScaleBleManager.State.READY, capabilities = caps),
                    doseScale = DoseScaleUi(link = ScaleBleManager.State.READY, caps = caps),
                )
                ScaleSettingsBody(
                    vm, MainUiState(scales = scales).let { it.copy(multiDevice = it.multiDevice.copy(proxyRole = proxyRole)) },
                    role, phone = true, onConnect = {},
                )
            }
        }
        val offOnSleep = "Turn the scale off when the DE1 sleeps"
        fun shown() = listOf("Beep", "Power off", offOnSleep, "Display unit").filter { compose.onAllNodesWithText(it).fetchSemanticsNodes().isNotEmpty() }
        assertEquals(listOf("Beep", "Power off", offOnSleep), shown())
        role = ScaleRowRole.BREW
        compose.waitForIdle()
        assertEquals(listOf("Beep", "Power off", offOnSleep), shown())
        caps = doseCaps.copy(can_choose_unit = true)
        compose.waitForIdle()
        assertEquals(listOf("Display unit"), shown())
        role = ScaleRowRole.DOSE
        caps = doseCaps.copy(can_beep = true, can_power_off = true)
        proxyRole = "secondary"
        compose.waitForIdle()
        assertEquals(emptyList(), shown())
    }

    @Test
    fun `Avoid Auto when dosing is off by default and only for a scale it can switch`() {
        val vm = loaded()
        assertFalse(vm.ui.value.doseScale.avoidAuto)
        var caps by mutableStateOf(doseCaps)
        compose.setContent {
            CremaTheme {
                ScaleSettingsBody(
                    vm, MainUiState(scales = ScalesUi(doseScale = DoseScaleUi(link = ScaleBleManager.State.READY, caps = caps))),
                    ScaleRowRole.DOSE, phone = true, onConnect = {},
                )
            }
        }
        compose.onNodeWithText("Avoid Auto when dosing").assertExists()
        vm.setDoseScaleAvoidAuto(true)
        VmHarness.idle() // to the screens' copy
        assertTrue(vm.ui.value.doseScale.avoidAuto)
        caps = doseCaps.copy(avoid_auto = null)
        compose.waitForIdle()
        compose.onNodeWithText("Avoid Auto when dosing").assertDoesNotExist()
    }

    @Test
    fun `Pair in the Scales sheet shows the chooser inside its row`() {
        val picker = ScalePairing.State(
            role = ScaleRole.Dose,
            session = 7,
            candidates = listOf(ScalePairing.Candidate("AA:BB:CC:DD:9C:07", "BOOKOO_SC"), ScalePairing.Candidate("AA:BB:CC:DD:4F:21", "LUNAR", available = false, unavailableReason = "Brew scale")),
            scanning = true,
        )
        val chosen = mutableListOf<Pair<Long, String>>()
        compose.setContent {
            CremaTheme {
                ScalesSheetPanel(
                    ui = MainUiState(),
                    picker = picker,
                    onConnect = {}, onForgetScale = {}, onForgetDoseScale = {}, onRetryBrew = {},
                    onChoose = { s, a -> chosen += s to a },
                    onRescan = {}, onCancelPick = {}, onDone = {},
                )
            }
        }
        compose.onNodeWithText("Looking for nearby scales…").assertExists()
        compose.onNodeWithText("BOOKOO_SC · …9C07").performClick()
        assertEquals(listOf(7L to "AA:BB:CC:DD:9C:07"), chosen)
        // The scale holding the other role is shown, greyed, labelled with
        // that role (the row's eyebrow is the other "Brew scale").
        compose.onNodeWithText("LUNAR · …4F21", substring = true).assertIsNotEnabled()
        compose.onAllNodesWithText("Brew scale", substring = true).assertCountEquals(2)
        compose.onNodeWithText("Done").assertExists()
    }
}
