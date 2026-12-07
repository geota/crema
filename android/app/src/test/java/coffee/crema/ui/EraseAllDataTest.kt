package coffee.crema.ui

import android.app.Application
import android.os.Looper
import androidx.lifecycle.ViewModelStore
import androidx.test.core.app.ApplicationProvider
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.io.File
import kotlin.test.assertEquals
import kotlin.test.assertTrue
import kotlin.test.fail

/**
 * Final review 05 N-1 / N-2 and 04 P3-3: "Erase all data" deletes every store
 * file AND its copies (`.bak`, `.tmp`, `.corrupt-*`), the Visualizer / Decent /
 * Drive stores with their logs and settings, the bag photos, the last-shot
 * diagnostic, the BLE session captures, the relay key store with
 * `relay-lost/` and the v3 pairing files. Builds the real ViewModel (as
 * [MainViewModelSmokeTest] does), seeds old data on disk, erases, and waits
 * for the erase's own completion notice.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class EraseAllDataTest {

    private val old = "OLD-USER-DATA"

    /** Every store file Erase must remove (a store may re-create a fresh one). */
    private val stores = listOf(
        "beanLibrary.json", "shots.json", "customProfiles.json", "pinnedProfiles.json",
        "hiddenProfiles.json", "brew-recipes.json", "maintenance.json", "prefs.json",
        "sawModel.json", "sawModel.corrupt.json", "flowCalibration.json", "flowCalibration.corrupt.json",
        "visualizer.json", "decent.json", "drive.json",
        "last-shot.txt",
        // The relay key store and the v3 pairing leftovers (SR-3a).
        "relay-v4.json", "proxy-pairing.json", "deviceId",
    ) + coffee.crema.history.HistoryStore.NEXT_FILES // A newer build's (#310 P0).

    @Test
    fun eraseLeavesNoCopyOfTheOldData() {
        val app = ApplicationProvider.getApplicationContext<Application>()
        val store = ViewModelStore()
        val vm = VmHarness.build(store)
        shadowOf(Looper.getMainLooper()).idle()
        // The startup load reads the stores, and quarantines a SAW model it
        // can't read as sawModel.corrupt.json. Seeding before it ends lets it
        // read the old data seeded below and write that quarantine after the
        // erase deleted it (seen twice on CI).
        VmHarness.awaitStartupLoaded(vm)

        // A flow-calibration ledger the core holds (#673): erased in memory too.
        vm.bridgeForTest.loadFlowCalibrationJson("""{"machines":{"1790":{"rows":[],"nextSeq":7,"checks":{}}}}""")
        val files = app.filesDir
        for (name in stores) {
            File(files, name).writeText(old)
            File(files, "$name.bak").writeText(old)
            File(files, "$name.tmp").writeText(old)
            File(files, "$name.corrupt-1700000000000").writeText(old)
        }
        File(files, "bean-images").mkdirs()
        File(files, "bean-images/bean_1").writeText(old)
        File(files, "relay-lost").mkdirs()
        File(files, "relay-lost/relay-v4-1700000000000.json").writeText(old)
        // A newer build's SQLite history, after a rollback (#310 P0).
        val db = app.getDatabasePath("shots.db").apply { parentFile!!.mkdirs() }
        val dbFiles = listOf("", "-wal", "-shm", "-journal").map { File(db.path + it).apply { writeText(old) } }
        val captures = File(app.getExternalFilesDir(null), "captures").apply { mkdirs() }
        File(captures, "session-20261001-120000.jsonl").writeText(old)

        vm.eraseAll()
        val done = MainViewModel.ERASED
        val deadline = System.currentTimeMillis() + 20_000
        while (done !in vm.ui.value.userMessages) {
            if (System.currentTimeMillis() > deadline) fail("erase did not finish")
            shadowOf(Looper.getMainLooper()).idle()
            Thread.sleep(20)
        }
        shadowOf(Looper.getMainLooper()).idle()

        val leftovers = files.walkTopDown().filter { it.isFile && it.readText().contains(old) }.map { it.name }.toList()
        assertEquals(emptyList(), leftovers, "files still holding pre-erase data")
        val copies = files.listFiles()!!.map { it.name }
            .filter { it.endsWith(".bak") || it.endsWith(".tmp") || ".corrupt-" in it }
        assertEquals(emptyList(), copies, "store copies left behind")
        assertTrue(captures.listFiles().isNullOrEmpty(), "BLE captures left behind")
        assertEquals(emptyList(), dbFiles.filter { it.exists() }.map { it.name }, "shots.db left behind")
        assertTrue(!File(files, "relay-lost").exists(), "relay-lost/ left behind")
        assertTrue(VmHarness.rows(vm).isEmpty())
        assertEquals("""{"machines":{}}""", vm.bridgeForTest.flowCalibrationJson(), "the ledger left in memory")
        assertTrue(vm.ui.value.beans.isEmpty())

        VmHarness.end(store)
    }

    /**
     * #760: memory is wiped and the user leaves before the disk half ends.
     * The ViewModel's scope ends with the stores still on disk; the erase
     * still finishes, so the next start doesn't read the old data back.
     */
    @Test
    fun eraseFinishesOnDiskThoughTheViewModelEndsPartway() {
        val app = ApplicationProvider.getApplicationContext<Application>()
        val store = ViewModelStore()
        val vm = VmHarness.build(store)
        shadowOf(Looper.getMainLooper()).idle()
        VmHarness.awaitStartupLoaded(vm)
        val files = app.filesDir
        // Not prefs.json: the memory reset writes it again before the hold.
        val later = listOf("maintenance.json", "visualizer.json", "drive.json")
        for (name in later) File(files, name).writeText(old)
        // Hold the disk half after the history's erase: where a slow erase
        // leaves it when the user leaves.
        val held = kotlinx.coroutines.CompletableDeferred<Unit>()
        val release = kotlinx.coroutines.CompletableDeferred<Unit>()
        vm.eraseHeldForTest = {
            held.complete(Unit)
            release.await()
        }
        val erased = vm.eraseAll()
        VmHarness.idleUntil("the erase held") { held.isCompleted }
        assertEquals(later, later.filter { File(files, it).exists() && File(files, it).readText() == old }, "not erased yet")
        store.clear()
        release.complete(Unit)
        VmHarness.onMain("the erase finished") { erased.join() }
        val leftovers = later.filter { File(files, it).exists() && File(files, it).readText().contains(old) }
        assertEquals(emptyList(), leftovers, "files still holding pre-erase data")
    }
}
