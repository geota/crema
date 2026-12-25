package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import coffee.crema.beans.BagEmptyPrompt
import coffee.crema.beans.BeanLibrary
import coffee.crema.beans.LibraryStore
import coffee.crema.beans.newBean
import coffee.crema.core.ShotBean
import coffee.crema.history.HistoryStore
import coffee.crema.history.StoredShot
import coffee.crema.history.methodRatioLabel
import coffee.crema.visualizer.storedShotFromBackupJson
import coffee.crema.visualizer.wireShotJson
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
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * What a shot takes from its bag and what moving it gives back (#303), and the
 * prompt after a debit empties a bag (#302), through the real view model and
 * the host build of the core.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class BagDebitVmTest {
    @org.junit.Before fun openStoreSaves() = coffee.crema.persist.SafeFile.openAllForTest()

    private val store = ViewModelStore()

    @After fun tearDown() = VmHarness.end(store)

    private fun bag(id: String, remaining: Float, size: Float, rating: Int = 0) =
        newBean(id, null, null, null, 0L).copy(id = id, remaining = remaining, bagSize = size, rating = rating.toUByte())

    private fun row(id: String, beanId: String, bagDebit: Float?, doseG: Float = 18f) = StoredShot(
        id = id,
        completedAtMs = 1_700_000_000_000,
        durationMs = 28_000,
        doseG = doseG,
        bagDebitG = bagDebit,
        brewMethod = "espresso",
        bean = ShotBean(beanId = beanId, name = beanId),
    )

    private fun vmWith(beans: List<coffee.crema.core.Bean>, shots: List<StoredShot> = emptyList()): MainViewModel {
        val dir = VmHarness.app().filesDir
        val library = BeanLibrary(beans, emptyList(), beans.firstOrNull()?.id)
        File(dir, "beanLibrary.json").writeText(coreJson.encodeToString(BeanLibrary.serializer(), library))
        runBlocking { HistoryStore(VmHarness.app(), coreJson).save(shots) }
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitStartupLoaded(vm)
        return vm
    }

    @Test
    fun `editor_save_keeps_debit - through the view model`() {
        val vm = vmWith(listOf(bag("b", remaining = 200f, size = 250f)))
        val opened = VmHarness.ownState(vm).beans.single()
        vm.logBrew("b", 18f)
        VmHarness.idle()
        assertEquals(182f, vm.remaining("b"))

        vm.updateBean("b", "", null, opened) { it.copy(name = "Renamed") }
        VmHarness.idle()

        assertEquals(182f, vm.remaining("b"), "the form's 200 g doesn't come back")
        assertEquals("Renamed", VmHarness.ownState(vm).beans.single().name)
    }

    @Test
    fun `saving a bag keeps the roaster it files under when the name is the same`() {
        val vm = vmWith(listOf(bag("b", remaining = 200f, size = 250f)))
        vm.addRoaster("Onyx", null, null, null, ""); VmHarness.idle()
        vm.addRoaster("onyx", null, null, null, ""); VmHarness.idle()
        val second = VmHarness.ownState(vm).roasters.last()
        VmHarness.library(vm).mutateBean("b") { it.copy(roasterId = second.id) }
        VmHarness.idle()
        val opened = VmHarness.ownState(vm).beans.single()
        vm.updateBean("b", "Onyx", null, opened) { it.copy(name = "Renamed") }
        VmHarness.idle()
        assertEquals(second.id, VmHarness.ownState(vm).beans.single().roasterId)
    }

    private fun libraryOnDisk(): BeanLibrary =
        coreJson.decodeFromString(BeanLibrary.serializer(), File(VmHarness.app().filesDir, LibraryStore.FILE_NAME).readText())

    /** X70: neither a bag edit nor a sync that holds an old copy of the bag changes its weight, on screen or on disk. */
    @Test
    fun `an ordinary library save can't change a bag's weight`() {
        val vm = vmWith(listOf(bag("b", remaining = 200f, size = 250f)))
        val old = VmHarness.ownState(vm).beans.single()
        vm.logBrew("b", 18f)
        VmHarness.library(vm).mutateBean("b") { old.copy(name = "Renamed") }
        VmHarness.library(vm).editBeanLibrary { lib -> lib.copy(beans = listOf(old.copy(name = "Synced", bagSize = 0f))) }
        VmHarness.library(vm).persistLibrary()
        // A save moves the old file aside first: for a moment there is none.
        VmHarness.idleUntil("the save") { runCatching { libraryOnDisk().beans.single().name }.getOrNull() == "Synced" }
        for (b in listOf(VmHarness.ownState(vm).beans.single(), libraryOnDisk().beans.single())) {
            assertEquals(182f, b.remaining)
            assertEquals(250f, b.bagSize)
        }
    }

    /** X70: a save queued before a debit and written after it has the weight as it is now. */
    @Test
    fun `a queued save of an older library keeps the weight there is now`() {
        val old = BeanLibrary(listOf(bag("b", 200f, 250f), bag("gone", 40f, 250f)), emptyList(), null)
        val file = LibraryStore(VmHarness.app(), coreJson)
        runBlocking {
            file.openSaves()
            val snapshot = file.loadSnapshot().copy(library = old)
            assertTrue(file.save(snapshot) { listOf(bag("b", 182f, 250f)) })
        }
        assertEquals(mapOf("b" to 182f, "gone" to 40f), libraryOnDisk().beans.associate { it.id to it.remaining })
    }

    /** X70: a weight typed while a shot waits to be written would lose the shot's coffee, so it isn't set, and that is said. */
    @Test
    fun `a weight isn't set while a shot waits, nor is a backup made`() {
        val vm = vmWith(listOf(bag("b", remaining = 200f, size = 250f)))
        val history = VmHarness.library(vm).historyStoreForTest
        coffee.crema.history.HistoryStore.faults += coffee.crema.history.MigrationFault.DISK_FULL
        try {
            vm.addManualBrew(brew("b", 18f))
            VmHarness.idleUntil("the shot to wait") { history.bagsWait() && VmHarness.rows(vm).size == 1 }
            val opened = VmHarness.ownState(vm).beans.single()
            vm.updateBean("b", "", null, opened) { it.copy(name = "Renamed", remaining = 90f) }
            VmHarness.idleUntil("the message") { "Still saving a shot. Try again in a moment." in vm.ui.value.userMessages }
            assertEquals("Renamed" to 200f, VmHarness.ownState(vm).beans.single().let { it.name to it.remaining })
            assertNull(VmHarness.backupBytes(vm), "no backup with half a shot")
        } finally {
            coffee.crema.history.HistoryStore.faults.clear()
        }
        VmHarness.onMain("the next save") { history.syncBags() }
        assertEquals(182f, vm.remaining("b"))
    }

    /** X70: Undo of a grind, a rename and a pick are the library's own; the weight stays the store's through a restart. */
    @Test
    fun `what the library changes by itself moves no weight, across a restart`() {
        val vm = vmWith(listOf(bag("b", remaining = 200f, size = 250f)))
        vm.logBrew("b", 18f)
        val opened = VmHarness.ownState(vm).beans.single()
        vm.updateBean("b", "Example roaster", null, opened.copy(remaining = 200f)) { it.copy(name = "Renamed") }
        VmHarness.onMain("the save") { VmHarness.library(vm).persistLibraryNow() }
        assertEquals(182f, vm.remaining("b"))
        store.clear()
        VmHarness.idle()
        // The library's file from before the shot, under the same store: its copy is old, the store is right.
        val file = File(VmHarness.app().filesDir, LibraryStore.FILE_NAME)
        file.writeText(file.readText().replace("182.0", "200.0"))
        val next = VmHarness.build(store)
        VmHarness.awaitStartupLoaded(next)
        assertEquals("Renamed" to 182f, VmHarness.ownState(next.landed()).beans.single().let { it.name to it.remaining })
    }

    @Test
    fun `Remaining and a size typed in the editor land`() {
        val vm = vmWith(listOf(bag("b", remaining = 200f, size = 250f)))
        val opened = VmHarness.ownState(vm).beans.single()
        vm.updateBean("b", "", null, opened) { it.copy(remaining = 90f, bagSize = 340f) }
        VmHarness.idleUntil("the weight") { VmHarness.ownState(vm).beans.single().remaining == 90f }
        assertEquals(90f to 340f, VmHarness.ownState(vm).beans.single().let { it.remaining to it.bagSize })
    }

    @Test
    fun `a Replace restore and an import that replaces a bag bring the file's weight`() {
        val vm = vmWith(listOf(bag("b", remaining = 90f, size = 250f).copy(updatedAt = 4_000_000_000_000)))
        val backup = checkNotNull(VmHarness.backupBytes(vm))
        val archive = File.createTempFile("beans", ".zip").apply {
            deleteOnExit()
            writeBytes(checkNotNull(VmHarness.onMain("the archive") { vm.beansArchiveBytes(coffee.crema.core.ArchiveFormat.CremaLibrary) }))
        }
        vm.logBrew("b", 18f)
        VmHarness.idle()
        assertEquals(72f, vm.remaining("b"))
        VmHarness.restore(vm, backup, MainViewModel.RestoreMode.WIPE)
        assertEquals(90f, vm.remaining("b"), "restored")

        store.clear()
        VmHarness.idle()
        val other = vmWith(listOf(bag("b", remaining = 200f, size = 340f).copy(updatedAt = 1)))
        other.importBeanconquerorUri(android.net.Uri.fromFile(archive))
        VmHarness.idleUntil("the import") { VmHarness.ownState(other).beans.single().updatedAt != 1L }
        assertEquals(90f to 250f, VmHarness.ownState(other).beans.single().let { it.remaining to it.bagSize })
    }

    /** Every shot has landed, and its bag with it (X70). */
    private fun MainViewModel.landed(): MainViewModel = apply {
        VmHarness.idleUntil("the shots to land") { !VmHarness.library(this).historyStoreForTest.bagsWait() }
        VmHarness.idle()
    }

    private fun MainViewModel.remaining(id: String) = VmHarness.ownState(landed()).beans.single { it.id == id }.remaining

    private fun MainViewModel.shot(id: String) = VmHarness.rows(landed()).single { it.id == id }

    /** A logged brew, as the store has it. */
    private fun MainViewModel.logBrew(beanId: String, doseG: Float, yieldG: Float? = 36f): coffee.crema.history.ShotRow = shot(addManualBrew(brew(beanId, doseG, yieldG)).id)

    private fun brew(beanId: String, doseG: Float, yieldG: Float? = 36f) = LibraryController.ManualBrewInput(
        method = "espresso", completedAtMs = 1_700_000_000_000, beanId = beanId, doseG = doseG, waterG = null,
        yieldG = yieldG, grind = null, brewTempC = null, durationMs = 28_000, rating = null, notes = null, nextPlan = null,
    )

    @Test
    fun `a brew records the dose it took`() {
        val vm = vmWith(listOf(bag("a", 100f, 250f)))
        assertEquals(18f, vm.logBrew("a", 18f).bagDebitG)
    }

    @Test
    fun `a brew with no yield still takes its dose and has no ratio`() {
        val vm = vmWith(listOf(bag("a", 100f, 250f)))
        val brew = vm.logBrew("a", 18f, yieldG = null)
        assertEquals(18f, brew.bagDebitG)
        assertEquals(82f, vm.remaining("a"))
        assertEquals(null, brew.yieldG)
        assertEquals(null, brew.methodRatioLabel())
    }

    @Test
    fun `a brew that runs the bag out records what was left`() {
        val vm = vmWith(listOf(bag("a", 10f, 250f)))
        assertEquals(10f, vm.logBrew("a", 18f).bagDebitG)
        assertEquals(0f, vm.remaining("a"))
    }

    @Test
    fun `a brew on an empty bag records nothing taken`() {
        val vm = vmWith(listOf(bag("a", 0f, 250f)))
        assertEquals(0f, vm.logBrew("a", 18f).bagDebitG)
    }

    @Test
    fun `moving a shot credits only what it took`() {
        val vm = vmWith(listOf(bag("a", 100f, 250f)), listOf(row("s", "a", 10f)))
        vm.setShotBean("s", null)
        assertEquals(110f, vm.remaining("a"))
    }

    @Test
    fun `an untracked bag gains nothing`() {
        val vm = vmWith(listOf(bag("a", 0f, 0f)), listOf(row("s", "a", bagDebit = null), row("t", "a", 0f)))
        vm.setShotBean("s", null)
        vm.setShotBean("t", null)
        assertEquals(0f, vm.remaining("a"))
    }

    @Test
    fun `a sizeless bag takes back a recorded debit`() {
        val vm = vmWith(listOf(bag("a", 0f, 0f)), listOf(row("s", "a", 18f)))
        vm.setShotBean("s", null)
        assertEquals(18f, vm.remaining("a"))
    }

    @Test
    fun `a Beanconqueror row records that it took nothing`() {
        val vm = vmWith(listOf(bag("a", 100f, 250f)))
        val plan = coreJson.parseToJsonElement(
            """{"shots":[{"beanId":"a","beanName":"a","storedShot":{"completedAt":1,"metadata":{"dose":18.0},"bagDebit":0.0}}]}""",
        ).jsonObject
        assertEquals(0f, VmHarness.library(vm).buildImportedShots(plan, emptyMap()).single().bagDebitG)
    }

    @Test
    fun `moving a Beanconqueror row gives its bag nothing`() {
        val plan = coreJson.parseToJsonElement(
            """{"shots":[{"beanId":"a","beanName":"a","storedShot":{"completedAt":1,"metadata":{"dose":18.0},"bagDebit":0.0}}]}""",
        ).jsonObject
        val seeded = vmWith(listOf(bag("a", 100f, 250f)))
        val imported = VmHarness.library(seeded).buildImportedShots(plan, emptyMap()).single()
        store.clear()
        VmHarness.idle()
        val vm = vmWith(listOf(bag("a", 100f, 250f)), listOf(imported))
        vm.setShotBean(imported.id, null)
        assertEquals(100f, vm.remaining("a"))
    }

    @Test
    fun `moving five old shots off an empty bag adds nothing`() {
        val shots = (1..5).map { row("s$it", "a", bagDebit = null) }
        val vm = vmWith(listOf(bag("a", 0f, 250f)), shots)
        shots.forEach { vm.setShotBean(it.id, null) }
        assertEquals(0f, vm.remaining("a"))
    }

    @Test
    fun `an old shot still credits its dose while the bag holds grams`() {
        val vm = vmWith(listOf(bag("a", 100f, 250f)), listOf(row("s", "a", bagDebit = null)))
        vm.setShotBean("s", null)
        assertEquals(118f, vm.remaining("a"))
    }

    @Test
    fun `a move debits the new bag and records it`() {
        val vm = vmWith(listOf(bag("a", 100f, 250f), bag("b", 10f, 250f)), listOf(row("s", "a", 18f)))
        vm.setShotBean("s", "b")
        assertEquals(118f, vm.remaining("a"))
        assertEquals(0f, vm.remaining("b"))
        assertEquals(10f, vm.shot("s").bagDebitG)
    }

    /** #488 batch 6: a replay never debits, so a History move gives back
     *  nothing and takes nothing (core `shot_bag_move`). */
    @Test
    fun `a replay moved to another bag gives back and takes nothing`() {
        val replay = row("s", "a", 0f).copy(replay = true)
        val vm = vmWith(listOf(bag("a", 100f, 250f), bag("b", 100f, 250f)), listOf(replay))
        vm.setShotBean("s", "b")
        assertEquals(100f, vm.remaining("a"))
        assertEquals(100f, vm.remaining("b"), "a replay never debits")
        assertEquals(0f, vm.shot("s").bagDebitG, "the row says it took nothing")
        assertEquals(true, vm.shot("s").replay, "the mark stays")
    }

    /** #488 batch 6: the replay mark survives a backup and a reload; a live
     *  row's bytes don't carry it (omitted when false, as the core writes it). */
    @Test
    fun `the replay mark survives a backup round trip and stays off a live row`() {
        val replay = row("s", "a", 0f).copy(replay = true)
        val wire = wireShotJson(replay, forBackup = true)
        assertEquals("true", wire["replay"]?.toString())
        assertEquals(true, storedShotFromBackupJson(wire, coreJson)?.replay)
        assertNull(wireShotJson(row("t", "a", 18f), forBackup = true)["replay"], "a live row's bytes don't change")
        assertNull(wireShotJson(replay)["replay"], "never on the upload wire")
        val vm = vmWith(listOf(bag("a", 100f, 250f)), listOf(replay))
        assertEquals(true, vm.shot("s").replay, "kept by the history store")
    }

    @Test
    fun `a move to no bag clears the record`() {
        val vm = vmWith(listOf(bag("a", 100f, 250f)), listOf(row("s", "a", 18f)))
        vm.setShotBean("s", null)
        assertNull(vm.shot("s").bagDebitG)
    }

    @Test
    fun `a dose edit gives back no more than the row took`() {
        val vm = vmWith(listOf(bag("a", 0f, 250f)), listOf(row("s", "a", 10f)))
        vm.updateManualBrew("s", doseG = 5f)
        assertEquals(5f, vm.remaining("a"))
        assertEquals(5f, vm.shot("s").bagDebitG)
    }

    @Test
    fun `bagDebit survives a backup`() {
        val wire = wireShotJson(row("s", "a", 10.5f), forBackup = true)
        assertEquals(10.5f, storedShotFromBackupJson(wire, coreJson)?.bagDebitG)
    }

    @Test
    fun `an old row stays without bagDebit through a backup`() {
        val wire = wireShotJson(row("s", "a", bagDebit = null), forBackup = true)
        assertFalse("bagDebit" in wire)
    }

    @Test
    fun `bagDebit stays out of an upload`() {
        assertFalse("bagDebit" in wireShotJson(row("s", "a", 10.5f)))
    }

    @Test
    fun `emptying a bag asks what to do with it`() {
        val vm = vmWith(listOf(bag("a", 10f, 250f, rating = 4)))
        vm.logBrew("a", 18f)
        assertEquals(BagEmptyPrompt("a", "a", unrated = false), VmHarness.ownState(vm).bagEmptyPrompt)
    }

    @Test
    fun `a bag that stays above 0 asks nothing`() {
        val vm = vmWith(listOf(bag("a", 100f, 250f)))
        vm.logBrew("a", 18f)
        assertNull(VmHarness.ownState(vm).bagEmptyPrompt)
    }

    @Test
    fun `archiving drops the bag as active`() {
        val vm = vmWith(listOf(bag("a", 10f, 250f, rating = 4)))
        vm.logBrew("a", 18f)
        vm.answerBagEmpty(archive = true)
        VmHarness.idle()
        val own = VmHarness.ownState(vm)
        assertNotNull(own.beans.single().archivedAt)
        assertNull(own.activeBeanId)
        assertNull(own.bagEmptyPrompt)
    }

    @Test
    fun `keeping leaves the bag active`() {
        val vm = vmWith(listOf(bag("a", 10f, 250f, rating = 4)))
        vm.logBrew("a", 18f)
        vm.answerBagEmpty(archive = false)
        VmHarness.idle()
        val own = VmHarness.ownState(vm)
        assertNull(own.beans.single().archivedAt)
        assertEquals("a", own.activeBeanId)
    }

    @Test
    fun `an unrated bag goes on to the rating question`() {
        val vm = vmWith(listOf(bag("a", 10f, 250f)))
        vm.logBrew("a", 18f)
        vm.answerBagEmpty(archive = false)
        assertEquals(true, VmHarness.ownState(vm).bagEmptyPrompt?.askingRating)
        vm.dismissBagEmptyPrompt()
        assertNull(VmHarness.ownState(vm).bagEmptyPrompt)
    }
}
