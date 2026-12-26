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

    /** Read again when a save is swapping the file. */
    private fun libraryOnDisk(): BeanLibrary {
        var read: BeanLibrary? = null
        VmHarness.idleUntil("the library's file") {
            read = runCatching { coreJson.decodeFromString(BeanLibrary.serializer(), File(VmHarness.app().filesDir, LibraryStore.FILE_NAME).readText()) }.getOrNull()
            read != null
        }
        return read!!
    }

    /** X70: neither a bag edit nor a sync that holds an old copy of the bag changes its weight, on screen or on disk. */
    @Test
    fun `an ordinary library save can't change a bag's weight`() {
        val vm = vmWith(listOf(bag("b", remaining = 200f, size = 250f)))
        val old = VmHarness.ownState(vm).beans.single()
        vm.logBrew("b", 18f)
        VmHarness.library(vm).mutateBean("b") { old.copy(name = "Renamed") }
        VmHarness.library(vm).editBeanLibrary { lib -> lib.copy(beans = listOf(old.copy(name = "Synced", bagSize = 0f))) }
        VmHarness.library(vm).persistLibrary()
        VmHarness.idleUntil("the save") { libraryOnDisk().beans.single().name == "Synced" }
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

    @Test
    fun `Remaining and a size typed in the editor land`() {
        val vm = vmWith(listOf(bag("b", remaining = 200f, size = 250f)))
        val opened = VmHarness.ownState(vm).beans.single()
        vm.updateBean("b", "", null, opened) { it.copy(remaining = 90f, bagSize = 340f) }
        VmHarness.settleBags(vm)
        assertEquals(90f to 340f, VmHarness.ownState(vm).beans.single().let { it.remaining to it.bagSize })
    }

    @Test
    fun `a Replace restore and an import that replaces a bag bring the file's weight`() {
        val vm = vmWith(listOf(bag("b", remaining = 90f, size = 250f).copy(updatedAt = 1_000)))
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
        val other = vmWith(listOf(bag("b", remaining = 200f, size = 340f).copy(name = "Older name", updatedAt = 1)))
        other.importBeanconquerorUri(android.net.Uri.fromFile(archive))
        VmHarness.idleUntil("the import") { VmHarness.ownState(other).beans.single().name == "b" }
        assertEquals(90f to 250f, VmHarness.ownState(other).beans.single().let { it.remaining to it.bagSize })
    }

    private fun MainViewModel.remaining(id: String): Float? {
        VmHarness.settleBags(this)
        return VmHarness.ownState(this).beans.single { it.id == id }.remaining
    }

    private fun MainViewModel.shot(id: String): coffee.crema.history.ShotRow {
        VmHarness.settleBags(this)
        return VmHarness.rows(this).single { it.id == id }
    }

    private fun MainViewModel.logBrew(beanId: String, doseG: Float, yieldG: Float? = 36f): StoredShot = VmHarness.whole(this, addManualBrew(
        LibraryController.ManualBrewInput(
            method = "espresso", completedAtMs = 1_700_000_000_000, beanId = beanId, doseG = doseG, waterG = null,
            yieldG = yieldG, grind = null, brewTempC = null, durationMs = 28_000, rating = null, notes = null, nextPlan = null,
        ),
    ).also { VmHarness.settleBags(this) }.id)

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

    // ── On history.db (X70) ──────────────────────────────────────────────

    private fun fullStorage(on: Boolean) {
        if (on) HistoryStore.faults += coffee.crema.history.MigrationFault.DISK_FULL else HistoryStore.faults.clear()
    }

    /** One second of flow: an aborted pull. */
    private fun abortedPull(vm: MainViewModel) {
        val bridge = VmHarness.bridge(vm)
        fun apply(raw: String) { VmHarness.deliverCoreOutput(vm, raw); VmHarness.drainCoreLane(vm); VmHarness.idle() }
        apply(bridge.onNotification(coffee.crema.core.NotificationSource.DE1_STATE, byteArrayOf(4, 5), 1_000uL))
        apply(bridge.onNotification(coffee.crema.core.NotificationSource.DE1_SHOT_SAMPLE, intArrayOf(
            0x12, 0x34, 0x90, 0x00, 0x28, 0x00, 0x5C, 0x80, 0x00, 0x58, 0x00, 0x5A, 0x00, 0x5D, 0x00, 0x60, 0x40, 3, 0x96,
        ).map { it.toByte() }.toByteArray(), 1_250uL))
        apply(bridge.onNotification(coffee.crema.core.NotificationSource.DE1_STATE, byteArrayOf(2, 0), 2_000uL))
        VmHarness.idleUntil("the discard") { VmHarness.ownState(vm).discardToastMessage != null }
    }

    @Test
    fun `an aborted pull takes its coffee at once and its Undo takes no more, also after full storage`() {
        for (full in listOf(false, true)) {
            val vm = vmWith(listOf(bag("a", 200f, 250f)))
            try {
                VmHarness.closeRoute(vm)
                fullStorage(full)
                abortedPull(vm)
                if (full) {
                    VmHarness.idleUntil("the try") { VmHarness.library(vm).bagWork?.isCompleted == true }
                    assertEquals(200f, VmHarness.ownState(vm).beans.single().remaining)
                    fullStorage(false)
                }
                if (!full) assertTrue(vm.remaining("a")!! < 200f)
                vm.undoDiscardShot()
                VmHarness.idleUntil("the kept shot") { VmHarness.rows(vm).isNotEmpty() }
                val left = vm.remaining("a")!!
                val taken = assertNotNull(vm.shot(VmHarness.rows(vm).single().id).bagDebitG)
                assertTrue(taken > 0f)
                assertEquals(200f - taken, left, "once (full: $full)")
            } finally {
                fullStorage(false)
                store.clear()
                VmHarness.idle()
                runBlocking { HistoryStore(VmHarness.app(), coreJson).erase() }
            }
        }
    }

    @Test
    fun `erase takes a discarded shot and its Undo along`() {
        val vm = vmWith(listOf(bag("a", 200f, 250f)))
        abortedPull(vm)
        val erase = VmHarness.onMain("erase") { vm.eraseAll() }
        assertNull(VmHarness.ownState(vm).discardToastMessage)
        VmHarness.idleUntil("the erase") { erase.isCompleted }
        vm.undoDiscardShot()
        VmHarness.idle()
        assertTrue(VmHarness.rows(vm).isEmpty())
    }

    @Test
    fun `a weight can't be typed, nor a backup made, while a shot waits to be saved`() {
        val vm = vmWith(listOf(bag("a", 200f, 250f)))
        try {
            fullStorage(true)
            vm.addManualBrew(LibraryController.ManualBrewInput(
                method = "espresso", completedAtMs = 1_700_000_000_000, beanId = "a", doseG = 18f, waterG = null,
                yieldG = 36f, grind = null, brewTempC = null, durationMs = 28_000, rating = null, notes = null, nextPlan = null,
            ))
            vm.updateBean("a", "", null, VmHarness.ownState(vm).beans.single()) { it.copy(name = "Renamed", remaining = 90f) }
            VmHarness.idleUntil("the refusal") { VmHarness.advance(50); "The bag was saved, but its weight wasn't changed: a shot is still being saved. Try again in a moment." in VmHarness.ownState(vm).userMessages }
            VmHarness.ownState(vm).beans.single().let { assertEquals("Renamed" to 200f, it.name to it.remaining, "the rest is saved") }
            assertNull(VmHarness.backupBytes(vm))
            assertTrue(VmHarness.ownState(vm).userMessages.any { it.startsWith("1 shot is still being saved.") })
            fullStorage(false)
            VmHarness.onMain("the shot saved") { VmHarness.library(vm).historyStoreForTest.flush() }
            assertEquals(182f, vm.remaining("a"))
            assertNotNull(VmHarness.backupBytes(vm))
        } finally {
            fullStorage(false)
        }
    }

    @Test
    fun `an imported shot file that asks to take from a bag takes nothing`() {
        val vm = vmWith(listOf(bag("a", 200f, 250f)))
        val flat = coreJson.encodeToString(StoredShot.serializer(), row("outside", "a", bagDebit = null))
        val file = File.createTempFile("shots", ".json").apply {
            deleteOnExit()
            writeText("[" + flat.dropLast(1) + ",\"debitNow\":{\"kind\":\"new\",\"doseG\":18}}]")
        }
        vm.importShots(android.net.Uri.fromFile(file))
        VmHarness.idleUntil("the import") { VmHarness.rows(vm).any { it.id == "outside" } }
        VmHarness.onMain("the save") { VmHarness.library(vm).historyStoreForTest.flush() }
        assertEquals(200f, vm.remaining("a"))
    }

    @Test
    fun `an import skips and names a bag it can't weigh`() {
        val source = vmWith(listOf(bag("a", 90f, 250f).copy(name = "Example bag", updatedAt = 1_000)))
        val archive = File.createTempFile("beans", ".zip").apply {
            deleteOnExit()
            writeBytes(checkNotNull(VmHarness.onMain("the archive") { source.beansArchiveBytes(coffee.crema.core.ArchiveFormat.CremaLibrary) }))
        }
        store.clear()
        VmHarness.idle()
        val vm = vmWith(listOf(bag("a", 200f, 340f).copy(name = "Example bag", updatedAt = 1)))
        try {
            fullStorage(true)
            vm.importBeanconquerorUri(android.net.Uri.fromFile(archive))
            VmHarness.idleUntil("the import") { "Not updated: Example bag." in VmHarness.ownState(vm).status }
            assertEquals(200f to 340f, VmHarness.ownState(vm).beans.single().let { it.remaining to it.bagSize })
        } finally {
            fullStorage(false)
        }
    }

    private fun MainViewModel.logFull(beanId: String) {
        fullStorage(true)
        addManualBrew(LibraryController.ManualBrewInput(
            method = "espresso", completedAtMs = 1_700_000_000_000, beanId = beanId, doseG = 18f, waterG = null,
            yieldG = 36f, grind = null, brewTempC = null, durationMs = 28_000, rating = null, notes = null, nextPlan = null,
        ))
        VmHarness.idleUntil("the shot in the journal") { VmHarness.library(this).historyUnsaved.isNotEmpty() }
    }

    private fun relaunch(vms: ViewModelStore = store): MainViewModel {
        vms.clear()
        VmHarness.idle()
        return VmHarness.build(store).also { VmHarness.idle(); VmHarness.awaitStartupLoaded(it) }
    }

    @Test
    fun `a size typed while a shot waits keeps what the shot took`() {
        val vm = vmWith(listOf(bag("a", 100f, 250f)))
        try {
            vm.logFull("a")
            val opened = VmHarness.ownState(vm).beans.single()
            assertEquals(100f, opened.remaining)
            vm.updateBean("a", "", null, opened) { it.copy(bagSize = 500f) }
            fullStorage(false)
            // The next try is behind a delay on Main's clock.
            VmHarness.advanceUntil("the size") { VmHarness.library(vm).bagsSettledForTest }
            assertEquals(82f to 500f, VmHarness.ownState(vm).beans.single().let { it.remaining to it.bagSize })
        } finally {
            fullStorage(false)
        }
    }

    @Test
    fun `storage that recovers lets a waiting shot take, without another edit`() {
        val vm = vmWith(listOf(bag("a", 200f, 250f)))
        try {
            vm.logFull("a")
            fullStorage(false)
            VmHarness.library(vm).checkStorage()
            VmHarness.idleUntil("the shot saved") { VmHarness.library(vm).historyUnsaved.isEmpty() }
            assertEquals(182f, vm.remaining("a"))
        } finally {
            fullStorage(false)
        }
    }

    /** The library can't be saved with history's id; history is opened again, and then the app is killed. */
    @Test
    fun `an id the library never saved doesn't pass for a saved one`() {
        val inTheWay = File(VmHarness.app().filesDir, "${LibraryStore.FILE_NAME}.tmp")
        runBlocking { LibraryStore(VmHarness.app(), coreJson).save(BeanLibrary(listOf(bag("a", 200f, 250f)), emptyList(), null)) }
        File(inTheWay, "x").mkdirs()
        try {
            val vm = VmHarness.build(store).also { VmHarness.idle(); VmHarness.awaitStartupLoaded(it) }
            vm.logBrew("a", 18f)
            VmHarness.onMain("history opened again") { VmHarness.library(vm).historyStoreForTest.libraryRead() }
            vm.startNewBean()
            vm.updateBean(VmHarness.ownState(vm).draftBean!!.id, "") { it.copy(name = "Example bag two", remaining = 250f, bagSize = 250f) }
            VmHarness.idle()
            VmHarness.onMain("and again") { VmHarness.library(vm).historyStoreForTest.libraryRead() }
            val second = VmHarness.ownState(vm).beans.single { it.id != "a" }
            assertEquals(182f, vm.remaining("a"))
            vm.logBrew(second.id, 18f)
            assertEquals(second.remaining!! - 18f, vm.remaining(second.id), "a bag the file lacks is known too")
            assertEquals(200f, libraryOnDisk().beans.single().remaining, "never saved")
        } finally {
            inTheWay.deleteRecursively()
        }
        assertEquals(182f, relaunch().remaining("a"))
    }

    private fun archiveOf(vm: MainViewModel) = File.createTempFile("beans", ".zip").apply {
        deleteOnExit()
        writeBytes(checkNotNull(VmHarness.onMain("the archive") { vm.beansArchiveBytes(coffee.crema.core.ArchiveFormat.CremaLibrary) }))
    }

    @Test
    fun `a bag deleted and imported again has the file's weight after a kill`() {
        val vm = vmWith(listOf(bag("a", 200f, 250f)))
        val archive = archiveOf(vm)
        vm.updateBean("a", "", null, VmHarness.ownState(vm).beans.single()) { it.copy(remaining = 20f) }
        VmHarness.settleBags(vm)
        vm.deleteBean("a")
        // The file starts at 200 g too: once it has no bag, only the import's save can say so.
        VmHarness.idleUntil("the delete saved") { libraryOnDisk().beans.isEmpty() }
        vm.importBeanconquerorUri(android.net.Uri.fromFile(archive))
        VmHarness.idleUntil("the import saved") { libraryOnDisk().beans.singleOrNull()?.remaining == 200f }
        VmHarness.idle()
        assertEquals(200f, relaunch().remaining("a"))
    }

    @Test
    fun `a bag an import skips doesn't take its photo either`() {
        val source = vmWith(listOf(bag("a", 90f, 250f).copy(name = "Example bag", updatedAt = 1_000, imageRef = coffee.crema.beans.BeanImageStore.refForBean("a"))))
        coffee.crema.beans.BeanImageStore.put(VmHarness.app(), "a", byteArrayOf(-1, -40, -1, 1, 2, 3))
        val archive = archiveOf(source)
        store.clear()
        VmHarness.idle()
        coffee.crema.beans.BeanImageStore.delete(VmHarness.app(), "a")
        val vm = vmWith(listOf(bag("a", 200f, 340f).copy(name = "Example bag", updatedAt = 1)))
        try {
            fullStorage(true)
            vm.importBeanconquerorUri(android.net.Uri.fromFile(archive))
            VmHarness.idleUntil("the import") { "Not updated: Example bag." in VmHarness.ownState(vm).status }
            VmHarness.ownState(vm).beans.single().let { assertEquals(null to 1L, it.imageRef to it.updatedAt) }
        } finally {
            fullStorage(false)
        }
    }

    @Test
    fun `an import that replaces a bag while a shot waits brings what the file has`() {
        val source = vmWith(listOf(bag("a", 100f, 500f).copy(name = "Example bag", updatedAt = 9_000_000_000_000)))
        val archive = archiveOf(source)
        store.clear()
        VmHarness.idle()
        val vm = vmWith(listOf(bag("a", 100f, 250f).copy(name = "Example bag", updatedAt = 1)))
        try {
            vm.logFull("a")
            // The storage recovers only once the import has read the bag. A shot saved before
            // that has already taken, and the file's 100 g then replaces the 82 g it left.
            VmHarness.library(vm).importReadWeightsForTest = { fullStorage(false) }
            vm.importBeanconquerorUri(android.net.Uri.fromFile(archive))
            // A try that comes too soon is made again after a delay, on Main's clock.
            VmHarness.advanceUntil("the import") { "updated 1 bean" in VmHarness.ownState(vm).status }
            VmHarness.settleBags(vm)
            // The file's grams are those the bag had here before the shot: the shot still counts.
            assertEquals(82f to 500f, VmHarness.ownState(vm).beans.single().let { it.remaining to it.bagSize })
        } finally {
            fullStorage(false)
        }
    }

    @Test
    fun `a file made before a shot doesn't bring back what the shot took`() {
        val made = System.currentTimeMillis() - 60_000
        val archive = archiveOf(vmWith(listOf(bag("a", 100f, 500f).copy(name = "Example bag", updatedAt = made))))
        store.clear()
        VmHarness.idle()
        val vm = vmWith(listOf(bag("a", 100f, 250f).copy(name = "Example bag", updatedAt = 1)))
        vm.logBrew("a", 18f)
        assertEquals(82f, vm.remaining("a"))
        vm.importBeanconquerorUri(android.net.Uri.fromFile(archive))
        VmHarness.idleUntil("the import") { "Already imported" in VmHarness.ownState(vm).status }
        assertEquals(82f to 250f, VmHarness.ownState(vm).beans.single().let { it.remaining to it.bagSize })
    }
}
