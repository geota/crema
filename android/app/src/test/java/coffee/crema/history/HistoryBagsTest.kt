package coffee.crema.history

import android.app.Application
import androidx.test.core.app.ApplicationProvider
import coffee.crema.core.HistoryBag
import coffee.crema.core.HistoryHeldBags
import coffee.crema.core.HistoryLibraryBags
import coffee.crema.core.ShotBean
import coffee.crema.persist.SafeFile
import coffee.crema.ui.coreJson
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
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
 * X70 on the history store: a shot's row and what it takes from its bag land
 * together in `history.db`, however long the row has to wait first, and once
 * whatever is run again. Invented names only.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class HistoryBagsTest {
    @get:org.junit.Rule val hang = HangWatch()
    @get:org.junit.Rule val stage2 = Stage2Rule(enabled = true)

    private val app = ApplicationProvider.getApplicationContext<Application>()
    private val stores = mutableListOf<HistoryStore>()

    /** The bean library's side: its bags, and the id it was last saved with. */
    private class Library(vararg bags: HistoryBag) : BagLibrary {
        var bags = bags.toList()
        var id: String? = null
        var loaded = true
        var changes: BagChanges? = null
        val emptied = mutableListOf<String>()

        override fun bags() = if (loaded) HistoryLibraryBags(id, bags, emptyList()) else null
        override fun changes() = changes
        override fun changesLanded(changes: BagChanges) {
            this.changes = null
        }
        override fun copy(held: HistoryHeldBags, emptied: List<String>) {
            if (!loaded) return
            id = held.id
            bags = held.bags
            this.emptied += emptied
        }
        val weights get() = bags.associate { it.beanId to it.remaining }
    }

    private fun library() = Library(HistoryBag(A, 100f, 250f), HistoryBag(B, 100f, 250f))

    private fun store(library: Library?) = HistoryStore(app, coreJson, 7).also { it.bagLibrary = library; stores += it }

    private suspend fun boot(library: Library?) = store(library).also { it.loadAll() }

    @Before fun clean() {
        SafeFile.openAllForTest()
        HistoryStore.faults.clear()
        runBlocking { store(null).erase() }
        journal.delete()
    }

    @After fun tidy() {
        HistoryStore.faults.clear()
        HistoryStore.rowUpgradeEnabled = HistoryStore.ROW_UPGRADE_IN_BUILD
        HistoryRowUpgrade.duringForTest = null
        HistoryAuthority.afterUpsert = { _, _ -> }
        journal.delete()
        runBlocking { stores.forEach { it.closeForTest() } }
        SafeFile.resetForTest()
    }

    /** A recipe entry an older version left: what it fences waits. */
    private val journal get() = File(app.filesDir, LegacyRecipeJournal.FILE_NAME)

    private fun shot(id: String, bean: String = A, kind: DebitNow.Kind? = DebitNow.Kind.NEW) = StoredShot(
        id = id, completedAtMs = 1_700_000_000_000, durationMs = 28_000, yieldG = 36f, doseG = 18f, brewMethod = "espresso",
        bean = ShotBean(beanId = bean, name = "Example"), debitNow = kind?.let { DebitNow(it) },
    )

    /** What a person does, on a store that has the shot [OLD], 18 g out of [A]. */
    private enum class Change(val a: Float, val b: Float, val rows: Set<String>) {
        /** A shot is made. */
        MADE(64f, 100f, setOf(OLD, NEW)),

        /** The old shot was from the other bag. */
        MOVED(100f, 82f, setOf(OLD)),

        /** A pull is aborted. */
        ABORTED(64f, 100f, setOf(OLD)),

        /** An aborted pull is kept after all. */
        KEPT(64f, 100f, setOf(OLD, NEW)),

        /** An aborted pull is kept, and then its bag is changed: the coffee follows. */
        KEPT_THEN_MOVED(82f, 82f, setOf(OLD, NEW)),

        /** A shot is made and deleted: its coffee is used all the same. */
        MADE_AND_DELETED(64f, 100f, setOf(OLD)),

        /** The old shot is moved, then deleted. */
        MOVED_AND_DELETED(100f, 82f, emptySet()),
        ;

        suspend fun on(s: HistoryStore, shot: (String, String, DebitNow.Kind) -> StoredShot) {
            val aborts = this in setOf(ABORTED, KEPT, KEPT_THEN_MOVED)
            if (aborts) s.addDebit(NEW, A, 18f)
            if (this in setOf(MADE, KEPT, KEPT_THEN_MOVED, MADE_AND_DELETED)) s.save(listOf(shot(NEW, A, DebitNow.Kind.NEW)))
            if (this == KEPT_THEN_MOVED) move(s, NEW, shot(NEW, B, DebitNow.Kind.EDIT))
            if (this in setOf(MOVED, MOVED_AND_DELETED)) move(s, OLD, shot(OLD, B, DebitNow.Kind.EDIT))
            if (this == MADE_AND_DELETED) s.delete(listOf(NEW))
            if (this == MOVED_AND_DELETED) s.delete(listOf(OLD))
        }

        private suspend fun move(s: HistoryStore, id: String, to: StoredShot) {
            // As the editor does: a shot not written yet is still new.
            s.update(id) { it.copy(bean = to.bean, debitNow = it.debitNow?.takeIf { d -> d.kind == DebitNow.Kind.NEW } ?: to.debitNow) }
                // The rows aren't loaded yet.
                ?: s.save(listOf(to))
            s.flush()
        }
    }

    private suspend fun seeded(library: Library, change: Change) {
        HistoryStore.rowUpgradeEnabled = false
        boot(library).run {
            assertTrue(save(listOf(shot(OLD))), "$change: the old shot")
            closeForTest()
        }
        assertEquals(mapOf(A to 82f, B to 100f), library.weights, "$change: the old shot")
    }

    /** As [change] ends, now and after two more starts. */
    private suspend fun assertEnds(what: String, change: Change, library: Library, s: HistoryStore) {
        fun check(at: String, s: HistoryStore) {
            assertEquals(mapOf(A to change.a, B to change.b), library.weights, "$what, $change: the bags$at")
            assertEquals(change.rows, s.truthIdsForTest(), "$what, $change: the shots$at")
            assertEquals(change.rows, s.rows().map { it.id }.toSet(), "$what, $change: the shots shown$at")
            assertTrue(!s.bagsWait(), "$what, $change: nothing waits$at")
            assertTrue(s.rows().all { it.debitNow == null }, "$what, $change$at")
        }
        check("", s)
        s.closeForTest()
        repeat(2) { n -> boot(library).also { check(", start ${n + 1}", it); it.closeForTest() } }
    }

    private suspend fun forEachChange(what: String, way: suspend (Change, Library) -> HistoryStore) {
        for (change in Change.entries) {
            clean()
            val library = library()
            seeded(library, change)
            assertEnds(what, change, library, way(change, library))
        }
    }

    private suspend fun Change.on(s: HistoryStore) = on(s) { id, bean, kind -> shot(id, bean, kind) }

    @Test fun `a shot takes from its bag as its row lands`() = runBlocking {
        forEachChange("at once") { change, library -> boot(library).also { change.on(it) } }
    }

    @Test fun `a shot made before the library has loaded takes once it has`() = runBlocking {
        forEachChange("a late library") { change, library ->
            library.loaded = false
            boot(library).also { s ->
                change.on(s)
                if (change.rows.contains(NEW)) assertTrue(NEW !in s.truthIdsForTest(), "$change: it waits")
                library.loaded = true
                s.syncBags()
            }
        }
    }

    @Test fun `a shot that waited for the library at a kill takes at the next start`() = runBlocking {
        forEachChange("killed, a late library") { change, library ->
            library.loaded = false
            boot(library).run {
                change.on(this)
                closeForTest()
            }
            // The next start loads the history first, too.
            boot(library).let { s ->
                library.loaded = true
                s.syncBags()
                s
            }
        }
    }

    @Test fun `a shot made while the disk is full takes once there is room`() = runBlocking {
        forEachChange("a full disk") { change, library ->
            boot(library).also { s ->
                HistoryStore.faults += MigrationFault.DISK_FULL
                change.on(s)
                HistoryStore.faults.clear()
                s.flush()
                s.syncBags()
            }
        }
        forEachChange("killed, a full disk") { change, library ->
            boot(library).run {
                HistoryStore.faults += MigrationFault.DISK_FULL
                change.on(this)
                closeForTest()
                HistoryStore.faults.clear()
            }
            boot(library)
        }
    }

    /** #1335's gap: what is journaled while the one-time upgrade runs moves the bags in the new file, never in the old one only. */
    @Test fun `a shot made while the history is upgraded takes in the new file`() = runBlocking {
        for (late in listOf(false, true)) forEachChange("an upgrade, the library ${if (late) "after" else "before"} it") { change, library ->
            HistoryStore.rowUpgradeEnabled = true
            // An older build's row: the upgrade is due.
            flatten()
            library.loaded = !late
            var ran = false
            val s = store(library)
            HistoryRowUpgrade.duringForTest = {
                HistoryRowUpgrade.duringForTest = null
                ran = true
                runBlocking { change.on(s) }
            }
            s.loadAll()
            assertTrue(ran, "$change: the upgrade ran")
            library.loaded = true
            s.syncBags()
            s
        }
    }

    /** The old shot's row in this app's own shape, and the file not yet upgraded. */
    private suspend fun flatten() {
        val db = HistoryDbBridge.open(File(File(app.filesDir, HistoryStore.SQLITE_DIR), "history.db"), HistoryDbBridge.options(coffee.crema.core.HistoryRole.AUTHORITY))
        try {
            assertNull(db.now { it.metaValue("row_shape") })
            val flat = coreJson.encodeToString(StoredShot.serializer(), shot(OLD, kind = null).copy(bagDebitG = 18f))
            db.upsert(listOf(coffee.crema.core.HistoryRowIn(flat, null, false)))
        } finally {
            db.closeAll()
        }
    }

    @Test fun `a shot made while a recipe entry waits takes after it`() = runBlocking {
        forEachChange("a recipe entry") { change, library ->
            val s = boot(library)
            journal.writeText("{}")
            coroutineScope {
                val made = async(start = CoroutineStart.UNDISPATCHED) { change.on(s) }
                assertEquals(BagsSet.SAVING, s.setBags(listOf(BagWeightEdit(A, remaining = 10f))), "$change: a typed weight waits its turn")
                journal.delete()
                s.recipeCutEnded()
                made.await()
            }
            s.flush()
            s.syncBags()
            s
        }
    }

    @Test fun `a typed weight sets only what was typed, and a shot after it takes from it`() = runBlocking<Unit> {
        val library = library()
        val s = boot(library)
        assertEquals(BagsSet.DONE, s.setBags(listOf(BagWeightEdit(A, remaining = 10f))))
        assertEquals(HistoryBag(A, 10f, 250f), library.bags.first { it.beanId == A })
        assertEquals(BagsSet.DONE, s.setBags(listOf(BagWeightEdit(A, bagSize = 340f))))
        assertEquals(HistoryBag(A, 10f, 340f), library.bags.first { it.beanId == A })
        assertTrue(s.save(listOf(shot(NEW))))
        assertEquals(0f, library.weights[A])
        assertEquals(listOf(A), library.emptied)
        assertEquals(10f, assertNotNull(s.row(NEW)).bagDebitG, "what was left")

        // Not while a shot waits: it would come off a weight measured after it.
        HistoryStore.faults += MigrationFault.DISK_FULL
        s.save(listOf(shot("shot:waits", B)))
        assertEquals(BagsSet.SAVING, s.setBags(listOf(BagWeightEdit(B, remaining = 50f))))
        HistoryStore.faults.clear()
        assertEquals(BagsSet.DONE, s.setBags(listOf(BagWeightEdit(B, remaining = 50f))), "the shot goes first")
        assertEquals(50f, library.weights[B])
        s.closeForTest()

        library.loaded = false
        assertEquals(BagsSet.UNAVAILABLE, boot(library).setBags(listOf(BagWeightEdit(A, remaining = 1f))))
    }

    /** One made after the weight was typed is measured with it, however soon the store gets to either. */
    @Test fun `a shot made right after a typed weight comes off it`() = runBlocking<Unit> {
        val library = library()
        val s = boot(library)
        val gate = java.util.concurrent.CountDownLatch(1)
        coroutineScope {
            // The store is in the middle of another write.
            HistoryAuthority.afterUpsert = { _, _ -> gate.await() }
            val busy = async(start = CoroutineStart.UNDISPATCHED) { s.save(listOf(shot("shot:busy", B))) }
            val typed = async(start = CoroutineStart.UNDISPATCHED) { s.setBags(listOf(BagWeightEdit(A, remaining = 50f))) }
            val made = async(start = CoroutineStart.UNDISPATCHED) { s.save(listOf(shot(NEW))) }
            gate.countDown()
            assertTrue(busy.await())
            assertEquals(BagsSet.DONE, typed.await())
            assertTrue(made.await())
        }
        assertEquals(32f, library.weights[A])
    }

    @Test fun `a bag new to the library is there for its first shot, and one deleted goes`() = runBlocking<Unit> {
        val library = library()
        val s = boot(library)
        library.changes = BagChanges(listOf(HistoryBag("bean:c", 340f, 340f)), listOf(B))
        assertTrue(s.save(listOf(shot(NEW, "bean:c"))))
        assertEquals(322f, library.weights["bean:c"])
        library.changes = BagChanges(emptyList(), listOf(B))
        s.syncBags()
        assertEquals(setOf(A, "bean:c"), assertNotNull(s.heldBags).bags.map { it.beanId }.toSet())
    }

    @Test fun `an ordinary save and a restored row leave the bags alone`() = runBlocking<Unit> {
        val library = library()
        val s = boot(library)
        s.save(listOf(shot(NEW)))
        s.update(NEW) { it.copy(rating = 4, bagDebitG = 3f) }
        assertTrue(s.flush())
        assertEquals(18f, assertNotNull(s.row(NEW)).bagDebitG, "the store's")
        s.stageWhole(NEW)
        assertTrue(s.save(listOf(shot(NEW, B, kind = null).copy(bagDebitG = 7f))))
        assertEquals(7f, assertNotNull(s.row(NEW)).bagDebitG, "the backup's")
        assertEquals(mapOf(A to 82f, B to 100f), library.weights)
        // And only that once.
        s.update(NEW) { it.copy(bagDebitG = 1f) }
        assertTrue(s.flush())
        assertEquals(7f, assertNotNull(s.row(NEW)).bagDebitG)
    }

    /** The history's file is gone or set aside: the library's weights are the ones there are, and go into the new one. */
    @Test fun `a new history file takes the library's weights`() = runBlocking<Unit> {
        val library = library()
        boot(library).run {
            save(listOf(shot(NEW)))
            erase()
            closeForTest()
        }
        val old = assertNotNull(library.id)
        val s = boot(library)
        s.syncBags()
        assertEquals(mapOf(A to 82f, B to 100f), library.weights)
        assertTrue(library.id != old, "copied from the new file")
        assertTrue(s.save(listOf(shot("shot:next"))))
        assertEquals(64f, library.weights[A])
    }

    /** A backup made after the library's last save but before its copy: an older library with the file's id gives way. */
    @Test fun `an older copy of the library gives way to the file it was copied from`() = runBlocking<Unit> {
        val library = library()
        boot(library).run {
            syncBags()
            val before = library.bags
            save(listOf(shot(NEW)))
            library.bags = before
            closeForTest()
        }
        boot(library).syncBags()
        assertEquals(82f, library.weights[A])
    }

    private companion object {
        const val A = "bean:a"
        const val B = "bean:b"
        const val OLD = "shot:old"
        const val NEW = "shot:new"
    }
}
