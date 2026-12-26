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
        // The unified recipe library (R12) beside the old store it migrated.
        "recipes.json", "recipe-meta.json", "brew-methods.json", "recipe-notice.json",
        "sawModel.json", "sawModel.corrupt.json", "flowCalibration.json", "flowCalibration.corrupt.json",
        "milkLead.json", "milkStop.json", "steamCalibration.json",
        "visualizer.json", "decent.json", "drive.json",
        "last-shot.txt",
        // The relay key store and the v3 pairing leftovers (SR-3a).
        "relay-v4.json", "proxy-pairing.json", "deviceId",
    ) + coffee.crema.history.HistoryStore.NEXT_FILES // A newer build's (#310 P0).

    @Test
    fun appStartupClearsAbandonedSaverInputsWithoutOpeningDisplay() {
        val app = ApplicationProvider.getApplicationContext<Application>()
        val tree = android.net.Uri.parse("content://test.documents/tree/abandoned")
        app.contentResolver.takePersistableUriPermission(tree, android.content.Intent.FLAG_GRANT_READ_URI_PERMISSION)
        val receipt = File(app.noBackupFilesDir, "saver/folder.json").apply {
            parentFile!!.mkdirs()
            writeText(kotlinx.serialization.json.Json.encodeToString(coffee.crema.saver.SaverGrantReceipt(ownedRead = setOf(tree.toString()))))
        }
        val stale = listOf("folder-input", "picker-input").map { dir ->
            File(app.cacheDir, "saver/$dir/photo-stale.input").apply { parentFile!!.mkdirs(); writeText(old) }
        }
        val store = ViewModelStore()
        try {
            val vm = VmHarness.build(store)
            VmHarness.awaitStartupLoaded(vm)
            assertTrue(stale.none { it.exists() })
            assertTrue(!receipt.exists())
            assertTrue(app.contentResolver.persistedUriPermissions.none { it.uri == tree })
        } finally { VmHarness.end(store) }
    }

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
        // A thermometer's learned lead (#853), the same.
        vm.bridgeForTest.loadMilkLeadJson("""{"devices":{},"clock":7}""")
        assertTrue("7" in vm.bridgeForTest.milkLeadJson(), "control: loaded")
        val files = app.filesDir
        for (name in stores) {
            File(files, name).writeText(old)
            File(files, "$name.bak").writeText(old)
            File(files, "$name.tmp").writeText(old)
            File(files, "$name.corrupt-1700000000000").writeText(old)
        }
        File(files, "bean-images").mkdirs()
        File(files, "bean-images/bean_1").writeText(old)
        // Shots history refused with their recipe (#1187).
        File(files, coffee.crema.history.RecipeEntryCut.REFUSED_NAME).writeText(old)
        File(files, "relay-lost").mkdirs()
        File(files, "relay-lost/relay-v4-1700000000000.json").writeText(old)
        // A newer build's SQLite history, after a rollback (#310 P0).
        val db = app.getDatabasePath("shots.db").apply { parentFile!!.mkdirs() }
        val dbFiles = listOf("", "-wal", "-shm", "-journal").map { File(db.path + it).apply { writeText(old) } }
        val captures = File(app.getExternalFilesDir(null), "captures").apply { mkdirs() }
        File(captures, "session-20261001-120000.jsonl").writeText(old)

        // D1/D7: saver copies, local configuration and the read-only grant
        // are erased; the original document is not an app-owned copy.
        val tree = android.net.Uri.parse("content://test.documents/tree/synthetic")
        app.contentResolver.takePersistableUriPermission(tree, android.content.Intent.FLAG_GRANT_READ_URI_PERMISSION)
        val savedSource = File(app.noBackupFilesDir, "saver/folder.json").apply {
            parentFile!!.mkdirs()
            writeText(kotlinx.serialization.json.Json.encodeToString(coffee.crema.saver.SaverGrantReceipt(tree.toString(), setOf(tree.toString()))))
        }
        val savedAppearance = File(app.noBackupFilesDir, "saver/appearance.json").apply { writeText(old) }
        val savedFeeds = File(app.noBackupFilesDir, "saver/feeds.json").apply { writeText(old) }
        val savedWeather = File(app.noBackupFilesDir, "saver/weather.json").apply { writeText(old) }
        val copy = File(app.noBackupFilesDir, "saver/copied/device/00000000-0000-4000-8000-000000000000.webp").apply { parentFile!!.mkdirs(); writeText(old) }
        val cache = File(app.cacheDir, "saver/folder/test.webp").apply { parentFile!!.mkdirs(); writeText(old) }
        val stageFiles = listOf("folder-input", "picker-input").map { source ->
            File(app.cacheDir, "saver/$source/photo-stale.input").apply { parentFile!!.mkdirs(); writeText(old) }
        }
        val original = File(app.getExternalFilesDir(null), "synthetic-original.png").apply { writeText(old) }

        vm.eraseAll()
        val done = MainViewModel.ERASED
        VmHarness.idleUntil("the erase", 20_000) { done in vm.ui.value.userMessages }

        val leftovers = files.walkTopDown().filter { it.isFile && it.readText().contains(old) }.map { it.name }.toList()
        assertEquals(emptyList(), leftovers, "files still holding pre-erase data")
        val copies = files.listFiles()!!.map { it.name }
            .filter { it.endsWith(".bak") || it.endsWith(".tmp") || ".corrupt-" in it }
        assertEquals(emptyList(), copies, "store copies left behind")
        assertTrue(captures.listFiles().isNullOrEmpty(), "BLE captures left behind")
        assertTrue((listOf(savedSource, savedAppearance, savedWeather, savedFeeds, copy, cache) + stageFiles).none { it.exists() }, "saver data left behind")
        assertTrue(app.contentResolver.persistedUriPermissions.none { it.uri == tree }, "saver tree grant left behind")
        assertEquals(old, original.readText(), "source original must not be erased")
        assertEquals(emptyList(), dbFiles.filter { it.exists() }.map { it.name }, "shots.db left behind")
        assertTrue(!File(files, "relay-lost").exists(), "relay-lost/ left behind")
        assertTrue(VmHarness.rows(vm).isEmpty())
        assertEquals("""{"machines":{}}""", vm.bridgeForTest.flowCalibrationJson(), "the ledger left in memory")
        assertEquals(coffee.crema.core.CremaBridge().milkLeadJson(), vm.bridgeForTest.milkLeadJson(), "the leads left in memory")
        assertTrue(vm.ui.value.beans.isEmpty())

        VmHarness.end(store)
    }

    /** #853's review: a paired thermometer is forgotten too, so no later save
     *  writes its address back. */
    @Test
    fun eraseForgetsThePairedThermometer() {
        RemoteFixture.writePrefs(coffee.crema.settings.AppPrefs(thermometerAddress = "AA:BB:CC:DD:EE:31", thermometerName = "Decent Temp 01"))
        val store = ViewModelStore()
        try {
            val vm = VmHarness.build(store)
            VmHarness.awaitStartupLoaded(vm)
            assertEquals("AA:BB:CC:DD:EE:31", vm.ui.value.rememberedThermometerAddress, "control: paired")
            val erased = vm.eraseAll()
            VmHarness.onMain("the erase finished") { erased.join() }
            assertEquals(null to null, vm.ui.value.rememberedThermometerAddress to vm.ui.value.rememberedThermometerName)
            vm.setBaristaName("Sam Placeholder")
            VmHarness.idleUntil("a later save") { RemoteFixture.savedPrefs().baristaName == "Sam Placeholder" }
            val saved = RemoteFixture.savedPrefs()
            assertEquals(null to null, saved.thermometerAddress to saved.thermometerName)
        } finally {
            VmHarness.end(store)
        }
    }

    /** The refused recipe entries hold shots: if they stay, the erase says so (#1187). */
    @Test
    fun eraseReportsRefusedRecipeEntriesItCouldNotDelete() {
        val app = ApplicationProvider.getApplicationContext<Application>()
        // A directory with a file in it can't be deleted as a file.
        val stuck = File(app.filesDir, coffee.crema.history.RecipeEntryCut.REFUSED_NAME).apply { mkdirs() }
        File(stuck, "entry").writeText(old)
        val store = ViewModelStore()
        try {
            val vm = VmHarness.build(store)
            VmHarness.awaitStartupLoaded(vm)
            val erased = vm.eraseAll()
            VmHarness.onMain("the erase finished") { erased.join() }
            assertTrue(VmHarness.log(vm).any { "Erase: couldn't delete ${stuck.name}" in it }, "${VmHarness.log(vm)}")
        } finally {
            VmHarness.end(store)
            stuck.deleteRecursively()
        }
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
        VmHarness.end(store)
    }

    /**
     * review-947 follow-up 1: the user taps Erase, leaves and comes back
     * while its disk half still runs. The new ViewModel's load and a restore
     * started on it wait for the erase under the process-wide StoreLock, so
     * the old erase can't delete what the restore wrote.
     */
    @Test
    fun aRestoreStartedDuringAnEraseLandsAfterItAndSurvives() {
        val app = ApplicationProvider.getApplicationContext<Application>()
        val first = ViewModelStore()
        val second = ViewModelStore()
        val release = kotlinx.coroutines.CompletableDeferred<Unit>()
        val maintenanceFile = File(app.filesDir, "maintenance.json")
        val maintenanceOnLoad = kotlinx.coroutines.CompletableDeferred<Pair<String?, Boolean>>()
        val safeFile = coffee.crema.persist.SafeFile
        val previousAfterLoad = safeFile.afterLoad
        fun prefs() = File(app.filesDir, "prefs.json").takeIf { it.exists() }?.readText().orEmpty()
        val lock = countingStoreLock()
        try {
            val vm = VmHarness.build(first)
            shadowOf(Looper.getMainLooper()).idle()
            VmHarness.awaitStartupLoaded(vm)
            vm.setBaristaName("Sam Placeholder")
            VmHarness.idleUntil("the name saved") { "Sam Placeholder" in prefs() }
            val backup = kotlin.test.assertNotNull(VmHarness.backupBytes(vm))
            val capture = File(app.filesDir, "captures/session-20261001-120000.jsonl").apply {
                parentFile!!.mkdirs()
                writeText(old)
            }
            // Hold the erase after the history, before the settings' erase.
            val held = kotlinx.coroutines.CompletableDeferred<Unit>()
            vm.eraseHeldForTest = {
                held.complete(Unit)
                release.await()
            }
            val erased = vm.eraseAll()
            val freshMaintenance = vm.ui.value.maintenance
            VmHarness.idleUntil("the erase held") { held.isCompleted }
            // Observe the returning VM's first maintenance load, before a
            // restore can replace the baseline. The save floor must still be
            // closed for that load; the old Erase isn't opening it for us.
            safeFile.afterLoad = { file ->
                previousAfterLoad(file)
                if (file == maintenanceFile) {
                    maintenanceOnLoad.complete(file.takeIf { it.isFile }?.readText() to safeFile.savesOpen(file))
                }
            }
            // Leave and come back: a new ViewModel, and a restore on it.
            first.clear()
            val back = VmHarness.build(second)
            VmHarness.idle()
            val before = VmHarness.restoredCount(back)
            back.restoreBackupFromText(jsonlOf(backup), MainViewModel.RestoreMode.WIPE)
            // The new ViewModel's startup load and its history's wait at the
            // lock the erase holds; the restore waits for those loads.
            VmHarness.idleUntil("the new ViewModel's loads at the store lock") { lock.waiting.get() >= 2 }
            assertTrue(!back.startupLoad.isCompleted, "the new ViewModel loaded beside the erase")
            assertEquals(before, VmHarness.restoredCount(back), "a restore ran beside the erase")
            release.complete(Unit)
            VmHarness.onMain("the erase finished") { erased.join() }
            assertTrue(!capture.exists(), "the erase stopped before deleting BLE captures")
            val (rawMaintenance, savesWereOpen) = VmHarness.onMain("the returning VM's maintenance load") {
                maintenanceOnLoad.await()
            }
            assertTrue(!savesWereOpen, "Erase opened the new ViewModel's save floor before its load")
            val raw = kotlin.test.assertNotNull(rawMaintenance, "the fresh maintenance baseline was not stored")
            val reread = kotlinx.serialization.json.Json { ignoreUnknownKeys = true }.decodeFromString(
                coffee.crema.core.MaintenanceState.serializer(), raw,
            )
            assertEquals(freshMaintenance, reread)
            VmHarness.awaitRestored(back, before)
            VmHarness.idleUntil("the restored name on disk") { "Sam Placeholder" in prefs() }
            assertEquals("Sam Placeholder", back.ui.value.baristaName)
        } finally {
            release.complete(Unit)
            safeFile.afterLoad = previousAfterLoad
            VmHarness.end(first)
            VmHarness.end(second)
        }
    }

    /** A restore's run takes the StoreLock: it waits while a holder (an erase) runs. */
    @Test
    fun aRestoreRunWaitsForTheStoreLock() {
        val app = ApplicationProvider.getApplicationContext<Application>()
        val store = ViewModelStore()
        fun prefs() = File(app.filesDir, "prefs.json").takeIf { it.exists() }?.readText().orEmpty()
        try {
            val vm = VmHarness.build(store)
            shadowOf(Looper.getMainLooper()).idle()
            VmHarness.awaitStartupLoaded(vm)
            vm.setBaristaName("Sam Placeholder")
            VmHarness.idleUntil("the name saved") { "Sam Placeholder" in prefs() }
            val backup = kotlin.test.assertNotNull(VmHarness.backupBytes(vm))
            vm.setBaristaName("Alex Placeholder")
            VmHarness.idleUntil("the new name saved") { "Alex Placeholder" in prefs() }
            val lock = coffee.crema.persist.StoreLock.mutex
            kotlin.test.assertTrue(lock.tryLock(), "the lock is free")
            val before = VmHarness.restoredCount(vm)
            vm.restoreBackupFromText(jsonlOf(backup), MainViewModel.RestoreMode.WIPE)
            // Its run is counted running as it takes the lock, in one step.
            VmHarness.idleUntil("the restore's run at the lock") { vm.restoreRunning }
            assertEquals(before, VmHarness.restoredCount(vm), "a restore ran while the lock was held")
            lock.unlock()
            VmHarness.awaitRestored(vm, before)
            assertEquals("Sam Placeholder", vm.ui.value.baristaName)
        } finally {
            VmHarness.end(store)
        }
    }

    /** The store lock, counting the callers waiting on it now. */
    private class CountingMutex(private val inner: kotlinx.coroutines.sync.Mutex = kotlinx.coroutines.sync.Mutex()) :
        kotlinx.coroutines.sync.Mutex by inner {
        val waiting = java.util.concurrent.atomic.AtomicInteger()

        override suspend fun lock(owner: Any?) {
            waiting.incrementAndGet()
            try {
                inner.lock(owner)
            } finally {
                waiting.decrementAndGet()
            }
        }
    }

    /** Put a [CountingMutex] in as [coffee.crema.persist.StoreLock]'s (its teardown, `resetForTest`, puts a plain one back). */
    private fun countingStoreLock(): CountingMutex = CountingMutex().also {
        coffee.crema.persist.StoreLock::class.java.getDeclaredField("mutex").apply { isAccessible = true }.set(null, it)
    }

    private fun jsonlOf(zip: ByteArray): String = java.util.zip.ZipInputStream(java.io.ByteArrayInputStream(zip)).use { z ->
        generateSequence { z.nextEntry }.first { it.name.endsWith(".jsonl") }
        z.readBytes().decodeToString()
    }
}
