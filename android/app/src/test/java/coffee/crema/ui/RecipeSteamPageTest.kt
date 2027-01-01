package coffee.crema.ui

import android.app.Application
import android.os.SystemClock
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTouchInput
import androidx.lifecycle.ViewModelStore
import coffee.crema.ble.De1BleManager
import coffee.crema.ble.ScaleBleManager
import coffee.crema.ble.SettingWriteOrder
import coffee.crema.ble.profileWriteAckSource
import coffee.crema.core.CalibrationPoint
import coffee.crema.core.CalibrationSource
import coffee.crema.core.ContainerDraft
import coffee.crema.core.ContainerShape
import coffee.crema.core.NotificationSource
import coffee.crema.core.RunActionKind
import coffee.crema.core.ScaleRole
import coffee.crema.core.SteamTopUp
import coffee.crema.core.StepStatus
import coffee.crema.core.UsualScale
import coffee.crema.core.VesselSource
import coffee.crema.core.WriteTarget
import coffee.crema.history.HistoryAuthority
import coffee.crema.history.HistoryStore
import coffee.crema.history.Stage2Rule
import coffee.crema.persist.SafeFile
import coffee.crema.ui.phone.PhoneBrewScreen
import coffee.crema.ui.screens.BrewScreen
import coffee.crema.ui.theme.CremaTheme
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.double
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
import java.util.concurrent.CopyOnWriteArrayList
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * A recipe's Steam step on Brew (#856), both layouts, over a real VM and the
 * real core: the milk poured sets its time, only Start steam starts it, and
 * Top up stays with the cup while the DE1 is at rest.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35], qualifiers = "w1280dp-h800dp-land")
class RecipeSteamPageTest {
    @get:Rule val compose = createComposeRule()
    @get:Rule val stage2 = Stage2Rule(enabled = true)

    private val store = ViewModelStore()
    private lateinit var vm: MainViewModel
    private lateinit var id: String
    private val ui get() = VmHarness.ownState(vm)
    private val run get() = ui.recipeRun

    /** The machine states the app asked the DE1 for, by their wire number. */
    private val asked = CopyOnWriteArrayList<Int>()

    @Before fun open() = SafeFile.openAllForTest()

    @After fun tearDown() = VmHarness.end(store)

    private fun patch(edit: (MainUiState) -> MainUiState) {
        (MainViewModel::class.java.getDeclaredField("_ui").apply { isAccessible = true }.get(vm) as UiStore).update(edit)
        compose.waitForIdle()
    }

    private fun feed(source: NotificationSource, bytes: ByteArray) {
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onNotification(source, bytes, now()))
        settle()
    }

    /** A start in another recipe button's place takes a new press, a second later ([coffee.crema.ui.brewlog.PressGuard]). */
    private fun tapBig() {
        VmHarness.advance(1_100)
        compose.onNodeWithTag("recipe-main").performClick()
    }

    private fun now() = SystemClock.elapsedRealtime().toULong()

    /** The screen is up. Before that `compose.waitForIdle()` has nothing to wait for, and takes two real seconds to say so (#881). */
    private var shown = false

    private fun settle() {
        // Twice: what main hands the lane (the DE1's echo of a write the
        // lane made) is applied before anything is read from the core.
        repeat(2) {
            VmHarness.drainCoreLane(vm)
            VmHarness.idle()
        }
        if (shown) compose.waitForIdle()
    }

    private fun de1(state: Int, sub: Int) = feed(NotificationSource.DE1_STATE, byteArrayOf(state.toByte(), sub.toByte()))

    private fun mmr(register: Int, value: Int) = feed(NotificationSource.DE1_MMR_READ, ByteArray(20).also {
        it[0] = 4
        it[1] = 0x80.toByte(); it[2] = (register shr 8).toByte(); it[3] = register.toByte()
        for (i in 0..3) it[4 + i] = (value shr (8 * i)).toByte()
    })

    /** Brew on a calibrated DE1 without group head controls, with [steps]'s recipe picked and started. */
    private fun brew(phone: Boolean, vararg steps: String) {
        vm = VmHarness.build(store)
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.idleUntil("the recipe boot") { VmHarness.library(vm).recipeRouteReadyNow }
        val write: suspend (WriteTarget, ByteArray, Boolean, () -> UInt?, (() -> Boolean)?, SettingWriteOrder.Place?) -> Boolean =
            { target, data, _, ack, _, _ ->
                // A profile's writes are acknowledged, as the radio does: steam waits for the profile.
                val source = profileWriteAckSource(target)
                val upload = ack()
                if (source != null && upload != null) VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onProfileWriteAck(source, data, now(), upload))
                if (target == WriteTarget.De1RequestedState) asked += data[0].toInt()
                true
            }
        CoreLane::class.java.getDeclaredField("writeDe1").apply { isAccessible = true }.set(VmHarness.coreLane(vm), write)
        vm.saveContainer(null, ContainerDraft("Example jug", JUG_G.toFloat(), 350f, ContainerShape.Jug, UsualScale.Any, usualContents = "milk"))
        VmHarness.idleUntil("the jug") { vm.ui.value.containers.isNotEmpty() }
        feed(NotificationSource.DE1_STATE, byteArrayOf(2, 0))
        mmr(0x000C, 1)
        mmr(0x381C, 0)
        mmr(0x3830, 4242)
        mmr(0x3828, 120) // 1.2 ml/s
        feed(NotificationSource.DE1_SHOT_SETTINGS, byteArrayOf(0, 148.toByte(), 60, 80, 108, 60, 36, 92, 0))
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).connectSweep("{}", now()))
        settle()
        assertNull(vm.steamMilk.addPoint(CalibrationPoint(flowMlS = 1.2f, milkG = 142f, seconds = 34f, finishC = 60f, atMs = 7, source = CalibrationSource.Guided)))
        id = assertNotNull(VmHarness.guidedBrew(vm).docEdits.store("""{"v":1,"id":"recipe:example-drink","name":"Example drink","steps":[${steps.joinToString(",")}],"createdAt":1,"updatedAt":1}"""))
        VmHarness.idle()
        vm.pickRecipe(id)
        compose.setContent { CremaTheme { if (phone) PhoneBrewScreen(vm, onNav = {}, onConnect = {}) else BrewScreen(vm, onNav = {}, onConnect = {}) } }
        shown = true
        // The DE1's link, as its manager has it.
        val ble = MainViewModel::class.java.getDeclaredField("ble").apply { isAccessible = true }.get(vm)
        @Suppress("UNCHECKED_CAST")
        (De1BleManager::class.java.getDeclaredField("_state").apply { isAccessible = true }.get(ble) as MutableStateFlow<De1BleManager.State>)
            .value = De1BleManager.State.READY
        patch { it.copy(bleState = De1BleManager.State.READY) }
        compose.onNodeWithTag("recipe-main").assertTextContains("Start").performClick()
        VmHarness.idleUntil("running") { run.live }
        settle()
    }

    private fun there(tag: String) = compose.onAllNodesWithTag(tag).fetchSemanticsNodes().isNotEmpty()

    private fun seen(text: String) = assertTrue(
        compose.onAllNodes(hasText(text, substring = true, ignoreCase = true), useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty(), "shows \"$text\"",
    )

    private fun milkAndSteam(phone: Boolean) {
        brew(phone, STEAM)
        // Start only moved onto the step: the steam waits for its own press.
        assertEquals("s_steam001", run.view?.current)
        assertTrue(STEAM_STATE !in asked)
        val scale = VesselScale(vm, now())
        scale.hold(0.0)
        repeat(2) { scale.hold(JUG_G) }
        settle()
        seen("Add milk to the jug")
        seen("of 130 g milk")
        seen("Oat")
        compose.onNodeWithTag("recipe-act-skip").assertExists()
        repeat(2) { scale.hold(JUG_G + 128) }
        settle()
        seen("28\u00a0s  for 128 g milk")
        seen("Set on the DE1 from the milk weight.")
        // One milk everywhere: the row's is what was weighed too.
        val row = { compose.onAllNodes(hasText("128 g") and hasAnyAncestor(hasTestTag("recipe-run-step-current")), useUnmergedTree = true).fetchSemanticsNodes().size }
        assertEquals(1, row())
        assertEquals(28f, ui.steamMilk.view?.step?.time?.seconds)
        compose.onNodeWithText("Wand in the milk, then start steam").performScrollToIfPhone(phone).assertIsDisplayed()

        VmHarness.advance(8_000)
        compose.onNodeWithTag("recipe-main").assertTextContains("Start steam").performClick()
        repeat(3) { settle(); VmHarness.advance(500) }
        VmHarness.idleUntil("steam asked for") { STEAM_STATE in asked }
        assertEquals(1, asked.count { it == STEAM_STATE })
        de1(5, 7)
        assertTrue(!there("steam-run") && there("recipe-lead"), "one steam card")
        seen("of 28 s")
        seen("128 g milk")
        assertEquals(1, row(), "while it steams")
        compose.onNodeWithTag("recipe-sooner").assertExists()
        compose.onNodeWithTag("recipe-stop").assertTextContains("Stop")
        assertTrue(!there("recipe-act-skip"))
        VmHarness.advance(28_000)
        if (!phone) hotWaterStaysPut()
        de1(2, 0)
        VmHarness.idleUntil("the recipe ended") { run.finished != null }
        settle()
        topUpOnlyAtRest()
    }

    /** The wand puffs: -5 s, off, keeps its place, so a tap meant for it never lands on Hot water. */
    private fun hotWaterStaysPut() {
        val at = { tag: String -> compose.onNodeWithTag(tag).getUnclippedBoundsInRoot() }
        val tags = listOf("brew-water", "recipe-sooner", "recipe-stop")
        val before = tags.map(at)
        de1(5, 20)
        compose.onNodeWithTag("recipe-stop").assertTextContains("Purge")
        assertEquals(before, tags.map(at))
        compose.onNodeWithTag("recipe-sooner").assertIsNotEnabled()
    }

    private fun androidx.compose.ui.test.SemanticsNodeInteraction.performScrollToIfPhone(phone: Boolean) = if (phone) performScrollTo() else this

    /** Top up and its Start steam would end hot water or a shot: they show only at rest. */
    private fun topUpOnlyAtRest() {
        assertTrue(there("steam-after"), "after the steam")
        seen("Wipe the wand")
        de1(6, 5)
        assertTrue(!there("steam-after"), "during hot water")
        de1(2, 0)
        assertTrue(there("steam-after"), "after hot water")
        for (starting in listOf(true, false)) {
            patch { it.copy(shotStarting = starting, shotInProgress = !starting) }
            assertTrue(!there("steam-after"), "during a shot")
            patch { it.copy(shotStarting = false, shotInProgress = false) }
        }
        compose.onNode(hasText("Top up 5 s") and hasAnyAncestor(hasTestTag("steam-after"))).performScrollTo().performClick()
        settle()
        assertEquals(SteamTopUp.Set, ui.steamDone()?.topUp)
        seen("Set to 5 s")
        assertEquals(1, asked.count { it == STEAM_STATE }, "Top up only sets the time")
        // A press that lands after a flow began asks for nothing.
        de1(6, 5)
        vm.tapRecipeTopUpSteam()
        settle()
        assertEquals(1, asked.count { it == STEAM_STATE })
        de1(2, 0)
        // It took Top up's place: a press begun too soon starts nothing, however long it is held.
        VmHarness.advance(700)
        compose.onNode(hasText("Start steam") and hasAnyAncestor(hasTestTag("steam-after"))).performScrollTo().performTouchInput { down(center) }
        VmHarness.advance(400)
        compose.onNode(hasText("Start steam") and hasAnyAncestor(hasTestTag("steam-after"))).performTouchInput { up() }
        settle()
        assertEquals(1, asked.count { it == STEAM_STATE })
        VmHarness.advance(1_100)
        // Nor the second tap on a sheet's backdrop, over it.
        vm.pressGuard.uncovered()
        VmHarness.advance(270)
        compose.onNode(hasText("Start steam") and hasAnyAncestor(hasTestTag("steam-after"))).performScrollTo().performClick()
        settle()
        assertEquals(1, asked.count { it == STEAM_STATE })
        VmHarness.advance(1_100)
        compose.onNode(hasText("Start steam") and hasAnyAncestor(hasTestTag("steam-after"))).performScrollTo().performClick()
        VmHarness.idleUntil("steam asked for again") { asked.count { it == STEAM_STATE } == 2 }
        // The top up steams with no recipe under way: how it goes, and one Stop.
        de1(5, 7)
        assertTrue(there("recipe-run-done") && there("recipe-lead") && !there("steam-run"), "one steam card")
        seen("Steaming")
        compose.onNodeWithTag("recipe-stop").assertTextContains("Stop")
        // As does water from the group head, with what is known of it.
        de1(6, 5)
        assertTrue(there("recipe-lead"))
        seen("Hot water")
        de1(2, 0)
        assertTrue(!there("recipe-lead"))
    }

    @Test
    fun `on the tablet the milk sets the time, Start steam starts it and Top up follows`() = milkAndSteam(phone = false)

    @Test
    @Config(qualifiers = "w411dp-h891dp")
    fun `on the phone the milk sets the time, Start steam starts it and Top up follows`() = milkAndSteam(phone = true)

    @Test
    fun `the weight tile is the scale the jug is on`() {
        brew(phone = false, STEAM, SERVE)
        val jug = ui.containers.single().id
        fun onDose() = compose.onAllNodes(hasText("Dose", ignoreCase = true) and hasAnyAncestor(hasTestTag("weight-tile")), useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty()
        assertTrue(!onDose())
        // The step's milk is its target, in the row's own tile.
        compose.onNode(hasText("target 130.0 g") and hasAnyAncestor(hasTestTag("weight-tile")), useUnmergedTree = true).assertExists()
        patch { it.copy(scales = it.scales.copy(doseScale = it.doseScale.copy(link = ScaleBleManager.State.READY))) }
        assertTrue(onDose(), "the only scale")
        patch { it.copy(scales = it.scales.copy(cupScale = it.cupScale.copy(state = ScaleBleManager.State.READY))) }
        assertTrue(!onDose(), "no jug on either")
        val dose = LiveTelemetry().withVessel(ScaleRole.Dose, VesselView(jug, VesselSource.Recognised))
        assertTrue(ui.milkOnDose(dose, cup = null))
        val both = dose.withVessel(ScaleRole.Cup, VesselView(jug, VesselSource.Recognised))
        assertTrue(!ui.milkOnDose(both, cup = null), "the cup scale's wins")
        // The jug really on the dose scale, 96 g of milk in it: the milk, its target, and a tap that tares that scale.
        val scale = VesselScale(vm, now())
        assertNotNull(VmHarness.bridge(vm).connectDoseScale("BOOKOO_SC", emptyList()))
        scale.link(ScaleRole.Dose, ScaleBleManager.State.READY)
        scale.hold(0.0, ScaleRole.Dose)
        scale.hold(JUG_G, ScaleRole.Dose)
        scale.hold(JUG_G + 96, ScaleRole.Dose)
        settle()
        fun tileHas(text: String) = compose.onNode(hasText(text, substring = true) and hasAnyAncestor(hasTestTag("weight-tile")), useUnmergedTree = true).assertExists(text)
        assertTrue(onDose(), "the jug's scale")
        tileHas("96.0")
        tileHas("target 130.0 g")
        scale.tares.clear()
        compose.onNodeWithTag("weight-tile").performClick()
        settle()
        assertEquals(listOf(ScaleRole.Dose), scale.tares.toList())
        vm.recipeAct(RunActionKind.Skip)
        VmHarness.idleUntil("skipped") { run.view?.current == "s_serve001" }
        assertTrue(STEAM_STATE !in asked)
    }

    @Test
    fun `a steam only the group head stops leaves End, never a second Start steam`() {
        brew(phone = false, STEAM, SERVE)
        mmr(0x381C, 3)
        de1(5, 7)
        assertEquals(false, ui.steamRun()?.appStop)
        seen("Stop at the group head.")
        for (tag in listOf("recipe-main", "recipe-stop", "recipe-sooner")) assertTrue(!there(tag), tag)
        compose.onNodeWithTag("recipe-act-end").assertExists()
    }

    @Test
    fun `a press on one Steam step never starts the next one`() {
        brew(phone = false, STEAM, STEAM_2, SERVE)
        val start = { compose.onNodeWithTag("recipe-main").assertTextContains("Start steam") }
        val first = assertNotNull(run.view)
        val shown = first.press
        assertEquals("s_steam001", shown.stepId)
        // Held down while the card moves to the next step: the release is no press.
        start().performTouchInput { down(center) }
        val moved = first.steps.map { it.copy(status = if (it.id == "s_steam002") StepStatus.Current else StepStatus.Done) }
        patch { it.copy(recipeRun = it.recipeRun.copy(view = first.copy(current = "s_steam002", steps = moved))) }
        start().performTouchInput { up() }
        settle()
        assertTrue(ui.userMessages.isEmpty(), "nothing was sent: ${ui.userMessages}")
        vm.recipeAct(RunActionKind.Skip, "s_steam001")
        VmHarness.idleUntil("skipped") { run.view?.current == "s_steam002" && !run.busy }
        settle()
        // A press already handed on when the step changed.
        vm.recipeAct(RunActionKind.StartMachine, pressed = shown)
        VmHarness.idleUntil("refused") { ui.userMessages.any { "That has already moved on" in it } && !run.busy }
        settle()
        assertTrue(STEAM_STATE !in asked)
        assertEquals("s_steam002", run.view?.current)
        // The step's own press goes, once its time is on the DE1.
        repeat(3) { VmHarness.advance(1_000); settle() }
        tapBig()
        VmHarness.idleUntil("steam asked for") { STEAM_STATE in asked || ui.userMessages.size > 1 }
        assertTrue(STEAM_STATE in asked, "${ui.userMessages}")
    }

    @Test
    fun `Skip waits while a top up steams on the next step`() {
        brew(phone = false, STEAM, SERVE)
        de1(5, 7)
        VmHarness.advance(10_000)
        de1(2, 0)
        VmHarness.idleUntil("on to the next step") { run.view?.current == "s_serve001" }
        settle()
        compose.onNodeWithTag("recipe-act-skip").assertIsEnabled()
        de1(5, 7)
        assertTrue(!there("recipe-act-skip"), "Stop is what there is to do")
        de1(2, 0)
        compose.onNodeWithTag("recipe-act-skip").assertIsEnabled()
    }

    private fun stored(): String {
        val history = VmHarness.library(vm).historyStoreForTest
        val auth = HistoryStore::class.java.getDeclaredField("auth").apply { isAccessible = true }.get(history) as HistoryAuthority
        VmHarness.idleUntil("written") { VmHarness.library(vm).recipeInputSettled }
        return auth.db.now { it.recipeCaptureCheckpoint() }
    }

    /** What a restart would find of the first step's set and weighed milk. */
    private fun storedSteam(): JsonObject = coreJson.parseToJsonElement(coreJson.parseToJsonElement(stored()).jsonObject.getValue("sessionJson").jsonPrimitive.content).jsonObject.getValue("run").jsonObject
        .getValue("run").jsonObject.getValue("steps").jsonArray[0].jsonObject.getValue("steamInput").jsonObject

    /** The Steam card (#1207) sets this cup, never the own steam time; what the core then changes by itself is stored and shown. */
    private fun setsThisCup(phone: Boolean) {
        brew(phone, STEAM, SERVE)
        val ownS = ui.qcSteamTimeS
        val written = VmHarness.ownState(vm).qcSteamTimeS
        assertEquals(ownS, written)
        compose.onNodeWithContentDescription(if (phone) "sliders-horizontal" else "Quick Controls").performClick()
        compose.waitForIdle()
        val step = { assertNotNull(ui.steamMilk.view?.step) }
        fun tapOn(text: String) {
            // The Steam card's comes before Flush's on a tablet, after it on a phone.
            compose.onAllNodesWithText(text)[if (phone && text == "TIME") 1 else 0].run { if (phone) performScrollTo(); performClick() }
            VmHarness.idleUntil("taken") { !run.busy }
            settle()
        }
        fun line(text: String) = compose.onNodeWithTag("cup-steam-line", useUnmergedTree = true).run {
            if (phone) performScrollTo()
            compose.onNodeWithText(text, useUnmergedTree = true).assertIsDisplayed()
        }
        line("Example drink’s 130 g milk · 28 s")
        tapOn("250")
        assertEquals(250f, step().setMilkG)
        line("250 g milk for this cup · Example drink’s 130 g milk")
        assertEquals(250.0, storedSteam().milkSet(), "the tap is stored")

        // From here only scale readings arrive.
        val scale = VesselScale(vm, now())
        scale.hold(0.0)
        repeat(2) { scale.hold(JUG_G) }
        settle()
        seen("of 250 g milk")
        repeat(2) { scale.hold(JUG_G + 128) }
        settle()
        seen("for 128 g milk")
        val weigh = storedSteam().getValue("weigh").jsonObject
        assertEquals(128.0, weigh.getValue("milkG").jsonPrimitive.double, 0.5, "the weigh is stored with no tap")
        line("250 g milk for this cup · Example drink’s 130 g milk")

        tapOn("TIME")
        tapOn("15")
        assertEquals(15f, step().setS)
        seen("15\u00a0s  the time set for this cup")
        compose.onNodeWithContentDescription("Back to Example drink’s 130 g milk").performClick()
        VmHarness.idleUntil("back") { !run.busy && step().setS == null }
        settle()
        line("128 g milk · 28 s")

        // Reset takes it off too.
        tapOn("15")
        tapOn("Reset")
        assertNull(step().setS)

        // On to the next step: the card is the person's own time again.
        tapOn("15")
        vm.recipeAct(RunActionKind.Skip)
        VmHarness.idleUntil("skipped") { run.view?.current == "s_serve001" && !run.busy }
        settle()
        assertTrue(!there("cup-steam-line"), "no steam step to come")
        assertEquals(ownS, ui.qcSteamTimeS, "the own steam time is never written")
        assertTrue(STEAM_STATE !in asked)
    }

    private fun JsonObject.milkSet(): Double? = getValue("set").jsonObject["cup"]?.jsonObject?.get("milkG")?.jsonPrimitive?.double

    @Test
    fun `the tablet's Steam card sets this cup, and the weigh after it is stored`() = setsThisCup(phone = false)

    @Test
    @Config(qualifiers = "w411dp-h891dp")
    fun `the phone's Steam card sets this cup, and the weigh after it is stored`() = setsThisCup(phone = true)

    private companion object {
        const val JUG_G = 226.0
        const val STEAM_STATE = 5
        const val STEAM = """{"id":"s_steam001","kind":"steam","milkG":130,"milk":"oat"}"""
        const val STEAM_2 = """{"id":"s_steam002","kind":"steam","milkG":130,"milk":"oat"}"""
        const val SERVE = """{"id":"s_serve001","kind":"instruction","label":"Serve","body":"Serve"}"""
    }
}
