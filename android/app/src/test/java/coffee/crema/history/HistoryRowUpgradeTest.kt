package coffee.crema.history

import android.app.Application
import androidx.test.core.app.ApplicationProvider
import coffee.crema.core.HistoryRole
import coffee.crema.core.HistoryRowIn
import coffee.crema.persist.KeptAsideNotices
import coffee.crema.persist.SafeFile
import coffee.crema.ui.coreJson
import coffee.crema.visualizer.wireShotJson
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assume
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File
import java.util.zip.ZipEntry
import java.util.zip.ZipInputStream
import java.util.zip.ZipOutputStream
import kotlin.test.assertContentEquals
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * The row upgrade (#1262 point 5, #1086 item 1) on the store: a stage-2
 * truth file of flat rows, as this build writes it, checked in as a fixture
 * (`history-flat-v1.zip`, invented names only), rewritten in the core's
 * shape into the next generation, with the old file and `shot-series/` kept
 * byte for byte. Idempotent, a kill anywhere resumes, and a check that fails
 * leaves the store on the old file.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class HistoryRowUpgradeTest {
    @get:org.junit.Rule val hang = HangWatch()
    @get:org.junit.Rule val stage2 = Stage2Rule(enabled = true)

    private val app = ApplicationProvider.getApplicationContext<Application>()
    private val filesDir get() = app.filesDir
    private val sqliteDir get() = File(filesDir, HistoryStore.SQLITE_DIR)
    private val seriesDir get() = File(filesDir, "shot-series")
    private val marker get() = File(filesDir, HistoryStore.SQLITE_MARKER_NAME)
    private val doneRecord get() = File(sqliteDir, HistoryStore.SQLITE_DONE_NAME)
    private val stores = mutableListOf<HistoryStore>()

    private fun store() = HistoryStore(app, coreJson, 7).also { stores += it }

    @Before fun clean() {
        SafeFile.openAllForTest()
        HistoryStore.rowUpgradeEnabled = true
        HistoryStore.faults.clear()
        HistoryRowUpgrade.FAULTS.clear()
        runBlocking { store().erase() }
        seriesDir.deleteRecursively()
        KeptAsideNotices.drain()
    }

    @After fun tidy() {
        HistoryStore.rowUpgradeEnabled = HistoryStore.ROW_UPGRADE_IN_BUILD
        HistoryRowUpgrade.FAULTS.clear()
        HistoryRowUpgrade.duringForTest = null
        HistoryRowUpgrade.batch = HistoryRowUpgrade.BATCH
        HistoryStore.freeSpaceForTest = null
        HistoryAuthority.afterUpsert = { _, _ -> }
        runBlocking { stores.forEach { it.closeForTest() } }
        SafeFile.resetForTest()
    }

    private fun fixtureShots(): List<StoredShot> = FlatHistoryFixture.shots()

    /**
     * Writes the fixture: a fresh install on stage 2, [fixtureShots] saved
     * through the store, closed as a process exit leaves it, zipped. Runs only
     * with `CREMA_HISTORY_FIXTURE_OUT` set to the zip's path.
     */
    @Test fun `write the flat history fixture`() = runBlocking {
        val out = System.getenv("CREMA_HISTORY_FIXTURE_OUT")
        Assume.assumeTrue("set CREMA_HISTORY_FIXTURE_OUT to write it", out != null)
        HistoryStore.rowUpgradeEnabled = false
        val s = store()
        s.loadAll()
        assertTrue(s.save(fixtureShots()))
        s.closeForTest()
        ZipOutputStream(File(out!!).outputStream()).use { zip ->
            val files = listOf(marker) + sqliteDir.walkTopDown().filter { it.isFile && it.name.startsWith("history.db") || it.name == "done.json" } +
                seriesDir.walkTopDown().filter { it.isFile }
            for (f in files.distinct().sortedBy { it.path }) {
                zip.putNextEntry(ZipEntry(f.relativeTo(filesDir).path))
                zip.write(f.readBytes())
                zip.closeEntry()
            }
        }
    }

    private fun plantFixture() = FlatHistoryFixture.plant(filesDir)

    private fun db(generation: Int) = File(sqliteDir, if (generation == 0) "history.db" else "history-$generation.db")

    /** The old copy: generation 0's rows and heavy parts, read through the core (opening it checkpoints, so its bytes move), and `shot-series/`'s files byte for byte. */
    private fun oldCopy(): Pair<Map<String, Triple<String, String?, String?>>, Map<String, String>> =
        whole(0) to seriesDir.walkTopDown().filter { it.isFile }.associate { it.name to java.security.MessageDigest.getInstance("SHA-256").digest(it.readBytes()).joinToString("") { b -> "%02x".format(b) } }

    /** Generation [generation]'s rows as stored: id to (row_json, profile_json, brew_series_json). The store must be closed. */
    private fun whole(generation: Int): Map<String, Triple<String, String?, String?>> {
        val b = HistoryDbBridge.openNow(db(generation), HistoryDbBridge.options(HistoryRole.AUTHORITY))
        try {
            val ids = b.now { it.idsCreatedBefore(ULong.MAX_VALUE, Long.MIN_VALUE, 10_000u) }.map { it.id }
            val heavy = b.now { it.heavy(ids) }.associateBy { it.id }
            return b.now { it.get(ids) }.associate { it.id to Triple(it.rowJson, heavy[it.id]?.profileJson, heavy[it.id]?.brewSeriesJson) }
        } finally {
            b.now { it.closeAll() }
        }
    }

    private fun markerGeneration(): Int = coreJson.decodeFromString(Stage2Marker.serializer(), marker.readText()).generation

    /** Every row of [generation]'s file as stored: id to row_json, and the ids that still have heavy parts. */
    private fun stored(generation: Int): Pair<Map<String, String>, Set<String>> {
        val b = HistoryDbBridge.openNow(db(generation), HistoryDbBridge.options(HistoryRole.AUTHORITY))
        try {
            val ids = b.now { it.idsCreatedBefore(ULong.MAX_VALUE, Long.MIN_VALUE, 10_000u) }.map { it.id }
            return b.now { it.get(ids) }.associate { it.id to it.rowJson } to b.now { it.heavy(ids) }.map { it.id }.toSet()
        } finally {
            b.now { it.closeAll() }
        }
    }

    private fun rowShape(generation: Int): String? {
        val b = HistoryDbBridge.openNow(db(generation), HistoryDbBridge.options(HistoryRole.AUTHORITY))
        try {
            return b.now { it.metaValue("row_shape") }
        } finally {
            b.now { it.closeAll() }
        }
    }

    /** Each shot loaded whole from [s] matches [expected]: its curve, profile, brew series and every field but the ones worked out from the curve. */
    private suspend fun assertWhole(s: HistoryStore, expected: List<StoredShot>) {
        val rows = s.loadRows().associateBy { it.id }
        assertEquals(expected.map { it.id }.toSet(), rows.keys, "every shot")
        for (e in expected) assertNull(FlatHistoryFixture.mismatch(s.loadFull(assertNotNull(rows[e.id])), e))
    }

    private suspend fun boot(): HistoryStore = store().also { it.loadAll() }

    @Test fun `the fixture is a flat stage-2 file`() = runBlocking<Unit> {
        plantFixture()
        val (rows, heavy) = stored(0)
        assertEquals(FlatHistoryFixture.ROWS, rows.size)
        assertTrue(rows.values.none { isNativeRow(it) }, "flat rows only")
        assertTrue(heavy.isNotEmpty(), "with heavy parts")
        assertTrue(seriesDir.list()!!.any { it.endsWith(SeriesFiles.GZ) }, "and series files")
        assertEquals(0, markerGeneration())
        assertNull(rowShape(0))
    }

    @Test fun `the upgrade rewrites every row in the core's shape and keeps the old copy byte for byte`() = runBlocking<Unit> {
        plantFixture()
        val before = oldCopy()
        val s = boot()

        assertEquals(HistoryHealth.OK, s.health)
        assertEquals(1, markerGeneration(), "the marker names the new file: ${marker.readText()}")
        assertEquals(1, coreJson.decodeFromString(DoneRecord.serializer(), doneRecord.readText()).generation, "so does the done-record")
        assertWhole(s, fixtureShots())
        s.closeForTest()
        assertEquals("core", rowShape(1))
        val (rows, heavy) = stored(1)
        assertTrue(rows.values.all { isNativeRow(it) }, "every row in the core's shape")
        assertEquals(emptySet(), heavy, "no heavy parts outside the rows")
        assertEquals(before, oldCopy(), "the old copy unchanged")
        // And a later boot reads the new file whole.
        assertWhole(boot(), fixtureShots())
    }

    @Test fun `the upgrade runs once`() = runBlocking<Unit> {
        plantFixture()
        boot().closeForTest()
        val first = stored(1).first
        val s = boot()
        assertEquals(1, markerGeneration())
        assertTrue(!db(2).exists(), "no second copy")
        assertWhole(s, fixtureShots())
        s.closeForTest()
        assertEquals(first, stored(1).first, "its rows as they were")
    }

    @Test fun `a kill anywhere in the upgrade loses nothing and the next boot finishes it`() = runBlocking<Unit> {
        HistoryRowUpgrade.batch = 5
        val kills = listOf(
            UpgradeFault.AFTER_COPY, UpgradeFault.IN_CONVERT, UpgradeFault.AFTER_CONVERT, UpgradeFault.IN_VERIFY,
            UpgradeFault.AFTER_DONE, UpgradeFault.AFTER_DONE_RECORD, UpgradeFault.AFTER_MARKER,
        )
        for (kill in kills) {
            runBlocking { stores.forEach { it.closeForTest() } }
            stores.clear()
            runBlocking { store().erase() }
            seriesDir.deleteRecursively()
            SafeFile.openAllForTest()
            plantFixture()
            val before = oldCopy()
            HistoryRowUpgrade.FAULTS += kill
            val killed = store()
            assertTrue(runCatching { killed.loadAll() }.exceptionOrNull() is SimulatedCrash, "$kill: killed")
            killed.closeForTest()
            SafeFile.openAllForTest()

            val s = boot()
            assertEquals(HistoryHealth.OK, s.health, "$kill")
            assertWhole(s, fixtureShots())
            s.closeForTest()
            val g = markerGeneration()
            assertTrue(g >= 1, "$kill: on a new file")
            assertEquals("core", rowShape(g), "$kill")
            assertTrue(stored(g).first.values.all { isNativeRow(it) }, "$kill: every row in the core's shape")
            assertEquals(before, oldCopy(), "$kill: the old copy unchanged")
        }
    }

    @Test fun `a check that fails leaves the store on the old file, which reads and writes as before`() = runBlocking<Unit> {
        val mutations = listOf(
            UpgradeFault.DROP_ROW, UpgradeFault.EXTRA_ROW, UpgradeFault.SKIP_ROW, UpgradeFault.ALTER_SHOT,
            UpgradeFault.DROP_SAMPLE, UpgradeFault.ALTER_PROFILE, UpgradeFault.ALTER_BREW, UpgradeFault.HEAVY_LEFT,
            UpgradeFault.UNREADABLE, UpgradeFault.DERIVED, UpgradeFault.INTEGRITY, UpgradeFault.FTS_NOT_READY, UpgradeFault.SOURCE_WRITTEN,
        )
        for (mutation in mutations) {
            runBlocking { stores.forEach { it.closeForTest() } }
            stores.clear()
            runBlocking { store().erase() }
            seriesDir.deleteRecursively()
            SafeFile.openAllForTest()
            plantFixture()
            HistoryRowUpgrade.FAULTS.clear()
            HistoryRowUpgrade.FAULTS += mutation
            val s = boot()
            HistoryRowUpgrade.FAULTS.clear()
            assertEquals(HistoryHealth.OK, s.health, "$mutation")
            assertEquals(0, markerGeneration(), "$mutation: still the old file")
            val m = coreJson.decodeFromString(Stage2Marker.serializer(), marker.readText())
            assertEquals(1, m.upgradeFailures, "$mutation: the failure counted")
            assertTrue(m.upgradeError.orEmpty().startsWith("Verify failed"), "$mutation: ${m.upgradeError}")
            assertWhole(s, fixtureShots())
            // It takes a write as it did before the upgrade existed.
            val extra = HistoryFixtures.rows(1, samplesPer = 8, start = 1_800_000_000_000L).single().copy(id = "after-$mutation")
            assertTrue(s.save(listOf(extra)), "$mutation: a save")
        }
    }

    @Test fun `a shot saved while the upgrade runs lands in the new file`() = runBlocking<Unit> {
        plantFixture()
        val late = HistoryFixtures.rows(1, samplesPer = 12, start = 1_800_000_000_000L).single().copy(id = "saved-meanwhile", profile = readableProfile())
        val s = store()
        HistoryRowUpgrade.duringForTest = {
            HistoryRowUpgrade.duringForTest = null
            // Blocked: it waits in stage 2's journal, so the save says it hasn't landed yet.
            runBlocking { s.save(listOf(late)) }
        }
        s.loadAll()
        assertEquals(1, markerGeneration(), marker.readText())
        assertWhole(s, fixtureShots() + late)
        s.closeForTest()
        assertWhole(boot(), fixtureShots() + late)
    }

    @Test fun `a row the core wrote is copied as it is`() = runBlocking<Unit> {
        plantFixture()
        val native = HistoryFixtures.rows(1, samplesPer = 10, start = 1_795_000_000_000L).single().copy(id = "core-written", profile = fixtureShots().first { it.profile != null }.profile)
        val raw = wireShotJson(native, forBackup = true).toString()
        val b = HistoryDbBridge.openNow(db(0), HistoryDbBridge.options(HistoryRole.AUTHORITY))
        try {
            b.now { it.upsert(listOf(HistoryRowIn(raw, null, false))) }
        } finally {
            b.now { it.closeAll() }
        }
        assertTrue("core-written" in stored(0).first, "planted")
        // Its check: a core row that differs from the truth file's fails the try.
        HistoryRowUpgrade.FAULTS += UpgradeFault.ALTER_CORE_ROW
        boot().closeForTest()
        HistoryRowUpgrade.FAULTS.clear()
        assertEquals(0, markerGeneration(), "the check failed it")
        // The next boot tries again, over the copy it left.
        val s = boot()
        assertEquals(1, markerGeneration())
        assertTrue(s.loadRows().any { it.id == "core-written" }, "in the view: ${s.loadRows().map { it.id }}")
        s.closeForTest()
        assertEquals(stored(0).first["core-written"], stored(1).first["core-written"], "byte for byte")
    }

    @Test fun `a curve file that won't decode and a profile the core can't read are left out, and the old copy keeps both`() = runBlocking<Unit> {
        plantFixture()
        // A shot whose profile the core can't read (no pump on its steps), a flat row as the build before wrote it.
        val odd = HistoryFixtures.rows(1, samplesPer = 6, start = 1_800_000_000_000L).single().copy(id = "odd-profile", profile = HistoryFixtures.unreadableProfile(9))
        plantFlat(odd)
        // And a curve file that has gone bad.
        val damaged = fixtureShots().first { it.samples.isNotEmpty() }
        val gz = series(damaged.id).also { assertTrue(it.exists(), "its curve file") }
        gz.writeBytes(byteArrayOf(1, 2, 3))
        val before = oldCopy()

        val s = boot()
        assertEquals(1, markerGeneration(), marker.readText())
        val rows = s.loadRows().associateBy { it.id }
        val upgradedOdd = s.loadFull(assertNotNull(rows["odd-profile"]))
        assertNull(upgradedOdd.profile, "the profile left out")
        assertEquals(odd.samples, upgradedOdd.samples)
        assertEquals(emptyList(), s.loadFull(assertNotNull(rows[damaged.id])).samples, "the curve left out")
        s.closeForTest()
        assertEquals(before, oldCopy(), "the old copy keeps both")
        assertTrue(oldCopy().first.getValue("odd-profile").second != null, "with the profile")
    }

    /** [shot] as a flat row on generation 0, as the build before wrote it: its row, `shot_heavy` parts and series file. */
    private fun plantFlat(shot: StoredShot) {
        val tables = HistoryTables(coreJson)
        assertTrue(SeriesFiles(seriesDir, coreJson).write(shot.id, shot.samples))
        val b = HistoryDbBridge.openNow(db(0), HistoryDbBridge.options(HistoryRole.AUTHORITY))
        try {
            b.now {
                it.upsert(listOf(HistoryRowIn(tables.rowJson(shot.copy(samples = emptyList()), summaryOf(shot, coreJson)), coffee.crema.core.HistoryHeavy(tables.profileJson(shot), tables.brewSeriesJson(shot)), false)))
            }
        } finally {
            b.now { it.closeAll() }
        }
    }

    @Test fun `a recipe capture on its way in holds the upgrade until a boot with none`() = runBlocking<Unit> {
        plantFixture()
        // Changes the core numbered and holds (X66), as the recipe route
        // tells the store: stamped with generation 0, which the upgrade
        // would move on from.
        store().apply { recipeHeadPending = { true } }.also { it.loadAll() }.closeForTest()
        assertEquals(0, markerGeneration(), "held while the core's changes wait")
        assertTrue(!db(1).exists())
        // An older version's journal (unreadable counts as pending).
        val journal = File(filesDir, LegacyRecipeJournal.FILE_NAME).apply { writeText("{") }
        boot().closeForTest()
        assertEquals(0, markerGeneration(), "held while the capture waits")
        assertTrue(!db(1).exists())
        assertTrue(journal.delete())
        val s = boot()
        assertEquals(1, markerGeneration(), "then upgraded: ${s.lastError}")
        assertWhole(s, fixtureShots())
    }

    @Test fun `a damaged marker is kept aside, not lost under the upgrade's writes`() = runBlocking<Unit> {
        plantFixture()
        val damaged = ByteArray(marker.length().toInt())
        marker.writeBytes(damaged)
        val s = boot()
        assertEquals(1, markerGeneration(), "rebuilt from the done-record, then upgraded: ${s.lastError}")
        val kept = filesDir.listFiles().orEmpty().filter { it.name.startsWith(marker.name + ".corrupt-") }
        assertEquals(1, kept.size, "the damaged marker, kept aside")
        assertContentEquals(damaged, kept.single().readBytes())
    }

    /** A profile the core reads, as a capture's is. */
    private fun readableProfile() = fixtureShots().first { it.profile != null }.profile

    private val journal get() = File(sqliteDir, Stage2Files.PENDING_NAME)

    private fun line(e: JournalEntry) = coreJson.encodeToString(JournalEntry.serializer(), e) + "\n"

    @Test fun `curves in an older build's form, with no frame numbers, upgrade`() = runBlocking<Unit> {
        plantFixture()
        val old = fixtureShots().filter { s -> s.samples.isNotEmpty() && s.samples.all { it.frameNumber == null } }
        assertTrue(old.isNotEmpty(), "the fixture holds them")
        val s = boot()
        assertEquals(1, markerGeneration(), "upgraded: ${s.lastError}")
        for (shot in old) {
            val got = s.loadFull(assertNotNull(s.loadRows().firstOrNull { it.id == shot.id })).samples
            // The core's shape (a backup's) has no "frame not known" and no channel at 0: frame 0, and none.
            assertEquals(shot.samples.map { coffee.crema.visualizer.wireSample(it) }, got, shot.id)
        }
    }

    @Test fun `a damaged series file over an intact json curve upgrades with the json's curve, as the store reads it`() = runBlocking<Unit> {
        plantFixture()
        val shot = fixtureShots().first { it.samples.isNotEmpty() }
        val files = SeriesFiles(seriesDir, coreJson)
        // The .json the migration copied from, still there, and its .series.gz gone bad.
        files.jsonFile(shot.id).writeText(coreJson.encodeToString(kotlinx.serialization.builtins.ListSerializer(coffee.crema.ui.TelemetrySample.serializer()), shot.samples))
        series(shot.id).writeBytes(byteArrayOf(1, 2, 3))
        assertEquals(shot.samples, (files.peek(shot.id) as SeriesRead.Found).samples, "a peek finds the json")
        val s = boot()
        assertEquals(1, markerGeneration(), "upgraded: ${s.lastError}")
        assertNull(FlatHistoryFixture.mismatch(s.loadFull(assertNotNull(s.loadRows().firstOrNull { it.id == shot.id })), shot), "the curve is the json's")
        // The live reader finds the same, in one read.
        assertEquals(shot.samples, (SeriesFiles(seriesDir, coreJson).read(shot.id) as SeriesRead.Found).samples)
    }

    @Test fun `a marker that won't write after done keeps the store off the new file, and nothing is lost`() = runBlocking<Unit> {
        plantFixture()
        // Out of space for the marker, its repair included, once the copy says done.
        SafeFile.beforeRename = { if (it.name.startsWith(marker.name)) throw java.io.IOException("No space left on device") }
        val s = boot()
        assertEquals(HistoryHealth.UNAVAILABLE, s.health, "blocked, with the storage notice")
        assertEquals(0, markerGeneration(), "the marker still names n")
        assertEquals(0, coreJson.decodeFromString(DoneRecord.serializer(), doneRecord.readText()).generation, "the done-record back to n")
        // Space again, and in this session a capture, an edit and a delete: they wait in the journal, never in n+1.
        SafeFile.beforeRename = {}
        val captured = HistoryFixtures.rows(1, samplesPer = 10, start = 1_800_000_000_000L).single().copy(id = "captured-blocked", profile = readableProfile())
        s.save(listOf(captured))
        val edited = fixtureShots()[2]
        s.save(listOf(edited.copy(notes = "edited while blocked")))
        val deleted = fixtureShots()[4]
        s.delete(listOf(deleted.id))
        s.closeForTest()
        // The next start: n, its journal, then the upgrade again.
        val again = boot()
        assertEquals(HistoryHealth.OK, again.health, again.lastError)
        assertTrue(markerGeneration() > 1, "upgraded again, to a generation above the unused copy")
        val expected = fixtureShots().filter { it.id != deleted.id }.map { if (it.id == edited.id) it.copy(notes = "edited while blocked") else it } + captured
        assertWhole(again, expected)
    }

    @Test fun `stage 2's journal lands in n before the upgrade starts`() = runBlocking<Unit> {
        plantFixture()
        val edited = fixtureShots()[1]
        journal.writeText(line(JournalEntry(put = edited.copy(samples = emptyList(), notes = "journaled before"))))
        val s = boot()
        assertEquals(1, markerGeneration(), "drained, then upgraded in the same boot: ${s.lastError}")
        assertTrue(!journal.exists() || journal.length() == 0L)
        assertWhole(s, fixtureShots().map { if (it.id == edited.id) it.copy(notes = "journaled before") else it })
    }

    @Test fun `a journal that can't drain holds the upgrade, and its line keeps the curve`() = runBlocking<Unit> {
        plantFixture()
        // A line that kept its curve (its series file didn't write), and the truth file failing to take it.
        val pulled = HistoryFixtures.rows(1, samplesPer = 14, start = 1_800_000_000_000L).single().copy(id = "pulled-full", profile = readableProfile())
        journal.writeText(line(JournalEntry(put = pulled)))
        HistoryAuthority.afterUpsert = { _, _ -> throw java.io.IOException("No space left on device") }
        try {
            boot().closeForTest()
        } finally {
            HistoryAuthority.afterUpsert = { _, _ -> }
        }
        assertEquals(0, markerGeneration(), "held while the journal can't drain")
        assertTrue(journal.readText().contains(pulled.id), "the line stays")
        val s = boot()
        assertEquals(1, markerGeneration(), "drained, then upgraded: ${s.lastError}")
        assertWhole(s, fixtureShots() + pulled)
    }

    @Test fun `a journal line refused for what it holds is kept aside and the lines after it land`() = runBlocking<Unit> {
        plantFixture()
        // A recipe shot the core writer saved before the upgrade (the rest flat), and a line that edits one of its recorded facts (#1034).
        HistoryStore.rowUpgradeEnabled = false
        val link = coreJson.parseToJsonElement("""{"runId":"run:example","stepId":"s_example","stepNo":1,"stepCount":1}""")
        val run = """{"id":"run:example","recipeId":"recipe:example","recipeName":"Example recipe","recipe":{"v":99},"startedAt":10,"endedAt":20,"updatedAt":20,"status":"complete","parts":[{"kind":"shot","stepId":"s_example","status":"done","shotId":"captured"}]}"""
        val captured = HistoryFixtures.rows(1, samplesPer = 6, start = 1_800_000_000_000L).single()
            .copy(id = "captured", run = link, recipeName = "Example recipe", doseG = 18f, profile = readableProfile())
        store().also { st ->
            st.loadAll()
            assertTrue(st.restoreRuns(listOf(run)))
            assertTrue(st.save(listOf(captured)))
            st.closeForTest()
        }
        HistoryStore.rowUpgradeEnabled = true
        val after = fixtureShots()[5]
        val refused = line(JournalEntry(put = captured.copy(samples = emptyList(), doseG = 1f)))
        journal.writeText(refused + line(JournalEntry(put = after.copy(samples = emptyList(), notes = "after it"))))
        val s = boot()
        assertEquals("after it", s.row(after.id)?.notes, "the line after it landed")
        assertEquals(refused, File(sqliteDir, Stage2Files.REFUSED_NAME).readText(), "the refused line, kept")
        assertEquals(1, s.takeRefusedChanges(), "said, for History's notice")
        assertEquals(0, s.takeRefusedChanges(), "once")
        assertEquals(1, markerGeneration(), "and the upgrade went ahead: ${s.lastError}")
        assertEquals(18f, s.row(captured.id)?.doseG, "the recorded fact as captured")
    }

    @Test fun `short of space, the upgrade waits for more, and a disk that fills part-way leaves no copy`() = runBlocking<Unit> {
        plantFixture()
        var free = 1L
        HistoryStore.freeSpaceForTest = { free }
        boot().closeForTest()
        val need = coreJson.decodeFromString(Stage2Marker.serializer(), marker.readText()).upgradeNeedBytes
        assertTrue(need > HistoryRowUpgrade.MARGIN_BYTES, "the space it needs, recorded: $need")
        assertEquals(1, coreJson.decodeFromString(Stage2Marker.serializer(), marker.readText()).upgradeFailures)
        // Not tried again until there's that much.
        free = need - 1
        boot().closeForTest()
        assertEquals(1, coreJson.decodeFromString(Stage2Marker.serializer(), marker.readText()).upgradeFailures, "not tried")
        // Enough by the estimate, but the disk fills part-way: the copy goes at once.
        free = need
        HistoryRowUpgrade.duringForTest = {
            HistoryRowUpgrade.duringForTest = null
            throw android.database.sqlite.SQLiteFullException("database or disk is full")
        }
        boot().closeForTest()
        assertTrue(!db(1).exists() && !File(db(1).path + "-wal").exists(), "the failed copy deleted")
        val m = coreJson.decodeFromString(Stage2Marker.serializer(), marker.readText())
        assertEquals(0, m.generation)
        assertTrue(m.upgradeNeedBytes > need, "more than it had: ${m.upgradeNeedBytes}")
        // With the space, it passes.
        free = Long.MAX_VALUE / 2
        val s = boot()
        assertEquals(1, markerGeneration(), s.lastError)
        assertWhole(s, fixtureShots())
    }

    @Test fun `a shot pulled while the upgrade runs on a full disk keeps its curve`() = runBlocking<Unit> {
        plantFixture()
        val pulled = HistoryFixtures.rows(1, samplesPer = 16, start = 1_800_000_000_000L).single().copy(id = "pulled-meanwhile", profile = readableProfile())
        val s = store()
        HistoryRowUpgrade.duringForTest = {
            HistoryRowUpgrade.duringForTest = null
            // Its curve won't write, but the journal's line will.
            SeriesFiles.beforeWrite = { throw java.io.IOException("No space left on device") }
            runBlocking { s.save(listOf(pulled)) }
        }
        try {
            s.loadAll()
        } finally {
            SeriesFiles.beforeWrite = {}
        }
        // The journal's line kept the curve, and the switch put it in the row: no series file needed.
        assertEquals(1, markerGeneration(), "switched: ${s.lastError}")
        assertWhole(s, fixtureShots() + pulled)
        s.closeForTest()
        val again = boot()
        assertWhole(again, fixtureShots() + pulled)
    }

    @Test fun `a rating and a delete made during the copy survive the switch`() = runBlocking<Unit> {
        plantFixture()
        val rated = fixtureShots()[7]
        val deleted = fixtureShots()[8]
        val s = store()
        HistoryRowUpgrade.duringForTest = {
            HistoryRowUpgrade.duringForTest = null
            // Blocked: both wait in stage 2's journal, a flat line and a delete.
            runBlocking {
                s.save(listOf(rated.copy(rating = 4)))
                s.delete(listOf(deleted.id))
            }
        }
        s.loadAll()
        assertEquals(1, markerGeneration(), "switched: ${s.lastError}")
        assertTrue(!File(sqliteDir, Stage2Files.REFUSED_NAME).exists(), "nothing set aside")
        assertEquals(0, s.takeRefusedChanges())
        val expected = fixtureShots().filter { it.id != deleted.id }.map { if (it.id == rated.id) it.copy(rating = 4) else it }
        assertWhole(s, expected)
        s.closeForTest()
        val again = boot()
        assertWhole(again, expected)
        again.closeForTest()
        // n took the journal at the switch; the copy holds each row in the core's shape.
        assertTrue(whole(1).values.all { isNativeRow(it.first) })
    }

    @Test fun `a copy a force-stop left doesn't count against the space the upgrade needs`() = runBlocking<Unit> {
        plantFixture()
        // The space the upgrade needs, as it records it when short.
        var free = 1L
        HistoryStore.freeSpaceForTest = { free }
        boot().closeForTest()
        val need = coreJson.decodeFromString(Stage2Marker.serializer(), marker.readText()).upgradeNeedBytes
        assertTrue(need > 0)
        // Just that much, and a force-stop just after the copy: its file stays.
        free = need
        HistoryRowUpgrade.FAULTS += UpgradeFault.AFTER_COPY
        val killed = store()
        assertTrue(runCatching { killed.loadAll() }.exceptionOrNull() is SimulatedCrash, "killed")
        killed.closeForTest()
        assertTrue(db(1).exists(), "the interrupted copy")
        val leftover = db(1).length() + File(db(1).path + "-wal").length()
        // Its space is the difference: free once it's gone.
        HistoryStore.freeSpaceForTest = { if (db(1).exists()) need - leftover else need }
        val s = boot()
        assertEquals(1, markerGeneration(), "the copy gone, then upgraded: ${s.lastError}")
        assertWhole(s, fixtureShots())
    }

    /** [id]'s series file, as the store names it. */
    private fun series(id: String): File = SeriesFiles(seriesDir, coreJson).gzFile(id)

    @Test fun `without the space for its copy the upgrade waits and the store stays as it is`() = runBlocking<Unit> {
        plantFixture()
        HistoryStore.freeSpaceForTest = { 1L }
        val s = boot()
        assertEquals(HistoryHealth.OK, s.health)
        assertEquals(0, markerGeneration())
        assertTrue(!db(1).exists())
        assertWhole(s, fixtureShots())
    }

    @Test fun `the upgrade is on in this build`() {
        assertEquals(true, HistoryStore.ROW_UPGRADE_IN_BUILD, "with the one writer, which keeps rows in the core's shape")
    }

}
