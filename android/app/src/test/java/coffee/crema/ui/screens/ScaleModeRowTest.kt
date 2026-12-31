package coffee.crema.ui.screens

import android.app.Application
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertIsNotSelected
import androidx.compose.ui.test.assertIsOff
import androidx.compose.ui.test.assertIsOn
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.getBoundsInRoot
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.unit.dp
import androidx.lifecycle.ViewModelStore
import coffee.crema.core.ModeInfo
import coffee.crema.core.ScaleCapabilities
import coffee.crema.core.ScaleSettingInfo
import coffee.crema.core.ScaleTimerMode
import coffee.crema.core.ShotTimerInfo
import coffee.crema.ui.MainUiState
import coffee.crema.ui.ScalesUi
import coffee.crema.ui.VmHarness
import coffee.crema.ui.components.LocalSettingsRowDense
import coffee.crema.ui.theme.CremaTheme
import org.junit.After
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import kotlin.math.ceil
import kotlin.test.assertEquals
import kotlin.test.assertTrue

/** A Bookoo's own rows: a Mini's display mode (three, or four from 1.5.1) and
 *  power-on press, an Ultra's offered modes, and the line on newer firmware. */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35], qualifiers = "w360dp-h800dp")
// Real text metrics, so a label too wide for its segment shows.
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class ScaleModeRowTest {

    @get:Rule val compose = createComposeRule()

    private val store = ViewModelStore()

    @After
    fun tearDown() = VmHarness.end(store)

    private val older = listOf(ModeInfo(0u, "Flow Rate"), ModeInfo(1u, "Timer"), ModeInfo(2u, "Auto"))

    private fun show(modes: List<ModeInfo>, active: Int?) = show(ScalesUi(scaleActiveMode = active), modes)

    private fun show(scales: ScalesUi, modes: List<ModeInfo> = emptyList(), powerOn: ScaleSettingInfo? = null, offered: ScaleSettingInfo? = null, hint: String? = null, shotTimer: ShotTimerInfo? = null) {
        val caps = ScaleCapabilities(
            reports_flow = true, reports_timer = true, flow_smoothing = false, anti_mistouch = false,
            auto_stop = false, auto_stop_targets = emptyList(), auto_stop_modes = emptyList(), modes = modes,
            can_lcd = false, can_power_off = false, can_beep = false, can_set_unit_grams = false, can_toggle_unit = false, can_choose_unit = false,
            buttons = null, power_on = powerOn, offered_modes = offered, shot_timer = shotTimer, update_hint = hint,
        )
        val vm = VmHarness.build(store)
        VmHarness.idle()
        compose.setContent {
            CremaTheme {
                CompositionLocalProvider(LocalSettingsRowDense provides true) {
                    // The settings sheet's width on a 360 dp phone.
                    Column(Modifier.width(328.dp)) {
                        ScaleCapabilityRows(vm, MainUiState(scales = scales), caps)
                    }
                }
            }
        }
    }

    private fun assertFits(label: String) {
        val layouts = mutableListOf<TextLayoutResult>()
        compose.onNodeWithText(label).performSemanticsAction(SemanticsActions.GetTextLayoutResult) { it(layouts) }
        val text = layouts.single()
        val needs = ceil(text.multiParagraph.maxIntrinsicWidth).toInt()
        assertTrue(needs <= text.size.width && text.lineCount == 1, "$label needs $needs px, has ${text.size.width}")
    }

    @Test
    fun `four modes fit a phone under the title, and single weight shows as picked`() {
        show(older + ModeInfo(5u, "Single weight"), active = 5)
        compose.onNodeWithText("Single").assertIsSelected()
        for (label in listOf("Flow", "Timer", "Auto")) compose.onNodeWithText(label).assertIsNotSelected()
        for (label in listOf("Display mode", "Flow", "Timer", "Auto", "Single")) assertFits(label)
        val title = compose.onNodeWithText("Display mode").getBoundsInRoot()
        assertTrue(compose.onNodeWithText("Flow").getBoundsInRoot().top > title.bottom, "under the title")
    }

    private val offered = ScaleSettingInfo(
        "Modes on the scale", "Which modes the scale offers.",
        listOf(ModeInfo(0u, "Weight"), ModeInfo(1u, "Flow rate"), ModeInfo(2u, "Ratio"), ModeInfo(3u, "ESP auto")),
    )

    private fun mode(name: String) = compose.onNodeWithContentDescription("Modes on the scale: $name")

    @Test
    fun `an Ultra's modes each have a switch`() {
        show(ScalesUi(scaleOfferedModes = setOf(0, 3)), offered = offered)
        for (name in listOf("Weight", "ESP auto")) mode(name).assertIsOn().assertIsEnabled()
        for (name in listOf("Flow rate", "Ratio")) mode(name).assertIsOff().assertIsEnabled()
    }

    @Test
    fun `the last mode can't be turned off`() {
        show(ScalesUi(scaleOfferedModes = setOf(2)), offered = offered)
        mode("Ratio").assertIsOn().assertIsNotEnabled()
        mode("Weight").assertIsOff().assertIsEnabled()
    }

    @Test
    fun `nothing to flip before the scale says which are on`() {
        show(ScalesUi(), offered = offered)
        compose.onNodeWithText("Modes on the scale").assertIsDisplayed()
        compose.onNodeWithText("—").assertIsDisplayed()
        mode("Ratio").assertDoesNotExist()
    }

    @Test
    fun `power on shows the scale's own press, with room for both names`() {
        val info = ScaleSettingInfo("Power on", "Which press turns it on.", listOf(ModeInfo(0u, "Long press"), ModeInfo(1u, "Short press")))
        show(ScalesUi(scalePowerOn = 1), powerOn = info)
        compose.onNodeWithText("Short press").assertIsSelected()
        compose.onNodeWithText("Long press").assertIsNotSelected()
        for (label in listOf("Long press", "Short press")) assertFits(label)
    }

    private val shotTimer = ShotTimerInfo(
        "Bookoo Ultra",
        ScaleSettingInfo(
            "Shot timer on the scale", "The mode a shot switches to.",
            listOf(ModeInfo(0u, "Leave the mode alone"), ModeInfo(1u, "Flow rate"), ModeInfo(2u, "Ratio")),
        ),
    )

    @Test
    fun `the shot timer starts on leaving the mode alone, and offers the scale's modes`() {
        // Another kind of scale's choice isn't this one's.
        show(ScalesUi(scaleTimerModes = listOf(ScaleTimerMode("Bookoo Mini", 1u))), shotTimer = shotTimer)
        compose.onNodeWithText("Shot timer on the scale").assertIsDisplayed()
        compose.onNodeWithText("Flow rate").assertDoesNotExist()
        compose.onNodeWithText("Leave the mode alone").performClick()
        for (label in listOf("Flow rate", "Ratio")) compose.onNodeWithText(label).assertIsDisplayed()
        compose.onNodeWithText("Ratio").performClick()
        val vm = VmHarness.build(store)
        VmHarness.idle()
        assertEquals(listOf(ScaleTimerMode("Bookoo Ultra", 2u)), vm.ui.value.scaleTimerModes)
    }

    @Test
    fun `the shot timer shows this scale's choice`() {
        show(ScalesUi(scaleTimerModes = listOf(ScaleTimerMode("Bookoo Ultra", 2u))), shotTimer = shotTimer)
        compose.onNodeWithText("Ratio").assertIsDisplayed()
        compose.onNodeWithText("Leave the mode alone").assertDoesNotExist()
    }

    @Test
    fun `the line on newer firmware is its only row`() {
        show(ScalesUi(), hint = "Update the scale in the BOOKOO N app.")
        compose.onNodeWithText("Update the scale in the BOOKOO N app.").assertIsDisplayed()
        compose.onNodeWithText("Power on").assertDoesNotExist()
    }

    @Test
    fun `three modes keep their names beside the title`() {
        show(older, active = 1)
        compose.onNodeWithText("Timer").assertIsSelected()
        compose.onNodeWithText("Flow Rate").assertIsNotSelected()
        val title = compose.onNodeWithText("Display mode").getBoundsInRoot()
        assertTrue(compose.onNodeWithText("Flow Rate").getBoundsInRoot().left > title.right, "beside the title")
    }
}
