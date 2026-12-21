package coffee.crema.ui

import android.app.Application
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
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
 * picks by id and shows the hub's run with nothing to tap.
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

    private fun snapshot(run: JsonElement? = null, lock: JsonElement? = null): ConfigSnapshot =
        S.copy(recipeMenu = fields["recipeMenu"], recipeRun = run, pickLock = lock)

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
        assertNull(vm.ui.value.manualRecipe(), "its own recipe isn't Brew's while paired")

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
        assertEquals(own, VmHarness.ownState(vm).copy(mirror = null).effective().manualRecipe()?.id)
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
    fun `an older hub's remote has no recipes to offer`() {
        val (vm, _) = remote()
        fixture.push(S)
        assertEquals(emptyList(), vm.ui.value.hubRecipeRows())
        assertNull(vm.ui.value.hubRunShown())
        assertNull(vm.ui.value.brewPickLock())
    }

    // ── The screens ──

    private fun edit(vm: MainViewModel, f: (MainUiState) -> MainUiState) {
        (MainViewModel::class.java.getDeclaredField("_ui").apply { isAccessible = true }.get(vm) as UiStore).update(f)
        compose.waitForIdle()
    }

    private fun show(phone: Boolean, vm: MainViewModel) {
        compose.setContent { CremaTheme { if (phone) PhoneBrewScreen(vm, onNav = {}, onConnect = {}) else BrewScreen(vm, onNav = {}, onConnect = {}) } }
        compose.waitForIdle()
    }

    private fun clock() = compose.onNodeWithTag("recipe-run-clock").fetchSemanticsNode().config[androidx.compose.ui.semantics.SemanticsProperties.Text].single().text

    /** The last snapshot's run may be long over: its clock stands still, it keeps no screen on, and nothing says it goes on. */
    @Test
    fun `a lost link stops the run's clock, releases its holds and says what to do`() {
        val (vm, _) = remote()
        fixture.push(snapshot(hubRun("running", "s_steam001")))
        show(phone = false, vm)
        assertTrue(vm.ui.value.runHoldsSaver() && vm.ui.value.runHoldsScreen())
        compose.onNodeWithTag("hub-run-foot").assertExists()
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
        compose.onNodeWithText("$hub is making this.", useUnmergedTree = true).assertDoesNotExist()
        compose.onNodeWithText("To stop, use the DE1.", useUnmergedTree = true).assertExists()
        compose.onNodeWithTag("hub-run-foot").assertDoesNotExist()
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

    private fun showsTheHubsRun(phone: Boolean) {
        val (vm, _) = remote()
        fixture.push(snapshot(hubRun("running", "s_wait0001")))
        show(phone, vm)
        compose.onNodeWithText("$hub is making this.", useUnmergedTree = true).assertExists()
        compose.onNodeWithText("On $hub", substring = true, useUnmergedTree = true).assertExists()
        compose.onNodeWithTag("recipe-run-steps").assertExists()
        for (action in listOf("skip", "next", "pause", "back")) compose.onNodeWithTag("recipe-act-$action").assertDoesNotExist()
        compose.onNodeWithTag("recipe-main").assertDoesNotExist()
        compose.onNodeWithText("Coffee").assertDoesNotExist()
        // A hand step: no buttons for it here yet (#860).
        compose.onNodeWithText("Go on at $hub", useUnmergedTree = true).assertExists()

        // On a machine step, where to start it.
        fixture.push(snapshot(hubRun("running", "s_steam001")))
        edit(vm) { it.copy(startPolicy = StartPolicy.GroupHeadOnly) }
        compose.onNodeWithText("Press Steam on the group head", useUnmergedTree = true).assertExists()
        edit(vm) { it.copy(startPolicy = StartPolicy.AppStart) }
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

    @Test
    @Config(qualifiers = "w411dp-h891dp")
    fun `the phone's picker lists the hub's recipes and sends the pick`() = picksFromTheHub(phone = true)

    @Test
    fun `the tablet's picker lists the hub's recipes and sends the pick`() = picksFromTheHub(phone = false)

    @Test
    @Config(qualifiers = "w411dp-h891dp")
    fun `the phone shows the hub's run with nothing to tap`() = showsTheHubsRun(phone = true)

    @Test
    fun `the tablet shows the hub's run with nothing to tap`() = showsTheHubsRun(phone = false)
}
