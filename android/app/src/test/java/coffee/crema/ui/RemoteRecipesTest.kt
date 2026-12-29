package coffee.crema.ui

import android.app.Application
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.unit.dp
import androidx.lifecycle.ViewModelStore
import coffee.crema.ble.proxy.Golden
import coffee.crema.core.StartPolicy
import coffee.crema.persist.SafeFile
import coffee.crema.settings.ConfigSnapshot
import coffee.crema.ui.RemoteFixture.Companion.P
import coffee.crema.ui.RemoteFixture.Companion.PROFILE_P
import coffee.crema.ui.RemoteFixture.Companion.S
import coffee.crema.ui.phone.PhoneBrewScreen
import coffee.crema.ui.screens.BrewScreen
import coffee.crema.ui.theme.CremaTheme
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import org.junit.After
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import coffee.crema.core.RelayShotStepSet
import coffee.crema.core.RelaySteamStepSet
import coffee.crema.core.SteamMilkStatus
import coffee.crema.core.SteamMilkView
import coffee.crema.core.SteamStepTime
import coffee.crema.core.SteamStepView
import coffee.crema.core.SteamTimeSource
import coffee.crema.settings.SteamMilkSnapshot
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * The hub's recipes on a remote (#859; designs/recipes picker.html and
 * runner.html, Remote): a real remote against a test hub, whose fields are the
 * core's own golden. Brew lists the hub's recipes and never this device's,
 * picks by id, shows the hub's run and sends its taps there (#860).
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35], qualifiers = "w1280dp-h800dp-land")
class RemoteRecipesTest {
    @get:Rule val compose = createComposeRule()
    private val store = ViewModelStore()
    private val fixture = RemoteFixture(store)

    @Before fun open() = SafeFile.openAllForTest()

    @After fun close() {
        VmHarness.end(store)
        fixture.kill()
    }

    private val hub = "Kitchen tablet"
    private val fields = coreJson.parseToJsonElement(Golden.require("config-snapshot/recipe-fields.json")).jsonObject

    /** The hub's run from the golden in [phase], on step [current] (null: none). */
    private fun hubRun(phase: String, current: String?): JsonElement {
        val run = fields.getValue("recipeRun").jsonObject
        val steps = run.getValue("steps").jsonArray.map { JsonObject(it.jsonObject + ("status" to JsonPrimitive(if (it.jsonObject["id"] == JsonPrimitive(current)) "current" else "pending"))) }
        return JsonObject(run + mapOf("phase" to JsonPrimitive(phase), "current" to JsonPrimitive(current), "steps" to kotlinx.serialization.json.JsonArray(steps)))
    }

    private fun snapshot(run: JsonElement? = null, lock: JsonElement? = null, policy: StartPolicy? = StartPolicy.AppStart, taps: Boolean? = true): ConfigSnapshot =
        S.copy(recipeMenu = fields["recipeMenu"], recipeRun = run, pickLock = lock, startPolicy = policy, recipeTaps = taps)

    /** [run] with step [id]'s [status] and [actions] set as given. */
    private fun withStep(run: JsonElement, id: String, status: String? = null, actions: Map<String, Boolean> = emptyMap()): JsonObject {
        val o = run.jsonObject
        val steps = o.getValue("steps").jsonArray.map { s ->
            val step = s.jsonObject
            if (step["id"] != JsonPrimitive(id)) return@map step
            val a = JsonObject(step.getValue("actions").jsonObject + actions.mapValues { JsonPrimitive(it.value) })
            JsonObject(step + ("actions" to a) + (status?.let { mapOf("status" to JsonPrimitive(it)) } ?: emptyMap()))
        }
        return JsonObject(o + ("steps" to kotlinx.serialization.json.JsonArray(steps)))
    }

    /** A remote whose own Brew has a built-in recipe picked from before it was paired. */
    private fun remote(): Pair<MainViewModel, String> {
        val own = coffee.crema.brew.BUILTIN_BREW_RECIPES.first().id
        return fixture.start(own = P.copy(activeRecipeId = own)) to own
    }

    @Test
    fun `a remote's pick goes to the hub, shows once the hub has it armed, and its own recipe waits`() {
        val (vm, own) = remote()
        fixture.push(snapshot())
        assertEquals(listOf("recipe:white" to "1:00 › 18 → 36 g › 130 g milk"), vm.ui.value.hubRecipeRows().map { it.id to it.pickerMeta })
        assertNull(vm.ui.value.selectedRecipe(), "its own recipe isn't Brew's while paired")

        assertTrue(vm.pickRecipe("recipe:white"))
        VmHarness.idleUntil("the hub's answer") { VmHarness.ownState(vm).mirror?.pickedRecipe == "recipe:white" }
        assertEquals("setActiveRecipe" to "recipe:white", fixture.handled.last())
        assertNull(vm.ui.value.hubRunShown())
        fixture.push(snapshot(hubRun("armed", null)))
        assertEquals("recipe:white", vm.ui.value.hubRunShown()?.recipeId)

        // A profile picked here leaves it.
        vm.pickProfile(PROFILE_P)
        VmHarness.idleUntil("the profile pick") { VmHarness.ownState(vm).mirror?.pickedRecipe == null }
        assertNull(vm.ui.value.hubRunShown())

        assertEquals(own, VmHarness.ownState(vm).activeRecipeId, "kept for when it is unpaired")
        assertEquals(own, VmHarness.ownState(vm).copy(mirror = null).effective().selectedRecipe()?.id)
    }

    /** Not the picked profile's in its place: the remote has no copy of the hub's recipe to plan from. */
    @Test
    fun `a remote has no planned curve for a recipe`() {
        val (vm, own) = remote()
        fixture.push(snapshot(hubRun("armed", null)))
        assertNull(vm.recipeShotPreview("recipe:white"))
        assertNull(vm.recipeShotPreview(own))
    }

    /** The hub's amount, never one of the remote's own, and none once the link is gone. */
    @Test
    fun `the hub's hot water shows on a remote until the link is lost`() {
        val (vm, _) = remote()
        fixture.push(snapshot().copy(waterPour = coreJson.parseToJsonElement("""{"addedG":62.0,"targetG":165.0,"source":"scale"}""")))
        assertEquals(62f, vm.ui.value.waterPour(vm.live.value)?.addedG)
        fixture.kill()
        VmHarness.idleUntil("the remote to notice") { VmHarness.ownState(vm).mirror?.reconnecting == true }
        assertNull(vm.ui.value.waterPour(vm.live.value))
    }

    @Test
    fun `a refused pick says why and shows nothing`() {
        val (vm, _) = remote()
        fixture.push(snapshot())
        fixture.dispatch = { _, _ -> Result.failure(IllegalStateException("That recipe isn\u2019t on $hub")) }
        vm.pickRecipe("recipe:white")
        VmHarness.idleUntil("the refusal") { vm.ui.value.userMessages.any { "isn\u2019t on $hub" in it } }
        assertNull(VmHarness.ownState(vm).mirror?.pickedRecipe)
    }

    /** The next cup a hub arms by itself isn't this remote's to show: Coffee stays. */
    @Test
    fun `an armed run nobody picked here leaves Brew alone, and one in progress shows and locks`() {
        val (vm, _) = remote()
        fixture.push(snapshot(hubRun("armed", null)))
        assertNull(vm.ui.value.hubRunShown())
        assertNull(vm.ui.value.brewPickLock())

        // Waiting for the machine between steps, with the core's gate open.
        fixture.push(snapshot(hubRun("running", "s_steam001")))
        assertEquals("s_steam001", vm.ui.value.hubRunShown()?.current)
        assertTrue(assertNotNull(vm.ui.value.brewPickLock()).recipesLocked)
        assertTrue(vm.ui.value.runHoldsSaver() && vm.ui.value.runHoldsScreen(), "its holds read the hub's run")
        val before = fixture.handled.size
        assertFalse(vm.pickRecipe("recipe:white"))
        VmHarness.idle()
        assertEquals(before, fixture.handled.size, "nothing is sent while locked")

        fixture.push(snapshot(lock = fields["pickLock"]))
        assertEquals("Finish the current brew first", vm.ui.value.brewPickLock()?.note)
        assertNull(vm.ui.value.hubRunShown())
        assertFalse(vm.ui.value.runHoldsScreen())
    }

    @Test
    fun `the hub's run takes this remote's saver down once it is in progress, and not while armed`() {
        val (vm, _) = remote()
        fixture.push(snapshot())
        edit(vm) { it.copy(saverVisible = true) }
        fixture.push(snapshot(hubRun("armed", null)))
        VmHarness.idle()
        assertTrue(VmHarness.ownState(vm).saverVisible)
        fixture.push(snapshot(hubRun("running", "s_steam001")))
        VmHarness.idleUntil("the saver to go") { !VmHarness.ownState(vm).saverVisible }
    }

    @Test
    fun `an older hub's remote has no recipes to offer`() {
        val (vm, _) = remote()
        fixture.push(S)
        assertEquals(emptyList(), vm.ui.value.hubRecipeRows())
        assertNull(vm.ui.value.hubRunShown())
        assertNull(vm.ui.value.brewPickLock())
    }

    // ── The screens ──

    /** The Steam card's step. Not from `vm.ui`: Main publishes that, a turn later when another thread just changed the state. */
    private fun steamCup(vm: MainViewModel): CupSteam = assertNotNull(VmHarness.ownState(vm).effective().cupSteam())

    private fun edit(vm: MainViewModel, f: (MainUiState) -> MainUiState) {
        (MainViewModel::class.java.getDeclaredField("_ui").apply { isAccessible = true }.get(vm) as UiStore).update(f)
        compose.waitForIdle()
    }

    private fun show(phone: Boolean, vm: MainViewModel) {
        compose.setContent { CremaTheme { if (phone) PhoneBrewScreen(vm, onNav = {}, onConnect = {}) else BrewScreen(vm, onNav = {}, onConnect = {}) } }
        compose.waitForIdle()
    }

    private fun clock() = compose.onNodeWithTag("recipe-lead-total", useUnmergedTree = true).fetchSemanticsNode().config[androidx.compose.ui.semantics.SemanticsProperties.Text].single().text

    /** The last snapshot's run may be long over: its clock stands still, it keeps no screen on, and nothing says it goes on. */
    @Test
    fun `a lost link stops the run's clock, releases its holds and says what to do`() {
        val (vm, _) = remote()
        fixture.push(snapshot(hubRun("running", "s_steam001")))
        show(phone = false, vm)
        assertTrue(vm.ui.value.runHoldsSaver() && vm.ui.value.runHoldsScreen())
        compose.onNodeWithTag("hub-run-main").assertExists()
        val ticking = clock()
        // sleep-ok: the run's clock reads the wall clock (System.currentTimeMillis): a second of it must pass
        Thread.sleep(1_100)
        compose.mainClock.advanceTimeBy(500)
        compose.waitForIdle()
        assertTrue(clock() != ticking, "it ticks while linked")

        fixture.kill()
        VmHarness.idleUntil("the remote to notice") { VmHarness.ownState(vm).mirror?.reconnecting == true }
        compose.waitForIdle()
        assertFalse(vm.ui.value.runHoldsSaver() || vm.ui.value.runHoldsScreen())
        compose.onNodeWithText("$hub is making this.", substring = true, useUnmergedTree = true).assertDoesNotExist()
        compose.onNodeWithText("To stop, use the DE1.", useUnmergedTree = true).assertExists()
        compose.onNodeWithTag("hub-run-main").assertDoesNotExist()
        compose.onNodeWithTag("recipe-act-skip").assertDoesNotExist()
        val still = clock()
        // sleep-ok: the wall clock moves a second, and the stopped clock must not follow it
        Thread.sleep(1_100)
        compose.mainClock.advanceTimeBy(500)
        compose.waitForIdle()
        assertEquals(still, clock())
    }

    private fun untilClock(what: String, done: () -> Boolean) = VmHarness.advanceUntil(what, stepMs = 250, timeoutMs = 20_000, done = done)

    /** A remote watching the hub's run as the link goes, back on a relay that sends [config] on attach. */
    private fun backAfterALostLink(config: String): MainViewModel {
        fixture.peers = kotlinx.coroutines.flow.MutableStateFlow(emptyList())
        val (vm, _) = remote()
        fixture.push(snapshot(hubRun("running", "s_wait0001"), lock = fields["pickLock"]))
        assertNotNull(vm.ui.value.hubRunShown())
        fixture.hubConfig = config
        fixture.restart()
        VmHarness.idleUntil("the remote to notice") { VmHarness.ownState(vm).mirror?.reconnecting == true }
        assertNotNull(vm.ui.value.hubRunShown(), "still shown, standing still")
        untilClock("the reattach") { fixture.hub.remotes().isNotEmpty() && VmHarness.ownState(vm).mirror?.reconnecting == false }
        return vm
    }

    @Test
    fun `a restarted hub shows nothing of the old run before its first snapshot`() {
        // Welcomed, and no snapshot yet.
        val vm = backAfterALostLink(config = "")
        assertEquals(emptyList(), vm.ui.value.hubRecipeRows())
        assertNull(vm.ui.value.hubRunShown())
        assertNull(vm.ui.value.brewPickLock())
        assertFalse(vm.ui.value.runHoldsSaver() || vm.ui.value.runHoldsScreen())
        // The new session's own run shows again.
        fixture.push(snapshot(hubRun("running", "s_steam001")))
        assertEquals("s_steam001", vm.ui.value.hubRunShown()?.current)
    }

    @Test
    fun `a run that ended while the link was down is gone once it is back`() {
        val vm = backAfterALostLink(coreJson.encodeToString(ConfigSnapshot.serializer(), snapshot().copy(rev = 0)))
        VmHarness.idleUntil("the attach snapshot") { VmHarness.ownState(vm).mirror?.lastRev != null }
        assertEquals(listOf("recipe:white"), vm.ui.value.hubRecipeRows().map { it.id })
        assertNull(vm.ui.value.hubRunShown())
        assertNull(vm.ui.value.brewPickLock())
    }

    private fun picksFromTheHub(phone: Boolean) {
        val (vm, own) = remote()
        val ownName = coffee.crema.brew.BUILTIN_BREW_RECIPES.first { it.id == own }.name
        fixture.push(snapshot())
        show(phone, vm)
        compose.onNodeWithText(ownName, substring = true, useUnmergedTree = true).assertDoesNotExist()
        compose.onNode(hasText(assertNotNull(vm.ui.value.activeProfile()).name) and hasClickAction()).performClick()
        compose.waitForIdle()
        compose.onNodeWithTag("picker-remote", useUnmergedTree = true).assertExists()
        compose.onNodeWithText("Recipes · on $hub", ignoreCase = true, useUnmergedTree = true).assertExists()
        compose.onNodeWithText(ownName, substring = true, useUnmergedTree = true).assertDoesNotExist()
        compose.onNodeWithText("Example white", useUnmergedTree = true).performClick()
        VmHarness.idleUntil("the pick at the hub") { ("setActiveRecipe" to "recipe:white") in fixture.handled }
    }

    /** The run's taps the hub was sent, each with how long ago it was made on the hub's clock. */
    private fun taps(): List<Triple<String, String, Long>> = fixture.handled.toList()
        .filter { it.first == "recipeStep" || it.first == "endRecipe" }
        .map { (method, args) -> Triple(method, args.substringBeforeLast(','), android.os.SystemClock.elapsedRealtime() - args.substringAfterLast(',').toLong()) }

    /** Tap [tag] and check the hub gets [method] with [args], made just now on the hub's clock. */
    private fun tap(tag: String, method: String, args: String) {
        val before = taps().size
        VmHarness.advance(1_100) // a start in another button's place takes a new press
        compose.onNodeWithTag(tag).performClick()
        VmHarness.idleUntil("$method at the hub") { taps().size > before }
        val (m, a, age) = taps().last()
        assertEquals(method to args, m to a)
        assertTrue(age in 0..2_000, "tapped $age ms ago")
        VmHarness.idleUntil("the answer") { VmHarness.ownState(fixture.vm).mirror?.recipeTapping == false }
        compose.waitForIdle()
    }

    private fun said(text: String) = assertTrue(compose.onAllNodesWithText(text, useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty(), text)

    private fun tapsGoToTheHub(phone: Boolean) {
        val (vm, _) = remote()
        val runId = "run:two"
        fixture.push(snapshot(hubRun("running", "s_wait0001")))
        show(phone, vm)
        compose.onNodeWithText("$hub is making this. Taps here go to it.", useUnmergedTree = true).assertExists()
        // A remote can't pause: that has no wire form.
        compose.onNodeWithTag("recipe-act-pause").assertDoesNotExist()
        tap("hub-run-main", "recipeStep", "$runId,s_wait0001,next")
        tap("recipe-act-skip", "recipeStep", "$runId,s_wait0001,skip")
        tap("recipe-act-end", "endRecipe", "$runId,s_wait0001")

        // A machine step: its own flow, named, and never a plain start.
        fixture.push(snapshot(hubRun("running", "s_steam001")))
        compose.waitForIdle()
        compose.onNodeWithText("Start steam", useUnmergedTree = true).assertExists()
        tap("hub-run-main", "recipeStep", "$runId,s_steam001,startMachine")
        assertTrue(fixture.handled.none { it.first == "machineState" || it.first == "startShot" }, "${fixture.handled}")

        // Only the group head starts it: the button to press there, and Skip stays here.
        fixture.push(snapshot(hubRun("running", "s_steam001"), policy = StartPolicy.GroupHeadOnly))
        compose.waitForIdle()
        compose.onNodeWithTag("hub-run-main").assertDoesNotExist()
        said("Press Steam on the group head")
        assertEquals(0, compose.onAllNodesWithText("Tap Start", substring = true, useUnmergedTree = true).fetchSemanticsNodes().size, "it has none")

        // Not known to start from the app: the hub would refuse it, so it isn't offered.
        fixture.push(snapshot(hubRun("running", "s_steam001"), policy = StartPolicy.Unknown))
        compose.waitForIdle()
        compose.onNodeWithTag("hub-run-main").assertDoesNotExist()
        compose.onNodeWithText("Start Steam on $hub", useUnmergedTree = true).assertExists()

        // No time from the hub yet: no tap could say when it was made.
        fixture.push(snapshot(hubRun("running", "s_steam001")))
        compose.waitForIdle()
        compose.onNodeWithTag("hub-run-main").assertExists()
        edit(vm) { it.copy(multiDevice = it.multiDevice.copy(hubClockKnown = false)) }
        compose.onNodeWithTag("hub-run-main").assertDoesNotExist()
        compose.onNodeWithTag("recipe-act-skip").assertDoesNotExist()
        compose.onNodeWithText("Taps here go to it.", substring = true, useUnmergedTree = true).assertDoesNotExist()
        edit(vm) { it.copy(multiDevice = it.multiDevice.copy(hubClockKnown = true)) }

        // Refused there: why, and nothing is left waiting.
        VmHarness.advance(1_100)
        fixture.dispatch = { _, _ -> Result.failure(IllegalStateException("That has already moved on")) }
        compose.onNodeWithTag("hub-run-main").performClick()
        VmHarness.idleUntil("the refusal") { vm.ui.value.userMessages.any { it == "That has already moved on" } }
        VmHarness.idleUntil("the buttons back") { VmHarness.ownState(vm).mirror?.recipeTapping == false }
    }

    /** The hub's DE1 sleeps: its machine step's start is Wake, which wakes it as Coffee does; a hand step keeps Next. */
    @Test
    fun `a machine step waiting on a sleeping hub's DE1 offers Wake`() {
        val (vm, _) = remote()
        fixture.push(snapshot(hubRun("running", "s_steam001")))
        show(phone = false, vm)
        compose.onNodeWithTag("hub-run-main").assertExists()
        edit(vm) { it.copy(bleState = coffee.crema.ble.De1BleManager.State.READY, machineStateName = coffee.crema.core.MachineState.Sleep) }
        compose.onNodeWithTag("hub-run-main").assertDoesNotExist()
        compose.onNodeWithTag("hub-run-wake").performClick()
        VmHarness.idleUntil("the wake at the hub") { fixture.handled.any { it.first == "wake" } }
        assertEquals(emptyList(), taps(), "the run gets no tap")
        fixture.push(snapshot(hubRun("running", "s_wait0001")))
        compose.waitForIdle()
        compose.onNodeWithTag("hub-run-wake").assertDoesNotExist()
        compose.onNodeWithTag("hub-run-main").assertExists()
    }

    /** Armed, a recipe that begins with its shot only begins from here: the shot is the next tap, whoever may start it. */
    @Test
    fun `an armed recipe begins with a start that asks the machine for nothing`() {
        val (vm, _) = remote()
        fixture.push(snapshot())
        assertTrue(vm.pickRecipe("recipe:white"))
        VmHarness.idleUntil("the hub's answer") { VmHarness.ownState(vm).mirror?.pickedRecipe == "recipe:white" }
        val run = hubRun("armed", null).jsonObject
        val shotFirst = run.getValue("steps").jsonArray.filter { it.jsonObject["kind"] != JsonPrimitive("wait") }
        assertEquals(JsonPrimitive("shot"), shotFirst.first().jsonObject["kind"])
        val armed = JsonObject(run + ("steps" to kotlinx.serialization.json.JsonArray(shotFirst)))
        fixture.push(snapshot(armed))
        show(phone = false, vm)
        for (policy in StartPolicy.entries) {
            fixture.push(snapshot(armed, policy = policy))
            compose.waitForIdle()
            tap("hub-run-main", "recipeStep", "run:two,s_shot0001,start")
        }
    }

    /** A hub from before #860 sends its run but takes no tap on it: a clock alone offers nothing. */
    @Test
    fun `a hub that doesn't say it takes taps gets none`() {
        val (vm, _) = remote()
        fixture.push(snapshot(hubRun("running", "s_wait0001"), taps = null))
        show(phone = false, vm)
        assertTrue(VmHarness.ownState(vm).multiDevice.hubClockKnown, "its clock is known")
        compose.onNodeWithTag("recipe-act-skip").assertDoesNotExist()
        compose.onNodeWithTag("hub-run-main").assertDoesNotExist()
        compose.onNodeWithText("Taps here go to it.", substring = true, useUnmergedTree = true).assertDoesNotExist()
        fixture.push(snapshot(hubRun("running", "s_wait0001")))
        compose.waitForIdle()
        compose.onNodeWithTag("hub-run-main").assertTextContains("Next")
    }

    /** Armed, Start names the step the hub would begin on: its first that runs, not the first listed. */
    @Test
    fun `an armed start names the hub's first step that runs`() {
        val (vm, _) = remote()
        fixture.push(snapshot())
        assertTrue(vm.pickRecipe("recipe:white"))
        VmHarness.idleUntil("the hub's answer") { VmHarness.ownState(vm).mirror?.pickedRecipe == "recipe:white" }
        val armed = JsonObject(withStep(hubRun("armed", "s_shot0001"), "s_wait0001", status = "skipped"))
        fixture.push(snapshot(armed))
        show(phone = false, vm)
        tap("hub-run-main", "recipeStep", "run:two,s_shot0001,start")
    }

    /** Paused on a machine step, the hub refuses its flow until it resumes there: no Start here. */
    @Test
    fun `a paused run offers no machine start`() {
        val (vm, _) = remote()
        fixture.push(snapshot(hubRun("paused", "s_steam001")))
        show(phone = false, vm)
        compose.onNodeWithTag("hub-run-main").assertDoesNotExist()
        compose.onNodeWithText("Start steam", useUnmergedTree = true).assertDoesNotExist()
        compose.onNodeWithText("Paused on $hub", ignoreCase = true, useUnmergedTree = true).assertExists()
        compose.onNodeWithText("Resume", substring = true, useUnmergedTree = true).assertDoesNotExist()
        fixture.push(snapshot(hubRun("running", "s_steam001")))
        compose.waitForIdle()
        compose.onNodeWithTag("hub-run-main").assertExists()
    }

    /** A remote's Redo is for the step it shows, one whose flow was lost: the done step before is the hub's own. */
    @Test
    fun `redo is offered only on a lost step`() {
        val (vm, _) = remote()
        val redo = mapOf("redo" to true)
        fixture.push(snapshot(withStep(hubRun("running", "s_steam001"), "s_steam001", actions = redo)))
        show(phone = false, vm)
        compose.onNodeWithTag("recipe-act-redo").assertDoesNotExist()
        fixture.push(snapshot(withStep(hubRun("running", "s_steam001"), "s_steam001", status = "unconfirmed", actions = redo)))
        compose.waitForIdle()
        compose.onNodeWithTag("hub-run-main").assertTextContains("Redo")
        tap("hub-run-main", "recipeStep", "run:two,s_steam001,redo")
    }

    /** The hub's run with its hand brew's dose (#1215): [g] g, typed or not. */
    private fun dosed(phase: String, g: Float, typed: Boolean = false, open: Boolean = true): JsonElement = JsonObject(
        hubRun(phase, if (phase == "armed") null else "s_shot0001").jsonObject + ("brewDose" to coreJson.encodeToJsonElement(
            coffee.crema.core.BrewDoseView.serializer(),
            coffee.crema.core.BrewDoseView(
                label = "Pour-over dose", g = g, waterG = if (typed) 333f else 250f,
                from = if (typed) coffee.crema.core.CupDoseFrom.Typed else coffee.crema.core.CupDoseFrom.Recipe,
                open = open, minG = 1f, maxG = 200f, stepG = 0.5f,
                line = if (typed) "Water follows: 333 g · 1:16.7" else null,
                waterAction = if (typed) coffee.crema.core.BrewWaterAction("Keep 250 g", keepWater = true) else null,
                backLabel = if (typed) "Back to 15 g" else null,
                lockedLine = if (open) null else "Coffee 20 g · typed for this cup",
            ),
        )),
    )

    private fun doses() = fixture.handled.filter { it.first == "setBrewDose" }.map { it.second.substringBeforeLast(',') }

    /** A remote types the hub's dose: shown at once, the hub's own when refused, and not once the pours began. */
    @Test
    fun `a remote types the dose of the hub's hand brew`() {
        val (vm, _) = remote()
        fixture.push(snapshot(dosed("running", 15f)))
        show(phone = false, vm)
        compose.onNodeWithTag("brew-dose").assertExists()
        fun shown() = VmHarness.ownState(vm).brewDose()?.view
        fixture.holdReplies = true
        vm.setBrewDose(assertNotNull(VmHarness.ownState(vm).brewDose()), 20.0)
        assertEquals(20f, shown()?.g, "before the answer")
        fixture.holdReplies = false
        VmHarness.idleUntil("answered") { VmHarness.ownState(vm).mirror?.brewDose?.answered == true }
        assertEquals(listOf("run:two,s_shot0001,200"), doses())
        fixture.push(snapshot(dosed("running", 20f, typed = true)))
        assertNull(VmHarness.ownState(vm).mirror?.brewDose)
        compose.waitForIdle()
        assertNotNull(vm.cupView()?.brewItem)
        compose.onNodeWithText("Keep 250 g").performClick()
        VmHarness.idleUntil("the water kept") { doses().size == 2 }
        assertEquals("run:two,s_shot0001,200keep", doses().last())

        fixture.refused += "setBrewDose"
        vm.setBrewDose(assertNotNull(VmHarness.ownState(vm).brewDose()), null)
        VmHarness.idleUntil("the refusal") { VmHarness.ownState(vm).mirror?.brewDose == null }
        assertEquals("run:two,s_shot0001,reset", doses().last())
        assertEquals(20f, shown()?.g)

        fixture.push(snapshot(dosed("running", 20f, typed = true, open = false)))
        compose.waitForIdle()
        compose.onNodeWithTag("brew-dose").assertDoesNotExist()
        compose.onNodeWithText("Coffee 20 g · typed for this cup").assertExists()
        assertNull(vm.cupView()?.brewItem, "nothing left to reset")
    }

    /** The hub's run with its one shot (#1494): [g] g to [y] g. */
    private fun shotRun(g: Float, y: Float = 40f, open: Boolean = true, runId: String? = null, phase: String = "armed"): JsonElement {
        val run = hubRun(phase, if (phase == "armed") null else "s_shot0001").jsonObject
        val view = coffee.crema.core.RecipeShotView(
            stepId = "s_shot0001", doseG = g, yieldG = y, yieldTarget = coffee.crema.core.YieldTarget.Grams(y), result = "\u2192 ${y.toInt()} g 1:2",
            from = if (g == 18f) coffee.crema.core.CupDoseFrom.Recipe else coffee.crema.core.CupDoseFrom.Typed,
            doseChanged = g != 18f, yieldChanged = y != 36f, open = open, minG = 5f, maxG = 30f, stepG = 0.5f,
            line = if (g == 18f) null else "Yield follows: 40 g · 1:2",
            yieldAction = if (g == 18f) null else coffee.crema.core.ShotYieldAction("Keep 36 g", keepYield = true),
            backLabel = if (g == 18f) null else "Back to 18 g",
            lockedLine = if (open) null else "20 g → 40 g for this cup",
            doseLabel = "Change shot dose, ${g.toInt()} grams", yieldLabel = "Change shot yield, ${y.toInt()} grams",
        )
        return JsonObject(run + ("shot" to coreJson.encodeToJsonElement(coffee.crema.core.RecipeShotView.serializer(), view)) +
            (runId?.let { mapOf("runId" to JsonPrimitive(it)) } ?: emptyMap()))
    }

    private fun shotSets() = fixture.handled.filter { it.first == "setShotStep" }.map { it.second.substringBeforeLast(',') }

    /** A remote changes the hub's shot: shown at once, sent alone, and the hub's own again with its words when refused. */
    /** Milk before Start is the hub's own to set: a remote's picked recipe has no run there yet. */
    @Test
    fun `a remote has no milk to set before the hub has a run`() {
        val (vm, _) = remote()
        fixture.push(snapshot())
        assertTrue(vm.pickRecipe("recipe:white"))
        VmHarness.idleUntil("the hub's answer") { VmHarness.ownState(vm).mirror?.pickedRecipe == "recipe:white" }
        show(phone = false, vm)
        assertNull(VmHarness.ownState(vm).recipeRun.steam)
        compose.onAllNodes(androidx.compose.ui.test.SemanticsMatcher("a step's editor") { it.config.getOrNull(SemanticsActions.OnClick)?.label?.startsWith("Change ") == true }).assertCountEquals(0)
    }

    @Test
    fun `a remote changes the shot of the hub's recipe`() {
        val (vm, _) = remote()
        fixture.push(snapshot())
        assertTrue(vm.pickRecipe("recipe:white"))
        VmHarness.idleUntil("the hub's answer") { VmHarness.ownState(vm).mirror?.pickedRecipe == "recipe:white" }
        fixture.push(snapshot(shotRun(18f, 36f)))
        show(phone = false, vm)
        compose.onNodeWithTag("shot-dose").assertExists()
        fun shown() = assertNotNull(VmHarness.ownState(vm).cupShot())
        fixture.holdReplies = true
        vm.setRecipeShot(shown(), RelayShotStepSet.Dose(200u))
        assertEquals(20f, shown().view.doseG, "before the answer")
        assertTrue(shown().waiting)
        fixture.holdReplies = false
        VmHarness.idleUntil("at the hub") { shotSets().size == 1 }
        assertEquals("run:two,s_shot0001,dose:200", shotSets().single())
        fixture.push(snapshot(shotRun(20f)))
        assertTrue(!shown().waiting)
        compose.waitForIdle()
        compose.onNodeWithTag("shot-dose").performClick()
        compose.waitForIdle()
        compose.onNodeWithText("Keep 36 g").performClick()
        VmHarness.idleUntil("the yield kept") { shotSets().size == 2 }
        assertEquals("run:two,s_shot0001,keep", shotSets().last())

        // Refused: the hub's words, and its value again.
        fixture.refused += "setShotStep"
        vm.setRecipeShot(shown(), RelayShotStepSet.Dose(null))
        VmHarness.idleUntil("the refusal") { VmHarness.ownState(vm).mirror?.shotStep == null && shotSets().size == 3 }
        assertEquals("run:two,s_shot0001,dose:reset", shotSets().last(), "a reset is a clear")
        assertEquals(20f, shown().view.doseG)
        assertTrue(vm.ui.value.userMessages.any { "refused by the hub" in it })

        // The card the finger is on is the last run's: nothing is sent to the next one unseen.
        val old = shown()
        fixture.push(snapshot(shotRun(18f, 36f, runId = "run:three")))
        assertEquals(18f, shown().view.doseG)
        vm.setRecipeShot(old, RelayShotStepSet.Dose(210u))
        VmHarness.idle()
        assertEquals(3, shotSets().size)
        assertTrue(RecipeRunController.MOVED_ON in vm.ui.value.userMessages)

        fixture.push(snapshot(shotRun(20f, open = false, phase = "running")))
        compose.waitForIdle()
        compose.onNodeWithTag("shot-dose").assertDoesNotExist()
        compose.onNodeWithText("20 g → 40 g for this cup").assertExists()
    }

    /** The hub's armed recipe, picked here. */
    private fun armedShot(phone: Boolean, run: JsonElement = shotRun(18f, 36f)): MainViewModel {
        val (vm, _) = remote()
        fixture.push(snapshot())
        assertTrue(vm.pickRecipe("recipe:white"))
        VmHarness.idleUntil("the hub's answer") { VmHarness.ownState(vm).mirror?.pickedRecipe == "recipe:white" }
        fixture.push(snapshot(run))
        show(phone, vm)
        return vm
    }

    private fun there(tag: String) = compose.onAllNodesWithTag(tag, useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty()

    /** The step's row whose sheet is [label]. */
    private fun row(label: String) = compose.onNode(androidx.compose.ui.test.SemanticsMatcher(label) { it.config.getOrNull(SemanticsActions.OnClick)?.label == label })

    private fun typeInto(tag: String, number: String, typed: String) {
        compose.onNode(hasText(number) and hasText("g") and hasClickAction() and androidx.compose.ui.test.hasAnyAncestor(androidx.compose.ui.test.hasTestTag(tag))).performClick()
        compose.waitForIdle()
        compose.onNode(androidx.compose.ui.test.hasSetTextAction()).performTextReplacement(typed)
    }

    /** Quick Controls opened for a shot belongs to the run it was opened on: the hub arming the same recipe again closes it, and takes nothing half typed in it. */
    @Test
    fun `a sheet open on a remote doesn't outlive the hub's run`() {
        val vm = armedShot(phone = false)
        row("Change shot yield, 36 grams").performClick()
        compose.waitForIdle()
        assertTrue(there("quick-controls"))
        typeInto("quick-controls", "36", "45")
        fixture.push(snapshot(shotRun(18f, 36f, runId = "run:three")))
        compose.waitForIdle()
        assertFalse(there("quick-controls"))
        VmHarness.idle()
        assertEquals(emptyList(), shotSets())
        assertTrue(vm.ui.value.userMessages.isEmpty(), "${vm.ui.value.userMessages}")
    }

    /** With a dose, and then a yield, still on their way, 1:x would be worked out from numbers the hub may change: off until it shows both. */
    @Test
    fun `a remote's g or 1 to x switch waits for the hub to show the dose and the yield`() {
        val vm = armedShot(phone = false)
        fun of() = assertNotNull(VmHarness.ownState(vm).cupShot())
        row("Change shot yield, 36 grams").performClick()
        compose.waitForIdle()
        val sheet = androidx.compose.ui.test.hasAnyAncestor(androidx.compose.ui.test.hasTestTag("quick-controls"))
        val ratio = hasText("1:x", ignoreCase = true) and hasClickAction() and sheet
        compose.onNode(ratio).assertExists()
        fixture.holdReplies = true
        vm.setRecipeShot(of(), coffee.crema.core.RelayShotStepSet.Dose(200u))
        compose.onNode(hasText("45") and hasClickAction() and sheet).performClick()
        compose.waitForIdle()
        assertEquals(20f to 45f, of().view.doseG to of().view.yieldG)
        compose.onNode(ratio).assertDoesNotExist()
        fixture.holdReplies = false
        VmHarness.idleUntil("both at the hub") { shotSets().size == 2 }
        VmHarness.idleUntil("answered") { VmHarness.ownState(vm).mirror?.shotStep?.let { it.answered && it.dose?.answered == true } == true }
        // The hub's view has the yield, and the dose from before.
        compose.waitForIdle()
        compose.onNode(ratio).assertDoesNotExist()
        fixture.push(snapshot(shotRun(20f, 45f)))
        compose.waitForIdle()
        compose.onNode(ratio).performClick()
        VmHarness.idleUntil("the ratio at the hub") { shotSets().size == 3 }
        assertEquals(listOf("run:two,s_shot0001,dose:200", "run:two,s_shot0001,yield:450", "run:two,s_shot0001,ratio:225"), shotSets())
    }

    /** Start on a remote sends the dose left half typed in Quick Controls, and then the start. */
    private fun startTakesTyped(phone: Boolean) {
        armedShot(phone)
        VmHarness.advance(5_000)
        compose.onNodeWithTag("shot-dose").performClick()
        compose.waitForIdle()
        compose.onNode(androidx.compose.ui.test.hasContentDescription("Change shot dose, 18 grams")).performSemanticsAction(SemanticsActions.OnClick)
        compose.waitForIdle()
        compose.onNode(androidx.compose.ui.test.hasSetTextAction()).performTextReplacement("20")
        assertEquals(emptyList(), shotSets())
        compose.onNode(androidx.compose.ui.test.SemanticsMatcher.keyIsDefined(SemanticsActions.Dismiss)).performSemanticsAction(SemanticsActions.Dismiss)
        compose.waitForIdle()
        VmHarness.advance(1_100)
        compose.onNodeWithTag("hub-run-main").performClick()
        VmHarness.idleUntil("the start at the hub") { taps().isNotEmpty() }
        assertEquals(listOf("setShotStep", "recipeStep"), fixture.handled.map { it.first }.filter { it == "setShotStep" || it == "recipeStep" })
        assertEquals(listOf("run:two,s_shot0001,dose:200"), shotSets())
    }

    @Test
    fun `Start on a remote takes a dose left half typed in Quick Controls`() = startTakesTyped(phone = false)

    @Test
    @Config(qualifiers = "w411dp-h891dp")
    fun `Start on a remote phone takes a dose left half typed in Quick Controls`() = startTakesTyped(phone = true)

    /** The hub sets the step by time while milk is half typed here: the number is no seconds. */
    @Test
    fun `milk half typed on a remote is dropped when the hub turns the step to time`() {
        val (vm, _) = remote()
        fun hub(setS: Float?) = steaming().let { s ->
            val view = assertNotNull(s.steamMilk).view
            s.copy(recipeRun = JsonObject(shotRun(18f, 36f, open = false).jsonObject + hubRun("running", "s_wait0001").jsonObject.filterKeys { it == "phase" || it == "current" || it == "steps" }),
                steamMilk = SteamMilkSnapshot(view.copy(step = assertNotNull(view.step).copy(setS = setS))))
        }
        fixture.push(hub(null))
        show(phone = false, vm)
        row("Change milk").performClick()
        compose.waitForIdle()
        typeInto("steam-step-sheet", "130", "150")
        fixture.push(hub(28f))
        compose.waitForIdle()
        compose.onAllNodes(androidx.compose.ui.test.hasSetTextAction()).assertCountEquals(0)
        assertTrue(there("steam-step-sheet"))
        assertEquals(emptyList(), setSteams())
    }

    /** The hub's water counts down, its milk still ahead: [kind] is what became of the water. */
    private fun watering(kind: coffee.crema.core.WaterFollowKind) = steaming().let { s ->
        val follow = coreJson.encodeToJsonElement(coffee.crema.core.WaterFollowView.serializer(), coffee.crema.core.WaterFollowView(kind, stepId = "s_wait0001"))
        s.copy(recipeRun = JsonObject(shotRun(18f, 36f, open = false).jsonObject + hubRun("running", "s_wait0001").jsonObject.filterKeys { it == "phase" || it == "current" || it == "steps" } + ("waterFollow" to follow)))
    }

    private fun edits() = taps().filter { "edit" in it.second }

    /** Over a slow link the milk's sheet waits for the hub to say its count is off: till then Stop is on screen. */
    private fun sheetWaitsForTheHub(phone: Boolean) {
        val (vm, _) = remote()
        fixture.push(watering(coffee.crema.core.WaterFollowKind.Countdown))
        show(phone, vm)
        fixture.holdReplies = true
        row("Change milk").performScrollTo().performClick()
        VmHarness.idleUntil("the hub asked") { edits().size == 1 }
        compose.waitForIdle()
        assertFalse(there("steam-step-sheet"), "no answer yet")
        compose.onNodeWithTag("hub-run-stop").assertExists()
        // Taken, but its view still counts.
        fixture.holdReplies = false
        VmHarness.idle()
        compose.waitForIdle()
        assertFalse(there("steam-step-sheet"), "still counting")
        fixture.push(watering(coffee.crema.core.WaterFollowKind.Waiting))
        VmHarness.idleUntil("the sheet") { compose.waitForIdle(); there("steam-step-sheet") }
        assertTrue(vm.ui.value.userMessages.isEmpty(), "${vm.ui.value.userMessages}")
        // Something runs on the hub: it goes, for good.
        fixture.push(watering(coffee.crema.core.WaterFollowKind.Countdown))
        compose.waitForIdle()
        assertFalse(there("steam-step-sheet"))
        fixture.push(watering(coffee.crema.core.WaterFollowKind.Waiting))
        compose.waitForIdle()
        assertFalse(there("steam-step-sheet"))
    }

    @Test
    fun `a sheet on a remote waits until the hub's water is called off`() = sheetWaitsForTheHub(phone = false)

    @Test
    @Config(qualifiers = "w411dp-h891dp")
    fun `a sheet on a remote phone waits until the hub's water is called off`() = sheetWaitsForTheHub(phone = true)

    /** Refused, or never seen to stop: no sheet, Stop where it was, and why. */
    @Test
    fun `a sheet on a remote stays shut while the hub's water still comes`() {
        val (vm, _) = remote()
        fixture.push(watering(coffee.crema.core.WaterFollowKind.Countdown))
        show(phone = false, vm)
        fixture.refused += "recipeStep"
        row("Change milk").performClick()
        VmHarness.idleUntil("told") { vm.ui.value.userMessages.any { "Tap Stop" in it && "refused by the hub" in it } }
        fixture.refused.clear()
        row("Change milk").performClick()
        VmHarness.idleUntil("the hub asked") { edits().size == 2 }
        val told = vm.ui.value.userMessages.size
        VmHarness.idleUntil("told again") { VmHarness.advance(500); vm.ui.value.userMessages.size > told }
        // The water came first.
        row("Change milk").performClick()
        VmHarness.idleUntil("the hub asked again") { edits().size == 3 }
        edit(vm) { it.copy(machineStateName = coffee.crema.core.MachineState.HotWater) }
        VmHarness.idleUntil("told it runs") { vm.ui.value.userMessages.any { "already started" in it } }
        compose.waitForIdle()
        assertFalse(there("steam-step-sheet"))
        compose.onNodeWithTag("hub-run-stop").assertExists()
    }

    private fun openQuick(phone: Boolean) {
        if (!phone) return run { compose.onNode(hasText("Quick Controls") and hasClickAction()).performSemanticsAction(SemanticsActions.OnClick) }
        // The first of the title bar's icons: they have no name.
        val icons = compose.onAllNodes(hasClickAction())
        val bar = icons.fetchSemanticsNodes().withIndex().filter { it.value.boundsInRoot.bottom <= 64f && androidx.compose.ui.semantics.SemanticsProperties.Text !in it.value.config }.minBy { it.value.boundsInRoot.left }
        icons[bar.index].performSemanticsAction(SemanticsActions.OnClick)
    }

    private fun quickShows() = compose.onAllNodes(hasText("Quick Controls") and !hasClickAction()).fetchSemanticsNodes().isNotEmpty()

    /** Quick Controls opens once the hub has called off the water that follows its shot, and goes as water counts down. */
    private fun quickControlsAndWater(phone: Boolean) {
        val (vm, _) = remote()
        fixture.push(watering(coffee.crema.core.WaterFollowKind.Follows))
        show(phone, vm)
        fixture.holdReplies = true
        openQuick(phone)
        VmHarness.idleUntil("the hub asked") { edits().size == 1 }
        compose.waitForIdle()
        assertFalse(quickShows(), "no answer yet")
        fixture.holdReplies = false
        VmHarness.idle()
        compose.waitForIdle()
        assertFalse(quickShows(), "it still follows")
        fixture.push(watering(coffee.crema.core.WaterFollowKind.Waiting))
        VmHarness.idleUntil("Quick Controls") { compose.waitForIdle(); quickShows() }
        fixture.push(watering(coffee.crema.core.WaterFollowKind.Countdown))
        VmHarness.idleUntil("it goes") { compose.waitForIdle(); !quickShows() }
        // Refused: it stays shut, and says so.
        fixture.push(watering(coffee.crema.core.WaterFollowKind.Follows))
        compose.waitForIdle()
        fixture.refused += "recipeStep"
        openQuick(phone)
        VmHarness.idleUntil("told") { vm.ui.value.userMessages.any { "still follows the shot" in it } }
        compose.waitForIdle()
        assertFalse(quickShows())
        // With no water to follow it opens at once.
        fixture.push(steaming())
        compose.waitForIdle()
        openQuick(phone)
        compose.waitForIdle()
        assertTrue(quickShows())
    }

    @Test
    fun `Quick Controls on a remote never cover the hub's water`() = quickControlsAndWater(phone = false)

    @Test
    @Config(qualifiers = "w411dp-h891dp")
    fun `Quick Controls on a remote phone never cover the hub's water`() = quickControlsAndWater(phone = true)

    @Test
    fun `the chip's list on a remote goes as the hub's water counts down`() {
        val (vm, _) = remote()
        fixture.push(watering(coffee.crema.core.WaterFollowKind.Waiting))
        show(phone = false, vm)
        compose.onNode(hasText("This cup", substring = true) and hasClickAction()).performClick()
        compose.waitForIdle()
        compose.onNode(hasText("Reset all")).assertExists()
        fixture.push(watering(coffee.crema.core.WaterFollowKind.Countdown))
        VmHarness.idleUntil("it goes") { compose.waitForIdle(); compose.onAllNodes(hasText("Reset all")).fetchSemanticsNodes().isEmpty() }
    }

    /** The milk's sheet asked for while the hub's water counts down, and [then] before the hub answers: it never opens. */
    private fun sheetDropped(after: coffee.crema.core.WaterFollowKind? = coffee.crema.core.WaterFollowKind.Waiting, open: () -> Unit = { row("Change milk").performClick() }, then: (MainViewModel) -> Unit): MainViewModel {
        val (vm, _) = remote()
        fixture.push(watering(coffee.crema.core.WaterFollowKind.Countdown))
        show(phone = false, vm)
        fixture.holdReplies = true
        open()
        VmHarness.idleUntil("the hub asked") { edits().size == 1 }
        then(vm)
        compose.waitForIdle()
        fixture.holdReplies = false
        VmHarness.idle()
        if (after != null) fixture.push(watering(after))
        VmHarness.advance(5_000)
        compose.waitForIdle()
        assertFalse(there("steam-step-sheet"))
        return vm
    }

    @Test
    fun `an editor that waits is dropped at Stop`() {
        val vm = sheetDropped { compose.onNodeWithTag("hub-run-stop").performClick() }
        assertTrue(vm.ui.value.userMessages.none { "hot water" in it }, "${vm.ui.value.userMessages}")
    }

    @Test
    fun `an editor that waits is dropped as Brew is touched elsewhere`() {
        sheetDropped { compose.onNodeWithTag("recipe-lead").performClick() }
    }

    @Test
    fun `an editor that waits is dropped as the hub's step changes`() {
        val vm = sheetDropped(after = null, open = { openQuick(phone = false) }) { fixture.push(snapshot(hubRun("running", "s_steam001")).copy(steamStepTaps = true, steamMilk = steaming().steamMilk)) }
        assertFalse(quickShows())
        assertTrue(RecipeRunController.MOVED_ON in vm.ui.value.userMessages, "${vm.ui.value.userMessages}")
    }

    @Test
    fun `of two editors that wait the last one opens`() {
        sheetDropped { openQuick(phone = false) }
        assertTrue(quickShows())
    }

    /** A hand step on the hub before its shot: the phone's chip stays. */
    @Test
    @Config(qualifiers = "w411dp-h891dp")
    fun `on a remote phone the chip stays through a hand step before the shot`() {
        val (vm, _) = remote()
        val run = JsonObject(shotRun(20f).jsonObject + hubRun("running", "s_wait0001").jsonObject.filterKeys { it == "phase" || it == "current" || it == "steps" })
        fixture.push(snapshot(run))
        vm.setCupValue(coffee.crema.core.CupField.Dose, 20.0)
        show(phone = true, vm)
        VmHarness.idleUntil("the chip") { compose.waitForIdle(); compose.onAllNodes(hasText("This cup", substring = true), useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty() }
    }

    /** An editor on a remote stops the hub's counting water, and only when the hub has some. */
    @Test
    fun `an editor opened on a remote is told to a hub whose water follows`() {
        val (vm, _) = remote()
        fun edits() = taps().filter { "edit" in it.second }
        fixture.push(snapshot(shotRun(18f, 36f)))
        vm.recipeEditorOpened()
        VmHarness.idle()
        assertEquals(0, edits().size)
        val follow = coreJson.encodeToJsonElement(coffee.crema.core.WaterFollowView.serializer(), coffee.crema.core.WaterFollowView(coffee.crema.core.WaterFollowKind.Ready, stepId = "s_water001"))
        fixture.push(snapshot(JsonObject(shotRun(18f, 36f).jsonObject + ("waterFollow" to follow))))
        vm.recipeEditorOpened()
        VmHarness.idleUntil("told") { edits().size == 1 }
        assertTrue(vm.ui.value.userMessages.isEmpty())
    }

    /** The hub's Steam step on this remote's Steam card (#1207). */
    private fun steaming(set: Float? = null, taps: Boolean? = true) = snapshot(hubRun("running", "s_wait0001")).copy(
        steamStepTaps = taps,
        steamMilk = SteamMilkSnapshot(
            SteamMilkView(
                status = SteamMilkStatus.Off,
                step = SteamStepView("s_steam001", setMilkG = set, time = SteamStepTime(seconds = 28f, source = SteamTimeSource.Planned, finishC = 55f), onDe1 = true),
            ),
        ),
    )

    private fun setSteams() = fixture.handled.filter { it.first == "setSteamStep" }.map { it.second.substringBeforeLast(',') }

    /** The Steam card sets the hub's cup, shows it at once, and never sends the own steam time. */
    @Test
    fun `the Steam card sets the hub's step for this cup`() {
        val (vm, _) = remote()
        fixture.push(steaming())
        fun cup() = steamCup(vm)
        val shown = { cup().step.setMilkG }
        assertTrue(cup().gate.editable)
        fixture.holdReplies = true
        vm.setSteamStep(cup(), RelaySteamStepSet.MilkG(135u))
        assertEquals(135f, shown(), "before the answer")
        vm.setSteamStep(cup(), RelaySteamStepSet.MilkG(140u))
        fixture.holdReplies = false
        VmHarness.idleUntil("both at the hub") { setSteams().size == 2 }
        assertEquals(listOf("run:two,s_steam001,135g", "run:two,s_steam001,140g"), setSteams())
        VmHarness.idleUntil("answered") { VmHarness.ownState(vm).mirror?.steamStep?.answered == true }
        assertEquals(140f, shown(), "until the hub's snapshot")
        fixture.push(steaming(set = 140f))
        assertNull(VmHarness.ownState(vm).mirror?.steamStep)
        assertEquals(140f, shown())

        // Refused: why, and the hub's value again.
        fixture.refused += "setSteamStep"
        vm.setSteamStep(cup(), null)
        assertNull(shown())
        VmHarness.idleUntil("the refusal") { vm.ui.value.userMessages.any { "refused by the hub" in it } && VmHarness.ownState(vm).mirror?.steamStep == null }
        assertEquals(140f, shown())
        assertTrue(fixture.handled.none { it.first.startsWith("setQcSteam") || it.first == "setSteamTime" }, "${fixture.handled}")
    }

    /** [steaming] with nothing else set for the hub's cup. */
    private fun milkOnly(set: Float?) = steaming(set).copy(cup = RemoteFixture.hubCupWith(null, coffee.crema.core.CupChanges()))

    /** Milk alone set on the hub has a chip here too; its \u21ba names the step, and the chip goes at once. */
    @Test
    fun `the chip on a remote has the hub's milk, and takes it off there`() {
        val (vm, _) = remote()
        vm.setWeightUnit("g")
        fixture.push(milkOnly(null))
        show(phone = false, vm)
        val chip = hasText("This cup", substring = true) and hasClickAction()
        compose.onNode(chip).assertDoesNotExist()
        fixture.push(milkOnly(140f))
        compose.waitForIdle()
        compose.onNode(chip).assertTextContains("140 g", substring = true).performClick()
        compose.waitForIdle()
        fixture.holdReplies = true
        compose.onNode(hasClickAction() and androidx.compose.ui.test.hasAnyAncestor(androidx.compose.ui.test.isPopup()) and androidx.compose.ui.test.SemanticsMatcher("\u21ba") { androidx.compose.ui.semantics.SemanticsProperties.Text !in it.config }).performClick()
        compose.waitForIdle()
        compose.onNode(chip).assertDoesNotExist()
        fixture.holdReplies = false
        VmHarness.idleUntil("the reset at the hub") { setSteams().isNotEmpty() }
        assertEquals(listOf("run:two,s_steam001,reset"), setSteams())
    }

    /** Reset all names the shot of the hub's run: the hub's core takes the milk off with it. */
    @Test
    fun `Reset all on a remote with only milk set goes to the hub`() {
        val (vm, _) = remote()
        fixture.push(milkOnly(140f).let { s ->
            s.copy(recipeRun = JsonObject(shotRun(18f, 36f, open = false).jsonObject + hubRun("running", "s_wait0001").jsonObject.filterKeys { it == "phase" || it == "current" || it == "steps" }))
        })
        show(phone = false, vm)
        compose.onNode(hasText("This cup", substring = true) and hasClickAction()).performClick()
        compose.waitForIdle()
        compose.onNode(hasText("Reset all")).performClick()
        VmHarness.idleUntil("the reset at the hub") { shotSets().isNotEmpty() }
        assertEquals(listOf("run:two,s_shot0001,reset"), shotSets())
        assertTrue(vm.ui.value.userMessages.isEmpty(), "${vm.ui.value.userMessages}")
    }

    @Test
    fun `an older hub's steam step is only shown`() {
        val (vm, _) = remote()
        fixture.push(steaming(taps = null))
        val cup = steamCup(vm)
        assertEquals("130 g milk", "${cup.detail.milkG?.toInt()} g milk")
        assertFalse(cup.gate.editable, "read-only")
    }

    @Test
    fun `a view-only remote's steam card is only shown`() {
        fixture.viewOnly = true
        val (vm, _) = remote()
        fixture.push(steaming())
        assertFalse(steamCup(vm).gate.editable)
    }

    /** A second tap waits for the first one's answer. */
    @Test
    fun `a tap still on its way isn't sent twice`() {
        val (vm, _) = remote()
        fixture.push(snapshot(hubRun("running", "s_wait0001")))
        fixture.holdReplies = true
        val at = assertNotNull(vm.ui.value.hubRunShown()).press
        vm.hubRecipeAct(coffee.crema.core.RunActionKind.Next, at)
        vm.hubRecipeAct(coffee.crema.core.RunActionKind.Next, at)
        VmHarness.idleUntil("the tap at the hub") { taps().isNotEmpty() }
        VmHarness.idle()
        assertEquals(1, taps().size)
        fixture.holdReplies = false
    }

    @Test
    @Config(qualifiers = "w411dp-h891dp")
    fun `the phone's taps go to the hub, for the step shown`() = tapsGoToTheHub(phone = true)

    @Test
    fun `the tablet's taps go to the hub, for the step shown`() = tapsGoToTheHub(phone = false)

    /** A view-only remote: the same page, with nothing to tap. */
    private fun showsTheHubsRun(phone: Boolean) {
        fixture.viewOnly = true
        val (vm, _) = remote()
        fixture.push(snapshot(hubRun("running", "s_wait0001")))
        show(phone, vm)
        compose.onNodeWithText("$hub is making this.", useUnmergedTree = true).assertExists()
        compose.onNodeWithText("On $hub", substring = true, useUnmergedTree = true).assertExists()
        compose.onNodeWithTag("recipe-run-steps").assertExists()
        for (action in listOf("skip", "next", "pause", "back")) compose.onNodeWithTag("recipe-act-$action").assertDoesNotExist()
        compose.onNodeWithTag("recipe-main").assertDoesNotExist()
        compose.onNodeWithTag("hub-run-main").assertDoesNotExist()
        compose.onNodeWithText("Coffee").assertDoesNotExist()
        compose.onNodeWithText("Go on at $hub", useUnmergedTree = true).assertExists()

        // On a machine step, where to start it.
        fixture.push(snapshot(hubRun("running", "s_steam001")))
        fixture.push(snapshot(hubRun("running", "s_steam001"), policy = StartPolicy.GroupHeadOnly))
        compose.waitForIdle()
        said("Press Steam on the group head")
        fixture.push(snapshot(hubRun("running", "s_steam001"), policy = StartPolicy.AppStart))
        compose.waitForIdle()
        compose.onNodeWithText("Start Steam on $hub", useUnmergedTree = true).assertExists()

        // Steaming already: nothing left to press.
        edit(vm) { it.copy(machineStateName = coffee.crema.core.MachineState.Steam) }
        compose.onNodeWithTag("hub-run-foot").assertDoesNotExist()
        edit(vm) { it.copy(machineStateName = coffee.crema.core.MachineState.Idle) }

        // A shot starting keeps the remote's Stop.
        edit(vm) { it.copy(shotStarting = true) }
        compose.onNodeWithTag("hub-run-foot").assertDoesNotExist()
        compose.onNodeWithText("Stop", useUnmergedTree = true).assertExists()
        edit(vm) { it.copy(shotStarting = false) }

        // The run is over: Brew as before.
        fixture.push(snapshot())
        compose.waitForIdle()
        compose.onNodeWithTag("hub-run").assertDoesNotExist()
        compose.onNodeWithText("Coffee", useUnmergedTree = true).assertExists()
    }

    /** The hub's flow keeps a named Stop from its countdown to its end. */
    private fun stopsTheHubsFlow(phone: Boolean) {
        val (vm, _) = remote()
        val steam = JsonObject(hubRun("running", "s_steam001").jsonObject + ("lead" to JsonPrimitive("steam")))
        // The golden's steam step as one of hot water.
        val water = JsonObject(steam + ("lead" to JsonPrimitive("water")) + ("steps" to kotlinx.serialization.json.JsonArray(steam.getValue("steps").jsonArray.map {
            if (it.jsonObject["id"] != JsonPrimitive("s_steam001")) it
            else JsonObject(it.jsonObject + mapOf("kind" to JsonPrimitive("water"), "primary" to JsonPrimitive("108 g"), "detail" to coreJson.parseToJsonElement("""{"type":"water","content":{"mode":"grams","value":108.0,"tempC":90.0,"vesselId":null,"timesShotMax":null,"runsAs":null}}""")))
        })))
        val stops = { fixture.handled.count { it == "machineState" to "IDLE" } }
        fun stop(at: String, label: String = "Stop") {
            compose.waitForIdle()
            val before = stops()
            compose.onNodeWithTag("hub-run-stop").assertTextContains(label).performClick()
            if (phone) assertTrue(compose.onNodeWithTag("hub-run-stop").getUnclippedBoundsInRoot().run { right - left } > 340.dp, "as wide as the page")
            VmHarness.idleUntil("$label at the hub, $at") { stops() == before + 1 }
            assertTrue(compose.onAllNodesWithTag("steam-run").fetchSemanticsNodes().isEmpty(), "one $label")
        }
        fixture.push(snapshot(JsonObject(water + ("waterFollow" to coreJson.parseToJsonElement("""{"kind":"countdown","stepId":"s_steam001","endsAtMs":99999999999999}""")))))
        show(phone, vm)
        stop("counting down")
        val starting = JsonObject(water + ("starting" to JsonPrimitive("water")))
        fixture.push(snapshot(starting))
        stop("asked for")
        edit(vm) { it.copy(machineStateName = coffee.crema.core.MachineState.HotWater) }
        stop("pouring")
        edit(vm) { it.copy(machineStateName = coffee.crema.core.MachineState.Idle) }

        // Water that waits for the group head hasn't begun.
        fixture.push(snapshot(starting, policy = StartPolicy.GroupHeadOnly))
        compose.waitForIdle()
        compose.onNodeWithTag("hub-run-stop").assertDoesNotExist()
        said("Press Water on the group head")

        for ((appStop, puffing) in listOf(true to false, true to true, false to false)) {
            fixture.push(snapshot(steam).copy(steamMilk = coffee.crema.settings.SteamMilkSnapshot(
                view = coffee.crema.core.SteamMilkView(status = coffee.crema.core.SteamMilkStatus.Set, running = coffee.crema.core.SteamRunView(stopsAtS = 30f, milkG = null, appStop = appStop, canStopSooner = true, puffing = puffing)),
            )))
            edit(vm) { it.copy(machineStateName = coffee.crema.core.MachineState.Steam) }
            if (appStop) stop("steaming", if (puffing) "Purge" else "Stop")
            else {
                compose.onNodeWithTag("hub-run-stop").assertDoesNotExist()
                said("Stop at the group head.")
            }
        }
    }

    @Test
    fun `a view-only remote's Stop sends nothing and says why`() {
        fixture.viewOnly = true
        val (vm, _) = remote()
        fixture.push(snapshot(JsonObject(hubRun("running", "s_steam001").jsonObject + ("starting" to JsonPrimitive("water")))))
        show(phone = false, vm)
        compose.onNodeWithTag("hub-run-stop").performClick()
        VmHarness.idleUntil("the refusal") { vm.ui.value.userMessages.any { it == coffee.crema.machine.RelayMachine.viewOnly(hub) } }
        assertTrue(fixture.handled.none { it.first == "machineState" }, "${fixture.handled}")
    }

    @Test
    @Config(qualifiers = "w411dp-h891dp")
    fun `the phone stops the hub's water and steam by name`() = stopsTheHubsFlow(phone = true)

    @Test
    fun `the tablet stops the hub's water and steam by name`() = stopsTheHubsFlow(phone = false)

    /** A pour's snapshots, one a second, differ in its amount: the remote's core is told of a setting only as it changes. */
    @Test
    fun `a pour's snapshots push no settings again, and a change in the middle of one still goes`() {
        val (vm, _) = remote()
        val pushed = pushes(vm)
        fun pour(g: Int, base: ConfigSnapshot = snapshot()) =
            fixture.push(base.copy(waterPour = coreJson.parseToJsonElement("""{"addedG":$g.0,"targetG":165.0,"source":"scale"}""")))
        pour(1)
        pushed.clear()
        for (g in 2..12) pour(g)
        assertEquals(0, pushed.size)
        assertEquals(12f, vm.ui.value.waterPour(vm.live.value)?.addedG, "the amount shows")
        val longer = snapshot().copy(maxShotDurationS = S.maxShotDurationS + 7)
        pour(13, longer)
        assertEquals(listOf(S.maxShotDurationS + 7), pushed.map { it.maxShotDurationS })
        pour(14, longer)
        assertEquals(1, pushed.size)
    }

    /** The same settings again still settle what the core has: after a reconnect, over an edit the hub never got, and over a cup held for a switch. */
    @Test
    fun `a snapshot that ends an edit, or comes first after a reconnect, is always pushed`() {
        val (vm, _) = remote()
        val pushed = pushes(vm)
        fixture.push(snapshot())
        val edit = coffee.crema.machine.MachineCommand.SetStopOnWeight(!S.stopOnWeight)
        val cases = mapOf<String, (coffee.crema.settings.MirroredSettings) -> coffee.crema.settings.MirroredSettings>(
            "reconnected" to { it.welcomed(hub) },
            "an edit the hub never got" to { m -> m.withPending(edit).first.let { it.copy(unconfirmed = it.pending.keys) } },
            "a held cup" to { it.copy(cupHeld = true) },
        )
        for ((what, change) in cases) {
            pushed.clear()
            edit(vm) { it.copy(mirror = change(assertNotNull(it.mirror))) }
            fixture.push(snapshot())
            assertEquals(1, pushed.size, what)
            fixture.push(snapshot())
            assertEquals(1, pushed.size, "$what, then nothing new")
        }
    }

    /** What the remote's core is told of its settings from here on. */
    private fun pushes(vm: MainViewModel): MutableList<MainUiState> {
        val field = RemoteConfigController::class.java.getDeclaredField("pushCoreInputs").apply { isAccessible = true }
        val controller = VmHarness.remoteConfig(vm)
        @Suppress("UNCHECKED_CAST")
        val real = field.get(controller) as (MainUiState) -> Unit
        val pushed = mutableListOf<MainUiState>()
        field.set(controller, { s: MainUiState -> pushed += s; real(s) })
        return pushed
    }

    @Test
    @Config(qualifiers = "w411dp-h891dp")
    fun `the phone's picker lists the hub's recipes and sends the pick`() = picksFromTheHub(phone = true)

    @Test
    fun `the tablet's picker lists the hub's recipes and sends the pick`() = picksFromTheHub(phone = false)

    @Test
    @Config(qualifiers = "w411dp-h891dp")
    fun `a view-only phone shows the hub's run with nothing to tap`() = showsTheHubsRun(phone = true)

    @Test
    fun `a view-only tablet shows the hub's run with nothing to tap`() = showsTheHubsRun(phone = false)
}
