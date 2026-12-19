package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import androidx.test.core.app.ApplicationProvider
import coffee.crema.history.HistoryHealth
import coffee.crema.history.HistoryStore
import coffee.crema.history.Stage2Rule
import coffee.crema.history.StoredShot
import coffee.crema.persist.SafeFile
import coffee.crema.persist.SaveFloor
import coffee.crema.persist.StoreHealth
import coffee.crema.persist.Stores
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertTrue

/**
 * #1127: a backup restores straight after Erase all data, as our own message
 * says to do ("Use Merge, or Erase all data first"). A history that can't be
 * read still refuses one. On both of the history's stores.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
abstract class RestoreAfterErase(stage2: Boolean) {
    @get:Rule val stage = Stage2Rule(enabled = stage2)

    protected var store = ViewModelStore()
    protected val app: Application get() = ApplicationProvider.getApplicationContext()
    private val now = 1_790_000_000_000L

    @Before fun reset() {
        SafeFile.resetForTest()
        Stores.resetForTest()
        SaveFloor.resetForTest()
        runBlocking { HistoryStore(app, coreJson).erase() }
    }

    @After fun tearDown() = VmHarness.end(store)

    protected fun launch(): MainViewModel {
        VmHarness.end(store)
        store = ViewModelStore()
        return VmHarness.build(store).also { VmHarness.idle(); VmHarness.awaitStartupLoaded(it) }
    }

    protected fun plant(): List<String> {
        val rows = List(3) { i -> StoredShot(id = "s$i", completedAtMs = now - i * 60_000L, durationMs = 28_000) }
        SafeFile.openAllForTest()
        runBlocking { assertTrue(HistoryStore(app, coreJson).save(rows)) }
        return rows.map { it.id }
    }

    protected fun ids(vm: MainViewModel) = VmHarness.library(vm).historyRows().map { it.id }.sorted()

    protected fun erase(vm: MainViewModel) {
        vm.eraseAll()
        VmHarness.idleUntil("the erase", 20_000) { MainViewModel.ERASED in vm.ui.value.userMessages }
        assertEquals(emptyList(), ids(vm))
    }

    private fun eraseThenRestore(mode: MainViewModel.RestoreMode) {
        val planted = plant()
        val vm = launch()
        val backup = assertNotNull(VmHarness.backupBytes(vm))
        erase(vm)
        VmHarness.restore(vm, backup, mode)
        assertEquals(planted, ids(vm))
        assertEquals(planted, ids(launch()), "after a relaunch")
    }

    @Test fun `Merge straight after an erase brings every shot back`() = eraseThenRestore(MainViewModel.RestoreMode.MERGE)

    @Test fun `Replace straight after an erase brings every shot back`() = eraseThenRestore(MainViewModel.RestoreMode.WIPE)

    @Test
    fun `a store not opened yet is loading, an erased one is absent, and one that kept a file is not`() {
        plant()
        val history = HistoryStore(app, coreJson)
        assertEquals(StoreHealth.LOADING, history.storeHealth)
        runBlocking { assertEquals(emptyList(), history.erase()) }
        assertEquals(StoreHealth.ABSENT, history.storeHealth)

        val held = File(File(app.filesDir, HistoryStore.SQLITE_DIR), "held").apply { mkdirs() }
        val probe = File(held, "probe").apply { writeText("x") }
        File(held, "history.db").writeText("x")
        held.setWritable(false)
        try {
            org.junit.Assume.assumeFalse("a read-only directory's files can't be deleted here (not root)", probe.delete())
            runBlocking { assertTrue(history.erase().isNotEmpty()) }
            assertEquals(StoreHealth.LOADING, history.storeHealth, "what stayed may still hold shots")
        } finally {
            held.setWritable(true)
        }
        runBlocking {
            assertEquals(emptyList(), history.erase())
            history.loadAll()
        }
        assertEquals(StoreHealth.OK, history.storeHealth, "opened since")
    }
}

class RestoreAfterEraseStage2Test : RestoreAfterErase(stage2 = true)

class RestoreAfterEraseStage1Test : RestoreAfterErase(stage2 = false) {
    @Test
    fun `a lost history still refuses a restore, until it's erased`() {
        val planted = plant()
        val backup = assertNotNull(VmHarness.backupBytes(launch()))
        VmHarness.end(store)
        app.deleteDatabase(HistoryStore.NEXT_DB_NAME)
        val vm = launch()
        assertEquals(HistoryHealth.LOST, vm.ui.value.historyHealth)
        runBlocking { vm.restoreBackupBytes(backup, MainViewModel.RestoreMode.MERGE) }
        VmHarness.idle()
        assertTrue(vm.ui.value.userMessages.last().startsWith("Couldn't read your shot history just now"), "${vm.ui.value.userMessages}")
        assertEquals(emptyList(), ids(vm))

        erase(vm)
        assertEquals(HistoryHealth.LOADING, vm.ui.value.historyHealth, "its banner went with it")
        assertEquals(null, vm.ui.value.historyLost)
        VmHarness.restore(vm, backup)
        assertEquals(planted, ids(vm))
        assertEquals(planted, ids(launch()), "after a relaunch")
    }
}
