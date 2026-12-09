package coffee.crema.ui.components

import android.app.Application
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.unit.dp
import coffee.crema.ui.theme.CremaTheme
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertTrue

@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35], qualifiers = "w1280dp-h800dp-land")
class DisplayIdleRowsTest {
    @get:Rule val compose = createComposeRule()

    private fun show(width: Int, dense: Boolean = false) {
        compose.setContent {
            CremaTheme {
                CompositionLocalProvider(LocalSettingsRowDense provides dense) {
                    Box(Modifier.width(width.dp)) {
                        DisplayIdleRows(7, {}, 12, {}, CremaStepperStyle.Bare)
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
        assertTrue(mode.top < bounds("Screen off after").top)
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
}
