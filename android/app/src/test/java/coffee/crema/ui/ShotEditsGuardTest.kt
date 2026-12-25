package coffee.crema.ui

import android.app.Application
import androidx.activity.ComponentActivity
import androidx.compose.material3.Text
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import coffee.crema.ui.components.LeaveGuard
import coffee.crema.ui.components.LocalLeaveGuard
import coffee.crema.ui.components.rememberConfirmLeave
import coffee.crema.ui.theme.CremaTheme
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals

/**
 * The tablet's leave guard on selection changes that aren't a row tap (X43):
 * when the list's selection moves off a shot with unsaved edits (a filter
 * that drops it, a shot opened from elsewhere, a new brew at the top, a
 * delete), the edited shot stays in the detail and "Discard unsaved
 * changes?" asks. Cancel keeps it and its edits; Discard drops the edits and
 * shows the selection the change asked for. The same [HoldEditedShot] and
 * [shotDetailShown] the History screen runs.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class ShotEditsGuardTest {
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()

    /** What the list selects: the user's pick if listed or held, else the top row. */
    private var picked by mutableStateOf<String?>("a")
    private var held by mutableStateOf<String?>(null)
    private var listed by mutableStateOf(setOf("a", "b"))
    private var unsaved by mutableStateOf(true)
    private var discards = 0

    private fun listedSelection(): String? = picked?.takeIf { it in listed || it == held } ?: listed.minOrNull()

    private fun show() {
        compose.setContent {
            CremaTheme {
                CompositionLocalProvider(LocalLeaveGuard provides androidx.compose.runtime.remember { LeaveGuard() }) {
                    val guard = LocalLeaveGuard.current
                    val discard: () -> Unit = { unsaved = false; discards += 1 }
                    rememberConfirmLeave(dirty = unsaved, handleBack = unsaved, onLeave = discard)
                    val natural = listedSelection()
                    val shown = shotDetailShown(natural, "a".takeIf { unsaved }, unsaved)
                    HoldEditedShot(natural, "a", unsaved, guard, { id -> assertEquals("a", id); discard() }) { hold ->
                        val wantPicked = picked
                        val wantHeld = held
                        picked = hold
                        held = hold
                        return@HoldEditedShot { picked = wantPicked; held = wantHeld }
                    }
                    Text("shown:$shown")
                }
            }
        }
        compose.waitForIdle()
    }

    @Test
    fun `a filter that drops the edited shot asks, and Cancel keeps it`() {
        show()
        compose.onNodeWithText("shown:a").assertExists()
        listed = setOf("b") // the filter now hides "a"
        held = null
        compose.waitForIdle()
        compose.onNodeWithText("Discard unsaved changes?").assertExists()
        compose.onNodeWithText("shown:a").assertExists()
        compose.onNodeWithText("Keep editing").performClick()
        compose.waitForIdle()
        compose.onNodeWithText("Discard unsaved changes?").assertDoesNotExist()
        compose.onNodeWithText("shown:a").assertExists()
        assertEquals(0, discards, "the edits stay")
    }

    @Test
    fun `Discard drops the edits and shows what the change asked for`() {
        show()
        listed = setOf("b")
        held = null
        compose.waitForIdle()
        compose.onNodeWithText("Discard").performClick()
        compose.waitForIdle()
        assertEquals(1, discards)
        compose.onNodeWithText("shown:b").assertExists()
    }

    @Test
    fun `a selection set from elsewhere asks before it shows`() {
        show()
        picked = "b" // a shot opened from Brew's card, a new brew, a delete
        compose.waitForIdle()
        compose.onNodeWithText("Discard unsaved changes?").assertExists()
        compose.onNodeWithText("shown:a").assertExists()
        compose.onNodeWithText("Discard").performClick()
        compose.waitForIdle()
        compose.onNodeWithText("shown:b").assertExists()
    }

    @Test
    fun `with nothing unsaved the selection just moves`() {
        unsaved = false
        show()
        picked = "b"
        compose.waitForIdle()
        compose.onNodeWithText("Discard unsaved changes?").assertDoesNotExist()
        compose.onNodeWithText("shown:b").assertExists()
        assertEquals(0, discards)
    }
}
