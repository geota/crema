package coffee.crema.ui.screens

import android.app.Application
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import coffee.crema.core.ButtonAction
import coffee.crema.core.ButtonContext
import coffee.crema.core.ButtonKind
import coffee.crema.core.ButtonLayout
import coffee.crema.core.ScaleCapabilities
import coffee.crema.ui.ScaleButtonPill
import coffee.crema.ui.ScaleButtonPillAction
import coffee.crema.ui.ScaleButtonPillTone
import coffee.crema.ui.components.ScaleButtonPillHost
import coffee.crema.ui.theme.CremaTheme
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals

/**
 * The Scale buttons rows (Devices › Scale) and the pill as drawn: a row per
 * button named by the layout, long-press rows only when verified, the
 * recipe override, Reset; the pill's sentence and its one action.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35], qualifiers = "w1280dp-h900dp")
class ScaleButtonsSectionTest {

    @get:Rule val compose = createComposeRule()

    private fun caps(kind: ButtonKind, long: Boolean) = ScaleCapabilities(
        reports_flow = false, reports_timer = false, flow_smoothing = false, anti_mistouch = false,
        auto_stop = false, auto_stop_targets = emptyList(), auto_stop_modes = emptyList(), modes = emptyList(),
        can_lcd = false, can_power_off = false, can_beep = false, can_set_unit_grams = false, can_toggle_unit = false, can_choose_unit = false,
        buttons = ButtonLayout(kind, long_press = long),
    )

    private val calls = mutableListOf<String>()

    private fun rows(kind: ButtonKind, long: Boolean, model: String) = compose.setContent {
        CremaTheme {
            Column {
                ScaleButtonsRows(
                    model = model,
                    caps = caps(kind, long),
                    map = emptyList(),
                    showFeedback = true,
                    lastPress = null,
                    phone = false,
                    onSet = { b, l, c, a -> calls += "set $b $l $c $a" },
                    onShowFeedback = { calls += "feedback $it" },
                    onReset = { calls += "reset" },
                )
            }
        }
    }

    @Test
    fun `a Skale II has circle and square, the defaults and no long press`() {
        rows(ButtonKind.CircleSquare, long = false, model = "Skale II")
        compose.onNodeWithText("Circle").assertExists()
        compose.onNodeWithText("Square").assertExists()
        compose.onNodeWithText("What the buttons on this Skale II do in Crema. Saved for every Skale II you connect. Press one to find its row.").assertExists()
        compose.onAllNodesWithText("Tare").assertCountEquals(1)
        compose.onAllNodesWithText("Nothing").assertCountEquals(1)
        compose.onAllNodesWithText("Same as above").assertCountEquals(2)
        compose.onAllNodesWithText("Long press").assertCountEquals(0)
        compose.onNodeWithText("Show what a press did").assertExists()
        compose.onNodeWithText("Reset to defaults").performClick()
        assertEquals(listOf("reset"), calls)
    }

    @Test
    fun `a Decent Scale with verified long presses gets a long-press row per button`() {
        rows(ButtonKind.OSquare, long = true, model = "Decent Scale")
        compose.onNodeWithText("O button").assertExists()
        compose.onNodeWithText("[ ] button").assertExists()
        compose.onAllNodesWithText("Long press").assertCountEquals(2)
    }

    @Test
    fun `picking an action stores it for that button`() {
        rows(ButtonKind.CircleSquare, long = false, model = "Skale II")
        compose.onNodeWithText("Nothing").performClick()
        compose.onNodeWithText("Start / stop shot").performClick()
        assertEquals(listOf("set 2 false ${ButtonContext.Any} ${ButtonAction.StartStopShot}"), calls)
    }

    @Test
    fun `the pill shows the sentence, which button, and its action`() {
        var acted: ScaleButtonPill? = null
        val pill = ScaleButtonPill(1, "Square does nothing yet", "square button", ScaleButtonPillTone.Unmapped, ScaleButtonPillAction.SetUp, "Skale II")
        compose.mainClock.autoAdvance = false
        compose.setContent {
            CremaTheme { Box { ScaleButtonPillHost(pill, onAction = { acted = it }, onDismiss = {}) } }
        }
        compose.mainClock.advanceTimeBy(1_000)
        compose.onNodeWithText("Square does nothing yet").assertExists()
        compose.onNodeWithText("square button").assertExists()
        compose.onNodeWithTag("scale-button-pill-action").performClick()
        assertEquals(pill, acted)
    }

    @Test
    fun `no pill draws nothing`() {
        compose.setContent { CremaTheme { Box { ScaleButtonPillHost(null, onAction = {}, onDismiss = {}) } } }
        compose.onNodeWithTag("scale-button-pill").assertDoesNotExist()
    }
}
