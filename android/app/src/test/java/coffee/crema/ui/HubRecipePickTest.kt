package coffee.crema.ui

import android.app.Application
import android.os.SystemClock
import androidx.lifecycle.ViewModelStore
import coffee.crema.ble.proxy.CodecFrameLink
import coffee.crema.ble.proxy.Frame
import coffee.crema.ble.proxy.TEST_PEER
import coffee.crema.core.NotificationSource
import coffee.crema.core.RecipeRelayFields
import coffee.crema.core.RunActionKind
import coffee.crema.core.RunPhase
import coffee.crema.core.StartPolicy
import coffee.crema.history.Stage2Rule
import coffee.crema.machine.CommandOutcome
import coffee.crema.persist.SafeFile
import coffee.crema.persist.StoreLock
import coffee.crema.settings.ConfigSnapshot
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import org.junit.After
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.util.concurrent.CopyOnWriteArrayList
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertIs
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * A hub's recipes for its remotes (#859, recipes-unified §7.1), over a real VM
 * on the recipe boot and the real core: what its snapshot carries, and what a
 * remote's pick, and its taps on the run (#860), do here.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class HubRecipePickTest {
    @get:Rule val stage2 = Stage2Rule(enabled = true)
    private val store = ViewModelStore()

    @Before fun open() = SafeFile.openAllForTest()

    @After fun close() = VmHarness.end(store)

    private fun hub(): MainViewModel {
        VmHarness.persistRole("primary")
        VmHarness.boot = AppBootKind.Recipes
        val vm = VmHarness.build(store)
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.idleUntil("the recipe boot") { VmHarness.library(vm).recipeRouteReadyNow }
        de1(vm, 2)
        return vm
    }

    private fun de1(vm: MainViewModel, state: Int) {
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onNotification(
            NotificationSource.DE1_STATE, byteArrayOf(state.toByte(), 0), SystemClock.elapsedRealtime().toULong(),
        ))
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
    }

    private val instruction = """{"id":"s_cup00000","kind":"instruction","text":"Warm the cup"}"""
    private val pour = """{"id":"s_pour0000","kind":"pour","target":{"mode":"total","g":50}}"""

    /** Store a pinned recipe `recipe:‹slug›` of [steps], with a shot on a profile the library holds last unless [byHand]. */
    private fun recipe(vm: MainViewModel, slug: String, steps: List<String> = emptyList(), byHand: Boolean = false, extra: String = ""): String {
        val held = VmHarness.ownState(vm).profiles.first().id
        val shot = """{"id":"s_shot0000","kind":"shot","profile":{"type":"profile","id":"$held","name":"Example"},"doseG":18,"yieldTarget":{"mode":"grams","value":36}}"""
        val brew = if (byHand) """"brew":{"method":"v60","doseG":15,"water":{"mode":"grams","value":250}},""" else ""
        val all = if (byHand) steps else steps + shot
        val doc = """{"v":1,"id":"recipe:$slug","name":"Example $slug","pinRank":0,$extra$brew"steps":[${all.joinToString(",")}],"createdAt":1,"updatedAt":1}"""
        return assertNotNull(VmHarness.guidedBrew(vm).docEdits.store(doc)).also { VmHarness.idle() }
    }

    private fun pick(vm: MainViewModel, id: String): CommandOutcome =
        VmHarness.onMain("the pick of $id") { VmHarness.proxyController(vm).handleRelayedControl("setActiveRecipe", id, "remote-1", "Example phone") }

    /** What a remote reads from this hub's snapshot now. */
    private fun sent(vm: MainViewModel): RecipeRelayFields? =
        readHubRecipes(coreJson.decodeFromString(ConfigSnapshot.serializer(), VmHarness.remoteConfig(vm).configSnapshotJson()))

    private fun policySent(vm: MainViewModel): StartPolicy? =
        coreJson.decodeFromString(ConfigSnapshot.serializer(), VmHarness.remoteConfig(vm).configSnapshotJson()).startPolicy

    private fun act(vm: MainViewModel, kind: RunActionKind) =
        assertTrue(VmHarness.onMain("$kind") { vm.recipeRun.act(kind) }, "$kind")

    private fun run(vm: MainViewModel) = VmHarness.ownState(vm).recipeRun.view

    @Test
    fun `a remote's pick arms the recipe and selects it here, and starts nothing`() {
        val vm = hub()
        val id = recipe(vm, "white")
        val byHand = recipe(vm, "v60", listOf(pour), byHand = true)
        assertEquals(listOf(id), sent(vm)?.recipeMenu?.map { it.id }, "only the recipes that need the DE1")
        assertNull(sent(vm)?.recipeRun)

        assertEquals(CommandOutcome.Accepted, pick(vm, id))
        assertEquals(id, VmHarness.ownState(vm).activeRecipeId)
        assertEquals(id to RunPhase.Armed, run(vm)?.let { it.recipeId to it.phase })
        assertEquals(id to RunPhase.Armed, sent(vm)?.recipeRun?.let { it.recipeId to it.phase })
        assertEquals(false, VmHarness.ownState(vm).shotStarting, "a pick never starts the machine")

        // What isn't on the hub's menu: the core's words, and nothing changes.
        val armed = run(vm)?.runId
        assertTrue("only be picked on" in assertIs<CommandOutcome.Refused>(pick(vm, byHand)).reason)
        assertTrue("isn\u2019t on" in assertIs<CommandOutcome.Refused>(pick(vm, "recipe:other")).reason)
        assertEquals(id to armed, VmHarness.ownState(vm).activeRecipeId to run(vm)?.runId)
    }

    /** #861: a remote is the hub's remote control, so its pick sets the hub's grinder, with the message here. */
    @Test
    fun `a remote's pick submits the recipe's grinder settings here`() {
        val vm = hub()
        val motto = assertNotNull(vm.addGrinder("", "bookoo-motto-80"))
        VmHarness.onMain("the grinder") { vm.setActiveGrinder(motto.id) }
        val id = recipe(vm, "turbo", extra = """"grinderSettings":[{"grinderModel":"bookoo-motto-80","settings":{"grindRpm":1200}}],""")
        assertEquals(CommandOutcome.Accepted, pick(vm, id))
        VmHarness.drainCoreLane(vm)
        VmHarness.idleUntil("the message") { VmHarness.ownState(vm).recipeGrinderNote() != null }
        assertEquals("BOOKOO Motto 80 isn't connected. It's set when it connects.", VmHarness.ownState(vm).recipeGrinderNote()?.message)
        assertEquals(id, VmHarness.ownState(vm).grinderApplyFor?.recipeId)
    }

    /** A paired remote gets a snapshot for each change it shows, and none for a run that only goes on. */
    @Test
    fun `a change to the run or the lock is pushed to the remotes`() {
        val vm = hub()
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
        val got = CopyOnWriteArrayList<RecipeRelayFields?>()
        val cups = CopyOnWriteArrayList<Float?>()
        try {
            val (client, server) = CodecFrameLink.pair(scope)
            val relay = assertNotNull(VmHarness.proxyController(vm).relayHub)
            scope.launch { relay.serve(server, TEST_PEER) }
            scope.launch {
                client.incoming().collect { f ->
                    if (f is Frame.Config) {
                        val cfg = coreJson.decodeFromString(ConfigSnapshot.serializer(), f.json)
                        got += readHubRecipes(cfg)
                        cups += cfg.hotWaterTarget?.basisG
                    }
                }
            }
            val id = recipe(vm, "white", listOf(instruction))
            VmHarness.idleUntil("the menu") { VmHarness.advance(50); got.lastOrNull()?.recipeMenu?.map { it.id } == listOf(id) }
            assertEquals(CommandOutcome.Accepted, pick(vm, id))
            VmHarness.idleUntil("the armed run") { VmHarness.advance(50); got.last()?.recipeRun?.phase == RunPhase.Armed }
            act(vm, RunActionKind.Start)
            VmHarness.idleUntil("the run and its lock") { VmHarness.advance(50); got.last()?.let { it.recipeRun?.phase == RunPhase.Running && it.pickLock != null } == true }
            // The pick's own last change: the hot water follows the recipe's
            // 36 g cup, which the core takes up a moment after the pick.
            VmHarness.idleUntil("the recipe's cup") { VmHarness.advance(50); cups.lastOrNull() == 36f }
            val settled = got.size
            repeat(40) { VmHarness.advance(250) }
            assertEquals(settled, got.size, "a running step alone sends nothing")
        } finally {
            scope.cancel()
        }
    }

    @Test
    fun `a pick never ends a recipe in progress, between its steps either`() {
        val vm = hub()
        val first = recipe(vm, "first", listOf(instruction))
        val second = recipe(vm, "second")
        assertEquals(CommandOutcome.Accepted, pick(vm, first))
        act(vm, RunActionKind.Start)
        val runId = assertNotNull(run(vm)?.runId)
        assertIs<CommandOutcome.Refused>(pick(vm, second))

        // The hand step is done and the shot waits: the core alone would end
        // the partial run here, and a remote has no Undo for that.
        act(vm, RunActionKind.Next)
        assertEquals("s_shot0000", run(vm)?.current)
        assertNull(sent(vm)?.pickLock, "the core's gate is open here")
        val refused = assertIs<CommandOutcome.Refused>(pick(vm, second))
        assertEquals("Finish the current brew first", refused.reason)
        assertNull(VmHarness.ownState(vm).brewPickLock(), "the hub's own picker may: it has an Undo (#1226)")
        assertEquals(runId to RunPhase.Running, run(vm)?.let { it.runId to it.phase })
        assertEquals(first, VmHarness.ownState(vm).activeRecipeId)
    }

    /** The core's own run counts, not only the one this app last showed. */
    @Test
    fun `a partial run refuses a pick before the screens know of it`() {
        val allowed = { partial: Boolean -> """{"kind":"allowed","content":{"runEffect":{"kind":"ended","content":{"partial":$partial}},"offerUndo":true}}""" }
        fun refusal(partial: Boolean, locked: String? = null) =
            hubPickRefusal("recipe:r", "remote-1", "Kitchen tablet", emptyList(), locked) { allowed(partial) }
        assertNotNull(refusal(partial = true))
        assertNull(refusal(partial = false), "an armed run is replaced, as the hub's own Start does")
        assertEquals("Finish first", refusal(partial = false, locked = "Finish first"))
    }

    @Test
    fun `a pick is refused while the machine runs`() {
        val vm = hub()
        val id = recipe(vm, "white")
        de1(vm, 5)
        assertEquals("Finish steaming first", assertIs<CommandOutcome.Refused>(pick(vm, id)).reason)
        assertEquals("Finish steaming first", sent(vm)?.pickLock?.note)
        assertNull(run(vm)?.runId)
        assertNull(VmHarness.ownState(vm).activeRecipeId)
    }

    /** The store is busy for longer than the pick may take: the same remote's Stop, sent right after it, isn't held up by it. */
    @Test
    fun `a pick held up by the store lets a Stop by and is never armed later`() {
        val vm = hub()
        val id = recipe(vm, "white")
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
        val replies = CopyOnWriteArrayList<Frame>()
        try {
            val (client, server) = CodecFrameLink.pair(scope)
            val relay = assertNotNull(VmHarness.proxyController(vm).relayHub)
            scope.launch { relay.serve(server, TEST_PEER) }
            scope.launch { client.incoming().collect { f -> if (f is Frame.ControlOk || f is Frame.ControlErr) replies += f } }
            VmHarness.idle()
            assertTrue(StoreLock.mutex.tryLock(), "the store is free to hold")
            try {
                scope.launch {
                    client.send(Frame.Control(1, "setActiveRecipe", id))
                    client.send(Frame.Control(2, "machineState", "IDLE"))
                }
                VmHarness.idle()
                // No time passes: a Stop never waits for the pick (#860).
                VmHarness.idleUntil("both answers, with the store still held") { replies.size == 2 }
                assertEquals(HUB_RECIPE_BUSY, assertIs<Frame.ControlErr>(replies[0]).reason)
                assertIs<Frame.ControlOk>(replies[1])
            } finally {
                StoreLock.mutex.unlock()
            }
            // Its arm has run to its end (refused: given up), so nothing is left to arm it.
            VmHarness.idleUntil("the given-up pick to end") { !VmHarness.ownState(vm).recipeRun.busy }
            VmHarness.advance(1_000)
            assertNull(run(vm)?.runId, "never armed later")
            assertNull(VmHarness.ownState(vm).activeRecipeId)
            // Nothing is stuck: the next pick is taken.
            assertEquals(CommandOutcome.Accepted, pick(vm, id))
        } finally {
            scope.cancel()
        }
    }

    /** A recipe this hub can't run answers the remote, not the hub's screen. */
    @Test
    fun `a pick that can't be armed changes nothing and tells the remote`() {
        val vm = hub()
        val id = recipe(vm, "white")
        VmHarness.onMain("stop the route") { vm.recipeRun.recipeDocJson = { null } }
        val shown = VmHarness.ownState(vm).userMessages
        assertEquals("This recipe can't run here.", assertIs<CommandOutcome.Refused>(pick(vm, id)).reason)
        assertEquals(shown, VmHarness.ownState(vm).userMessages)
        assertNull(VmHarness.ownState(vm).activeRecipeId)
    }

    // ── A remote's plain starts (X61) ──

    /** A remote's plain [method] start ([state] for a machineState one), tapped [agoMs] ago on this hub's clock. */
    private fun plainStart(vm: MainViewModel, method: String, state: String?, agoMs: Long = 0): CommandOutcome = VmHarness.onMain("$method $state") {
        val at = SystemClock.elapsedRealtime() - agoMs
        VmHarness.proxyController(vm).handleRelayedControl(method, if (state == null) "$at" else "$state,$at", "remote-1", "Example phone")
    }

    private val plainStarts = listOf("startShot" to null, "machineState" to "STEAM", "machineState" to "HOT_WATER")

    /** X61 through this hub's own wiring: a remote's Coffee, Steam and Hot
     *  water are refused while its recipe runs or is paused, and once late;
     *  an armed recipe refuses none. */
    @Test
    fun `a remote's plain start waits for no running recipe, and none comes late`() {
        val vm = hub()
        VmHarness.advance(5_000) // a tap 3.5 s ago is on the clock
        for ((method, state) in plainStarts) {
            assertEquals(CommandOutcome.Refused("That tap came too late"), plainStart(vm, method, state, agoMs = 3_500), "$method $state")
        }
        assertEquals(CommandOutcome.Accepted, pick(vm, recipe(vm, "white", listOf(instruction))))
        assertEquals(RunPhase.Armed, run(vm)?.phase)
        val armed = plainStart(vm, "machineState", "HOT_WATER")
        assertEquals(CommandOutcome.Accepted, armed, "an armed recipe refuses no plain start")
        assertEquals(CommandOutcome.Accepted, VmHarness.onMain("stop") { VmHarness.proxyController(vm).handleRelayedControl("machineState", "IDLE", "remote-1", "Example phone") })
        de1(vm, 2)

        val runId = assertNotNull(run(vm)?.runId)
        assertEquals(CommandOutcome.Accepted, tap(vm, "recipeStep", "$runId,s_cup00000,start"))
        assertEquals(RunPhase.Running, run(vm)?.phase)
        for ((method, state) in plainStarts) {
            assertEquals(CommandOutcome.Refused("Start it from the recipe"), plainStart(vm, method, state), "$method $state while running")
        }
        act(vm, RunActionKind.Pause)
        assertEquals(RunPhase.Paused, run(vm)?.phase)
        for ((method, state) in plainStarts) {
            assertEquals(CommandOutcome.Refused("Start it from the recipe"), plainStart(vm, method, state), "$method $state while paused")
        }
        assertFalse(VmHarness.ownState(vm).shotStarting, "no shot was started")
    }

    // ── Taps on the run (#860) ──

    private fun tap(vm: MainViewModel, method: String, args: String, agoMs: Long = 0): CommandOutcome = VmHarness.onMain("$method $args") {
        VmHarness.proxyController(vm).handleRelayedControl(method, "$args,${SystemClock.elapsedRealtime() - agoMs}", "remote-1", "Example phone")
    }

    /** A remote brews the recipe from its first step to its end: each tap acts once, on the step it names. */
    @Test
    fun `a remote's taps move the run, and one on a step since left changes nothing`() {
        val vm = hub()
        assertEquals(CommandOutcome.Accepted, pick(vm, recipe(vm, "white", listOf(instruction, pour))))
        val runId = assertNotNull(run(vm)?.runId)
        assertEquals(CommandOutcome.Accepted, tap(vm, "recipeStep", "$runId,s_cup00000,start"))
        assertEquals(RunPhase.Running to "s_cup00000", run(vm)?.let { it.phase to it.current })
        assertEquals(CommandOutcome.Accepted, tap(vm, "recipeStep", "$runId,s_cup00000,next"))
        assertEquals("s_pour0000", run(vm)?.current)

        // Tapped twice, or made on a run since replaced.
        for (stale in listOf("$runId,s_cup00000,next", "$runId,s_cup00000,skip", "run:other,s_pour0000,next")) {
            assertEquals("That has already moved on", assertIs<CommandOutcome.Refused>(tap(vm, "recipeStep", stale)).reason)
        }
        assertEquals("That has already moved on", assertIs<CommandOutcome.Refused>(tap(vm, "endRecipe", "$runId,s_cup00000")).reason)
        // On the right step, but held back by the link.
        VmHarness.advance(5_000)
        assertEquals("That tap came too late", assertIs<CommandOutcome.Refused>(tap(vm, "recipeStep", "$runId,s_pour0000,skip", agoMs = 4_000)).reason)
        assertEquals(RunPhase.Running to "s_pour0000", run(vm)?.let { it.phase to it.current })

        assertEquals(CommandOutcome.Accepted, tap(vm, "recipeStep", "$runId,s_pour0000,skip"))
        assertEquals("s_shot0000", run(vm)?.current)
        assertEquals(false, VmHarness.ownState(vm).shotStarting, "reaching a shot never starts it")
        assertEquals(emptyList(), VmHarness.ownState(vm).userMessages.filter { "Example phone" in it }, "the run shows these itself")
        assertEquals(CommandOutcome.Accepted, tap(vm, "endRecipe", "$runId,s_shot0000"))
        assertTrue(VmHarness.ownState(vm).userMessages.any { it == "Example phone ended the recipe" }, "${VmHarness.ownState(vm).userMessages}")
        assertTrue(run(vm).let { it?.runId != runId || it.phase == RunPhase.Ended }, "${run(vm)}")
    }

    /** A machine step's start is the step's own flow, under the hub's rules. */
    @Test
    fun `a remote starts the step's flow, not over another one`() {
        val vm = hub()
        assertEquals(CommandOutcome.Accepted, pick(vm, recipe(vm, "white", listOf(instruction))))
        val runId = assertNotNull(run(vm)?.runId)
        tap(vm, "recipeStep", "$runId,s_cup00000,start")
        assertIs<CommandOutcome.Refused>(tap(vm, "recipeStep", "$runId,s_cup00000,startMachine"), "a hand step runs no flow")
        tap(vm, "recipeStep", "$runId,s_cup00000,next")
        // Not known to start from the app: nobody here may be at the machine. The remote isn't offered it either.
        assertEquals(StartPolicy.Unknown, policySent(vm))
        assertEquals("Start this step at the DE1", assertIs<CommandOutcome.Refused>(tap(vm, "recipeStep", "$runId,s_shot0000,startMachine")).reason)
        assertEquals(false, VmHarness.ownState(vm).shotStarting)
        VmHarness.appStart(vm)
        assertEquals(StartPolicy.AppStart, policySent(vm))
        de1(vm, 5)
        assertEquals("Finish steaming first", assertIs<CommandOutcome.Refused>(tap(vm, "recipeStep", "$runId,s_shot0000,startMachine")).reason)
        assertEquals(false, VmHarness.ownState(vm).shotStarting)
        de1(vm, 2)
        assertEquals(CommandOutcome.Accepted, tap(vm, "recipeStep", "$runId,s_shot0000,startMachine"))
        VmHarness.idleUntil("the hub's shot start") { VmHarness.ownState(vm).shotStarting }
        assertTrue(VmHarness.ownState(vm).userMessages.any { it == "Example phone started a shot" }, "${VmHarness.ownState(vm).userMessages}")
        // Tapped again: the first one is on its way.
        assertEquals("It\u2019s already starting", assertIs<CommandOutcome.Refused>(tap(vm, "recipeStep", "$runId,s_shot0000,startMachine")).reason)
        // The same remote's Stop drops the start the hub still holds.
        assertEquals(CommandOutcome.Accepted, VmHarness.onMain("Stop") { VmHarness.proxyController(vm).handleRelayedControl("machineState", "IDLE", "remote-1", "Example phone") })
        VmHarness.idleUntil("the start dropped") { !VmHarness.ownState(vm).shotStarting }
    }

    /** A link to this hub, served as a remote's session is; [replies] collects its answers. */
    private class Link(val scope: CoroutineScope, val client: coffee.crema.ble.proxy.FrameLink, val replies: CopyOnWriteArrayList<Frame>)

    private fun link(vm: MainViewModel): Link {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
        val replies = CopyOnWriteArrayList<Frame>()
        val (client, server) = CodecFrameLink.pair(scope)
        val relay = assertNotNull(VmHarness.proxyController(vm).relayHub)
        scope.launch { relay.serve(server, TEST_PEER) }
        scope.launch { client.incoming().collect { f -> if (f is Frame.ControlOk || f is Frame.ControlErr) replies += f } }
        VmHarness.idle()
        return Link(scope, client, replies)
    }

    private fun send(link: Link, vararg frames: Frame.Control) {
        link.scope.launch { frames.forEach { link.client.send(it) } }
        VmHarness.idle()
    }

    /** With the store held, as a save holding it would. */
    private fun <T> storeHeld(block: () -> T): T {
        assertTrue(StoreLock.mutex.tryLock(), "the store is free to hold")
        try {
            return block()
        } finally {
            StoreLock.mutex.unlock()
        }
    }

    private fun armedAndBegun(vm: MainViewModel): String {
        assertEquals(CommandOutcome.Accepted, pick(vm, recipe(vm, "white", listOf(instruction))))
        val runId = assertNotNull(run(vm)?.runId)
        tap(vm, "recipeStep", "$runId,s_cup00000,start")
        return runId
    }

    /** A Stop never waits behind a tap the store holds up: the tap is given up at once, and never acts later. */
    @Test
    fun `a stop goes straight past a tap the store holds up`() {
        val vm = hub()
        val runId = armedAndBegun(vm)
        val link = link(vm)
        try {
            storeHeld {
                send(link, Frame.Control(1, "recipeStep", "$runId,s_cup00000,next,${SystemClock.elapsedRealtime()}"), Frame.Control(2, "machineState", "IDLE"))
                // No time passes: the Stop is answered without the tap's wait.
                VmHarness.idleUntil("both answers, with the store still held") { link.replies.size == 2 }
                assertEquals(HUB_RECIPE_BUSY, assertIs<Frame.ControlErr>(link.replies[0]).reason)
                assertIs<Frame.ControlOk>(link.replies[1])
            }
            VmHarness.idleUntil("the given-up tap to end") { !VmHarness.ownState(vm).recipeRun.busy }
            repeat(10) { VmHarness.advance(100); Thread.sleep(5) } // sleep-ok: proves nothing acts later; there is no state to wait for
            assertEquals("s_cup00000", run(vm)?.current, "never acts later")
            // Nothing is stuck: the next tap is taken.
            assertEquals(CommandOutcome.Accepted, tap(vm, "recipeStep", "$runId,s_cup00000,next"))
        } finally {
            link.scope.cancel()
        }
    }

    /** A remote that goes takes its taps with it: the one waiting for the store, and the ones behind it. */
    @Test
    fun `taps from a remote that has gone never act`() {
        val vm = hub()
        val runId = armedAndBegun(vm)
        val link = link(vm)
        try {
            storeHeld {
                val now = SystemClock.elapsedRealtime()
                send(link, Frame.Control(1, "recipeStep", "$runId,s_cup00000,next,$now"), Frame.Control(2, "endRecipe", "$runId,s_cup00000,$now"))
                link.scope.launch { link.client.close() }
                VmHarness.idle()
            }
            VmHarness.idleUntil("the given-up tap to end") { !VmHarness.ownState(vm).recipeRun.busy }
            repeat(10) { VmHarness.advance(100); Thread.sleep(5) } // sleep-ok: proves nothing acts later; there is no state to wait for
            assertEquals(RunPhase.Running to "s_cup00000", run(vm)?.let { it.phase to it.current })
        } finally {
            link.scope.cancel()
        }
    }

    /** A tap's age counts the time it waited for the store here, whatever the core's clock last read. */
    @Test
    fun `a tap that waited for the store until too late is refused`() {
        val vm = hub()
        val runId = armedAndBegun(vm)
        VmHarness.advance(5_000)
        val link = link(vm)
        try {
            storeHeld {
                send(link, Frame.Control(1, "recipeStep", "$runId,s_cup00000,next,${SystemClock.elapsedRealtime() - 2_900}"))
                VmHarness.advance(300)
            }
            VmHarness.idleUntil("its answer") { link.replies.size == 1 }
            assertEquals("That tap came too late", assertIs<Frame.ControlErr>(link.replies[0]).reason)
            assertEquals("s_cup00000", run(vm)?.current)
        } finally {
            link.scope.cancel()
        }
    }

    /** This hub says it takes a remote's taps on its run. */
    @Test
    fun `the hub says it takes taps on its run`() {
        val vm = hub()
        assertEquals(true, coreJson.decodeFromString(ConfigSnapshot.serializer(), VmHarness.remoteConfig(vm).configSnapshotJson()).recipeTaps)
    }

}
