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
        val late = HistoryFixtures.rows(1, samplesPer = 12, start = 1_800_000_000_000L).single().copy(id = "saved-meanwhile")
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
        // A shot whose profile the core can't read (no pump on its steps), saved by the flat writer.
        HistoryStore.rowUpgradeEnabled = false
        val odd = HistoryFixtures.rows(1, samplesPer = 6, start = 1_800_000_000_000L).single().copy(id = "odd-profile", profile = HistoryFixtures.profile(9))
        store().also { it.loadAll(); it.save(listOf(odd)); it.closeForTest() }
        HistoryStore.rowUpgradeEnabled = true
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

    @Test fun `the upgrade stays off in this build`() {
        assertEquals(false, HistoryStore.ROW_UPGRADE_IN_BUILD, "it turns on with the writer that keeps rows in the core's shape")
    }

}
