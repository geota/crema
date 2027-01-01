package coffee.crema.ui

import android.app.Application
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.lifecycle.ViewModelStore
import coffee.crema.beans.BeanLibrary
import coffee.crema.beans.newBean
import coffee.crema.core.BehindPoint
import coffee.crema.core.BehindShot
import coffee.crema.core.GraphBehind
import coffee.crema.core.NotificationSource
import coffee.crema.core.ShotBean
import coffee.crema.history.Stage2Rule
import coffee.crema.history.StoredShot
import coffee.crema.persist.SafeFile
import coffee.crema.ui.components.behindWords
import coffee.crema.ui.phone.PhoneBrewScreen
import coffee.crema.ui.phone.PhoneHistoryScreen
import coffee.crema.ui.screens.BrewScreen
import coffee.crema.ui.screens.HistoryScreen
import coffee.crema.ui.screens.behindLines
import coffee.crema.ui.screens.shotChartXMaxSec
import coffee.crema.ui.theme.CremaTelemetryColors
import coffee.crema.ui.theme.CremaTheme
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** The earlier shot behind Brew's graph and "Use this" in History, over a real VM, history.db and core. */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35], qualifiers = "w1280dp-h800dp-land")
class BehindGraphVmTest {
    @get:Rule val compose = createComposeRule()
    @get:Rule val stage2 = Stage2Rule(enabled = true)
    private val viewModels = ViewModelStore()
    private lateinit var vm: MainViewModel
    private val now = System.currentTimeMillis()

    @Before fun open() = SafeFile.openAllForTest()

    @After fun close() = VmHarness.end(viewModels)

    private fun own(id: String, grams: Float, hoursAgo: Int, profile: String, bag: String? = "bag-a") = stepsShot(id).copy(
        completedAtMs = now - hoursAgo * 3_600_000L, yieldG = grams, profileId = profile, profileName = "Example profile",
        bean = bag?.let { ShotBean(beanId = it, name = "Sample Lot", roasterName = "Example Roaster") },
    )

    private lateinit var first: String
    private lateinit var second: String

    /** Brew on two bags and the first built-in profile, with [shots] in the history. */
    private fun start(shots: () -> List<StoredShot>) {
        fun bag(id: String, name: String) = newBean(name, null, null, null, 0L).copy(id = id)
        File(VmHarness.app().filesDir, "beanLibrary.json").writeText(
            coreJson.encodeToString(BeanLibrary.serializer(), BeanLibrary(listOf(bag("bag-a", "Sample Lot"), bag("bag-b", "Other Lot")), emptyList(), "bag-a")),
        )
        vm = VmHarness.build(viewModels)
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.idleUntil("the recipe boot") { VmHarness.library(vm).recipeRouteReadyNow }
        val espresso = vm.ui.value.profiles.filter { it.beverageType == null || it.beverageType == "espresso" }
        first = espresso[0].id
        second = espresso[1].id
        pick(first)
        save(shots())
    }

    private fun save(shots: List<StoredShot>) {
        assertTrue(runBlocking { VmHarness.library(vm).historyStoreForTest.save(shots) })
        VmHarness.idleUntil("the rows") { shots.all { s -> VmHarness.rows(vm).any { it.id == s.id } } }
    }

    private fun pick(profile: String) {
        vm.setActiveProfile(profile)
        VmHarness.settleCup(vm)
    }

    private fun behind(id: String?) = VmHarness.idleUntil("$id behind the graph, not ${vm.behindShot.value?.id}") { vm.behindShot.value?.id == id }

    /** Nothing reads on: what is behind the graph stays [id]. */
    private fun staysBehind(id: String?) {
        repeat(20) {
            VmHarness.idle()
            Thread.sleep(10) // sleep-ok: nothing should happen, so there is no state to wait for
        }
        assertEquals(id, vm.behindShot.value?.id)
    }

    private fun stop() {
        val at = android.os.SystemClock.elapsedRealtime().toULong()
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onNotification(NotificationSource.DE1_STATE, byteArrayOf(2, 0), at))
        VmHarness.idleUntil("the shot's end") { !VmHarness.ownState(vm).shotInProgress }
    }

    @Test fun `each choice, before, during and after a shot`() {
        start { listOf(own("older", 41f, 50, first), own("last", 32f, 3, first), own("else", 27f, 1, second)) }
        staysBehind(null)
        vm.setGraphBehind(GraphBehind.Last)
        behind("last")
        assertTrue(assertNotNull(vm.behindShot.value).points.size > 5, "its curve, read from its samples")
        vm.setGraphBehind(GraphBehind.Marked)
        behind(null)

        // "Use this" puts it there from any choice; its way back leaves the setting alone.
        vm.setGraphBehind(GraphBehind.Off)
        VmHarness.awaitJob("the mark", vm.markToMatch("older", true))
        behind("older")
        assertEquals(GraphBehind.Marked, vm.ui.value.graphBehind)

        // A shot keeps what it started with, whatever is saved meanwhile.
        vm.setGraphBehind(GraphBehind.Last)
        behind("last")
        VmHarness.startShot(vm)
        save(listOf(own("newest", 29f, 0, first)))
        staysBehind("last")
        vm.setGraphBehind(GraphBehind.Marked)
        behind("older")
        vm.setGraphBehind(GraphBehind.Off)
        behind(null)
        vm.setGraphBehind(GraphBehind.Last)
        behind("last")
        stop()
        // No sample came, so the graph is the ready one again: the next shot's.
        behind("newest")

        VmHarness.awaitJob("its way back", vm.markToMatch("older", false))
        assertEquals(GraphBehind.Last, vm.ui.value.graphBehind)
    }

    @Test fun `another profile, another coffee, a delete and a pour-over`() {
        start { listOf(own("one", 32f, 3, first), own("two", 27f, 1, second)) }
        vm.setGraphBehind(GraphBehind.Last)
        behind("one")
        pick(second)
        behind("two")
        vm.setActiveBean("bag-b")
        behind(null)
        vm.setActiveBean("bag-a")
        behind("two")
        vm.deleteShot("two")
        behind(null)
        pick(first)
        behind("one")
        val pour = """{"v":1,"id":"recipe:pour","name":"Example pour-over","brew":{"method":"pourover","doseG":15,"water":{"mode":"grams","value":250}},
            "steps":[{"id":"s_pour0001","kind":"pour","target":{"mode":"total","g":250}}],"createdAt":1,"updatedAt":1}"""
        assertNotNull(VmHarness.guidedBrew(vm).docEdits.store(pour))
        vm.pickRecipe("recipe:pour")
        compose.setContent { CremaTheme { BrewScreen(vm, onNav = {}, onConnect = {}) } }
        compose.waitForIdle()
        compose.onNodeWithTag("behind-label").assertDoesNotExist()
    }

    private fun label(phone: Boolean, words: String) {
        start { listOf(own("last", 36f, 3, first)) }
        vm.setGraphBehind(GraphBehind.Last)
        behind("last")
        // The phone's graph is there only during a shot.
        VmHarness.startShot(vm)
        compose.setContent { CremaTheme { if (phone) PhoneBrewScreen(vm, onNav = {}, onConnect = {}) else BrewScreen(vm, onNav = {}, onConnect = {}) } }
        compose.waitUntil(10_000) { VmHarness.idle(); compose.onAllNodesWithTag("behind-label").fetchSemanticsNodes().size == 1 }
        val shown = assertNotNull(behindWords(assertNotNull(vm.behindShot.value), "g", System.currentTimeMillis()))
        assertTrue(words in (if (phone) shown.short else shown.long), "$shown")
        compose.onNodeWithTag("behind-label").performClick()
        val choice = { text: String -> compose.onNode(hasText(text) and hasAnyAncestor(hasTestTag("behind-choices"))) }
        choice("Last shot").assertIsSelected()
        choice("Nothing").performClick()
        compose.waitUntil(10_000) { VmHarness.idle(); compose.onAllNodesWithTag("behind-label").fetchSemanticsNodes().isEmpty() }
        assertEquals(GraphBehind.Off, vm.ui.value.graphBehind)
        compose.onNodeWithTag("behind-choices").assertDoesNotExist()
    }

    @Test fun `the tablet's label says which shot, and opens the choice`() = label(phone = false, words = "36.0 g in 24 s")

    @Test @Config(qualifiers = "w411dp-h891dp") fun `the phone's label says which shot, and opens the choice`() = label(phone = true, words = "36.0 g · 24 s")

    private fun useThis(phone: Boolean) {
        start { listOf(own("mine", 36f, 30, first), own("none", 36f, 40, first).copy(profileId = null)) }
        VmHarness.onMain("open it") { vm.openShotInHistory("mine") }
        compose.setContent {
            CompositionLocalProvider(LocalListMemory provides remember { ListMemory() }) {
                CremaTheme { if (phone) PhoneHistoryScreen(vm, {}, {}) else HistoryScreen(vm, {}, {}) }
            }
        }
        fun rows() = compose.onAllNodesWithTag("shot-to-match").fetchSemanticsNodes().size
        compose.waitUntil(10_000) { VmHarness.idle(); rows() == 1 }
        fun button(text: String) = compose.onNode(hasText(text) and hasClickAction() and hasAnyAncestor(hasTestTag("shot-to-match")))
        val history = VmHarness.library(vm).historyStoreForTest
        history.recipeHeadPending = { true }
        button("Use this").performScrollTo().performClick()
        compose.waitUntil(10_000) { VmHarness.idle(); "Couldn't change the shot to match. Try again." in vm.ui.value.userMessages }
        history.recipeHeadPending = { false }
        assertNull(vm.ui.value.graphBehind)
        button("Use this").assert(androidx.compose.ui.test.hasContentDescription("Use this as the shot to match")).performClick()
        compose.waitUntil(10_000) { VmHarness.idle(); "mine" in vm.matchMarks.value && compose.onAllNodes(hasText("In use")).fetchSemanticsNodes().size == 1 }
        assertEquals(GraphBehind.Marked, vm.ui.value.graphBehind)
        button("In use").assertIsSelected().assert(androidx.compose.ui.test.hasContentDescription("Stop using this as the shot to match"))
        compose.onNode(hasText("For Sample Lot, Example profile") and hasAnyAncestor(hasTestTag("shot-to-match"))).assertExists()
        button("In use").performClick()
        compose.waitUntil(10_000) { VmHarness.idle(); vm.matchMarks.value.isEmpty() && compose.onAllNodes(hasText("Use this")).fetchSemanticsNodes().size == 1 }
        assertEquals(GraphBehind.Marked, vm.ui.value.graphBehind)
        // A shot with no profile can't be matched.
        VmHarness.onMain("open the other") { vm.openShotInHistory("none") }
        compose.waitUntil(10_000) { VmHarness.idle(); rows() == 0 }
    }

    @Test fun `the tablet's Use this, a failure, its way back and a shot it isn't offered for`() = useThis(phone = false)

    @Test @Config(qualifiers = "w411dp-h891dp") fun `the phone's Use this, a failure and its way back`() = useThis(phone = true)

    @Test fun `only the earlier shot's length counts, and each line goes with its own toggle`() {
        val live = stepsShot("live").samples.take(50)
        val earlier = BehindShot("a", 1, 36f, 38_000u, (0..38).map { BehindPoint((it * 1000).toUInt(), 14f, 13f, if (it == 20) null else 150f) })
        assertEquals(20f, shotChartXMaxSec(live, live = true))
        assertEquals(40f, shotChartXMaxSec(live, live = true, earlier))
        val lines = behindLines(earlier, setOf("pressure", "weight", "headTemp"), CremaTelemetryColors())
        assertEquals(listOf("pressure", "weight"), lines.map { it.channel })
        assertEquals(15f to null, lines[1].points[0].second to lines[1].points[20].second)
        assertEquals(emptyList(), behindLines(null, setOf("pressure"), CremaTelemetryColors()))
    }
}
