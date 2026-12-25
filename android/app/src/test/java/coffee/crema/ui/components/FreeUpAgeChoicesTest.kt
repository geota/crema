package coffee.crema.ui.components

import android.app.Application
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.unit.dp
import coffee.crema.ui.theme.CremaTheme
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35], qualifiers = "w320dp-h800dp-port")
class FreeUpAgeChoicesTest {
    @get:Rule val compose = createComposeRule()

    @Test @GraphicsMode(GraphicsMode.Mode.NATIVE) fun fullAgeLabelsFitInANarrowDialog() {
        var months by mutableIntStateOf(12)
        compose.setContent {
            CremaTheme {
                Box(Modifier.width(224.dp)) {
                    FreeUpAgeChoices(months) { months = it }
                }
            }
        }

        FREE_UP_CHOICES.forEach { (age, label) ->
            val layouts = mutableListOf<TextLayoutResult>()
            compose.onNodeWithText(label, useUnmergedTree = true)
                .performSemanticsAction(SemanticsActions.GetTextLayoutResult) { it(layouts) }
            assertTrue(layouts.isNotEmpty(), label)
            // One whole line: not wrapped, clipped or ellipsized. (hasVisualOverflow
            // misreports wrap-content text whose paragraph is laid out at max width.)
            val layout = layouts.single()
            assertEquals(1, layout.lineCount, label)
            assertFalse(layout.didOverflowHeight || layout.isLineEllipsized(0), label)
            compose.onNodeWithText(label).performClick().assertIsSelected()
            compose.runOnIdle { assertEquals(age, months) }
        }
    }
}
