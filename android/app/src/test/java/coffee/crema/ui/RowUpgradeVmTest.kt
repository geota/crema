package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import androidx.test.core.app.ApplicationProvider
import coffee.crema.history.FlatHistoryFixture
import coffee.crema.history.HistoryHealth
import coffee.crema.history.HistoryStore
import coffee.crema.history.Stage2Marker
import coffee.crema.history.isNativeRow
import coffee.crema.persist.SafeFile
import coffee.crema.persist.SaveFloor
import coffee.crema.persist.Stores
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * The row upgrade (#1262) on the real ViewModel: a backup made before it
 * restores after it, Merge and Replace, every shot whole and on the
 * upgraded file.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class RowUpgradeVmTest {
    @get:org.junit.Rule val stage2 = coffee.crema.history.Stage2Rule(enabled = true)

    private var store = ViewModelStore()
    private val app get() = ApplicationProvider.getApplicationContext<Application>()
    private val marker get() = File(app.filesDir, HistoryStore.SQLITE_MARKER_NAME)

    @Before fun reset() {
        SafeFile.resetForTest()
        Stores.resetForTest()
        SaveFloor.resetForTest()
        runBlocking { HistoryStore(app, coreJson).erase() }
        File(app.filesDir, "shot-series").deleteRecursively()
        HistoryStore.rowUpgradeEnabled = false
    }

    @After fun tearDown() {
        VmHarness.end(store)
        HistoryStore.rowUpgradeEnabled = HistoryStore.ROW_UPGRADE_IN_BUILD
    }

    private fun vm(): MainViewModel = VmHarness.build(store).also { VmHarness.idle(); VmHarness.awaitStartupLoaded(it) }

    private fun relaunch(): MainViewModel {
        store.clear()
        VmHarness.idle()
        store = ViewModelStore()
        return vm()
    }

    private fun generation(): Int = coreJson.decodeFromString(Stage2Marker.serializer(), marker.readText()).generation

    /**
     * Every shot of [vm] loaded whole, against the fixture's. [upgradedOnly]:
     * those rows only were in the core's shape; a row a restore wrote is in
     * the shape the writer picks (#1263's choice, until the flat writer goes).
     */
    private fun assertWhole(vm: MainViewModel, what: String, upgradedOnly: Set<String> = emptySet()) {
        val history = VmHarness.library(vm).historyStoreForTest
        val rows = VmHarness.rows(vm).associateBy { it.id }
        val expected = FlatHistoryFixture.shots()
        assertEquals(expected.map { it.id }.toSet(), rows.keys, "$what: every shot")
        for (e in expected) assertNull(FlatHistoryFixture.mismatch(history.loadFull(assertNotNull(rows[e.id])), e), what)
        // Each in the core's shape in the truth file.
        for (e in expected.filter { it.id !in upgradedOnly }) assertTrue(isNativeRow(assertNotNull(history.truthRowJsonForTest(e.id), e.id)), "$what: ${e.id} in the core's shape")
    }

    @Test
    fun `a backup made before the upgrade restores after it, merged and replacing`() {
        SafeFile.openAllForTest()
        FlatHistoryFixture.plant(app.filesDir)
        // This build before the upgrade: the backup.
        val before = vm()
        assertEquals(FlatHistoryFixture.ROWS, VmHarness.rows(before).size)
        val library = VmHarness.library(before)
        val backup = assertNotNull(VmHarness.onMain("the backup") { library.buildBackupZipFile() }, "a backup").readBytes()

        // The upgrade, at the next launch.
        HistoryStore.rowUpgradeEnabled = true
        val upgraded = relaunch()
        assertEquals(HistoryHealth.OK, upgraded.ui.value.historyHealth)
        assertEquals(1, generation(), "on the upgraded file")
        assertWhole(upgraded, "upgraded")

        // Merge: nothing changes.
        VmHarness.restore(upgraded, backup, MainViewModel.RestoreMode.MERGE)
        assertWhole(upgraded, "merged")

        // Replace, after a delete and an edit: the backup's shots as they were.
        val deleted = FlatHistoryFixture.shots()[3].id
        VmHarness.library(upgraded).deleteShot(deleted)
        VmHarness.idleUntil("the delete") { VmHarness.rows(upgraded).none { it.id == deleted } }
        VmHarness.restore(upgraded, backup, MainViewModel.RestoreMode.WIPE)
        assertWhole(upgraded, "replaced", upgradedOnly = setOf(deleted))
        assertEquals(1, generation(), "still the upgraded file")

        assertWhole(relaunch(), "relaunched", upgradedOnly = setOf(deleted))
    }
}
