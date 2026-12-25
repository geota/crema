package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import coffee.crema.core.NotificationSource
import coffee.crema.core.RunActionKind
import coffee.crema.core.RunPhase
import coffee.crema.history.FlatHistoryFixture
import coffee.crema.history.HistoryRowUpgrade
import coffee.crema.history.HistoryStore
import coffee.crema.history.SimulatedCrash
import coffee.crema.history.Stage2Marker
import coffee.crema.history.Stage2Rule
import coffee.crema.history.UpgradeFault
import coffee.crema.persist.SafeFile
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File
import java.io.IOException
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertTrue

/**
 * #1333: a recipe in progress as the app closes goes on after the history's
 * one-time row upgrade at the next start, as after any other start. The
 * history is an existing user's, in the old shape.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class RecipeRowUpgradeVmTest {
    @get:Rule val stage2 = Stage2Rule(enabled = true)
    private var store = ViewModelStore()
    private val app get() = VmHarness.app()

    @Before fun open() {
        SafeFile.openAllForTest()
        HistoryStore.rowUpgradeEnabled = false
        FlatHistoryFixture.plant(app.filesDir)
    }

    @After fun close() {
        SafeFile.beforeRename = {}
        HistoryRowUpgrade.FAULTS.clear()
        VmHarness.end(store)
        HistoryStore.rowUpgradeEnabled = HistoryStore.ROW_UPGRADE_IN_BUILD
    }

    private fun run(vm: MainViewModel) = VmHarness.ownState(vm).recipeRun

    private fun session(): MainViewModel {
        VmHarness.boot = AppBootKind.Recipes
        val vm = VmHarness.build(store)
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.idleUntil("the boot") { run(vm).stopped || VmHarness.library(vm).recipeRouteReadyNow }
        VmHarness.bridge(vm).onNotification(NotificationSource.DE1_STATE, byteArrayOf(2, 0), 0uL)
        return vm
    }

    private fun exit() {
        VmHarness.end(store)
        store = ViewModelStore()
    }

    private fun act(vm: MainViewModel, kind: RunActionKind) =
        assertTrue(VmHarness.onMain("act $kind") { vm.recipeRun.act(kind) }, "$kind")

    private fun settled(vm: MainViewModel) = VmHarness.idleUntil("written") { VmHarness.library(vm).recipeInputSettled }

    private fun generation(): Int =
        coreJson.decodeFromString(Stage2Marker.serializer(), File(app.filesDir, HistoryStore.SQLITE_MARKER_NAME).readText()).generation

    /** A recipe started and on its second step: its run's id and that step's. */
    private fun started(vm: MainViewModel): Pair<String, String> {
        val id = VmHarness.ownState(vm).builtinRecipes.first { r -> (r.steps?.size ?: 0) >= 3 }.id
        assertTrue(VmHarness.onMain("start") { vm.recipeRun.armAndStart(id) })
        act(vm, RunActionKind.Next)
        settled(vm)
        return at(vm)
    }

    private fun at(vm: MainViewModel): Pair<String, String> {
        val view = assertNotNull(run(vm).view, "the recipe is still here")
        assertEquals(RunPhase.Running, view.phase)
        return assertNotNull(view.runId) to assertNotNull(view.current)
    }

    /** On the upgraded file, at [where], every shot there; and the recipe goes on to its end and its row. */
    private fun assertGoesOn(vm: MainViewModel, generation: Int, where: Pair<String, String>, what: String) {
        assertEquals(generation, generation(), "$what: on the upgraded file")
        assertFalse(run(vm).stopped, what)
        assertEquals(where, at(vm), what)
        assertEquals(FlatHistoryFixture.shots().map { it.id }.toSet(), VmHarness.rows(vm).map { it.id }.toSet(), "$what: every shot")
        act(vm, RunActionKind.End)
        settled(vm)
        VmHarness.idleUntil("$what: the run's row") { vm.recipeRunRow(where.first) != null }
    }

    @Test fun `a recipe in progress goes on after the row upgrade`() {
        val where = started(session())
        exit()
        HistoryStore.rowUpgradeEnabled = true
        assertGoesOn(session(), 1, where, "upgraded")
    }

    @Test fun `with a change still waiting in the inbox the upgrade waits a start, and the recipe goes on`() {
        val vm = session()
        val before = started(vm)
        // The next tap reaches the inbox and no further.
        SafeFile.beforeRename = { if (it.name.endsWith(".json.tmp") && "\"progress\"" in it.readText()) throw IOException("Example failure") }
        act(vm, RunActionKind.Next)
        val where = at(vm)
        assertTrue(where.second != before.second, "a step further")
        VmHarness.idleUntil("the change in the inbox") { VmHarness.library(vm).recipeInboxKindsForTest.isNotEmpty() }
        exit()
        SafeFile.beforeRename = {}
        HistoryStore.rowUpgradeEnabled = true

        val next = session()
        assertEquals(0, generation(), "not with a change waiting")
        VmHarness.idleUntil("the change written") { VmHarness.library(next).recipeInboxKindsForTest.isEmpty() }
        assertEquals(where, at(next))
        settled(next)
        exit()
        assertGoesOn(session(), 1, where, "the start after")
    }

    /** The app dies at [kill] in the upgrade: the recipe is there at the next start. */
    private fun killed(kill: UpgradeFault) {
        val where = started(session())
        exit()
        HistoryStore.rowUpgradeEnabled = true
        HistoryRowUpgrade.FAULTS += kill
        val dying = HistoryStore(app, coreJson)
        assertFailsWith<SimulatedCrash>("$kill") { runBlocking { dying.loadAll() } }
        runBlocking { dying.closeForTest() }
        val vm = session()
        assertTrue(generation() > 0, "$kill: upgraded")
        assertGoesOn(vm, generation(), where, "$kill")
    }

    @Test fun `a kill right after the copy keeps the recipe`() = killed(UpgradeFault.AFTER_COPY)

    @Test fun `a kill between the copy and the switch keeps the recipe`() = killed(UpgradeFault.AFTER_CONVERT)

    @Test fun `a kill once the copy says done keeps the recipe`() = killed(UpgradeFault.AFTER_DONE)

    @Test fun `a kill between the done-record and the marker keeps the recipe`() = killed(UpgradeFault.AFTER_DONE_RECORD)

    @Test fun `a kill right after the switch keeps the recipe`() = killed(UpgradeFault.AFTER_MARKER)
}
