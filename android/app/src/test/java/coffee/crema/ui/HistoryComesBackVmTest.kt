package coffee.crema.ui

import android.app.Application
import android.database.sqlite.SQLiteDatabase
import androidx.lifecycle.ViewModelStore
import coffee.crema.beans.BeanLibrary
import coffee.crema.beans.newBean
import coffee.crema.core.NotificationSource
import coffee.crema.history.FlipFault
import coffee.crema.history.HistoryFlip
import coffee.crema.history.HistoryHealth
import coffee.crema.history.HistoryStore
import coffee.crema.history.Stage2Rule
import coffee.crema.history.StoredShot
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
import kotlin.test.assertContains
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * A shot history that couldn't be used comes back in the running app (#860):
 * Crema tries by itself, and recipes run again without a restart.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class HistoryComesBackVmTest {
    @get:Rule val stage2 = Stage2Rule(enabled = true)
    private var store = ViewModelStore()
    private val dir get() = VmHarness.app().filesDir
    private val marker get() = File(dir, HistoryStore.SQLITE_MARKER_NAME)
    private val database get() = File(File(dir, HistoryStore.SQLITE_DIR), "history.db")
    private var saved = ByteArray(0)

    @Before fun open() = SafeFile.openAllForTest()

    @After fun tearDown() {
        HistoryFlip.FAULTS.clear()
        VmHarness.end(store)
    }

    private fun start(): MainViewModel = VmHarness.build(store).also { vm ->
        VmHarness.awaitStartupLoaded(vm)
        machine(vm, 2, 0, 0)
    }

    /** A bag of 200 g and one stored shot, in a history that opened once; then [between], and the next start. */
    private fun startAfter(between: () -> Unit): MainViewModel {
        val bag = newBean("Example bag", null, null, null, 0L).copy(id = "a", remaining = 200f, bagSize = 250f)
        File(dir, "beanLibrary.json").writeText(coreJson.encodeToString(BeanLibrary.serializer(), BeanLibrary(listOf(bag), emptyList(), "a")))
        val first = start()
        assertEquals(if (HistoryStore.stage2Enabled) null else RecipesOff.NotUpgraded, off(first))
        runBlocking { VmHarness.library(first).historyStoreForTest.save(listOf(StoredShot(id = "past", completedAtMs = 50_000, durationMs = 28_000))) }
        VmHarness.end(store)
        store = ViewModelStore()
        between()
        return start()
    }

    private fun block() { saved = marker.readBytes(); assertTrue(marker.delete() && marker.mkdirs(), "a directory: its read fails with an I/O error") }
    private fun unblock() { assertTrue(marker.delete()); marker.writeBytes(saved) }

    private fun off(vm: MainViewModel) = VmHarness.ownState(vm).recipeRun.off
    private fun health(vm: MainViewModel) = VmHarness.ownState(vm).historyHealth
    private fun tried(vm: MainViewModel) = VmHarness.idleUntil("the try") { !vm.historyWorkForTest }
        .also { VmHarness.idle() } // the timer goes on, and counts from here
    private fun machine(vm: MainViewModel, state: Int, sub: Int, atMs: Long) =
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onNotification(NotificationSource.DE1_STATE, byteArrayOf(state.toByte(), sub.toByte()), atMs.toULong()))

    /** [ms] pass, on Main's clock. Whether they started a try, which has ended. */
    private fun pass(vm: MainViewModel, ms: Long): Boolean {
        val before = vm.historyTriesForTest
        VmHarness.advance(ms)
        tried(vm)
        return vm.historyTriesForTest > before
    }

    /** Recipes run here, now: one arms. */
    private fun assertRecipesRun(vm: MainViewModel) {
        VmHarness.idleUntil("the route") { VmHarness.library(vm).recipeRouteReadyNow }
        assertNull(VmHarness.ownState(vm).recipesOffLine())
        assertFalse(VmHarness.ownState(vm).recipeRun.stopped)
        val recipe = VmHarness.ownState(vm).builtinRecipes.first().id
        assertTrue(VmHarness.onMain("arm") { vm.recipeRun.arm(recipe) }, "${VmHarness.ownState(vm).userMessages}")
        assertNotNull(VmHarness.ownState(vm).recipeRun.view)
    }

    @Test fun `Crema tries by itself after 15 s, after 30 s and then every minute, and recipes run again`() {
        val vm = startAfter(::block)
        assertEquals(RecipesOff.HistoryClosed, off(vm))
        for (wait in listOf(15_000L, 30_000L, 60_000L, 60_000L)) {
            assertFalse(pass(vm, wait - 1_000), "not before $wait")
            assertTrue(pass(vm, 1_000), "at $wait")
            assertEquals(HistoryHealth.UNAVAILABLE, health(vm))
        }
        unblock()
        assertTrue(pass(vm, 60_000))
        assertEquals(HistoryHealth.OK, health(vm))
        assertEquals(listOf("past"), VmHarness.rows(vm).map { it.id })
        assertRecipesRun(vm)
        assertFalse(pass(vm, 300_000), "nothing left to try")
    }

    @Test fun `none in the background or during a shot, and one at once on the way back`() {
        val vm = startAfter(::block)
        vm.setAppForeground(false)
        assertFalse(pass(vm, 300_000), "in the background")
        val before = vm.historyTriesForTest
        vm.setAppForeground(true)
        // Started, not still running: a quick try can end inside the call.
        assertEquals(before + 1, vm.historyTriesForTest, "back in front")
        tried(vm)
        machine(vm, 4, 5, 1_000)
        VmHarness.idleUntil("the shot") { VmHarness.ownState(vm).machineTaken() }
        assertFalse(pass(vm, 45_000), "during a shot")
        machine(vm, 2, 0, 30_000)
        VmHarness.idleUntil("the shot's end") { !VmHarness.ownState(vm).machineTaken() }
        assertTrue(pass(vm, 60_000), "and after it")
    }

    @Test fun `the button joins a try that runs`() {
        val vm = startAfter(::block)
        unblock()
        val first = vm.retryHistory()
        val second = vm.retryHistory()
        assertTrue(second.isCompleted && !first.isCompleted)
        tried(vm)
        assertRecipesRun(vm)
    }

    @Test fun `a history that opens during a shot leaves it an ordinary one, and recipes come after it`() {
        val vm = startAfter(::block)
        VmHarness.onMain("the bag") { vm.setActiveBean("a") }
        machine(vm, 4, 5, 1_000)
        VmHarness.bridge(vm).onNotification(NotificationSource.DE1_SHOT_SAMPLE,
            byteArrayOf(0x12, 0x34, 0x90.toByte(), 0, 0x28, 0, 0x5c, 0x80.toByte(), 0, 0x58, 0, 0x5a, 0, 0x5d, 0, 0x60, 0x40, 3, 0x96.toByte()), 1_250uL)
        VmHarness.idleUntil("the shot") { VmHarness.ownState(vm).shotInProgress }
        unblock()
        vm.retryHistory()
        tried(vm)
        VmHarness.idle()
        assertEquals(HistoryHealth.OK, health(vm))
        assertEquals(RecipesOff.MachineBusy, off(vm))
        assertFalse(VmHarness.library(vm).recipeRouteReadyNow)

        machine(vm, 2, 0, 31_000)
        VmHarness.idleUntil("the shot kept") { VmHarness.rows(vm).size == 2 }
        assertRecipesRun(vm)
        VmHarness.settleBags(vm)
        val shot = VmHarness.rows(vm).single { it.id != "past" }
        assertNull(shot.run)
        val dose = assertNotNull(shot.bagDebitG)
        assertEquals(200f - dose, VmHarness.ownState(vm).beans.single().remaining, "off the bag once")
        VmHarness.idleUntil("stored") { shot.id in VmHarness.truthIds(vm) }
    }

    @Test fun `a cleaning cycle counts as the machine running`() {
        val vm = startAfter(::block)
        for (state in listOf(0x12, 0x14, 0x0a)) { // clean, air purge, descale
            machine(vm, state, 0, 1_000L * state)
            VmHarness.idleUntil("the cycle") { VmHarness.ownState(vm).machineTaken() }
            assertFalse(pass(vm, 120_000), "a try during $state")
        }
        unblock()
        vm.retryHistory()
        tried(vm)
        VmHarness.idle()
        assertEquals(HistoryHealth.OK, health(vm))
        assertEquals(RecipesOff.MachineBusy, off(vm))
        assertFalse(VmHarness.library(vm).recipeRouteReadyNow)
        // Idle, but the core still runs the cycle: old firmware preheats a descale so.
        val run = coffee.crema.core.EventMaintenanceProgressInner(
            coffee.crema.core.MachineState.Descale, coffee.crema.core.MaintenancePhase.WaitingForPreheat, 0u, 5u, 0f, 60u, 1u, false,
        )
        assertTrue(MainUiState(machineStateName = coffee.crema.core.MachineState.Idle, maintenanceRun = run).machineTaken())
        machine(vm, 2, 0, 60_000)
        assertRecipesRun(vm)
    }

    /** Still on `shots.db`, which is gone at the first start of the build that moves it on. */
    private fun oldStoreRecovers(choice: LibraryController.LostChoice, shots: List<String>) {
        HistoryStore.stage2Enabled = false
        val vm = startAfter {
            HistoryStore.stage2Enabled = true
            val old = VmHarness.app().getDatabasePath(HistoryStore.NEXT_DB_NAME)
            assertTrue(old.exists())
            for (end in listOf("", "-wal", "-shm")) File(old.path + end).delete()
        }
        assertEquals(HistoryHealth.LOST, health(vm))
        vm.resolveLostHistory(choice)
        VmHarness.idleUntil("$choice") { health(vm) == HistoryHealth.OK }
        assertRecipesRun(vm)
        assertEquals(shots, VmHarness.rows(vm).map { it.id })
        assertTrue(VmHarness.library(vm).historyStoreForTest.onHistoryDb)
    }

    @Test fun `an older store that was lost and started empty moves on, and recipes run`() =
        oldStoreRecovers(LibraryController.LostChoice.START_EMPTY, emptyList())

    @Test fun `so does one restored from the daily copy`() =
        oldStoreRecovers(LibraryController.LostChoice.SNAPSHOT, listOf("past"))

    private fun recovers(choice: LibraryController.LostChoice) {
        val vm = startAfter { for (end in listOf("", "-wal", "-shm")) File(database.path + end).delete() }
        assertEquals(HistoryHealth.LOST, health(vm))
        assertFalse(pass(vm, 300_000), "it waits for the person")
        vm.resolveLostHistory(choice)
        VmHarness.idleUntil("$choice") { health(vm) == HistoryHealth.OK }
        assertRecipesRun(vm)
    }

    @Test fun `a lost history started empty runs recipes without a restart`() = recovers(LibraryController.LostChoice.START_EMPTY)

    @Test fun `a lost history recovered from the old copy runs recipes without a restart`() = recovers(LibraryController.LostChoice.OLD_COPY)

    @Test fun `Try again finishes a move that failed, past its backoff, and recipes run`() {
        HistoryStore.stage2Enabled = false
        val old = start()
        runBlocking { VmHarness.library(old).historyStoreForTest.save(listOf(StoredShot(id = "past", completedAtMs = 50_000, durationMs = 28_000))) }
        VmHarness.end(store)
        HistoryStore.stage2Enabled = true
        var vm = old
        repeat(4) {
            store = ViewModelStore()
            // The last start only waits: after three failures the next try is a day away.
            if (it < 3) HistoryFlip.FAULTS += FlipFault.DISK_FULL
            vm = start()
            HistoryFlip.FAULTS.clear()
            assertEquals(RecipesOff.NotUpgraded, off(vm))
            assertNotNull(VmHarness.ownState(vm).historyFlipError, "Settings offers Try again")
            if (it < 3) VmHarness.end(store)
        }
        assertFalse(pass(vm, 300_000), "not by itself")
        VmHarness.onMain("an edit, still to be saved") { VmHarness.library(vm).historyStoreForTest.update("past") { it.copy(notes = "Example note") } }
        vm.retryHistory()
        tried(vm)
        assertNull(VmHarness.ownState(vm).historyFlipError)
        assertEquals(listOf("past"), VmHarness.rows(vm).map { it.id })
        assertEquals("Example note", VmHarness.rows(vm).single().notes)
        assertRecipesRun(vm)
    }

    @Test fun `a newer version's history waits for the update, and says so`() {
        fun setMeta(key: String, to: String = "999") =
            SQLiteDatabase.openDatabase(database.path, null, SQLiteDatabase.OPEN_READWRITE).use { it.execSQL("UPDATE meta SET value = '$to' WHERE key = '$key'") }
        fun banner(vm: MainViewModel) = VmHarness.ownState(vm).run {
            coffee.crema.ui.components.historyBannerText(historyHealth, historyLost, historyError, historyUnsaved.size, storedData.historyTooNew)
        }.orEmpty()
        val shown = startAfter { setMeta("min_writer_v") }
        assertEquals(HistoryHealth.OK, health(shown))
        assertContains(banner(shown), "this one can only show it. Update Crema")
        assertFalse(pass(shown, 300_000))
        val brewed = shown.addManualBrew(
            LibraryController.ManualBrewInput(
                method = "espresso", completedAtMs = 60_000, beanId = "a", doseG = 18f, waterG = null, yieldG = 36f, grind = null,
                brewTempC = null, durationMs = 28_000, rating = null, notes = null, nextPlan = null,
            ),
        ).id
        VmHarness.idle()
        runBlocking { VmHarness.library(shown).historyStoreForTest.flush() }
        assertFalse(brewed in VmHarness.truthIds(shown), "kept aside")
        VmHarness.end(store)
        store = ViewModelStore()
        setMeta("min_reader_v")
        val closed = start()
        assertEquals(HistoryHealth.UNAVAILABLE, health(closed))
        assertContains(banner(closed), "Update Crema to open it")
        assertFalse(pass(closed, 300_000))
        closed.setAppForeground(true)
        VmHarness.idle()
        assertFalse(closed.historyWorkForTest)
        VmHarness.end(store)
        store = ViewModelStore()
        for (key in listOf("min_reader_v", "min_writer_v")) setMeta(key, "1")
        val updated = start()
        VmHarness.idleUntil("the shot in") { VmHarness.truthIds(updated) == setOf("past", brewed) }
        VmHarness.settleBags(updated)
        assertEquals(182f, VmHarness.ownState(updated).beans.single().remaining)
    }
}
