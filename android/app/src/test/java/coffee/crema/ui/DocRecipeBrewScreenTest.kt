package coffee.crema.ui

import android.app.Application
import android.os.SystemClock
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTouchInput
import androidx.lifecycle.ViewModelStore
import coffee.crema.ble.De1BleManager
import coffee.crema.core.NotificationSource
import coffee.crema.core.SteamStopBy
import coffee.crema.core.WriteTarget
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
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * A recipe only the recipe boot's runner brews (a machine step; #1066) on
 * Brew, both layouts, over a real VM and the real core: the picker lists it,
 * a pick shows the runner's ready card with its steps, and Start starts it.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35], qualifiers = "w1280dp-h800dp-land")
class DocRecipeBrewScreenTest {
    @get:Rule val compose = createComposeRule()
    @get:Rule val stage2 = Stage2Rule(enabled = true)

    private val store = ViewModelStore()

    @Before fun open() = SafeFile.openAllForTest()

    @After fun tearDown() {
        VmHarness.end(store)
    }

    private val name = "Example shot"

    /** A recipe-boot session with a recipe of two shots stored, or of two pours by hand, or of a pour and then a shot ([mixed]), on a profile the library holds: its id. */
    private fun session(byHand: Boolean = false, mixed: Boolean = false): Pair<MainViewModel, String> {
        val vm = VmHarness.build(store)
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.idleUntil("the recipe boot") { VmHarness.library(vm).recipeRouteReadyNow }
        VmHarness.bridge(vm).onNotification(NotificationSource.DE1_STATE, byteArrayOf(2, 0), 0uL)
        val held = VmHarness.ownState(vm).profiles.first().id
        val shot = { id: String ->
            """{"id":"$id","kind":"shot","profile":{"type":"profile","id":"$held","name":"Example"},"doseG":18,"yieldTarget":{"mode":"grams","value":36}}"""
        }
        val pour = { id: String, g: Int -> """{"id":"$id","kind":"pour","target":{"mode":"total","g":$g}}""" }
        val steps = when {
            mixed -> pour("s_pour0000", 250) + "," + shot("s_shot0001")
            byHand -> pour("s_pour0000", 50) + "," + pour("s_pour0001", 250)
            else -> shot("s_shot0000") + "," + shot("s_shot0001")
        }
        val brew = if (byHand || mixed) """"brew":{"method":"v60","doseG":15,"water":{"mode":"grams","value":250}},""" else ""
        val doc = """{"v":1,"id":"recipe:example-shot","name":"$name",$brew"steps":[$steps],"createdAt":1,"updatedAt":1}"""
        val id = assertNotNull(VmHarness.guidedBrew(vm).docEdits.store(doc))
        VmHarness.idle()
        return vm to id
    }

    @Test
    @Config(qualifiers = "w411dp-h891dp")
    fun `the phone picks a machine recipe from its dropdown and starts it from the runner`() {
        val (vm, id) = session()
        compose.setContent { CremaTheme { PhoneBrewScreen(vm, onNav = {}, onConnect = {}) } }
        compose.waitForIdle()
        // The strip opens the dropdown; a recipe never made is found by its search (§5.2).
        val profile = VmHarness.ownState(vm).activeProfile()?.name ?: "No profile loaded"
        compose.onNode(hasText(profile) and hasClickAction()).performClick()
        compose.waitForIdle()
        compose.onNodeWithTag("dd-search").performTextInput(name.dropLast(1))
        compose.waitForIdle()
        compose.onNodeWithText(name, useUnmergedTree = true).performClick()
        compose.waitForIdle()
        assertEquals(id, VmHarness.ownState(vm).activeRecipeId)
        // No method label for a recipe with no hand brew (the core's summary).
        assertEquals(1, compose.onAllNodesWithText(name, useUnmergedTree = true).fetchSemanticsNodes().size, "the strip's title, no method after it")
        compose.onNodeWithTag("recipe-run-ready").assertExists()
        // The card lists the core's two steps.
        val steps = assertNotNull(vm.recipePreviewSteps(id))
        assertEquals(2, steps.size)
        assertEquals(2, compose.onAllNodesWithText(steps.first().label, useUnmergedTree = true).fetchSemanticsNodes().size)
        // Manual's foot: no Coffee.
        compose.onNodeWithText("Coffee").assertDoesNotExist()
        compose.onNodeWithText("Start", useUnmergedTree = true).assertExists()
        tapBig()
        VmHarness.idleUntil("the core's shot start ran") { vm.live.value.eventLog.any { "weight stop is off for this shot" in it } }
        assertEquals(id, VmHarness.ownState(vm).recipeRun.view?.recipeId)
    }

    @Test
    fun `the tablet's header shows a picked machine recipe and the runner brews it`() {
        val (vm, id) = session()
        vm.pickRecipe(id)
        VmHarness.idle()
        compose.setContent { CremaTheme { BrewScreen(vm, onNav = {}, onConnect = {}) } }
        compose.waitForIdle()
        // "Recipe" over the name, and its steps for a line: no method to show.
        assertEquals(1, compose.onAllNodesWithText("Recipe", ignoreCase = true, useUnmergedTree = true).fetchSemanticsNodes().size, "the header's eyebrow")
        compose.onNodeWithText("Shot → Shot", useUnmergedTree = true).assertExists()
        compose.onNodeWithTag("recipe-run-ready").assertExists()
        compose.onNodeWithTag("manual-edit-recipe").assertExists()
        compose.onNodeWithTag("recipe-main").assertExists()
    }

    // ── The foot's Stop while the machine step's flow runs ───────────────

    /** The screen is up. Before that `compose.waitForIdle()` has nothing to wait for, and takes two real seconds to say so (#881). */
    private var shown = false

    private fun edit(vm: MainViewModel, f: (MainUiState) -> MainUiState) {
        (MainViewModel::class.java.getDeclaredField("_ui").apply { isAccessible = true }.get(vm) as UiStore).update(f)
        if (shown) compose.waitForIdle()
    }

    private fun de1(vm: MainViewModel, state: Int, sub: Int) {
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onNotification(
            NotificationSource.DE1_STATE, byteArrayOf(state.toByte(), sub.toByte()), SystemClock.elapsedRealtime().toULong(),
        ))
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
        compose.waitForIdle()
    }

    /** [vm]'s Brew, with a DE1 without group head controls linked and the recipe picked, and [armed] on its first step. */
    private fun onTheShot(phone: Boolean, byHand: Boolean = false, armed: Boolean = true, mixed: Boolean = false): MainViewModel {
        val (vm, id) = session(byHand, mixed)
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onNotification(
            NotificationSource.DE1_MMR_READ, ByteArray(20).also { it[1] = 0x80.toByte(); it[2] = 0x38; it[3] = 0x1C }, SystemClock.elapsedRealtime().toULong(),
        ))
        vm.pickRecipe(id)
        VmHarness.idle()
        edit(vm) { it.copy(bleState = De1BleManager.State.READY) }
        compose.setContent { CremaTheme { if (phone) PhoneBrewScreen(vm, onNav = {}, onConnect = {}) else BrewScreen(vm, onNav = {}, onConnect = {}) } }
        shown = true
        if (armed) assertTrue(VmHarness.onMain("armed") { vm.recipeRun.arm(id) })
        compose.waitForIdle()
        return vm
    }

    /** A start in another recipe button's place takes a new press, a second later ([coffee.crema.ui.brewlog.PressGuard]). */
    private fun tapBig() {
        VmHarness.advance(1_100)
        compose.onNodeWithTag("recipe-main").performClick()
    }

    private fun foot(label: String) {
        val stop = label == "Stop" || label == "Purge"
        compose.onNodeWithTag("recipe-stop").run { if (stop) assertIsDisplayed().assertIsEnabled().assertTextContains(label) else assertDoesNotExist() }
        compose.onNodeWithTag("recipe-main").run { if (stop) assertDoesNotExist() else assertTextContains(label) }
    }

    /** The shot comes first: no record of it arrives here, so its step stays unconfirmed, as after a lost link. */
    private fun stopsEveryFlow(phone: Boolean) {
        val vm = onTheShot(phone)
        foot("Start")
        for ((name, state) in listOf("shot" to 4, "hot water" to 6, "flush" to 15, "steam" to 5)) {
            de1(vm, state, 5)
            foot("Stop")
            // The runner waits for an action, or for a restart: Stop doesn't.
            edit(vm) { it.copy(recipeRun = it.recipeRun.copy(busy = true, stopped = true)) }
            foot("Stop")
            edit(vm) { it.copy(recipeRun = it.recipeRun.copy(busy = false, stopped = false)) }
            de1(vm, 2, 0)
            assertTrue(compose.onAllNodesWithTag("recipe-stop").fetchSemanticsNodes().isEmpty(), "no Stop after the $name")
        }
    }

    @Test
    fun `on the tablet a machine step's foot is Stop while any flow runs`() = stopsEveryFlow(phone = false)

    @Test
    @Config(qualifiers = "w411dp-h891dp")
    fun `on the phone a machine step's foot is Stop while any flow runs`() = stopsEveryFlow(phone = true)

    @Test
    fun `a shot still starting can be stopped, and steam only the group head stops can't`() {
        val vm = onTheShot(phone = false)
        edit(vm) { it.copy(shotStarting = true) }
        foot("Stop")
        edit(vm) { it.copy(shotStarting = false) }
        foot("Start")
        de1(vm, 5, 5)
        foot("Stop")
        edit(vm) { it.copy(steamMilk = it.steamMilk.copy(view = it.steamMilk.view!!.let { v -> v.copy(running = v.running!!.copy(appStop = false)) })) }
        // Not started: the core refuses a start meanwhile.
        foot("Start")
    }

    /** Brew's Coffee/Stop needs the DE1 ready; its Stop for hot water, a flush and steam doesn't. */
    @Test
    fun `while a reconnect still reads the DE1, only a shot's Stop waits for it, as on Brew`() {
        val vm = onTheShot(phone = false)
        edit(vm) { it.copy(bleState = De1BleManager.State.CONNECTING) }
        for (state in listOf(6, 15, 5)) {
            de1(vm, state, 5)
            foot("Stop")
            de1(vm, 2, 0)
        }
        de1(vm, 4, 5)
        compose.onNodeWithTag("recipe-stop").assertIsNotEnabled()
        edit(vm) { it.copy(bleState = De1BleManager.State.READY) }
        foot("Stop")
    }

    /** Started at the group head or by a remote: this foot is in the place of Brew's own Stop. */
    private fun stops(vm: MainViewModel, then: String) {
        var sent = 0
        vm.de1WritesForTest = { _, _, urgent -> if (urgent) sent++ }
        for (state in listOf(4, 6, 15, 5)) {
            de1(vm, state, 5)
            foot("Stop")
            compose.onNodeWithTag("recipe-stop").performClick()
            VmHarness.drainCoreLane(vm)
            VmHarness.idle()
            assertEquals(1, sent, "state $state stopped")
            sent = 0
            de1(vm, 2, 0)
            foot(then)
        }
    }

    @Test
    fun `a flow during a step by hand can be stopped, then the foot is Next again`() {
        val vm = onTheShot(phone = false, byHand = true)
        tapBig()
        VmHarness.idleUntil("the pour runs") { VmHarness.ownState(vm).recipeRun.live }
        compose.waitForIdle()
        foot("Next")
        stops(vm, then = "Next")
    }

    @Test
    fun `a flow can be stopped with no run armed, and after one ended`() {
        val vm = onTheShot(phone = false, byHand = true, armed = false)
        assertNull(VmHarness.ownState(vm).recipeRun.view?.runId)
        stops(vm, then = "Start")
        tapBig()
        VmHarness.idleUntil("the pour runs") { VmHarness.ownState(vm).recipeRun.run { live && !busy } } // a tap while busy is dropped
        compose.waitForIdle()
        VmHarness.advance(400)
        compose.onNodeWithTag("recipe-act-end").performClick()
        VmHarness.idleUntil("the run ended") { !VmHarness.ownState(vm).recipeRun.live }
        compose.waitForIdle()
        stops(vm, then = "Start")
    }

    // ── Wake in place of a start that needs the sleeping DE1 ─────────────

    /** The foot is Wake, and nothing else. */
    private fun footWakes() {
        compose.onNodeWithTag("recipe-wake").assertIsDisplayed().assertIsEnabled().assertTextContains("Wake")
        compose.onNodeWithTag("recipe-main").assertDoesNotExist()
        compose.onNodeWithTag("recipe-stop").assertDoesNotExist()
    }

    /** What is asked of the DE1's state from here on. The link is up, as the BLE manager reports it: a wake waits for one. */
    private fun asked(vm: MainViewModel): List<Int> {
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).idleSleep(idleSleepInputJson(linkInput(true)), SystemClock.elapsedRealtime().toULong()))
        val asked = java.util.concurrent.CopyOnWriteArrayList<Int>()
        vm.de1WritesForTest = { target, bytes, _ -> if (target == WriteTarget.De1RequestedState) asked += bytes[0].toInt() }
        return asked
    }

    private fun tapWake(vm: MainViewModel) {
        compose.onNodeWithTag("recipe-wake").performClick()
        VmHarness.drainCoreLane(vm)
        // A wake waits out the guard after a profile upload.
        VmHarness.advance(2_000)
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
        compose.waitForIdle()
    }

    private fun aMachineRecipeWakes(phone: Boolean, mixed: Boolean) {
        val vm = onTheShot(phone, armed = false, mixed = mixed)
        val asked = asked(vm)
        foot("Start")
        de1(vm, 0, 0)
        footWakes()
        tapWake(vm)
        assertEquals(listOf(2), asked, "one wake")
        assertNull(VmHarness.ownState(vm).recipeRun.view?.runId, "nothing armed")
        assertFalse(vm.ui.value.shotStarting)
        de1(vm, 2, 0)
        compose.onNodeWithTag("recipe-wake").assertDoesNotExist()
        foot("Start")
        // Not connected: Start, as before.
        de1(vm, 0, 0)
        edit(vm) { it.copy(bleState = De1BleManager.State.DISCONNECTED) }
        foot("Start")
    }

    @Test
    fun `on the tablet a machine recipe shows Wake while the DE1 sleeps, and a tap only wakes it`() = aMachineRecipeWakes(phone = false, mixed = false)

    @Test
    @Config(qualifiers = "w411dp-h891dp")
    fun `on the phone a recipe with a machine step later on shows Wake while the DE1 sleeps`() = aMachineRecipeWakes(phone = true, mixed = true)

    @Test
    fun `an armed machine recipe shows Wake once the DE1 sleeps`() {
        val vm = onTheShot(phone = false)
        de1(vm, 0, 0)
        footWakes()
    }

    @Test
    fun `a recipe by hand keeps Start while the DE1 sleeps`() {
        val vm = onTheShot(phone = false, byHand = true, armed = false)
        de1(vm, 0, 0)
        foot("Start")
        compose.onNodeWithTag("recipe-wake").assertDoesNotExist()
    }

    @Test
    fun `in a run a hand step keeps Next while the DE1 sleeps, a machine step waiting to start shows Wake, and Stop wins`() {
        val vm = onTheShot(phone = false, mixed = true)
        tapBig()
        VmHarness.idleUntil("the pour runs") { VmHarness.ownState(vm).recipeRun.run { live && !busy } } // a tap while busy is dropped
        val asked = asked(vm)
        de1(vm, 0, 0)
        foot("Next")
        tapBig()
        VmHarness.idleUntil("the shot's step") { VmHarness.ownState(vm).recipeRun.view?.current == "s_shot0001" }
        compose.waitForIdle()
        footWakes()
        edit(vm) { it.copy(shotStarting = true) }
        foot("Stop")
        compose.onNodeWithTag("recipe-wake").assertDoesNotExist()
        edit(vm) { it.copy(shotStarting = false) }
        val run = VmHarness.ownState(vm).recipeRun.view
        tapWake(vm)
        assertEquals(listOf(2), asked, "one wake")
        val after = VmHarness.ownState(vm).recipeRun.view
        assertEquals(run?.runId to "s_shot0001", after?.runId to after?.current, "the run waits on its step")
        assertFalse(vm.ui.value.shotStarting)
        de1(vm, 2, 0)
        foot("Start")
    }

    /** Held on one while the DE1 goes to the other, then let go: neither lands. */
    @Test
    fun `a press begun on Wake never starts the recipe, nor one on Start wakes the DE1`() {
        val vm = onTheShot(phone = false, armed = false)
        val asked = asked(vm)
        for ((tag, from, to) in listOf(Triple("recipe-wake", 0, 2), Triple("recipe-main", 2, 0))) {
            de1(vm, from, 0)
            val at = compose.onNodeWithTag(tag).fetchSemanticsNode().boundsInRoot.center
            compose.onRoot().performTouchInput { down(at) }
            de1(vm, to, 0)
            compose.onRoot().performTouchInput { up() }
            VmHarness.drainCoreLane(vm)
            VmHarness.advance(2_000)
            compose.waitForIdle()
            assertEquals(emptyList(), asked, tag)
            assertNull(VmHarness.ownState(vm).recipeRun.view?.runId, tag)
        }
    }

    /** The DE1 moved on between the button's drawing and the tap. */
    @Test
    fun `a tap on a Stop drawn before the wand puffs, or before the flow ended, sends nothing`() {
        val vm = onTheShot(phone = false)
        var sent = 0
        vm.de1WritesForTest = { _, _, urgent -> if (urgent) sent++ }
        for ((state, sub) in listOf(5 to 20, 2 to 0)) {
            de1(vm, 5, 7)
            foot("Stop")
            val drawn = assertNotNull(compose.onNodeWithTag("recipe-stop").fetchSemanticsNode().config[SemanticsActions.OnClick].action)
            // No frame is drawn until the tap is handled.
            compose.mainClock.autoAdvance = false
            de1(vm, state, sub)
            drawn()
            compose.mainClock.autoAdvance = true
            VmHarness.drainCoreLane(vm)
            VmHarness.idle()
            assertEquals(0, sent, "state $state/$sub")
            de1(vm, 2, 0)
        }
    }

    /** The steam now running ends at the DE1: whether the app had asked for that. */
    private fun appStoppedSteam(vm: MainViewModel): Boolean {
        VmHarness.advance(3_000)
        de1(vm, 2, 0)
        return assertNotNull(vm.ui.value.steamMilk.lastStop, "the core recorded the steam").by == SteamStopBy.App
    }

    /** The label a press began on is the only one it can land on, both ways. */
    private fun pressesStayOnTheirLabel(phone: Boolean) {
        val vm = onTheShot(phone)
        /** Held on [tag] while the DE1 goes to [state], then let go. */
        fun held(tag: String, state: Int, sub: Int) {
            val at = compose.onNodeWithTag(tag).fetchSemanticsNode().boundsInRoot.center
            compose.onRoot().performTouchInput { down(at) }
            de1(vm, state, sub)
            compose.onRoot().performTouchInput { up() }
            VmHarness.drainCoreLane(vm)
            VmHarness.idle()
            compose.waitForIdle()
        }
        // Start, held as steam begins at the machine: not a Stop.
        held("recipe-main", 5, 7)
        foot("Stop")
        assertFalse(appStoppedSteam(vm), "Start landed on Stop")
        // An ordinary press on Stop does stop it.
        de1(vm, 5, 7)
        VmHarness.advance(3_000)
        compose.onNodeWithTag("recipe-stop").performClick()
        assertTrue(appStoppedSteam(vm), "Stop stops")
        // Stop, held as the wand starts to puff: not the Purge now under the finger.
        de1(vm, 5, 7)
        VmHarness.advance(3_000)
        var stops = 0
        vm.de1WritesForTest = { _, _, urgent -> if (urgent) stops++ }
        held("recipe-stop", 5, 20)
        foot("Purge")
        assertEquals(0, stops, "Stop landed on Purge")
        // An ordinary press on Purge sends the stop.
        compose.onNodeWithTag("recipe-stop").performClick()
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
        assertEquals(1, stops, "Purge purges")
        de1(vm, 2, 0)
        // Stop, held as the shot ends by itself: not the button now under the finger.
        de1(vm, 4, 5)
        val messages = vm.ui.value.userMessages.size
        held("recipe-stop", 2, 0)
        // The shot left no record here: its step is lost, and the button asks what became of it.
        foot("Mark done")
        compose.onNodeWithTag("recipe-act-markDone").assertDoesNotExist()
        assertTrue(VmHarness.ownState(vm).recipeRun.live, "Stop landed on something")
        // End, held as steam begins: not a Stop, nor an End.
        held("recipe-act-end", 5, 7)
        foot("Stop")
        assertTrue(VmHarness.ownState(vm).recipeRun.live)
        assertFalse(appStoppedSteam(vm), "End landed on Stop")
        assertEquals(messages, vm.ui.value.userMessages.size, "nothing was asked for, so nothing was refused")
    }

    @Test
    fun `on the tablet a press lands only on the label it began on`() = pressesStayOnTheirLabel(phone = false)

    @Test
    @Config(qualifiers = "w411dp-h891dp")
    fun `on the phone a press lands only on the label it began on`() = pressesStayOnTheirLabel(phone = true)

    // ── Next in the big button's place ──

    private val run get(): RecipeRunUi = VmHarness.ownState(vm0).recipeRun
    private lateinit var vm0: MainViewModel

    /** By hand, then a shot: started, on its pour. */
    private fun onThePour(phone: Boolean = false) {
        vm0 = onTheShot(phone, mixed = true)
        tapBig()
        VmHarness.idleUntil("the pour runs") { run.live && !run.busy }
        compose.waitForIdle()
    }

    /** Two quick taps on Next: the second would be Start's, and a third soon after too. */
    private fun aDoubleTapStartsNothing(phone: Boolean) {
        onThePour(phone)
        val asked = asked(vm0)
        VmHarness.advance(2_000)
        compose.onNodeWithTag("recipe-main").assertTextContains("Next").performClick()
        VmHarness.idleUntil("the shot's step") { run.view?.current == "s_shot0001" && !run.busy }
        compose.waitForIdle()
        foot("Start")
        for (wait in listOf(150L, 350L)) {
            VmHarness.advance(wait)
            compose.onNodeWithTag("recipe-main").performClick()
            VmHarness.drainCoreLane(vm0)
            VmHarness.idle()
            compose.waitForIdle()
            assertFalse(VmHarness.ownState(vm0).shotStarting, "$wait ms after")
        }
        assertEquals(emptyList(), asked)
        // Meant for it, a second on: it starts.
        tapBig()
        VmHarness.idleUntil("the shot is starting") { VmHarness.ownState(vm0).shotStarting }
        // Stop needs no wait.
        compose.waitForIdle()
        compose.onNodeWithTag("recipe-stop").performClick()
        VmHarness.idleUntil("stopped") { !VmHarness.ownState(vm0).shotStarting }
    }

    @Test
    fun `on the tablet a double tap on Next before a shot starts nothing`() = aDoubleTapStartsNothing(phone = false)

    @Test
    @Config(qualifiers = "w411dp-h891dp")
    fun `on the phone a double tap on Next before a shot starts nothing`() = aDoubleTapStartsNothing(phone = true)

    @Test
    fun `a double tap on Next leaves one step, and the last Next gives Start again`() {
        val vm = onTheShot(phone = false, byHand = true)
        vm0 = vm
        tapBig()
        VmHarness.idleUntil("the pour runs") { run.live && !run.busy }
        VmHarness.advance(2_000)
        repeat(2) {
            compose.onNodeWithTag("recipe-main").performClick()
            VmHarness.idleUntil("answered") { !run.busy && run.view?.current == "s_pour0001" }
            compose.waitForIdle()
        }
        assertTrue(run.live, "the second tap ended nothing")
        VmHarness.advance(400)
        compose.onNodeWithTag("recipe-main").assertTextContains("Next").performClick()
        VmHarness.idleUntil("the run ended") { !run.live }
        compose.waitForIdle()
        foot("Start again")
        compose.onNodeWithTag("recipe-run-done").assertExists()
        // Not by the tap that ended it.
        compose.onNodeWithTag("recipe-main").performClick()
        VmHarness.idle()
        assertFalse(run.live)
        tapBig()
        VmHarness.idleUntil("the next cup runs") { run.live }
    }

    @Test
    fun `picking another recipe takes the last one's Done card away`() {
        val vm = onTheShot(phone = false, byHand = true)
        vm0 = vm
        val id = assertNotNull(run.view?.recipeId)
        tapBig()
        VmHarness.idleUntil("the pour runs") { run.live && !run.busy }
        repeat(2) { VmHarness.onMain("next") { vm.recipeRun.act(coffee.crema.core.RunActionKind.Next) } }
        VmHarness.idleUntil("done") { run.finished != null }
        compose.waitForIdle()
        compose.onNodeWithTag("recipe-run-done").assertExists()
        val other = assertNotNull(VmHarness.guidedBrew(vm).docEdits.store("""{"v":1,"id":"recipe:example-tea","name":"Example tea","steps":[{"id":"s_steep001","kind":"steep","durationS":180}],"createdAt":3,"updatedAt":3}"""))
        vm.pickRecipe(other)
        VmHarness.idle()
        compose.waitForIdle()
        compose.onNodeWithTag("recipe-run-done").assertDoesNotExist()
        foot("Start")
        vm.pickRecipe(id)
        VmHarness.idle()
        compose.waitForIdle()
        // Over for good: a cup from before is no news now.
        compose.onNodeWithTag("recipe-run-done").assertDoesNotExist()
    }

    /** What the foot does, by the requests and runner actions its taps cause. */
    @Test
    fun `Stop ends the shot as Brew's does, and the run goes on to its next step`() {
        val vm = onTheShot(phone = false)
        tapBig()
        VmHarness.idleUntil("the shot is starting") { VmHarness.ownState(vm).shotStarting }
        compose.waitForIdle()
        foot("Stop")
        compose.onNodeWithTag("recipe-stop").performClick()
        VmHarness.idleUntil("the start was cancelled") { !VmHarness.ownState(vm).shotStarting }
        compose.waitForIdle()
        foot("Start")
        assertTrue(vm.live.value.eventLog.any { "Shot start ended: Cancelled" in it }, "Brew's Stop")
        assertNotNull(VmHarness.ownState(vm).recipeRun.view?.runId, "the recipe stays")
    }

    @Test
    fun `a card has the core's method and numbers where it has a hand brew, else its steps`() {
        val (vm, id) = session()
        val held = VmHarness.ownState(vm).profiles.first().id
        val shot = """{"id":"s_shot0002","kind":"shot","profile":{"type":"profile","id":"$held","name":"Example"},"doseG":18,"yieldTarget":{"mode":"grams","value":36}}"""
        val brewed = """{"v":1,"id":"recipe:example-mixed","name":"Example mixed","icon":{"type":"glyph","name":"cortado"},"steps":[$shot],""" +
            """"brew":{"method":"v60","doseG":15,"water":{"mode":"ratio","value":16}},"createdAt":2,"updatedAt":2}"""
        assertNotNull(VmHarness.guidedBrew(vm).docEdits.store(brewed))
        VmHarness.idle()
        val docs = VmHarness.ownState(vm).brewLibrary.docRecipes.associateBy { it.id }
        val machine = assertNotNull(docs[id])
        assertNull(machine.methodName, "no hand brew, no method label")
        assertNull(machine.brewLine)
        assertEquals("Shot → Shot", machine.stepChain)
        assertEquals("Shot → Shot", machine.pickerMeta)
        assertNull(machine.picked)
        val mixed = assertNotNull(docs["recipe:example-mixed"])
        assertEquals(coffee.crema.brew.methodLabel("v60"), mixed.methodName)
        assertEquals("cortado", mixed.picked, "the icon picked for it")
        assertEquals("15 g · 240 g water", mixed.brewLine)
    }

    @Test
    fun `Duplicate copies a stored recipe document and opens the copy`() {
        val (vm, id) = session()
        vm.duplicateStoredRecipeDoc(coffee.crema.ui.recipes.RecipeDocOwner.PROFILES, id)
        VmHarness.idle()
        val docs = VmHarness.ownState(vm).brewLibrary.docRecipes
        val copy = assertNotNull(docs.firstOrNull { it.id != id })
        assertEquals("$name (copy)", copy.name)
        assertEquals("Shot → Shot", copy.stepChain)
        assertEquals(copy.id, vm.recipeDocEdit.value?.view?.id, "the editor opens on the copy")
        assertTrue(docs.any { it.id == id }, "the original stays")
    }
}
