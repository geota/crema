package coffee.crema.ui

import android.app.Application
import android.os.SystemClock
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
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
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.unit.dp
import androidx.lifecycle.ViewModelStore
import coffee.crema.ble.De1BleManager
import coffee.crema.ble.ScaleBleManager
import coffee.crema.core.NotificationSource
import coffee.crema.core.RunActionKind
import coffee.crema.core.RunPhase
import coffee.crema.core.StepStatus
import coffee.crema.history.Stage2Rule
import coffee.crema.persist.SafeFile
import coffee.crema.ui.phone.PhoneBrewScreen
import coffee.crema.ui.screens.BrewScreen
import coffee.crema.ui.theme.CremaTheme
import androidx.compose.ui.platform.testTag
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
import kotlin.test.assertNull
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
    private fun brew(phone: Boolean, enlarged: androidx.compose.runtime.MutableState<coffee.crema.ui.screens.ExpandedChart?>? = null, steps: (shot: (String, Int) -> String) -> List<String>) {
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
        compose.setContent {
            CremaTheme {
                androidx.compose.runtime.CompositionLocalProvider(coffee.crema.ui.screens.LocalChartExpander provides { enlarged?.value = it }) {
                    if (phone) PhoneBrewScreen(vm, onNav = {}, onConnect = {}) else BrewScreen(vm, onNav = {}, onConnect = {})
                }
                enlarged?.value?.let { androidx.compose.foundation.layout.Box(androidx.compose.ui.Modifier.testTag("enlarged")) { it.content(androidx.compose.ui.Modifier) } }
            }
        }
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

    /**
     * The foot's Start, until the core starts the shot. While a shot that just
     * ended is being saved, Start says "The recipe is busy. Try again in a
     * moment." and starts nothing, so this taps once it is saved.
     */
    private fun start() {
        VmHarness.idleUntil("the last shot is saved") { VmHarness.library(vm).recipeInputSettled }
        tapBig()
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

    /** A start in another recipe button's place takes a new press, a second later ([coffee.crema.ui.brewlog.PressGuard]). */
    private fun tapBig() {
        VmHarness.advance(1_100)
        compose.onNodeWithTag("recipe-main").performClick()
    }

    private fun there(tag: String) = compose.onAllNodesWithTag(tag).fetchSemanticsNodes().isNotEmpty()

    private fun shotPage(at: String) {
        compose.onNodeWithTag("recipe-shot-steps").assertIsDisplayed()
        assertTrue(!there("recipe-lead") && !there("recipe-run-ready"), "$at: not the step page")
        compose.onNodeWithTag("recipe-stop").assertTextContains("Stop")
    }

    private fun stepPage(at: String, curve: Boolean) {
        assertTrue(!there("recipe-shot-steps") && there("recipe-lead"), "$at: the step page")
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
        for (text in listOf("Shot", "17 → 31 g", "NOW")) assertEquals(1, inRow(text), text)
        assertEquals(if (phone) 0 else 1, inRow(assertNotNull(run.view!!.steps.first().secondary)), "the profile")
        de1(2, 0)
        assertEquals(StepStatus.Done, run.view!!.steps.first().status)
        stepPage("after the shot", curve = true)
        // Another flow on a later step: its curve stays.
        de1(6, 5)
        stepPage("hot water", curve = true)
        de1(2, 0)
        vm.recipeAct(RunActionKind.Next)
        VmHarness.idleUntil("the recipe ended") { !run.live }
        compose.waitForIdle()
        assertTrue(there("recipe-run-done") && there("recipe-curve"), "the curve stays under the Done card")
        vm.dismissRecipeDone()
        settle()
        compose.waitForIdle()
        assertTrue(!there("recipe-curve"), "and goes with it")
        assertNotNull(ui.lastShot)
        // The ready page has the shot before this one, as the profile's page does.
        if (phone) compose.onNodeWithText("Last shot", substring = true, ignoreCase = true).performScrollTo().assertIsDisplayed()
        else seen("Last shot")
    }

    private fun flashes(phone: Boolean) {
        brew(phone) { _ -> listOf(hand("s_one00001", "Warm"), hand("s_two00001", "Serve")) }
        arm()
        tapBig()
        VmHarness.idleUntil("running") { run.live }
        compose.waitForIdle()
        assertTrue(there("recipe-lead") && !there("recipe-step-flash"), "no cue yet")
        compose.mainClock.autoAdvance = false
        vm.recipeAct(RunActionKind.Next)
        VmHarness.idleUntil("the next step") { run.view?.current == "s_two00001" }
        compose.mainClock.advanceTimeByFrame()
        compose.mainClock.advanceTimeByFrame()
        assertTrue(there("recipe-step-flash"), "the card flashes")
        compose.mainClock.advanceTimeBy(1_000)
        assertTrue(there("recipe-lead") && !there("recipe-step-flash"), "and stops")
    }

    @Test
    fun `on the tablet the step card flashes when the step changes`() = flashes(phone = false)

    @Test
    @Config(qualifiers = "w411dp-h891dp")
    fun `on the phone the step card flashes when the step changes`() = flashes(phone = true)

    @Test
    fun `on the tablet a recipe's shot is on the espresso page, and its curve stays until the recipe ends`() = shotThenWater(phone = false)

    @Test
    @Config(qualifiers = "w411dp-h891dp")
    fun `on the phone a recipe's shot is on the espresso page, then under the step page's lead`() = shotThenWater(phone = true)

    @Test
    @Config(qualifiers = "w411dp-h891dp")
    fun `on the phone two steps show, following the current one, and the whole chart fits`() {
        brew(phone = true) { shot -> listOf(hand("s_one00001", "Warm"), hand("s_two00001", "Grind"), shot("s_shot0001", 31), hand("s_serve001", "Serve"), hand("s_tidy0001", "Tidy")) }
        arm()
        tapBig()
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
        line("17 → 31 g").assertIsDisplayed()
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
        VmHarness.onMain("ended") { vm.recipeRun.act(RunActionKind.End) }
        VmHarness.idleUntil("the recipe ended") { !run.armedOrLive }
        // The core's next tick takes the recipe's values off the profile.
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onTick(SystemClock.elapsedRealtime().toULong()))
        settle()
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

    /** X69: a profile picked on a remote is what Brew shows here, over an armed recipe. */
    private fun remoteProfile(phone: Boolean) {
        brew(phone) { shot -> listOf(hand("s_cup00000", "Warm the cup"), shot("s_shot0000", 36)) }
        arm()
        compose.onNodeWithTag("recipe-main").assertExists()
        val other = ui.profiles.last { it.id != ui.activeProfileId }
        VmHarness.onMain("the remote's pick") { VmHarness.proxyController(vm).handleRelayedControl("setActiveProfile", other.id, "remote-1", "Example phone") }
        settle()
        compose.waitForIdle()
        compose.onNodeWithTag("recipe-main").assertDoesNotExist()
        assertTrue(compose.onAllNodesWithText(other.name, substring = true).fetchSemanticsNodes().isNotEmpty(), "the profile's name")
    }

    @Test
    fun `a remote's profile pick takes Brew off its recipe on the tablet`() = remoteProfile(phone = false)

    @Test
    @Config(qualifiers = "w411dp-h891dp-port")
    fun `a remote's profile pick takes Brew off its recipe on the phone`() = remoteProfile(phone = true)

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

    private fun armedByHub(phone: Boolean) {
        brew(phone) { shot -> listOf(shot("s_shot0001", 31), hand("s_serve001", "Serve")) }
        assertTrue(!there("recipe-armed-over"))
        VmHarness.idleUntil("armed") { VmHarness.onMain("the hub's recipe") { vm.mqttPort.armRecipe(id) { true } } == null }
        compose.waitForIdle()
        assertTrue(there("recipe-run-ready") && there("recipe-armed-over"))
        seen("Armed over MQTT")
        assertTrue(compose.onAllNodesWithText("Pour to start", substring = true).fetchSemanticsNodes().isEmpty(), "no pour starts it")
        compose.onNodeWithTag("recipe-armed-undo").performSemanticsAction(SemanticsActions.OnClick)
        settle()
        compose.waitForIdle()
        assertTrue(!there("recipe-armed-over"))
        assertTrue(!run.armedOrLive && !ui.shotStarting)
    }

    @Test
    fun `a recipe a hub armed says so, with an Undo, on the tablet`() = armedByHub(phone = false)

    @Test
    @Config(qualifiers = "w411dp-h891dp-port")
    fun `a recipe a hub armed says so, with an Undo, on the phone`() = armedByHub(phone = true)

    /** The curve is the run's own shot's, whatever its step says. */
    // ── Hot water with no recipe ──

    /** Plain hot water counts up to its target in the page's own card, as a recipe's does. */
    private fun plainWater(phone: Boolean) {
        brew(phone) { shot -> listOf(shot("s_shot0001", 31)) }
        vm.pickProfile(ui.profiles.first().id)
        settle()
        compose.waitForIdle()
        assertTrue(!there("water-amount"))
        de1(6, 5)
        repeat(20) {
            VmHarness.advance(250)
            feed(NotificationSource.DE1_SHOT_SAMPLE, ByteArray(19).also { b -> b[0] = (it / 2).toByte(); b[1] = if (it % 2 == 0) 0 else 127; b[2] = 0x10; b[4] = 0x20 })
        }
        compose.waitForIdle()
        val pour = assertNotNull(vm.live.value.waterPour)
        assertTrue(assertNotNull(pour.addedG) > 0f)
        val words = assertNotNull(ui.waterRunning(vm.live.value))
        assertTrue(words.about, "no scale: an estimate")
        val shown = compose.onNodeWithTag("water-amount", useUnmergedTree = true).fetchSemanticsNode().config[androidx.compose.ui.semantics.SemanticsProperties.Text].joinToString("")
        assertTrue(words.number in shown && assertNotNull(words.of) in shown.replace('\u00a0', ' '), shown)
        de1(2, 0)
        assertTrue(!there("water-amount"), "gone with the pour")
        assertNull(vm.live.value.waterPour)
    }

    @Test
    fun `on the tablet plain hot water shows how much is in`() = plainWater(phone = false)

    @Test
    @Config(qualifiers = "w411dp-h891dp")
    fun `on the phone plain hot water shows how much is in`() = plainWater(phone = true)

    /** The phone's largest text: the number, the small actions and the big button all show, whatever is under them scrolls. */
    @Test
    @Config(qualifiers = "w411dp-h891dp", fontScale = 2f)
    fun `at the largest text the lead and the big button stay on the phone's screen`() {
        brew(phone = true) { shot -> listOf(hand("s_one00001", "First step"), shot("s_shot0001", 31)) }
        compose.onNodeWithTag("recipe-main").assertIsDisplayed()
        start0()
        compose.onNodeWithTag("recipe-lead-title", useUnmergedTree = true).assertIsDisplayed()
        compose.onNodeWithTag("recipe-act-end").assertIsDisplayed()
        compose.onNodeWithTag("recipe-main").assertIsDisplayed()
    }

    private fun pausedAndDoubleTapped(phone: Boolean) {
        brew(phone) { _ -> listOf(hand("s_one00001", "Warm"), hand("s_two00001", "Serve")) }
        start0()
        VmHarness.advance(1_000)
        compose.onNodeWithTag("recipe-act-pause").performClick()
        VmHarness.idleUntil("paused") { run.view?.phase == RunPhase.Paused && !run.busy }
        settle()
        compose.waitForIdle()
        // The second tap finds End where Pause was.
        compose.onNodeWithTag("recipe-act-end").performClick()
        settle()
        assertEquals(RunPhase.Paused, run.view?.phase)
        compose.onNode(hasText("Tap Resume to go on.") and SemanticsMatcher.keyIsDefined(SemanticsProperties.LiveRegion), useUnmergedTree = true).assertExists()
        seen("Paused")
    }

    @Test
    fun `on the tablet a double tap on Pause only pauses, and says how to go on`() = pausedAndDoubleTapped(phone = false)

    @Test
    @Config(qualifiers = "w411dp-h891dp")
    fun `on the phone a double tap on Pause only pauses, and says how to go on`() = pausedAndDoubleTapped(phone = true)

    /** Start on a recipe that begins by hand. */
    private fun start0() {
        tapBig()
        VmHarness.idleUntil("the first step") { run.live && !run.busy }
        settle()
        compose.waitForIdle()
    }

    @Test
    fun `a shot taken out of the recipe takes its curve along`() {
        brew(phone = false) { shot -> listOf(shot("s_shot0001", 31), hand("s_serve001", "Serve")) }
        start()
        pour()
        de1(2, 0)
        stepPage("after the shot", curve = true)
        // It can go once it is saved.
        VmHarness.idleUntil("the shot is saved") { VmHarness.advance(200); VmHarness.library(vm).recipeInputSettled && VmHarness.rows(vm).any { it.run != null } }
        settle()
        compose.waitForIdle()
        VmHarness.advance(400)
        // Not while water or steam runs: the core would refuse it.
        for (flow in listOf(6, 5)) {
            de1(flow, if (flow == 6) 5 else 7)
            compose.onNodeWithTag("recipe-detach").assertIsNotEnabled()
            de1(2, 0)
        }
        VmHarness.advance(400)
        compose.onNodeWithTag("recipe-detach").assertIsEnabled().assertTextContains("Don’t count that shot").performClick()
        VmHarness.idleUntil("taken out") { !run.busy && VmHarness.rows(vm).none { it.run != null } }
        compose.waitForIdle()
        assertTrue(run.live)
        assertTrue(!there("recipe-curve") && !there("recipe-detach"))
    }

    @Test
    fun `an aborted shot's curve goes with it, and comes back with its Undo`() {
        brew(phone = false) { shot -> listOf(shot("s_shot0001", 31), hand("s_serve001", "Serve")) }
        start()
        de1(4, 4)
        de1(4, 5)
        repeat(4) {
            VmHarness.advance(250)
            feed(NotificationSource.DE1_SHOT_SAMPLE, ByteArray(19).also { b -> b[0] = it.toByte(); b[2] = 0x60; b[4] = 0x20; b[8] = 0x5C; b[11] = 0x5D })
        }
        de1(2, 0)
        VmHarness.idleUntil("the discard") { ui.discardToastMessage != null }
        compose.waitForIdle()
        assertNull(run.shotRunId)
        assertTrue(run.live && !there("recipe-curve"))
        VmHarness.idleUntil("kept") { VmHarness.onMain("undo") { vm.undoDiscardShot() }; VmHarness.idle(); ui.lastShot != null }
        compose.waitForIdle()
        assertEquals(run.view?.runId, run.shotRunId)
    }

    /** Nothing can start: the ready page says why, beside the shot it would pull. */
    @Test
    fun `the tablet's ready page says why Start is off`() {
        brew(phone = false) { shot -> listOf(shot("s_shot0001", 31)) }
        val store = MainViewModel::class.java.getDeclaredField("_ui").apply { isAccessible = true }.get(vm) as UiStore
        store.update { it.copy(recipeRun = it.recipeRun.copy(off = RecipesOff.entries.first(), stopped = true)) }
        compose.waitForIdle()
        assertTrue(there("recipe-plan") && there("recipes-off") && there("recipe-run-stopped"))
        // The drink it plans, whatever rests on the scale.
        seen("→ 31 g")
        assertTrue(there("shot-dose"))
        compose.onNodeWithTag("recipe-main").assertIsNotEnabled()
    }

    @Test
    fun `a Shot step skipped shows no earlier shot's curve`() {
        brew(phone = false) { shot -> listOf(hand("s_one00001", "Warm"), shot("s_shot0001", 31), hand("s_serve001", "Serve")) }
        pour()
        de1(2, 0)
        arm()
        tapBig()
        VmHarness.idleUntil("running") { run.live }
        vm.recipeAct(RunActionKind.Next)
        VmHarness.idleUntil("at the shot") { run.view?.current == "s_shot0001" }
        vm.recipeAct(RunActionKind.Skip)
        VmHarness.idleUntil("skipped") { run.view?.current == "s_serve001" }
        compose.waitForIdle()
        assertTrue(run.live && vm.live.value.shotTelemetry.isNotEmpty())
        stepPage("skipped", curve = false)
    }

    /** Run [during] with the store taken, as while another write lands: a save waits for it, a tap doesn't (X66). */
    private fun whileStoreBusy(during: () -> Unit) {
        VmHarness.idleUntil("the store") { coffee.crema.persist.StoreLock.mutex.tryLock() }
        try { during() } finally { coffee.crema.persist.StoreLock.mutex.unlock() }
    }

    /** The core's clock moves on past the last tap, as the 1 s tick or a notification does. */
    private fun tick() {
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onTick((SystemClock.elapsedRealtime() + 15).toULong()))
        settle()
    }

    private val steps = { shot: (String, Int) -> String ->
        listOf(hand("s_one00001", "Warm"), """{"id":"s_water001","kind":"water","amount":{"mode":"grams","value":120}}""",
            shot("s_shot0001", 31), hand("s_serve001", "Serve"), hand("s_tidy0001", "Tidy"))
    }

    @Test
    fun `a tap goes through while the store is busy, and is written after`() {
        brew(phone = false, steps = steps)
        arm()
        tapBig()
        VmHarness.idleUntil("running") { run.live && !run.busy }
        // Next on a hand step, Skip on the machine's, then Back.
        for ((kind, then) in listOf(RunActionKind.Next to "s_water001", RunActionKind.Skip to "s_shot0001", RunActionKind.Skip to "s_serve001",
            RunActionKind.Next to "s_tidy0001", RunActionKind.Back to "s_serve001")) {
            val told = ui.userMessages
            whileStoreBusy {
                vm.recipeAct(kind)
                VmHarness.idleUntil("$kind answered") { !run.busy && run.view?.current == then }
                tick()
                assertTrue(!VmHarness.library(vm).recipeInputSettled, "$kind waits to be written")
            }
            assertEquals(told, ui.userMessages)
            VmHarness.idleUntil("$kind written") { VmHarness.library(vm).recipeInputSettled }
            assertEquals(then, run.view?.current, "$kind: ${ui.userMessages}")
        }
    }

    @Test
    fun `Next right after hot water ends the recipe while the pour is still being saved`() {
        brew(phone = false) { shot -> listOf(shot("s_shot0001", 31), hand("s_serve001", "Serve")) }
        arm()
        start()
        pour()
        var told = ui.userMessages
        whileStoreBusy {
            de1(2, 0)
            de1(6, 5)
            de1(2, 0)
            assertTrue(!VmHarness.library(vm).recipeInputSettled, "still saving")
            told = ui.userMessages
            vm.recipeAct(RunActionKind.Next)
            VmHarness.idleUntil("Next answered") { !run.busy && !run.live }
            assertTrue(!VmHarness.library(vm).recipeInputSettled, "the pour still waits")
        }
        VmHarness.idleUntil("all written") { VmHarness.library(vm).recipeInputSettled }
        assertTrue(!run.live, "the recipe ended: ${ui.userMessages}")
        assertTrue(ui.userMessages.none { "busy" in it }, "${ui.userMessages - told.toSet()}")
    }

    @Test
    fun `a tap on a step the machine has since left is refused, and the next step stays`() {
        for (kind in listOf(RunActionKind.Next, RunActionKind.Skip, RunActionKind.Pause, RunActionKind.End)) {
            if (kind == RunActionKind.Next) brew(phone = false, steps = steps)
            arm()
            tapBig()
            VmHarness.idleUntil("running") { run.live && !run.busy && run.view?.current == "s_one00001" }
            val told = ui.userMessages.count { it == "That has already moved on" }
            // The recipe's hot water, poured at the group head meanwhile: done
            // by the tap's turn, or still running.
            val done = kind == RunActionKind.Next || kind == RunActionKind.Skip
            // The button as shown before the machine moved the run on.
            val shown = assertNotNull(run.view?.press)
            de1(6, 5)
            VmHarness.advance(10_000)
            if (done) de1(2, 0)
            settle()
            assertEquals(if (done) "s_shot0001" else "s_water001", run.view?.current)
            vm.recipeAct(kind, pressed = shown)
            VmHarness.idleUntil("$kind answered") { !run.busy }
            assertEquals(told + 1, ui.userMessages.count { it == "That has already moved on" }, "$kind: ${ui.userMessages}")
            if (!done) de1(2, 0)
            assertEquals("s_shot0001", run.view?.current, "$kind")
            assertEquals(RunPhase.Running, run.view?.phase, "$kind")
            VmHarness.idleUntil("$kind: the pour is saved") { VmHarness.library(vm).recipeInputSettled }
            VmHarness.onMain("ended") { vm.recipeRun.act(RunActionKind.End) }
            assertTrue(!run.live)
        }
    }

    @Test
    fun `a press held while the step changes is no press on the next one`() {
        brew(phone = false) { _ -> listOf(hand("s_one00001", "Warm"), hand("s_two00001", "Grind"), hand("s_serve001", "Serve")) }
        arm()
        tapBig()
        VmHarness.idleUntil("running") { run.live && !run.busy }
        for ((tag, then) in listOf("recipe-act-end" to "s_two00001", "recipe-main" to "s_serve001")) {
            val told = ui.userMessages
            compose.onNodeWithTag(tag).performTouchInput { down(center) }
            VmHarness.onMain("moved on") { vm.recipeRun.act(RunActionKind.Skip) }
            VmHarness.idleUntil(then) { run.view?.current == then && !run.busy }
            compose.waitForIdle()
            compose.onNodeWithTag(tag).performTouchInput { up() }
            settle()
            VmHarness.idleUntil("settled") { !run.busy }
            assertTrue(run.live, tag)
            assertEquals(then, run.view?.current, tag)
            assertEquals(told, ui.userMessages, tag)
        }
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
    fun `the weight tile says why it doesn't tare as a recipe's shot starts`() {
        brew(phone = false) { shot -> listOf(shot("s_shot0001", 31)) }
        val scale = VesselScale(vm)
        (MainViewModel::class.java.getDeclaredField("_ui").apply { isAccessible = true }.get(vm) as UiStore)
            .update { it.copy(scales = it.scales.copy(cupScale = it.cupScale.copy(state = ScaleBleManager.State.READY))) }
        fun tile() = compose.onAllNodes(hasText("WEIGHT", ignoreCase = true) and hasClickAction()).fetchSemanticsNodes().size
        vm.pickProfile(ui.activeProfileId!!)
        VmHarness.idle()
        compose.waitForIdle()
        assertEquals(1, tile(), "the espresso page's tile tares")
        compose.onNodeWithTag("weight-tile").performClick()
        settle()
        assertEquals(listOf(coffee.crema.core.ScaleRole.Cup), scale.tares.toList())
        vm.pickRecipe(id)
        VmHarness.idle()
        arm()
        start()
        shotPage("starting")
        compose.onNodeWithTag("weight-tile").performClick()
        settle()
        assertEquals(1, scale.tares.size, "no other tare")
        assertTrue("Can’t tare now · the shot is about to start" in vm.ui.value.userMessages)
    }

    @Test
    fun `a recipe without a Shot step keeps its page while a shot runs`() {
        brew(phone = false) { listOf(hand("s_one00001", "Warm"), hand("s_serve001", "Serve")) }
        arm()
        tapBig()
        VmHarness.idleUntil("running") { run.live }
        pour()
        stepPage("a shot at the group head", curve = false)
        de1(2, 0)
        stepPage("after it", curve = false)
    }

    /** The shot the espresso was pulled over stays behind it once the recipe has moved on, and in its enlarged graph. */
    private fun keepsTheShotBehind(phone: Boolean) {
        val enlarged = androidx.compose.runtime.mutableStateOf<coffee.crema.ui.screens.ExpandedChart?>(null)
        brew(phone, enlarged) { shot -> listOf(shot("s_shot0001", 31), hand("s_serve001", "Serve")) }
        val profile = ui.profiles.first { it.id != ui.activeProfileId }
        val earlier = stepsShot("earlier").copy(completedAtMs = System.currentTimeMillis() - 7_200_000, profileId = profile.id, bean = null)
        assertTrue(kotlinx.coroutines.runBlocking { VmHarness.library(vm).historyStoreForTest.save(listOf(earlier)) })
        vm.setGraphBehind(coffee.crema.core.GraphBehind.Last)
        arm()
        VmHarness.idleUntil("the earlier shot") { vm.behindShot.value?.id == "earlier" }
        start()
        pour()
        assertEquals("earlier", vm.behindShot.value?.id)
        de1(2, 0)
        stepPage("after the shot", curve = true)
        VmHarness.idleUntil("the shot is saved") { VmHarness.rows(vm).size == 2 }
        compose.waitForIdle()
        assertEquals("earlier", vm.behindShot.value?.id, "not the one just made")
        val label = { at: String -> compose.onAllNodes(hasTestTag("behind-label") and hasAnyAncestor(hasTestTag(at))).fetchSemanticsNodes().size }
        assertEquals(1, label("recipe-curve"))
        compose.onNodeWithTag("recipe-curve").run { if (phone) performScrollTo() }
        compose.onNodeWithTag("recipe-curve-plot").performClick()
        compose.waitForIdle()
        assertNotNull(enlarged.value)
        assertEquals(1, label("enlarged"))
    }

    @Test fun `the earlier shot stays behind a recipe's espresso after it`() = keepsTheShotBehind(phone = false)

    @Test @Config(qualifiers = "w411dp-h891dp") fun `the earlier shot stays behind a recipe's espresso after it, on a phone`() = keepsTheShotBehind(phone = true)
}
