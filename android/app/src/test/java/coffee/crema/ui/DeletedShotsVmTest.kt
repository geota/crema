package coffee.crema.ui

import android.app.Application
import android.net.Uri
import androidx.lifecycle.ViewModelStore
import coffee.crema.beans.BeanLibrary
import coffee.crema.history.DeletedShotStore
import coffee.crema.history.HistoryStore
import coffee.crema.history.StoredShot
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

    @After fun tearDown() { store.clear(); VmHarness.idle() }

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

    @Test
    fun `a deleted imported shot stays deleted on a re-import, across a restart`() {
        val vm = vmWith()
        import(vm)
        assertEquals(2, shots(vm).size)
        val gone = shots(vm).first()
        vm.deleteShot(gone.id)
        VmHarness.idleUntil("the ledger written") { ledgerFile().exists() }
        assertEquals(1, shots(vm).size)

        import(vm)
        assertEquals(1, shots(vm).size, "the deleted brew stays out, and the other isn't doubled")
        assertFalse(shots(vm).any { it.completedAtMs == gone.completedAtMs })

        // The ledger is on disk: a fresh start still keeps it out, through the
        // import's wait for the ledger's load.
        store.clear()
        VmHarness.idle()
        val kept = shots(vm).single()
        val again = vmWith(listOf(StoredShot(id = kept.id, completedAtMs = kept.completedAtMs, durationMs = kept.durationMs, bean = kept.bean)))
        import(again)
        assertEquals(1, shots(again).size)
    }

    @Test
    fun `Erase all clears the ledger, and a re-import lands the brew again`() {
        val vm = vmWith()
        import(vm)
        vm.deleteShot(shots(vm).first().id)
        VmHarness.idleUntil("the ledger written") { ledgerFile().exists() }
        vm.eraseAll()
        VmHarness.idleUntil("the ledger erased") { !ledgerFile().exists() && shots(vm).isEmpty() }
        import(vm)
        assertEquals(2, shots(vm).size)
    }

    @Test
    fun `a delete is on the ledger before its row leaves the store`() {
        val vm = vmWith()
        import(vm)
        val (a, b) = shots(vm)
        // Two deletes back to back: each key is on the ledger at once, with no save in between.
        vm.deleteShot(a.id)
        vm.deleteShot(b.id)
        assertTrue(shots(vm).isEmpty())
        import(vm)
        assertTrue(shots(vm).isEmpty(), "neither comes back, saved or not")
        VmHarness.idleUntil("the ledger written") { ledgerFile().exists() && ledgerFile().readText().count { it == '{' } == 2 }
    }
}
