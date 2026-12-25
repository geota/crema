package coffee.crema.history

import android.app.Application
import androidx.test.core.app.ApplicationProvider
import coffee.crema.beans.BagWeightSet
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
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonObject
import org.junit.After
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * The bags' weights on history.db (X70), on the store: each shot takes once,
 * wherever the app dies, and the library's copy follows. The library here is
 * [Library]: what is saved, and what an app that is gone had only in memory.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class HistoryBagsTest {
    @get:org.junit.Rule val hang = HangWatch()
    @get:org.junit.Rule val stage2 = Stage2Rule(enabled = true)

    private val app = ApplicationProvider.getApplicationContext<Application>()
    private val pending get() = File(File(app.filesDir, HistoryStore.SQLITE_DIR), Stage2Files.PENDING_NAME)
    private val stores = mutableListOf<HistoryStore>()

    private class Library(var savedId: String? = null, var saved: Map<String, Float> = mapOf("a" to 200f, "b" to 100f)) : BagLibrary {
        var id = savedId
        var bags = saved
        var read = true
        /** Whether what history.db says is saved: false is a library that can't be, or a kill before it was. */
        var saves = true
        val emptied = mutableListOf<String>()

        private fun save() {
            if (saves) { savedId = id; saved = bags }
        }

        override fun stored() = if (!read) null else HistoryLibraryBags(id, bags.map { HistoryBag(it.key, it.value, 250f) }, emptyList())
        override fun reconciled(held: HistoryHeldBags) {
            id = held.id
            bags = held.bags.associate { it.beanId to it.remaining }
            save()
        }
        override fun moved(bags: List<BagWeightSet>, emptied: List<String>) {
            this.bags += bags.associate { it.beanId to (it.remaining ?: 0f) }
            this.emptied += emptied
            save()
        }

        override fun set(bags: List<BagWeightSet>) = moved(bags, emptyList())

        /** As the next start reads it. */
        fun relaunched() = Library(savedId, saved)
    }

    private fun open(library: Library) = HistoryStore(app, coreJson, 7).also {
        it.bagLibrary = library
        stores += it
        runBlocking { it.loadAll() }
    }

    /** The app is gone; the next start's store, over the library as it was saved. */
    private fun relaunch(old: HistoryStore, library: Library): Pair<HistoryStore, Library> {
        runBlocking { old.closeForTest() }
        val next = library.relaunched()
        return open(next) to next
    }

    private fun shot(id: String, bag: String? = "a", doseG: Float = 18f, takes: Boolean = true) = StoredShot(
        id = id, completedAtMs = 1_700_000_000_000, durationMs = 28_000, doseG = doseG,
        bean = bag?.let { ShotBean(beanId = it, name = "Example bag") }, debitNow = DebitNow(DebitNow.NEW).takeIf { takes },
    )

    private fun debitOf(s: HistoryStore, id: String) = s.truthRowJsonForTest(id)?.let { Json.parseToJsonElement(it).jsonObject["bagDebit"].toString() }

    @Before fun clean() {
        SafeFile.openAllForTest()
        HistoryStore.faults.clear()
        runBlocking { HistoryStore(app, coreJson, 7).also { stores += it }.erase() }
    }

    @After fun tidy() {
        HistoryStore.faults.clear()
        HistoryAuthority.afterUpsert = { _, _ -> }
        runBlocking { stores.forEach { it.closeForTest() } }
        SafeFile.resetForTest()
    }

    @Test fun `a shot takes with its row, and never again`() = runBlocking<Unit> {
        val library = Library()
        val s = open(library)
        assertTrue(s.holdsBags)
        assertTrue(s.save(listOf(shot("s1"))))
        assertEquals(182f, library.saved["a"])
        assertEquals("18.0", debitOf(s, "s1"))
        assertFalse(s.truthRowJsonForTest("s1")!!.contains(DebitNow.FIELD), "it isn't part of the row")
        assertEquals(18f, s.row("s1")?.bagDebitG)
        assertNull(s.row("s1")?.debitNow)
        assertEquals(0, s.takesWaiting())

        // A rating moves nothing; a new dose moves the difference; another bag moves it all.
        s.update("s1") { it.copy(rating = 4) }
        assertTrue(s.flush())
        s.update("s1") { it.copy(doseG = 20f, debitNow = DebitNow(DebitNow.EDIT)) }
        assertTrue(s.flush())
        assertEquals(180f, library.bags["a"])
        s.update("s1") { it.copy(bean = ShotBean(beanId = "b", name = "Example bag"), debitNow = DebitNow(DebitNow.EDIT)) }
        assertTrue(s.flush())
        assertEquals(mapOf("a" to 200f, "b" to 80f), library.bags)
        // The same after a restart, from a library that never heard.
        val (_, next) = relaunch(s, library)
        assertEquals(library.bags, next.bags)
    }

    @Test fun `the bag a shot empties is said once`() = runBlocking<Unit> {
        val library = Library(saved = mapOf("a" to 10f))
        val s = open(library)
        s.save(listOf(shot("s1")))
        s.save(listOf(shot("s1"), shot("s2")))
        assertEquals(listOf("a"), library.emptied)
        assertEquals("10.0", debitOf(s, "s1"))
        assertEquals("0.0", debitOf(s, "s2"))
    }

    /** Killed around the open: before the library was saved with its id, and with what a shot took after. */
    @Test fun `a library that couldn't be saved gets history's weights at the next start`() = runBlocking<Unit> {
        val library = Library().apply { saves = false }
        val s = open(library)
        s.save(listOf(shot("s1")))
        assertEquals(182f, library.bags["a"])
        assertEquals(null to 200f, library.savedId to library.saved["a"])

        val (s2, second) = relaunch(s, library)
        assertEquals(182f, second.saved["a"], "not back on the bag")
        assertEquals(library.id, second.savedId)
        assertTrue(s2.confirmBags(second.savedId!!))
        s2.save(listOf(shot("s1"), shot("s2")))
        assertEquals(164f, second.saved["a"])
        val (_, third) = relaunch(s2, second)
        assertEquals(164f, third.bags["a"])
    }

    @Test fun `a library an older version changed is believed`() = runBlocking<Unit> {
        val library = Library()
        val s = open(library)
        s.save(listOf(shot("s1")))
        s.confirmBags(library.savedId!!)
        s.closeForTest()
        // It saved the library without the id, after a shot of its own.
        val older = Library(null, library.saved + ("a" to 164f))
        open(older)
        assertEquals(164f, older.bags["a"])
        assertTrue(older.savedId != null && older.savedId != library.savedId)
    }

    @Test fun `with full storage a shot waits in the journal, and takes once after a relaunch`() = runBlocking<Unit> {
        val library = Library()
        val s = open(library)
        HistoryStore.faults += MigrationFault.DISK_FULL
        assertFalse(s.save(listOf(shot("s1"))))
        assertEquals(200f, library.bags["a"], "nothing is taken before the row is there")
        assertEquals(1, s.takesWaiting())
        assertEquals(BagSet.WAITING, s.setBags(listOf(BagWeightSet("a", 90f, 250f)), waitMs = 0))
        assertEquals(200f, library.bags["a"])
        val line = pending.readText()
        assertTrue(DebitNow.FIELD in line, line)

        // Still full at the next start, then not.
        val (s2, second) = relaunch(s, library)
        assertEquals(200f, second.bags["a"])
        assertEquals(1, s2.takesWaiting(), "it still waits")
        HistoryStore.faults.clear()
        val (s3, third) = relaunch(s2, second)
        assertEquals(182f, third.saved["a"])
        assertEquals("18.0", debitOf(s3, "s1"))

        // Killed after it was written and before the journal was cleared: the line runs again.
        s3.closeForTest()
        pending.writeText(line + line)
        val fourth = third.relaunched()
        val s4 = open(fourth)
        assertEquals(182f, fourth.bags["a"], "a journal line that comes again takes nothing")
        assertEquals("18.0", debitOf(s4, "s1"))
        assertEquals(1, s4.truthIdsForTest().size)
    }

    /** A kill inside a take's own write, before and after its transaction. */
    @Test fun `a shot killed as it lands takes once`() = runBlocking<Unit> {
        val library = Library()
        val s = open(library)
        HistoryStore.faults += MigrationFault.DISK_FULL
        s.save(listOf(shot("s1")))
        HistoryStore.faults.clear()
        s.closeForTest()
        // The next start replays the journal, and dies once the row is in.
        var died = 0
        HistoryAuthority.afterUpsert = { _, _ -> died++; throw SimulatedCrash("after the write") }
        val dying = library.relaunched()
        val killed = HistoryStore(app, coreJson, 7).also { it.bagLibrary = dying; stores += it }
        killed.loadAll()
        HistoryAuthority.afterUpsert = { _, _ -> }
        assertEquals(1, died)
        assertEquals(setOf("s1"), killed.truthIdsForTest(), "written")
        assertEquals(200f, dying.bags["a"], "the library never heard")
        assertTrue(pending.exists())
        val (s2, next) = relaunch(killed, dying)
        assertEquals(182f, next.saved["a"])
        assertEquals("18.0", debitOf(s2, "s1"))
    }

    @Test fun `shots wait for the library to be read`() = runBlocking<Unit> {
        val library = Library().apply { read = false }
        val s = open(library)
        s.save(listOf(shot("s1"), shot("plain", takes = false)))
        assertEquals(1, s.takesWaiting())
        assertEquals(setOf("plain"), s.truthIdsForTest(), "what takes nothing goes in")
        assertEquals(BagSet.UNAVAILABLE, s.setBags(listOf(BagWeightSet("a", 90f, 250f)), waitMs = 0))
        library.read = true
        s.libraryRead()
        assertEquals(0, s.takesWaiting())
        assertEquals(182f, library.bags["a"])
    }

    @Test fun `an aborted pull takes at once, and its Undo takes nothing more`() = runBlocking<Unit> {
        for ((name, killed, full) in listOf(Triple("live", false, false), Triple("killed", true, false), Triple("full", true, true))) {
            var library = Library()
            var s = open(library)
            if (full) HistoryStore.faults += MigrationFault.DISK_FULL
            s.oweDebit(BagDebitLine("s1", "a", 18f))
            assertEquals(1, s.takesWaiting(), name)
            s.flush()
            assertEquals(if (full) 200f else 182f, library.bags["a"], name)
            HistoryStore.faults.clear()
            if (killed) relaunch(s, library).let { (next, lib) -> s = next; library = lib }
            assertEquals(182f, library.saved["a"], name)
            assertEquals(0, s.takesWaiting(), name)
            assertTrue(s.truthIdsForTest().isEmpty(), name)

            s.save(listOf(shot("s1")))
            assertEquals(182f, library.saved["a"], "$name: kept")
            assertEquals("18.0", debitOf(s, "s1"), name)
            s.erase()
            s.closeForTest()
        }
    }

    @Test fun `an Undo after another bag was picked keeps the pull on its own`() = runBlocking<Unit> {
        val library = Library()
        val s = open(library)
        s.oweDebit(BagDebitLine("s1", "a", 18f))
        s.flush()
        s.save(listOf(shot("s1", bag = "b")))
        assertEquals(mapOf("a" to 200f, "b" to 82f), library.bags, "its grams move with it")
    }

    @Test fun `a shot deleted before its row was written still used its coffee`() = runBlocking<Unit> {
        val library = Library()
        val s = open(library)
        HistoryStore.faults += MigrationFault.DISK_FULL
        s.save(listOf(shot("s1"), shot("s2")))
        val line = pending.readText()
        // Deleted while the disk is still full, then with room.
        s.delete(listOf("s1"))
        assertEquals(200f, library.bags["a"])
        HistoryStore.faults.clear()
        s.delete(listOf("s2"))
        s.flush()
        assertEquals(164f, library.bags["a"])
        val (s2, next) = relaunch(s, library)
        assertEquals(164f, next.bags["a"])
        assertTrue(s2.truthIdsForTest().isEmpty())
        // Their old lines come again: late, and charged already.
        s2.closeForTest()
        pending.writeText(line)
        val last = next.relaunched()
        val s3 = open(last)
        assertEquals(164f, last.bags["a"])
        // Nor does one that names another bag move what was taken.
        s3.delete(listOf("s1", "s2"))
        s3.oweDebit(shot("s4").owing()!!)
        s3.flush()
        s3.save(listOf(shot("s4", bag = "b")))
        assertEquals(mapOf("a" to 146f, "b" to 100f), last.bags)
    }

    /** What waited before a delete goes first (debit-design's case), in every way a row can wait. */
    @Test fun `a shot changed and then deleted before that landed leaves its coffee as changed`() = runBlocking<Unit> {
        val moved = mapOf("a" to 200f, "b" to 82f)
        for (way in listOf("nothing", "a full disk", "a full disk, killed", "a late library", "a late library, killed")) for (first in listOf("saved", "new", "aborted")) {
            val what = "$way, $first"
            var library = Library()
            var s = open(library)
            when (first) {
                "saved" -> s.save(listOf(shot("s1")))
                "aborted" -> { s.oweDebit(BagDebitLine("s1", "a", 18f)); s.flush() }
            }
            if ("disk" in way) HistoryStore.faults += MigrationFault.DISK_FULL
            if ("library" in way) { library.read = false; s.libraryRead() }
            if (first != "saved") s.save(listOf(shot("s1")))
            s.update("s1") { it.copy(bean = ShotBean(beanId = "b", name = "Example bag"), debitNow = it.debitNow ?: DebitNow(DebitNow.EDIT)) }
            if (way != "nothing") s.flush()
            s.delete(listOf("s1"))
            assertTrue(s.rows().isEmpty(), "$what: gone at once")
            if (way != "nothing") {
                assertEquals(1, s.takesWaiting(), what)
                assertEquals(BagSet.SET != s.setBags(listOf(BagWeightSet("a", 90f, 250f)), waitMs = 0), true, what)
            }
            if ("killed" in way) {
                s.closeForTest()
                library = library.relaunched().apply { read = "library" !in way }
                s = open(library)
                assertTrue(s.rows().isEmpty(), "$what: gone at the next start")
                assertEquals(1, s.takesWaiting(), what)
            }
            HistoryStore.faults.clear()
            library.read = true
            s.libraryRead()
            assertEquals(moved, library.bags, what)
            repeat(2) {
                assertEquals(0, s.takesWaiting(), what)
                assertFalse(s.deletesOwed(), what)
                assertTrue(s.truthIdsForTest().isEmpty() && s.rows().isEmpty(), what)
                relaunch(s, library).let { (next, lib) -> s = next; library = lib }
                assertEquals(moved, library.bags, "$what: the next start")
            }
            s.erase()
            s.closeForTest()
        }
    }

    /** Without what it left half done, that coffee would be taken twice or never. */
    @Test fun `shots wait while what an older version left half done can't be read`() = runBlocking<Unit> {
        stores.last().closeForTest()
        val dir = File(app.filesDir, RecipeCaptureInbox.DIR_NAME)
        try {
            RecipeCaptureInbox(dir).append("""{"v":2,"id":"handoff:example","kind":"commit"}""", null, null)
            val entry = dir.listFiles()!!.single { it.name.endsWith(".json") }
            entry.writeText("not an entry")
            val library = Library()
            val s = open(library)
            assertNull(library.savedId, "not compared")
            s.save(listOf(shot("s1")))
            assertEquals(1, s.takesWaiting())
            assertEquals(200f, library.bags["a"])
            assertEquals(BagSet.UNAVAILABLE, s.setBags(listOf(BagWeightSet("a", 90f, 250f)), waitMs = 0))
            entry.delete()
            s.libraryRead()
            assertEquals(182f, library.saved["a"])
            assertEquals(0, s.takesWaiting())
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test fun `a typed weight comes after the shots before it`() = runBlocking<Unit> {
        val library = Library()
        val s = open(library)
        s.save(listOf(shot("s1")))
        assertEquals(BagSet.SET, s.setBags(listOf(BagWeightSet("a", 90f, 340f))))
        assertEquals(90f, library.bags["a"])
        // Bags that enter and leave are told before the next shot takes.
        s.bagsChanged(mapOf("new" to BagWeightSet("new", 50f, 250f), "b" to null))
        s.save(listOf(shot("s1"), shot("s2", bag = "new")))
        assertEquals(32f, library.bags["new"])
        assertEquals(BagSet.SET, s.setBags(listOf(BagWeightSet("a", 10f, 250f)), all = true))
        s.save(listOf(shot("s1"), shot("s2", bag = "new"), shot("s3", bag = "a", doseG = 4f)))
        assertEquals(6f, library.bags["a"])
        s.erase()
        assertEquals(0, s.takesWaiting())
    }

    @Test fun `a weight set first thing after history is opened again lands, over a shot that waited`() = runBlocking<Unit> {
        val library = Library()
        val s = open(library)
        s.save(listOf(shot("s1")))
        s.retry()
        assertEquals(BagSet.SET, s.setBags(listOf(BagWeightSet("a", 90f, 250f))))
        assertEquals(90f, library.bags["a"])
        s.retry()
        val was = BagWeightSet("a", 90f, 250f)
        assertEquals(BagSet.SET, s.setBags(listOf(BagWeightSet("a", 90f, 500f, from = was))))
        s.save(listOf(shot("s2")))
        assertEquals(72f, library.bags["a"])
        // Worked out before that shot: only the size was changed.
        assertEquals(BagSet.SET, s.setBags(listOf(BagWeightSet("a", 90f, 340f, from = was.copy(bagSize = 500f)))))
        assertEquals(72f, library.bags["a"])
    }

    /** One made after the weight was typed is measured with it, however soon the store gets to either (debit-design's case). */
    @Test fun `a shot made right after a typed weight comes off it`() = runBlocking<Unit> {
        val library = Library()
        val s = open(library)
        var left = 200f
        for ((n, aborted) in listOf(false, false, true).withIndex()) {
            val from = BagWeightSet("a", left, 250f).takeIf { n > 0 }
            val gate = java.util.concurrent.CountDownLatch(1)
            coroutineScope {
                // The store is in the middle of another write.
                val writing = java.util.concurrent.CountDownLatch(1)
                HistoryAuthority.afterUpsert = { _, _ -> writing.countDown(); gate.await() }
                val busy = async(start = CoroutineStart.UNDISPATCHED) { s.save(listOf(shot("busy$n", bag = null))) }
                assertTrue(writing.await(30, java.util.concurrent.TimeUnit.SECONDS))
                val typed = async(start = CoroutineStart.UNDISPATCHED) { s.setBags(listOf(BagWeightSet("a", 50f, 250f, from))) }
                val made = async(start = CoroutineStart.UNDISPATCHED) {
                    if (aborted) { s.oweDebit(BagDebitLine("made$n", "a", 18f)); s.flush() } else s.save(listOf(shot("made$n")))
                }
                gate.countDown()
                assertTrue(busy.await())
                assertEquals(BagSet.SET, typed.await())
                assertTrue(made.await())
            }
            assertEquals(32f, library.bags["a"], "case $n")
            left = 32f
            assertEquals(0, s.takesWaiting())
        }
    }

    /** The upgrade copies the weights, receipts and id with the rows: what waits takes once, whether the
     * upgrade ends, dies anywhere (each kill point), or is refused and the old file stays. */
    @Test fun `a shot journaled before the row upgrade takes once after it, however that ends`() = runBlocking<Unit> {
        val ends = listOf(null, UpgradeFault.AFTER_COPY, UpgradeFault.IN_CONVERT, UpgradeFault.AFTER_CONVERT, UpgradeFault.IN_VERIFY,
            UpgradeFault.AFTER_DONE, UpgradeFault.AFTER_DONE_RECORD, UpgradeFault.AFTER_MARKER, UpgradeFault.DERIVED)
        try {
            HistoryRowUpgrade.batch = 5
            for (end in ends) {
                stores.forEach { it.closeForTest() }
                HistoryStore(app, coreJson, 7).also { stores += it }.run { erase(); closeForTest() }
                SafeFile.openAllForTest()
                FlatHistoryFixture.plant(app.filesDir)
                HistoryStore.rowUpgradeEnabled = false
                val library = Library()
                val s = open(library)
                s.oweDebit(BagDebitLine("aborted", "b", 18f))
                s.flush()
                assertEquals(82f, library.saved["b"], "$end")
                HistoryStore.faults += MigrationFault.DISK_FULL
                s.save(FlatHistoryFixture.shots() + shot("new"))
                HistoryStore.faults.clear()
                s.closeForTest()

                HistoryStore.rowUpgradeEnabled = true
                end?.let { HistoryRowUpgrade.FAULTS += it }
                val during = library.relaunched()
                val s2 = HistoryStore(app, coreJson, 7).also { it.bagLibrary = during; stores += it }
                val died = runCatching { s2.loadAll() }.exceptionOrNull() is SimulatedCrash
                assertEquals(end != null && end != UpgradeFault.DERIVED, died, "$end")
                HistoryRowUpgrade.FAULTS.clear()
                SafeFile.openAllForTest()
                if (end == UpgradeFault.DERIVED) assertEquals(182f, during.saved["a"], "on the old file")

                val (s3, next) = relaunch(s2, during)
                assertEquals(mapOf("a" to 182f, "b" to 82f), next.saved, "$end")
                assertEquals("18.0", debitOf(s3, "new"), "$end")
                assertEquals(library.savedId, next.savedId, "$end: the same weights, so the same id")
                s3.save(s3.rows().map { it.light() } + shot("aborted", bag = "b"))
                assertEquals(82f, next.saved["b"], "$end: its receipt came along, so the Undo takes nothing more")
            }
        } finally {
            HistoryStore.rowUpgradeEnabled = HistoryStore.ROW_UPGRADE_IN_BUILD
            HistoryRowUpgrade.FAULTS.clear()
            HistoryRowUpgrade.batch = HistoryRowUpgrade.BATCH
        }
    }

    @Test fun `a restore's row stands as it is, and moves no bag`() = runBlocking<Unit> {
        val library = Library()
        val s = open(library)
        s.save(listOf(shot("s1")))
        s.restoring(listOf("s1"))
        s.update("s1") { it.copy(bagDebitG = 12f, notes = "Example note") }
        assertTrue(s.flush())
        assertEquals("12.0", debitOf(s, "s1"))
        assertEquals(182f, library.bags["a"])
    }

    /** What takes from a bag is this app's to say: no file's JSON does, only its own journal line. */
    @Test fun `no shot from outside can take from a bag`() = runBlocking<Unit> {
        val asked = shot("s1")
        assertFalse(DebitNow.FIELD in coreJson.encodeToString(StoredShot.serializer(), asked))
        val flat = coreJson.encodeToString(StoredShot.serializer(), asked).dropLast(1) + ""","debitNow":{"kind":"new","doseG":18}}"""
        assertNull(coreJson.decodeFromString(StoredShot.serializer(), flat).debitNow)
        val line = coreJson.encodeToString(JournalEntry.serializer(), JournalEntry(put = asked, debitNow = asked.debitNow))
        assertEquals(asked, coreJson.decodeFromString(JournalEntry.serializer(), line).row)

        val library = Library()
        val s = open(library)
        // A backup's row, written as its file has it, whole and as a merge.
        val wire = coffee.crema.visualizer.wireShotJson(asked, forBackup = true)
        for ((id, whole) in listOf("w1" to true, "w2" to false)) {
            val raw = JsonObject(wire + mapOf("id" to JsonPrimitive(id), DebitNow.FIELD to DebitNow(DebitNow.NEW, 18f).toJson()))
            val parsed = checkNotNull(coffee.crema.visualizer.storedShotFromBackupJson(raw, coreJson))
            assertNull(parsed.debitNow)
            s.stageBase(id, raw)
            if (whole) s.restoring(listOf(id))
            assertTrue(s.save(s.rows().map { it.light() } + parsed))
            assertFalse(DebitNow.FIELD in s.truthRowJsonForTest(id)!!)
        }
        assertEquals(200f, library.bags["a"])
    }

    @Test fun `an Undo's shot moved to another bag takes its coffee along`() = runBlocking<Unit> {
        val library = Library()
        val s = open(library)
        s.oweDebit(BagDebitLine("s1", "a", 18f))
        s.flush()
        s.save(listOf(shot("s1")))
        s.update("s1") { it.copy(bean = ShotBean(beanId = "b", name = "Example bag"), debitNow = DebitNow(DebitNow.EDIT)) }
        assertTrue(s.flush())
        assertEquals(mapOf("a" to 200f, "b" to 82f), library.bags)
        assertEquals("18.0", debitOf(s, "s1"))
    }

    @Test fun `a shot that waited for the library at a kill takes at the next start`() = runBlocking<Unit> {
        val library = Library().apply { read = false }
        val s = open(library)
        s.save(listOf(shot("s1")))
        s.oweDebit(BagDebitLine("s2", "b", 18f))
        s.flush()
        s.closeForTest()
        val next = library.relaunched().apply { read = false }
        val s2 = open(next)
        assertEquals(2, s2.takesWaiting())
        next.read = true
        s2.libraryRead()
        assertEquals(mapOf("a" to 182f, "b" to 82f), next.saved)
    }

    /** Written while the file is copied: only the journal has them, and the new file gets them with the weights. */
    @Test fun `what takes during the row upgrade takes in the new file`() = runBlocking<Unit> {
        stores.last().closeForTest()
        FlatHistoryFixture.plant(app.filesDir)
        HistoryStore.rowUpgradeEnabled = false
        try {
            val library = Library()
            val old = open(library)
            old.oweDebit(BagDebitLine("before", "b", 18f))
            old.save(listOf(shot("moved")))
            old.closeForTest()
            assertEquals(mapOf("a" to 182f, "b" to 82f), library.saved)
            HistoryStore.rowUpgradeEnabled = true
            val next = library.relaunched()
            val s = HistoryStore(app, coreJson, 7).also { it.bagLibrary = next; stores += it }
            var ran = false
            HistoryRowUpgrade.duringForTest = {
                HistoryRowUpgrade.duringForTest = null
                ran = true
                runBlocking {
                    s.save(listOf(shot("made"), shot("before", bag = "b"), shot("moved", bag = "b").copy(debitNow = DebitNow(DebitNow.EDIT))))
                    s.flush()
                    s.delete(listOf("moved"))
                    s.oweDebit(BagDebitLine("aborted", "a", 10f))
                    s.flush()
                    assertEquals(BagSet.UNAVAILABLE, s.setBags(listOf(BagWeightSet("a", 90f, 250f)), waitMs = 0))
                }
            }
            s.loadAll()
            s.flush()
            assertTrue(ran)
            assertEquals(mapOf("a" to 172f, "b" to 64f), next.saved, "18 g and 10 g from a; b's was paid before, and the moved shot's 18 g are b's")
            assertNull(s.truthRowJsonForTest("moved"), "and it is deleted")
            assertEquals("18.0", debitOf(s, "made"))
            assertEquals("18.0", debitOf(s, "before"))
            val (_, last) = relaunch(s, next)
            assertEquals(next.saved, last.bags)
        } finally {
            HistoryRowUpgrade.duringForTest = null
            HistoryStore.rowUpgradeEnabled = HistoryStore.ROW_UPGRADE_IN_BUILD
        }
    }

    @Test fun `a shot's journal lines are one change`() {
        val base = shot("s1")
        fun one(vararg e: JournalEntry) = JournalChange.of(e.toList()).single()
        // A new shot edited before it lands is still new, with the last fields and the first curve.
        one(JournalEntry(put = base), JournalEntry(put = base.copy(doseG = 20f, debitNow = DebitNow(DebitNow.EDIT)))).let {
            assertEquals(20f to DebitNow(DebitNow.NEW), it.put?.doseG to it.put?.debitNow)
        }
        // Deleted before it landed: a debit, then the delete.
        one(JournalEntry(put = base), JournalEntry(delete = "s1")).let {
            assertEquals(base, it.debit?.lastRow)
            assertTrue(it.delete)
            assertNull(it.put)
        }
        // So is an edit deleted before it landed, whatever the shot owed first.
        val moved = base.copy(bean = ShotBean(beanId = "b", name = "Example bag"), debitNow = DebitNow(DebitNow.EDIT))
        one(JournalEntry(debit = BagDebitLine("s1", "a", 18f)), JournalEntry(put = moved), JournalEntry(delete = "s1")).let { assertEquals(moved, it.debit?.lastRow) }
        one(JournalEntry(put = moved), JournalEntry(debit = moved.owing()), JournalEntry(delete = "s1")).let { assertEquals(moved, it.debit?.lastRow) }
        one(JournalEntry(put = base.copy(debitNow = null)), JournalEntry(delete = "s1")).let { assertFalse(it.takes) }
        // Brought back after a delete.
        one(JournalEntry(delete = "s1"), JournalEntry(put = base.copy(debitNow = null), whole = true)).let { assertTrue(it.delete && it.whole && it.put != null) }
    }

    /** Design section 7: what an older version froze for its inbox's head, in the order it charged it. */
    @Test fun `an older version's half-done debits are read from its inbox`() {
        val dir = File(app.filesDir, RecipeCaptureInbox.DIR_NAME)
        try {
            assertEquals(emptyList(), waitingDebits(app.filesDir))
            val inbox = RecipeCaptureInbox(dir)
            fun plan(row: String, before: Int, left: Int) =
                """{"rowId":"$row","bag":{"beanId":"a","weight":{"remaining":$before,"bagSize":250}},"debit":{"remaining":$left}}"""
            fun read(progress: String) = inbox.update(inbox.head()!!, Json.parseToJsonElement(progress).jsonObject)
                .let { waitingDebits(app.filesDir) }.map { listOf(it.shotId, it.before, it.grams, it.written) }
            inbox.append("""{"v":2,"id":"handoff:example","kind":"commit"}""", null, null)
            assertEquals(listOf(listOf<Any>("shot:x", 40f, 18f, false), listOf<Any>("brew:y", 22f, 15f, false)),
                read("""{"commit":{"brew_debit":${plan("brew:y", 22, 7)},"aborted_ground":{"plan":${plan("shot:x", 40, 22)},"shotJson":"{\"id\":\"shot:x\"}"}}}"""))
            assertEquals(listOf(listOf<Any>("shot:x", 40f, 18f, true), listOf<Any>("shot:z", 22f, 4f, true)),
                read("""{"commit":{"aborted_ground":{"shotJson":"{\"id\":\"shot:x\"}"}},"plain":{"reason":"r","parts":[
                    {"rowJson":null,"debit":{"beanId":"a","before":40,"remaining":22}},
                    {"rowJson":"{\"id\":\"shot:z\"}","debit":{"beanId":"a","before":22,"remaining":18}}]}}"""))
            assertEquals(listOf(listOf<Any>("shot:z", 22f, 4f, true)),
                read("""{"unowned":{"rowJson":"{\"id\":\"shot:z\"}","debit":{"beanId":"a","before":22,"remaining":18},"present":null}}"""))
        } finally {
            dir.deleteRecursively()
        }
    }
}
