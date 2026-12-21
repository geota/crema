package coffee.crema.ui

import android.app.Application
import android.os.SystemClock
import androidx.lifecycle.ViewModelStore
import androidx.lifecycle.viewModelScope
import coffee.crema.core.BrewMode
import coffee.crema.core.DeviceRole
import coffee.crema.core.NotificationSource
import coffee.crema.core.RunActionKind
import coffee.crema.core.RunPhase
import coffee.crema.core.ShotDisposition
import coffee.crema.core.StepGroup
import coffee.crema.history.HistoryStore
import coffee.crema.history.RecipeCaptureJournal
import coffee.crema.history.Stage2Rule
import coffee.crema.persist.SafeFile
import kotlinx.coroutines.async
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonNull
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
import java.io.File
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * The recipe runner on the stage-2 boot (R12) through the actual ViewModel,
 * its route and the host-built core: the boot selector, arming a built-in
 * from the doc-JSON seam, the action routing, the holds, the cup-scale seam,
 * the detach offer, and the resume hook. Synthetic native notifications
 * only; no device.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class RecipeRunVmTest {
    @get:Rule val stage2 = Stage2Rule(enabled = true)
    private val viewModels = ViewModelStore()

    /** The DE1's requested state for hot water (`MachineState::HotWater`). */
    private val HOT_WATER = 6
    private var reopened: ViewModelStore? = null

    @Before fun open() = SafeFile.openAllForTest()

    @After fun close() {
        AppBoot.enabledForTest = null
        VmHarness.end(viewModels)
        reopened?.let(VmHarness::end)
    }

    private fun run(vm: MainViewModel) = VmHarness.ownState(vm).recipeRun

    /** A session on [boot] (null: the selector's own choice), its boot settled. */
    private fun session(boot: AppBootKind? = AppBootKind.Recipes, store: ViewModelStore = viewModels): MainViewModel {
        VmHarness.boot = boot
        val vm = VmHarness.build(store)
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.idleUntil("the boot") {
            val r = run(vm)
            r.boot == AppBootKind.Facade || r.stopped || VmHarness.library(vm).recipeRouteReadyNow
        }
        VmHarness.bridge(vm).onNotification(NotificationSource.DE1_STATE, byteArrayOf(2, 0), 0uL)
        return vm
    }

    private fun builtinId(vm: MainViewModel): String =
        VmHarness.ownState(vm).builtinRecipes.first { r -> (r.steps?.size ?: 0) >= 2 }.id

    private fun arm(vm: MainViewModel, id: String = builtinId(vm)): Boolean =
        VmHarness.onMain("arm $id") { vm.recipeRun.arm(id) }

    private fun act(vm: MainViewModel, kind: RunActionKind): Boolean =
        VmHarness.onMain("act $kind") { vm.recipeRun.act(kind) }

    // ── The boot selector ────────────────────────────────────────────────

    @Test fun `the stage-2 authority boots the recipe runner and opens the route`() {
        // The build's own switch: on by default.
        val vm = session(boot = null)
        assertEquals(AppBootKind.Recipes, run(vm).boot)
        assertTrue(VmHarness.library(vm).recipeRouteReadyNow)
        assertFalse(run(vm).stopped)
        assertNull(run(vm).view, "no run until one is armed")
    }

    @Test fun `with the build switch off, the stage-2 authority still boots the facade`() {
        AppBoot.enabledForTest = false
        val vm = session(boot = null)
        assertEquals(AppBootKind.Facade, run(vm).boot)
        assertFalse(VmHarness.library(vm).recipeRouteReadyNow)
    }

    @Test fun `without the stage-2 authority the facade boots and the route stays closed`() {
        AppBoot.enabledForTest = true
        HistoryStore.stage2Enabled = false
        val vm = session(boot = null)
        assertEquals(AppBootKind.Facade, run(vm).boot)
        assertFalse(VmHarness.library(vm).recipeRouteReadyNow)
        // The facade's guided brew runs as before.
        val recipe = VmHarness.ownState(vm).builtinRecipes.first()
        vm.brewSessionArm(recipe, startOnPour = false)
        VmHarness.idleUntil("the facade armed") { VmHarness.ownState(vm).guidedBrew.phase == "armed" }
    }

    @Test fun `the selector keeps a remote or a replay on the facade`() {
        assertEquals(AppBootKind.Recipes, AppBoot.choose(supportsRuns = true, remote = false, replay = false, enabled = true))
        assertEquals(AppBootKind.Facade, AppBoot.choose(supportsRuns = false, remote = false, replay = false, enabled = true))
        assertEquals(AppBootKind.Facade, AppBoot.choose(supportsRuns = true, remote = true, replay = false, enabled = true))
        assertEquals(AppBootKind.Facade, AppBoot.choose(supportsRuns = true, remote = false, replay = true, enabled = true))
        // On by default (-PrecipeBoot=0 builds it off); off: the facade.
        assertEquals(true, coffee.crema.BuildConfig.RECIPE_BOOT)
        assertEquals(AppBootKind.Facade, AppBoot.choose(supportsRuns = true, remote = false, replay = false, enabled = false))
    }

    @Test fun `a failed recipe boot stops the runner and never falls back to the facade`() {
        // A journal the route can't recover: the route's open fails.
        File(VmHarness.app().filesDir, RecipeCaptureJournal.FILE_NAME).writeText("{not a journal")
        val vm = session(boot = AppBootKind.Recipes)
        assertEquals(AppBootKind.Recipes, run(vm).boot, "the boot stays the recipe boot")
        assertTrue(run(vm).stopped)
        assertFalse(VmHarness.library(vm).recipeRouteReadyNow)
        // No facade brew either.
        vm.brewSessionArm(VmHarness.ownState(vm).builtinRecipes.first(), startOnPour = false)
        VmHarness.idle()
        assertEquals("idle", VmHarness.ownState(vm).guidedBrew.phase)
        assertFalse(arm(vm), "and no recipe input")
        assertNull(run(vm).view)
    }

    // ── Arming and the action routing ────────────────────────────────────

    @Test fun `a built-in arms, starts, steps, goes back and ends`() {
        val vm = session()
        val id = builtinId(vm)
        assertTrue(arm(vm, id))
        val armed = assertNotNull(run(vm).view)
        assertEquals(RunPhase.Armed, armed.phase)
        assertEquals(id, armed.recipeId)
        assertNotNull(armed.runId)
        assertTrue(armed.steps.all { it.group == StepGroup.Hand })

        assertTrue(act(vm, RunActionKind.Start))
        assertEquals(RunPhase.Running, run(vm).view?.phase)
        val first = assertNotNull(run(vm).view?.current)
        assertEquals(armed.steps[0].id, first)

        assertTrue(act(vm, RunActionKind.Next))
        val second = assertNotNull(run(vm).view?.current)
        assertEquals(armed.steps[1].id, second)
        assertTrue(assertNotNull(run(vm).current).actions.back, "the core offers Back on the second step")

        // Back goes to the runner's entry: the first step again.
        assertTrue(act(vm, RunActionKind.Back))
        assertEquals(first, run(vm).view?.current)

        assertTrue(act(vm, RunActionKind.Pause))
        assertEquals(RunPhase.Paused, run(vm).view?.phase)
        assertTrue(act(vm, RunActionKind.Resume))
        assertEquals(RunPhase.Running, run(vm).view?.phase)

        assertTrue(act(vm, RunActionKind.End))
        val ended = run(vm).view
        assertTrue(ended == null || !runLive(ended), "ended: ${ended?.phase}")
        assertFalse(run(vm).stopped)
        assertTrue(VmHarness.library(vm).recipeInputSettled)
    }

    @Test fun `the ready card lists the recipe's steps before the arm, and the armed run's after`() {
        val vm = session()
        val id = builtinId(vm)
        val before = coffee.crema.ui.brewlog.readySteps(run(vm), id) { vm.recipePreviewSteps(id) }
        assertTrue(before.size >= 2, "the recipe's own steps, from the core")
        assertNull(coffee.crema.ui.brewlog.readyNote(run(vm), id), "nothing armed: no start line")
        assertTrue(arm(vm, id))
        val armed = coffee.crema.ui.brewlog.readySteps(run(vm), id) { error("armed: the run's steps") }
        assertEquals(before.map { it.label }, armed.map { it.label })
        assertNotNull(coffee.crema.ui.brewlog.readyNote(run(vm), id), "armed: how it starts")
    }

    @Test fun `one Start arms the recipe and starts it, and the foot keeps one label`() {
        val vm = session()
        val id = builtinId(vm)
        assertEquals(coffee.crema.ui.brewlog.RunFoot.Arm, coffee.crema.ui.brewlog.runFoot(run(vm), id))
        assertTrue(VmHarness.onMain("start $id") { vm.recipeRun.armAndStart(id) })
        assertEquals(RunPhase.Running, run(vm).view?.phase, "running after one tap")
        assertFalse(run(vm).stopped)
    }

    @Test fun `a finished run's Done card stays in place of the runner until it is closed`() {
        val vm = session()
        val id = builtinId(vm)
        assertTrue(VmHarness.onMain("start") { vm.recipeRun.armAndStart(id) })
        var guard = 0
        while (run(vm).live && guard++ < 20) {
            val kind = if (run(vm).current?.actions?.next == true) RunActionKind.Next else RunActionKind.MarkDone
            assertTrue(act(vm, kind), "on through the steps")
        }
        val finished = assertNotNull(run(vm).finished, "Done in place of the runner")
        assertNotNull(finished.totalMs, "the total time the run took")
        assertEquals(run(vm).view?.done?.runId, finished.card.runId)
        assertEquals(coffee.crema.ui.brewlog.RunFoot.Start, coffee.crema.ui.brewlog.runFoot(run(vm), id), "the next cup is one Start away")
        VmHarness.idleUntil("the run's row") { vm.recipeRunRow(finished.card.runId) != null }
        VmHarness.onMain("close") { vm.dismissRecipeDone(); true }
        assertNull(run(vm).finished)
        // The core keeps its card until it fades: a later view must not bring a closed one back.
        val view = run(vm).view
        assertNotNull(finishedAfter(null, null, view, System.currentTimeMillis()), "an unclosed card would show")
        assertNull(finishedAfter(null, null, view, System.currentTimeMillis(), closed = finished.card.runId), "a closed card doesn't come back")
    }

    @Test fun `an action the step doesn't take is refused without stopping the route`() {
        val vm = session()
        assertTrue(arm(vm))
        // Armed: nothing to pause, no step to go back to.
        assertFalse(act(vm, RunActionKind.Pause))
        assertFalse(act(vm, RunActionKind.Back))
        assertFalse(run(vm).stopped)
        assertTrue(act(vm, RunActionKind.Start))
        assertEquals(RunPhase.Running, run(vm).view?.phase)
    }

    @Test fun `while the DE1 steams, the arm, a hand action and a reading are refused by the core, a message only`() {
        val vm = session()
        fun state(state: Byte, sub: Byte) =
            VmHarness.bridge(vm).onNotification(NotificationSource.DE1_STATE, byteArrayOf(state, sub), SystemClock.elapsedRealtime().toULong())
        fun steamRefusals() = vm.ui.value.userMessages.count { "Finish steaming first" in it }
        // #1064: no shell check; the core refuses, and the route goes on.
        state(5, 5)
        assertFalse(arm(vm), "the arm is refused")
        VmHarness.idleUntil("the arm's refusal") { steamRefusals() == 1 }
        assertFalse(run(vm).stopped, "a refused arm doesn't stop the route")
        assertNull(run(vm).view?.runId, "nothing armed")

        state(2, 0)
        assertTrue(arm(vm))
        state(5, 5)
        // A pour while steaming isn't fed: the run stays armed.
        for (g in listOf(0f, 5f, 5f)) {
            vm.recipeRun.onReading(DeviceRole.CupScale, g, null)
            VmHarness.advance(RecipeRunController.FEED_INTERVAL_MS + 50)
        }
        VmHarness.idleUntil("settled") { VmHarness.library(vm).recipeInputSettled }
        assertEquals(RunPhase.Armed, run(vm).view?.phase, "a reading while steaming changes nothing")
        assertFalse(run(vm).stopped, "a refused reading doesn't stop the route")

        state(2, 0)
        assertTrue(act(vm, RunActionKind.Start))
        val first = assertNotNull(run(vm).view?.current)
        state(5, 5)
        assertFalse(act(vm, RunActionKind.Next), "Next is refused")
        VmHarness.idleUntil("the hand action's refusal") { steamRefusals() == 2 }
        assertFalse(run(vm).stopped, "a refused hand action doesn't stop the route")
        assertEquals(first, run(vm).view?.current)

        state(2, 0)
        assertTrue(act(vm, RunActionKind.Next), "Next once the steam is done")
        assertNotEquals(first, run(vm).view?.current)

        // Back is the runner's own action: refused the same way (#1187).
        state(5, 5)
        assertFalse(act(vm, RunActionKind.Back), "Back is refused")
        VmHarness.idleUntil("Back's refusal") { steamRefusals() == 3 }
        assertFalse(run(vm).stopped, "a refused Back doesn't stop the route")
        assertNotEquals(first, run(vm).view?.current)
        state(2, 0)
        assertTrue(act(vm, RunActionKind.Back), "Back once the steam is done")
        assertEquals(first, run(vm).view?.current)
    }

    // ── Holds ────────────────────────────────────────────────────────────

    @Test fun `a running recipe locks the picks and holds the screen, saver, flash and keep-alive, an armed one only the screen`() {
        val vm = session()
        assertFalse(VmHarness.ownState(vm).guidedBrewHolds())
        assertEquals(false to null, vm.brewKeepAliveForTest)
        assertTrue(arm(vm))
        VmHarness.idle()
        val armed = VmHarness.ownState(vm)
        assertFalse(armed.guidedBrewHolds(), "an armed run doesn't lock the picks")
        assertNull(armed.brewPickLock(), "no pick lock while armed")
        assertTrue(armed.runHoldsScreen(), "the armed start-on-pour's timed hold")
        assertTrue(armed.screenHoldInput(firmwareFlashing = false).runHoldsScreen)
        assertFalse(armed.runHoldsSaver())
        assertFalse(armed.runBlocksFlash())
        assertFalse(vm.brewKeepAliveForTest.first)

        assertTrue(act(vm, RunActionKind.Start))
        VmHarness.idle()
        val live = VmHarness.ownState(vm)
        assertTrue(live.guidedBrewHolds())
        assertNotNull(live.brewPickLock())
        assertTrue(live.runHoldsScreen())
        assertTrue(live.runHoldsSaver())
        assertTrue(live.runBlocksFlash())
        val (keep, until) = vm.brewKeepAliveForTest
        assertTrue(keep, "RunHolds.keep_alive holds the leg")
        val lockUntil = assertNotNull(until, "with a timed wake lock")
        assertTrue(lockUntil > SystemClock.elapsedRealtime())
        assertTrue(lockUntil <= SystemClock.elapsedRealtime() + RecipeRunController.RUN_LOCK_MS + 60_000, "bounded")

        assertTrue(act(vm, RunActionKind.End))
        VmHarness.idle()
        val after = VmHarness.ownState(vm)
        assertFalse(after.guidedBrewHolds())
        assertFalse(after.runHoldsSaver())
        assertFalse(after.runBlocksFlash())
        assertEquals(false to null, vm.brewKeepAliveForTest)
    }

    // ── The scale a run weighs on (#877) ─────────────────────────────────

    /** Two pours and a drawdown, weighed on the dose scale. */
    private fun doseRecipe(vm: MainViewModel): String {
        fun pour(id: String, g: Int) = """{"id":"$id","kind":"pour","target":{"mode":"total","g":$g}}"""
        val doc = """{"v":1,"id":"recipe:example-dose","name":"Example pour-over","weighOn":"doseScale",""" +
            """"steps":[${pour("s_pour0001", 50)},${pour("s_pour0002", 150)},{"id":"s_draw0001","kind":"wait","durationS":30}],"createdAt":1,"updatedAt":1}"""
        val id = assertNotNull(VmHarness.guidedBrew(vm).docEdits.store(doc))
        VmHarness.idle()
        return id
    }

    private fun feed(vm: MainViewModel, role: DeviceRole, g: Float, flow: Float? = null) {
        vm.recipeRun.onReading(role, g, flow)
        VmHarness.advance(RecipeRunController.FEED_INTERVAL_MS + 50)
        VmHarness.idleUntil("fed") { VmHarness.library(vm).recipeInputSettled }
    }

    @Test fun `the pour on the brew scale starts an armed run, the dose scale's doesn't`() {
        val vm = session()
        assertTrue(arm(vm))
        for (g in listOf(0f, 5f, 5f, 5f)) feed(vm, DeviceRole.DoseScale, g)
        assertEquals(RunPhase.Armed, run(vm).view?.phase, "the dose scale isn't the one the recipe weighs on")
        for (g in listOf(0f, 5f, 5f)) feed(vm, DeviceRole.CupScale, g)
        VmHarness.idleUntil("started on the pour") { run(vm).view?.phase == RunPhase.Running }
        assertFalse(run(vm).stopped)
    }

    @Test fun `a recipe on the dose scale starts only on Start, and its steps end on that scale`() {
        val vm = session()
        val id = doseRecipe(vm)
        assertEquals(DeviceRole.DoseScale, vm.recipeWeighsOn(id))
        assertEquals(DeviceRole.CupScale, vm.recipeWeighsOn(builtinId(vm)))
        assertTrue(arm(vm, id))
        // Beans on the dose scale, a pour on either: still armed.
        for (g in listOf(0f, 15f, 15f, 15f, 60f)) feed(vm, DeviceRole.DoseScale, g)
        for (g in listOf(0f, 60f, 60f)) feed(vm, DeviceRole.CupScale, g)
        assertEquals(RunPhase.Armed, run(vm).view?.phase)
        assertEquals("Tap Start when you pour", coffee.crema.ui.brewlog.readyNote(run(vm), id, onDose = true))

        assertTrue(act(vm, RunActionKind.Start))
        assertEquals(DeviceRole.DoseScale, run(vm).view?.weighsOn)
        // The brew scale's weight ends nothing.
        for (g in listOf(0f, 60f, 200f)) feed(vm, DeviceRole.CupScale, g)
        assertEquals("s_pour0001", run(vm).view?.current)
        for (g in listOf(0f, 30f, 51f)) feed(vm, DeviceRole.DoseScale, g, 5f)
        VmHarness.idleUntil("the first pour ended") { run(vm).view?.current == "s_pour0002" }
        assertFalse(run(vm).stopped)
    }

    @Test fun `the arm reports the recipe's scale when it is connected`() {
        val vm = session()
        val s = VmHarness.ownState(vm)
        val arm = vm.recipeRun.armJson(s, startOnPour = true, weighsOn = DeviceRole.DoseScale)
        assertEquals(true, arm["startOnPour"]?.jsonPrimitive?.content?.toBoolean())
        assertEquals(0, arm["cup"]!!.jsonObject["scales"]!!.jsonArray.size, "no scale connected")
        for (role in listOf(DeviceRole.CupScale, DeviceRole.DoseScale)) {
            assertEquals(listOf(role), RecipeScale.armScales(role) { true })
            assertEquals(emptyList(), RecipeScale.armScales(role) { it != role })
        }
    }

    // ── A machine step: Start and Detach ─────────────────────────────────

    private val shotStep =
        """{"id":"s_shot0000","kind":"shot","profile":{"type":"profile","id":"profile:example","name":"Example"},"doseG":18,"yieldTarget":{"mode":"grams","value":36}}"""

    /** Two shots: the run is still open after the first, where the core takes a detach. */
    private val shotDoc =
        """{"v":1,"id":"recipe:example-shot","name":"Example shot","steps":[$shotStep,${shotStep.replace("s_shot0000", "s_shot0001")}],"createdAt":1,"updatedAt":1}"""

    private fun captureOf(raw: String): UInt? = Json.parseToJsonElement(raw).jsonObject.getValue("events").jsonArray
        .single { it.jsonObject.getValue("type").jsonPrimitive.content == "ShotCompleted" }
        .jsonObject.getValue("content").jsonObject["recipe_capture"]
        ?.takeUnless { it == JsonNull }?.jsonPrimitive?.content?.toUInt()

    @Test fun `Pause, Resume and End on a machine step are the runner's`() {
        val vm = session()
        val doc = """{"v":1,"id":"recipe:example-wait-shot","name":"Example","steps":[""" +
            """{"id":"s_wait0000","kind":"wait","durationS":30,"advance":"manual"},$shotStep],"createdAt":1,"updatedAt":1}"""
        vm.recipeRun.recipeDocJson = { id -> doc.takeIf { id == "recipe:example-wait-shot" } }
        assertTrue(arm(vm, "recipe:example-wait-shot"))
        assertTrue(act(vm, RunActionKind.Start), "started on the wait")
        assertTrue(act(vm, RunActionKind.Next), "on to the shot")
        assertEquals(StepGroup.Machine, run(vm).view?.activeStep()?.group)
        // #839 rule E: these go to the runner, not to the hand input (which
        // would refuse them and stop the route).
        assertTrue(act(vm, RunActionKind.Pause), "paused on a machine step")
        assertEquals(RunPhase.Paused, run(vm).view?.phase)
        assertTrue(act(vm, RunActionKind.Resume), "resumed on a machine step")
        assertEquals(RunPhase.Running, run(vm).view?.phase)
        assertTrue(act(vm, RunActionKind.End), "ended on a machine step")
        assertFalse(run(vm).stopped)
        assertTrue(run(vm).view?.runId == null || run(vm).view?.phase == RunPhase.Ended, "the run ended")
    }

    /** #1187: the core keeps an ended run, and the next cup checkpoint names
     * it. The store refused that, and every later capture waited behind it. */
    @Test fun `a checkpoint after a recipe was ended early lands, and the next arm too`() {
        val vm = session()
        val doc = """{"v":1,"id":"recipe:example-ended","name":"Example","steps":[""" +
            """{"id":"s_wait0000","kind":"wait","durationS":30,"advance":"manual"},$shotStep],"createdAt":1,"updatedAt":1}"""
        vm.recipeRun.recipeDocJson = { id -> doc.takeIf { id == "recipe:example-ended" } }
        assertTrue(arm(vm, "recipe:example-ended"))
        assertTrue(act(vm, RunActionKind.Start))
        assertTrue(act(vm, RunActionKind.Next), "on to the shot")
        assertTrue(act(vm, RunActionKind.End), "ended before any shot")
        val controller = VmHarness.library(vm)
        VmHarness.onMain("the cup's checkpoint") { controller.recipeCheckpoint(60_000, System.currentTimeMillis()) }
        assertFalse(controller.recipeLibraryBlockedForTest)
        assertFalse(run(vm).stopped)
        assertTrue(arm(vm, "recipe:example-ended"), "the next arm lands")
    }

    @Test fun `a hand step that closes a recipe with a skipped shot sends the group's evidence`() {
        val vm = session()
        val wait = { id: String -> """{"id":"$id","kind":"wait","durationS":30,"advance":"manual"}""" }
        val doc = """{"v":1,"id":"recipe:example-close","name":"Example","steps":[""" +
            """${wait("s_wait0000")},$shotStep,${wait("s_wait0001")}],"createdAt":1,"updatedAt":1}"""
        vm.recipeRun.recipeDocJson = { id -> doc.takeIf { id == "recipe:example-close" } }
        assertTrue(arm(vm, "recipe:example-close"))
        assertTrue(act(vm, RunActionKind.Start))
        assertTrue(act(vm, RunActionKind.Next), "on to the shot")
        assertTrue(act(vm, RunActionKind.Skip), "the shot skipped")
        assertEquals(StepGroup.Hand, run(vm).view?.activeStep()?.group)
        // The close needs the cut's linked-group evidence: the core refuses
        // without it, and the same input goes again with it.
        assertTrue(act(vm, RunActionKind.Next), "the last step closes the run")
        assertFalse(run(vm).stopped, "a refusal for evidence doesn't stop the route")
        assertTrue(run(vm).view?.runId == null || run(vm).view?.phase != RunPhase.Running, "the run closed")
    }

    /** [shotDoc] stored in the library as it is (an import), on a profile the library holds: its id. */
    private fun storeShotRecipe(vm: MainViewModel): String {
        val held = VmHarness.ownState(vm).profiles.first().id
        val id = assertNotNull(VmHarness.guidedBrew(vm).docEdits.store(shotDoc.replace("profile:example", held)))
        VmHarness.idle()
        assertEquals(listOf(id), VmHarness.ownState(vm).brewLibrary.docRecipes.map { it.id }, "a recipe only the runner brews")
        return id
    }

    @Test fun `a stored machine recipe is picked on Brew, and one Start runs its shot on the machine`() {
        val vm = session()
        val id = storeShotRecipe(vm)
        vm.pickRecipe(id)
        VmHarness.idle()
        val picked = VmHarness.ownState(vm)
        assertEquals(id, picked.activeRecipeId)
        assertEquals(BrewMode.Manual, picked.brewView().mode)
        assertNull(picked.manualRecipe(), "no guided-brew recipe for it")
        assertEquals(id, picked.selectedDocRecipe()?.id)
        assertEquals(id, picked.runnerRecipe()?.id)
        // Brew's one Start (#1060): it arms by id, and Start on its first
        // step goes to the machine.
        vm.recipeStart(id)
        VmHarness.idleUntil("the core's shot start ran") { vm.live.value.eventLog.any { "weight stop is off for this shot" in it } }
        assertEquals(id, run(vm).view?.recipeId)
        assertFalse(run(vm).stopped)
    }

    @Test fun `on the facade a stored machine recipe isn't picked`() {
        val vm = session(boot = AppBootKind.Facade)
        val id = storeShotRecipe(vm)
        vm.pickRecipe(id)
        VmHarness.idle()
        val state = VmHarness.ownState(vm)
        assertNotEquals(id, state.activeRecipeId)
        assertEquals(BrewMode.Espresso, state.brewView().mode)
        assertNull(state.runnerRecipe())
    }

    @Test fun `Start on a machine step while steaming is refused by the core, a message only`() {
        val vm = session()
        val held = VmHarness.ownState(vm).profiles.first().id
        vm.recipeRun.recipeDocJson = { id -> shotDoc.replace("profile:example", held).takeIf { id == "recipe:example-shot" } }
        assertTrue(arm(vm, "recipe:example-shot"))
        // The DE1 steams (state 5, pouring): the shell doesn't check, the core does.
        VmHarness.bridge(vm).onNotification(NotificationSource.DE1_STATE, byteArrayOf(5, 5), SystemClock.elapsedRealtime().toULong())
        assertFalse(act(vm, RunActionKind.Start), "refused")
        VmHarness.idleUntil("the core's refusal") { vm.ui.value.userMessages.any { "Finish steaming first" in it } }
        assertFalse(run(vm).stopped, "a refusal doesn't stop the route")
        assertEquals(RunPhase.Armed, run(vm).view?.phase)
    }

    /** #856: the steam waits for its own Start steam, with the wand in the milk. */
    @Test fun `Start on a recipe that begins with Steam moves onto it without asking for steam`() {
        val vm = session()
        val steam = """{"id":"s_steam000","kind":"steam","milkG":130}"""
        vm.recipeRun.recipeDocJson = { id -> """{"v":1,"id":"$id","name":"Example milk","steps":[$steam],"createdAt":1,"updatedAt":1}""" }
        assertTrue(arm(vm, "recipe:example-milk"))
        fun foot() = coffee.crema.ui.brewlog.runFoot(run(vm), "recipe:example-milk")
        assertEquals(coffee.crema.ui.brewlog.RunFoot.Start, foot())
        assertTrue(act(vm, RunActionKind.Start))
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
        assertTrue(run(vm).live)
        assertEquals("s_steam000", run(vm).view?.current)
        assertEquals(coffee.crema.ui.brewlog.RunFoot.StartSteam, foot())
        assertFalse(VmHarness.ownState(vm).flowStarting, "no steam was asked for")
    }

    /** #1249 review 8: an armed recipe whose first step doesn't run here (a
     *  kind from a newer Crema) offers its Hot water step's Start exactly as
     *  one that begins with it: the same foot, label and press, one tap. The
     *  core's request is `a_first_step_that_doesnt_run_here_starts_the_next_ones_water_in_one_tap`. */
    @Test fun `a recipe whose first step doesn't run here offers its Hot water as one that begins with it`() {
        val water = """{"id":"s_water001","kind":"water","amount":{"mode":"grams","value":120}}"""
        val newer = """{"id":"s_newer001","kind":"exampleFutureKind"}"""
        for ((id, steps) in listOf("recipe:example-water" to water, "recipe:example-newer" to "$newer,$water")) {
            val store = ViewModelStore()
            val vm = session(store = store)
            vm.recipeRun.recipeDocJson = { asked -> """{"v":1,"id":"$asked","name":"Example water","steps":[$steps],"createdAt":1,"updatedAt":1}""".takeIf { asked == id } }
            assertTrue(arm(vm, id), id)
            val view = assertNotNull(run(vm).view, id)
            assertEquals("s_water001", view.current, "$id: the first step that runs")
            // RecipeRunnerControls: StartMachine reads "Start" and sends StartMachine on the press.
            assertEquals(coffee.crema.ui.brewlog.RunFoot.StartMachine, coffee.crema.ui.brewlog.runFoot(run(vm), id), "$id: one tap starts the machine")
            assertEquals("s_water001", view.press.stepId, "$id: the press names the water step")
            assertTrue(act(vm, RunActionKind.StartMachine), "$id: the core takes it")
            VmHarness.end(store)
        }
    }

    // ── Start waits for no save (X62) ─────────────────────────────────────

    /** A session armed on a water recipe on a DE1 that starts from the app,
     *  its requested states recorded in [asked]. */
    private fun armedOnWater(asked: MutableList<Int>, prep: Boolean = false): MainViewModel {
        val vm = session()
        VmHarness.appStart(vm)
        val write: suspend (coffee.crema.core.WriteTarget, ByteArray, Boolean, () -> UInt?, (() -> Boolean)?, coffee.crema.ble.SettingWriteOrder.Place?) -> Boolean =
            { target, data, _, _, _, _ ->
                if (target == coffee.crema.core.WriteTarget.De1RequestedState) synchronized(asked) { asked += data[0].toInt() }
                true
            }
        CoreLane::class.java.getDeclaredField("writeDe1").apply { isAccessible = true }.set(VmHarness.coreLane(vm), write)
        val water = """{"id":"s_water001","kind":"water","amount":{"mode":"grams","value":120}}"""
        val steps = if (prep) """{"id":"s_setup001","kind":"instruction","body":"Prepare the cup"},$water""" else water
        vm.recipeRun.recipeDocJson = { id -> """{"v":1,"id":"$id","name":"Example water","steps":[$steps],"createdAt":1,"updatedAt":1}""".takeIf { id == "recipe:example-water" } }
        assertTrue(arm(vm, "recipe:example-water"))
        return vm
    }

    /** Started, and moved onto the water step: the run is live, nothing poured. */
    private fun onWaterStep(asked: MutableList<Int>): MainViewModel {
        val vm = armedOnWater(asked, prep = true)
        assertTrue(act(vm, RunActionKind.Start))
        assertTrue(act(vm, RunActionKind.Next))
        VmHarness.idleUntil("on the water step") { run(vm).view?.current == "s_water001" && run(vm).view?.phase == RunPhase.Running }
        return vm
    }

    /** With the store held, as a save holding it would. */
    private fun <T> storeHeld(block: () -> T): T {
        assertTrue(coffee.crema.persist.StoreLock.mutex.tryLock(), "the store is free to hold")
        try {
            return block()
        } finally {
            coffee.crema.persist.StoreLock.mutex.unlock()
        }
    }

    /** X62: Start reaches the DE1 while a save holds the store; End still
     *  waits for the store, and goes once it is free. */
    @Test fun `Start goes to the machine while a save holds the store, and End waits for it`() {
        val asked = mutableListOf<Int>()
        val vm = armedOnWater(asked)
        val ended = storeHeld {
            assertTrue(VmHarness.onMain("Start, the store held", timeoutMs = 10_000) { vm.recipeRun.act(RunActionKind.StartMachine) }, "the core took it")
            VmHarness.idleUntil("the hot water asked for") { synchronized(asked) { HOT_WATER in asked } }
            // The DE1 pours: the run is on its water step, where End is the runner's, under the store.
            VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onNotification(NotificationSource.DE1_STATE, byteArrayOf(6, 5), SystemClock.elapsedRealtime().toULong()))
            VmHarness.idleUntil("the run running") { run(vm).view?.phase == RunPhase.Running }
            val end = vm.viewModelScope.async { vm.recipeRun.act(RunActionKind.End) }
            repeat(10) { VmHarness.idle(); Thread.sleep(10) } // sleep-ok: proves End still waits; there is no state to wait for
            assertFalse(end.isCompleted, "End waits for the store")
            end
        }
        VmHarness.idleUntil("End once the store is free") { ended.isCompleted }
    }

    /** X62: Start keeps its order and loses only the wait. An End queued
     *  behind the store (a pick's, say) goes first; the Start after it waits
     *  its turn and finds the run ended: no water. */
    @Test fun `a Start behind a queued End waits its turn and is refused`() {
        val asked = mutableListOf<Int>()
        val vm = onWaterStep(asked)
        val (end, start) = storeHeld {
            val end = vm.viewModelScope.async { vm.recipeRun.act(RunActionKind.End) }
            VmHarness.idle()
            val start = vm.viewModelScope.async { vm.recipeRun.act(RunActionKind.StartMachine) }
            repeat(10) { VmHarness.idle(); Thread.sleep(10) } // sleep-ok: proves Start still waits; there is no state to wait for
            assertFalse(start.isCompleted, "Start waits its turn behind End")
            end to start
        }
        VmHarness.idleUntil("End, then Start") { end.isCompleted && start.isCompleted }
        assertTrue(VmHarness.onMain("End") { end.await() }, "End went")
        assertFalse(VmHarness.onMain("Start") { start.await() }, "Start refused")
        VmHarness.drainCoreLane(vm)
        assertTrue(synchronized(asked) { HOT_WATER !in asked }, "no water: $asked")
    }

    /** X62: an espresso begun at the group head reaches the core as the DE1
     *  reports it (no queue in the shell), so a Start after it, the store
     *  held, sees the shot and is refused: no water during extraction. */
    @Test fun `a Start after an espresso began at the group head is refused`() {
        val asked = mutableListOf<Int>()
        val vm = onWaterStep(asked)
        storeHeld {
            VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onNotification(NotificationSource.DE1_STATE, byteArrayOf(4, 5), SystemClock.elapsedRealtime().toULong()))
            assertFalse(VmHarness.onMain("Start, the store held", timeoutMs = 10_000) { vm.recipeRun.act(RunActionKind.StartMachine) }, "refused")
            VmHarness.drainCoreLane(vm)
        }
        assertTrue(synchronized(asked) { HOT_WATER !in asked }, "no water: $asked")
    }

    /** X62 keeps Start's other checks: none goes out during a restore. */
    @Test fun `Start during a restore is refused`() {
        val asked = mutableListOf<Int>()
        val vm = armedOnWater(asked)
        LibraryController::class.java.getDeclaredField("restoreRunning").apply { isAccessible = true }
            .set(VmHarness.library(vm), { true })
        assertFalse(act(vm, RunActionKind.StartMachine), "refused")
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
        assertEquals(emptyList(), synchronized(asked) { asked.toList() })
        assertEquals(RunPhase.Armed, run(vm).view?.phase)
    }

    /** X62, the owner's rule: while history refuses saves, Start stays
     *  refused, since its shot couldn't be saved. Only the wait went. */
    @Test fun `Start is refused while history refuses saves`() {
        val asked = mutableListOf<Int>()
        val vm = armedOnWater(asked)
        val history = LibraryController::class.java.getDeclaredField("historyStore").apply { isAccessible = true }.get(VmHarness.library(vm))
        val mode = HistoryStore::class.java.getDeclaredField("mode").apply { isAccessible = true }
        val before = mode.get(history)
        mode.set(history, before.javaClass.enumConstants.first { (it as Enum<*>).name == "BLOCKED" })
        try {
            assertTrue((history as HistoryStore).savesRefused)
            assertFalse(act(vm, RunActionKind.StartMachine), "refused")
            VmHarness.drainCoreLane(vm)
            VmHarness.idle()
            assertEquals(emptyList(), synchronized(asked) { asked.toList() })
        } finally {
            mode.set(history, before)
        }
    }

    @Test fun `Start on a machine step goes to the machine, and its flow can be taken out of the recipe`() {
        val vm = session()
        val core = VmHarness.bridge(vm)
        val t0 = SystemClock.elapsedRealtime().toULong()
        core.setWallClock(t0, System.currentTimeMillis().toULong())
        // The steps run a profile the library holds: its body is frozen at arm.
        val held = VmHarness.ownState(vm).profiles.first().id
        assertNotNull(VmHarness.library(vm).profileJson(held))
        vm.recipeRun.recipeDocJson = { id -> shotDoc.replace("profile:example", held).takeIf { id == "recipe:example-shot" } }
        assertTrue(arm(vm, "recipe:example-shot"))
        val view = assertNotNull(run(vm).view)
        assertTrue(view.steps.all { it.group == StepGroup.Machine })
        // Start isn't a hand input on a machine step (the core refuses those
        // there): it goes to the core's own start, as the Coffee button.
        assertTrue(act(vm, RunActionKind.Start), "the machine's start took it")
        // The start's log line lands from the core lane: wait for it.
        VmHarness.idleUntil("the core's shot start ran") { vm.live.value.eventLog.any { "weight stop is off for this shot" in it } }
        assertFalse(run(vm).stopped)
        assertTrue(VmHarness.library(vm).recipeInputSettled)

        // The shot runs on the machine and lands on the run's step.
        core.setShotSelections("""{"bean":{"name":"Example bag"}}""")
        core.setCupDoseReading(18f, t0 + 1uL, System.currentTimeMillis().toULong())
        val at = SystemClock.elapsedRealtime().toULong() + 10uL
        core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(4, 5), at)
        core.onNotification(NotificationSource.DE1_SHOT_SAMPLE,
            byteArrayOf(0x12, 0x34, 0x90.toByte(), 0, 0x28, 0, 0x5c, 0x80.toByte(), 0, 0x58, 0, 0x5a, 0, 0x5d, 0, 0x60, 0x40, 3, 0x96.toByte()), at + 250uL)
        val done = core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(2, 0), at + 12_000uL)
        val library = VmHarness.library(vm)
        library.captureCompletedShot(12_000L, 0f, null, null,
            now = System.currentTimeMillis(), shotId = "shot:example", disposition = ShotDisposition.Record, sampleCount = 1u,
            recipeCapture = assertNotNull(captureOf(done)))
        VmHarness.advance(12_100)
        VmHarness.idleUntil("the capture landed") {
            library.recipeDrainIdleForTest && library.recipeWorkForTest?.isCompleted != false &&
                VmHarness.rows(vm).any { it.run != null }
        }
        vm.recipeRun.refresh()
        val offer = assertNotNull(run(vm).view?.detachOffer, "the run offers to take the flow out")
        val row = VmHarness.rows(vm).first { it.run != null }
        assertEquals(offer.stepId, row.run!!.jsonObject.getValue("stepId").jsonPrimitive.content)

        // While the DE1 steams it is refused, a message only (#1187).
        val later = at + 13_000uL
        core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(5, 5), later)
        assertFalse(VmHarness.onMain("detach while steaming") { vm.recipeRun.detach() }, "refused")
        VmHarness.idleUntil("the refusal") { vm.ui.value.userMessages.any { "Finish steaming first" in it } }
        assertFalse(run(vm).stopped, "a refused detach doesn't stop the route")
        core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(2, 0), later + 1_000uL)

        assertTrue(VmHarness.onMain("detach") { vm.recipeRun.detach() })
        assertFalse(run(vm).stopped)
        VmHarness.idleUntil("detached") { VmHarness.rows(vm).firstOrNull { it.id == row.id }?.run == null }
        assertNull(run(vm).view?.detachOffer)
    }

    // ── The resume hook ──────────────────────────────────────────────────

    @Test fun `the resume hook resumes the session blob through session_resume`() {
        val first = session(boot = AppBootKind.Facade)
        first.setCupValue(coffee.crema.core.CupField.Dose, 19.5)
        VmHarness.settleCup(first)
        VmHarness.idleUntil("this cup saved") {
            File(VmHarness.app().filesDir, "cup.json").let { it.exists() && "19.5" in it.readText() }
        }
        val cup = File(VmHarness.app().filesDir, "cup.json").readText()
        VmHarness.end(viewModels)
        // The session snapshot's shape (only session_resume reads it; the
        // cup-only loader doesn't).
        File(VmHarness.app().filesDir, "cup.json").writeText("""{"v":1,"cup":$cup,"run":null}""")

        val second = session(boot = AppBootKind.Facade, store = ViewModelStore().also { reopened = it })
        VmHarness.idleUntil("this cup resumed") { "19.5" in VmHarness.bridge(second).cupJson() }
        assertNotEquals(cup, "")
    }
}
