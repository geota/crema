package coffee.crema.ui.components

import android.app.Application
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import coffee.crema.ui.theme.CremaTheme
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals

/** History's tag filter takes several tags at once (#627). */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class MultiFilterDropdownTest {
    @get:Rule val compose = createComposeRule()

    @Test fun pickingTwoTagsKeepsBothAndAllClearsThem() {
        var selected by mutableStateOf(emptyList<String>())
        compose.setContent {
            CremaTheme {
                CremaMultiFilterDropdown(
                    icon = "tag",
                    allLabel = "All tags",
                    options = listOf("dial-in", "guest", "milk"),
                    selected = selected,
                    onChange = { selected = it },
                )
            }
        }
        compose.onNodeWithText("All tags").performClick()
        compose.onNodeWithText("dial-in").performClick()
        // The menu stays open: a second tag adds to the first.
        compose.onNodeWithText("guest").performClick()
        assertEquals(listOf("dial-in", "guest"), selected)
        compose.waitForIdle()
        compose.onNodeWithText("dial-in +1").assertExists()
        // Tapping a selected tag takes it out; "All tags" clears the rest.
        compose.onNodeWithText("guest").performClick()
        assertEquals(listOf("dial-in"), selected)
        compose.onNodeWithText("All tags").performClick()
        assertEquals(emptyList(), selected)
    }
}
