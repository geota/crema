package coffee.crema.history

import android.app.Application
import android.database.sqlite.SQLiteDatabase
import androidx.test.core.app.ApplicationProvider
import coffee.crema.core.HistoryRole
import coffee.crema.persist.KeptAsideNotices
import coffee.crema.persist.SafeFile
import coffee.crema.ui.coreJson
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File
import kotlin.test.assertContentEquals
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * #310 A5, in Robolectric: the flip from `shots.db` to `history.db` (SQLite
 * SPEC §11 stage 2), and the store on `history.db` after it. Framework
 * SQLite for `shots.db`, the core's for the index and `history.db`, in one
 * process, separate files.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class HistoryFlipTest {
    /** A hang fails this test, with every thread's stack, instead of holding the run (#310 A5). */
    @get:org.junit.Rule val hang = HangWatch()

    private val app = ApplicationProvider.getApplicationContext<Application>()
    private val filesDir get() = app.filesDir
    private val sqliteDir get() = File(filesDir, HistoryStore.SQLITE_DIR)
    private val historyDb get() = File(sqliteDir, "history.db")
    private val marker get() = File(filesDir, HistoryStore.SQLITE_MARKER_NAME)
    private val doneRecord get() = File(sqliteDir, HistoryStore.SQLITE_DONE_NAME)
    private val shotsDb get() = app.getDatabasePath(HistoryStore.NEXT_DB_NAME)
    private val stores = mutableListOf<HistoryStore>()

    private fun store() = HistoryStore(app, coreJson, 7).also { stores += it }

    /** Each test starts with stage 2 off and turns it on itself; the rule puts the build's value back. */
    @get:org.junit.Rule val stage2 = Stage2Rule(enabled = false)

    @Before fun clean() {
        SafeFile.openAllForTest()
        HistoryStore.stage2Enabled = false
        // The flip and the store on its file: the row upgrade, which moves the file to the next
        // generation at the next boot, has its own tests (HistoryRowUpgradeTest).
        HistoryStore.rowUpgradeEnabled = false
        HistoryStore.faults.clear()
        HistoryFlip.FAULTS.clear()
        HistoryIndex.FAULTS.clear()
        runBlocking { store().erase() }
        File(filesDir, "shot-series").deleteRecursively()
        KeptAsideNotices.drain()
    }

    @After fun tidy() {
        HistoryStore.rowUpgradeEnabled = HistoryStore.ROW_UPGRADE_IN_BUILD
        HistoryStore.faults.clear()
        HistoryFlip.FAULTS.clear()
        HistoryIndex.FAULTS.clear()
        HistoryFlip.betweenBatchesForTest = null
        HistoryLate.TEST_ALWAYS_READ = false
        HistoryStore.freeSpaceForTest = null
        runBlocking { stores.forEach { it.closeForTest() } }
        SafeFile.resetForTest()
    }

    private fun shots(prefix: String, count: Int, start: Long = 1_800_000_000_000L, samplesPer: Int = 4) =
        HistoryFixtures.rows(count, samplesPer = samplesPer, start = start).mapIndexed { i, s -> s.copy(id = "$prefix-$i") }

    /** A launch as the app runs it: the rows, then the index's boot check. */
    private suspend fun HistoryStore.boot(): HistoryLoad = loadAll().also { syncIndex() }

    /** A stage-1 install holding [rows] in `shots.db`, its index in step, closed as a process exit leaves it. */
    private suspend fun stage1(rows: List<StoredShot>): HistoryStore {
        HistoryStore.stage2Enabled = false
        val s = store()
        s.boot()
        if (rows.isNotEmpty()) for (chunk in rows.chunked(500)) assertTrue(s.save(chunk))
        s.syncIndex()
        s.closeForTest()
        return s
    }

    /** `shots.db`'s rows as stored: id to (row_json, profile_json, brew_series_json). */
    private fun shotsRows(): Map<String, Triple<String, String?, String?>> =
        SQLiteDatabase.openDatabase(shotsDb.path, null, SQLiteDatabase.OPEN_READONLY).use { db ->
            db.rawQuery("SELECT id, row_json, profile_json, brew_series_json FROM shots", null).use { c ->
                val out = HashMap<String, Triple<String, String?, String?>>()
                while (c.moveToNext()) out[c.getString(0)] = Triple(c.getString(1), if (c.isNull(2)) null else c.getString(2), if (c.isNull(3)) null else c.getString(3))
                out
            }
        }

    /** `history.db`'s rows as stored, the same shape, read through the core. */
    private fun historyRows(file: File = historyDb): Map<String, Triple<String, String?, String?>> {
        val b = HistoryDbBridge.openNow(file, HistoryDbBridge.options(HistoryRole.AUTHORITY))
        try {
            val out = HashMap<String, Triple<String, String?, String?>>()
            var after = Long.MIN_VALUE
            while (true) {
                val page = b.now { it.idsCreatedBefore(ULong.MAX_VALUE, after, 500u) }
                if (page.isEmpty()) break
                val ids = page.map { it.id }
                val heavy = b.now { it.heavy(ids) }.associateBy { it.id }
                for (r in b.now { it.get(ids) }) out[r.id] = Triple(r.rowJson, heavy[r.id]?.profileJson, heavy[r.id]?.brewSeriesJson)
                after = page.last().rid
                if (page.size < 500) break
            }
            return out
        } finally {
            b.now { it.closeAll() }
        }
    }

    /** Each row's profile and brew series, whichever shape holds it: in the row (the core's, #1262) or `shot_heavy`. */
    private fun historyParts(file: File = historyDb): Map<String, Pair<kotlinx.serialization.json.JsonObject?, coffee.crema.core.BrewSeries?>> {
        val tables = HistoryTables(coreJson)
        return historyRows(file).mapValues { (_, r) ->
            if (isNativeRow(r.first)) tables.decodeRow(r.first).shot.let { it.profile to it.brewSeries }
            else tables.decodeProfile(r.second) to tables.decodeBrewSeries(r.third)
        }
    }

    private fun bytesOfShotsDb(): Map<String, ByteArray> =
        listOf("", "-wal", "-shm").mapNotNull { s -> File(shotsDb.path + s).takeIf { it.exists() }?.let { s to it.readBytes() } }.toMap()

    private fun assertSameBytes(before: Map<String, ByteArray>, after: Map<String, ByteArray>, what: String) {
        for ((k, v) in before) assertContentEquals(v, after[k], "$what: shots.db$k unchanged")
    }

    private fun markerText(): String? = marker.takeIf { it.exists() }?.readText()

    // ── The flip ─────────────────────────────────────────────────────────────

    @Test fun `authority reads canonical native telemetry and portable walk keeps its raw row`() = runBlocking<Unit> {
        HistoryStore.stage2Enabled = true
        val original = store()
        original.boot()
        val old = shots("flat", 1).single()
        assertTrue(original.save(listOf(old)))
        original.closeForTest()
        val native = HistoryFixtures.rows(10, samplesPer = 8)
        val nativeProfile = (kotlinx.serialization.json.Json.parseToJsonElement(coffee.crema.core.builtinCremaProfiles()) as kotlinx.serialization.json.JsonArray).first()
        val profile = kotlinx.serialization.json.Json.parseToJsonElement(coffee.crema.core.cremaProfileToWire(nativeProfile.toString())) as kotlinx.serialization.json.JsonObject
        val machine = native[0].copy(id = "shot:native-machine", profile = profile)
        val brew = native[9].copy(id = "shot:native-brew")
        val raws = listOf(machine, brew).associate { shot ->
            val raw = coffee.crema.visualizer.wireShotJson(shot, forBackup = true)
            shot.id to kotlinx.serialization.json.JsonObject(raw + ("future" to kotlinx.serialization.json.JsonPrimitive("opaque"))).toString()
        }
        raws.values.forEach { HistoryTables(coreJson).decodeRow(it) }
        val db = HistoryDbBridge.open(historyDb, HistoryDbBridge.options(HistoryRole.AUTHORITY))
        try {
            db.upsert(raws.values.map { coffee.crema.core.HistoryRowIn(rowJson = it, heavy = null, pulled = false) })
        } finally { db.closeAll() }
        val reopened = store()
        reopened.boot()
        val loaded = assertNotNull(reopened.loadShot(machine.id))
        assertEquals(machine.samples.size, loaded.samples.size)
        assertNotNull(loaded.profile)
        assertEquals(brew.brewSeries, assertNotNull(reopened.loadShot(brew.id)).brewSeries)
        assertTrue(reopened.hasCurve(machine.id))
        assertTrue(reopened.hasCurve(old.id))
        assertEquals(old.samples.size, assertNotNull(reopened.loadShot(old.id)).samples.size)
        // Every write patches the row in the core's shape, field by field (#1262): a key this
        // app doesn't model ("future") stays, whichever way the edit comes.
        val beforeJson = kotlinx.serialization.json.Json.parseToJsonElement(raws.getValue(machine.id)) as kotlinx.serialization.json.JsonObject
        fun truth() = kotlinx.serialization.json.Json.parseToJsonElement(assertNotNull(reopened.truthRowJsonForTest(machine.id))) as kotlinx.serialization.json.JsonObject
        val metadata = assertNotNull(reopened.editLanded(machine.id) { it.copy(notes = "Native annotation", pinned = true) })
        assertEquals("Native annotation", metadata.notes)
        assertEquals(beforeJson - setOf("metadata", "pinned"), truth() - setOf("metadata", "pinned"))
        assertNotNull(reopened.update(machine.id) { it.copy(bagDebitG = 1f) })
        assertTrue(reopened.save(listOf(assertNotNull(reopened.row(machine.id)))))
        assertEquals(beforeJson - setOf("metadata", "pinned", "bagDebit"), truth() - setOf("metadata", "pinned", "bagDebit"))
        assertEquals(1f, assertNotNull(reopened.loadShot(machine.id)).bagDebitG)
        assertEquals("opaque", (truth()["future"] as kotlinx.serialization.json.JsonPrimitive).content)
        // No series file: the curve is in the row.
        assertEquals(0, reopened.writeSeriesOf(listOf(machine)))
        assertFalse(SeriesFiles(File(filesDir, "shot-series"), coreJson).gzFile(machine.id).exists())
        val patched = truth().toString().let { assertNotNull(reopened.truthRowJsonForTest(machine.id)) }
        val source = assertNotNull(reopened.backupSource { error("native export must use its frozen raw bytes") })
        source.openWalk().use { walk ->
            assertEquals(3, walk.count)
            reopened.delete(listOf(machine.id))
            val rows = walk.next(10).associateBy { it.id }
            assertEquals(patched, rows[machine.id]?.nativeRaw)
            assertEquals(raws[brew.id], rows[brew.id]?.nativeRaw)
            // The ordinary shot saved on history.db went in the core's shape too.
            assertNotNull(rows[old.id]?.nativeRaw)
        }
    }

    @Test fun `the flip copies every row and heavy part, then the store reads and writes history-db only`() = runBlocking {
        val rows = shots("f", 60)
        stage1(rows)
        val before = shotsRows()
        val p3Rows = run { val s = store(); s.boot().view.also { s.closeForTest() } }
        HistoryStore.stage2Enabled = true
        val flipped = store()
        val load = flipped.boot()
        assertEquals(HistoryHealth.OK, load.health)
        assertTrue(flipped.onHistoryDb, "the rows are history.db's now")
        flipped.closeForTest()
        assertEquals(before, historyRows(), "every row_json, profile and brew series, byte for byte")
        assertEquals(p3Rows, load.view, "the store shows the same rows, field for field")
        assertTrue(markerText()!!.contains("\"done\""))
        assertTrue(doneRecord.readText().contains("\"done\""))
        assertFalse(app.databaseList().any { it.startsWith("history") }, "nothing under databases/ (N3)")
        // From here every write goes to history.db, and shots.db is the old copy.
        val old = bytesOfShotsDb()
        val s = store()
        s.boot()
        val fresh = shots("new", 2, start = 1_900_000_000_000L)
        assertTrue(s.save(fresh))
        assertNotNull(s.update(rows[0].id) { it.copy(rating = 5) })
        assertTrue(s.flush())
        s.delete(listOf(rows[1].id))
        s.closeForTest()
        assertSameBytes(old, bytesOfShotsDb(), "after a session on history.db")
        val after = historyRows()
        assertTrue(fresh.all { it.id in after })
        assertFalse(rows[1].id in after)
        assertTrue(after.getValue(rows[0].id).first.contains("\"rating\":5"))
        // The next launch opens history.db straight away.
        val next = store()
        val again = next.boot()
        assertTrue(next.onHistoryDb)
        assertEquals(after.keys, again.view.map { it.id }.toSet())
        // Heavy parts come from shot_heavy.
        val whole = assertNotNull(next.loadShot(rows[2].id))
        assertEquals(rows[2].profile, whole.profile)
        assertEquals(rows[2].samples, whole.samples)
    }

    @Test fun `a fresh install flips an empty store and records later shots in history-db`() = runBlocking {
        HistoryStore.stage2Enabled = true
        val s = store()
        assertEquals(HistoryHealth.OK, s.boot().health)
        assertTrue(s.onHistoryDb)
        assertTrue(s.save(shots("a", 3)))
        s.closeForTest()
        assertEquals(3, historyRows().size)
    }

    @Test fun `the flip passes with every row size the history holds - 300, 5,000 and 20,000 rows`() = runBlocking {
        for (n in listOf(300, 5_000, 20_000)) {
            clean()
            val rows = shots("m$n", n, samplesPer = 1)
            stage1(rows)
            val before = shotsRows()
            val p3 = run { val s = store(); s.boot().view.also { s.closeForTest() } }
            HistoryStore.stage2Enabled = true
            val s = store()
            val load = s.boot()
            assertTrue(s.onHistoryDb, "$n rows: flipped (${s.flipError})")
            s.closeForTest()
            assertEquals(before, historyRows(), "$n rows: every field")
            assertEquals(p3, load.view, "$n rows: the same rows shown")
        }
    }

    // ── Kills and failures (M8) ──────────────────────────────────────────────

    /** Flip on the next boot, and check it holds [rows] exactly and reads them back. */
    private suspend fun assertFlipsTo(rows: Map<String, Triple<String, String?, String?>>, what: String) {
        HistoryStore.stage2Enabled = true
        val s = store()
        val load = s.boot()
        assertEquals(HistoryHealth.OK, load.health, "$what: ${s.lastError}")
        assertTrue(s.onHistoryDb, "$what: on history.db (${s.flipError})")
        assertEquals(rows.keys, load.view.map { it.id }.toSet(), "$what: every row shown")
        s.closeForTest()
        val file = File(sqliteDir, markerGeneration().let { if (it == 0) "history.db" else "history-$it.db" })
        assertEquals(rows, historyRows(file), "$what: every row and heavy part")
    }

    private fun markerGeneration(): Int = coreJson.decodeFromString(Stage2Marker.serializer(), marker.readText()).generation

    @Test fun `a kill at every step and batch boundary of the flip ends, at the next boot, in the same flipped history`() = runBlocking {
        val kills = listOf(
            FlipFault.AFTER_DIFF, FlipFault.AFTER_COPY, FlipFault.AFTER_LATE_IDS, FlipFault.AFTER_FTS, FlipFault.IN_HEAVY,
            FlipFault.AFTER_HEAVY, FlipFault.IN_VERIFY, FlipFault.AFTER_DONE, FlipFault.AFTER_DONE_RECORD, FlipFault.AFTER_MARKER,
        )
        for (kill in kills) {
            clean()
            // Over a batch, so the kills inside a step's loop land between batches.
            stage1(shots("k", HistoryFlip.BATCH + 20, samplesPer = 1))
            val rows = shotsRows()
            HistoryStore.stage2Enabled = true
            HistoryFlip.FAULTS += kill
            val s = store()
            assertFailsWith<SimulatedCrash>("$kill") { s.boot() }
            assertFalse(kill in HistoryFlip.FAULTS, "$kill fired")
            s.closeForTest()
            // Whatever the kill left, shots.db is untouched and nothing reads as lost.
            assertEquals(rows, shotsRows(), "$kill: shots.db as it was")
            assertFlipsTo(rows, "after $kill")
        }
    }

    @Test fun `a copy left with role index, a crash right after the backup copy, is overwritten in place`() = runBlocking {
        val s = stage1(shots("i", 30))
        val rows = shotsRows()
        // As flip_copy_to leaves it when the process dies between its copy and its promote.
        sqliteDir.mkdirs()
        val index = HistoryDbBridge.openNow(File(sqliteDir, HistoryIndex.FILE_NAME), HistoryDbBridge.options(HistoryRole.INDEX))
        index.now { it.copyTo(historyDb.path, coffee.crema.core.HistoryJournalMode.WAL) }
        index.now { it.closeAll() }
        assertEquals(FileProbe.Leftover, Stage2Files(filesDir, coreJson).probe(historyDb))
        s.closeForTest()
        assertFlipsTo(rows, "over an index copy")
        assertEquals(0, markerGeneration(), "in place")
    }

    @Test fun `a leftover that doesn't open is left byte for byte, and the flip goes to the next generation`() = runBlocking {
        stage1(shots("u", 20))
        val rows = shotsRows()
        sqliteDir.mkdirs()
        // As a kill during the very first copy can leave it: some pages, not a database that opens,
        // and the marker the flip writes before it copies anything.
        val junk = ByteArray(8192) { (it * 31).toByte() }
        historyDb.writeBytes(junk)
        Stage2Files(filesDir, coreJson).writeMarker(Stage2Marker(STAGE2_FLIPPING, atMs = 1))
        assertFlipsTo(rows, "around a leftover")
        assertEquals(1, markerGeneration())
        assertContentEquals(junk, historyDb.readBytes(), "the leftover stays exactly as it was")
    }

    @Test fun `a flip that fails half-way leaves history-db copying, unread, and the next try overwrites it and passes`() = runBlocking {
        stage1(shots("h", 40))
        val rows = shotsRows()
        HistoryStore.stage2Enabled = true
        HistoryFlip.FAULTS += FlipFault.DISK_FULL
        val s = store()
        val load = s.boot()
        assertEquals(HistoryHealth.OK, load.health, "stage 1 goes on")
        assertFalse(s.onHistoryDb)
        assertTrue(s.flipError!!.contains("full"), s.flipError)
        assertTrue(markerText()!!.contains("\"failed\""))
        assertFalse(doneRecord.exists())
        // Stage 1 still works, on shots.db.
        assertTrue(s.save(shots("after", 1, start = 1_900_000_000_000L)))
        s.closeForTest()
        assertTrue("after-0" in shotsRows())
        // history.db says copying: no build reads it as the truth.
        assertEquals(FileProbe.Leftover, Stage2Files(filesDir, coreJson).probe(historyDb))
        HistoryFlip.FAULTS.clear()
        assertFlipsTo(shotsRows(), "the next try")
        assertEquals(0, markerGeneration())
        assertTrue(rows.keys.all { it in historyRows() })
    }

    @Test fun `not enough free space fails the flip before it writes anything`() = runBlocking {
        stage1(shots("s", 10))
        HistoryStore.freeSpaceForTest = { 10L }
        HistoryStore.stage2Enabled = true
        val s = store()
        s.boot()
        assertFalse(s.onHistoryDb)
        assertTrue(s.flipError!!.contains("free space"), s.flipError)
        assertFalse(historyDb.exists())
        s.closeForTest()
    }

    @Test fun `each verify check fails on its own mutation, and a failed verify rebuilds the index before the next try`() = runBlocking {
        val mutations = listOf(
            FlipFault.DROP_ROW to "ids", FlipFault.EXTRA_ROW to "ids", FlipFault.DROP_SOURCE_ID to "migration_source",
            FlipFault.ALTER_ROW to "differs", FlipFault.ALTER_HEAVY to "heavy parts", FlipFault.DERIVED to "derived",
            FlipFault.FTS_NOT_READY to "search index", FlipFault.FOREIGN_WRITE to "outside this flip",
        )
        for ((m, says) in mutations) {
            clean()
            stage1(shots("v", 25))
            val rows = shotsRows()
            HistoryStore.stage2Enabled = true
            HistoryFlip.FAULTS += m
            val s = store()
            assertEquals(HistoryHealth.OK, s.boot().health, "$m")
            assertFalse(s.onHistoryDb, "$m must fail verify")
            assertTrue(s.flipError!!.contains(says), "$m: ${s.flipError}")
            assertFalse(doneRecord.exists(), "$m")
            assertFalse(markerText()!!.contains("\"done\""), "$m")
            assertEquals(rows, shotsRows(), "$m: shots.db untouched")
            // NotReady is never a pass (REVIEW-448 note 5), and the file stays a leftover.
            assertTrue(Stage2Files(filesDir, coreJson).probe(historyDb) is FileProbe.Leftover, "$m")
            if (m != FlipFault.FOREIGN_WRITE) {
                // Cleared and built again from shots.db by the boot's index sync (M4): every row written anew.
                assertEquals(25, s.indexHealth().lastDiff?.upserted, "$m: the index was rebuilt")
            }
            s.closeForTest()
            HistoryFlip.FAULTS.clear()
            assertFlipsTo(rows, "after $m")
        }
    }

    @Test fun `a failed flip backs off - the next two boots, then at most daily`() = runBlocking {
        stage1(shots("b", 5))
        HistoryStore.stage2Enabled = true
        HistoryFlip.FAULTS += FlipFault.DISK_FULL
        repeat(3) { i ->
            val s = store()
            s.boot()
            assertNotNull(s.flipError, "try ${i + 1} ran and failed")
            s.closeForTest()
        }
        val m = coreJson.decodeFromString(Stage2Marker.serializer(), marker.readText())
        assertEquals(3, m.failures)
        assertTrue(m.nextTryAtMs > System.currentTimeMillis() + 23 * 3_600_000L)
        HistoryFlip.FAULTS.clear()
        val s = store()
        s.boot()
        assertFalse(s.onHistoryDb, "waits for its day")
        assertEquals(m.lastError, assertNotNull(s.flipError), "Settings says why, and offers to try now")
        s.closeForTest()
    }

    // ── Lost, foreign, damaged, recovered (SPEC §11, S9) ─────────────────────

    private suspend fun flipped(rows: List<StoredShot>): Map<String, Triple<String, String?, String?>> {
        stage1(rows)
        HistoryStore.stage2Enabled = true
        val s = store()
        s.boot()
        assertTrue(s.onHistoryDb, s.flipError)
        s.closeForTest()
        return historyRows()
    }

    @Test fun `marker done with history-db gone is lost, makes no file and never migrates again`() = runBlocking {
        flipped(shots("g", 10))
        for (suffix in listOf("", "-wal", "-shm")) File(historyDb.path + suffix).delete()
        val s = store()
        assertEquals(HistoryHealth.LOST, s.boot().health)
        assertFalse(historyDb.exists(), "no new empty file")
        assertNotNull(s.lostChoices?.oldCopyRows, "the old copy is offered")
        s.closeForTest()
    }

    @Test fun `the marker removed with the done-record left is lost, not a migration again`() = runBlocking {
        flipped(shots("d", 10))
        SafeFile.erase(marker)
        for (suffix in listOf("", "-wal", "-shm")) File(historyDb.path + suffix).delete()
        val s = store()
        assertEquals(HistoryHealth.LOST, s.boot().health)
        assertFalse(historyDb.exists())
        assertTrue(markerText()!!.contains("\"done\""), "rebuilt from the done-record")
        s.closeForTest()
    }

    @Test fun `the marker and done-record lost, the finished file rebuilds both`() = runBlocking {
        val rows = flipped(shots("r", 10))
        SafeFile.erase(marker)
        SafeFile.erase(doneRecord)
        val s = store()
        assertEquals(HistoryHealth.OK, s.boot().health)
        assertTrue(s.onHistoryDb)
        s.closeForTest()
        assertEquals(rows, historyRows(), "nothing copied again")
        assertTrue(markerText()!!.contains("\"done\"") && doneRecord.exists())
    }

    @Test fun `a foreign or damaged history-db is lost and renamed aside byte for byte, never deleted`() = runBlocking {
        for (kind in listOf("damaged", "foreign")) {
            clean()
            flipped(shots("c", 10))
            val planted = if (kind == "damaged") {
                historyDb.readBytes().also { b -> for (i in 100 until 4096) b[i] = 0x5A }
            } else {
                // Another SQLite file: no application_id of ours.
                for (suffix in listOf("", "-wal", "-shm")) File(historyDb.path + suffix).delete()
                SQLiteDatabase.openOrCreateDatabase(File(filesDir, "other.db"), null).use { it.execSQL("CREATE TABLE t(x)") }
                File(filesDir, "other.db").readBytes()
            }
            for (suffix in listOf("-wal", "-shm")) File(historyDb.path + suffix).delete()
            historyDb.writeBytes(planted)
            val s = store()
            assertEquals(HistoryHealth.LOST, s.boot().health, kind)
            s.closeForTest()
            val aside = sqliteDir.listFiles()!!.single { it.name.startsWith("history.db.corrupt-") && !it.name.endsWith("-wal") && !it.name.endsWith("-shm") }
            assertContentEquals(planted, aside.readBytes(), "$kind: kept exactly as it was")
        }
    }

    @Test fun `a recovery choice writes history-n-db, start empty stays empty, and a marker rebuild picks it`() = runBlocking {
        val rows = shots("e", 8)
        flipped(rows)
        for (suffix in listOf("", "-wal", "-shm")) File(historyDb.path + suffix).delete()
        val s = store()
        assertEquals(HistoryHealth.LOST, s.boot().health)
        val load = s.startEmpty()
        assertEquals(HistoryHealth.OK, load.health)
        assertTrue(s.onHistoryDb)
        assertEquals(emptyList(), load.view)
        s.closeForTest()
        assertEquals(1, markerGeneration())
        assertTrue(File(sqliteDir, "history-1.db").exists())
        // Rebooted: still empty. The old copy's rows aren't late rows (S9).
        val again = store()
        assertEquals(emptyList(), again.boot().view)
        again.closeForTest()
        // The marker and done-record lost: the highest finished generation is the recovery file.
        SafeFile.erase(marker)
        SafeFile.erase(doneRecord)
        val third = store()
        assertEquals(HistoryHealth.OK, third.boot().health)
        third.closeForTest()
        assertEquals(1, markerGeneration())
        // And the old copy, when chosen, comes back whole.
        for (suffix in listOf("", "-wal", "-shm")) File(sqliteDir, "history-1.db$suffix").delete()
        val fourth = store()
        assertEquals(HistoryHealth.LOST, fourth.boot().health)
        val old = fourth.recoverOldCopy()
        assertEquals(rows.map { it.id }.toSet(), old.view.map { it.id }.toSet())
        fourth.closeForTest()
        assertEquals(2, markerGeneration())
    }

    @Test fun `history-db written by a newer build is too new - update the app, nothing written to it`() = runBlocking {
        flipped(shots("n", 5))
        SQLiteDatabase.openDatabase(historyDb.path, null, SQLiteDatabase.OPEN_READWRITE).use {
            it.execSQL("UPDATE meta SET value = '999' WHERE key = 'min_reader_v'")
        }
        val bytes = historyDb.readBytes()
        val s = store()
        val load = s.boot()
        assertTrue(s.tooNew)
        assertEquals(HistoryHealth.UNAVAILABLE, load.health)
        assertTrue(s.lastError!!.contains("update the app"))
        // A shot made now waits in stage 2's journal, never P3a's or shots.db.
        val shotsBefore = shotsRows()
        assertFalse(s.save(shots("later", 1, start = 1_900_000_000_000L)))
        s.closeForTest()
        assertContentEquals(bytes, historyDb.readBytes())
        assertEquals(shotsBefore, shotsRows())
        assertTrue(File(sqliteDir, Stage2Files.PENDING_NAME).readText().contains("later-0"))
        assertFalse(File(filesDir, HistoryStore.PENDING_NAME).exists(), "P3a's journal is never written after the flip")
    }

    // ── A shot during the flip (M9) ──────────────────────────────────────────

    @Test fun `a shot captured mid-flip lands in shots-db, then in history-db in the same boot`() = runBlocking {
        stage1(shots("p", HistoryFlip.BATCH * 2 + 10, samplesPer = 1))
        HistoryStore.stage2Enabled = true
        val s = store()
        val capture = shots("cap", 1, start = 1_900_000_000_000L, samplesPer = 6).single()
        HistoryFlip.betweenBatchesForTest = {
            HistoryFlip.betweenBatchesForTest = null
            // The lock isn't held between batches: the capture's save gets through to shots.db.
            assertTrue(s.save(listOf(capture)))
        }
        val load = s.boot()
        assertTrue(s.onHistoryDb, s.flipError)
        assertTrue(load.view.any { it.id == capture.id }, "shown")
        assertEquals(capture.samples, assertNotNull(s.loadShot(capture.id)).samples)
        s.closeForTest()
        assertTrue(capture.id in shotsRows(), "it went to shots.db, the truth then")
        val h = historyRows()
        assertTrue(capture.id in h, "and into history.db in the same boot")
        assertEquals(shotsRows().getValue(capture.id), h.getValue(capture.id), "with its heavy parts")
    }

    @Test fun `a shot captured mid-flip, then a kill, is in history-db after the next boot`() = runBlocking {
        stage1(shots("q", HistoryFlip.BATCH * 2 + 10, samplesPer = 1))
        HistoryStore.stage2Enabled = true
        val s = store()
        val capture = shots("kill", 1, start = 1_900_000_000_000L).single()
        HistoryFlip.betweenBatchesForTest = {
            HistoryFlip.betweenBatchesForTest = null
            assertTrue(s.save(listOf(capture)))
            HistoryFlip.FAULTS += FlipFault.AFTER_HEAVY
        }
        assertFailsWith<SimulatedCrash> { s.boot() }
        s.closeForTest()
        assertFlipsTo(shotsRows(), "after the kill")
        assertTrue(capture.id in historyRows())
    }

    @Test fun `an edit of an older row during the flip fails this try, and the next passes with it`() = runBlocking {
        val rows = shots("x", HistoryFlip.BATCH * 2 + 10, samplesPer = 1)
        stage1(rows)
        HistoryStore.stage2Enabled = true
        val s = store()
        HistoryFlip.betweenBatchesForTest = {
            HistoryFlip.betweenBatchesForTest = null
            assertTrue(s.save(listOf(rows[3].copy(notes = "edited during the flip"))))
        }
        s.boot()
        assertFalse(s.onHistoryDb, "only new captures may land during a flip (M2)")
        assertTrue(s.flipError!!.startsWith("Verify failed"), s.flipError)
        s.closeForTest()
        assertFlipsTo(shotsRows(), "the next boot")
        assertTrue(historyRows().getValue(rows[3].id).first.contains("edited during the flip"))
    }

    /** Rows of every shape, and one with the fields the fixtures leave out. */
    private fun fullRows() = shots("m", 60).let { rows ->
        rows + rows[0].copy(
            id = "m-full", completedAtMs = 1_700_000_000_000L, doseG = 18.123457f, yieldG = 36.1f, tds = 8.37f, stopEstimated = true,
            estimatedYieldG = 35.7f, flowMultiplier = 1.013f, estimateModelShots = 3, visualizerId = "vis-full", visualizerUpdatedAt = 5, pinned = true,
            grindRpm = 90, brewTempC = 92.6f, waterG = 41.3f, profileId = "p1", grinderId = "g1", doseSource = "scale", stopByScaleButton = true,
            stepFacts = StepFacts(stopByUser = true, stopTargetG = 36.5f, stepSkips = listOf(coffee.crema.core.StepSkip(1u, 4.2f)), firstStepGuard = true),
            brewSeries = rows.firstNotNullOf { it.brewSeries },
        )
    }

    private fun writes() = HistoryDbBridge.openNow(historyDb, HistoryDbBridge.options(HistoryRole.AUTHORITY))
        .let { b -> try { b.now { it.writeSeq() } } finally { b.now { it.closeAll() } } }

    @Test fun `a move in the running app leaves no row to write again`() = runBlocking {
        stage1(fullRows())
        for (upgrade in listOf(false, true)) {
            val s = store()
            s.boot()
            if (!upgrade) assertFalse(s.onHistoryDb)
            HistoryStore.stage2Enabled = true
            HistoryStore.rowUpgradeEnabled = upgrade
            val load = if (upgrade) s.retry() else assertNotNull(s.finishMove(), s.flipError)
            assertEquals(HistoryHealth.OK, load.health)
            assertTrue(s.onHistoryDb)
            assertFalse(s.takeKeptNewer(), "row upgrade $upgrade: a row reads differently: ${s.waitingForTest()}")
            assertEquals(emptySet(), s.waitingForTest())
            s.closeForTest()
            if (!upgrade) {
                val before = writes()
                val again = store()
                again.boot()
                assertTrue(again.flush())
                again.closeForTest()
                assertEquals(before, writes(), "nothing written after the move")
            }
        }
    }

    @Test fun `an edit made during a move in the running app is the only row that waits`() = runBlocking {
        val rows = fullRows() + shots("more", HistoryFlip.BATCH, start = 1_600_000_000_000L, samplesPer = 1)
        stage1(rows)
        HistoryStore.rowUpgradeEnabled = true
        val s = store()
        s.boot()
        HistoryStore.stage2Enabled = true
        HistoryFlip.betweenBatchesForTest = {
            HistoryFlip.betweenBatchesForTest = null
            s.update("m-3") { it.copy(notes = "Example note") }
        }
        assertNotNull(s.finishMove(), s.flipError)
        assertNull(HistoryFlip.betweenBatchesForTest, "the edit was made during the move")
        assertEquals(setOf("m-3"), s.waitingForTest())
        assertTrue(s.flush())
        assertEquals(emptySet(), s.waitingForTest())
        s.closeForTest()
        val next = store()
        assertEquals("Example note", next.boot().view.single { it.id == "m-3" }.notes)
        assertEquals(rows.size, next.rows().size)
    }

    // ── After the flip: an older build, late rows (steps 8 and 9, S13, N9) ───

    /** An older build's session: stage 1 on shots.db, whatever the stage-2 marker says. */
    private suspend fun olderBuild(block: suspend (HistoryStore) -> Unit) {
        HistoryStore.stage2Enabled = false
        val old = store()
        old.boot()
        block(old)
        old.closeForTest()
        HistoryStore.stage2Enabled = true
    }

    @Test fun `an older build's writes after the flip come in as late rows, by id, never by MAX(rowid)`() = runBlocking {
        val rows = shots("o", 12)
        flipped(rows)
        val newest = rows.maxBy { it.completedAtMs }
        val recorded = shots("old", 1, start = 1_700_000_000_000L).single()
        // Deletes the newest row, then records one: the count and the max rowid stay put.
        olderBuild { old ->
            old.delete(listOf(newest.id))
            assertTrue(old.save(listOf(recorded)))
        }
        val s = store()
        val load = s.boot()
        assertTrue(s.onHistoryDb)
        assertTrue(assertNotNull(s.lastLate).read)
        assertTrue(load.view.any { it.id == recorded.id }, "the older build's shot is a late row")
        // Its delete is lost at roll-forward: the row comes back from history.db, its curve gone with its details.
        val back = assertNotNull(load.view.firstOrNull { it.id == newest.id }, "rule 1: never deleted by absence")
        assertFalse(s.hasCurve(back), "curve missing")
        assertTrue(back.summary.sampleCount != 0u, "never a manual log")
        s.closeForTest()
    }

    @Test fun `a row deleted in history-db doesn't come back, and a pulled duplicate is skipped by Visualizer id`() = runBlocking {
        val rows = shots("z", 10)
        flipped(rows)
        val s = store()
        s.boot()
        s.delete(listOf(rows[2].id))
        val bound = s.rows().first { it.visualizerId != null }
        s.closeForTest()
        val dup = shots("dup", 1, start = 1_700_000_000_000L).single().copy(visualizerId = bound.visualizerId)
        olderBuild { old -> assertTrue(old.save(listOf(dup, rows[0].copy(notes = "older build's edit")))) }
        val next = store()
        val load = next.boot()
        assertFalse(load.view.any { it.id == rows[2].id }, "deleted on stage 2: stays deleted")
        assertFalse(load.view.any { it.id == dup.id }, "pulled twice, stored once (N8)")
        assertFalse(load.view.first { it.id == rows[0].id }.notes.orEmpty().contains("older build"), "history.db wins over an older build's edit")
        next.closeForTest()
    }

    @Test fun `a late row with no series fills when its series lands, and the old journal imports once`() = runBlocking {
        flipped(shots("l", 4))
        val bare = shots("bare", 1, start = 1_700_000_000_000L, samplesPer = 0).single()
        olderBuild { old -> assertTrue(old.save(listOf(bare))) }
        val s = store()
        s.boot()
        assertEquals(0u, s.row(bare.id)?.summary?.sampleCount)
        s.closeForTest()
        // The older build writes the series after the row.
        val samples = HistoryFixtures.samples(9, 3)
        SeriesFiles(File(filesDir, "shot-series"), coreJson).write(bare.id, samples)
        val next = store()
        next.boot()
        assertEquals(listOf(bare.id), next.lastLate?.filled)
        assertEquals(9u, next.row(bare.id)?.summary?.sampleCount)
        next.closeForTest()
        // P3a's journal: an older build's line, read as late rows, never written, imported once.
        val journaled = shots("jr", 1, start = 1_700_000_100_000L).single()
        val line = coreJson.encodeToString(JournalEntry.serializer(), JournalEntry(put = journaled.copy(samples = emptyList()))) + "\n"
        val journal = File(filesDir, HistoryStore.PENDING_NAME).apply { writeText(line) }
        repeat(2) {
            val t = store()
            assertEquals(1, t.boot().view.count { it.id == journaled.id })
            t.closeForTest()
        }
        assertEquals(line, journal.readText(), "P3a's journal stays as the older build left it")
    }

    @Test fun `the prefilter skips the id read when shots-db is unchanged, and runs it when it moved (N9)`() = runBlocking {
        flipped(shots("pf", 5))
        val s = store()
        s.boot()
        assertEquals(false, s.lastLate?.read, "nothing moved: no id read")
        s.closeForTest()
        olderBuild { old -> assertTrue(old.save(shots("moved", 1, start = 1_700_000_000_000L))) }
        val t = store()
        t.boot()
        assertEquals(true, t.lastLate?.read)
        assertEquals(listOf("moved-0"), t.lastLate?.imported)
        t.closeForTest()
        val u = store()
        u.boot()
        assertEquals(false, u.lastLate?.read, "the baseline moved with the read")
        u.closeForTest()
    }

    @Test fun `a stage-1 build after the flip rebuilds its index, and never opens or changes history-db`() = runBlocking {
        flipped(shots("t", 6))
        val before = historyDb.readBytes()
        // Every stage-2 file, the index aside (derived, and an older build's to rebuild).
        fun stage2Files() = HistoryFixtures.filesUnder(sqliteDir).filterKeys { !it.startsWith(HistoryIndex.FILE_NAME) } +
            (HistoryStore.SQLITE_MARKER_NAME to marker.readBytes())
        val files = stage2Files()
        olderBuild { old ->
            assertFalse(old.onHistoryDb)
            assertTrue(old.save(shots("s1", 2, start = 1_700_000_000_000L)))
            assertNotNull(old.compareIndex())
        }
        assertContentEquals(before, historyDb.readBytes(), "an older build's session leaves history.db alone")
        val now = stage2Files()
        assertEquals(files.keys, now.keys, "its saves delete nothing new, and make nothing there")
        for ((k, v) in files) assertContentEquals(v, now[k], k)
        assertTrue(File(sqliteDir, Stage2Files.SNAPSHOT_NAME).let { !it.exists() || it.length() > 0 })
    }

    @Test fun `a read-only open of a WAL shots-db, with and without -shm, works and changes no byte (S12)`() = runBlocking {
        stage1(shots("ro", 20))
        // A connection that holds the WAL open: shots.db, -wal and -shm all present.
        val writer = SQLiteDatabase.openDatabase(shotsDb.path, null, SQLiteDatabase.OPEN_READWRITE)
        writer.enableWriteAheadLogging()
        writer.execSQL("UPDATE shots SET completed_at = completed_at WHERE id = 'ro-0'")
        for (withShm in listOf(true, false)) {
            if (!withShm) writer.close()
            val before = bytesOfShotsDb()
            assertEquals(withShm, "-shm" in before, "the case under test")
            val ids = runCatching { ReadOnlyShots.open(shotsDb)!!.use { it.ids() } }
            // Either it reads every row, or it fails cleanly; never a partial answer.
            ids.onSuccess { assertEquals(20, it.size, "shm=$withShm") }
            val after = bytesOfShotsDb()
            // The data files, byte for byte. In -shm a reader takes a read mark (its bytes 100 to 119,
            // SQLite's lock bookkeeping, rebuilt from the -wal by any connection); the WAL-index
            // headers before them, which say what the -wal holds, stay as they were.
            assertSameBytes(before - "-shm", after, "shm=$withShm")
            before["-shm"]?.let { assertContentEquals(it.copyOfRange(0, 96), after.getValue("-shm").copyOfRange(0, 96), "the WAL-index headers") }
        }
    }

    @Test fun `a write that fails on history-db goes to stage 2's journal and lands at the next boot`() = runBlocking {
        flipped(shots("w", 3))
        val s = store()
        s.boot()
        HistoryStore.faults += MigrationFault.DISK_FULL
        val shot = shots("full", 1, start = 1_900_000_000_000L).single()
        assertFalse(s.save(listOf(shot)))
        HistoryStore.faults.clear()
        assertTrue(shot.id in s.journaled)
        s.closeForTest()
        assertTrue(File(sqliteDir, Stage2Files.PENDING_NAME).readText().contains(shot.id))
        assertFalse(File(filesDir, HistoryStore.PENDING_NAME).exists())
        val next = store()
        assertTrue(next.boot().view.any { it.id == shot.id })
        next.closeForTest()
        assertFalse(File(sqliteDir, Stage2Files.PENDING_NAME).exists(), "merged, then gone")
        assertTrue(shot.id in historyRows())
    }

    // ── A week on history.db: shot_heavy (M10), the old copy (S13) ───────────

    @Test fun `shot_heavy stays equal to what was written over a simulated week, and shots-db never changes`() = runBlocking {
        val rows = shots("wk", 30)
        flipped(rows)
        val oldCopy = bytesOfShotsDb()
        // The model: each row's profile and brew series as they should stand.
        val expected = rows.associate { it.id to (it.profile to it.brewSeries) }.toMutableMap()
        for (day in 0 until 7) {
            val s = store()
            s.boot()
            // A light edit: no heavy part carried, both kept.
            assertNotNull(s.update(rows[day].id) { it.copy(rating = day % 5 + 1, notes = "day $day") })
            // A restore-like write of a row without a profile: the stored one stays.
            assertTrue(s.save(listOf(rows[day + 7].copy(profile = null, notes = "restored $day"))))
            // A backfill with a new profile.
            val p = HistoryFixtures.profile(day + 40)
            assertTrue(s.save(listOf(rows[day + 14].copy(profile = p))))
            expected[rows[day + 14].id] = p to expected.getValue(rows[day + 14].id).second
            // A new capture, whole.
            val cap = shots("cap$day", 1, start = 1_900_000_000_000L + day).single()
            assertTrue(s.save(listOf(cap)))
            expected[cap.id] = cap.profile to cap.brewSeries
            assertTrue(s.flush())
            s.closeForTest()
        }
        val h = historyParts()
        for ((id, want) in expected) {
            val got = h.getValue(id)
            assertEquals(want.first, got.first, "$id: profile")
            assertEquals(want.second, got.second, "$id: brew series")
        }
        assertSameBytes(oldCopy, bytesOfShotsDb(), "a week on history.db")
    }

    // ── Backups, restore and erase on history.db (R1a, S6, M3) ───────────────

    @Test fun `on history-db a backup walks the export walk, holds a delete, and releases it rows first`() = runBlocking {
        val rows = shots("bk", 12)
        flipped(rows)
        val s = store()
        s.boot()
        val missing = java.util.concurrent.ConcurrentHashMap.newKeySet<String>()
        val src = assertNotNull(s.backupSource { s.loadFull(it, missing) }, "the seam is the SQLite store")
        val mark = assertNotNull(src.writeMark())
        val walk = src.openWalk()
        assertEquals(12, walk.count)
        val gone = rows[5].id
        assertTrue(SeriesFiles(File(filesDir, "shot-series"), coreJson).gzFile(gone).exists(), "its curve is there before")
        s.delete(listOf(gone))
        assertTrue(SeriesFiles(File(filesDir, "shot-series"), coreJson).gzFile(gone).exists(), "held: its curve stays for the walk")
        val read = generateSequence { walk.next(5).takeIf { it.isNotEmpty() } }.flatten().toList()
        assertEquals(12, read.size, "the header's count is the lines written")
        assertEquals(rows.first { it.id == gone }.samples, walk.full(read.first { it.id == gone }.row!!).samples, "read whole")
        walk.close()
        assertFalse(SeriesFiles(File(filesDir, "shot-series"), coreJson).gzFile(gone).exists(), "released: row, then curve")
        assertTrue(mark != src.writeMark(), "every write moves the mark")
        // On history.db a curve goes in its row (#1262): no series file is written, so nothing moves.
        val before = src.writeMark()
        assertEquals(0, s.writeSeriesOf(listOf(rows[6])))
        assertEquals(before, src.writeMark())
        s.closeForTest()
    }

    @Test fun `a stale restored shot cannot bring back its detached run link or leave one in memory`() = runBlocking {
        val link = coreJson.parseToJsonElement("""{"runId":"run:example","stepId":"s_example","stepNo":1,"stepCount":1}""")
        val shot = shots("linked", 1).single().copy(run = link, recipeName = "Example drink", bagDebitG = 18f)
        flipped(listOf(shot))
        val s = store()
        s.boot()
        val run = """{"id":"run:example","recipeId":"recipe:example","recipeName":"Example drink","recipe":{"v":99},"startedAt":10,"endedAt":20,"updatedAt":20,"status":"complete","parts":[{"kind":"shot","stepId":"s_example","status":"done","shotId":"${shot.id}"}]}"""
        val detached = run.replace("\"updatedAt\":20", "\"updatedAt\":30")
            .replace("\"status\":\"complete\"", "\"status\":\"partial\"")
            .replace("\"status\":\"done\",\"shotId\":\"${shot.id}\"", "\"status\":\"notRun\",\"shotId\":null,\"detachedShotId\":\"${shot.id}\"")
        assertTrue(s.restoreRuns(listOf(run)))
        assertNotNull(s.update(shot.id) { it.copy(rating = 5) })
        assertTrue(s.restoreRuns(listOf(detached)))
        assertNull(s.row(shot.id)?.run)
        assertEquals(5, s.row(shot.id)?.rating, "pending unrelated edit retained")
        assertTrue(s.flush())
        assertTrue(s.restoreRuns(listOf(run)))
        assertTrue(s.save(listOf(shot)))
        assertNull(s.row(shot.id)?.run)
        assertNull(s.row(shot.id)?.recipeName)
        assertEquals(18f, s.row(shot.id)?.bagDebitG)
        assertEquals(listOf(detached), s.backupSource { s.loadFull(it) }!!.openWalk().use { it.exportRuns() })
        s.closeForTest()
        val reloaded = store()
        reloaded.boot()
        assertNull(reloaded.row(shot.id)?.run)
        assertEquals(listOf(detached), reloaded.backupSource { reloaded.loadFull(it) }!!.openWalk().use { it.exportRuns() })
        reloaded.closeForTest()
    }

    @Test fun `on history-db a restore's wipe takes only rows made before it began (M3)`() = runBlocking {
        val rows = shots("rw", 6)
        flipped(rows)
        val s = store()
        s.boot()
        val begin = assertNotNull(s.restoreBegin())
        // A shot captured during the restore, and a row deleted and made again.
        val cap = shots("during", 1, start = 1_900_000_000_000L).single()
        assertTrue(s.save(listOf(cap)))
        s.delete(listOf(rows[1].id))
        assertTrue(s.save(listOf(rows[1])))
        s.restoreRemove(listOf(cap.id, rows[1].id, rows[2].id, rows[3].id), backupIds = setOf(rows[3].id), beginSeq = begin)
        val ids = s.rows().map { it.id }.toSet()
        assertTrue(cap.id in ids && rows[1].id in ids, "made after the restore began: kept")
        assertTrue(rows[3].id in ids, "the backup holds it: kept")
        assertFalse(rows[2].id in ids, "named, old, not in the backup: removed")
        s.closeForTest()
    }

    @Test fun `erase after the flip closes history-db first and leaves no file of either stage`() = runBlocking {
        flipped(shots("er", 5))
        val s = store()
        s.boot()
        assertEquals(emptyList(), s.erase())
        assertFalse(sqliteDir.exists())
        assertFalse(marker.exists())
        assertFalse(shotsDb.exists())
        val again = store()
        assertEquals(emptyList(), again.boot().view)
        again.closeForTest()
    }

    @Test fun `the rows snapshot is an online backup copy of history-db, and a lost store restores from it`() = runBlocking {
        val rows = shots("sn", 9)
        flipped(rows)
        val s = store()
        s.boot()
        // The first write of the day takes the snapshot.
        assertTrue(s.save(shots("today", 1, start = 1_900_000_000_000L)))
        s.closeForTest()
        val snap = File(sqliteDir, Stage2Files.SNAPSHOT_NAME)
        assertTrue(snap.exists())
        assertEquals(historyRows(), historyRows(snap), "a copy of every row and heavy part")
        for (suffix in listOf("", "-wal", "-shm")) File(historyDb.path + suffix).delete()
        val lost = store()
        assertEquals(HistoryHealth.LOST, lost.boot().health)
        assertEquals(10, lost.lostChoices?.snapshotRows)
        val load = lost.restoreSnapshot()
        assertEquals(HistoryHealth.OK, load.health)
        assertEquals((rows.map { it.id } + "today-0").toSet(), load.view.map { it.id }.toSet())
        lost.closeForTest()
        assertEquals(1, markerGeneration())
        assertEquals(historyRows(snap), historyRows(File(sqliteDir, "history-1.db")))
    }

    @Test fun `run-only restore checkpoints and snapshots opaque history without another shot write`() = runBlocking {
        flipped(emptyList())
        val s = store()
        s.boot()
        val opaque = """{ "id":"run:example", "updatedAt":50, "status":{"future":true}, "extra":[null,1] }"""
        assertTrue(s.restoreRuns(listOf(opaque)))
        assertTrue(s.rows().isEmpty())
        val snapshot = File(sqliteDir, Stage2Files.SNAPSHOT_NAME)
        assertTrue(snapshot.exists(), "a run-only write takes the daily snapshot")
        s.closeForTest()
        for (suffix in listOf("", "-wal", "-shm")) File(historyDb.path + suffix).delete()
        val lost = store()
        assertEquals(HistoryHealth.LOST, lost.boot().health)
        val load = lost.restoreSnapshot()
        assertEquals(HistoryHealth.OK, load.health)
        assertTrue(load.view.isEmpty())
        assertEquals(listOf(opaque), lost.backupSource { lost.loadFull(it) }!!.openWalk().use { it.exportRuns() })
        lost.closeForTest()
    }

    @Test fun `a merged detach on an opaque shot does not fail the committed restore`() = runBlocking {
        flipped(emptyList())
        val raw = """{"id":"shot:future","completedAtMs":12,"durationMs":{"future":true},"recipeName":"Example drink","run":{"runId":"run:example","stepId":"s_example","stepNo":1,"stepCount":1},"extra":{"keep":true}}"""
        assertTrue(runCatching { HistoryTables(coreJson).decodeRow(raw) }.isFailure)
        val bridge = HistoryDbBridge.openNow(historyDb, HistoryDbBridge.options(HistoryRole.AUTHORITY))
        try {
            bridge.now { it.upsert(listOf(coffee.crema.core.HistoryRowIn(raw))) }
        } finally {
            bridge.now { it.closeAll() }
        }
        val s = store()
        s.boot()
        assertTrue(s.row("shot:future") == null, "not decoded into the cache")
        val detached = """{"id":"run:example","recipeId":"recipe:example","recipeName":"Example drink","recipe":{"v":99},"startedAt":10,"endedAt":20,"updatedAt":30,"status":"partial","parts":[{"kind":"shot","stepId":"s_example","status":"notRun","shotId":null,"detachedShotId":"shot:future"}]}"""
        assertTrue(s.restoreRuns(listOf(detached)), "the run and shot patches committed")
        assertEquals(listOf(detached), s.backupSource { s.loadFull(it) }!!.openWalk().use { it.exportRuns() })
        val snapshot = File(sqliteDir, Stage2Files.SNAPSHOT_NAME)
        assertTrue(snapshot.exists())
        s.closeForTest()
        val expected = coreJson.parseToJsonElement(raw) as kotlinx.serialization.json.JsonObject
        for (file in listOf(historyDb, snapshot)) {
            val actual = coreJson.parseToJsonElement(historyRows(file).getValue("shot:future").first)
            assertEquals(kotlinx.serialization.json.JsonObject(expected - "run" - "recipeName"), actual)
        }
    }

    /** #1225: a captured recipe shot is the core's own row. */
    @Test fun `a captured shot leaves its recipe and comes back, with only its link changed`() = runBlocking {
        flipped(emptyList())
        val link = """{"runId":"run:example","stepId":"s_shot0001","stepNo":1,"stepCount":2}"""
        val raw = """{"formatVersion":3,"id":"shot:core","profileName":"Example profile","completedAt":1700000000000,"metadata":{"notes":"Sweet","rating":4,"dose":18,"yieldOut":36},
            "record":{"duration":29400,"samples":[]},"recipeName":"Example drink","run":$link,"tags":[],"later":{"keep":true}}"""
        val run = """{"id":"run:example","recipeId":"recipe:example","recipeName":"Example drink","recipe":{"v":1,"id":"recipe:example","name":"Example drink","createdAt":1,"updatedAt":1,"steps":[
            {"id":"s_shot0001","kind":"shot","profile":{"type":"profile","id":"p-1","name":"Example profile"}},{"id":"s_steam001","kind":"steam","milkG":130}]},
            "startedAt":1699999900000,"endedAt":1700000090000,"updatedAt":1700000090000,"status":"complete","endReason":"done","parts":[
            {"kind":"shot","stepId":"s_shot0001","status":"done","shotId":"shot:core"},{"kind":"steam","stepId":"s_steam001","status":"done","weighedG":130,"ranS":33}]}"""
        val bridge = HistoryDbBridge.openNow(historyDb, HistoryDbBridge.options(HistoryRole.AUTHORITY))
        try {
            bridge.now { it.mergeRuns(listOf(run)); it.upsert(listOf(coffee.crema.core.HistoryRowIn(raw))) }
        } finally {
            bridge.now { it.closeAll() }
        }
        val s = store()
        s.boot()
        fun truth() = coreJson.parseToJsonElement(s.truthRowJsonForTest("shot:core")!!) as kotlinx.serialization.json.JsonObject
        val before = truth()
        assertTrue(s.isRecipeRow("shot:core"))

        s.takeOutOfRun("shot:core")
        assertEquals(kotlinx.serialization.json.JsonObject(before - "run" - "recipeName"), truth())
        assertEquals(listOf(null, null, "Sweet"), s.row("shot:core")!!.let { listOf(it.run, it.recipeName, it.notes) })
        assertEquals(listOf("run:example"), s.rows().filter { it.runOnly }.map { coffee.crema.ui.recipes.runIdOf(it.run) })
        assertFailsWith<coffee.crema.core.HistoryDbException.Refused> { s.takeOutOfRun("shot:core") }

        assertEquals(5, s.editLanded("shot:core") { it.copy(rating = 5) }!!.rating, "still edited while it is out")
        s.putBackInRun("run:example", "shot:core")
        assertEquals(before - "metadata", truth() - "metadata")
        assertEquals(listOf(before["run"], "Example drink", 5), s.row("shot:core")!!.let { listOf(it.run, it.recipeName, it.rating) })
        assertEquals(listOf("shot:core"), s.rows().map { it.id })
        s.closeForTest()
    }

    @Test fun `a failure after the copy says done never sends a write back to shots-db`() = runBlocking {
        stage1(shots("ad", 8))
        val old = bytesOfShotsDb()
        HistoryStore.stage2Enabled = true
        // The done-record's write fails: its directory can't take the file.
        val s = store()
        SafeFile.beforeRename = { if (it.name.startsWith(HistoryStore.SQLITE_DONE_NAME)) throw java.io.IOException("no space (test)") }
        try {
            s.boot()
        } finally {
            SafeFile.beforeRename = {}
        }
        assertTrue(s.onHistoryDb || s.health == HistoryHealth.UNAVAILABLE, "stage 2, whatever failed after done")
        s.save(shots("after-done", 1, start = 1_900_000_000_000L))
        s.closeForTest()
        assertSameBytes(old, bytesOfShotsDb(), "shots.db took no write")
        val next = store()
        assertTrue(next.boot().view.any { it.id == "after-done-0" })
        assertTrue(next.onHistoryDb)
        next.closeForTest()
    }

    @Test fun `a second store in the process takes history-db over, and the first one's writes wait in stage 2's journal`() = runBlocking {
        flipped(shots("two", 4))
        val first = store()
        first.boot()
        val second = store()
        assertEquals(HistoryHealth.OK, second.boot().health, "not refused: ${second.lastError}")
        assertTrue(second.onHistoryDb)
        // The first one's file was closed under it: its write goes to the journal, never lost.
        assertFalse(first.save(shots("late-first", 1, start = 1_900_000_000_000L)))
        assertTrue(second.save(shots("from-second", 1, start = 1_900_000_100_000L)))
        first.closeForTest()
        second.closeForTest()
        val next = store()
        val ids = next.boot().view.map { it.id }
        assertTrue("late-first-0" in ids && "from-second-0" in ids, ids.toString())
        next.closeForTest()
    }

    @Test fun `a store still on shots-db after another in the process flipped writes stage 2's journal, not the old copy`() = runBlocking {
        stage1(shots("st", 4))
        HistoryStore.stage2Enabled = true
        // Opened before the flip: on shots.db.
        val stale = store()
        stale.save(shots("pre", 1, start = 1_700_000_000_000L))
        val fresh = store()
        fresh.boot()
        assertTrue(fresh.onHistoryDb, fresh.flipError)
        val old = shotsRows()
        assertFalse(stale.save(shots("stale", 1, start = 1_900_000_000_000L)), "journaled")
        stale.closeForTest()
        fresh.closeForTest()
        // Its close checkpoints the WAL it had, so the bytes move; the rows don't.
        assertEquals(old, shotsRows(), "the old copy took no write")
        val next = store()
        assertTrue(next.boot().view.any { it.id == "stale-0" })
        next.closeForTest()
    }

    // ── REVIEW-475 round 1 ───────────────────────────────────────────────────

    private fun historyNotes(id: String): String? {
        val b = HistoryDbBridge.openNow(historyDb, HistoryDbBridge.options(HistoryRole.AUTHORITY))
        try {
            val r = b.now { it.get(listOf(id)) }.firstOrNull() ?: return null
            // Whichever shape holds it: the core's (#1262) or the flat one.
            return HistoryTables(coreJson).decodeRow(r.rowJson).shot.notes
        } finally {
            b.now { it.closeAll() }
        }
    }

    @Test fun `N1 P1 - P3a's journal's last put of an id wins, and a delete after it keeps it out`() = runBlocking {
        flipped(shots("p", 4))
        val x = shots("jx", 1, start = 1_700_000_100_000L).single().copy(samples = emptyList())
        val y = shots("jy", 1, start = 1_700_000_200_000L).single().copy(samples = emptyList())
        fun put(s: StoredShot, notes: String) = coreJson.encodeToString(JournalEntry.serializer(), JournalEntry(put = s.copy(notes = notes))) + "\n"
        fun del(id: String) = coreJson.encodeToString(JournalEntry.serializer(), JournalEntry(delete = id)) + "\n"
        File(filesDir, HistoryStore.PENDING_NAME).writeText(put(x, "first") + put(y, "made") + put(x, "second") + del(y.id))
        val s = store()
        s.boot()
        s.closeForTest()
        assertEquals("second", historyNotes(x.id), "the later put wins, as P3a's merge applies it")
        assertNull(historyNotes(y.id), "deleted after its put: not brought back")
    }

    @Test fun `N1 - a journal put of a row step 8 just brought from shots-db replaces it`() = runBlocking {
        flipped(shots("q", 3))
        val x = shots("both", 1, start = 1_700_000_100_000L).single()
        olderBuild { old -> assertTrue(old.save(listOf(x))) }
        val line = coreJson.encodeToString(JournalEntry.serializer(), JournalEntry(put = x.copy(samples = emptyList(), notes = "edited after"))) + "\n"
        File(filesDir, HistoryStore.PENDING_NAME).writeText(line)
        val s = store()
        s.boot()
        s.closeForTest()
        assertEquals("edited after", historyNotes(x.id))
    }

    @Test fun `N1 P2 - with the marker unreadable for a boot, a capture and its edit both last`() = runBlocking {
        flipped(shots("u", 4))
        val saved = marker.readBytes()
        assertTrue(marker.delete())
        assertTrue(marker.mkdirs(), "a directory: its read fails with an I/O error")
        val s = store()
        assertEquals(HistoryHealth.UNAVAILABLE, s.boot().health)
        val x = shots("ux", 1, start = 1_900_000_000_000L).single()
        s.save(listOf(x))
        val edited = assertNotNull(s.update(x.id) { it.copy(notes = "rated later") })
        s.save(listOf(edited))
        s.closeForTest()
        assertTrue(marker.delete())
        marker.writeBytes(saved)
        val t = store()
        t.boot()
        assertTrue(t.onHistoryDb)
        t.closeForTest()
        assertEquals("rated later", historyNotes(x.id))
    }

    @Test fun `N3 - a done-record that doesn't decode says nothing - unavailable, nothing written`() = runBlocking {
        flipped(shots("c", 3))
        SafeFile.erase(marker)
        val garbage = "{ not json".toByteArray()
        doneRecord.writeBytes(garbage)
        val before = historyDb.readBytes()
        val s = store()
        assertEquals(HistoryHealth.UNAVAILABLE, s.boot().health)
        assertFalse(s.onHistoryDb)
        s.closeForTest()
        assertFalse(marker.exists(), "no marker guessed")
        assertContentEquals(garbage, doneRecord.readBytes())
        assertContentEquals(before, historyDb.readBytes())
        assertEquals(emptyMap(), shotsRows().filterKeys { it.startsWith("new") })
    }

    @Test fun `N3 - with the records gone, a file that won't open above the finished one boots unavailable, persisting nothing`() = runBlocking {
        flipped(shots("h", 3))
        // A recovery's truth, history-1.db, that won't open now; history.db, finished, below it.
        val junk = ByteArray(4096) { 7 }
        File(sqliteDir, "history-1.db").writeBytes(junk)
        SafeFile.erase(marker)
        SafeFile.erase(doneRecord)
        val s = store()
        assertEquals(HistoryHealth.UNAVAILABLE, s.boot().health)
        s.closeForTest()
        assertFalse(marker.exists() || doneRecord.exists(), "nothing rebuilt on the older generation")
        assertContentEquals(junk, File(sqliteDir, "history-1.db").readBytes())
    }

    @Test fun `N3 - with the records gone, a newer build's file is too new, never flipped past`() = runBlocking {
        flipped(shots("tn", 3))
        SQLiteDatabase.openDatabase(historyDb.path, null, SQLiteDatabase.OPEN_READWRITE).use {
            it.execSQL("UPDATE meta SET value = '999' WHERE key = 'min_reader_v'")
        }
        SafeFile.erase(marker)
        SafeFile.erase(doneRecord)
        val s = store()
        assertEquals(HistoryHealth.UNAVAILABLE, s.boot().health)
        assertTrue(s.tooNew)
        s.closeForTest()
        assertFalse(File(sqliteDir, "history-1.db").exists(), "no new generation")
        assertFalse(marker.exists())
    }

    @Test fun `N4 - a marker from its backup weighs against the scan, the higher generation winning`() = runBlocking {
        val rows = shots("bk4", 4)
        flipped(rows)
        // Lost, then recovered into history-1.db: the marker says 1, its .bak still says 0.
        for (suffix in listOf("", "-wal", "-shm")) File(historyDb.path + suffix).delete()
        val s = store()
        s.boot()
        s.recoverOldCopy()
        s.closeForTest()
        assertEquals(1, markerGeneration())
        // The marker and done-record damaged; the .bak (generation 0) is what a read recovers.
        val bak = SafeFile.backupOf(marker)
        bak.writeText(coreJson.encodeToString(Stage2Marker.serializer(), Stage2Marker(STAGE2_DONE, generation = 0, atMs = 1)))
        marker.writeText("{ damaged")
        SafeFile.erase(doneRecord)
        val t = store()
        assertEquals(HistoryHealth.OK, t.boot().health, t.lastError)
        assertEquals(rows.map { it.id }.toSet(), t.rows().map { it.id }.toSet(), "generation 1, the truth")
        t.closeForTest()
        assertEquals(1, markerGeneration())
    }

    @Test fun `N2 - a done-record that won't write still leaves the marker`() = runBlocking {
        val rows = flipped(shots("n2", 3))
        SafeFile.erase(marker)
        SafeFile.erase(doneRecord)
        SafeFile.beforeRename = { if (it.name.startsWith(HistoryStore.SQLITE_DONE_NAME)) throw java.io.IOException("no space (test)") }
        val s = store()
        try {
            assertEquals(HistoryHealth.OK, s.boot().health)
        } finally {
            SafeFile.beforeRename = {}
        }
        s.closeForTest()
        assertTrue(markerText()!!.contains("\"done\""), "the marker was written on its own")
        assertEquals(rows, historyRows())
    }

    @Test fun `N5 - a pulled duplicate is stored once by the core, and memory keeps one`() = runBlocking {
        val rows = shots("pl", 4)
        flipped(rows)
        val s = store()
        s.boot()
        val bound = s.rows().first { it.visualizerId != null }
        val pulled = shots("pulled", 1, start = 1_700_000_000_000L).single().copy(visualizerId = bound.visualizerId)
        // Memory's own dedupe missed it (it didn't see the row); the core's N8 rule doesn't.
        s.markPulled(listOf(pulled.id))
        s.save(listOf(pulled))
        assertFalse(s.rows().any { it.id == pulled.id }, "not kept in memory either")
        s.closeForTest()
        assertFalse(pulled.id in historyRows())
        assertEquals(1, historyRows().values.count { it.first.contains("\"visualizerId\":\"${bound.visualizerId}\"") })
    }

    @Test fun `N5 - a real SQLITE_FULL from the core sends the write to stage 2's journal, and it lands later`() = runBlocking {
        flipped(shots("fu", 3))
        coffee.crema.core.testseeds.historyMaxPagesForTest(1u)
        val s = store()
        val big = shots("big", 1_500, start = 1_900_000_000_000L, samplesPer = 1)
        try {
            s.boot()
            assertFalse(s.save(big), "the file can't grow")
            // Rows that fit the free pages land one at a time; the rest wait in the journal.
            assertTrue(big.any { it.id in s.journaled }, "the journal took the rest")
            assertTrue(big.all { it.id in s.journaled || s.truthRowJsonForTest(it.id) != null }, "every row is somewhere")
        } finally {
            coffee.crema.core.testseeds.historyMaxPagesForTest(0u)
        }
        s.closeForTest()
        val journal = File(sqliteDir, Stage2Files.PENDING_NAME).readText()
        assertTrue(big.any { "\"${it.id}\"" in journal }, "stage 2's journal holds what didn't fit")
        val next = store()
        assertEquals(1_503, next.boot().view.size)
        next.closeForTest()
    }

    @Test fun `R1 P4 - a stale store's writes racing a takeover all land`() = runBlocking {
        flipped(shots("base", 2))
        val lost = ArrayList<String>()
        repeat(12) { round ->
            val first = store()
            first.boot()
            val rows = shots("r$round", 25, start = 1_900_000_000_000L + round * 10_000_000L)
            val job = async(Dispatchers.IO) { for (r in rows) first.save(listOf(r)) }
            kotlinx.coroutines.delay((round % 4).toLong() * 3)
            val second = store()
            second.boot()
            job.await()
            first.closeForTest()
            second.closeForTest()
            val next = store()
            next.boot()
            for (r in rows) if (next.truthRowJsonForTest(r.id) == null) lost += r.id
            next.closeForTest()
        }
        assertEquals(emptyList(), lost, "every shot of the old store lands, in history.db or through stage 2's journal")
    }
}
