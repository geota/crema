package coffee.crema.ui

import android.app.Application
import android.net.Uri
import androidx.lifecycle.ViewModelStore
import coffee.crema.beans.BeanLibrary
import coffee.crema.history.DeletedShotStore
import coffee.crema.history.HistoryStore
import coffee.crema.history.StoredShot
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.jsonObject
import org.junit.After
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

/**
 * A deleted shot stays deleted when the same archive is imported again (#723):
 * Android removes the row, so the delete puts its import key on the
 * deleted-shots ledger, which the import reads. Through the real import
 * (`importBeanconquerorUri` on a file), the view model, its stores and the
 * host build of the core.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class DeletedShotsVmTest {
    @org.junit.Before fun openStoreSaves() = coffee.crema.persist.SafeFile.openAllForTest()

    private val store = ViewModelStore()

    @After fun tearDown() = VmHarness.end(store)

    /** The core's Beanconqueror golden: two espresso brews, on two bags. */
    private val bcFile: File by lazy {
        val golden = coreJson.parseToJsonElement(
            File("../../core/de1-domain/tests/fixtures/archives/beanconqueror.golden.json").readText(),
        ).jsonObject.getValue("main")
        File.createTempFile("Beanconqueror", ".json").apply {
            deleteOnExit()
            writeText(golden.toString())
        }
    }

    private fun vmWith(shots: List<StoredShot> = emptyList()): MainViewModel {
        val dir = VmHarness.app().filesDir
        File(dir, "beanLibrary.json").writeText(coreJson.encodeToString(BeanLibrary.serializer(), BeanLibrary(emptyList(), emptyList(), null)))
        runBlocking { HistoryStore(VmHarness.app(), coreJson).save(shots) }
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitStartupLoaded(vm)
        return vm
    }

    private fun shots(vm: MainViewModel) = VmHarness.library(vm).historyRows()

    /**
     * Import the golden file through the real path; settles once it said how
     * it went (a notice, or the "Imported …" status).
     */
    private fun import(vm: MainViewModel) {
        val before = vm.ui.value.let { it.userMessages.size to it.status }
        vm.importBeanconquerorUri(Uri.fromFile(bcFile))
        VmHarness.idleUntil("the import") {
            val now = vm.ui.value
            now.userMessages.size > before.first || now.status != before.second
        }
    }

    private fun ledgerFile() = File(VmHarness.app().filesDir, DeletedShotStore.FILE_NAME)

    /** Delete [id] and wait for the delete to reach the disk: the ledger and the row. */
    private fun deleteWritten(vm: MainViewModel, id: String) {
        val written = checkNotNull(vm.deleteShot(id)) { "no shot $id" }
        VmHarness.onMain("the delete of $id written") { written.join() }
    }

    @Test
    fun `a deleted imported shot stays deleted on a re-import, across a restart`() {
        val vm = vmWith()
        import(vm)
        assertEquals(2, shots(vm).size)
        val gone = shots(vm).first()
        deleteWritten(vm, gone.id)
        assertTrue(ledgerFile().exists())
        assertFalse(gone.id in VmHarness.truthIds(vm), "the row is off the disk too")
        assertEquals(1, shots(vm).size)

        import(vm)
        assertEquals(1, shots(vm).size, "the deleted brew stays out, and the other isn't doubled")
        // And the notice says so (#729).
        assertEquals("Already imported — nothing new to add · 1 deleted shot left out", vm.ui.value.userMessages.last())
        assertFalse(shots(vm).any { it.completedAtMs == gone.completedAtMs })

        // The ledger is on disk: a fresh start still keeps it out, through the
        // import's wait for the ledger's load. The next build waits for every
        // coroutine the ended ViewModel left (VmHarness.settleEnded).
        store.clear()
        val kept = shots(vm).single()
        val again = vmWith(listOf(StoredShot(id = kept.id, completedAtMs = kept.completedAtMs, durationMs = kept.durationMs, bean = kept.bean)))
        assertEquals(1, shots(again).size, "the deleted shot didn't come back with the history")
        import(again)
        assertEquals(1, shots(again).size)
    }

    /** What a restore plan reads of this device. */
    private fun localState(vm: MainViewModel) = VmHarness.onMain("the local state") {
        VmHarness.library(vm).restoreSink(
            LibraryController.RestoreDeps(
                machineBusy = { false },
                totalLitres = { 0.0 },
                restoreRecipes = { _, _, _, _, _ -> error("read only") },
                restoreSettings = { error("read only") },
                restoreMaintenance = { error("read only") },
            ),
        ).localState()
    }

    /**
     * #1013: a ledger file that doesn't read may be missing deletes, so the
     * restore plan hears it couldn't be read (Merge is refused) until Erase
     * all data. A delete meanwhile still goes on the ledger, with its id.
     */
    @Test
    fun `an unreadable ledger is reported to the restore plan until Erase all`() {
        ledgerFile().writeText("{not json")
        val vm = vmWith(listOf(StoredShot(id = "shot-1", completedAtMs = 1_700_000_000_100, durationMs = 30_000)))
        assertTrue(localState(vm).deletedShotsUnavailable)
        deleteWritten(vm, "shot-1")
        val after = localState(vm)
        assertTrue(after.deletedShotsUnavailable, "a delete doesn't make up for what was lost")
        assertEquals(listOf("shot-1" to 1_700_000_000_100L), after.deletedShots.map { it.shotId to it.completedAt })
        vm.eraseAll()
        // The file goes before the flag clears, on the erase's own thread:
        // wait for both, or a slow runner reads the flag in between.
        VmHarness.idleUntil("the ledger erased") { !ledgerFile().exists() && !localState(vm).deletedShotsUnavailable }
        assertFalse(localState(vm).deletedShotsUnavailable)
    }

    @Test
    fun `a readable ledger, or none, is not reported unavailable`() {
        assertFalse(localState(vmWith()).deletedShotsUnavailable)
    }

    @Test
    fun `Erase all clears the ledger, and a re-import lands the brew again`() {
        val vm = vmWith()
        import(vm)
        deleteWritten(vm, shots(vm).first().id)
        vm.eraseAll()
        VmHarness.idleUntil("the ledger erased") { !ledgerFile().exists() && shots(vm).isEmpty() }
        import(vm)
        assertEquals(2, shots(vm).size)
    }

    /**
     * #944 (X28): the ledger rides a backup, so a device restored from it, in
     * either mode, doesn't re-import a shot deleted before the backup.
     */
    @Test
    fun `a restored device keeps a deleted shot out of a re-import`() {
        val vm = vmWith()
        import(vm)
        val gone = shots(vm).first()
        deleteWritten(vm, gone.id)
        val backup = checkNotNull(VmHarness.backupBytes(vm))
        for (mode in listOf(MainViewModel.RestoreMode.MERGE, MainViewModel.RestoreMode.WIPE)) {
            // The same history, but no ledger: what a device that never saw
            // the delete holds.
            VmHarness.end(store)
            assertTrue(ledgerFile().delete())
            val fresh = VmHarness.build(store)
            VmHarness.awaitStartupLoaded(fresh)
            assertFalse(ledgerFile().exists())
            VmHarness.restore(fresh, backup, mode)
            VmHarness.idleUntil("the ledger restored ($mode)") { ledgerFile().exists() }
            assertEquals(1, shots(fresh).size, "$mode: the backup's one shot")
            import(fresh)
            assertEquals(1, shots(fresh).size, "$mode: the deleted brew stays out, and the other isn't doubled")
            assertFalse(shots(fresh).any { it.completedAtMs == gone.completedAtMs })
        }
    }

    @Test
    fun `a delete is on the ledger before its row leaves the store`() {
        val vm = vmWith()
        import(vm)
        val (a, b) = shots(vm)
        // Two deletes back to back: each key is on the ledger at once, with no
        // save in between. The rows go once the ledger is saved (#1082 review).
        val first = checkNotNull(vm.deleteShot(a.id))
        val second = checkNotNull(vm.deleteShot(b.id))
        import(vm)
        VmHarness.onMain("both deletes written") { first.join(); second.join() }
        assertTrue(shots(vm).isEmpty(), "neither comes back, saved or not")
        assertEquals(2, ledgerFile().readText().count { it == '{' })
    }

    /**
     * #754: the user deletes a shot and leaves before its delete reaches the
     * disk. The ViewModel ends with the row gone from memory and still on
     * disk; the delete still lands, so the next start doesn't bring it back.
     */
    @Test
    fun `a delete reaches the disk though the ViewModel ends before it`() {
        val vm = vmWith()
        import(vm)
        VmHarness.idleUntil("the import written") { VmHarness.truthIds(vm).size == 2 }
        val gone = shots(vm).first()
        // Hold the delete, suspended, between the history save and the row's
        // delete: where a slow save leaves it when the user leaves.
        val held = kotlinx.coroutines.CompletableDeferred<Unit>()
        val release = kotlinx.coroutines.CompletableDeferred<Unit>()
        VmHarness.library(vm).deleteSavedForTest = {
            held.complete(Unit)
            release.await()
        }
        val written = checkNotNull(vm.deleteShot(gone.id))
        VmHarness.idleUntil("the delete held") { held.isCompleted }
        // The app leaves: the ViewModel's scope ends, then the delete goes on.
        store.clear()
        release.complete(Unit)
        VmHarness.onMain("the delete written") { written.join() }
        assertFalse(gone.id in VmHarness.truthIds(vm), "the row is off the disk")
        val again = VmHarness.build(store)
        VmHarness.awaitStartupLoaded(again)
        assertFalse(shots(again).any { it.id == gone.id }, "the deleted shot stays deleted")
        assertEquals(1, shots(again).size)
    }

    /**
     * #760: a delete held past its ViewModel's end, while a new ViewModel's
     * store takes the history file over. The old store's delete fails Closed;
     * it waits in the journal instead of throwing out of its job, and the
     * next start applies it.
     */
    @Test
    fun `a delete that finds the file taken over waits in the journal`() {
        val vm = vmWith()
        import(vm)
        VmHarness.idleUntil("the import written") { VmHarness.truthIds(vm).size == 2 }
        val gone = shots(vm).first()
        val held = kotlinx.coroutines.CompletableDeferred<Unit>()
        val release = kotlinx.coroutines.CompletableDeferred<Unit>()
        VmHarness.library(vm).deleteSavedForTest = {
            held.complete(Unit)
            release.await()
        }
        val written = checkNotNull(vm.deleteShot(gone.id))
        VmHarness.idleUntil("the delete held") { held.isCompleted }
        store.clear()
        // A new ViewModel's store takes the file over while the delete waits.
        val second = ViewModelStore()
        val taker = VmHarness.build(second)
        VmHarness.awaitStartupLoaded(taker)
        release.complete(Unit)
        var failure: Throwable? = null
        written.invokeOnCompletion { failure = it }
        VmHarness.onMain("the delete done") { written.join() }
        // Its scope ended, so a clean finish reads as a cancellation; a Closed thrown out of it wouldn't.
        assertTrue(failure == null || failure is kotlinx.coroutines.CancellationException, "the delete threw: $failure")
        VmHarness.end(second)
        val again = VmHarness.build(store)
        VmHarness.awaitStartupLoaded(again)
        assertFalse(shots(again).any { it.id == gone.id }, "the journaled delete lands at the next start")
    }

    /** [vm]'s next delete, held between the history save and the row's delete until the returned gate completes. */
    private fun holdDelete(vm: MainViewModel, id: String): Pair<kotlinx.coroutines.CompletableDeferred<Unit>, kotlinx.coroutines.Job> {
        val held = kotlinx.coroutines.CompletableDeferred<Unit>()
        val release = kotlinx.coroutines.CompletableDeferred<Unit>()
        VmHarness.library(vm).deleteSavedForTest = {
            held.complete(Unit)
            release.await()
        }
        val written = checkNotNull(vm.deleteShot(id))
        VmHarness.idleUntil("the delete held") { held.isCompleted }
        return release to written
    }

    /**
     * #1313: a Replace started while a delete is still landing waits for it,
     * then brings the shot back: what the backup holds is what History shows,
     * on screen and on disk.
     */
    @Test
    fun `a Replace started while a delete lands brings the shot back`() {
        val vm = vmWith()
        import(vm)
        VmHarness.idleUntil("the import written") { VmHarness.truthIds(vm).size == 2 }
        val backup = checkNotNull(VmHarness.backupBytes(vm))
        val all = shots(vm).map { it.id }.toSet()
        val (release, written) = holdDelete(vm, all.first())
        var wroteRows = false
        VmHarness.library(vm).beforeRestoreRows = { wroteRows = true }
        val before = VmHarness.restoredCount(vm)
        val restore = kotlinx.coroutines.CoroutineScope(kotlinx.coroutines.Dispatchers.Main).launch {
            vm.restoreBackupBytes(backup, MainViewModel.RestoreMode.WIPE)
        }
        // Long enough for a restore that doesn't wait to write its rows.
        runCatching { VmHarness.idleUntil("rows written over the delete", timeoutMs = 1_000) { wroteRows } }
        val early = wroteRows
        release.complete(Unit)
        VmHarness.awaitJob("the delete", written)
        VmHarness.awaitJob("the restore", restore)
        VmHarness.awaitRestored(vm, before)
        assertEquals(all, shots(vm).map { it.id }.toSet(), "every shot of the backup (rows written before the delete landed: $early)")
        assertEquals(all, VmHarness.truthIds(vm), "on disk too")
        assertFalse(early, "no row is written while the delete is owed")
    }

    /** #1313: a delete that doesn't land in time stops the restore before it changes anything, and says why. */
    @Test
    fun `a Replace over a delete that never lands changes nothing and says so`() {
        val vm = vmWith()
        import(vm)
        VmHarness.idleUntil("the import written") { VmHarness.truthIds(vm).size == 2 }
        val backup = checkNotNull(VmHarness.backupBytes(vm))
        val (gone, kept) = shots(vm).map { it.id }
        val (release, written) = holdDelete(vm, gone)
        VmHarness.library(vm).historyStoreForTest.deletesWaitMs = 50
        val before = VmHarness.restoredCount(vm)
        VmHarness.onMain("the restore") { vm.restoreBackupBytes(backup, MainViewModel.RestoreMode.WIPE) }
        assertEquals(before, VmHarness.restoredCount(vm))
        assertTrue("a deleted shot is still being removed" in vm.ui.value.userMessages.last(), vm.ui.value.userMessages.last())
        assertEquals(listOf(kept), shots(vm).map { it.id })
        release.complete(Unit)
        VmHarness.awaitJob("the delete", written)
        // Run again once it has landed: everything is back.
        VmHarness.restore(vm, backup, MainViewModel.RestoreMode.WIPE)
        assertEquals(setOf(gone, kept), VmHarness.truthIds(vm))
    }

    /**
     * #759 review: the ledger reaches the disk before the row leaves it, so a
     * crash between the two still keeps a re-import out.
     */
    @Test
    fun `the row's delete waits for the ledger on disk`() {
        val vm = vmWith()
        import(vm)
        VmHarness.idleUntil("the import written") { VmHarness.truthIds(vm).size == 2 }
        val gone = shots(vm).first()
        val held = java.util.concurrent.CountDownLatch(1)
        val release = java.util.concurrent.CountDownLatch(1)
        coffee.crema.persist.SafeFile.beforeRename = { tmp ->
            if (tmp.name.startsWith(DeletedShotStore.FILE_NAME)) {
                held.countDown()
                release.await(10, java.util.concurrent.TimeUnit.SECONDS)
            }
        }
        try {
            val written = checkNotNull(vm.deleteShot(gone.id))
            VmHarness.idleUntil("the ledger write held") { held.count == 0L }
            VmHarness.idle()
            // The delete waits for the ledger before it touches the row at all:
            // its first step, taking the row from every reader, hasn't run.
            assertTrue(gone.id in shots(vm).map { it.id }, "the row stays listed until the ledger is on disk")
            assertTrue(gone.id in VmHarness.truthIds(vm), "the row stays on disk until the ledger is")
            release.countDown()
            VmHarness.onMain("the delete written") { written.join() }
            assertTrue(ledgerFile().exists())
            assertFalse(gone.id in VmHarness.truthIds(vm), "then the row goes")
        } finally {
            release.countDown()
            coffee.crema.persist.SafeFile.beforeRename = {}
        }
    }
    /**
     * #1034 A6: the ledger's save failed, so the delete doesn't go ahead. The
     * row stays on the disk and comes back to the list, and the ledger keeps
     * no entry for it: a row gone without its entry would let a Merge from an
     * older backup bring the shot back after a restart.
     */
    @Test
    fun `a delete whose ledger save fails keeps the row`() {
        val vm = vmWith(listOf(StoredShot(id = "shot-1", completedAtMs = 1_700_000_000_100, durationMs = 30_000, visualizerId = "viz-1")))
        coffee.crema.persist.SafeFile.beforeRename = { tmp ->
            if (tmp.name.startsWith(DeletedShotStore.FILE_NAME)) throw java.io.IOException("synthetic ledger write failure")
        }
        try {
            // Also on Visualizer: a delete that fails here removes nothing there (#1082 review).
            val written = checkNotNull(vm.deleteShot("shot-1", alsoOnVisualizer = true))
            // The delete's whole work: its undo, the notice, and no tombstone.
            VmHarness.onMain("the failed delete") { written.join() }
        } finally {
            coffee.crema.persist.SafeFile.beforeRename = {}
        }
        VmHarness.idle()
        assertTrue(vm.visualizer.shotTombstones.isEmpty(), "no tombstone, so no remote delete")
        assertTrue("shot-1" in VmHarness.truthIds(vm), "the row stays on the disk")
        assertEquals(listOf("shot-1"), shots(vm).map { it.id }, "and back in the list")
        assertTrue(localState(vm).deletedShots.none { it.shotId == "shot-1" }, "no ledger entry for a shot still here")
        assertTrue(vm.ui.value.userMessages.any { it.startsWith("The shot wasn't deleted") }, "${vm.ui.value.userMessages}")

        // The next delete, with the ledger writable again, goes through, tombstone and all.
        val again = checkNotNull(vm.deleteShot("shot-1", alsoOnVisualizer = true))
        VmHarness.onMain("the delete written") { again.join() }
        assertFalse("shot-1" in VmHarness.truthIds(vm))
        assertTrue(ledgerFile().readText().contains("shot-1"))
        VmHarness.idleUntil("the tombstone", 10_000) { vm.visualizer.shotTombstones.isNotEmpty() }
    }
}
