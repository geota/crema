package coffee.crema.ui

import android.app.Application
import android.os.SystemClock
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.lifecycle.ViewModelStore
import coffee.crema.core.CupField
import coffee.crema.core.NotificationSource
import coffee.crema.core.RelaySteamStepSet
import coffee.crema.core.RunPhase
import coffee.crema.history.Stage2Rule
import coffee.crema.machine.CommandOutcome
import coffee.crema.persist.SafeFile
import coffee.crema.settings.ConfigSnapshot
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.After
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** Brew's Save on an armed recipe (#1390, settings-layering §2.9), over a real VM and the real core. */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class BrewSaveVmTest {
    @get:Rule val stage2 = Stage2Rule(enabled = true)
    @get:Rule val compose = createComposeRule()
    private val store = ViewModelStore()

    @Before fun open() = SafeFile.openAllForTest()

    @After fun close() = VmHarness.end(store)

    private val id = "recipe:latte"

    /** Brew with "Example latte" armed: a shot to 45 g, then 40 s of steam. */
    private fun armed(role: String? = null): MainViewModel {
        role?.let { VmHarness.persistRole(it) }
        val vm = VmHarness.build(store)
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.idleUntil("the recipe boot") { VmHarness.library(vm).recipeRouteReadyNow }
        de1(vm, 2, 0)
        store(vm, 45)
        assertTrue(VmHarness.onMain("the arm") { vm.recipeRun.arm(id) })
        settle(vm)
        VmHarness.idleUntil("the shot's cup") { tick(vm); own(vm).resolvedCup?.yieldG?.value == 45f }
        return vm
    }

    private fun store(vm: MainViewModel, yieldG: Int) {
        val profile = own(vm).profiles.first().id
        val doc = """{"v":1,"id":"$id","name":"Example latte","steps":[
            {"id":"s_shot0000","kind":"shot","profile":{"type":"profile","id":"$profile","name":"Example"},"doseG":18,"yieldTarget":{"mode":"grams","value":$yieldG}},
            {"id":"s_steam000","kind":"steam","steamS":40}],"createdAt":1,"updatedAt":1}"""
        assertNotNull(VmHarness.guidedBrew(vm).docEdits.store(doc))
        settle(vm)
    }

    private fun own(vm: MainViewModel) = VmHarness.ownState(vm)

    /** The taps so far, and a Save among them, are done, and the cup shown is read after them. */
    private fun settle(vm: MainViewModel) {
        VmHarness.idle()
        VmHarness.onMain("the taps") { vm.recipeRun.inTurn {} }
        VmHarness.settleCup(vm)
    }

    /** The core puts the Shot step on the DE1 on a tick. */
    private fun tick(vm: MainViewModel) {
        VmHarness.advance(250)
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onTick(SystemClock.elapsedRealtime().toULong()))
        settle(vm)
    }

    private fun de1(vm: MainViewModel, state: Int, sub: Int) {
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onNotification(
            NotificationSource.DE1_STATE, byteArrayOf(state.toByte(), sub.toByte()), SystemClock.elapsedRealtime().toULong(),
        ))
        settle(vm)
    }

    /** A shot of 12 s, kept. */
    private fun shot(vm: MainViewModel) {
        de1(vm, 4, 5)
        VmHarness.advance(250)
        val sample = byteArrayOf(0x12, 0x34, 0x90.toByte(), 0, 0x28, 0, 0x5c, 0x80.toByte(), 0, 0x58, 0, 0x5a, 0, 0x5d, 0, 0x60, 0x40, 3, 0x96.toByte())
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onNotification(NotificationSource.DE1_SHOT_SAMPLE, sample, SystemClock.elapsedRealtime().toULong()))
        settle(vm)
        VmHarness.advance(12_000)
        de1(vm, 2, 0)
        VmHarness.idleUntil("the steam step") { tick(vm); own(vm).recipeRun.view?.current == "s_steam000" }
    }

    private fun setYield(vm: MainViewModel, g: Double) {
        vm.setCupValue(CupField.Yield, g)
        settle(vm)
    }

    private fun save(vm: MainViewModel, toProfile: Boolean = false) {
        vm.quickSave(toProfile = toProfile)
        settle(vm)
    }

    private fun steps(vm: MainViewModel): List<JsonObject> =
        coreJson.parseToJsonElement(assertNotNull(VmHarness.guidedBrew(vm).recipeDocJson(id))).jsonObject["steps"]!!.jsonArray.map { it.jsonObject }

    private fun storedYield(vm: MainViewModel) = steps(vm)[0]["yieldTarget"]!!.jsonObject["value"]!!.jsonPrimitive.content.toFloat()

    private fun storedSteam(vm: MainViewModel) = steps(vm)[1]["steamS"]!!.jsonPrimitive.content.toFloat()

    private fun yieldNow(vm: MainViewModel) = own(vm).resolvedCup?.yieldG?.value

    @Test
    fun `Save writes the armed recipe, and this cup keeps its value`() {
        val vm = armed()
        assertTrue(!own(vm).quickSavePlan().enabled, "nothing to save yet")
        setYield(vm, 40.0)
        val plan = own(vm).quickSavePlan()
        assertEquals("Save to Example latte" to null, plan.label to plan.offersSaveToProfile, "one shot: never the profile (#1494)")
        val profiles = own(vm).profiles

        save(vm)
        assertEquals(40f, storedYield(vm))
        assertEquals(profiles, own(vm).profiles, "the profile is left alone")
        assertEquals(40f, yieldNow(vm))
        assertEquals("Saved to Example latte", own(vm).quickSaveUndo?.message)
        assertTrue(!own(vm).hasCupChanges() && !own(vm).quickSavePlan().enabled)
        vm.resetAllCup(); settle(vm)
        assertEquals(40f, yieldNow(vm), "Reset has nothing to take back")
    }

    @Test
    fun `Undo puts the recipe back, unless it was edited since`() {
        val vm = armed()
        setYield(vm, 40.0)
        save(vm)
        vm.undoQuickSave(own(vm).quickSaveUndo!!.seq); settle(vm)
        assertEquals(45f, storedYield(vm))
        assertEquals(40f to true, yieldNow(vm) to own(vm).hasCupChanges(), "the change is this cup's again")
        assertNull(own(vm).quickSaveUndo)

        save(vm)
        val seq = own(vm).quickSaveUndo!!.seq
        store(vm, 50)
        vm.undoQuickSave(seq); settle(vm)
        assertEquals(50f, storedYield(vm), "the later edit stands")
    }

    @Test
    fun `nothing of a recipe with one shot is saved to the profile`() {
        val vm = armed()
        val profiles = own(vm).profiles
        save(vm) // nothing to save
        setYield(vm, 40.0)
        save(vm, toProfile = true)
        vm.quickSave("Example copy", toProfile = true); settle(vm)
        assertEquals(profiles, own(vm).profiles)
    }

    /** Both values are read behind the taps before the Save, however busy the lane is. */
    @Test
    fun `a Save right behind the taps takes them, and waits for nothing on Main`() {
        val vm = armed()
        val hold = java.util.concurrent.CountDownLatch(1)
        CoroutineScope(VmHarness.coreLane(vm).dispatcher).launch { hold.await() }
        val run = own(vm).recipeRun.view!!.runId!!
        val before = System.nanoTime()
        vm.setCupValue(CupField.Yield, 40.0)
        VmHarness.onMain("the steam time") { vm.recipeRun.setSteamStep(run, "s_steam000", RelaySteamStepSet.SteamS(25u.toUShort())) }
        vm.quickSave()
        VmHarness.idle()
        assertTrue(System.nanoTime() - before < 5_000_000_000, "Main went on")
        assertEquals(45f, storedYield(vm), "nothing is written before the core has the taps")
        hold.countDown()
        settle(vm)
        assertEquals(40f to 25f, storedYield(vm) to storedSteam(vm))
    }

    @Test
    fun `the next cup runs the saved recipe`() {
        val vm = armed()
        val run = own(vm).recipeRun.view!!.runId!!
        setYield(vm, 40.0)
        assertTrue(VmHarness.onMain("the steam time") { vm.recipeRun.setSteamStep(run, "s_steam000", RelaySteamStepSet.SteamS(25u.toUShort())) })
        save(vm)
        shot(vm)
        de1(vm, 5, 7)
        VmHarness.advance(25_000)
        de1(vm, 2, 0)
        VmHarness.idleUntil("the next cup") { tick(vm); own(vm).recipeRun.view?.let { it.runId != run && it.phase == RunPhase.Armed } == true }
        VmHarness.idleUntil("its cup") { tick(vm); yieldNow(vm) == 40f }
        assertTrue(!own(vm).hasCupChanges())
        assertEquals("25 s", own(vm).recipeRun.view!!.steps[1].primary)
    }

    /** The Done line's Save (#1494): the cup that was made, whatever is set for the next one. */
    @Test
    fun `Done's Save writes the cup that was made, and its Undo puts the recipe back`() {
        val vm = armed()
        val run = own(vm).recipeRun.view!!.runId!!
        setYield(vm, 40.0)
        assertTrue(VmHarness.onMain("the steam time") { vm.recipeRun.setSteamStep(run, "s_steam000", RelaySteamStepSet.SteamS(25u.toUShort())) })
        shot(vm)
        de1(vm, 5, 7)
        VmHarness.advance(25_000)
        de1(vm, 2, 0)
        VmHarness.idleUntil("the next cup") { tick(vm); own(vm).recipeRun.view?.let { it.runId != run && it.phase == RunPhase.Armed } == true }
        VmHarness.idleUntil("the line") { tick(vm); vm.cupView()?.lines?.firstOrNull()?.text?.contains("18 g \u2192 45 g") == true }
        assertEquals(45f, yieldNow(vm))
        compose.setContent { coffee.crema.ui.theme.CremaTheme { val ui by vm.ui.collectAsState(); coffee.crema.ui.components.CupLines(vm.cupView(), ui, vm) } }
        compose.onNodeWithText("Save").performClick()
        settle(vm)
        assertEquals(40f to 25f, storedYield(vm) to storedSteam(vm))
        assertEquals("Saved to Example latte", own(vm).quickSaveUndo?.message)
        VmHarness.idleUntil("the next cup is made with it") { tick(vm); yieldNow(vm) == 40f }
        assertTrue(!own(vm).hasCupChanges() && vm.doneSave() == null)

        vm.undoQuickSave(own(vm).quickSaveUndo!!.seq); settle(vm)
        assertEquals(45f to 40f, storedYield(vm) to storedSteam(vm))
        VmHarness.idleUntil("the next cup is the recipe's") { tick(vm); yieldNow(vm) == 45f }
        assertNotNull(vm.doneSave(), "and its Save is there again")
    }

    /** A reset's Undo (#1494): all of it, or the core's words; never the old number set over what changed since. */
    @Test
    fun `a reset of the recipe's cup is undone whole, or not at all`() {
        val vm = armed()
        fun undo() { vm.undoCupReset(assertNotNull(own(vm).cupResetUndo).seq); settle(vm) }
        fun resetYield() { vm.resetCupItem(assertNotNull(vm.cupView()).items.first { it.field == CupField.Yield }); settle(vm) }
        setYield(vm, 40.0)
        resetYield()
        assertEquals(45f, yieldNow(vm))
        undo()
        assertEquals(40f, yieldNow(vm))

        resetYield()
        vm.setCupValue(CupField.BrewTemp, 91.0); settle(vm)
        undo()
        assertEquals(45f to 91f, own(vm).resolvedCup!!.let { it.yieldG.value to it.brewTemp.value })
        assertEquals("That has already moved on", own(vm).userMessages.last())
        assertNull(own(vm).cupResetUndo)
    }

    /** Another recipe ends the shot's values and the steam's; the Undo of that pick, by either message, brings back both. */
    @Test
    fun `a pick's Undo brings the whole cup back`() {
        val vm = armed()
        val profile = own(vm).profiles.first().id
        val other = """{"v":1,"id":"recipe:other","name":"Another example","steps":[
            {"id":"s_shot0000","kind":"shot","profile":{"type":"profile","id":"$profile","name":"Example"},"doseG":17}],"createdAt":1,"updatedAt":1}"""
        assertNotNull(VmHarness.guidedBrew(vm).docEdits.store(other))
        assertTrue(VmHarness.onMain("the pick") { vm.pickRecipe(id) }); settle(vm)
        val run = own(vm).recipeRun.view!!.runId!!
        setYield(vm, 40.0)
        assertTrue(VmHarness.onMain("the steam time") { vm.recipeRun.setSteamStep(run, "s_steam000", RelaySteamStepSet.SteamS(25u.toUShort())) })
        settle(vm)
        val chip = assertNotNull(vm.cupView()?.chip)
        assertTrue("25 s" in chip, chip)
        for (own in listOf(false, true)) {
            assertTrue(VmHarness.onMain("another pick") { vm.pickRecipe("recipe:other") }); settle(vm)
            assertNull(vm.cupView()?.chip)
            val cleared = assertNotNull(own(vm).cupPickUndo)
            assertTrue("40 g" in cleared.message && "25 s" in cleared.message, cleared.message)
            VmHarness.onMain("the Undo") { if (own) vm.undoCupPick(cleared.seq) else vm.undoRecipePick(assertNotNull(own(vm).recipePickUndo).seq) }
            settle(vm)
            assertEquals(id, own(vm).activeRecipeId)
            assertEquals(chip, vm.cupView()?.chip, if (own) "by its own message" else "by the pick's")
            assertNull(own(vm).cupPickUndo)
        }
    }

    private fun offersTheRecipe(phone: Boolean) {
        val vm = armed()
        assertEquals("s_steam000", own(vm).cupSteam()?.step?.stepId, "the Steam step is there before the DE1 says anything more")
        setYield(vm, 40.0)
        compose.setContent {
            coffee.crema.ui.theme.CremaTheme {
                val ui by vm.ui.collectAsState()
                if (phone) coffee.crema.ui.phone.PhoneQuickSheet(ui, ui.activeProfile(), vm) {}
                else coffee.crema.ui.screens.BrewScreen(vm, onNav = {}, onConnect = {})
            }
        }
        if (!phone) compose.onNodeWithContentDescription("Quick Controls").performClick()
        compose.onAllNodesWithText("Save to Example latte").onFirst().run { if (phone) performScrollTo(); assertIsDisplayed() }
        compose.onNodeWithText("Save to profile instead…").assertDoesNotExist()
        compose.onAllNodesWithText("Save to Example latte").onFirst().performClick()
        settle(vm)
        assertEquals(40f, storedYield(vm))
    }

    @Test
    @Config(qualifiers = "w411dp-h891dp")
    fun `the phone's Quick Controls save to the recipe, never to its profile`() = offersTheRecipe(phone = true)

    @Test
    @Config(qualifiers = "w1280dp-h800dp-land")
    fun `the tablet's Quick Controls save to the recipe, never to its profile`() = offersTheRecipe(phone = false)

    /** The changes are the espresso shot's: a recipe without a Shot step has no use for them (#1215, as on web). */
    private fun chip(phone: Boolean) {
        val vm = armed()
        val pour = """{"v":1,"id":"recipe:pour","name":"Example pour-over","brew":{"method":"pourover","doseG":15,"water":{"mode":"grams","value":250}},
            "steps":[{"id":"s_pour0001","kind":"pour","target":{"mode":"total","g":250}}],"createdAt":1,"updatedAt":1}"""
        assertNotNull(VmHarness.guidedBrew(vm).docEdits.store(pour))
        vm.pickRecipe(id)
        setYield(vm, 40.0)
        compose.setContent {
            coffee.crema.ui.theme.CremaTheme {
                if (phone) coffee.crema.ui.phone.PhoneBrewScreen(vm, onNav = {}, onConnect = {}) else coffee.crema.ui.screens.BrewScreen(vm, onNav = {}, onConnect = {})
            }
        }
        val chip = hasText("This cup", substring = true) and hasClickAction()
        compose.onNode(chip).assertIsDisplayed().performClick()
        compose.onNodeWithText("Reset all").assertIsDisplayed()
        compose.onNodeWithText("Save to Example latte").assertIsDisplayed().performClick()
        settle(vm)
        assertEquals(40f, storedYield(vm))

        vm.pickRecipe("recipe:pour")
        settle(vm)
        setYield(vm, 41.0)
        assertTrue(own(vm).hasCupChanges(), "the shot's changes are still there")
        assertEquals(null, vm.cupView()?.chip, "and the core shows none beside a hand brew")
        compose.waitForIdle()
        compose.onNode(chip).assertDoesNotExist()
    }

    @Test
    @Config(qualifiers = "w411dp-h891dp")
    fun `the phone's chip shows on a recipe with a shot, not on a hand brew`() = chip(phone = true)

    @Test
    @Config(qualifiers = "w1280dp-h800dp-land")
    fun `the tablet's chip shows on a recipe with a shot, not on a hand brew`() = chip(phone = false)

    /** A remote's button says where the hub saves, and its Save is the hub's own. */
    @Test
    fun `a remote's Save goes to the hub's recipe`() {
        val vm = armed("primary")
        setYield(vm, 40.0)
        val sent = readHubRecipes(coreJson.decodeFromString(ConfigSnapshot.serializer(), VmHarness.remoteConfig(vm).configSnapshotJson()))
        assertEquals("Example latte" to true, sent?.recipeSave?.let { it.name to it.changed })
        fun fromRemote(args: String) = VmHarness.onMain("the Save") {
            VmHarness.proxyController(vm).handleRelayedControl("quickSave", args, "remote-1", "Example phone")
        }
        assertEquals(CommandOutcome.Accepted, fromRemote(""))
        settle(vm)
        assertEquals(40f to 40f, storedYield(vm) to yieldNow(vm))
        assertEquals(CommandOutcome.Refused("Nothing to save"), fromRemote(""))
    }
}
