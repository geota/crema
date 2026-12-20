package coffee.crema.ui

import android.app.Application
import android.os.SystemClock
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.hasTextExactly
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.unit.dp
import androidx.lifecycle.ViewModelStore
import coffee.crema.ble.De1BleManager
import coffee.crema.ble.ScaleBleManager
import coffee.crema.core.NotificationSource
import coffee.crema.core.RunActionKind
import coffee.crema.core.StepStatus
import coffee.crema.history.Stage2Rule
import coffee.crema.persist.SafeFile
import coffee.crema.ui.phone.PhoneBrewScreen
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
import kotlin.test.assertNotEquals
import kotlin.test.assertNotNull
import kotlin.test.assertTrue

/**
 * A recipe's Shot step on Brew (#856, X56), both layouts, over a real VM and
 * the real core: the espresso page with the recipe's steps while the shot
 * starts and runs, then the step page, with the curve on a tablet.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35], qualifiers = "w1280dp-h800dp-land")
class RecipeShotPageTest {
    @get:Rule val compose = createComposeRule()
    @get:Rule val stage2 = Stage2Rule(enabled = true)

    private val store = ViewModelStore()

    @Before fun open() = SafeFile.openAllForTest()

    @After fun tearDown() = VmHarness.end(store)

    private lateinit var vm: MainViewModel
    private lateinit var id: String
    private val ui get() = VmHarness.ownState(vm)
    private val run get() = ui.recipeRun

    private fun hand(id: String, label: String) = """{"id":"$id","kind":"instruction","label":"$label","body":"$label"}"""

    /** Brew on a linked DE1 without group head controls, with a recipe of [steps] picked. */
    private fun brew(phone: Boolean, steps: (shot: (String, Int) -> String) -> List<String>) {
        VmHarness.boot = AppBootKind.Recipes
        vm = VmHarness.build(store)
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.idleUntil("the recipe boot") { VmHarness.library(vm).recipeRouteReadyNow }
        feed(NotificationSource.DE1_STATE, byteArrayOf(2, 0))
        feed(NotificationSource.DE1_MMR_READ, ByteArray(20).also { it[1] = 0x80.toByte(); it[2] = 0x38; it[3] = 0x1C })
        // The steps pull another profile than the picked one, to other targets than either's.
        val held = ui.profiles.first { it.id != ui.activeProfileId }.id
        val shot = { sid: String, y: Int ->
            """{"id":"$sid","kind":"shot","profile":{"type":"profile","id":"$held","name":"Example"},"doseG":17,"yieldTarget":{"mode":"grams","value":$y}}"""
        }
        id = assertNotNull(VmHarness.guidedBrew(vm).docEdits.store("""{"v":1,"id":"recipe:example-drink","name":"Example drink","steps":[${steps(shot).joinToString(",")}],"createdAt":1,"updatedAt":1}"""))
        VmHarness.idle()
        vm.pickRecipe(id)
        VmHarness.idle()
        (MainViewModel::class.java.getDeclaredField("_ui").apply { isAccessible = true }.get(vm) as UiStore)
            .update { it.copy(bleState = De1BleManager.State.READY) }
        compose.setContent { CremaTheme { if (phone) PhoneBrewScreen(vm, onNav = {}, onConnect = {}) else BrewScreen(vm, onNav = {}, onConnect = {}) } }
        compose.waitForIdle()
    }

    private fun feed(source: NotificationSource, bytes: ByteArray) {
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onNotification(source, bytes, SystemClock.elapsedRealtime().toULong()))
        settle()
    }

    private fun settle() {
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
    }

    private fun de1(state: Int, sub: Int) {
        feed(NotificationSource.DE1_STATE, byteArrayOf(state.toByte(), sub.toByte()))
        compose.waitForIdle()
    }

    private fun arm() {
        // The core refuses it while the last shot settles.
        VmHarness.idleUntil("armed") { VmHarness.onMain("arm") { vm.recipeRun.arm(id) } }
        compose.waitForIdle()
    }

    /** The foot's Start, until the core starts the shot. */
    private fun start() {
        compose.onNodeWithTag("recipe-main").performClick()
        VmHarness.idleUntil("the shot is starting") { ui.shotStarting }
        settle()
        compose.waitForIdle()
    }

    /** A shot of 20 s, long enough for the core to keep. */
    private fun pour() {
        de1(4, 4)
        de1(4, 5)
        repeat(80) {
            VmHarness.advance(250)
            feed(NotificationSource.DE1_SHOT_SAMPLE, ByteArray(19).also { b -> b[0] = (it / 2).toByte(); b[2] = 0x60; b[4] = 0x20; b[8] = 0x5C; b[11] = 0x5D })
        }
        compose.waitForIdle()
    }

    private fun there(tag: String) = compose.onAllNodesWithTag(tag).fetchSemanticsNodes().isNotEmpty()

    private fun shotPage(at: String) {
        compose.onNodeWithTag("recipe-shot-steps").assertIsDisplayed()
        assertTrue(!there("recipe-run-card") && !there("recipe-run-clock") && !there("recipe-run-ready"), "$at: not the step page")
        compose.onNodeWithTag("recipe-stop").assertTextContains("Stop")
    }

    private fun stepPage(at: String, curve: Boolean) {
        assertTrue(!there("recipe-shot-steps") && there("recipe-run-card"), "$at: the step page")
        assertEquals(curve, there("recipe-curve"), "$at: the curve")
    }

    private fun seen(text: String) = assertTrue(
        compose.onAllNodesWithText(text, substring = true, ignoreCase = true, useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty(), "shows \"$text\"",
    )

    private fun shotThenWater(phone: Boolean) {
        brew(phone) { shot -> listOf(shot("s_shot0001", 31), hand("s_serve001", "Serve")) }
        assertNotEquals(31f, ui.activeProfile()?.yieldOut)
        arm()
        assertTrue(there("recipe-run-ready"))
        start()
        shotPage("starting")
        // The step's own targets from the start, not the picked profile's.
        val targets = { if (phone) seen("/ 31.0 g") else { seen("target 31.0 g"); seen("target 1:1.8"); seen("/ 31.0") } }
        targets()
        assertEquals(31f, ui.stopTargets?.weightConfiguredG)
        seen("Ready")
        pour()
        shotPage("pouring")
        targets()
        seen("Extraction")
        // The current row: its number and NOW; the profile's name too where there is room.
        fun inRow(text: String) = compose.onAllNodes(hasTextExactly(text) and hasAnyAncestor(hasTestTag("recipe-run-step-current")), useUnmergedTree = true)
            .fetchSemanticsNodes().size
        for (text in listOf("1", "Shot  17 → 31 g", "NOW")) assertEquals(1, inRow(text), text)
        assertEquals(if (phone) 0 else 1, inRow(assertNotNull(run.view!!.steps.first().secondary)), "the profile")
        de1(2, 0)
        assertEquals(StepStatus.Done, run.view!!.steps.first().status)
        stepPage("after the shot", curve = !phone)
        // Another flow on a later step: its curve stays.
        de1(6, 5)
        stepPage("hot water", curve = !phone)
        de1(2, 0)
        vm.recipeAct(RunActionKind.Next)
        VmHarness.idleUntil("the recipe ended") { !run.live }
        compose.waitForIdle()
        assertTrue(!there("recipe-curve"), "the curve goes with the recipe")
    }

    @Test
    fun `on the tablet a recipe's shot is on the espresso page, and its curve stays until the recipe ends`() = shotThenWater(phone = false)

    @Test
    @Config(qualifiers = "w411dp-h891dp")
    fun `on the phone a recipe's shot is on the espresso page, then the step page without its curve`() = shotThenWater(phone = true)

    @Test
    @Config(qualifiers = "w411dp-h891dp")
    fun `on the phone two steps show, following the current one, and the whole chart fits`() {
        brew(phone = true) { shot -> listOf(hand("s_one00001", "Warm"), hand("s_two00001", "Grind"), shot("s_shot0001", 31), hand("s_serve001", "Serve"), hand("s_tidy0001", "Tidy")) }
        arm()
        compose.onNodeWithTag("recipe-main").performClick()
        VmHarness.idleUntil("running") { run.live }
        for (next in listOf("s_two00001", "s_shot0001")) {
            vm.recipeAct(RunActionKind.Next)
            VmHarness.idleUntil(next) { run.view?.current == next }
        }
        compose.waitForIdle()
        // Waiting for its Start, the Shot step is on the step page.
        stepPage("before the shot", curve = false)
        start()
        pour()
        shotPage("pouring")
        fun line(text: String) = compose.onNode(hasText(text, substring = true) and hasAnyAncestor(hasTestTag("recipe-shot-steps")), useUnmergedTree = true)
        line("Shot  17 → 31 g").assertIsDisplayed()
        line("NOW").assertIsDisplayed()
        line("Serve").assertIsDisplayed()
        for (gone in listOf("Grind", "Tidy")) assertTrue(runCatching { line(gone).assertIsDisplayed() }.isFailure, "$gone is out of view")
        val chart = compose.onNodeWithTag("running-chart").getUnclippedBoundsInRoot()
        val foot = compose.onNodeWithTag("recipe-stop").getUnclippedBoundsInRoot()
        assertTrue(chart.bottom <= foot.top, "the chart ends above Stop: $chart, $foot")
        assertTrue(chart.bottom - chart.top >= 100.dp, "room for its axes: $chart")
    }

    /** A shot from the group head with no run armed: the recipe's steps, none current. */
    private fun groupHead(phone: Boolean) {
        brew(phone) { shot -> listOf(shot("s_shot0001", 31), hand("s_serve001", "Serve")) }
        // An earlier run's shot had the step's targets.
        arm()
        start()
        pour()
        de1(2, 0)
        // End is refused as busy while the shot is still being saved.
        VmHarness.idleUntil("the shot is saved") { VmHarness.library(vm).recipeInputSettled }
        VmHarness.onMain("ended") { vm.recipeRun.act(RunActionKind.End) }
        VmHarness.idleUntil("the recipe ended") { !run.armedOrLive }
        val own = assertNotNull(ui.activeProfile()).yieldOut
        pour()
        assertTrue(!run.armedOrLive)
        shotPage("from the group head")
        seen("Serve")
        assertTrue(!there("recipe-run-step-current"), "no step is current")
        // The DE1 pulls the picked profile, so these are its targets.
        seen(if (phone) "/ %.1f g".format(own) else "target %.1f g".format(own))
        de1(2, 0)
        compose.waitForIdle()
        assertTrue(!there("recipe-shot-steps") && !there("recipe-curve"), "its page is back")
    }

    @Test
    fun `a group-head shot with no run armed is on the espresso page on the tablet`() = groupHead(phone = false)

    @Test
    @Config(qualifiers = "w411dp-h891dp")
    fun `a group-head shot with no run armed is on the espresso page on the phone`() = groupHead(phone = true)

    @Test
    fun `a group-head shot keeps the page of a recipe without a Shot step`() {
        brew(phone = false) { listOf(hand("s_one00001", "Warm"), hand("s_serve001", "Serve")) }
        pour()
        assertTrue(!there("recipe-shot-steps") && there("recipe-run-ready"))
    }

    /** The curve is the run's own shot's, whatever its step says. */
    @Test
    fun `a Shot step skipped shows no earlier shot's curve`() {
        brew(phone = false) { shot -> listOf(hand("s_one00001", "Warm"), shot("s_shot0001", 31), hand("s_serve001", "Serve")) }
        pour()
        de1(2, 0)
        arm()
        compose.onNodeWithTag("recipe-main").performClick()
        VmHarness.idleUntil("running") { run.live }
        vm.recipeAct(RunActionKind.Next)
        VmHarness.idleUntil("at the shot") { run.view?.current == "s_shot0001" }
        vm.recipeAct(RunActionKind.Skip)
        VmHarness.idleUntil("skipped") { run.view?.current == "s_serve001" }
        compose.waitForIdle()
        assertTrue(run.live && vm.live.value.shotTelemetry.isNotEmpty())
        stepPage("skipped", curve = false)
    }

    @Test
    fun `a start cancelled shows no earlier shot's curve, and keeps the run's own`() {
        brew(phone = false) { shot -> listOf(shot("s_shot0001", 31), shot("s_shot0002", 40), hand("s_serve001", "Serve")) }
        pour()
        de1(2, 0)
        assertTrue(vm.live.value.shotTelemetry.isNotEmpty())
        arm()
        start()
        compose.onNodeWithTag("recipe-stop").performClick()
        VmHarness.idleUntil("the start was cancelled") { !ui.shotStarting }
        compose.waitForIdle()
        assertTrue(!there("recipe-curve"), "cancelled")
        // Its own shot, then the next one's start cancelled: the first's stays.
        start()
        pour()
        de1(2, 0)
        stepPage("the first shot", curve = true)
        start()
        shotPage("the second starts")
        seen("target 40.0 g")
        compose.onNodeWithTag("recipe-stop").performClick()
        VmHarness.idleUntil("the second start was cancelled") { !ui.shotStarting }
        compose.waitForIdle()
        stepPage("the second cancelled", curve = true)
    }

    @Test
    fun `the weight tile doesn't tare during a recipe's shot, as on its step page`() {
        brew(phone = false) { shot -> listOf(shot("s_shot0001", 31)) }
        (MainViewModel::class.java.getDeclaredField("_ui").apply { isAccessible = true }.get(vm) as UiStore)
            .update { it.copy(scales = it.scales.copy(cupScale = it.cupScale.copy(state = ScaleBleManager.State.READY))) }
        fun tile() = compose.onAllNodes(hasText("WEIGHT", ignoreCase = true) and hasClickAction()).fetchSemanticsNodes().size
        vm.pickProfile(ui.activeProfileId!!)
        VmHarness.idle()
        compose.waitForIdle()
        assertEquals(1, tile(), "the espresso page's tile tares")
        vm.pickRecipe(id)
        VmHarness.idle()
        arm()
        start()
        shotPage("starting")
        assertEquals(0, tile())
    }

    @Test
    fun `a recipe without a Shot step keeps its page while a shot runs`() {
        brew(phone = false) { listOf(hand("s_one00001", "Warm"), hand("s_serve001", "Serve")) }
        arm()
        compose.onNodeWithTag("recipe-main").performClick()
        VmHarness.idleUntil("running") { run.live }
        pour()
        stepPage("a shot at the group head", curve = false)
        de1(2, 0)
        stepPage("after it", curve = false)
    }
}
