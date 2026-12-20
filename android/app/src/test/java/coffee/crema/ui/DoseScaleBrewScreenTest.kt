package coffee.crema.ui

import android.app.Application
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.lifecycle.ViewModelStore
import coffee.crema.ble.ScaleBleManager
import coffee.crema.core.DeviceRole
import coffee.crema.core.NotificationSource
import coffee.crema.core.RunPhase
import coffee.crema.history.Stage2Rule
import coffee.crema.persist.SafeFile
import coffee.crema.ui.phone.PhoneBrewScreen
import coffee.crema.ui.recipes.RecipeDocEditorSheet
import coffee.crema.ui.recipes.RecipeDocOwner
import coffee.crema.ui.screens.BrewScreen
import coffee.crema.ui.theme.CremaTheme
import org.junit.After
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertTrue

/**
 * A hand brew on the dose scale (#877, DECISIONS X48 and X51), over a real VM
 * and the real core: the choice in the editor, the ready card, the run's
 * tile, and what the runner says when that scale drops. The scale's link is
 * set by hand; its readings are Bookoo frames through the core.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35], qualifiers = "w1280dp-h800dp-land")
class DoseScaleBrewScreenTest {
    @get:Rule val compose = createComposeRule()
    @get:Rule val stage2 = Stage2Rule(enabled = true)

    private val store = ViewModelStore()

    @Before fun open() = SafeFile.openAllForTest()

    @After fun tearDown() = VmHarness.end(store)

    private var clock = 0uL

    private fun edit(vm: MainViewModel, f: (MainUiState) -> MainUiState) {
        val field = MainViewModel::class.java.getDeclaredField("_ui").apply { isAccessible = true }
        (field.get(vm) as UiStore).update(f)
    }

    private fun session(): MainViewModel {
        VmHarness.boot = AppBootKind.Recipes
        val vm = VmHarness.build(store)
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.idleUntil("the recipe boot") { VmHarness.library(vm).recipeRouteReadyNow }
        clock = android.os.SystemClock.elapsedRealtime().toULong()
        return vm
    }

    /** A pour-over on [on], stored and picked on Brew. */
    private fun recipe(vm: MainViewModel, on: String): String {
        fun pour(id: String, g: Int) = """{"id":"$id","kind":"pour","target":{"mode":"total","g":$g}}"""
        val doc = """{"v":1,"id":"recipe:example-hand","name":"Example pour-over","weighOn":"$on",""" +
            """"steps":[${pour("s_pour0001", 50)},${pour("s_pour0002", 150)}],"createdAt":1,"updatedAt":1}"""
        val id = assertNotNull(VmHarness.guidedBrew(vm).docEdits.store(doc))
        vm.pickRecipe(id)
        VmHarness.idle()
        return id
    }

    /** The dose scale's link, on the shell and in the core. */
    private fun link(vm: MainViewModel, up: Boolean) {
        val bridge = VmHarness.bridge(vm)
        if (up) assertNotNull(bridge.connectDoseScale("BOOKOO_SC", emptyList()))
        else VmHarness.applyCoreOutput(vm, bridge.disconnectDoseScale())
        val state = if (up) ScaleBleManager.State.READY else ScaleBleManager.State.DISCONNECTED
        edit(vm) { it.copy(scales = it.scales.copy(doseScale = it.doseScale.copy(link = state))) }
        settle(vm)
    }

    /** The dose scale, or [source]'s, reads [g] grams for half a second. */
    private fun weigh(vm: MainViewModel, g: Double, source: NotificationSource = NotificationSource.DOSE_SCALE_WEIGHT) {
        val c = (g * 100).toInt()
        val p = ByteArray(20)
        intArrayOf(0x03, 0x0B, 0, 0, 0, 0, '+'.code, c shr 16 and 0xFF, c shr 8 and 0xFF, c and 0xFF).forEachIndexed { i, b -> p[i] = b.toByte() }
        p[19] = p.take(19).fold(0) { a, b -> a xor b.toInt() }.toByte()
        repeat(5) {
            clock += 100uL
            VmHarness.applyCoreOutput(vm, VmHarness.bridge(vm).onNotification(source, p, clock))
            VmHarness.advance(100)
        }
        settle(vm)
    }

    private fun settle(vm: MainViewModel) {
        VmHarness.settleCup(vm)
        VmHarness.advance(RecipeRunController.FEED_INTERVAL_MS + 50)
        VmHarness.idleUntil("the runner settled") { VmHarness.library(vm).recipeInputSettled }
        compose.waitForIdle()
    }

    private fun inside(tag: String, text: String) =
        compose.onNode(hasText(text, substring = true) and hasAnyAncestor(hasTestTag(tag)), useUnmergedTree = true)

    private fun shown(tag: String) = compose.onNodeWithTag(tag, useUnmergedTree = true)

    /** How many of the tile's figures (weight, flow) read "no reading". */
    private fun dashes(n: Int, tag: String = "recipe-run-dose") = compose.onAllNodes(hasText("—") and hasAnyAncestor(hasTestTag(tag)), useUnmergedTree = true).assertCountEquals(n)

    /** The ready card, the pour, the drop, and both ways back. */
    private fun brews(vm: MainViewModel) {
        // Not connected: the card says so, and there is nothing to tare.
        compose.onNodeWithText("Tap Start when you pour").assertExists()
        compose.onNodeWithText("The dose scale isn\u2019t connected. Connect it, or start now and tap Next yourself.").assertExists()
        shown("recipe-ready-dose-tare").assertDoesNotExist()
        link(vm, up = true)
        weigh(vm, 12.5)
        inside("recipe-ready-dose", "12.5 g").assertExists()
        shown("recipe-ready-dose-tare").assertExists()
        // Beans on it start nothing.
        assertTrue(VmHarness.ownState(vm).recipeRun.view?.phase != RunPhase.Running)

        weigh(vm, 0.0)
        compose.onNodeWithTag("recipe-main").performClick()
        VmHarness.idleUntil("the run started") { VmHarness.ownState(vm).recipeRun.view?.phase == RunPhase.Running }
        weigh(vm, 30.0)
        inside("recipe-run-dose", "DOSE SCALE").assertExists()
        inside("recipe-run-dose", "30.0").assertExists()
        inside("recipe-run-dose", "target 50.0 g").assertExists()
        shown("recipe-scale-note").assertDoesNotExist()
        // It goes quiet, still linked: neither its weight nor its flow is now.
        dashes(0)
        VmHarness.applyCoreOutput(vm, """{"events":[{"type":"DoseScaleStale"}],"commands":[]}""")
        compose.waitForIdle()
        dashes(2)
        weigh(vm, 30.0)

        link(vm, up = false)
        inside("recipe-scale-note", "Dose scale lost at 30 g. The brew goes on, and Crema keeps trying to reconnect. If it isn\u2019t back by 50 g, tap Next.").assertExists()
        inside("recipe-run-dose", "30.0").assertDoesNotExist()
        shown("recipe-step-clock").assertDoesNotExist()

        link(vm, up = true)
        weigh(vm, 42.0)
        inside("recipe-scale-note", "The dose scale is back.").assertExists()
        inside("recipe-run-dose", "42.0").assertExists()
        shown("recipe-step-clock").assertExists()

        link(vm, up = false)
        link(vm, up = true)
        weigh(vm, 0.4)
        inside("recipe-scale-note", "The dose scale came back at 0 g. It read 42 g before, so its weights are off for this brew. Tap Next yourself at each step.").assertExists()
    }

    @Test
    fun `tablet Brew weighs a hand brew on the dose scale`() {
        val vm = session()
        recipe(vm, "doseScale")
        compose.setContent { CremaTheme { BrewScreen(vm, onNav = {}, onConnect = {}) } }
        settle(vm)
        brews(vm)
    }

    @Test
    @Config(qualifiers = "w411dp-h1200dp")
    fun `phone Brew weighs a hand brew on the dose scale`() {
        val vm = session()
        recipe(vm, "doseScale")
        compose.setContent { CremaTheme { PhoneBrewScreen(vm, onNav = {}, onConnect = {}) } }
        settle(vm)
        brews(vm)
    }

    /** Beans on the dose scale: the card's pours follow them, and Start runs those (#861). */
    private fun weighsTheBeans(vm: MainViewModel) {
        val pours = { listOf("to 49 g", "to 270 g") }
        shown("recipe-brew-note").assertDoesNotExist()
        inside("recipe-run-ready", "to 45 g").assertExists()
        link(vm, up = true)
        repeat(3) { weigh(vm, 16.2) }
        compose.onNodeWithText("Coffee 16.2 g weighed for this cup. Targets \u00d7 1.08 from the recipe\u2019s 15 g: bloom 49 g, total 270 g.").assertExists()
        pours().forEach { inside("recipe-run-ready", it).assertExists() }
        compose.onNodeWithTag("recipe-main").performClick()
        VmHarness.idleUntil("the run started") { VmHarness.ownState(vm).recipeRun.view?.phase == RunPhase.Running }
        val view = VmHarness.ownState(vm).recipeRun.view!!
        assertEquals(pours(), view.steps.map { it.primary })
        assertEquals(coffee.crema.core.CupDoseFrom.Scale, view.brew?.doseFrom)
    }

    /** 15 g at 1:16.667, in a bloom and a pour. */
    private fun ratioRecipe(vm: MainViewModel) {
        val doc = """{"v":1,"id":"recipe:example-ratio","name":"Example V60","createdAt":1,"updatedAt":1,""" +
            """"brew":{"method":"pourover","doseG":15,"water":{"mode":"ratio","value":16.667}},"steps":[""" +
            """{"id":"s_bloom001","kind":"bloom","advance":"manual","target":{"mode":"total","g":45}},""" +
            """{"id":"s_pour0001","kind":"pour","advance":"manual","target":{"mode":"total","g":250}}]}"""
        vm.pickRecipe(assertNotNull(VmHarness.guidedBrew(vm).docEdits.store(doc)))
        VmHarness.idle()
    }

    @Test
    fun `tablet Brew follows the beans weighed for a hand brew`() {
        val vm = session()
        ratioRecipe(vm)
        compose.setContent { CremaTheme { BrewScreen(vm, onNav = {}, onConnect = {}) } }
        settle(vm)
        weighsTheBeans(vm)
    }

    @Test
    @Config(qualifiers = "w411dp-h1200dp")
    fun `phone Brew follows the beans weighed for a hand brew`() {
        val vm = session()
        ratioRecipe(vm)
        compose.setContent { CremaTheme { PhoneBrewScreen(vm, onNav = {}, onConnect = {}) } }
        settle(vm)
        weighsTheBeans(vm)
    }

    /** The Weight tile is the brew scale's, whatever the dose scale does; nothing here speaks of that one. */
    private fun brewsOnTheBrewScale(vm: MainViewModel) {
        val bridge = VmHarness.bridge(vm)
        assertNotNull(bridge.connectScale("BOOKOO_SC", emptyList()))
        cupLink(vm, ScaleBleManager.State.READY)
        link(vm, up = true)
        shown("recipe-run-ready").assertExists()
        shown("recipe-ready-dose").assertDoesNotExist()
        weigh(vm, 0.0, NotificationSource.SCALE_WEIGHT)
        compose.onNodeWithTag("recipe-main").performClick()
        VmHarness.idleUntil("the run started") { VmHarness.ownState(vm).recipeRun.view?.phase == RunPhase.Running }
        weigh(vm, 90.0)
        // The core smooths this scale's weight: let it settle.
        repeat(4) { weigh(vm, 30.0, NotificationSource.SCALE_WEIGHT) }
        inside("recipe-run-weight", "WEIGHT").assertExists()
        inside("recipe-run-weight", "30.0").assertExists()
        inside("recipe-run-weight", "target 50.0 g").assertExists()
        dashes(0, "recipe-run-weight")
        link(vm, up = false)
        shown("recipe-run-dose").assertDoesNotExist()
        shown("recipe-scale-note").assertDoesNotExist()
        inside("recipe-run-weight", "30.0").assertExists()
        // Quiet, then gone: no weight and no flow.
        VmHarness.applyCoreOutput(vm, """{"events":[{"type":"ScaleStale"}],"commands":[]}""")
        compose.waitForIdle()
        dashes(2, "recipe-run-weight")
        weigh(vm, 31.0, NotificationSource.SCALE_WEIGHT)
        dashes(0, "recipe-run-weight")
        cupLink(vm, ScaleBleManager.State.DISCONNECTED)
        dashes(2, "recipe-run-weight")
    }

    private fun cupLink(vm: MainViewModel, state: ScaleBleManager.State) {
        edit(vm) { it.copy(scales = it.scales.copy(cupScale = it.cupScale.copy(state = state))) }
        settle(vm)
    }

    @Test
    fun `tablet Brew shows the brew scale's weight during its run`() {
        val vm = session()
        recipe(vm, "cupScale")
        compose.setContent { CremaTheme { BrewScreen(vm, onNav = {}, onConnect = {}) } }
        brewsOnTheBrewScale(vm)
    }

    @Test
    @Config(qualifiers = "w411dp-h1200dp")
    fun `phone Brew shows the brew scale's weight during its run`() {
        val vm = session()
        recipe(vm, "cupScale")
        compose.setContent { CremaTheme { PhoneBrewScreen(vm, onNav = {}, onConnect = {}) } }
        brewsOnTheBrewScale(vm)
    }

    @Test
    fun `the editor asks which scale only where there is a choice`() {
        val vm = session()
        val id = recipe(vm, "cupScale")
        vm.editRecipeDoc(RecipeDocOwner.PROFILES, id)
        compose.setContent { CremaTheme { RecipeDocEditorSheet(vm, owner = RecipeDocOwner.PROFILES) } }
        compose.waitForIdle()
        // No dose scale: today's editor.
        shown("recipe-doc-weigh-on").assertDoesNotExist()
        edit(vm) { it.copy(scales = it.scales.copy(doseScale = it.doseScale.copy(rememberedAddress = "AA:BB:CC:DD:EE:02"))) }
        compose.waitForIdle()
        compose.onNodeWithText("Brew scale").performScrollTo().assertIsSelected()
        compose.onNodeWithText("Dose scale").performClick()
        compose.waitForIdle()
        assertEquals(DeviceRole.DoseScale, vm.recipeDocEdit.value!!.view.weighOn)
        // The recipe uses it, so the row stays when the scale is forgotten.
        edit(vm) { it.copy(scales = it.scales.copy(doseScale = it.doseScale.copy(rememberedAddress = null))) }
        compose.waitForIdle()
        compose.onNodeWithText("Dose scale").assertIsSelected()
        compose.onNodeWithTag("recipe-doc-save").performClick()
        compose.waitForIdle()
        VmHarness.idle()
        assertEquals(DeviceRole.DoseScale, vm.recipeWeighsOn(id))
        // A step that needs the machine takes the choice away.
        vm.editRecipeDoc(RecipeDocOwner.PROFILES, id)
        compose.waitForIdle()
        shown("recipe-doc-weigh-on").assertExists()
        compose.onNodeWithTag("recipe-doc-add-shot").performScrollTo().performClick()
        compose.waitForIdle()
        shown("recipe-doc-weigh-on").assertDoesNotExist()
    }
}
