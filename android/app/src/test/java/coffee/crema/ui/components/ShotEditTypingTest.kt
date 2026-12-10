package coffee.crema.ui.components

import android.app.Application
import androidx.activity.ComponentActivity
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextReplacement
import coffee.crema.ui.theme.CremaTheme
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals

/**
 * Shot detail's typed fields reach the draft as they're typed, not only on
 * Done or focus loss (PR #1014 review 8): the leave guard then sees them,
 * and a Save tapped while the field still has focus keeps them.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class ShotEditTypingTest {
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()

    @Test
    fun `a typed dose reaches the draft before Done`() {
        val changes = mutableListOf<Double>()
        compose.setContent {
            CremaTheme {
                CremaStepper(value = 18.0, unit = "g", onChange = { changes += it }, step = 0.1, min = 5.0, max = 40.0, commitAsTyped = true)
            }
        }
        compose.onNodeWithText("18.0").performClick()
        compose.waitForIdle()
        compose.onNode(hasSetTextAction()).performTextReplacement("20.5")
        compose.waitForIdle()
        assertEquals(20.5, changes.last(), "no Done, no focus loss")
    }

    @Test
    fun `without commitAsTyped a typed value waits for the commit`() {
        val changes = mutableListOf<Double>()
        compose.setContent {
            CremaTheme {
                CremaStepper(value = 18.0, unit = "g", onChange = { changes += it }, step = 0.1, min = 5.0, max = 40.0)
            }
        }
        compose.onNodeWithText("18.0").performClick()
        compose.waitForIdle()
        compose.onNode(hasSetTextAction()).performTextReplacement("20.5")
        compose.waitForIdle()
        assertEquals(emptyList(), changes)
    }

    @Test
    fun `a tag typed before Done reaches the draft`() {
        val typed = mutableListOf<String>()
        val tags = mutableListOf<List<String>>()
        compose.setContent {
            CremaTheme {
                ShotTagsField(listOf("kenya"), emptyList(), { tags += it }, onTyping = { typed += it })
            }
        }
        compose.onNodeWithTag(SHOT_TAGS_INPUT_TAG).performTextInput("washed")
        compose.waitForIdle()
        assertEquals("washed", typed.last())
        assertEquals(emptyList(), tags, "not a chip yet")
    }
}
