package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import coffee.crema.beans.BeanLibrary
import coffee.crema.core.ShotBean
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
 * deleted-shots ledger, which the import's dedupe reads. Through the real view
 * model, its stores and the host build of the core.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class DeletedShotsVmTest {
    @org.junit.Before fun openStoreSaves() = coffee.crema.persist.SafeFile.openAllForTest()

    private val store = ViewModelStore()

    @After fun tearDown() { store.clear(); VmHarness.idle() }

    /** A Beanconqueror brew as the import plan carries it: whole seconds. */
    private val brewAt = 1_700_000_123_000L
    private val plan = coreJson.parseToJsonElement(
        """{"shots":[{"beanName":"Kenya","storedShot":{"completedAt":$brewAt,"metadata":{"dose":18.0},"bagDebit":0.0}}]}""",
    ).jsonObject

    private fun imported(at: Long) = StoredShot(
        id = "shot:bc:1",
        completedAtMs = at,
        durationMs = 28_000,
        doseG = 18f,
        brewMethod = "espresso",
        bean = ShotBean(beanId = null, name = "Kenya"),
    )

    private fun vmWith(shots: List<StoredShot>): MainViewModel {
        val dir = VmHarness.app().filesDir
        File(dir, "beanLibrary.json").writeText(coreJson.encodeToString(BeanLibrary.serializer(), BeanLibrary(emptyList(), emptyList(), null)))
        runBlocking { HistoryStore(VmHarness.app(), coreJson).save(shots) }
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitStartupLoaded(vm)
        return vm
    }

    private fun ledgerFile() = File(VmHarness.app().filesDir, DeletedShotStore.FILE_NAME)

    private fun deleted(vm: MainViewModel, id: String) {
        vm.deleteShot(id)
        VmHarness.idleUntil("the ledger written") { ledgerFile().exists() }
    }

    @Test
    fun `a deleted imported shot stays deleted on a re-import, across a restart`() {
        val vm = vmWith(listOf(imported(brewAt)))
        // Here already: the dedupe leaves it out.
        assertTrue(VmHarness.library(vm).buildImportedShots(plan, emptyMap()).isEmpty())
        deleted(vm, "shot:bc:1")
        assertTrue(VmHarness.ownState(vm).history.isEmpty(), "the row is gone")
        assertTrue(VmHarness.library(vm).buildImportedShots(plan, emptyMap()).isEmpty(), "the ledger keeps it out")

        // The ledger is on disk: a fresh start still keeps it out.
        store.clear()
        VmHarness.idle()
        val again = vmWith(emptyList())
        assertTrue(VmHarness.library(again).buildImportedShots(plan, emptyMap()).isEmpty())
    }

    @Test
    fun `a shot with milliseconds is kept out by its second`() {
        // A Crema shot exported to Beanconqueror comes back without its milliseconds.
        val vm = vmWith(listOf(imported(brewAt + 456)))
        deleted(vm, "shot:bc:1")
        assertTrue(VmHarness.library(vm).buildImportedShots(plan, emptyMap()).isEmpty())
    }

    @Test
    fun `Erase all clears the ledger`() {
        val vm = vmWith(listOf(imported(brewAt)))
        deleted(vm, "shot:bc:1")
        vm.eraseAll()
        VmHarness.idleUntil("the ledger erased") { !ledgerFile().exists() }
        assertFalse(ledgerFile().exists())
        assertEquals(1, VmHarness.library(vm).buildImportedShots(plan, emptyMap()).size, "a re-import lands it again")
    }
}
