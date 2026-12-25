package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import coffee.crema.ble.proxy.Golden
import coffee.crema.core.NotificationSource
import coffee.crema.core.RecipeRunView
import coffee.crema.core.RunActionKind
import coffee.crema.core.RunPhase
import coffee.crema.history.HistoryAuthority
import coffee.crema.history.HistoryStore
import coffee.crema.history.Stage2Rule
import coffee.crema.persist.SafeFile
import coffee.crema.settings.ConfigSnapshot
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.jsonObject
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
 * The recipe boot on a paired remote and on a replay (#860): both boot the
 * recipe runner, and neither opens a route, writes a capture nor keeps a
 * checkpoint. A device changes role without a restart, with a run in progress
 * on each side. Through the real view model, a relay hub and the host-built
 * core; the boot is the selector's own choice.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class RecipeRoleVmTest {
    @get:Rule val stage2 = Stage2Rule(enabled = true)
    private val store = ViewModelStore()
    private val fixture = RemoteFixture(store)

    @Before fun open() {
        SafeFile.openAllForTest()
        VmHarness.boot = null
    }

    @After fun close() {
        VmHarness.end(store)
        fixture.kill()
    }

    private fun own(vm: MainViewModel) = VmHarness.ownState(vm)
    private fun view(vm: MainViewModel) = own(vm).recipeRun.view
    private fun routeOpen(vm: MainViewModel) = VmHarness.library(vm).recipeRouteReadyNow

    private fun startRemote(keepLibrary: Boolean = false): MainViewModel = fixture.start(keepLibrary = keepLibrary).also { vm ->
        VmHarness.idleUntil("the boot") { own(vm).recipeRun.boot != null }
        VmHarness.idle()
    }

    private val fields = coreJson.parseToJsonElement(Golden.require("config-snapshot/recipe-fields.json")).jsonObject

    /** The hub with its recipe run in progress. */
    private val hubRunning: ConfigSnapshot = RemoteFixture.S.copy(recipeMenu = fields["recipeMenu"], recipeRun = fields["recipeRun"])

    private fun reopened(vm: MainViewModel) = VmHarness.log(vm).count { "Recipe route reopened" in it }

    /** Leave the hub, keeping this device's own settings. */
    private fun unpair(vm: MainViewModel) {
        val reopens = routeOpen(vm)
        val before = reopened(vm)
        vm.switchToNormal()
        VmHarness.idle()
        if (vm.ui.value.adoptPrompt != null) vm.resolveAdoption(useHub = false)
        VmHarness.advanceUntil("the normal role") { own(vm).multiDevice.proxyRole == "normal" }
        VmHarness.idleUntil("the route") { if (reopens) reopened(vm) > before else routeOpen(vm) || own(vm).recipeRun.stopped }
        VmHarness.idle()
        assertFalse(own(vm).recipeRun.stopped)
    }

    private fun pair(vm: MainViewModel) {
        vm.switchToSecondary("127.0.0.1", fixture.endpoint.port)
        VmHarness.advanceUntil("the remote role") { own(vm).multiDevice.proxyRole == "secondary" }
        VmHarness.idleUntilLinked("the hub's Welcome") { fixture.hub.remotes().isNotEmpty() && !vm.ui.value.multiDevice.mirrorReconnecting }
        VmHarness.idle()
    }

    /** A hand recipe of this device's own, started. */
    private fun startOwn(vm: MainViewModel): String {
        val id = own(vm).builtinRecipes.first { (it.steps?.size ?: 0) >= 2 }.id
        assertTrue(vm.pickRecipe(id))
        assertTrue(VmHarness.onMain("arm") { vm.recipeRun.arm(id) })
        assertTrue(VmHarness.onMain("start") { vm.recipeRun.act(RunActionKind.Start) })
        VmHarness.idleUntil("written") { VmHarness.library(vm).recipeInputSettled }
        return assertNotNull(view(vm)?.runId)
    }

    /** The last checkpoint in the history, as the route would open from it. */
    private fun checkpoint(vm: MainViewModel): JsonElement {
        val history = VmHarness.library(vm).historyStoreForTest
        val auth = HistoryStore::class.java.getDeclaredField("auth").apply { isAccessible = true }.get(history) as HistoryAuthority
        return coreJson.parseToJsonElement(auth.db.now { it.recipeCaptureCheckpoint() })
    }

    @Test fun `a remote boots the recipe runner, shows the hub's run and opens no route`() {
        val vm = startRemote()
        assertEquals(AppBootKind.Recipes, own(vm).recipeRun.boot)
        fixture.push(hubRunning)
        assertEquals(RunPhase.Running, vm.ui.value.hubRunShown()?.phase)
        assertNull(view(vm))
        assertFalse(routeOpen(vm))

        val said = own(vm).userMessages.size
        val id = own(vm).builtinRecipes.first().id
        assertFalse(VmHarness.onMain("arm") { vm.recipeRun.arm(id) })
        VmHarness.idle()
        assertTrue(own(vm).userMessages.drop(said).any { "Kitchen tablet" in it }, "it says why: ${own(vm).userMessages}")
        vm.brewSessionArm(own(vm).builtinRecipes.first(), startOnPour = false)
        VmHarness.idle()
        assertEquals("idle", own(vm).guidedBrew.phase, "nor on the facade")

        assertEquals(emptyList(), VmHarness.library(vm).recipeInboxKindsForTest)
        assertEquals<JsonElement>(JsonNull, checkpoint(vm))
        assertFalse(own(vm).recipeRun.stopped)
    }

    @Test fun `a remote that is unpaired while the hub's run goes on runs its own recipes, without a restart`() {
        val vm = startRemote()
        fixture.push(hubRunning)
        assertNotNull(vm.ui.value.hubRunShown())
        unpair(vm)
        assertNull(vm.ui.value.hubRunShown(), "the hub's run stays on the hub")
        assertFalse(vm.ui.value.runHoldsSaver())
        assertNull(vm.ui.value.brewPickLock())
        startOwn(vm)
        assertEquals(RunPhase.Running, view(vm)?.phase)
        assertNotEquals<JsonElement>(JsonNull, checkpoint(vm))
    }

    @Test fun `a phone that pairs with a run in progress shows the hub's, and has its own back once unpaired`() {
        val vm = startRemote()
        unpair(vm)
        val run = startOwn(vm)
        assertTrue(own(vm).runHoldsScreen() && own(vm).runHoldsSaver() && own(vm).runBlocksFlash())
        assertTrue(vm.brewKeepAliveForTest.first)
        val step = view(vm)?.current
        val before = checkpoint(vm)

        pair(vm)
        assertNull(view(vm))
        val held = vm.ui.value
        assertFalse(held.runHoldsScreen() || held.runHoldsSaver() || held.runBlocksFlash() || held.guidedBrewHolds())
        assertNull(held.brewPickLock(), "its own run locks none of the hub's recipes")
        assertNull(held.runnerRecipe(), "nor keeps its page")
        assertEquals(false to null, vm.brewKeepAliveForTest)
        fixture.push(hubRunning)
        assertEquals(RunPhase.Running, vm.ui.value.hubRunShown()?.phase)
        assertTrue(vm.mayMakeAgain(own(vm).builtinRecipes.last().id), "the hub answers for it, not the run held here")
        // The hub's DE1 steams: not this device's run to move.
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onNotification(NotificationSource.DE1_STATE, byteArrayOf(5, 7), 5_000uL))
        VmHarness.advance(2_000)
        assertNull(view(vm))
        assertFalse(VmHarness.onMain("end") { vm.recipeRun.act(RunActionKind.End) })
        val said = own(vm).userMessages.size
        assertFalse(VmHarness.onMain("arm") { vm.recipeRun.arm(own(vm).builtinRecipes.last().id) })
        VmHarness.idle()
        assertTrue(own(vm).userMessages.drop(said).any { "unpaired" in it }, "it says why: ${own(vm).userMessages}")
        assertEquals(before, checkpoint(vm), "nothing of it is written here")
        assertEquals(emptyList(), VmHarness.library(vm).recipeInboxKindsForTest)

        unpair(vm)
        assertEquals(run, view(vm)?.runId)
        assertEquals(RunPhase.Running, view(vm)?.phase)
        assertEquals(step, view(vm)?.current)
        assertTrue(own(vm).runHoldsSaver())
        assertTrue(vm.brewKeepAliveForTest.first)
        assertTrue(VmHarness.onMain("end") { vm.recipeRun.act(RunActionKind.End) })
        VmHarness.idleUntil("written") { VmHarness.library(vm).recipeInputSettled }
        assertNotEquals(before, checkpoint(vm))
    }

    /** The app killed and started again, on the same files, as the remote it was. */
    private fun restart(vm: MainViewModel): MainViewModel {
        val history = VmHarness.library(vm).historyStoreForTest
        VmHarness.end(store)
        // Let go, as a dead process would: a second open is refused otherwise.
        kotlinx.coroutines.runBlocking { history.closeForTest() }
        fixture.kill()
        VmHarness.boot = null
        SafeFile.openAllForTest()
        return startRemote(keepLibrary = true)
    }

    @Test fun `a run in progress when a phone paired comes back after a restart as a remote`() {
        val first = ownPhone()
        val run = startOwn(first)
        pair(first)

        val vm = restart(first)
        assertNull(view(vm))
        assertFalse(routeOpen(vm))
        unpair(vm)
        assertEquals(run, view(vm)?.runId, "resumed from its checkpoint")
    }

    private fun shotStep(vm: MainViewModel) =
        """{"id":"s_shot0000","kind":"shot","profile":{"type":"profile","id":"${own(vm).profiles.first().id}","name":"Example"},"doseG":18,"yieldTarget":{"mode":"grams","value":36}}"""

    /** Arm a recipe of [steps], and not start it: its run's id. */
    private fun arm(vm: MainViewModel, steps: String): String {
        vm.recipeRun.recipeDocJson = { id -> """{"v":1,"id":"$id","name":"Example recipe","steps":[$steps],"createdAt":1,"updatedAt":1}""" }
        assertTrue(VmHarness.onMain("arm") { vm.recipeRun.arm("recipe:example") })
        VmHarness.idleUntil("written") { VmHarness.library(vm).recipeInputSettled }
        assertEquals(RunPhase.Armed, view(vm)?.phase)
        return assertNotNull(view(vm)?.runId)
    }

    private fun de1(vm: MainViewModel, state: Int, sub: Int, atMs: Long): String =
        VmHarness.bridge(vm).onNotification(NotificationSource.DE1_STATE, byteArrayOf(state.toByte(), sub.toByte()), atMs.toULong())
            .also { VmHarness.deliverCoreOutput(vm, it); VmHarness.idle() }

    /** The core's own view of the run, whatever the page shows. */
    private fun coreView(vm: MainViewModel) = coreJson.decodeFromString(RecipeRunView.serializer(), VmHarness.bridge(vm).recipeRunViewJson())

    /** A phone that is its own, past the second start's one-time row
     *  upgrade, which leaves an open run behind. */
    private fun ownPhone(): MainViewModel = restart(startRemote()).also(::unpair)

    /** Both ways back to a run left when the phone paired: unpaired in the
     *  same session, and unpaired after the app was killed. */
    private fun back(vm: MainViewModel, relaunch: Boolean): MainViewModel {
        pair(vm)
        return (if (relaunch) restart(vm) else vm).also(::unpair)
    }

    /** A Shot step armed before pairing, met by a sleeping DE1: it parks, and
     *  a press after the wake is no recipe's. */
    private fun shotMeetsSleepingDe1(relaunch: Boolean) {
        val phone = ownPhone()
        val run = arm(phone, shotStep(phone))
        val vm = back(phone, relaunch)
        assertEquals(run to RunPhase.Armed, view(vm)?.let { it.runId to it.phase })
        val t = android.os.SystemClock.elapsedRealtime()
        de1(vm, 0, 0, t + 100)
        assertEquals(RunPhase.Parked, coreView(vm).phase)
        de1(vm, 2, 0, t + 200)
        de1(vm, 4, 4, t + 300)
        assertEquals(RunPhase.Parked, coreView(vm).phase)
    }

    @Test fun `a Shot step armed before pairing parks on a sleeping DE1, once unpaired`() = shotMeetsSleepingDe1(relaunch = false)

    @Test fun `a Shot step armed before pairing parks on a sleeping DE1, after a relaunch`() = shotMeetsSleepingDe1(relaunch = true)

    /** The same met by a DE1 that is awake: shown armed before the DE1 is
     *  there, nothing sent to it, and a press counts for the step. */
    private fun shotMeetsAwakeDe1(relaunch: Boolean) {
        val phone = ownPhone()
        val run = arm(phone, shotStep(phone))
        val vm = back(phone, relaunch)
        assertEquals(run to RunPhase.Armed, view(vm)?.let { it.runId to it.phase }, "on the page before the DE1 connects")
        val t = android.os.SystemClock.elapsedRealtime()
        val sent = listOf(de1(vm, 2, 0, t + 100), de1(vm, 4, 4, t + 300))
            .map { coreJson.parseToJsonElement(it).jsonObject["commands"].toString() }
        assertEquals(listOf("[]", "[]"), sent)
        assertEquals(run to RunPhase.Running, coreView(vm).let { it.runId to it.phase })
    }

    @Test fun `a Shot step armed before pairing takes a press at the group head, once unpaired`() = shotMeetsAwakeDe1(relaunch = false)

    @Test fun `a Shot step armed before pairing takes a press at the group head, after a relaunch`() = shotMeetsAwakeDe1(relaunch = true)

    /** Left in progress 25 minutes ago with no timer running: past the
     *  20-minute rule, so it comes back ended, and its close is written. */
    private fun leftTooLong(relaunch: Boolean) {
        val phone = ownPhone()
        val clock = RecipeRunController::class.java.getDeclaredField("wallClock").apply { isAccessible = true }
        clock.set(phone.recipeRun, { System.currentTimeMillis() - 25 * 60_000L })
        arm(phone, """{"id":"s_wait0000","kind":"wait","durationS":30,"advance":"manual"},${shotStep(phone)}""")
        assertTrue(VmHarness.onMain("start") { phone.recipeRun.act(RunActionKind.Start) })
        VmHarness.idleUntil("written") { VmHarness.library(phone).recipeInputSettled }
        assertEquals(RunPhase.Running, view(phone)?.phase)
        clock.set(phone.recipeRun, { System.currentTimeMillis() })
        val before = checkpoint(phone)

        val vm = back(phone, relaunch)
        assertEquals(RunPhase.Ended, view(vm)?.phase)
        assertFalse(own(vm).runHoldsSaver() || vm.brewKeepAliveForTest.first)
        VmHarness.idleUntil("its close written") { VmHarness.library(vm).recipeInputSettled && checkpoint(vm) != before }
    }

    @Test fun `a run left over 20 minutes ago has ended, once unpaired`() = leftTooLong(relaunch = false)

    @Test fun `a run left over 20 minutes ago has ended, after a relaunch`() = leftTooLong(relaunch = true)

    @Test fun `a replay boots the recipe runner and writes nothing of a run`() {
        val captures = File(VmHarness.app().filesDir, "captures").apply { mkdirs() }
        File(captures, "session-20261125-090000.jsonl").writeText("""{"t":1,"dir":"in","src":"DE1_STATE","hex":"0200"}""" + "\n")
        File(VmHarness.app().filesDir, "prefs.json").writeText("""{"proxyRole":"primary","replayPrimary":true}""")
        val vm = VmHarness.build(store)
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.idleUntil("the boot") { own(vm).recipeRun.boot != null }
        VmHarness.idle()
        assertTrue(VmHarness.log(vm).any { "PRIMARY (replay" in it })
        assertEquals(AppBootKind.Recipes, own(vm).recipeRun.boot)
        assertFalse(routeOpen(vm))

        // It draws the picked recipe, and starts none.
        val id = own(vm).builtinRecipes.first().id
        assertTrue(vm.pickRecipe(id))
        assertEquals(id, vm.ui.value.runnerRecipe()?.id)
        assertNotNull(vm.recipeReadyView(id))
        assertFalse(VmHarness.onMain("start") { vm.recipeRun.armAndStart(id) })
        VmHarness.idle()
        assertTrue(own(vm).userMessages.any { "replay" in it }, "it says why: ${own(vm).userMessages}")

        // The transport replays until a restart, whatever the setting says.
        vm.setReplayPrimary(false)
        val opened = runCatching { VmHarness.idleUntil("a route", timeoutMs = 1_500) { routeOpen(vm) } }.isSuccess
        assertFalse(opened)
        assertFalse(VmHarness.onMain("start") { vm.recipeRun.armAndStart(id) })
        assertNull(view(vm))
        assertFalse(own(vm).recipeRun.stopped)
        assertEquals(emptyList(), VmHarness.library(vm).recipeInboxKindsForTest)
        assertEquals<JsonElement>(JsonNull, checkpoint(vm))
    }
}
