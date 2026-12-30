package coffee.crema.ui

import android.app.Application
import android.os.SystemClock
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.click
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.assertHeightIsAtLeast
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performImeAction
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.unit.dp
import androidx.lifecycle.ViewModelStore
import coffee.crema.ble.De1BleManager
import coffee.crema.core.CupDoseFrom
import coffee.crema.core.CupField
import coffee.crema.core.NotificationSource
import coffee.crema.core.RelayShotStepSet
import coffee.crema.core.RunActionKind
import coffee.crema.core.WaterFollowKind
import coffee.crema.core.YieldTarget
import coffee.crema.history.Stage2Rule
import coffee.crema.persist.SafeFile
import coffee.crema.ui.phone.PhoneBrewScreen
import coffee.crema.ui.screens.BrewScreen
import coffee.crema.ui.brewlog.LocalPressGuard
import coffee.crema.ui.components.yieldTargetLabel
import coffee.crema.ui.theme.CremaTheme
import org.junit.After
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * A recipe's one shot changed for this cup on Brew (#1494,
 * designs/recipe-this-cup), both layouts, over a real VM and the real core.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35], qualifiers = "w1280dp-h800dp-land")
class CupShotPageTest {
    @get:Rule val compose = createComposeRule()
    @get:Rule val stage2 = Stage2Rule(enabled = true)

    private val store = ViewModelStore()

    @Before fun open() = SafeFile.openAllForTest()

    @After fun tearDown() = VmHarness.end(store)

    private lateinit var vm: MainViewModel
    private lateinit var id: String
    private val ui get() = VmHarness.ownState(vm)
    private val run get() = ui.recipeRun
    private val shot get() = assertNotNull(ui.cupShot()).view

    private val hand = """{"id":"s_serve001","kind":"instruction","label":"Serve","body":"Serve"}"""
    private val steam = """{"id":"s_steam001","kind":"steam","steamS":40}"""
    private val water = """{"id":"s_water001","kind":"water","amount":{"mode":"timesShot","value":3}}"""

    private fun shotStep(sid: String = "s_shot0001"): String {
        val profile = ui.profiles.first().id
        return """{"id":"$sid","kind":"shot","profile":{"type":"profile","id":"$profile","name":"Example"},"doseG":18,"yieldTarget":{"mode":"grams","value":36}}"""
    }

    /** Brew on a linked DE1 without group head controls, with a recipe of [steps] picked. */
    /** Another page is in front of Brew. */
    private val left = androidx.compose.runtime.mutableStateOf(false)

    private fun brew(phone: Boolean, waterFollows: Boolean = false, byHand: String = "", steps: () -> List<String> = { listOf(shotStep(), hand) }) {
        vm = VmHarness.build(store)
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.idleUntil("the recipe boot") { VmHarness.library(vm).recipeRouteReadyNow }
        feed(NotificationSource.DE1_STATE, byteArrayOf(2, 0))
        feed(NotificationSource.DE1_MMR_READ, ByteArray(20).also { it[1] = 0x80.toByte(); it[2] = 0x38; it[3] = 0x1C })
        if (waterFollows) {
            // As a nightly does, on a DE1 that said what it is, with a scale under the cup.
            VmHarness.bridge(vm).setMayTryUntestedWater(true)
            for ((register, value) in listOf(0x0C to 1, 0x10 to 1359)) {
                feed(NotificationSource.DE1_MMR_READ, ByteArray(20).also { it[1] = 0x80.toByte(); it[3] = register.toByte(); it[4] = value.toByte(); it[5] = (value shr 8).toByte() })
            }
            VmHarness.bridge(vm).connectScale("BOOKOO_SC", emptyList())
            vm.setWaterAfterShot(true)
            settle()
        }
        id = assertNotNull(VmHarness.guidedBrew(vm).docEdits.store("""{"v":1,"id":"recipe:example-drink","name":"Example drink",$byHand"steps":[${steps().joinToString(",")}],"createdAt":1,"updatedAt":1}"""))
        VmHarness.idle()
        vm.pickRecipe(id)
        VmHarness.idle()
        (MainViewModel::class.java.getDeclaredField("_ui").apply { isAccessible = true }.get(vm) as UiStore)
            .update { it.copy(bleState = De1BleManager.State.READY) }
        settle()
        compose.setContent { CompositionLocalProvider(LocalPressGuard provides vm.pressGuard) { CremaTheme { if (left.value) Unit else if (phone) PhoneBrewScreen(vm, onNav = {}, onConnect = {}) else BrewScreen(vm, onNav = {}, onConnect = {}) } } }
        compose.waitForIdle()
    }

    private fun feed(source: NotificationSource, bytes: ByteArray) {
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onNotification(source, bytes, SystemClock.elapsedRealtime().toULong()))
        settle()
    }

    private fun settle() {
        VmHarness.settleCup(vm)
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
    }

    private fun shown() { settle(); compose.waitForIdle() }

    private fun de1(state: Int, sub: Int) {
        feed(NotificationSource.DE1_STATE, byteArrayOf(state.toByte(), sub.toByte()))
        compose.waitForIdle()
    }

    private fun arm() {
        VmHarness.idleUntil("armed") { VmHarness.onMain("arm") { vm.recipeRun.arm(id) } }
        shown()
    }

    private fun start() {
        VmHarness.advance(1_100)
        compose.onNodeWithTag("recipe-main").performClick()
        VmHarness.idleUntil("the shot is starting") { ui.shotStarting }
        shown()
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

    /** [source]'s scale reads [g] grams for a second and a half. */
    private fun weigh(g: Float, source: NotificationSource = NotificationSource.DOSE_SCALE_WEIGHT, readings: Int = 15) {
        val c = (g * 100).toInt()
        val p = ByteArray(20)
        intArrayOf(0x03, 0x0B, 0, 0, 0, 0, '+'.code, c shr 16 and 0xFF, c shr 8 and 0xFF, c and 0xFF).forEachIndexed { i, b -> p[i] = b.toByte() }
        p[19] = p.take(19).fold(0) { x, y -> x xor y.toInt() }.toByte()
        repeat(readings) { VmHarness.advance(100); feed(source, p) }
        shown()
    }

    /** A step's row that opens a sheet: "Change shot yield, 40 grams". */
    private val rowEdit = androidx.compose.ui.test.SemanticsMatcher("opens a step's sheet") { it.config.getOrNull(SemanticsActions.OnClick)?.label?.startsWith("Change ") == true }
    private fun rowsOpen() = compose.onAllNodes(rowEdit).fetchSemanticsNodes().isNotEmpty()

    private fun there(tag: String) = compose.onAllNodesWithTag(tag, useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty()
    private fun says(text: String) = compose.onAllNodesWithText(text, substring = true, ignoreCase = true, useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty()

    /** The button in the page by its words, wherever it has scrolled to. */
    private fun tap(text: String) {
        compose.onNodeWithText(text).performSemanticsAction(SemanticsActions.OnClick)
        shown()
    }

    private val quick = hasAnyAncestor(hasTestTag("quick-controls"))

    /** Quick Controls, by a tap on the shot's line. */
    private fun openQuick() {
        compose.onNodeWithTag("shot-dose").performSemanticsAction(SemanticsActions.OnClick)
        compose.waitForIdle()
        assertTrue(there("quick-controls"))
    }

    private fun dismiss() {
        compose.onNode(androidx.compose.ui.test.SemanticsMatcher.keyIsDefined(SemanticsActions.Dismiss)).performSemanticsAction(SemanticsActions.Dismiss)
        compose.waitForIdle()
    }

    /** Type [g] into the dose's field in Quick Controls, and leave it there. */
    private fun typing(g: String) {
        if (!there("quick-controls")) openQuick()
        compose.onNode(hasContentDescription(shot.doseLabel)).performSemanticsAction(SemanticsActions.OnClick)
        compose.waitForIdle()
        compose.onNode(hasSetTextAction() and quick).performTextReplacement(g)
    }

    /** Type [g] into the dose's field, with the keyboard's Done, and close Quick Controls unless [stay]. */
    private fun type(g: String, stay: Boolean = false) {
        typing(g)
        compose.onNode(hasSetTextAction() and quick).performImeAction()
        shown()
        if (!stay) dismiss()
    }

    private val chip = hasText("This cup", substring = true)

    /** The shot's line on the page. */
    private fun line(text: String) = compose.onNodeWithTag("shot-dose").assertTextContains(text.replace(" g", "\u00a0g"))

    /** What of the shot's line is drawn as changed: copper and italic. */
    private fun changedInLine(): List<String> {
        val text = compose.onNodeWithTag("shot-dose").fetchSemanticsNode().config[androidx.compose.ui.semantics.SemanticsProperties.Text].first()
        return text.spanStyles.filter { it.item.fontStyle == androidx.compose.ui.text.font.FontStyle.Italic }.map { text.text.substring(it.start, it.end).replace('\u00a0', ' ') }
    }

    private fun doseChanges(phone: Boolean) {
        brew(phone)
        compose.onNodeWithTag("shot-dose").assertIsDisplayed().assertHeightIsAtLeast(48.dp)
        assertEquals(shot.doseLabel, compose.onNodeWithTag("shot-dose").fetchSemanticsNode().config[SemanticsActions.OnClick].label)
        line("18 g → 36 g · 1:2")
        assertEquals(emptyList(), changedInLine())
        val start = compose.onNodeWithTag("recipe-main").getUnclippedBoundsInRoot()
        openQuick()
        assertTrue(!says("Yield follows") && !says("Back to 18 g"))
        type("20", stay = true)
        compose.onNode(chip and if (phone) hasAnyAncestor(hasTestTag("quick-controls")).not() else hasAnyAncestor(hasTestTag("header-chip")), useUnmergedTree = true).assertExists()
        assertEquals(20f to 40f, shot.doseG to shot.yieldG)
        assertTrue(says("Typed") && says("Yield follows: 40 g · 1:2") && says("20 → 40 g"), "the sheet and the row")
        line("20 g → 40 g · 1:2")
        assertEquals(listOf("20 g", "40 g"), changedInLine())
        assertEquals(start, compose.onNodeWithTag("recipe-main").getUnclippedBoundsInRoot(), "Start stays where it was")
        // Keep's place has Scale next: a double tap keeps.
        tap(assertNotNull(shot.yieldAction).label)
        assertTrue(says("Yield stays 36 g"))
        tap(assertNotNull(shot.yieldAction).label)
        assertTrue(says("Yield stays 36 g"), "the second tap of a double")
        type("21", stay = true)
        assertEquals(21f to 36f, shot.doseG to shot.yieldG)
        assertEquals(listOf("21 g"), changedInLine())
        tap(assertNotNull(shot.backLabel))
        assertTrue(!shot.doseChanged && !shot.yieldChanged && !says("Typed"))
        assertTrue(!run.live && !ui.shotStarting, "nothing started")
        dismiss()
        // An edit, then Start at once: the shot runs with it, and says so.
        type("20")
        start()
        assertEquals(40f, ui.stopTargets?.weightConfiguredG)
        assertTrue(!there("shot-dose") && !rowsOpen())
        if (phone) assertTrue(!there("shot-locked") && says("20 → 40 g"), "the row says it, and leaves the chart its room")
        else compose.onNodeWithTag("shot-locked").assertTextContains(assertNotNull(shot.lockedLine))
        // Too late: the core's words, and nothing changes.
        val told = ui.userMessages.size
        vm.setRecipeShot(assertNotNull(ui.cupShot()), RelayShotStepSet.Dose(170u))
        VmHarness.idleUntil("the refusal") { ui.userMessages.size > told }
        shown()
        assertEquals(20f to 40f, shot.doseG to shot.yieldG)
        assertEquals(40f, ui.stopTargets?.weightConfiguredG)
    }

    @Test
    fun `on the tablet the dose changes for one cup, and locks at Start`() = doseChanges(phone = false)

    @Test
    @Config(qualifiers = "w411dp-h891dp")
    fun `on the phone the dose changes for one cup, and locks at Start`() = doseChanges(phone = true)

    private fun yieldRow(phone: Boolean) {
        brew(phone)
        val row = compose.onNode(rowEdit and hasTestTag("shot-dose").not())
        row.performScrollTo().assertHeightIsAtLeast(48.dp)
        row.performClick()
        compose.waitForIdle()
        assertTrue(there("quick-controls"))
        compose.onNode((hasText("40") or hasText("40.0")) and androidx.compose.ui.test.hasClickAction() and quick).performScrollTo().performClick()
        shown()
        assertEquals(18f to 40f, shot.doseG to shot.yieldG)
        // Its Reset is the recipe's own again; the mode is Quick Controls' g | 1:x.
        val reset = hasText("Reset") and quick
        compose.onNode(reset).performScrollTo().performClick()
        shown()
        assertEquals(36f, shot.yieldG)
        compose.onNode(reset).assertIsNotEnabled()
        // The same 36 g as a ratio is a change too.
        compose.onNode(hasText("1:x", ignoreCase = true) and androidx.compose.ui.test.hasClickAction() and quick).performScrollTo().performClick()
        shown()
        assertEquals(36f to YieldTarget.Ratio(2f), shot.yieldG to shot.yieldTarget)
        assertTrue(!shot.yieldChanged)
        compose.onNode(reset).assertIsEnabled().performScrollTo().performClick()
        shown()
        compose.onNode(reset).assertIsNotEnabled()
        vm.setRecipeShot(assertNotNull(ui.cupShot()), RelayShotStepSet.Ratio(250u))
        shown()
        assertEquals(45f, shot.yieldG)
        // Closed by the recipe itself: the tap that was for the sheet starts nothing.
        VmHarness.onMain("another pick") { vm.pickProfile(ui.profiles.first().id) }
        shown()
        assertTrue(!there("quick-controls"))
        assertTrue(!there("shot-dose") && !rowsOpen(), "a profile's page is as it was")
    }

    @Test
    fun `on the tablet the Shot row opens Quick Controls`() = yieldRow(phone = false)

    @Test
    @Config(qualifiers = "w411dp-h891dp")
    fun `on the phone the Shot row opens Quick Controls`() = yieldRow(phone = true)

    @Test
    @Config(qualifiers = "w411dp-h891dp")
    fun `a tap that closes the sheet and lands on Start starts nothing`() {
        brew(phone = true)
        VmHarness.advance(5_000)
        openQuick()
        // Back closes it, as a tap beside it does.
        dismiss()
        assertTrue(!there("quick-controls"))
        compose.onNodeWithTag("recipe-main").performClick()
        shown()
        assertTrue(!ui.shotStarting && !run.live)
        start()
    }

    /** The second tap of a double beside the sheet can land on Hot water, which starts the DE1 (BrewModeButtonsTest has the taps). */
    @Test
    fun `a closing sheet holds Hot water back for a second`() {
        brew(phone = false)
        VmHarness.advance(5_000)
        openQuick()
        dismiss()
        assertTrue(!there("quick-controls") && !vm.pressGuard.takesUncovered("brew-water"))
        VmHarness.advance(1_100)
        assertTrue(vm.pressGuard.takesUncovered("brew-water"))
    }

    /** Weighed on the way to Start is the cup's dose; after it, the shot stays what it began with. */
    @Test
    fun `a dose weighed late never changes the running shot`() {
        brew(phone = false)
        assertNotNull(VmHarness.bridge(vm).connectDoseScale("BOOKOO_SC", emptyList()))
        weigh(19f)
        assertEquals(CupDoseFrom.Scale, shot.from)
        assertTrue(says("Weighed"))
        assertTrue(shot.doseChanged && !shot.doseTyped)
        assertEquals(emptyList(), changedInLine(), "upright, and it says so")
        val yields = shot.yieldG
        start()
        weigh(22f)
        assertEquals(19f to yields, shot.doseG to shot.yieldG)
        assertEquals(yields, ui.stopTargets?.weightConfiguredG)
    }

    private fun saveAfterDone(phone: Boolean) {
        brew(phone)
        type("20")
        start()
        pour()
        de1(2, 0)
        vm.recipeAct(RunActionKind.Next)
        VmHarness.idleUntil("the recipe ended") { !run.live }
        VmHarness.idleUntil("the shot is saved") { VmHarness.advance(200); VmHarness.library(vm).recipeInputSettled }
        shown()
        assertTrue(there("recipe-run-done"))
        compose.onNodeWithTag("recipe-done-cup").assertExists()
        assertTrue(says("18 g → 36 g"), "${vm.cupView()?.lines}")
        compose.onNode(hasText("Save") and hasAnyAncestor(hasTestTag("recipe-done-cup"))).performClick()
        VmHarness.idleUntil("saved") { ui.quickSaveUndo != null }
        shown()
        val saved = assertNotNull(VmHarness.guidedBrew(vm).recipeDocJson(id))
        assertTrue("\"doseG\":20" in saved && "\"value\":40" in saved, saved)
        assertTrue(there("recipe-run-done") && !says("Back to"), "saved: no old number")
        // Too late: it says so.
        val told = ui.userMessages.size
        vm.saveDone()
        VmHarness.idleUntil("the refusal") { ui.userMessages.size > told }
        // Another recipe picked: this Done card is over, also when it's picked again.
        val other = ui.pickerDocRecipes().first { it.id != id }.id
        VmHarness.onMain("another recipe") { vm.pickRecipe(other) }
        shown()
        VmHarness.onMain("and back") { vm.pickRecipe(id) }
        shown()
        assertTrue(!there("recipe-run-done") && there("shot-dose"))
    }

    @Test
    fun `on the tablet the Done card saves what the cup was made with`() = saveAfterDone(phone = false)

    @Test
    @Config(qualifiers = "w411dp-h891dp")
    fun `on the phone the Done card saves what the cup was made with`() = saveAfterDone(phone = true)

    /** A built-in is never written: Done's Save asks for the copy's name. */
    @Test
    fun `the Done card of a built-in recipe saves a named copy`() {
        brew(phone = false)
        id = ui.pickerDocRecipes().first { it.builtin && it.name == "Espresso" }.id
        assertTrue(vm.pickRecipe(id))
        shown()
        type("20")
        start()
        pour()
        de1(2, 0)
        VmHarness.idleUntil("the shot is saved") { VmHarness.advance(200); VmHarness.library(vm).recipeInputSettled }
        if (run.live) { vm.recipeAct(RunActionKind.Next); VmHarness.idleUntil("the recipe ended") { !run.live } }
        shown()
        val before = ui.pickerDocRecipes().map { it.id }
        compose.onNode(hasText("Save") and hasAnyAncestor(hasTestTag("recipe-done-cup"))).performClick()
        compose.waitForIdle()
        assertTrue(says("Save a copy") && says("Espresso (copy)"))
        assertEquals(before, ui.pickerDocRecipes().map { it.id }, "nothing is saved before the name")
        compose.onNode(hasSetTextAction()).performTextReplacement("Example espresso")
        compose.onNode(hasText("Save") and androidx.compose.ui.test.hasClickAction() and hasAnyAncestor(androidx.compose.ui.test.isDialog())).performClick()
        VmHarness.idleUntil("the copy") { ui.pickerDocRecipes().any { it.name == "Example espresso" } }
        val copy = ui.pickerDocRecipes().single { it.name == "Example espresso" }
        assertTrue("\"doseG\":20" in assertNotNull(vm.recipeDocJson(copy.id)))
    }

    @Test
    fun `no shot or two of them have no steppers`() {
        brew(phone = false) { listOf(shotStep(), shotStep("s_shot0002"), steam, hand) }
        arm()
        assertNotNull(ui.cupSteam())
        assertNull(ui.cupShot())
        assertTrue(!there("shot-dose") && !rowsOpen())
    }

    /** The hot water behind a running shot would start by itself: opening [open]'s editor makes it wait, and starts nothing. */
    private fun waterWaits(phone: Boolean, open: () -> Unit) {
        waterFollows(phone)
        open()
        shown()
        assertTrue(run.view?.waterFollow?.kind != WaterFollowKind.Follows, "${run.view?.waterFollow}")
        assertEquals("s_shot0001", run.view?.current)
    }

    /** A shot pours, and its hot water comes by itself after it. */
    private fun waterFollows(phone: Boolean) {
        brew(phone, waterFollows = true) { listOf(shotStep(), water, steam) }
        weigh(0f, NotificationSource.SCALE_WEIGHT)
        start()
        weigh(0f, NotificationSource.SCALE_WEIGHT)
        de1(4, 4)
        de1(4, 5)
        weigh(0f, NotificationSource.SCALE_WEIGHT)
        assertEquals(WaterFollowKind.Follows, run.view?.waterFollow?.kind)
    }

    /** The shot is over and its hot water counts down: the big button is its Stop. */
    private fun countdown(phone: Boolean) {
        waterFollows(phone)
        // The DE1 ends the shot at Crema's stop, not later.
        fun stopped() = vm.live.value.eventLog.any { "Auto-stop" in it }
        for (it in 0 until 80) {
            if (stopped()) break
            VmHarness.advance(150)
            feed(NotificationSource.DE1_SHOT_SAMPLE, ByteArray(19).also { b -> b[0] = (it / 2).toByte(); b[2] = 0x60; b[4] = 0x20; b[8] = 0x5C; b[11] = 0x5D })
            weigh(it * 0.45f, NotificationSource.SCALE_WEIGHT, readings = 1)
        }
        assertTrue(stopped(), "Crema stops the shot")
        VmHarness.advance(100)
        de1(2, 0)
        weigh(36f, NotificationSource.SCALE_WEIGHT)
        assertTrue(waterCountingDown(run.view), "${run.view?.waterFollow} ${run.view?.current}")
        compose.onNodeWithTag("recipe-stop").assertIsDisplayed()
    }

    private fun quickControls() = compose.onNode(hasContentDescription("Quick controls", substring = true, ignoreCase = true)).performSemanticsAction(SemanticsActions.OnClick)

    @Test
    fun `the tablet's Quick Controls stop the water that follows`() = waterWaits(phone = false) { quickControls() }

    @Test
    @Config(qualifiers = "w411dp-h891dp")
    fun `the phone's Quick Controls stop the water that follows`() = waterWaits(phone = true) {
        // The first of the title bar's icons: they have no name.
        val icons = compose.onAllNodes(androidx.compose.ui.test.hasClickAction())
        val bar = icons.fetchSemanticsNodes().withIndex().filter { it.value.boundsInRoot.bottom <= 64f }.minBy { it.value.boundsInRoot.left }
        icons[bar.index].performSemanticsAction(SemanticsActions.OnClick)
        // It opens once the recipe's own thread has called the water off.
        VmHarness.idleUntil("Quick Controls") { compose.waitForIdle(); says("Quick controls") }
    }

    @Test
    fun `the Steam row's sheet stops the water that follows, and sets this cup's time`() {
        countdown(phone = false)
        compose.onNode(rowEdit).performScrollTo().performClick()
        // It opens once the count is off, and not before.
        VmHarness.idleUntil("the sheet") { compose.waitForIdle(); there("steam-step-sheet") }
        assertTrue(!waterCountingDown(run.view) && !there("recipe-stop"), "${run.view?.waterFollow}")
        VmHarness.advance(20_000)
        shown()
        assertTrue(!ui.brewFlows(), "no water by itself")
        vm.setSteamStep(assertNotNull(ui.cupSteam()), coffee.crema.core.RelaySteamStepSet.SteamS(30u))
        steamShows { it.step.setS == 30f }
        assertTrue(says("30 s"))
        compose.onNode(hasText("Reset") and hasAnyAncestor(hasTestTag("steam-step-sheet"))).performClick()
        steamShows { !it.isSet }
    }

    /** A Steam step's value is set on the recipe route's own thread, then shown. */
    private fun steamShows(has: (CupSteam) -> Boolean) {
        VmHarness.idleUntil("the screen has the Steam step's value") { (ui.cupSteam() ?: ui.recipeRun.steam)?.let(has) == true }
        shown()
    }

    /** Before Start: this cup's milk waits for the run, on the row and the chip, and Reset takes it off. */
    private fun milkBeforeStart(phone: Boolean) {
        brew(phone) { listOf(shotStep(), """{"id":"s_milk0001","kind":"steam","milkG":200}""", hand) }
        assertNull(run.view?.runId, "nothing armed")
        fun row() = compose.onNode(androidx.compose.ui.test.SemanticsMatcher("the milk row") { it.config.getOrNull(SemanticsActions.OnClick)?.label == "Change milk" })
        row().performScrollTo().performClick()
        compose.waitForIdle()
        val sheet = hasAnyAncestor(hasTestTag("steam-step-sheet"))
        val reset = hasText("Reset") and sheet
        compose.onNode(reset).assertIsNotEnabled()
        compose.onNode(hasText("150") and sheet).performClick()
        steamShows { it.step.setMilkG == 150f }
        assertTrue(says("150 g milk for this cup · Example drink’s 200 g milk"))
        assertTrue(assertNotNull(vm.cupView()?.chip).contains("150 g"))
        assertTrue(!run.live && !ui.shotStarting && run.view?.phase != coffee.crema.core.RunPhase.Armed, "it starts and arms nothing")
        // The core keeps it in a run that is over: Brew stays ready.
        assertTrue(run.view?.runId != null && run.finished == null)
        assertTrue(there("shot-dose") && !there("recipe-run-done") && !there("recipe-lead"))
        assertTrue(!says("Skip") && !says("Back to the recipe"))
        compose.onNodeWithTag("recipe-main").assertTextContains("Start")
        compose.onNode(reset).assertIsEnabled().performClick()
        steamShows { !it.isSet }
        assertNull(vm.cupView()?.chip)
        compose.onNode(hasText("150") and sheet).performClick()
        steamShows { it.step.setMilkG == 150f }
        compose.onNode(androidx.compose.ui.test.SemanticsMatcher.keyIsDefined(SemanticsActions.Dismiss)).performSemanticsAction(SemanticsActions.Dismiss)
        compose.waitForIdle()
        start()
        assertEquals(150f, assertNotNull(ui.cupSteam()).step.setMilkG, "the run has it")
    }

    private fun milk(cup: CupSteam? = ui.recipeRun.steam, g: Int?) {
        vm.setSteamStep(assertNotNull(cup), g?.let { coffee.crema.core.RelaySteamStepSet.MilkG(it.toUShort()) })
        steamShows { it.step.setMilkG == g?.toFloat() }
    }

    private val milkStep = """{"id":"s_milk0001","kind":"steam","milkG":200}"""

    /** The time shown before Start follows the DE1's calibration, and the recipe's own fallback seconds, set by hand, are a change (#1509). */
    @Test
    fun `the recipe's own seconds set before Start are what the run steams for`() {
        brew(phone = false) { listOf(shotStep(), """{"id":"s_milk0001","kind":"steam","milkG":200,"steamS":20}""", hand) }
        steamShows { it.step.time.seconds == 20f }
        // A DE1 with its steam flow known, and then a point for it: no value of this cup's changed.
        for ((register, value) in listOf(0x000C to 1, 0x3830 to 4242, 0x3828 to 120)) {
            feed(NotificationSource.DE1_MMR_READ, ByteArray(20).also {
                it[0] = 4
                it[1] = 0x80.toByte(); it[2] = (register shr 8).toByte(); it[3] = register.toByte()
                for (i in 0..3) it[4 + i] = (value shr (8 * i)).toByte()
            })
        }
        assertNull(vm.steamMilk.addPoint(coffee.crema.core.CalibrationPoint(flowMlS = 1.2f, milkG = 142f, seconds = 34f, finishC = 60f, atMs = 7, source = coffee.crema.core.CalibrationSource.Guided)))
        steamShows { (it.step.time.seconds ?: 0f) > 40f && !it.isSet }

        compose.onNode(androidx.compose.ui.test.SemanticsMatcher("the milk row") { it.config.getOrNull(SemanticsActions.OnClick)?.label == "Change milk" }).performScrollTo().performClick()
        compose.waitForIdle()
        val sheet = hasAnyAncestor(hasTestTag("steam-step-sheet"))
        compose.onNode(hasText("Time", ignoreCase = true) and sheet and androidx.compose.ui.test.hasClickAction()).performClick()
        compose.waitForIdle()
        compose.onNode(hasText("20") and sheet and androidx.compose.ui.test.hasClickAction()).performClick()
        steamShows { it.step.setS == 20f && it.step.time.seconds == 20f }
        compose.onNode(hasText("Reset") and sheet).assertIsEnabled()
        compose.onNode(androidx.compose.ui.test.SemanticsMatcher.keyIsDefined(SemanticsActions.Dismiss)).performSemanticsAction(SemanticsActions.Dismiss)
        compose.waitForIdle()
        start()
        assertEquals(20f, assertNotNull(ui.cupSteam()).step.time.seconds, "the run has it")
    }

    /** Another recipe ends the milk that waits for Start; that pick's Undo brings it back, and Reset all takes it off. */
    @Test
    fun `another pick ends the milk set before Start, and its Undo brings it back`() {
        brew(phone = false) { listOf(shotStep(), milkStep, hand) }
        val other = assertNotNull(VmHarness.guidedBrew(vm).docEdits.store("""{"v":1,"id":"recipe:example-other","name":"Another example","steps":[${shotStep()}],"createdAt":1,"updatedAt":1}"""))
        milk(g = 150)
        VmHarness.onMain("another pick") { vm.pickRecipe(other) }
        VmHarness.idleUntil("the other recipe's cup, and the Undo") { ui.activeRecipeId == other && ui.recipeRun.steam == null && ui.cupPickUndo != null }
        shown()
        assertNull(vm.cupView()?.chip)
        val cleared = assertNotNull(ui.cupPickUndo)
        assertTrue("150 g" in cleared.message, cleared.message)
        // No run was armed, so the pick has no Undo of its own.
        assertNull(ui.recipePickUndo)
        VmHarness.onMain("the Undo") { vm.undoCupPick(cleared.seq) }
        steamShows { it.step.setMilkG == 150f }
        assertEquals(id, ui.activeRecipeId)
        assertTrue(assertNotNull(vm.cupView()?.chip).contains("150 g") && !there("recipe-run-done"))
        vm.resetAllCup()
        steamShows { !it.isSet }
        assertNull(vm.cupView()?.chip)
    }

    /** The chip's Save writes the milk that waits (#1507): the recipe's own from then, and Start runs it once. */
    @Test
    fun `the chip's Save writes the milk set before Start`() {
        brew(phone = false) { listOf(shotStep(), milkStep, hand) }
        milk(g = 150)
        compose.onNode(hasText(assertNotNull(vm.cupView()?.chip)) and androidx.compose.ui.test.hasClickAction()).performSemanticsAction(SemanticsActions.OnClick)
        compose.waitForIdle()
        VmHarness.idleUntil("something to save") { ui.quickSavePlan().enabled }
        compose.waitForIdle()
        compose.onNode(hasText(ui.quickSavePlan().label) and androidx.compose.ui.test.hasClickAction()).performSemanticsAction(SemanticsActions.OnClick)
        VmHarness.idleUntil("saved") { ui.quickSaveUndo != null }
        steamShows { !it.isSet && it.detail.milkG == 150f }
        assertTrue("\"milkG\":150" in assertNotNull(VmHarness.guidedBrew(vm).recipeDocJson(id)))
        assertNull(vm.cupView()?.chip)
        VmHarness.advance(1_100)
        start()
        assertTrue(assertNotNull(ui.cupSteam()).let { !it.isSet && it.detail.milkG == 150f }, "not again as this cup's")
    }

    /** A pour-over and a shot in one recipe: two doses, one chip, and nothing moves for it. */
    private fun oneChip(phone: Boolean) {
        brew(phone, byHand = """"brew":{"method":"v60","doseG":15,"water":{"mode":"grams","value":250}},""") {
            listOf("""{"id":"s_pour0001","kind":"pour","target":{"mode":"total","g":250}}""", shotStep())
        }
        assertTrue(there("brew-dose") && there("shot-dose"), "the stepper and the line")
        val tops = { listOf("brew-dose", "recipe-main").map { compose.onNodeWithTag(it).fetchSemanticsNode().positionInRoot } }
        val before = tops()
        vm.setBrewDose(assertNotNull(ui.recipeRun.dose), 16.0)
        VmHarness.idleUntil("the dose") { ui.recipeRun.dose?.view?.g == 16f }
        shown()
        assertEquals(1, compose.onAllNodes(chip, useUnmergedTree = true).fetchSemanticsNodes().size)
        if (phone) compose.onNode(chip and hasAnyAncestor(hasTestTag("dose-chip")), useUnmergedTree = true).assertExists()
        assertEquals(before, tops())
    }

    @Test
    fun `on the tablet a recipe with a pour-over and a shot has one chip`() = oneChip(phone = false)

    @Test
    @Config(qualifiers = "w411dp-h891dp")
    fun `on the phone a recipe with a pour-over and a shot has one chip`() = oneChip(phone = true)

    @Test
    fun `on the tablet the milk is set before Start`() = milkBeforeStart(phone = false)

    @Test
    @Config(qualifiers = "w411dp-h891dp")
    fun `on the phone the milk is set before Start`() = milkBeforeStart(phone = true)

    /** The milk is still ahead while the shot pours, but its sheet would cover Stop: no row opens one, and an open one goes. */
    private fun neverOverStop(phone: Boolean) {
        brew(phone) { listOf(shotStep(), milkStep, hand) }
        arm()
        compose.onNode(milkRow).performScrollTo().performClick()
        compose.waitForIdle()
        assertTrue(there("steam-step-sheet"))
        // The shot starts at the group head.
        de1(4, 4)
        VmHarness.idleUntil("the run has the shot") { run.live }
        shown()
        assertNotNull(ui.cupSteam(), "still ahead")
        assertTrue(!there("steam-step-sheet") && !rowsOpen())
        compose.onNodeWithTag("recipe-stop").assertIsDisplayed()
        de1(4, 5)
        assertTrue(!rowsOpen())
        pour()
        de1(2, 0)
        shown()
        assertTrue(!there("steam-step-sheet"), "it doesn't come back by itself")
        VmHarness.idleUntil("the milk can be set again") { compose.waitForIdle(); rowsOpen() }
    }

    @Test
    fun `on the tablet no sheet covers a running shot's Stop`() = neverOverStop(phone = false)

    @Test
    @Config(qualifiers = "w411dp-h891dp")
    fun `on the phone no sheet covers a running shot's Stop`() = neverOverStop(phone = true)

    private val milkRow = androidx.compose.ui.test.SemanticsMatcher("the milk row") { it.config.getOrNull(SemanticsActions.OnClick)?.label == "Change milk" }

    /** A number half typed when its unit changes is dropped: 150 g is never 120 s, nor 45 g a ratio. */
    @Test
    fun `a half-typed number never changes unit`() {
        brew(phone = false) { listOf(shotStep(), milkStep, hand) }
        fun half(sheet: String, number: Pair<String, String>) {
            compose.onNode(hasText(number.first) and hasText("g") and hasAnyAncestor(hasTestTag(sheet))).performClick()
            compose.waitForIdle()
            compose.onNode(hasSetTextAction() and hasAnyAncestor(hasTestTag(sheet))).performTextReplacement(number.second)
        }
        fun side(sheet: String, name: String) {
            compose.onNode(hasText(name, ignoreCase = true) and androidx.compose.ui.test.hasClickAction() and hasAnyAncestor(hasTestTag(sheet))).performClick()
            shown()
            compose.onAllNodes(hasSetTextAction()).assertCountEquals(0)
        }
        compose.onNode(milkRow).performScrollTo().performClick()
        compose.waitForIdle()
        half("steam-step-sheet", "200" to "150")
        side("steam-step-sheet", "Time")
        assertTrue(assertNotNull(run.steam).let { it.step.setS == null && it.step.setMilkG == null }, "${run.steam?.step}")
        dismiss()
        openQuick()
        compose.onNode(hasText("36") and hasText("g") and quick).performClick()
        compose.waitForIdle()
        compose.onNode(hasSetTextAction() and quick).performTextReplacement("45")
        side("quick-controls", "1:x")
        assertEquals(36f to YieldTarget.Ratio(2f), shot.yieldG to shot.yieldTarget)
    }

    /** Quick Controls closed with the number still in its field, no Done, then Start: the shot runs with it. */
    private fun startTakesTyped(phone: Boolean) {
        brew(phone)
        VmHarness.advance(5_000)
        typing("20")
        assertEquals(18f, shot.doseG, "not taken yet")
        // The core is busy as Start is tapped: the dose still gets there first.
        val busy = java.util.concurrent.CountDownLatch(1)
        VmHarness.coreLane(vm).post { busy.await() }
        dismiss()
        VmHarness.advance(1_100)
        compose.onNodeWithTag("recipe-main").performClick()
        compose.waitForIdle()
        assertTrue(!ui.shotStarting && !run.live, "it waits")
        busy.countDown()
        VmHarness.idleUntil("the shot is starting") { ui.shotStarting }
        shown()
        assertEquals(20f to 40f, shot.doseG to shot.yieldG)
        assertEquals(40f, ui.stopTargets?.weightConfiguredG)
    }

    @Test
    fun `on the tablet Start takes a dose left half typed in Quick Controls`() = startTakesTyped(phone = false)

    @Test
    @Config(qualifiers = "w411dp-h891dp")
    fun `on the phone Start takes a dose left half typed in Quick Controls`() = startTakesTyped(phone = true)

    /** A hand step before the shot: its dose can still change there, and the chip stays. */
    @Test
    @Config(qualifiers = "w411dp-h891dp")
    fun `on the phone the chip stays through a hand step before the shot`() {
        brew(phone = true) { listOf(hand, shotStep()) }
        type("20")
        VmHarness.advance(1_100)
        compose.onNodeWithTag("recipe-main").performClick()
        VmHarness.idleUntil("the hand step") { run.live && run.view?.current == "s_serve001" }
        shown()
        compose.onNodeWithTag("recipe-lead").assertExists()
        compose.onNode(chip, useUnmergedTree = true).assertExists()
        // Next takes a typed one too.
        typing("21")
        dismiss()
        VmHarness.advance(1_100)
        compose.onNodeWithTag("recipe-main").performClick()
        VmHarness.idleUntil("the shot's turn") { run.view?.current == "s_shot0001" }
        shown()
        assertEquals(21f, shot.doseG)
    }

    @Test
    fun `the chip's list stops the water that follows`() = waterWaits(phone = false) {
        vm.setSteamStep(assertNotNull(ui.cupSteam()), coffee.crema.core.RelaySteamStepSet.SteamS(30u))
        steamShows { it.step.setS == 30f }
        assertEquals(WaterFollowKind.Follows, run.view?.waterFollow?.kind, "a value alone")
        compose.onNode(hasText(assertNotNull(vm.cupView()?.chip)) and androidx.compose.ui.test.hasClickAction()).performSemanticsAction(SemanticsActions.OnClick)
    }

    /** With a dose just typed and the core busy, a tap on the big button waits; [then] comes before the core is free. */
    private fun whileHeld(then: () -> Unit) {
        VmHarness.advance(5_000)
        typing("20")
        val busy = java.util.concurrent.CountDownLatch(1)
        VmHarness.coreLane(vm).post { busy.await() }
        dismiss()
        VmHarness.advance(1_100)
        try {
            compose.onNodeWithTag("recipe-main").performClick()
            compose.waitForIdle()
            assertTrue(!ui.shotStarting && !run.live, "it waits")
            then()
        } finally {
            busy.countDown()
        }
        VmHarness.idleUntil("the dose") { shot.doseG == 20f }
        shown()
        VmHarness.advance(200)
        shown()
    }

    private fun nothingStarted(told: Boolean = true) {
        assertTrue(!ui.shotStarting && !run.live, "nothing starts")
        assertEquals(told, ui.userMessages.any { "Tap again" in it }, "${ui.userMessages}")
    }

    @Test
    fun `a Start that waits is dropped as a sheet opens`() {
        brew(phone = false)
        whileHeld {
            openQuick()
        }
        nothingStarted()
    }

    /** No finger on this page did it: the guard only sees the page go. */
    @Test
    @Config(qualifiers = "w411dp-h891dp")
    fun `a Start that waits is dropped as Brew is left`() {
        brew(phone = true)
        whileHeld { left.value = true; compose.waitForIdle() }
        nothingStarted()
    }

    @Test
    fun `a Start that waits is dropped at a press elsewhere`() {
        brew(phone = false)
        whileHeld { compose.onNodeWithTag("recipe-run-ready").performClick(); compose.waitForIdle() }
        nothingStarted()
    }

    /** Next takes a machine step on too. */
    @Test
    @Config(qualifiers = "w411dp-h891dp")
    fun `a Next that waits is dropped at a press elsewhere`() {
        brew(phone = true) { listOf(hand, shotStep()) }
        VmHarness.advance(1_100)
        compose.onNodeWithTag("recipe-main").performClick()
        VmHarness.idleUntil("the hand step") { run.live && run.view?.current == "s_serve001" }
        shown()
        VmHarness.advance(5_000)
        typing("20")
        val busy = java.util.concurrent.CountDownLatch(1)
        VmHarness.coreLane(vm).post { busy.await() }
        dismiss()
        VmHarness.advance(1_100)
        compose.onNodeWithTag("recipe-main").performClick()
        compose.onNodeWithTag("recipe-lead").performClick()
        busy.countDown()
        VmHarness.idleUntil("told") { ui.userMessages.any { "Tap again" in it } }
        shown()
        assertEquals("s_serve001", run.view?.current)
    }

    @Test
    fun `a Start that waits is dropped at Stop, without a word`() {
        brew(phone = false)
        whileHeld { VmHarness.onMain("Stop") { vm.stopShot() } }
        nothingStarted(told = false)
    }

    @Test
    fun `a Start waits a second at most`() {
        brew(phone = false)
        whileHeld {
            VmHarness.advance(900)
            assertTrue(ui.userMessages.isEmpty())
            VmHarness.advance(200)
            assertTrue(ui.userMessages.any { "Tap again" in it })
        }
        nothingStarted()
        VmHarness.advance(2_000)
        compose.onNodeWithTag("recipe-main").performClick()
        VmHarness.idleUntil("the fresh tap starts it") { ui.shotStarting }
    }

    @Test
    fun `a second tap on a Start that waits is the same Start`() {
        brew(phone = false)
        whileHeld {
            VmHarness.advance(500)
            compose.onNodeWithTag("recipe-main").performClick()
            compose.waitForIdle()
        }
        VmHarness.idleUntil("the shot is starting") { ui.shotStarting }
        assertTrue(ui.userMessages.none { "Tap again" in it }, "${ui.userMessages}")
    }

    /** The shot starts at the group head with 15 of 150 g typed: the sheet goes, and the milk step keeps its 200 g. */
    @Test
    fun `a sheet that closes by itself drops a half-typed number`() {
        brew(phone = false) { listOf(shotStep(), milkStep, hand) }
        arm()
        fun typeMilk(g: String) {
            compose.onNode(androidx.compose.ui.test.SemanticsMatcher("the milk row") { it.config.getOrNull(SemanticsActions.OnClick)?.label == "Change milk" }).performScrollTo().performClick()
            compose.waitForIdle()
            val now = assertNotNull(ui.cupSteam()).let { it.step.setMilkG ?: it.detail.milkG }?.toInt()
            compose.onNode(hasText("$now") and hasText("g") and androidx.compose.ui.test.hasClickAction() and hasAnyAncestor(hasTestTag("steam-step-sheet"))).performClick()
            compose.waitForIdle()
            compose.onNode(hasSetTextAction()).performTextReplacement(g)
        }
        // Closed by hand, it is taken.
        typeMilk("180")
        dismiss()
        steamShows { it.step.setMilkG == 180f }
        typeMilk("15")
        de1(4, 4)
        compose.waitForIdle()
        shown()
        assertTrue(!there("steam-step-sheet"))
        assertEquals(180f, assertNotNull(ui.cupSteam()).step.setMilkG)
    }

    /** Before Start: Quick Controls has the recipe's shot, not the profile's that is picked under it (X91). */
    private fun recipesOwn(phone: Boolean) {
        brew(phone) { listOf(shotStep().replace(""""doseG":18,"yieldTarget":{"mode":"grams","value":36}""", """"doseG":15,"tempOffsetC":2,"yieldTarget":{"mode":"grams","value":33}"""), hand) }
        val step = ui.profiles.first()
        val active = ui.profiles.first { it.brewTemp != step.brewTemp && it.id != step.id }
        // The profile under the recipe is another.
        (MainViewModel::class.java.getDeclaredField("_ui").apply { isAccessible = true }.get(vm) as UiStore).update { it.copy(activeProfileId = active.id) }
        shown()
        assertNull(run.view?.runId, "nothing armed")
        // Its button, not the line.
        quickButton(phone)
        assertTrue(there("quick-controls"))
        val own = assertNotNull(ui.resolvedCup).brewTemp.value
        fun number(text: String) = compose.onAllNodes(hasText(text) and quick, useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty()
        assertTrue(number("15") || number("15.0"), "the recipe's dose")
        assertTrue(number("33") || number("33.0"), "the recipe's yield")
        assertTrue(number(fmt("%.1f", own)) || number(fmt("%.0f", own)), "the recipe's temperature: $own")
        assertTrue(says("For this cup only.") && !says("never changed"))
        val dial = assertNotNull(vm.recipeShotDial(assertNotNull(ui.cupShot())))
        assertEquals(own.toDouble(), dial.anchor, 0.05, "the recipe's own, its 2 °C over the profile's in it")
        assertEquals(assertNotNull(step.brewTemp) + 2f, own, 0.05f)
        // What would say or set the profile's: gone.
        fun shows(what: androidx.compose.ui.test.SemanticsMatcher) = compose.onAllNodes(what and quick, useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty()
        assertTrue(shows(hasText("Flush", ignoreCase = true)))
        assertTrue(!shows(hasText("Hot water", ignoreCase = true)) && !shows(hasText("Steam", ignoreCase = true)), "no Steam step to set")
        assertTrue(!shows(hasContentDescription(yieldTargetLabel(true))) && !shows(hasContentDescription(yieldTargetLabel(false))), "nor the weight target's dot")

        // An edit there is the recipe's cup.
        type("16", stay = true)
        vm.setCupValue(CupField.BrewTemp, own + 1.0)
        shown()
        assertEquals(16f, shot.doseG)
        assertEquals(own + 1f, assertNotNull(ui.resolvedCup).brewTemp.value)
        assertTrue(says("+1.0 °C from recipe"))
        assertTrue(vm.cupIsRecipes())
        assertEquals("Save to Example drink", ui.quickSavePlan().label)
        assertEquals(active, ui.profiles.first { it.id == active.id }, "the profile is as it was")
        dismiss()
        // Nor is it a profile's cup.
        VmHarness.onMain("a profile") { vm.pickProfile(active.id) }
        shown()
        assertEquals(assertNotNull(active.brewTemp), assertNotNull(ui.resolvedCup).brewTemp.value)
        assertTrue(CupField.entries.none { ui.fromCup(it) }, "${ui.resolvedCup}")
    }

    /** The sliders in the title bar, or beside Edit recipe. */
    private fun quickButton(phone: Boolean) {
        compose.onNode(hasContentDescription(if (phone) "sliders-horizontal" else "Quick Controls")).performClick()
        compose.waitForIdle()
    }

    @Test
    fun `on the tablet Quick Controls has the recipe's own numbers before Start`() = recipesOwn(phone = false)

    @Test
    @Config(qualifiers = "w411dp-h891dp")
    fun `on the phone Quick Controls has the recipe's own numbers before Start`() = recipesOwn(phone = true)

    /** The shot starts at the group head: Quick Controls goes, with what was half typed in it. */
    private fun closesAtStart(phone: Boolean) {
        brew(phone)
        arm()
        type("20", stay = true)
        typing("25")
        de1(4, 4)
        VmHarness.idleUntil("the run has the shot") { run.live }
        shown()
        assertTrue(!there("quick-controls"))
        compose.onNodeWithTag("recipe-stop").assertIsDisplayed()
        assertEquals(20f to 40f, shot.doseG to shot.yieldG)
        assertTrue(ui.userMessages.none { "can\u2019t change now" in it }, "nothing was sent: ${ui.userMessages}")
    }

    @Test
    fun `on the tablet Quick Controls closes as the shot starts`() = closesAtStart(phone = false)

    @Test
    @Config(qualifiers = "w411dp-h891dp")
    fun `on the phone Quick Controls closes as the shot starts`() = closesAtStart(phone = true)

    /** The line under the dose is always there, so − and + stay under the finger. Its buttons have a guard of their own. */
    private fun followsStays(phone: Boolean) {
        brew(phone)
        openQuick()
        dismiss()
        // Within the second after a sheet closed, when Brew's own buttons take nothing.
        openQuick()
        fun at(tag: String) = compose.onNodeWithTag(tag).getUnclippedBoundsInRoot()
        assertTrue(says("As in the recipe"))
        val was = at("shot-follows")
        type("20", stay = true)
        assertTrue(!says("As in the recipe"))
        assertEquals(was, at("shot-follows"))
        // A finger's double tap: Keep, and not the Scale that takes its place.
        val button = compose.onNodeWithTag("shot-yield").performScrollTo()
        button.performTouchInput { click() }
        shown()
        assertEquals(20f to 36f, shot.doseG to shot.yieldG)
        button.performTouchInput { click() }
        shown()
        assertEquals(20f to 36f, shot.doseG to shot.yieldG)
        VmHarness.advance(1_000)
        button.performTouchInput { click() }
        shown()
        assertEquals(20f to 40f, shot.doseG to shot.yieldG)
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE) // real text sizes
    fun `on the tablet the line under the dose stays and its buttons work`() = followsStays(phone = false)

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE) // real text sizes
    @Config(qualifiers = "w411dp-h891dp")
    fun `on the phone the line under the dose stays and its buttons work`() = followsStays(phone = true)
}
