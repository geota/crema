package coffee.crema.ui

import android.app.Application
import android.os.SystemClock
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performSemanticsAction
import androidx.lifecycle.ViewModelStore
import coffee.crema.ble.De1BleManager
import coffee.crema.ble.ScaleBleManager
import coffee.crema.core.DeviceRole
import coffee.crema.core.MachineSession
import coffee.crema.core.MachineState
import coffee.crema.core.NotificationSource
import coffee.crema.core.RunActionKind
import coffee.crema.core.RunPhase
import coffee.crema.core.ScaleRole
import coffee.crema.core.WaterFollowKind
import coffee.crema.core.WaterFollowView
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
import kotlin.test.assertNotNull
import kotlin.test.assertTrue

/**
 * Brew's weight tile is one tile for a profile and a recipe
 * (planning/specs/shared-brew-tiles.md), on the real page of both layouts,
 * over a real VM and the real core: what it shows, and each tare a tap sends.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35], qualifiers = "w1280dp-h800dp-land")
class WeightTileBrewScreenTest {
    @get:Rule val compose = createComposeRule()
    @get:Rule val stage2 = Stage2Rule(enabled = true)

    private val store = ViewModelStore()
    private lateinit var vm: MainViewModel
    private lateinit var scale: VesselScale
    private val ui get() = VmHarness.ownState(vm)

    @Before fun open() = SafeFile.openAllForTest()

    @After fun tearDown() = VmHarness.end(store)

    /** Brew with both scales up, or the brew scale alone, on the picked profile. */
    private fun brew(phone: Boolean, dose: Boolean = true) {
        vm = VmHarness.build(store)
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.idleUntil("the recipe boot") { VmHarness.library(vm).recipeRouteReadyNow }
        feed(NotificationSource.DE1_STATE, byteArrayOf(2, 0))
        scale = VesselScale(vm, SystemClock.elapsedRealtime().toULong())
        if (dose) {
            assertNotNull(VmHarness.bridge(vm).connectDoseScale("BOOKOO_SC", emptyList()))
            scale.link(ScaleRole.Dose, ScaleBleManager.State.READY)
        }
        VmHarness.idle()
        patch { it.copy(bleState = De1BleManager.State.READY) }
        VmHarness.onMain("the chip") { vm.refreshWeightChip() }
        compose.setContent { CremaTheme { if (phone) PhoneBrewScreen(vm, onNav = {}, onConnect = {}) else BrewScreen(vm, onNav = {}, onConnect = {}) } }
        settle()
    }

    private fun feed(source: NotificationSource, bytes: ByteArray) =
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onNotification(source, bytes, SystemClock.elapsedRealtime().toULong()))

    private fun patch(edit: (MainUiState) -> MainUiState) =
        (MainViewModel::class.java.getDeclaredField("_ui").apply { isAccessible = true }.get(vm) as UiStore).update(edit)

    private fun settle() {
        repeat(2) {
            VmHarness.drainCoreLane(vm)
            VmHarness.idle()
        }
        compose.waitForIdle()
    }

    /** Store [steps] as a recipe and pick it. */
    private fun pick(vararg steps: String) {
        val doc = """{"v":1,"id":"recipe:example-drink","name":"Example drink","steps":[${steps.joinToString(",")}],"createdAt":1,"updatedAt":1}"""
        vm.pickRecipe(assertNotNull(VmHarness.guidedBrew(vm).docEdits.store(doc)))
        settle()
    }

    private fun shot(): String {
        val held = ui.profiles.first { it.id != ui.activeProfileId }.id
        return """{"id":"s_shot0001","kind":"shot","profile":{"type":"profile","id":"$held","name":"Example"},"doseG":17,"yieldTarget":{"mode":"grams","value":31}}"""
    }

    /** Start the recipe's first step, one by hand. */
    private fun start() {
        VmHarness.advance(1_100)
        compose.onNodeWithTag("recipe-main").performClick()
        VmHarness.idleUntil("running") { ui.recipeRun.live }
        settle()
    }

    /** The brew scale reads [g], and the run hears it more than once. */
    private fun reads(g: Double) = repeat(3) {
        // The app's clock goes with the scale's: a reading from behind it is refused as late.
        VmHarness.advance(1_500)
        scale.hold(g)
        VmHarness.settleRecipeFeed(vm)
        settle()
    }

    private fun tile() = compose.onNodeWithTag("weight-tile")

    private fun says(text: String) =
        compose.onAllNodes(hasText(text, substring = true, ignoreCase = true) and (hasTestTag("weight-tile") or hasAnyAncestor(hasTestTag("weight-tile"))), useUnmergedTree = true)
            .fetchSemanticsNodes().isNotEmpty()

    private fun tappable() = tile().fetchSemanticsNode().config.getOrNull(SemanticsActions.OnClick) != null

    private fun tap() {
        tile().performSemanticsAction(SemanticsActions.OnClick)
        settle()
    }

    private fun tares() = scale.tares.toList().also { scale.tares.clear() }

    private fun theDoseTile(phone: Boolean) {
        brew(phone)
        assertTrue(says("Dose"), "on the profile page")
        tap()
        assertEquals(listOf(ScaleRole.Dose), tares(), "the profile page")
        // A recipe's own page before Start: the same tile.
        pick(shot(), HAND)
        assertEquals("recipe:example-drink", ui.runnerRecipe()?.id)
        assertTrue(says("Dose"), "on the recipe page")
        tap()
        assertEquals(listOf(ScaleRole.Dose), tares(), "the recipe page")
        // And by the picker.
        tile().performSemanticsAction(SemanticsActions.OnLongClick)
        settle()
        compose.onNodeWithText("Tare now").performClick()
        settle()
        assertEquals(listOf(ScaleRole.Dose), tares(), "the recipe page's picker")
    }

    @Test fun `on the tablet a tap on a recipe's dose tile tares the dose scale, as a profile's does`() = theDoseTile(phone = false)

    @Test @Config(qualifiers = PHONE) fun `on the phone a tap on a recipe's dose tile tares the dose scale, as a profile's does`() = theDoseTile(phone = true)

    /** The brew scale alone: a recipe's tile tares it before Start and after Done, as a profile's does, and so does its picker. */
    private fun theBrewTile(phone: Boolean) {
        brew(phone)
        scale.link(ScaleRole.Dose, ScaleBleManager.State.DISCONNECTED)
        VmHarness.applyCoreOutput(vm, VmHarness.bridge(vm).disconnectDoseScale())
        VmHarness.onMain("the chip") { vm.refreshWeightChip() }
        settle()
        tap()
        assertEquals(listOf(ScaleRole.Cup), tares(), "the profile page")
        pick(HAND, STEAM)
        taresTheBrewScale("before Start")
        // Hot water pours: the tare goes to the core, which refuses it and says so.
        feed(NotificationSource.DE1_STATE, byteArrayOf(6, 5))
        settle()
        patch { it.copy(userMessages = emptyList()) }
        vm.tapWeight(ScaleRole.Cup)
        settle()
        assertEquals(emptyList(), tares(), "hot water")
        assertTrue(vm.ui.value.userMessages.any { it.startsWith("Tare ignored — hot water is pouring") }, "${vm.ui.value.userMessages}")
        feed(NotificationSource.DE1_STATE, byteArrayOf(2, 0))
        settle()
        start()
        for (step in listOf("s_hand0001", "s_steam001")) {
            VmHarness.idleUntil(step) { ui.recipeRun.view?.current == step }
            vm.recipeAct(RunActionKind.Skip)
            settle()
        }
        VmHarness.idleUntil("done") { ui.recipeRun.finishedOf("recipe:example-drink") != null && !ui.recipeRun.live }
        settle()
        taresTheBrewScale("after Done")
    }

    private fun taresTheBrewScale(at: String) {
        tap()
        assertEquals(listOf(ScaleRole.Cup), tares(), at)
        tile().performSemanticsAction(SemanticsActions.OnLongClick)
        settle()
        compose.onNodeWithText("Tare now").performClick()
        settle()
        assertEquals(listOf(ScaleRole.Cup), tares(), "$at, the picker")
    }

    @Test fun `on the tablet a recipe's brew scale tile tares it before Start and after Done`() = theBrewTile(phone = false)

    @Test @Config(qualifiers = PHONE) fun `on the phone a recipe's brew scale tile tares it before Start and after Done`() = theBrewTile(phone = true)

    /** A recipe made only by hand: the tile before Start and after Done, and none with no scale. */
    private fun theHandTile(phone: Boolean) {
        val tag = if (phone) "weight-tile" else "recipe-run-weight"
        fun at() = compose.onNodeWithTag(tag).fetchSemanticsNode().boundsInRoot
        fun tares(at: String) {
            compose.onNodeWithTag(tag).performSemanticsAction(SemanticsActions.OnClick)
            settle()
            assertEquals(listOf(ScaleRole.Cup), tares(), at)
        }
        brew(phone, dose = false)
        pick(HAND, POUR)
        tares("before Start")
        val ready = at()
        start()
        if (!phone) assertEquals(ready, at(), "nothing jumps when the run starts")
        for (step in listOf("s_hand0001", "s_pour0001")) {
            VmHarness.idleUntil(step) { ui.recipeRun.view?.current == step }
            if (step == "s_pour0001") scale.hold(200.0)
            vm.recipeAct(RunActionKind.Skip)
            settle()
        }
        VmHarness.idleUntil("done") { ui.recipeRun.finishedOf("recipe:example-drink") != null && !ui.recipeRun.live }
        settle()
        tares("after Done")
        scale.link(ScaleRole.Cup, ScaleBleManager.State.DISCONNECTED)
        settle()
        compose.onNodeWithTag(tag).assertDoesNotExist()
    }

    /**
     * After Done with both scales up: the last cup still on the scale starts
     * nothing; its note asks for a tare, the tile shows that scale and sends
     * it, and the next pour starts the run.
     */
    private fun theNextCup(phone: Boolean) {
        fun there(tag: String) = compose.onAllNodesWithTag(tag).fetchSemanticsNodes().isNotEmpty()
        val cup = if (phone) "weight-tile" else "recipe-run-weight"
        fun shows(at: String, dose: Boolean) {
            VmHarness.onMain("the chip") { vm.refreshWeightChip() }
            settle()
            if (phone) assertEquals(dose, says("Dose"), at) else assertEquals(listOf(dose, !dose), listOf(there("recipe-run-dose"), there(cup)), at)
        }
        brew(phone)
        pick(POUR)
        shows("before Start", dose = true)
        start()
        reads(200.0)
        vm.recipeAct(RunActionKind.Skip)
        VmHarness.idleUntil("done") { ui.recipeRun.finishedOf("recipe:example-drink") != null && !ui.recipeRun.live }
        settle()
        shows("the Done card", dose = true)
        vm.dismissRecipeDone()
        settle()
        reads(200.0)
        assertTrue(!ui.recipeRun.live, "the cup left standing")
        compose.onNodeWithText(NOTE).assertExists()
        shows("the note", dose = false)
        tares()
        compose.onNodeWithTag(cup).performSemanticsAction(SemanticsActions.OnClick)
        settle()
        assertEquals(listOf(ScaleRole.Cup), tares())
        // The scale reads what the tare leaves, then the pour.
        reads(0.0)
        assertTrue(!ui.recipeRun.live, "a tare starts nothing")
        compose.onNodeWithText(NOTE).assertDoesNotExist()
        shows("the note gone", dose = true)
        reads(20.0)
        VmHarness.idleUntil("the pour starts it") { ui.recipeRun.live }
    }

    @Test fun `on the tablet after Done the note's tare by the tile lets the next pour start`() = theNextCup(phone = false)

    @Test @Config(qualifiers = PHONE) fun `on the phone after Done the note's tare by the tile lets the next pour start`() = theNextCup(phone = true)

    @Test fun `on the tablet a hand recipe has the tile before Start and after Done`() = theHandTile(phone = false)

    @Test @Config(qualifiers = PHONE) fun `on the phone a hand recipe has the tile before Start and after Done`() = theHandTile(phone = true)

    /** [check] with [state] on the page. Where the core's own view of the run landed over it meanwhile, once more. */
    private fun under(why: String, state: (MainUiState) -> MainUiState, check: () -> Unit) {
        repeat(5) {
            VmHarness.settleRecipeFeed(vm)
            settle()
            val put = state(ui).recipeRun.view
            patch { state(it).copy(userMessages = emptyList()) }
            compose.waitForIdle()
            val failed = runCatching(check).exceptionOrNull()
            if (ui.recipeRun.view == put) return failed?.let { throw it } ?: Unit
        }
        error("the core's view kept landing: $why")
    }

    /** Every state of a live run: no tap, hold or "Tare now" tares the brew scale, and each tap says why. */
    private fun liveRun(phone: Boolean) {
        brew(phone)
        pick(HAND, shot())
        start()
        val hand = ui.recipeRun
        fun view(f: (coffee.crema.core.RecipeRunView) -> coffee.crema.core.RecipeRunView) = { s: MainUiState -> s.copy(recipeRun = hand.copy(view = f(hand.view!!))) }
        val states: List<Pair<String, (MainUiState) -> MainUiState>> = listOf(
            SHIFT to view { it },
            SHIFT to view { it.copy(phase = RunPhase.Paused) },
            WATER to view { it.copy(waterFollow = WaterFollowView(WaterFollowKind.Countdown, "s_hand0001")) },
            WATER to view { it.copy(starting = MachineSession.Water) },
            "Can’t tare now · the shot is about to start" to view { it.copy(current = "s_shot0001", starting = MachineSession.Shot) },
            "Can’t tare now · the recipe uses this scale" to view { it.copy(current = "s_shot0001") },
            "Tare ignored — hot water is pouring" to { s -> view { it.copy(current = "s_shot0001") }(s).copy(machineStateName = MachineState.HotWater) },
            "Tare ignored — a shot is running" to { s -> view { it.copy(current = "s_shot0001") }(s).copy(machineStateName = MachineState.Espresso) },
        )
        for ((why, state) in states) under(why, state) {
            // The phone's page of a running shot has no tile to tap.
            val drawn = !(phone && ui.machineStateName == MachineState.Espresso)
            assertEquals(drawn, compose.onAllNodesWithTag("weight-tile").fetchSemanticsNodes().isNotEmpty(), why)
            if (drawn) {
                assertTrue(!says("Dose"), why)
                tap()
                assertTrue(vm.ui.value.userMessages.any { it.startsWith(why) }, "$why: ${vm.ui.value.userMessages}")
                assertEquals(null, tile().fetchSemanticsNode().config.getOrNull(SemanticsActions.OnLongClick), "$why: no picker")
            }
            // A picker left open from before Start taps the same rule.
            vm.tapWeight(ScaleRole.Cup)
            settle()
        }
        // On the dose scale: the run's own weight, refused the same way.
        under("the dose scale", { s -> view { it.copy(weighsOn = DeviceRole.DoseScale) }(s).copy(machineStateName = MachineState.Idle) }) {
            assertTrue(says("Dose"))
            tap()
            assertTrue(vm.ui.value.userMessages.any { it.startsWith(SHIFT) })
        }
        assertEquals(emptyList(), tares())
    }

    @Test fun `on the tablet a live recipe never tares the brew scale`() = liveRun(phone = false)

    @Test @Config(qualifiers = PHONE) fun `on the phone a live recipe never tares the brew scale`() = liveRun(phone = true)

    /** The brew scale is up but quiet, after a shot the core estimated at 36 g. */
    private fun quietScale(phone: Boolean) {
        brew(phone)
        pick(ADD, shot())
        start()
        @Suppress("UNCHECKED_CAST")
        val live = MainViewModel::class.java.getDeclaredField("_live").apply { isAccessible = true }.get(vm) as kotlinx.coroutines.flow.MutableStateFlow<LiveTelemetry>
        live.value = live.value.copy(scaleWeightG = null, estimatedWeightG = 36f)
        settle()
        assertTrue(!says("36") && !says("est."), "the last shot's estimate")
        assertTrue(says("\u2014"))
        // The step adds 50 g to what is there: no total to show beside the scale's weight.
        scale.hold(100.0)
        settle()
        assertTrue(says("100.0"))
        assertTrue(!says("target") && !says("50"), "the Add step's grams")
    }

    @Test fun `on the tablet a live recipe's tile reads only the scale`() = quietScale(phone = false)

    @Test @Config(qualifiers = PHONE) fun `on the phone a live recipe's tile reads only the scale`() = quietScale(phone = true)

    private companion object {
        const val NOTE = "Lift the cup or tare to start on the pour"
        const val PHONE = "w411dp-h1200dp"
        const val HAND = """{"id":"s_hand0001","kind":"instruction","label":"Warm the cup","body":"Warm the cup"}"""
        const val POUR = """{"id":"s_pour0001","kind":"pour","target":{"mode":"total","g":250}}"""
        const val STEAM = """{"id":"s_steam001","kind":"steam","milkG":130,"texture":"silky"}"""
        const val ADD = """{"id":"s_add00001","kind":"add","label":"Add water","target":{"mode":"add","g":50,"on":"cupScale"}}"""
        const val SHIFT = "Can’t tare mid-brew · the targets would shift"
        const val WATER = "Can’t tare now · the water is about to start"
    }
}
