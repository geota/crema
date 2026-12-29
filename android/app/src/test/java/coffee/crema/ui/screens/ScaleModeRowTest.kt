package coffee.crema.ui.screens

import android.app.Application
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.assertIsNotSelected
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.getBoundsInRoot
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.unit.dp
import androidx.lifecycle.ViewModelStore
import coffee.crema.core.ModeInfo
import coffee.crema.core.ScaleCapabilities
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
import kotlin.test.assertTrue

/** The Display mode row of a Bookoo Mini: three modes, or four from 1.5.1. */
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

    private fun show(modes: List<ModeInfo>, active: Int?) {
        val caps = ScaleCapabilities(
            reports_flow = true, reports_timer = true, flow_smoothing = false, anti_mistouch = false,
            auto_stop = false, auto_stop_targets = emptyList(), auto_stop_modes = emptyList(), modes = modes,
            can_lcd = false, can_power_off = false, can_beep = false, can_set_unit_grams = false, can_toggle_unit = false,
            buttons = null,
        )
        val vm = VmHarness.build(store)
        VmHarness.idle()
        compose.setContent {
            CremaTheme {
                CompositionLocalProvider(LocalSettingsRowDense provides true) {
                    // The settings sheet's width on a 360 dp phone.
                    Column(Modifier.width(328.dp)) {
                        ScaleCapabilityRows(vm, MainUiState(scales = ScalesUi(scaleActiveMode = active)), caps)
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

    @Test
    fun `three modes keep their names beside the title`() {
        show(older, active = 1)
        compose.onNodeWithText("Timer").assertIsSelected()
        compose.onNodeWithText("Flow Rate").assertIsNotSelected()
        val title = compose.onNodeWithText("Display mode").getBoundsInRoot()
        assertTrue(compose.onNodeWithText("Flow Rate").getBoundsInRoot().left > title.right, "beside the title")
    }
}
