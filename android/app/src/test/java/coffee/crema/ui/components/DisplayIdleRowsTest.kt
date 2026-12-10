package coffee.crema.ui.components

import android.app.Application
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.unit.dp
import coffee.crema.core.KeepAwakeMode
import coffee.crema.core.KeepScreenAwake
import coffee.crema.ui.theme.CremaTheme
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertTrue

@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35], qualifiers = "w1280dp-h800dp-land")
class DisplayIdleRowsTest {
    @get:Rule val compose = createComposeRule()

    private var keepAwake = KeepScreenAwake(KeepAwakeMode.Minutes, 12u)
    private var picked: KeepScreenAwake? = null

    private fun show(width: Int, dense: Boolean = false) {
        compose.setContent {
            CremaTheme {
                CompositionLocalProvider(LocalSettingsRowDense provides dense) {
                    Box(Modifier.width(width.dp)) {
                        DisplayIdleRows(7, {}, keepAwake, { picked = it }, CremaStepperStyle.Bare)
                    }
                }
            }
        }
    }

    private fun bounds(text: String) = compose.onNodeWithText(text, useUnmergedTree = true).getUnclippedBoundsInRoot()

    @Test
    fun `wide pane places saver controls beside the label and beside each other`() {
        show(850)
        val title = bounds("Screensaver after")
        val mode = bounds("Never")
        val duration = bounds("7")
        assertTrue(mode.left > title.right)
        assertTrue(duration.left > mode.right)
        assertTrue(mode.top < bounds("Keep screen awake").top)
    }

    @Test
    fun `narrow pane stacks the controls without squeezing the label`() {
        show(450)
        val title = bounds("Screensaver after")
        val mode = bounds("Never")
        val duration = bounds("7")
        assertTrue(mode.top > title.bottom)
        assertTrue(duration.top > mode.bottom)
    }

    @Test
    fun `phone settings remain stacked`() {
        show(850, dense = true)
        assertTrue(bounds("Never").top > bounds("Screensaver after").bottom)
        assertTrue(bounds("7").top > bounds("Never").bottom)
    }

    @Test
    fun `keep screen awake offers no timed hold that ends before the saver`() {
        show(850)
        compose.onNodeWithText("For 12 min", useUnmergedTree = true).performClick()
        compose.waitForIdle()
        for (label in listOf("Until the screensaver starts", "For 10 min", "For 30 min", "Always", "No, use device setting")) {
            compose.onNodeWithText(label, useUnmergedTree = true).assertExists()
        }
        compose.onAllNodesWithText("For 5 min", useUnmergedTree = true).assertCountEquals(0)
        compose.onNodeWithText("Always", useUnmergedTree = true).performClick()
        // The custom time is kept for switching back.
        assertEquals(KeepScreenAwake(KeepAwakeMode.Always, 12u), picked)
    }
}
