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
import coffee.crema.profiles.toEdit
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
import kotlin.test.assertNotEquals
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

    /** #1323: a remote may have been told that the recipe ended, so it hears that its record is lost too. */
    @Test
    fun `a record the store refuses is said here and on the remotes, once`() {
        val vm = hub()
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
        val heard = CopyOnWriteArrayList<String>()
        try {
            val (client, server) = CodecFrameLink.pair(scope)
            val relay = assertNotNull(VmHarness.proxyController(vm).relayHub)
            scope.launch { relay.serve(server, TEST_PEER) }
            scope.launch { client.incoming().collect { f -> if (f is Frame.Event) heard += f.text } }
            VmHarness.idleUntil("the remote") { relay.remotes().isNotEmpty() }
            assertEquals(CommandOutcome.Accepted, pick(vm, recipe(vm, "white", listOf(instruction))))
            act(vm, RunActionKind.Start)
            coffee.crema.history.RecipeEntryCut.refuseForTest = {
                it["closed_run_json"].let { run -> run != null && run != kotlinx.serialization.json.JsonNull }
            }
            act(vm, RunActionKind.End)
            val line = "The recipe\u2019s record couldn\u2019t be saved"
            VmHarness.idleUntil("the note") { heard.isNotEmpty() }
            VmHarness.idle()
            assertEquals(listOf(line), heard.toList())
            assertEquals(1, VmHarness.log(vm).count { line in it })
        } finally {
            coffee.crema.history.RecipeEntryCut.refuseForTest = { false }
            scope.cancel()
        }
    }

    /** Hot water with no recipe picked: a remote gets its amount about each second while it pours, once more when it ends, then nothing. */
    @Test
    fun `hot water's amount reaches the remotes while it pours, with no recipe picked`() {
        val vm = hub()
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
        val got = CopyOnWriteArrayList<Pair<Long, coffee.crema.core.WaterPourView?>>()
        var ticks = 0
        fun de1(source: NotificationSource, bytes: ByteArray) {
            VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onNotification(source, bytes, SystemClock.elapsedRealtime().toULong()))
            VmHarness.drainCoreLane(vm)
            VmHarness.idle()
        }
        // 2 ml/s, every quarter second: the DE1's own clock counts half mains cycles.
        fun pourFor(quarters: Int) = repeat(quarters) {
            ticks += 30
            val b = ByteArray(19)
            b[0] = (ticks shr 8).toByte(); b[1] = ticks.toByte()
            b[2] = 0x10
            b[4] = 0x20
            de1(NotificationSource.DE1_SHOT_SAMPLE, b)
            VmHarness.advance(250)
        }
        try {
            val (client, server) = CodecFrameLink.pair(scope)
            val relay = assertNotNull(VmHarness.proxyController(vm).relayHub)
            scope.launch { relay.serve(server, TEST_PEER) }
            scope.launch {
                client.incoming().collect { f ->
                    if (f is Frame.Config) got += SystemClock.elapsedRealtime() to readHubRecipes(coreJson.decodeFromString(ConfigSnapshot.serializer(), f.json))?.waterPour
                }
            }
            VmHarness.idleUntil("the remote") { relay.remotes().isNotEmpty() }
            repeat(8) { VmHarness.advance(250) }
            assertNull(VmHarness.ownState(vm).activeRecipeId)
            got.clear()
            de1(NotificationSource.DE1_STATE, byteArrayOf(6, 5))
            pourFor(40)
            VmHarness.idleUntil("the pushes") { got.size >= 8 }
            assertTrue(got.size in 8..12, "about one a second: ${got.size} in 10 s")
            val amounts = got.mapNotNull { it.second?.addedG }
            assertEquals(amounts.sorted(), amounts)
            assertTrue(amounts.distinct().size >= 6, "the amount moves: $amounts")
            assertTrue(amounts.last() > 12f, "$amounts")
            // It ends: once more, with none, and then nothing is sent.
            got.clear()
            de1(NotificationSource.DE1_STATE, byteArrayOf(2, 0))
            VmHarness.idleUntil("the end") { VmHarness.advance(50); got.isNotEmpty() && got.last().second == null }
            repeat(4) { VmHarness.advance(250) }
            val settled = got.size
            repeat(40) { VmHarness.advance(250) }
            assertEquals(settled, got.size, "nothing pours")
        } finally {
            scope.cancel()
        }
    }

    /** A paired remote gets a snapshot for each change it shows, and none for a run that only goes on. */
    @Test
    fun `a change to the run or the lock is pushed to the remotes`() {
        val vm = hub()
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
        val got = CopyOnWriteArrayList<RecipeRelayFields?>()
        val snapshots = CopyOnWriteArrayList<ConfigSnapshot>()
        try {
            val (client, server) = CodecFrameLink.pair(scope)
            val relay = assertNotNull(VmHarness.proxyController(vm).relayHub)
            scope.launch { relay.serve(server, TEST_PEER) }
            scope.launch {
                client.incoming().collect { f ->
                    if (f is Frame.Config) {
                        val cfg = coreJson.decodeFromString(ConfigSnapshot.serializer(), f.json)
                        got += readHubRecipes(cfg)
                        snapshots += cfg
                    }
                }
            }
            val id = recipe(vm, "white", listOf(instruction))
            VmHarness.idleUntil("the menu") { VmHarness.advance(50); got.lastOrNull()?.recipeMenu?.map { it.id } == listOf(id) }
            assertEquals(CommandOutcome.Accepted, pick(vm, id))
            VmHarness.idleUntil("the armed run") { VmHarness.advance(50); got.last()?.recipeRun?.phase == RunPhase.Armed }
            act(vm, RunActionKind.Start)
            // Another change's push, before the run's own: it has the run in it.
            VmHarness.onMain("a push") { VmHarness.proxyController(vm).pushConfig() }
            VmHarness.idleUntil("the run and its lock") { VmHarness.advance(50); got.last()?.let { it.recipeRun?.phase == RunPhase.Running && it.pickLock != null } == true }
            // The pick's own last changes: the recipe's 36 g cup, which the core
            // takes up a moment after the pick, and the hot water that follows it.
            VmHarness.idleUntil("the recipe's cup") {
                VmHarness.advance(50)
                snapshots.last().let { it.cup?.resolved?.yieldG?.value == 36f && it.hotWaterTarget?.basisG == 36f }
            }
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

    private fun profilePick(vm: MainViewModel, id: String): CommandOutcome =
        VmHarness.onMain("the profile $id") { VmHarness.proxyController(vm).handleRelayedControl("setActiveProfile", id, "remote-1", "Example phone") }

    private fun otherProfile(vm: MainViewModel) = VmHarness.ownState(vm).let { s -> s.profiles.last { it.id != s.activeProfileId }.id }

    /** A shot from the group head, kept. */
    private fun shot(vm: MainViewModel) {
        de1(vm, 4)
        fun feed(source: NotificationSource, bytes: ByteArray) {
            val now = SystemClock.elapsedRealtime().toULong()
            VmHarness.bridge(vm).setWallClock(now, System.currentTimeMillis().toULong())
            VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onNotification(source, bytes, now))
            VmHarness.drainCoreLane(vm)
            VmHarness.idle()
        }
        feed(NotificationSource.DE1_STATE, byteArrayOf(4, 5))
        repeat(60) {
            VmHarness.advance(200)
            feed(NotificationSource.DE1_SHOT_SAMPLE, byteArrayOf(0x12, 0x34, 0x90.toByte(), 0, 0x28, 0, 0x5c, 0x80.toByte(), 0, 0x58, 0, 0x5a, 0, 0x5d, 0, 0x60, 0x40, 3, 0x96.toByte()))
        }
        feed(NotificationSource.DE1_STATE, byteArrayOf(2, 0))
        VmHarness.advance(8_000)
    }

    /** #1286: the recipe a remote armed is left when this hub picks another, so the next shot is a plain one. */
    @Test
    fun `a recipe a remote armed is left by a pick here, and a group-head shot after it is a plain shot`() {
        val vm = hub()
        val first = recipe(vm, "first")
        val second = recipe(vm, "second")
        assertEquals(CommandOutcome.Accepted, pick(vm, first))
        assertEquals(RunPhase.Armed, sent(vm)?.recipeRun?.phase)

        assertTrue(VmHarness.onMain("the hub's pick") { vm.pickRecipe(second) })
        VmHarness.idle()
        assertEquals(second, VmHarness.ownState(vm).activeRecipeId)
        assertFalse(VmHarness.ownState(vm).recipeRun.armedOrLive, "left, not only hidden")
        assertFalse(runArmedOrLive(sent(vm)?.recipeRun), "for the remotes too")

        shot(vm)
        VmHarness.idleUntil("the shot in History") { VmHarness.rows(vm).isNotEmpty() && VmHarness.library(vm).recipeInputSettled }
        assertNull(VmHarness.rows(vm).single().run, "no recipe made it")
    }

    /** X69, question 5: Brew shows the profile a remote picked, though it showed a recipe. */
    @Test
    fun `a remote's profile pick leaves the armed recipe and is what Brew shows`() {
        val vm = hub()
        assertEquals(CommandOutcome.Accepted, pick(vm, recipe(vm, "white")))
        val other = otherProfile(vm)
        assertEquals(CommandOutcome.Accepted, profilePick(vm, other))
        VmHarness.idle()
        val own = VmHarness.ownState(vm)
        assertEquals(null to other, own.activeRecipeId to own.activeProfileId)
        assertFalse(own.inManualMode())
        assertFalse(own.recipeRun.armedOrLive)
        assertNull(own.recipePickUndo, "the remote's pick has no Undo here")
        VmHarness.idleUntil("written") { VmHarness.library(vm).recipeInputSettled }
        assertTrue(VmHarness.rows(vm).isEmpty(), "nothing was made")
    }

    /** #1307: a remote's bag leaves the armed recipe its profile, and the remote is told so. */
    @Test
    fun `a remote's bag pick keeps the armed recipe and its profile`() {
        val vm = hub()
        val other = otherProfile(vm)
        vm.startNewBean()
        val bag = assertNotNull(VmHarness.ownState(vm).editingBeanId)
        vm.updateBean(bag, "") { it.copy(name = "Bag b", linkedProfileId = other) }
        VmHarness.idle()
        val id = recipe(vm, "white")
        assertEquals(CommandOutcome.Accepted, pick(vm, id))
        val (runId, profile) = run(vm)?.runId to VmHarness.ownState(vm).activeProfileId
        VmHarness.idleUntil("the library takes writes") { VmHarness.library(vm).recipeInputSettled && VmHarness.bridge(vm).recipeWaiting() == 0u }

        val outcome = VmHarness.onMain("the bag") { VmHarness.proxyController(vm).handleRelayedControl("setActiveBean", bag, "remote-1", "Example phone") }
        VmHarness.idle()
        val own = VmHarness.ownState(vm)
        val linked = own.profiles.first { it.id == other }.name
        assertEquals(
            listOf("Recipe keeps its profile \u2014 \u201c$linked\u201d not loaded"),
            assertIs<CommandOutcome.BagPicked>(outcome).selection.notices.orEmpty().map { it.text },
        )
        assertEquals(Triple(bag, id, profile), Triple(own.activeBeanId, own.activeRecipeId, own.activeProfileId))
        assertEquals(runId to RunPhase.Armed, run(vm)?.let { it.runId to it.phase })
    }

    @Test
    fun `a remote's profile pick is refused with the core's words while a recipe is in progress or the machine runs`() {
        val vm = hub()
        val first = recipe(vm, "first", listOf(instruction))
        assertEquals(CommandOutcome.Accepted, pick(vm, first))
        act(vm, RunActionKind.Start)
        act(vm, RunActionKind.Next)
        val before = VmHarness.ownState(vm).let { Triple(it.activeRecipeId, it.activeProfileId, it.recipeRun.view?.runId) }
        val other = otherProfile(vm)
        assertEquals(CommandOutcome.Refused("Finish the current brew first"), profilePick(vm, other))
        de1(vm, 5)
        assertEquals(CommandOutcome.Refused("Finish steaming first"), profilePick(vm, other))
        assertEquals(before, VmHarness.ownState(vm).let { Triple(it.activeRecipeId, it.activeProfileId, it.recipeRun.view?.runId) })
        assertTrue(VmHarness.ownState(vm).recipeRun.live)
    }

    /** The Undo of a pick here is older than what a remote armed since: it changes nothing. */
    /** A home automation hub's pick (#1322), as its MQTT command reaches the session. */
    private fun hubPick(vm: MainViewModel, id: String, authorized: () -> Boolean = { true }): String? =
        VmHarness.onMain("the hub's pick") { vm.mqttPort.pickProfile(id, authorized) }

    @Test
    fun `a home automation pick leaves an armed recipe, is what Brew shows, and starts nothing`() {
        val vm = hub()
        assertEquals(CommandOutcome.Accepted, pick(vm, recipe(vm, "white")))
        val other = otherProfile(vm)
        assertNull(hubPick(vm, other))
        VmHarness.idle()
        val own = VmHarness.ownState(vm)
        assertEquals(null to other, own.activeRecipeId to own.activeProfileId)
        assertFalse(own.recipeRun.armedOrLive)
        assertFalse(own.shotStarting)
        assertNull(own.recipePickUndo, "nobody here to undo it")
    }

    @Test
    fun `a home automation pick changes nothing while a recipe is in progress, the machine runs, or commands are off`() {
        val vm = hub()
        val first = recipe(vm, "first", listOf(instruction))
        assertEquals(CommandOutcome.Accepted, pick(vm, first))
        val other = otherProfile(vm)
        fun now() = VmHarness.ownState(vm).let { listOf(it.activeRecipeId, it.activeProfileId, run(vm)?.runId, run(vm)?.phase) }
        val armed = now()
        assertEquals("Commands are off in Crema", hubPick(vm, other) { false })
        assertEquals("That profile is gone", hubPick(vm, "profile:gone"))
        assertEquals(armed, now())

        act(vm, RunActionKind.Start)
        act(vm, RunActionKind.Next)
        val between = now()
        assertEquals("Finish the current brew first", hubPick(vm, other))
        assertEquals(between, now())

        act(vm, RunActionKind.End)
        de1(vm, 6)
        val water = now()
        assertEquals("Finish the hot water first", hubPick(vm, other))
        assertEquals(water, now())
    }

    @Test
    fun `a home automation hub is offered the pinned profiles, not the hidden ones, and told which are custom`() {
        val vm = hub()
        val profiles = VmHarness.ownState(vm).profiles
        assertEquals(profiles.filter { it.pinned }.map { it.id }, vm.mqttPort.menus().profiles.map { it.id })
        val one = profiles.first { !it.pinned }
        VmHarness.onMain("the pin") { vm.togglePinProfile(one.id) }
        fun offered(id: String) = vm.mqttPort.menus().profiles.singleOrNull { it.id == id }
        VmHarness.idleUntil("pinned") { offered(one.id) != null }
        assertEquals(one.name to false, offered(one.id)?.let { it.name to it.custom })

        // The user's own copy, of the same name.
        VmHarness.onMain("a copy") { vm.duplicateProfile(one.id, coffee.crema.core.SaveOrigin.Library) }
        val copy = assertNotNull(VmHarness.ownState(vm).editingProfileId)
        VmHarness.onMain("its save") {
            vm.saveProfile(
                id = copy, name = one.name, roast = one.roast, tags = one.tags, pinned = true, notes = one.notes,
                author = one.author, beverageType = one.beverageType, dose = 18f, yieldOut = 36f, brewTemp = one.brewTemp,
                maxTotalVolumeMl = one.maxTotalVolumeMl, preinfuseStepCount = one.preinfuseStepCount,
                tankTemperatureC = one.tankTemperatureC, segments = one.segments.map { it.toEdit(one.brewTemp) },
            )
        }
        VmHarness.idleUntil("the copy pinned") { offered(copy) != null }
        assertEquals(one.name to true, offered(copy)?.let { it.name to it.custom })

        VmHarness.onMain("the hide") { vm.archiveBuiltinProfile(one.id) }
        VmHarness.idleUntil("hidden") { one.id in VmHarness.ownState(vm).hiddenProfileIds }
        assertTrue(VmHarness.ownState(vm).profiles.first { it.id == one.id }.pinned, "it keeps its pin")
        assertNull(offered(one.id))
    }

    /** A home automation hub's recipe pick (#865), as its MQTT command reaches the session. */
    private fun hubArm(vm: MainViewModel, id: String, authorized: () -> Boolean = { true }): String? =
        VmHarness.onMain("the hub's recipe") { vm.mqttPort.armRecipe(id, authorized) }.also { VmHarness.idle() }

    private fun recipeOnBrew(vm: MainViewModel) = VmHarness.ownState(vm).let { listOf(it.activeRecipeId, it.activeProfileId, run(vm)?.runId, run(vm)?.phase) }

    @Test
    fun `a hub arms a pinned recipe, says so on the card, and starts nothing`() {
        val vm = hub()
        val byHand = recipe(vm, "v60", listOf(pour), byHand = true)
        val id = recipe(vm, "white")
        assertEquals(listOf(id), vm.mqttPort.menus().recipes.map { it.id }, "only the pinned recipes that need the DE1")
        val profile = VmHarness.ownState(vm).activeProfileId
        val armedAs = { vm.mqttPort.inputs(0, true, null).recipe }
        assertNull(armedAs()?.name)

        assertNull(hubArm(vm, id))
        assertEquals(listOf(id, profile, run(vm)?.runId, RunPhase.Armed), recipeOnBrew(vm))
        assertEquals(coffee.crema.core.HeadlessSource.Mqtt, run(vm)?.armedBy)
        assertEquals("Armed over MQTT", coffee.crema.ui.brewlog.armedOver(VmHarness.ownState(vm).recipeRun, id))
        assertNull(coffee.crema.ui.brewlog.armedOver(VmHarness.ownState(vm).recipeRun, byHand))
        assertEquals("Example white", armedAs()?.name)
        assertFalse(VmHarness.ownState(vm).shotStarting)

        // Undo: disarmed, and Brew as it was. It arms nothing.
        VmHarness.onMain("Undo") { vm.undoHubRecipe() }
        VmHarness.idle()
        assertEquals(null to profile, VmHarness.ownState(vm).let { it.activeRecipeId to it.activeProfileId })
        assertFalse(VmHarness.ownState(vm).recipeRun.armedOrLive)
        assertNull(VmHarness.ownState(vm).recipeRun.headlessUndo)
    }

    @Test
    fun `an Undo of a hub's recipe shows the recipe before it, and is gone once it starts`() {
        val vm = hub()
        val first = recipe(vm, "first", listOf(instruction))
        val second = recipe(vm, "second", listOf(instruction))
        assertEquals(CommandOutcome.Accepted, pick(vm, first))
        assertNull(hubArm(vm, second))
        VmHarness.onMain("Undo") { vm.undoHubRecipe() }
        VmHarness.idle()
        assertEquals(first, VmHarness.ownState(vm).activeRecipeId)
        assertFalse(VmHarness.ownState(vm).recipeRun.armedOrLive, "Undo arms nothing")

        assertNull(hubArm(vm, second))
        act(vm, RunActionKind.Start)
        val started = recipeOnBrew(vm)
        assertNull(coffee.crema.ui.brewlog.armedOver(VmHarness.ownState(vm).recipeRun, second))
        VmHarness.onMain("a late Undo") { vm.undoHubRecipe() }
        VmHarness.idle()
        assertEquals(started, recipeOnBrew(vm))
    }

    /** The profile the DE1 is to hold, by the core's fingerprint. */
    private fun toHold(vm: MainViewModel) =
        coreJson.decodeFromString(coffee.crema.core.ProfileSyncStatus.serializer(), VmHarness.bridge(vm).profileSyncStatus()).desired

    @Test
    fun `an Undo of a hub's recipe puts back the profile its shot replaced`() {
        val vm = hub()
        val id = recipe(vm, "white")
        // Not the recipe's own.
        val mine = VmHarness.ownState(vm).profiles.last().id
        VmHarness.onMain("my profile") { vm.pickProfile(mine) }
        VmHarness.drainCoreLane(vm)
        val held = assertNotNull(toHold(vm))

        assertNull(hubArm(vm, id))
        VmHarness.advanceUntil("the core prepares the recipe's shot") { VmHarness.drainCoreLane(vm); toHold(vm) != held }
        VmHarness.idleUntil("Brew names the recipe's profile") { VmHarness.ownState(vm).activeProfileId != mine }
        VmHarness.onMain("Undo") { vm.undoHubRecipe() }
        VmHarness.advanceUntil("my profile is the DE1's again") { VmHarness.drainCoreLane(vm); toHold(vm) == held }
        assertEquals(null to mine, VmHarness.ownState(vm).let { it.activeRecipeId to it.activeProfileId })
        assertFalse(VmHarness.ownState(vm).recipeRun.armedOrLive)
    }

    @Test
    fun `a pick here of the recipe a hub armed ends that hub's Undo`() {
        val vm = hub()
        val id = recipe(vm, "white")
        assertNull(hubArm(vm, id))
        assertNotNull(VmHarness.ownState(vm).recipeRun.headlessUndo)
        assertTrue(VmHarness.onMain("the same recipe") { vm.pickRecipe(id) })
        VmHarness.idle()
        val picked = recipeOnBrew(vm)
        assertEquals(listOf(id, RunPhase.Armed), listOf(picked[0], picked[3]))
        assertNull(VmHarness.ownState(vm).recipeRun.headlessUndo)
        VmHarness.onMain("a late Undo") { vm.undoHubRecipe() }
        VmHarness.idle()
        assertEquals(picked, recipeOnBrew(vm))
    }

    @Test
    fun `a remote's pick of the recipe a hub armed ends that hub's Undo`() {
        val vm = hub()
        val id = recipe(vm, "white")
        assertNull(hubArm(vm, id))
        assertNotNull(VmHarness.ownState(vm).recipeRun.headlessUndo)
        assertEquals(CommandOutcome.Accepted, pick(vm, id))
        val picked = recipeOnBrew(vm)
        assertEquals(listOf(id, RunPhase.Armed), listOf(picked[0], picked[3]))
        // The card offers the Undo only for the run it names.
        val now = VmHarness.ownState(vm).recipeRun
        assertNotEquals(now.view?.runId, now.headlessUndo)
        VmHarness.onMain("a late Undo") { vm.undoHubRecipe() }
        VmHarness.idle()
        assertEquals(picked, recipeOnBrew(vm))
    }

    @Test
    fun `a hub's recipe changes nothing while a recipe is in progress, the machine runs, or commands are off`() {
        val vm = hub()
        val first = recipe(vm, "first", listOf(instruction))
        val other = recipe(vm, "other")
        assertEquals(CommandOutcome.Accepted, pick(vm, first))
        val armed = recipeOnBrew(vm)
        assertEquals("Commands are off in Crema", hubArm(vm, other) { false })
        // They go off while the arm waits its turn.
        var asked = 0
        assertEquals("Commands are off in Crema", hubArm(vm, other) { asked++ == 0 })
        assertNotNull(hubArm(vm, "recipe:gone"))
        assertEquals(armed, recipeOnBrew(vm))

        act(vm, RunActionKind.Start)
        act(vm, RunActionKind.Next)
        val between = recipeOnBrew(vm)
        assertNotNull(hubArm(vm, other))
        assertEquals(between, recipeOnBrew(vm))

        act(vm, RunActionKind.End)
        de1(vm, 5)
        val steaming = recipeOnBrew(vm)
        assertEquals("Finish steaming first", hubArm(vm, other))
        assertEquals(steaming, recipeOnBrew(vm))
    }

    /** #861: nobody at the app picked it. */
    @Test
    fun `a hub's recipe sets no grinder`() {
        val vm = hub()
        val motto = assertNotNull(vm.addGrinder("", "bookoo-motto-80"))
        VmHarness.onMain("the grinder") { vm.setActiveGrinder(motto.id) }
        val id = recipe(vm, "turbo", extra = """"grinderSettings":[{"grinderModel":"bookoo-motto-80","settings":{"grindRpm":1200}}],""")
        assertNull(hubArm(vm, id))
        VmHarness.drainCoreLane(vm)
        repeat(10) { VmHarness.advance(100) }
        assertNull(VmHarness.ownState(vm).recipeGrinderNote())
    }

    @Test
    fun `an Undo after a remote armed a recipe leaves that recipe alone`() {
        val vm = hub()
        val first = recipe(vm, "first")
        val second = recipe(vm, "second")
        assertEquals(CommandOutcome.Accepted, pick(vm, first))
        VmHarness.onMain("the hub's pick") { vm.pickProfile(otherProfile(vm)) }
        val seq = assertNotNull(VmHarness.ownState(vm).recipePickUndo).seq
        assertEquals(CommandOutcome.Accepted, pick(vm, second))
        // The armed recipe's own profile shows on Brew once the core has said so.
        VmHarness.settleCup(vm)
        val before = VmHarness.ownState(vm).let { Triple(it.activeRecipeId, it.activeProfileId, it.recipeRun.view?.runId) }
        VmHarness.onMain("Undo") { vm.undoRecipePick(seq) }
        VmHarness.idle()
        assertEquals(before, VmHarness.ownState(vm).let { Triple(it.activeRecipeId, it.activeProfileId, it.recipeRun.view?.runId) })
        assertEquals(RunPhase.Armed, run(vm)?.phase)
        assertEquals("Not undone: another recipe is ready", vm.ui.value.userMessages.last())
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

    /** The store is busy: a pick doesn't wait for it, and the same remote's Stop right after it is answered too (X66). */
    @Test
    fun `a pick goes through while the store is busy, and a Stop right after it too`() {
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
            storeHeld {
                scope.launch {
                    client.send(Frame.Control(1, "setActiveRecipe", id))
                    client.send(Frame.Control(2, "machineState", "IDLE"))
                }
                VmHarness.idle()
                // No time passes: neither waits for the store.
                VmHarness.idleUntil("both answers, with the store still held") { replies.size == 2 }
                assertIs<Frame.ControlOk>(replies[0])
                assertIs<Frame.ControlOk>(replies[1])
                assertNotNull(run(vm)?.runId, "armed at once")
            }
            // The arm is written once the store is free.
            VmHarness.idleUntil("the arm written") { VmHarness.library(vm).recipeInputSettled }
            assertNotNull(run(vm)?.runId)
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

    /** A remote's edit of the Steam step (#1207) is this cup's here, and the hub's own steam time stays. */
    @Test
    fun `a remote sets the steam step for this cup`() {
        val vm = hub()
        val steam = """{"id":"s_steam000","kind":"steam","milkG":130}"""
        assertEquals(CommandOutcome.Accepted, pick(vm, recipe(vm, "white", listOf(steam))))
        // The steam view the step is read into comes on the lane.
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
        val runId = assertNotNull(run(vm)?.runId)
        val own = VmHarness.ownState(vm).qcSteamTimeS
        // The card's view is read again on the core lane, after the answer.
        fun step() = VmHarness.settleCup(vm).let { VmHarness.ownState(vm).steamMilk.view?.step }
        assertEquals(true, coreJson.decodeFromString(ConfigSnapshot.serializer(), VmHarness.remoteConfig(vm).configSnapshotJson()).steamStepTaps)
        assertEquals(CommandOutcome.Accepted, tap(vm, "setSteamStep", "$runId,s_steam000,150g"))
        assertEquals(150f, step()?.setMilkG)
        assertEquals(CommandOutcome.Accepted, tap(vm, "setSteamStep", "$runId,s_steam000,25s"))
        assertEquals(null to 25f, step()?.let { it.setMilkG to it.setS })
        assertEquals("That has already moved on", assertIs<CommandOutcome.Refused>(tap(vm, "setSteamStep", "run:other,s_steam000,20s")).reason)
        VmHarness.advance(5_000)
        assertEquals("That tap came too late", assertIs<CommandOutcome.Refused>(tap(vm, "setSteamStep", "$runId,s_steam000,20s", agoMs = 4_000)).reason)
        assertEquals(25f, step()?.setS)
        assertEquals(CommandOutcome.Accepted, tap(vm, "setSteamStep", "$runId,s_steam000,reset"))
        assertNull(step()?.setS)
        assertEquals(own, VmHarness.ownState(vm).qcSteamTimeS)
        assertEquals(emptyList(), VmHarness.ownState(vm).userMessages.filter { "Example phone" in it }, "the card shows it itself")
    }

    /** A remote types the dose of the hub's hand brew while its machine step comes first (#1215). */
    @Test
    fun `a remote types the hand brew's dose for this cup`() {
        val vm = hub()
        val pour = """{"id":"s_pour0001","kind":"pour","target":{"mode":"total","g":250}}"""
        val id = recipe(vm, "white", listOf(pour), extra = """"brew":{"method":"v60","doseG":15,"water":{"mode":"grams","value":250}},""")
        assertEquals(CommandOutcome.Accepted, pick(vm, id))
        val runId = assertNotNull(run(vm)?.runId)
        val step = assertNotNull(run(vm)?.steps?.first()?.id)
        fun dose() = run(vm)?.brewDose?.let { it.g to it.waterG }
        assertEquals(15f to 250f, dose())
        assertEquals(CommandOutcome.Accepted, tap(vm, "setBrewDose", "$runId,$step,200"))
        assertEquals(20f to 333f, dose())
        assertEquals(CommandOutcome.Accepted, tap(vm, "setBrewDose", "$runId,$step,205keep"))
        assertEquals(20.5f to 250f, dose())
        assertEquals("That has already moved on", assertIs<CommandOutcome.Refused>(tap(vm, "setBrewDose", "run:other,$step,180")).reason)
        VmHarness.advance(5_000)
        assertEquals("That tap came too late", assertIs<CommandOutcome.Refused>(tap(vm, "setBrewDose", "$runId,$step,180", agoMs = 4_000)).reason)
        assertEquals(20.5f to 250f, dose())
        // The hub's own Brew shows it, and its Save would write it.
        VmHarness.settleCup(vm)
        assertEquals(20.5f, VmHarness.ownState(vm).brewDose()?.view?.g)
        assertNotNull(vm.cupView()?.brewItem)
        assertEquals(CommandOutcome.Accepted, tap(vm, "setBrewDose", "$runId,$step,reset"))
        assertEquals(15f to 250f, dose())
    }

    /** A remote changes the hub's shot for this cup (#1494), until the shot starts: then every way is refused in words. */
    @Test
    fun `a remote changes the recipe's shot for this cup, until it starts`() {
        val vm = hub()
        assertEquals(CommandOutcome.Accepted, pick(vm, recipe(vm, "white")))
        val runId = assertNotNull(run(vm)?.runId)
        fun shot() = VmHarness.settleCup(vm).let { run(vm)?.shot?.let { it.doseG to it.yieldG } }
        assertEquals(18f to 36f, shot())
        fun nameless(method: String, args: String) =
            VmHarness.onMain(method) { VmHarness.proxyController(vm).handleRelayedControl(method, args, "remote-1", "Example phone") }
        // One that names no recipe is refused: the remote may show another.
        for ((method, args) in listOf("adjustCup" to """{"dose":19.0}""", "resetCup" to "", "resetCup" to "dose")) {
            assertEquals("Change this cup on the recipe\u2019s card", assertIs<CommandOutcome.Refused>(nameless(method, args)).reason, "$method($args)")
        }
        for ((value, cup) in listOf("dose:190" to (19f to 38f), "reset" to (18f to 36f), "dose:200" to (20f to 40f), "keep" to (20f to 36f), "scale" to (20f to 40f))) {
            assertEquals(CommandOutcome.Accepted, tap(vm, "setShotStep", "$runId,s_shot0000,$value"), value)
            assertEquals(cup, shot(), value)
        }
        assertEquals("This cup \u00b7 20 g \u00b7 40 g", vm.cupView()?.chip)
        assertEquals("That has already moved on", assertIs<CommandOutcome.Refused>(tap(vm, "setShotStep", "run:other,s_shot0000,dose:190")).reason)

        de1(vm, 4)
        val locked = "The shot has started, so it can\u2019t change now"
        assertEquals(locked, assertIs<CommandOutcome.Refused>(tap(vm, "setShotStep", "$runId,s_shot0000,dose:190")).reason)
        for ((method, args) in listOf("adjustCup" to """{"dose":19.0}""", "resetCup" to "", "resetCup" to "dose")) {
            assertEquals(locked, assertIs<CommandOutcome.Refused>(nameless(method, args)).reason, "$method($args)")
        }
        assertEquals(20f to 40f, shot())
        // Here too: said, and nothing says that it was reset.
        vm.setCupValue(coffee.crema.core.CupField.Dose, 19.0); VmHarness.settleCup(vm); VmHarness.idle()
        assertEquals(locked, VmHarness.ownState(vm).userMessages.last())
        vm.resetAllCup(); VmHarness.settleCup(vm)
        assertNull(VmHarness.ownState(vm).cupResetUndo)
        assertEquals(20f to 40f, shot())
    }

    /** ↺ and its Undo (#1494): the choice to keep the yield comes back too, and once the shot
     *  began the Undo is refused in words. */
    @Test
    fun `a reset's Undo keeps the choice, and is refused once the shot began`() {
        val vm = hub()
        assertEquals(CommandOutcome.Accepted, pick(vm, recipe(vm, "white")))
        val runId = assertNotNull(run(vm)?.runId)
        fun shot() = VmHarness.settleCup(vm).let { run(vm)?.shot?.let { it.doseG to it.yieldG } }
        fun undo() { vm.undoCupReset(assertNotNull(VmHarness.ownState(vm).cupResetUndo).seq); VmHarness.settleCup(vm); VmHarness.idle() }
        for (value in listOf("dose:200", "keep")) assertEquals(CommandOutcome.Accepted, tap(vm, "setShotStep", "$runId,s_shot0000,$value"), value)
        assertEquals(20f to 36f, shot())
        fun resetDose() = vm.resetCupItem(assertNotNull(vm.cupView()).items.first { it.field == coffee.crema.core.CupField.Dose })
        resetDose()
        assertEquals(18f to 36f, shot())
        undo()
        assertEquals(20f to 36f, shot(), "not scaled to 40 g")
        assertNull(VmHarness.ownState(vm).cupResetUndo)

        resetDose()
        assertEquals(18f to 36f, shot())
        de1(vm, 4)
        undo()
        assertEquals(18f to 36f, shot(), "the shot that started")
        assertEquals("The shot has started, so it can\u2019t change now", VmHarness.ownState(vm).userMessages.last())
        assertNull(VmHarness.ownState(vm).cupResetUndo, "it has nothing to wait for")
    }

    /** Set before Start on a recipe only picked, the values are its own (#1490); another pick ends them, with Undo. */
    @Test
    fun `a picked recipe's shot changes before it is armed`() {
        val vm = hub()
        val id = recipe(vm, "white")
        val other = recipe(vm, "other")
        assertTrue(vm.pickRecipe(id)); VmHarness.idle(); VmHarness.settleCup(vm)
        fun shot(of: String) = vm.recipeReadyView(of)?.shot?.let { it.doseG to it.yieldG }
        VmHarness.idleUntil("the shot") { VmHarness.settleCup(vm); shot(id) != null }
        vm.setCupValue(coffee.crema.core.CupField.Dose, 20.0); VmHarness.settleCup(vm)
        assertEquals(20f to 40f, shot(id))
        assertTrue(vm.pickRecipe(other)); VmHarness.idle()
        VmHarness.idleUntil("the Undo") { VmHarness.settleCup(vm); VmHarness.ownState(vm).cupPickUndo != null }
        assertEquals(18f to 36f, shot(other))
        vm.undoCupPick(assertNotNull(VmHarness.ownState(vm).cupPickUndo).seq)
        VmHarness.idleUntil("the recipe back") { VmHarness.idle(); VmHarness.settleCup(vm); shot(id) == 20f to 40f }
        assertEquals(id, VmHarness.ownState(vm).selectedRecipeId())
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
        // What the route wrote before is written first.
        VmHarness.idleUntil("the store is free to hold") { StoreLock.mutex.tryLock() }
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

    /** A tap doesn't wait for a busy store (X66), and a Stop right after it is answered too. */
    @Test
    fun `a tap and a stop go through while the store is busy`() {
        val vm = hub()
        val runId = armedAndBegun(vm)
        val link = link(vm)
        try {
            storeHeld {
                send(link, Frame.Control(1, "recipeStep", "$runId,s_cup00000,next,${SystemClock.elapsedRealtime()}"), Frame.Control(2, "machineState", "IDLE"))
                // No time passes: neither waits for the store.
                VmHarness.idleUntil("both answers, with the store still held") { link.replies.size == 2 }
                assertIs<Frame.ControlOk>(link.replies[0])
                assertIs<Frame.ControlOk>(link.replies[1])
                assertTrue(run(vm)?.current != "s_cup00000", "the tap moved the run")
            }
            VmHarness.idleUntil("the tap written") { VmHarness.library(vm).recipeInputSettled }
        } finally {
            link.scope.cancel()
        }
    }

    /** #1261: a remote's Start, then its Stop, or its link gone, with the store
     *  held: the Start's request is out before the Stop's, and nothing goes
     *  out once the store is free. */
    @Test
    fun `nothing a remote started goes out after its Stop or its link's end, whatever the store does`() {
        val vm = hub()
        VmHarness.appStart(vm)
        for (stops in listOf(true, false)) {
            val water = """{"id":"s_water000","kind":"water","amount":{"mode":"grams","value":120}}"""
            assertEquals(CommandOutcome.Accepted, pick(vm, recipe(vm, if (stops) "stopped" else "gone", listOf(instruction, water))))
            val runId = assertNotNull(run(vm)?.runId)
            tap(vm, "recipeStep", "$runId,s_cup00000,start")
            assertEquals(CommandOutcome.Accepted, tap(vm, "recipeStep", "$runId,s_cup00000,next"))
            val asked = VmHarness.de1Requests(vm)
            val link = link(vm)
            try {
                storeHeld {
                    val start = Frame.Control(1, "recipeStep", "$runId,s_water000,startMachine,${SystemClock.elapsedRealtime()}")
                    if (stops) send(link, start, Frame.Control(2, "machineState", "IDLE")) else send(link, start)
                    VmHarness.idleUntil("the answers, with the store still held") { link.replies.size == if (stops) 2 else 1 }
                    link.replies.forEach { assertIs<Frame.ControlOk>(it) }
                    if (!stops) link.scope.launch { link.client.close() }
                    VmHarness.drainCoreLane(vm)
                    VmHarness.idleUntil("the DE1 asked: $asked") { asked.lastOrNull() == if (stops) 2 else 6 }
                }
                val before = asked.toList()
                VmHarness.idleUntil("all written") { VmHarness.library(vm).recipeInputSettled }
                VmHarness.advance(2_000)
                VmHarness.drainCoreLane(vm)
                VmHarness.idle()
                assertEquals(before, asked.toList(), "nothing more goes out")
            } finally {
                link.scope.cancel()
            }
            de1(vm, 2)
            act(vm, RunActionKind.End)
        }
    }

    /** #1259: history refuses a remote's End for good. The core had answered
     *  the tap; the run then comes back as history has it, and ends again. */
    @Test
    fun `an End history refuses for good brings the run back as saved`() {
        val vm = hub()
        val runId = armedAndBegun(vm)
        VmHarness.idleUntil("the arm and Start written") { VmHarness.library(vm).recipeInputSettled }
        try {
            coffee.crema.history.RecipeEntryCut.refuseForTest = { true }
            assertEquals(CommandOutcome.Accepted, tap(vm, "endRecipe", "$runId,s_cup00000"))
            VmHarness.idleUntil("the run back") { run(vm)?.let { it.runId == runId && it.phase == RunPhase.Running } == true }
        } finally {
            coffee.crema.history.RecipeEntryCut.refuseForTest = { false }
        }
        assertEquals(CommandOutcome.Accepted, tap(vm, "endRecipe", "$runId,s_cup00000"))
        VmHarness.idleUntil("written") { VmHarness.library(vm).recipeInputSettled }
        assertFalse(runLive(run(vm)), "ended")
    }

    /** A tap is judged on arrival, however long the store stays busy (X66). */
    @Test
    fun `a tap is applied on arrival while the store is busy`() {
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
            assertIs<Frame.ControlOk>(link.replies[0])
            assertTrue(run(vm)?.current != "s_cup00000", "the tap moved the run")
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
