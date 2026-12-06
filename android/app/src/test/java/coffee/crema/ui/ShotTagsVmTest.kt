package coffee.crema.ui

import android.app.Application
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performImeAction
import androidx.compose.ui.test.performTextInput
import androidx.lifecycle.ViewModelStore
import androidx.test.core.app.ApplicationProvider
import coffee.crema.history.HistoryStore
import coffee.crema.history.StoredShot
import coffee.crema.persist.SafeFile
import coffee.crema.ui.components.SHOT_TAGS_INPUT_TAG
import coffee.crema.ui.components.ShotTagsField
import coffee.crema.ui.theme.CremaTheme
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertTrue

/**
 * Android edits a shot's tags as web does (#626): the VM saves them normalised
 * as Visualizer stores them (core `normalize_tags`) and marks an uploaded
 * shot's edit for Visualizer through the core's `mark_tag_edit`; the History
 * detail's field adds, removes and suggests.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class ShotTagsVmTest {
    @get:Rule val compose = createComposeRule()

    private val store = ViewModelStore()
    private val app get() = ApplicationProvider.getApplicationContext<Application>()

    @Before fun reset() {
        SafeFile.resetForTest()
        runBlocking { HistoryStore(app, coreJson).erase() }
    }

    @After fun tearDown() = VmHarness.end(store)

    private fun plant(rows: List<StoredShot>) {
        SafeFile.openAllForTest()
        runBlocking { assertTrue(HistoryStore(app, coreJson).save(rows)) }
    }

    private fun vm(): MainViewModel = VmHarness.build(store).also { VmHarness.idle(); VmHarness.awaitStartupLoaded(it) }

    @Test
    fun `tags save normalised, and only an uploaded shot's edit is marked for Visualizer`() {
        plant(
            listOf(
                StoredShot(id = "local", completedAtMs = 2_000, durationMs = 28_000),
                StoredShot(id = "up", completedAtMs = 1_000, durationMs = 28_000, visualizerId = "v-1"),
            ),
        )
        val vm = vm()
        vm.setShotTags("local", listOf("  dial-in ", "kenya, washed", "dial-in"))
        vm.setShotTags("up", listOf("kenya"))
        VmHarness.idle()
        val rows = VmHarness.rows(vm).associateBy { it.id }
        assertEquals(listOf("dial-in", "kenya", "washed"), rows.getValue("local").tags)
        assertEquals(listOf("kenya"), rows.getValue("up").tags)
        val viz = vm.visualizer
        assertTrue(!viz.hasPendingEdit("local"), "never uploaded: nothing owed")
        assertTrue(viz.hasPendingEdit("up"), "uploaded: the tag edit waits for Visualizer")
    }

    @Test
    fun `the field adds on Done, removes a chip, and suggests other shots' tags`() {
        var tags by mutableStateOf(listOf("dial-in"))
        compose.setContent {
            CremaTheme { ShotTagsField(tags, suggestions = listOf("dial-in", "kenya", "washed"), onChange = { tags = it }) }
        }
        // A suggestion the shot already has isn't offered.
        compose.onAllNodesWithText("dial-in").assertCountEquals(1)
        compose.onNodeWithText("kenya").performClick()
        compose.waitForIdle()
        assertEquals(listOf("dial-in", "kenya"), tags)
        compose.onNodeWithTag(SHOT_TAGS_INPUT_TAG).performTextInput("Light roast")
        compose.onNodeWithTag(SHOT_TAGS_INPUT_TAG).performImeAction()
        compose.waitForIdle()
        assertEquals(listOf("dial-in", "kenya", "Light roast"), tags)
        compose.onNodeWithText("dial-in").performClick()
        compose.waitForIdle()
        assertEquals(listOf("kenya", "Light roast"), tags)
    }
}
