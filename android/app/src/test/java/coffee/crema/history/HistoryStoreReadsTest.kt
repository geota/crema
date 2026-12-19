package coffee.crema.history

import android.app.Application
import android.database.sqlite.SQLiteDatabase
import androidx.test.core.app.ApplicationProvider
import coffee.crema.persist.KeptAsideNotices
import coffee.crema.persist.SafeFile
import coffee.crema.ui.ShotLoad
import coffee.crema.ui.coreJson
import coffee.crema.ui.shotLoadOf
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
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
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertNotNull
import kotlin.test.assertTrue

/**
 * #419 review: reading a shot whole never gives a row without its curve
 * because of when it ran. A reload swaps the store's memory with no gap (M1);
 * a journal line whose series won't read keeps the curve its row had (S1); a
 * read that straddles a write doesn't cache the old copy (S2). Plus the SPEC's
 * P4w tests that apply here (S3).
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class HistoryStoreReadsTest {
    /** P3a's `shots.db` read directly: stage 1, a history that hasn't flipped (#310 A5). */
    @get:org.junit.Rule val stage2 = coffee.crema.history.Stage2Rule(enabled = false)
    /** A hang fails this test, with every thread's stack, instead of holding the run (#310 A5). */
    @get:org.junit.Rule val hang = HangWatch()

    private val app = ApplicationProvider.getApplicationContext<Application>()
    private val seriesDir get() = File(app.filesDir, "shot-series")
    private val dbFile get() = app.getDatabasePath(HistoryStore.NEXT_DB_NAME)

    private fun store() = HistoryStore(app, coreJson)

    @Before fun clean() {
        SafeFile.openAllForTest()
        // Every process-wide seam, as another class may have left it.
        HistoryStore.faults.clear()
        HistoryStore.legacyOnlyForTest = false
        HistoryStore.freeSpaceForTest = null
        HistoryStore.holdOpen = null
        HistoryStore.beforeCacheForTest = null
        HistoryStore.afterSeriesReadForTest = null
        runBlocking { store().erase() }
        seriesDir.deleteRecursively()
        File(app.filesDir, HistoryStore.FILE_NAME).delete()
        KeptAsideNotices.drain()
    }

    @After fun tidy() {
        HistoryStore.faults.clear()
        HistoryStore.legacyOnlyForTest = false
        HistoryStore.beforeCacheForTest = null
        HistoryStore.afterSeriesReadForTest = null
        SafeFile.resetForTest()
    }

    /** Make [id]'s stored summary say "no curve", as an older build could. */
    private fun zeroStoredCount(id: String) {
        val db = SQLiteDatabase.openDatabase(dbFile.path, null, SQLiteDatabase.OPEN_READWRITE)
        db.rawQuery("SELECT row_json FROM shots WHERE id = ?", arrayOf(id)).use { c ->
            c.moveToFirst()
            val obj = coreJson.parseToJsonElement(c.getString(0)).jsonObject
            val summary = obj.getValue("summary").jsonObject
            val zeroed = JsonObject(obj + ("summary" to JsonObject(summary + ("sampleCount" to JsonPrimitive(0)))))
            db.execSQL("UPDATE shots SET row_json = ? WHERE id = ?", arrayOf(zeroed.toString(), id))
        }
        db.close()
    }

    /** A reader reads [target] whole in a loop while [reload] runs; how many reads came back without the curve or profile. */
    private fun raceReads(s: HistoryStore, target: ShotRow, wantProfile: Boolean, reload: suspend () -> Unit): Pair<Int, Int> = runBlocking {
        val stop = AtomicBoolean(false)
        val reads = AtomicInteger()
        val bad = AtomicInteger()
        val reader = launch(Dispatchers.IO) {
            while (!stop.get()) {
                try {
                    val w = s.loadFull(target)
                    reads.incrementAndGet()
                    if (w.samples.isEmpty() || (wantProfile && w.profile == null) || !s.hasCurve(target.id) || (wantProfile && !s.hasProfile(target.id))) bad.incrementAndGet()
                } catch (e: HistoryReadException) {
                    // "Can't read now" is allowed: the walk retries. A light row is not.
                }
            }
        }
        try {
            reload()
        } finally {
            stop.set(true)
            reader.join()
        }
        reads.get() to bad.get()
    }

    @Test
    fun `a legacy reload never shows a reader a shot without its curve or profile`() {
        HistoryStore.legacyOnlyForTest = true
        val rows = HistoryFixtures.rows(300, samplesPer = 60)
        HistoryFixtures.plantOldBuild(app, rows)
        val s = store()
        val view = runBlocking { s.loadAll() }.view
        val target = view.last { it.summarisedCurve && rows.first { r -> r.id == it.id }.profile != null }
        val (reads, bad) = raceReads(s, target, wantProfile = true) { repeat(5) { s.loadAll() } }
        assertTrue(reads > 0, "the reader ran")
        assertEquals(0, bad, "of $reads reads")
    }

    @Test
    fun `a shots-db reload never shows a reader a shot without its curve or profile`() {
        val rows = HistoryFixtures.rows(3_000, samplesPer = 4)
        HistoryFixtures.plantOldBuild(app, rows)
        val s = store()
        val view = runBlocking { s.loadAll() }.view
        val target = view.first { it.summarisedCurve && rows.first { r -> r.id == it.id }.profile != null }
        val (reads, bad) = raceReads(s, target, wantProfile = true) { repeat(30) { s.loadAll() } }
        assertTrue(reads > 0, "the reader ran")
        assertEquals(0, bad, "of $reads reads")
    }

    @Test
    fun `a row the store doesn't hold reads as can't-read-now for a backup, a deleted one comes light`() = runBlocking {
        val shot = HistoryFixtures.rows(2, samplesPer = 5)
        store().save(shot)
        val s = store()
        val view = s.loadAll().view
        val stranger = view.first().copy(id = "never-here")
        assertFailsWith<HistoryReadException> { s.loadFull(stranger) }
        s.delete(listOf(view.first().id))
        assertTrue(s.loadFull(view.first()).samples.isEmpty(), "deleted while the walk held it: light, not a failure")
    }

    /** Review q1: an edit journaled on a full disk; at the merge its series won't read; the curve must stay. */
    @Test
    fun `a journaled edit whose series won't read at the merge keeps its curve`() = runBlocking {
        val s = store()
        s.loadAll()
        val shot = HistoryFixtures.rows(1, samplesPer = 20).first()
        s.save(listOf(shot))
        val row = s.loadRows().single()
        HistoryStore.faults += MigrationFault.DISK_FULL
        s.save(listOf(row.copy(rating = 5)))
        HistoryStore.faults.clear()
        assertEquals(setOf(shot.id), s.journaled)
        val gz = SeriesFiles(seriesDir, coreJson).gzFile(shot.id)
        val bytes = gz.readBytes()
        gz.delete()
        gz.mkdirs() // a directory where the file goes: the read is an I/O error
        val merged = store().loadRows().single()
        assertEquals(5, merged.rating, "the edit merged")
        assertEquals(20u, merged.summary.sampleCount, "and the curve's count stayed")
        gz.deleteRecursively()
        gz.writeBytes(bytes)
        val s3 = store()
        val r3 = s3.loadRows().single()
        val missing = HashSet<String>()
        assertEquals(shot.samples, s3.loadFull(r3, missing).samples)
        assertTrue(s3.hasCurve(r3))
        assertTrue(missing.isEmpty())
    }

    /** A "no curve" summary next to a series file (a 0 stored by an older build): the file is read, and the summary corrected. */
    @Test
    fun `a zero count next to a series file reads the file and corrects the summary`() = runBlocking {
        val shot = HistoryFixtures.rows(1, samplesPer = 20).first()
        store().save(listOf(shot))
        zeroStoredCount(shot.id)
        val s = store()
        val row = s.loadRows().single()
        assertEquals(0u, row.summary.sampleCount)
        assertEquals(shot.samples, assertNotNull(s.loadShot(shot.id)).samples, "the file is read all the same")
        s.save(listOf(row))
        assertEquals(20u, store().loadRows().single().summary.sampleCount, "and the next save corrects the summary")
    }

    /** S2: a read that straddles a write mustn't leave the old copy in the cache. */
    @Test
    fun `a read that straddles a backfill doesn't cache the copy from before it`() = runBlocking {
        val base = HistoryFixtures.rows(1, samplesPer = 0).first().copy(brewMethod = null, brewSeries = null)
        val s = store()
        s.loadAll()
        s.save(listOf(base))
        s.loadAll()
        val pulled = HistoryFixtures.samples(7, 3)
        // While the detail reads the shot (no curve yet), a pull backfills it.
        HistoryStore.beforeCacheForTest = { id ->
            HistoryStore.beforeCacheForTest = null
            runBlocking {
                val row = assertNotNull(s.storedRow(id))
                s.save(listOf(s.stage(row.withHeavy(pulled, null, null))))
            }
        }
        assertTrue(assertNotNull(s.loadShot(base.id)).samples.isEmpty(), "the read from before the write")
        assertEquals(pulled, assertNotNull(s.loadShot(base.id)).samples, "the next read sees the write, not a stale cache")
    }

    /** #1015: a read that found no curve file, with a backfill landing before it said so, marked the
     *  backfilled curve unknown: the row lost its sample count, and a later pull could replace the curve. */
    @Test
    fun `a read from before a backfill doesn't mark the new curve unknown`() = runBlocking {
        val base = HistoryFixtures.rows(1, samplesPer = 12).first()
        val s = store()
        s.loadAll()
        s.save(listOf(base))
        s.loadAll()
        assertTrue(SeriesFiles(seriesDir, coreJson).gzFile(base.id).delete())
        val pulled = HistoryFixtures.samples(3, 99)
        HistoryStore.afterSeriesReadForTest = { id ->
            HistoryStore.afterSeriesReadForTest = null
            runBlocking {
                val row = assertNotNull(s.storedRow(id))
                s.save(listOf(s.stage(row.withHeavy(pulled, null, null))))
            }
        }
        assertTrue(assertNotNull(s.loadShot(base.id)).samples.isEmpty(), "the read from before the write")
        assertEquals(3u, assertNotNull(s.storedRow(base.id)).summary.sampleCount, "the backfill's own summary")
        assertTrue(s.hasCurve(base.id), "its curve is there: nothing may fill over it")
        assertEquals(pulled, assertNotNull(s.loadShot(base.id)).samples)
        // With no write in between, a missing curve still turns the summary unknown (S4).
        assertTrue(SeriesFiles(seriesDir, coreJson).gzFile(base.id).delete())
        s.loadAll()
        assertTrue(assertNotNull(s.loadShot(base.id)).samples.isEmpty())
        assertEquals(null, assertNotNull(s.storedRow(base.id)).summary.sampleCount)
    }

    /** #1113 review: only a curve written since the read stops it. A rating edit in between leaves the read
     *  right, both about a curve that's gone and about one a stored 0 hides. */
    @Test
    fun `a rating edit during a read doesn't keep a stale summary`() = runBlocking {
        val (gone, zeroed) = HistoryFixtures.rows(2, samplesPer = 12)
        store().save(listOf(gone, zeroed))
        zeroStoredCount(zeroed.id)
        val s = store()
        s.loadAll()
        assertTrue(SeriesFiles(seriesDir, coreJson).gzFile(gone.id).delete())
        assertEquals(0u, assertNotNull(s.storedRow(zeroed.id)).summary.sampleCount)
        val edited = HashSet<String>()
        HistoryStore.afterSeriesReadForTest = { id ->
            if (edited.add(id)) runBlocking { s.save(listOf(assertNotNull(s.storedRow(id)).copy(rating = 4))) }
        }
        assertTrue(assertNotNull(s.loadShot(gone.id)).samples.isEmpty())
        assertEquals(zeroed.samples, assertNotNull(s.loadShot(zeroed.id)).samples)
        assertEquals(setOf(gone.id, zeroed.id), edited, "an edit landed in each read")
        val goneRow = assertNotNull(s.storedRow(gone.id))
        assertEquals(4, goneRow.rating)
        assertEquals(null, goneRow.summary.sampleCount, "the curve is gone, so a pull may put one back")
        val zeroedRow = assertNotNull(s.storedRow(zeroed.id))
        assertEquals(4, zeroedRow.rating)
        assertEquals(12u, zeroedRow.summary.sampleCount, "the good file's count")
        assertTrue(s.hasCurve(zeroed.id), "so no pull fills over it")
    }

    /** #1113 review: the legacy backend writes curves too. */
    @Test
    fun `a legacy save during a read keeps its own curve's summary`() = runBlocking {
        HistoryStore.legacyOnlyForTest = true
        val base = HistoryFixtures.rows(1, samplesPer = 12).first()
        val s = store()
        s.loadAll()
        s.save(listOf(base))
        val row = s.loadAll().view.single()
        assertTrue(SeriesFiles(seriesDir, coreJson).gzFile(base.id).delete())
        val pulled = HistoryFixtures.samples(3, 99)
        HistoryStore.afterSeriesReadForTest = { _ ->
            HistoryStore.afterSeriesReadForTest = null
            runBlocking { s.save(listOf(s.stage(row.withHeavy(pulled, null, null)))) }
        }
        assertTrue(s.loadFull(row).samples.isEmpty(), "the read from before the write")
        assertTrue(s.hasCurve(base.id), "its curve is there: nothing may fill over it")
        assertEquals(pulled, s.loadFull(row).samples)
    }

    /** #1113 review: a damaged file is set aside only while it's still the one at that name. */
    @Test
    fun `a curve written while a damaged one is read isn't set aside`() {
        val files = SeriesFiles(seriesDir, coreJson)
        seriesDir.mkdirs()
        val good = HistoryFixtures.samples(3, 99)
        files.gzFile("shot-a").writeText("not gzip")
        SeriesFiles.beforeSetAside = { id ->
            SeriesFiles.beforeSetAside = {}
            assertTrue(files.write(id, good))
        }
        try {
            assertEquals(good, (files.read("shot-a") as SeriesRead.Found).samples)
            assertTrue(files.gzFile("shot-a").exists())
            files.gzFile("shot-a").writeText("not gzip")
            assertEquals(SeriesRead.Corrupt, files.read("shot-a"))
            assertEquals(false, files.gzFile("shot-a").exists(), "with no write in between it is set aside")
        } finally {
            SeriesFiles.beforeSetAside = {}
        }
    }

    /** SPEC P4w (applies to P4a): a legacy-mode edit keeps profile, brew series and samples, through a reload and a third launch. */
    @Test
    fun `a legacy-mode edit keeps profile, brew series and samples`() = runBlocking {
        HistoryStore.legacyOnlyForTest = true
        val rows = HistoryFixtures.rows(23, samplesPer = 10)
        val machine = rows[0]
        val inline = rows[1]
        val brew = rows[9]
        assertTrue(machine.profile != null && machine.samples.isNotEmpty() && brew.brewSeries != null)
        HistoryFixtures.plantOldBuild(app, rows, inline = setOf(inline.id))
        val ids = setOf(machine.id, inline.id, brew.id)
        val s = store()
        val view = s.loadAll().view
        s.openSaves()
        assertTrue(s.save(view.map { if (it.id in ids) it.copy(rating = 1, notes = "edit 1") else it }))
        val s2 = store()
        val view2 = s2.loadAll().view
        s2.openSaves()
        assertTrue(s2.save(view2.map { if (it.id in ids) it.copy(rating = 2) else it }))
        val s3 = store()
        s3.loadAll()
        for (orig in listOf(machine, inline, brew)) {
            val w = assertNotNull(s3.loadShot(orig.id))
            assertEquals(2, w.rating, orig.id)
            assertEquals("edit 1", w.notes, orig.id)
            assertEquals(orig.samples, w.samples, "${orig.id}'s curve")
            assertEquals(orig.profile, w.profile, "${orig.id}'s profile")
            assertEquals(orig.brewSeries, w.brewSeries, "${orig.id}'s brew series")
        }
    }

    /** SPEC P4w: rapid selection shows the right shot: a result for a shot no longer selected is dropped. */
    @Test
    fun `a load for a shot no longer selected is dropped, and the selection shows loading`() {
        val a = HistoryFixtures.rows(2, samplesPer = 5)[0]
        val b = HistoryFixtures.rows(2, samplesPer = 5)[1]
        val rowB = b.row()
        assertEquals(ShotLoad.Loading, shotLoadOf(rowB, a.id to a), "A's result never shows under B")
        assertEquals(ShotLoad.Loading, shotLoadOf(rowB, null))
        assertEquals(ShotLoad.Unreadable, shotLoadOf(rowB, b.id to null))
        val ready = shotLoadOf(rowB.copy(rating = 5), b.id to b) as ShotLoad.Ready
        assertEquals(b.samples, ready.shot.samples)
        assertEquals(5, ready.shot.rating, "the row's own fields win over the loaded copy's")
    }

    /** #419 F3: on legacy, a reload that reads fewer rows than the view holds keeps their heavy parts for the next save. */
    @Test
    fun `a legacy reload that lost a row the view holds keeps its profile and brew series`() = runBlocking {
        HistoryStore.legacyOnlyForTest = true
        val rows = HistoryFixtures.rows(23, samplesPer = 4)
        val machine = rows[0]
        val brew = rows[9]
        assertTrue(machine.profile != null && brew.brewSeries != null)
        HistoryFixtures.plantOldBuild(app, rows)
        val s = store()
        val view = s.loadAll().view
        s.openSaves()
        // shots.json loses the two rows (written by another session, say); this store reloads it.
        HistoryFixtures.plantOldBuild(app, rows.filterNot { it.id == machine.id || it.id == brew.id })
        s.loadAll()
        s.openSaves()
        // The view still holds them, and saves.
        assertTrue(s.save(view))
        val back = store()
        back.loadAll()
        assertEquals(machine.profile, assertNotNull(back.loadShot(machine.id)).profile, "the profile isn't written bare")
        assertEquals(brew.brewSeries, assertNotNull(back.loadShot(brew.id)).brewSeries, "nor the brew series")
    }

    /** #419 F1: a row written again after a delete, then missing from a read, is "can't read now", not a light row; erase forgets the deletes. */
    @Test
    fun `a revived row that goes missing throws, and erase forgets this session's deletes`() = runBlocking {
        val shots = HistoryFixtures.rows(3, samplesPer = 5)
        val s = store()
        assertEquals(HistoryHealth.OK, s.loadAll().health)
        s.save(shots)
        val row = s.loadRows().first { it.id == shots[0].id }
        s.delete(listOf(row.id))
        assertTrue(s.loadFull(row).samples.isEmpty(), "deleted: light")
        s.save(listOf(shots[0]))
        // Gone from the file behind the store's back, then a reload: not a delete of ours.
        SQLiteDatabase.openDatabase(dbFile.path, null, SQLiteDatabase.OPEN_READWRITE).use { it.execSQL("DELETE FROM shots WHERE id = ?", arrayOf(row.id)) }
        s.loadAll()
        assertFailsWith<HistoryReadException>("revived, so not deleted") { s.loadFull(row) }
        // Erase forgets the deletes too.
        val other = s.loadRows().first()
        s.delete(listOf(other.id))
        s.erase()
        assertEquals(HistoryHealth.OK, s.loadAll().health)
        s.save(listOf(shots[2]))
        assertFailsWith<HistoryReadException>("after erase, an old delete says nothing") { s.loadFull(other) }
        Unit
    }
}
