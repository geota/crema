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
import coffee.crema.history.LegacyRecipeJournal
import coffee.crema.history.RecipeCaptureInbox
import coffee.crema.history.RecipeEntryCut
import coffee.crema.history.Stage2Rule
import coffee.crema.persist.SafeFile
import coffee.crema.persist.StoreLock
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
 * its route and the host-built core: the boot, arming a built-in
 * from the doc-JSON seam, the action routing, the holds, the cup-scale seam,
 * the detach offer, and the resume hook. Synthetic native notifications
 * only; no device.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class RecipeRunVmTest {
    @get:Rule val stage2 = Stage2Rule(enabled = true)
    private val viewModels = ViewModelStore()
    private var reopened: ViewModelStore? = null

    @Before fun open() = SafeFile.openAllForTest()

    @After fun close() {
        RecipeEntryCut.refuseForTest = { false }
        SafeFile.beforeRename = {}
        VmHarness.end(viewModels)
        reopened?.let(VmHarness::end)
    }

    private fun run(vm: MainViewModel) = VmHarness.ownState(vm).recipeRun

    /** A session, its boot settled. */
    private fun session(store: ViewModelStore = viewModels): MainViewModel {
        val vm = VmHarness.build(store)
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.idleUntil("the boot") {
            val r = run(vm)
            r.stopped || VmHarness.library(vm).recipeRouteReadyNow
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

    // ── The boot (its closed states: RecipesOffVmTest) ───────────────────

    @Test fun `a start opens the recipe route`() {
        val vm = session()
        assertTrue(run(vm).booted)
        assertNull(run(vm).off)
        assertTrue(VmHarness.library(vm).recipeRouteReadyNow)
        assertFalse(run(vm).stopped)
        assertNull(run(vm).view, "no run until one is armed")
    }

    @Test fun `a recipe route that can't open stops the runner`() {
        // A journal the route can't recover: the route's open fails.
        File(VmHarness.app().filesDir, LegacyRecipeJournal.FILE_NAME).writeText("{not a journal")
        val vm = session()
        assertTrue(run(vm).stopped)
        assertFalse(VmHarness.library(vm).recipeRouteReadyNow)
        assertFalse(arm(vm), "and no recipe input")
        assertNull(run(vm).view)
    }

    // ── Arming and the action routing ────────────────────────────────────

    /** §3.11: the core takes the press; the runner shows and saves the step it moved to. */
    @Test fun `the scale's Next step moves the run on, and a paused run refuses it`() {
        val vm = session()
        VmHarness.bridge(vm).connectScale("Skale", emptyList())
        vm.setScaleButtonAction(
            "Skale II", 2, false, coffee.crema.core.ButtonContext.Manual, coffee.crema.core.ButtonAction.NextStep,
        )
        assertTrue(arm(vm))
        assertTrue(act(vm, RunActionKind.Start))
        val steps = assertNotNull(run(vm).view).steps.map { it.id }
        assertEquals(steps[0], run(vm).view?.current)
        var at = SystemClock.elapsedRealtime() + 1_000
        fun press() {
            at += 1_000
            VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onNotification(NotificationSource.SCALE_BUTTON, byteArrayOf(2), at.toULong()))
            VmHarness.drainCoreLane(vm)
            VmHarness.idle()
        }
        press()
        VmHarness.idleUntil("the next step") { run(vm).view?.current == steps[1] }
        assertEquals("Next step", vm.ui.value.scaleButtonPill?.title)
        VmHarness.idleUntil("saved") { VmHarness.bridge(vm).recipeWaiting() == 0u }

        assertTrue(act(vm, RunActionKind.Pause))
        press()
        assertEquals(steps[1], run(vm).view?.current)
        val pill = assertNotNull(vm.ui.value.scaleButtonPill)
        assertEquals("It's paused \u00b7 Resume first", pill.title)
        assertEquals(ScaleButtonPillTone.Refused, pill.tone)
    }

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
        // What the taps changed is written afterwards (X66).
        VmHarness.idleUntil("written") { VmHarness.library(vm).recipeInputSettled }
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
        val overMqtt = view?.copy(armedBy = coffee.crema.core.HeadlessSource.Mqtt)
        assertNull(finishedAfter(finished, null, overMqtt, System.currentTimeMillis()), "a recipe a hub armed shows in its place")
    }

    /** The same moments as web's, one cue each (`recipe-run-flash`), with sound and vibration off. */
    @Test fun `each moment of a run is one cue, and the step card flashes on it`() {
        val vm = session()
        val played = java.util.concurrent.CopyOnWriteArrayList<String>()
        VmHarness.guidedBrew(vm).onCueForTest = { played += it }
        fun wait(id: String, advance: String) = """{"id":"$id","kind":"wait","durationS":30,"advance":"$advance"}"""
        val steps = listOf(wait("s_wait0001", "manual"), wait("s_wait0002", "auto"), wait("s_wait0003", "manual")).joinToString(",")
        val id = assertNotNull(VmHarness.guidedBrew(vm).docEdits.store("""{"v":1,"id":"recipe:example-waits","name":"Example waits","steps":[$steps],"createdAt":1,"updatedAt":1}"""))
        VmHarness.idle()
        /** The one cue since the last look, which the card shows unless the run is done. */
        fun cue(kind: String, after: () -> Unit) {
            played.clear()
            val before = run(vm).stepCue
            after()
            // The card shows it just after the sound, on the thread that fed the run.
            VmHarness.idleUntil(kind) { played.isNotEmpty() && (kind == "done" || run(vm).stepCue != before) }
            VmHarness.idle()
            assertEquals(listOf(kind), played.toList())
            if (kind == "done") assertEquals(before, run(vm).stepCue) else {
                assertNotEquals(before, run(vm).stepCue)
                assertEquals(kind, run(vm).stepCue?.kind)
            }
        }
        fun pass(ms: Long) = repeat((ms / 250).toInt()) { VmHarness.advance(250); VmHarness.idleUntil("fed") { !vm.recipeRun.inputTakenForTest } }

        assertTrue(VmHarness.onMain("start") { vm.recipeRun.armAndStart(id) })
        VmHarness.idle()
        assertEquals(emptyList<String>(), played.toList(), "the start is the person's own tap")
        cue("approach") { pass(28_000) }
        cue("boundary") { pass(3_000) }
        cue("step") { assertTrue(act(vm, RunActionKind.Next)) }
        cue("approach") { pass(28_000) }
        cue("step") { pass(3_000) } // moves on by itself: one cue, not a boundary too
        assertEquals("s_wait0003", run(vm).view?.current)
        cue("done") { assertTrue(act(vm, RunActionKind.Next)) }

        played.clear()
        assertTrue(VmHarness.onMain("again") { vm.recipeRun.armAndStart(id) })
        assertTrue(act(vm, RunActionKind.End))
        VmHarness.idle()
        assertEquals(emptyList<String>(), played.toList(), "ended early: nothing")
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
        for (g in listOf(0f, 5f, 5f)) VmHarness.feedRecipe(vm, DeviceRole.CupScale, g)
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

    /** #1400: a hand-only run doesn't keep the DE1 awake, so its sleep comes during one. */
    @Test fun `the saver stays off a run in progress, whatever the DE1 does, and comes back once it is abandoned`() {
        val vm = session()
        var at = 1_000uL
        fun de1(state: Byte) {
            VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onNotification(NotificationSource.DE1_STATE, byteArrayOf(state, 0), at))
            at += 1_000uL
            VmHarness.drainCoreLane(vm)
            VmHarness.idle()
        }
        fun saver() = VmHarness.ownState(vm).saverVisible
        vm.setScreensaverAfterMin(1)
        de1(SLEEP)
        de1(IDLE)
        assertTrue(arm(vm))
        de1(SLEEP)
        assertTrue(saver(), "an armed recipe holds nothing")

        assertTrue(act(vm, RunActionKind.Start))
        VmHarness.idle()
        assertFalse(saver(), "the run takes it down")
        de1(IDLE)
        de1(SLEEP)
        assertFalse(saver(), "the DE1's sleep doesn't raise it")
        assertTrue(act(vm, RunActionKind.Pause))
        de1(IDLE)
        de1(SLEEP)
        VmHarness.advance(2 * 60_000)
        assertFalse(saver(), "nor while paused, nor the idle clock")

        VmHarness.advance(25 * 60_000)
        // The timeout's tick is the core's to answer, on its own thread.
        VmHarness.advanceUntil("20 minutes with no progress to end it") { !VmHarness.ownState(vm).runHoldsSaver() }
        VmHarness.advanceUntil("the idle clock to show it", stepMs = 1_000) { saver() }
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

    private fun feed(vm: MainViewModel, role: DeviceRole, g: Float, flow: Float? = null) = VmHarness.feedRecipe(vm, role, g, flow)

    @Test fun `the pour on the brew scale starts an armed run, the dose scale's doesn't`() {
        val vm = session()
        assertTrue(arm(vm))
        for (g in listOf(0f, 5f, 5f, 5f)) feed(vm, DeviceRole.DoseScale, g)
        assertEquals(RunPhase.Armed, run(vm).view?.phase, "the dose scale isn't the one the recipe weighs on")
        for (g in listOf(0f, 5f, 5f)) feed(vm, DeviceRole.CupScale, g)
        VmHarness.idleUntil("started on the pour") { run(vm).view?.phase == RunPhase.Running }
        assertFalse(run(vm).stopped)
    }

    @Test fun `a recipe that begins with a shot starts on no weight`() {
        val vm = session()
        val doc = """{"v":1,"id":"recipe:example-shot","name":"Example drink","steps":[""" +
            """{"id":"s_shot0001","kind":"shot","profile":{"type":"profile","id":"${vm.ui.value.profiles.first().id}","name":"Example"},"doseG":18,"yieldTarget":{"mode":"grams","value":36}},""" +
            """{"id":"s_pour0001","kind":"pour","target":{"mode":"total","g":250}}],"createdAt":1,"updatedAt":1}"""
        val id = assertNotNull(VmHarness.guidedBrew(vm).docEdits.store(doc))
        VmHarness.idle()
        assertTrue(arm(vm, id))
        for (g in listOf(0f, 30f, 60f, 90f)) feed(vm, DeviceRole.CupScale, g)
        assertEquals(RunPhase.Armed, run(vm).view?.phase)
        assertNull(coffee.crema.ui.brewlog.readyNote(run(vm), id))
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
        VmHarness.idleUntil("written") { controller.recipeInputSettled }
        assertFalse(controller.recipeWaits)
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
        assertEquals(listOf(id), VmHarness.ownState(vm).brewLibrary.ownDocRecipes.map { it.id }, "a recipe only the runner brews")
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
        assertNull(picked.selectedRecipe(), "it has no hand-brew form")
        assertEquals(id, picked.selectedDocRecipe()?.id)
        assertEquals(id, picked.runnerRecipe()?.id)
        // Brew's one Start (#1060): it arms by id, and Start on its first
        // step goes to the machine.
        vm.recipeStart(id)
        VmHarness.idleUntil("the core's shot start ran") { vm.live.value.eventLog.any { "weight stop is off for this shot" in it } }
        assertEquals(id, run(vm).view?.recipeId)
        assertFalse(run(vm).stopped)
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

    // ── Start waits for no save (X62, X66) ───────────────────────────────

    /** The DE1's requested state for hot water (`MachineState::HotWater`). */
    private val hotWater = 6

    /** Started on a DE1 that starts from the app, and moved onto the recipe's
     *  water step: the run is live, nothing poured. */
    private fun onWaterStep(vm: MainViewModel) {
        VmHarness.appStart(vm)
        val steps = """{"id":"s_setup001","kind":"instruction","text":"Prepare the cup"},{"id":"s_water001","kind":"water","amount":{"mode":"grams","value":120}},""" +
            """{"id":"s_serve001","kind":"instruction","text":"Serve"}"""
        vm.recipeRun.recipeDocJson = { id -> """{"v":1,"id":"$id","name":"Example water","steps":[$steps],"createdAt":1,"updatedAt":1}""".takeIf { id == "recipe:example-water" } }
        assertTrue(arm(vm, "recipe:example-water"))
        assertTrue(act(vm, RunActionKind.Start))
        assertTrue(act(vm, RunActionKind.Next))
        VmHarness.idleUntil("on the water step") { run(vm).view?.current == "s_water001" && run(vm).view?.phase == RunPhase.Running }
    }

    /** With the store held, as a save holding it would. */
    private fun <T> storeHeld(block: () -> T): T {
        VmHarness.idleUntil("the store is free to hold") { StoreLock.mutex.tryLock() }
        try {
            return block()
        } finally {
            StoreLock.mutex.unlock()
        }
    }

    private fun de1(vm: MainViewModel, state: Byte, sub: Byte) {
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onNotification(NotificationSource.DE1_STATE, byteArrayOf(state, sub), SystemClock.elapsedRealtime().toULong()))
        VmHarness.drainCoreLane(vm)
    }

    private fun nothingAsked(vm: MainViewModel, asked: List<Int>) {
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
        assertFalse(hotWater in asked, "no water: $asked")
    }

    @Test fun `Start and End go through while a save holds the store`() {
        val vm = session()
        onWaterStep(vm)
        val asked = VmHarness.de1Requests(vm)
        storeHeld {
            assertTrue(act(vm, RunActionKind.StartMachine), "the core took it")
            VmHarness.idleUntil("the hot water asked for") { hotWater in asked }
            de1(vm, 6, 5)
            de1(vm, 2, 0)
            VmHarness.idleUntil("the water done") { run(vm).view?.current == "s_serve001" }
            assertTrue(act(vm, RunActionKind.End))
            assertFalse(runLive(run(vm).view), "ended, the store still held")
        }
        VmHarness.idleUntil("written") { VmHarness.library(vm).recipeInputSettled }
    }

    /** Taps keep their order: an End, then a Start, both made at once. */
    @Test fun `a Start right behind an End is refused, and asks for no water`() {
        val vm = session()
        onWaterStep(vm)
        val asked = VmHarness.de1Requests(vm)
        val (end, start) = storeHeld {
            val end = vm.viewModelScope.async { vm.recipeRun.act(RunActionKind.End) }
            val start = vm.viewModelScope.async { vm.recipeRun.act(RunActionKind.StartMachine) }
            VmHarness.idleUntil("End, then Start, the store held") { end.isCompleted && start.isCompleted }
            end to start
        }
        assertTrue(VmHarness.onMain("End") { end.await() }, "End went")
        assertFalse(VmHarness.onMain("Start") { start.await() }, "Start refused")
        nothingAsked(vm, asked)
    }

    /** An espresso begun at the group head reaches the core as the DE1 reports
     *  it, so a Start after it is refused: no water during extraction. */
    @Test fun `a Start after an espresso began at the group head is refused`() {
        val vm = session()
        onWaterStep(vm)
        val asked = VmHarness.de1Requests(vm)
        storeHeld {
            de1(vm, 4, 5)
            assertFalse(act(vm, RunActionKind.StartMachine), "refused")
            nothingAsked(vm, asked)
        }
    }

    @Test fun `Start during a restore is refused`() {
        val vm = session()
        onWaterStep(vm)
        val asked = VmHarness.de1Requests(vm)
        LibraryController::class.java.getDeclaredField("restoreRunning").apply { isAccessible = true }
            .set(VmHarness.library(vm), { true })
        assertFalse(act(vm, RunActionKind.StartMachine), "refused")
        nothingAsked(vm, asked)
    }

    /** The owner's rule (X62, X66 item 6): while saves keep failing no recipe
     *  Start goes, since its shot couldn't be saved either. */
    private fun startWaitsForSaves(fail: () -> Unit, mend: () -> Unit) {
        val vm = session()
        val library = VmHarness.library(vm)
        fail()
        onWaterStep(vm)
        val asked = VmHarness.de1Requests(vm)
        VmHarness.idleUntil("the failed rounds") { library.recipeDrainIdleForTest }
        assertFalse(act(vm, RunActionKind.StartMachine), "refused")
        assertTrue("waiting to be saved" in vm.ui.value.userMessages.last(), "${vm.ui.value.userMessages}")
        nothingAsked(vm, asked)

        mend()
        // The refused Start has it tried again at once; else its own timer does.
        VmHarness.advanceUntil("written") { library.recipeInputSettled && library.recipeDrainIdleForTest }
        assertTrue(act(vm, RunActionKind.StartMachine), "${vm.ui.value.userMessages}")
        VmHarness.idleUntil("the hot water asked for") { hotWater in asked }
    }

    /** One failed write, and the store works again: nothing tells the
     *  consumer, which writes the change once and takes a Start again. */
    @Test fun `a delivery that failed once is tried again by itself, and Start goes`() {
        val vm = session()
        val library = VmHarness.library(vm)
        onWaterStep(vm)
        VmHarness.idleUntil("settled") { library.recipeInputSettled && library.recipeDrainIdleForTest }
        val written = java.util.concurrent.CopyOnWriteArrayList<String>()
        var fail = true
        RecipeEntryCut.refuseForTest = { commit ->
            if (fail) { fail = false; error("Example disk full") }
            written += commit.toString()
            false
        }
        assertTrue(act(vm, RunActionKind.Pause))
        VmHarness.idleUntil("the failed round") { !fail && library.recipeDrainIdleForTest }
        assertTrue(library.recipeWaits)
        assertEquals(emptyList(), written.toList())
        VmHarness.advanceUntil("the change written") { library.recipeInputSettled && library.recipeDrainIdleForTest }
        assertEquals(1, written.size, "written once")
        assertTrue(act(vm, RunActionKind.Resume))
        val asked = VmHarness.de1Requests(vm)
        assertTrue(act(vm, RunActionKind.StartMachine), "${vm.ui.value.userMessages}")
        VmHarness.idleUntil("the hot water asked for") { hotWater in asked }
    }

    /** The core's outputs, the consumer's rounds and the taps re-read the view
     *  on threads of their own. One held up between its read and its publish
     *  put its older view over a newer one, where it stayed until the run
     *  moved again: the next tap was then refused, as not on this step. */
    @Test fun `a view read earlier never replaces one read later`() {
        val vm = session()
        onWaterStep(vm)
        val stepId = assertNotNull(run(vm).view?.current)
        fun core(action: String) = VmHarness.bridge(vm).recipeActionOutcomeJson(
            """{"at":{"monoMs":${SystemClock.elapsedRealtime()},"wallMs":${System.currentTimeMillis()}},""" +
                """"action":{"runId":"${run(vm).view!!.runId}","stepId":"$stepId","action":"$action"}}""",
        )
        // Holds up the first refresh between its read and its publish, until
        // the later one is done, or shows that it waits its turn.
        val held = java.util.concurrent.CountDownLatch(1)
        val later = java.util.concurrent.CountDownLatch(1)
        val publish = RecipeRunController::class.java.getDeclaredField("updateUi").apply { isAccessible = true }
        @Suppress("UNCHECKED_CAST")
        val real = publish.get(vm.recipeRun) as ((MainUiState) -> MainUiState) -> Unit
        publish.set(vm.recipeRun, { change: (MainUiState) -> MainUiState ->
            if (Thread.currentThread().name == "earlier refresh" && held.count > 0) {
                held.countDown()
                later.await(500, java.util.concurrent.TimeUnit.MILLISECONDS)
            }
            real(change)
        })
        try {
            core("pause")
            val earlier = kotlin.concurrent.thread(name = "earlier refresh") { vm.recipeRun.refresh() }
            assertTrue(held.await(10, java.util.concurrent.TimeUnit.SECONDS))
            core("resume")
            vm.recipeRun.refresh()
            later.countDown()
            earlier.join()
        } finally {
            publish.set(vm.recipeRun, real)
        }
        assertEquals(RunPhase.Running, run(vm).view?.phase)
        assertTrue(act(vm, RunActionKind.Pause), "the step's button takes the tap")
    }

    /** The tries come 3, 10, then every 30 s after the last, and a tap
     *  between them doesn't put the next one off. */
    @Test fun `the consumer's own tries back off, and taps don't delay them`() {
        val vm = session()
        val library = VmHarness.library(vm)
        onWaterStep(vm)
        VmHarness.idleUntil("settled") { library.recipeInputSettled && library.recipeDrainIdleForTest }
        val tries = java.util.concurrent.atomic.AtomicInteger()
        RecipeEntryCut.refuseForTest = { tries.incrementAndGet(); error("Example disk full") }
        fun tried(n: Int) {
            VmHarness.idleUntil("try $n") { tries.get() >= n && library.recipeDrainIdleForTest }
            assertEquals(n, tries.get())
        }
        assertTrue(act(vm, RunActionKind.Pause))
        tried(1)
        for ((i, wait) in listOf(3_000L, 10_000L, 30_000L, 30_000L).withIndex()) {
            VmHarness.advance(wait - 1_000)
            assertTrue(act(vm, if (i % 2 == 0) RunActionKind.Resume else RunActionKind.Pause))
            tried(i + 1)
            VmHarness.advance(1_000)
            tried(i + 2)
        }
    }

    @Test fun `Start is refused while the store takes no saves`() = startWaitsForSaves(
        fail = { RecipeEntryCut.refuseForTest = { error("Example failure") } },
        mend = { RecipeEntryCut.refuseForTest = { false } },
    )

    /** A full disk: the inbox fails first, and holds nothing to deliver. */
    @Test fun `Start is refused while the inbox takes no change`() = startWaitsForSaves(
        fail = { SafeFile.beforeRename = { if (it.path.contains(RecipeCaptureInbox.DIR_NAME)) throw java.io.IOException("Example full disk") } },
        mend = { SafeFile.beforeRename = {} },
    )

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
        // What the taps changed is written afterwards (X66).
        VmHarness.idleUntil("written") { VmHarness.library(vm).recipeInputSettled }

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
        val first = session()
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

        val second = session(store = ViewModelStore().also { reopened = it })
        VmHarness.idleUntil("this cup resumed") { "19.5" in VmHarness.bridge(second).cupJson() }
        assertNotEquals(cup, "")
    }

    private companion object {
        const val SLEEP: Byte = 0
        const val IDLE: Byte = 2
    }
}
