package coffee.crema.history

import android.app.Application
import androidx.test.core.app.ApplicationProvider
import coffee.crema.core.HistoryRole
import coffee.crema.core.HistoryRowIn
import coffee.crema.core.ShotBean
import coffee.crema.persist.SafeFile
import coffee.crema.ui.coreJson
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonObject
import org.junit.After
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.ParameterizedRobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.test.fail

/**
 * Every edit the flat editor makes today lands on a row in the core's shape
 * (#1262): each field, through the store's own edit ([HistoryStore.update],
 * then a flush) and through [editLanded], read back from
 * `history.db`. The rest of the row stays as it was, a key this app doesn't
 * model included. A recipe shot takes its annotations, never its facts (#1034).
 */
@RunWith(ParameterizedRobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class CoreRowEditsTest(private val field: String) {
    @get:org.junit.Rule val hang = HangWatch()
    @get:org.junit.Rule val stage2 = Stage2Rule(enabled = true)

    /** One edit: [edit] of the row, and [read] of the field it changes. */
    class FieldEdit(val edit: (ShotRow) -> ShotRow, val read: (ShotMeta) -> Any?, val annotation: Boolean)

    companion object {
        private const val RECIPE_RUN = """{"id":"run:example","recipeId":"recipe:example","recipeName":"Example recipe","recipe":{"v":99},"startedAt":10,"endedAt":20,"updatedAt":20,"status":"complete","parts":[{"kind":"shot","stepId":"s_example","status":"done","shotId":"machine"}]}"""

        private val bean = ShotBean(beanId = "bean-edit", name = "Example Lot 7", roasterName = "Example Roaster", roastedOn = "2026-11-02", tags = listOf("washed"), grinderSetting = "12")

        private fun annotation(edit: (ShotRow) -> ShotRow, read: (ShotMeta) -> Any?) = FieldEdit(edit, read, annotation = true)

        private fun fact(edit: (ShotRow) -> ShotRow, read: (ShotMeta) -> Any?) = FieldEdit(edit, read, annotation = false)

        /** The flat editor's edit set ([ShotEditDraft.applyTo]), and the sync stamps and pin the app writes. */
        val EDITS: Map<String, FieldEdit> = linkedMapOf(
            "rating" to annotation({ it.copy(rating = 4) }, { it.rating }),
            "notes" to annotation({ it.copy(notes = "Edited note") }, { it.notes }),
            "nextPlan" to annotation({ it.copy(nextPlan = "Grind finer") }, { it.nextPlan }),
            "tags" to annotation({ it.copy(tags = listOf("sour", "retry")) }, { it.tags }),
            "grind" to annotation({ it.copy(grindSetting = "4.5", grindRpm = 900) }, { it.grindSetting to it.grindRpm }),
            "barista" to annotation({ it.copy(barista = "Example Barista") }, { it.barista }),
            "drinker" to annotation({ it.copy(drinker = "Example Drinker") }, { it.drinker }),
            "privacy" to annotation({ it.copy(privacy = "private") }, { it.privacy }),
            "pinned" to annotation({ it.copy(pinned = true) }, { it.pinned }),
            "visualizerId" to annotation({ it.copy(visualizerId = "vis-edit") }, { it.visualizerId }),
            "decentId" to annotation({ it.copy(decentId = "decent-edit") }, { it.decentId }),
            "visualizerUpdatedAt" to annotation({ it.copy(visualizerUpdatedAt = 1_800_000_123_000L) }, { it.visualizerUpdatedAt }),
            "tds" to annotation({ it.copy(tds = 9.25f, extractionYield = 21.5f) }, { it.tds to it.extractionYield }),
            "grinder" to fact({ it.copy(grinderModel = "Example Grinder", grinderId = "grinder-edit") }, { it.grinderModel to it.grinderId }),
            "bean" to fact({ it.copy(bean = bean) }, { it.bean }),
            "dose" to fact({ it.copy(doseG = 19.5f, doseSource = "typed") }, { it.doseG to it.doseSource }),
            "waterG" to fact({ it.copy(waterG = 250f) }, { it.waterG }),
            "yieldG" to fact({ it.copy(yieldG = 41.5f) }, { it.yieldG }),
            "brewTempC" to fact({ it.copy(brewTempC = 91.5f) }, { it.brewTempC }),
            "durationMs" to fact({ it.copy(durationMs = 31_000) }, { it.durationMs }),
            "completedAtMs" to fact({ it.copy(completedAtMs = it.completedAtMs - 60_000) }, { it.completedAtMs }),
            "bagDebitG" to fact({ it.copy(bagDebitG = 19.5f) }, { it.bagDebitG }),
        )

        @JvmStatic
        @ParameterizedRobolectricTestRunner.Parameters(name = "{0}")
        fun fields(): List<Array<Any>> = EDITS.keys.map { arrayOf<Any>(it) }
    }

    private val app = ApplicationProvider.getApplicationContext<Application>()
    private val filesDir get() = app.filesDir
    private val sqliteDir get() = File(filesDir, HistoryStore.SQLITE_DIR)
    private val marker get() = File(filesDir, HistoryStore.SQLITE_MARKER_NAME)
    private val stores = mutableListOf<HistoryStore>()
    private val tables = HistoryTables(coreJson)
    private val edit get() = EDITS.getValue(field)

    private fun store() = HistoryStore(app, coreJson, 7).also { stores += it }

    @Before fun clean() {
        SafeFile.openAllForTest()
        HistoryStore.rowUpgradeEnabled = true
        HistoryStore.faults.clear()
        runBlocking { store().erase() }
        File(filesDir, "shot-series").deleteRecursively()
    }

    @After fun tidy() {
        HistoryStore.rowUpgradeEnabled = HistoryStore.ROW_UPGRADE_IN_BUILD
        runBlocking { stores.forEach { it.closeForTest() } }
        SafeFile.resetForTest()
    }

    private fun truthFile(): File {
        val g = coreJson.decodeFromString(Stage2Marker.serializer(), marker.readText()).generation
        return File(sqliteDir, if (g == 0) "history.db" else "history-$g.db")
    }

    /** [block] on the truth file, opened as the store opens it. The store must be closed. */
    private fun <T> onTruth(block: (coffee.crema.core.HistoryDb) -> T): T {
        val b = HistoryDbBridge.openNow(truthFile(), HistoryDbBridge.options(HistoryRole.AUTHORITY))
        try {
            return b.now { block(it) }
        } finally {
            b.now { it.closeAll() }
        }
    }

    private fun raw(id: String): JsonObject = onTruth { db -> parseRow(db.get(listOf(id)).single().rowJson) }

    /**
     * Two shots saved on an upgraded `history.db`: a machine shot and a manual
     * log, each then given a key this app doesn't model. With [run], the
     * machine shot is a recipe capture's. Their rows, whole, as stored.
     */
    private fun seeded(run: JsonObject? = null): List<StoredShot> = runBlocking {
        val machine = HistoryFixtures.rows(1, samplesPer = 12, start = 1_800_000_000_000L).single()
            .copy(id = "machine", tds = 8.5f, extractionYield = 20.5f, run = run, recipeName = run?.let { "Example recipe" })
        val manual = StoredShot(
            id = "manual", completedAtMs = 1_800_000_100_000L, durationMs = 180_000, doseG = 15f, yieldG = 240f,
            brewMethod = "v60", waterG = 240f, brewTempC = 94f, notes = "Manual log",
        )
        val s = store()
        s.loadAll()
        // A recipe run that holds the machine shot, so the core keeps its link.
        if (run != null) assertTrue(s.restoreRuns(listOf(RECIPE_RUN)))
        assertTrue(s.save(listOf(machine, manual)))
        s.closeForTest()
        onTruth { db ->
            val rows = db.get(listOf(machine.id, manual.id))
            assertEquals(2, rows.size)
            for (r in rows) assertTrue(isNativeRow(r.rowJson), "${r.id}: in the core's shape")
            // A key this app doesn't model, at the top and inside an object it does.
            db.upsert(
                rows.map {
                    val raw = parseRow(it.rowJson)
                    val metadata = JsonObject(raw.getValue("metadata").jsonObject + ("futureNested" to JsonPrimitive("opaque")))
                    HistoryRowIn(JsonObject(raw + ("future" to JsonPrimitive("opaque")) + ("metadata" to metadata)).toString(), null, false)
                },
            )
        }
        onTruth { db -> db.get(listOf(machine.id, manual.id)).map { tables.decodeRow(it.rowJson).shot } }
    }

    /** [id]'s row on the truth file holds [want] whole, with the edit's field as [want] has it, and its unknown key. */
    private fun assertLanded(id: String, want: StoredShot) {
        val raw = raw(id)
        assertTrue(isNativeRow(raw), "$field: $id still in the core's shape")
        assertEquals(JsonPrimitive("opaque"), raw["future"], "$field: $id keeps the key this app doesn't model")
        assertEquals(JsonPrimitive("opaque"), raw.getValue("metadata").jsonObject["futureNested"], "$field: $id keeps the one inside its metadata")
        val got = tables.decodeRow(raw.toString()).shot
        assertEquals(edit.read(want), edit.read(got), "$field: $id's field as written")
        FlatHistoryFixture.mismatch(got, want)?.let { fail("$field: the rest of $id's row: $it") }
    }

    @Test fun `the store's edit lands on a row in the core's shape`() = runBlocking {
        val before = seeded()
        val s = store()
        s.loadAll()
        val wants = before.map { shot ->
            val row = assertNotNull(s.update(shot.id, edit.edit), "${shot.id}: editable")
            row.joined(shot)
        }
        assertTrue(s.flush(), "$field: written")
        // As memory holds it: the edit, the rest as stored.
        for (w in wants) assertEquals(edit.read(w), edit.read(assertNotNull(s.row(w.id))), "$field: ${w.id} in memory")
        s.closeForTest()
        for (w in wants) assertLanded(w.id, w)
        // And as a relaunch reads it.
        val again = store()
        again.loadAll()
        for (w in wants) assertEquals(edit.read(w), edit.read(assertNotNull(again.row(w.id))), "$field: ${w.id} after a relaunch")
    }

    @Test fun `an edit of a loaded row lands the same`() = runBlocking {
        val before = seeded()
        val s = store()
        s.loadAll()
        val wants = before.map { shot ->
            val row = assertNotNull(s.editLanded(shot.id, edit.edit), "${shot.id}: edited")
            assertEquals(edit.read(edit.edit(shot.toRow(summaryOf(shot, coreJson)))), edit.read(row), "$field: ${shot.id} as returned")
            edit.edit(shot.toRow(summaryOf(shot, coreJson))).joined(shot)
        }
        s.closeForTest()
        for (w in wants) assertLanded(w.id, w)
    }

    @Test fun `a recipe shot takes an annotation and refuses a fact, either way`() = runBlocking {
        val run = coreJson.parseToJsonElement("""{"runId":"run:example","stepId":"s_example","stepNo":1,"stepCount":1}""").jsonObject
        val before = seeded(run).first { it.id == "machine" }
        val s = store()
        s.loadAll()
        if (edit.annotation) {
            assertNotNull(s.editLanded(before.id, edit.edit))
            assertNotNull(s.update(before.id, edit.edit))
            assertTrue(s.flush())
            s.closeForTest()
            assertLanded(before.id, edit.edit(before.toRow(summaryOf(before, coreJson))).joined(before))
        } else {
            s.closeForTest()
            val stored = raw(before.id)
            val reopened = store()
            reopened.loadAll()
            assertFailsWith<IllegalStateException> { reopened.editLanded(before.id, edit.edit) }
            assertNull(reopened.update(before.id, edit.edit), "$field: the store's edit refuses it")
            assertTrue(reopened.flush())
            reopened.closeForTest()
            assertEquals(stored, raw(before.id), "$field: the recipe shot's row unchanged")
        }
    }
}

/**
 * The core writer's own rules (#1262): a profile the core can't read is left
 * out, as a backup's restore leaves it; a write it refuses is never
 * journaled, and a journal line it refuses at a launch is kept aside, not
 * holding the rest back.
 */
@RunWith(org.robolectric.RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class CoreRowWriterTest {
    @get:org.junit.Rule val hang = HangWatch()
    @get:org.junit.Rule val stage2 = Stage2Rule(enabled = true)

    private val app = ApplicationProvider.getApplicationContext<Application>()
    private val sqliteDir get() = File(app.filesDir, HistoryStore.SQLITE_DIR)
    private val marker get() = File(app.filesDir, HistoryStore.SQLITE_MARKER_NAME)
    private val stores = mutableListOf<HistoryStore>()
    private val run = """{"id":"run:example","recipeId":"recipe:example","recipeName":"Example recipe","recipe":{"v":99},"startedAt":10,"endedAt":20,"updatedAt":20,"status":"complete","parts":[{"kind":"shot","stepId":"s_example","status":"done","shotId":"captured"}]}"""

    private fun store() = HistoryStore(app, coreJson, 7).also { stores += it }

    @Before fun clean() {
        SafeFile.openAllForTest()
        HistoryStore.rowUpgradeEnabled = true
        HistoryStore.faults.clear()
        runBlocking { store().erase() }
        File(app.filesDir, "shot-series").deleteRecursively()
    }

    @After fun tidy() {
        HistoryStore.rowUpgradeEnabled = HistoryStore.ROW_UPGRADE_IN_BUILD
        runBlocking { stores.forEach { it.closeForTest() } }
        SafeFile.resetForTest()
    }

    private fun truthRaw(id: String): String {
        val g = coreJson.decodeFromString(Stage2Marker.serializer(), marker.readText()).generation
        val b = HistoryDbBridge.openNow(File(sqliteDir, if (g == 0) "history.db" else "history-$g.db"), HistoryDbBridge.options(HistoryRole.AUTHORITY))
        try {
            return b.now { it.get(listOf(id)).single().rowJson }
        } finally {
            b.now { it.closeAll() }
        }
    }

    /** A recipe shot ("captured") and an ordinary one ("plain"), saved; closed. */
    private fun seeded(): Pair<StoredShot, StoredShot> = runBlocking {
        val link = coreJson.parseToJsonElement("""{"runId":"run:example","stepId":"s_example","stepNo":1,"stepCount":1}""")
        val (a, b) = HistoryFixtures.rows(2, samplesPer = 8, start = 1_800_000_000_000L)
        val captured = a.copy(id = "captured", run = link, recipeName = "Example recipe", doseG = 18f)
        val plain = b.copy(id = "plain")
        val s = store()
        s.loadAll()
        assertTrue(s.restoreRuns(listOf(run)))
        assertTrue(s.save(listOf(captured, plain)))
        s.closeForTest()
        captured to plain
    }

    @Test fun `a profile the core can't read is left out, and the rest of the shot lands`() = runBlocking {
        seeded()
        val odd = HistoryFixtures.rows(1, samplesPer = 8, start = 1_800_000_500_000L).single().copy(id = "odd", profile = HistoryFixtures.unreadableProfile(3))
        val s = store()
        s.loadAll()
        assertTrue(s.save(listOf(odd)))
        val got = assertNotNull(s.loadShot(odd.id))
        kotlin.test.assertNull(got.profile, "left out")
        FlatHistoryFixture.mismatch(got, odd.copy(profile = null))?.let { fail(it) }
        s.closeForTest()
        assertTrue(isNativeRow(truthRaw(odd.id)))
    }

    @Test fun `a recipe shot's fact written whole is refused, not journaled, and memory keeps the stored row`() = runBlocking {
        val (captured, _) = seeded()
        val before = truthRaw(captured.id)
        val s = store()
        s.loadAll()
        kotlin.test.assertFalse(s.save(listOf(captured.copy(doseG = 1f))), "refused")
        assertEquals(18f, assertNotNull(s.row(captured.id)).doseG, "memory: the stored row")
        kotlin.test.assertFalse(File(sqliteDir, Stage2Files.PENDING_NAME).exists(), "nothing journaled to be refused again")
        s.closeForTest()
        assertEquals(before, truthRaw(captured.id))
    }

    @Test fun `a row that reads back different isn't taken as saved, and its journal line lands it at the next launch`() = runBlocking {
        val (_, plain) = seeded()
        val s = store()
        s.loadAll()
        // What lands isn't what was written: the store must not take it as saved.
        HistoryAuthority.afterUpsert = { db, ids ->
            if (plain.id in ids) db.now { it.upsert(listOf(HistoryRowIn(coffee.crema.visualizer.wireShotJson(plain.copy(notes = "not what was written"), forBackup = true).toString(), null, false))) }
        }
        try {
            kotlin.test.assertFalse(s.save(listOf(plain.copy(notes = "written"))), "not saved")
        } finally {
            HistoryAuthority.afterUpsert = { _, _ -> }
        }
        assertTrue(File(sqliteDir, Stage2Files.PENDING_NAME).readText().contains("written"), "journaled")
        s.closeForTest()
        val again = store()
        again.loadAll()
        assertEquals("written", assertNotNull(again.loadShot(plain.id)).notes, "the journal landed it")
        again.closeForTest()
    }

    @Test fun `a journal line refused at a launch is kept aside and the rest lands`() = runBlocking {
        val (captured, plain) = seeded()
        val before = truthRaw(captured.id)
        fun put(s: StoredShot) = coreJson.encodeToString(JournalEntry.serializer(), JournalEntry(put = s.copy(samples = emptyList(), profile = null, brewSeries = null))) + "\n"
        val refusedLine = put(captured.copy(doseG = 1f))
        File(sqliteDir, Stage2Files.PENDING_NAME).writeText(refusedLine + put(plain.copy(notes = "edited in the journal")))
        val s = store()
        s.loadAll()
        assertEquals("edited in the journal", assertNotNull(s.row(plain.id)).notes, "the line after it landed")
        assertEquals(18f, assertNotNull(s.row(captured.id)).doseG)
        s.closeForTest()
        kotlin.test.assertFalse(File(sqliteDir, Stage2Files.PENDING_NAME).exists(), "the journal merged")
        assertEquals(refusedLine, File(sqliteDir, Stage2Files.REFUSED_NAME).readText(), "the refused line, kept")
        assertEquals(before, truthRaw(captured.id))
    }

    /** [block] with no room for a transaction on history.db: SQLite says the disk is full, the journal still writes. */
    private suspend fun <T> diskFull(block: suspend () -> T): T {
        HistoryStore.faults += MigrationFault.DISK_FULL
        try {
            return block()
        } finally {
            HistoryStore.faults -= MigrationFault.DISK_FULL
        }
    }

    private suspend fun curveSurvivesAFullDisk(id: String) {
        seeded()
        val pulled = HistoryFixtures.rows(1, samplesPer = 14, start = 1_800_000_500_000L).single().copy(id = id, profile = null)
        val s = store()
        s.loadAll()
        kotlin.test.assertFalse(diskFull { s.save(listOf(pulled)) }, "not saved")
        s.closeForTest()
        val again = store()
        again.loadAll()
        FlatHistoryFixture.mismatch(assertNotNull(again.loadShot(id), "the journal landed it"), pulled)?.let { fail(it) }
    }

    @Test fun `a shot pulled on a full disk keeps its curve through a kill`() = runBlocking {
        curveSurvivesAFullDisk("pulled-full")
    }

    @Test fun `and with no room for its series file either`() = runBlocking {
        SeriesFiles.beforeWrite = { throw java.io.IOException("No space left on device") }
        try {
            curveSurvivesAFullDisk("pulled-fuller")
        } finally {
            SeriesFiles.beforeWrite = {}
        }
    }

    @Test fun `a pin after an upload's id waited in the journal keeps both after a restart`() = runBlocking {
        val (captured, _) = seeded()
        val s = store()
        s.loadAll()
        assertNotNull(s.update(captured.id) { it.copy(visualizerId = "vis-example") })
        kotlin.test.assertFalse(diskFull { s.flush() }, "journaled")
        val pinned = assertNotNull(s.editLanded(captured.id) { it.copy(pinned = true) })
        assertEquals("vis-example" to true, pinned.visualizerId to pinned.pinned, "in memory")
        s.closeForTest()
        val again = store()
        again.loadAll()
        val row = assertNotNull(again.row(captured.id))
        assertEquals("vis-example" to true, row.visualizerId to row.pinned, "after a restart")
    }

    /** A shot of one coffee and profile with a curve, as a backup or a capture brings it. */
    private fun matchShot(id: String, at: Long) =
        HistoryFixtures.rows(1, samplesPer = 8, start = at).single().copy(id = id, profileId = "profile:example", bean = null, brewMethod = null)

    private fun marks(s: HistoryStore) = s.matchMarks.value

    private fun pins(s: HistoryStore) = s.rows().filter { it.pinned }.map { it.id }.toSet()

    /** A store with "m1" and "m2", the newer, of one coffee and profile. */
    private suspend fun twoShots(): HistoryStore {
        seeded()
        val s = store()
        s.loadAll()
        assertTrue(s.save(listOf(matchShot("m1", 1_800_000_800_000L), matchShot("m2", 1_800_000_900_000L))))
        return s
    }

    private suspend fun reopened(s: HistoryStore): HistoryStore {
        s.closeForTest()
        return store().also { it.loadAll() }
    }

    /** [sql] on the closed truth file, as a build that knows no marks could leave it. */
    private fun elsewhere(sql: String) {
        val g = coreJson.decodeFromString(Stage2Marker.serializer(), marker.readText()).generation
        android.database.sqlite.SQLiteDatabase.openDatabase(
            File(sqliteDir, if (g == 0) "history.db" else "history-$g.db").path, null, android.database.sqlite.SQLiteDatabase.OPEN_READWRITE,
        ).use { it.execSQL(sql) }
    }

    @Test fun `the shot to match stays through edits and a restart, and only Unpin takes its pin`() = runBlocking {
        val s = twoShots()
        s.markToMatch("m1", true)
        s.markToMatch("m2", true)
        assertEquals(setOf("m2"), marks(s))
        s.update("m2") { it.copy(notes = "Example note") }
        assertTrue(s.flush())
        val again = reopened(s)
        assertEquals(setOf("m2"), marks(again))
        assertEquals(setOf("m1", "m2"), pins(again))
        // A row saved with no pin keeps the marked shot's, here as on disk.
        again.update("m2") { it.copy(pinned = false) }
        assertTrue(again.flush())
        assertEquals(setOf("m2") to setOf("m1", "m2"), marks(again) to pins(again))
        again.unpin("m2")
        assertEquals(emptySet<String>() to setOf("m1"), marks(again) to pins(again), "no older mark comes back")
        again.markToMatch("m1", true)
        again.markToMatch("m1", false)
        assertEquals(emptySet<String>() to setOf("m1"), marks(again) to pins(again), "the mark goes, the pin stays")
        again.closeForTest()
        assertTrue("pinned" !in coreJson.parseToJsonElement(truthRaw("m2")).jsonObject)
    }

    @Test fun `an edit waiting as its shot is marked or unpinned takes the pin as it is now`() = runBlocking {
        val s = twoShots()
        for ((note, on) in listOf("Marked" to true, "Unpinned" to false)) {
            // Made as the change lands: from the row before it, and not written yet.
            s.beforeRunChangeLandsForTest = { s.update("m1") { it.copy(notes = note) } }
            if (on) s.markToMatch("m1", true) else s.unpin("m1")
            s.beforeRunChangeLandsForTest = null
            assertEquals(note to on, s.row("m1")!!.let { it.notes to it.pinned }, "waiting")
            assertTrue(s.flush())
            assertEquals(note to on, s.row("m1")!!.let { it.notes to it.pinned }, "landed")
            assertEquals(if (on) setOf("m1") else emptySet(), marks(s))
        }
    }

    @Test fun `a shot unpinned by a build with no marks is no shot to match, nor after a note saved here`() = runBlocking {
        var s = twoShots()
        s.markToMatch("m1", true)
        s.closeForTest()
        elsewhere("UPDATE shot SET pinned = 0, row_json = replace(row_json, '\"pinned\":true', '\"pinned\":false') WHERE id = 'm1'")
        s = store().also { it.loadAll() }
        assertEquals(emptySet<String>() to emptySet<String>(), marks(s) to pins(s))
        s.update("m1") { it.copy(notes = "Example note") }
        assertTrue(s.flush())
        assertEquals(emptySet<String>() to emptySet<String>(), marks(s) to pins(s))
        s.update("m1") { it.copy(pinned = true) }
        assertTrue(s.flush())
        assertEquals(emptySet<String>() to setOf("m1"), marks(s) to pins(s), "pinned again, not marked")
    }

    @Test fun `a restore's row still waiting after a relaunch keeps a marked shot's pin, one that isn't the match too`() = runBlocking {
        val s = twoShots()
        s.markToMatch("m1", true)
        // Both marked, as two coffees that met leave them: only m2 is the match.
        s.restoreMarks(listOf("m2"), replace = true)
        s.closeForTest()
        elsewhere("UPDATE meta SET value = '[\"m1\",\"m2\"]' WHERE key = 'match_marks'")
        val full = store().also { it.loadAll() }
        assertEquals(setOf("m2"), marks(full))
        val row = full.stage(matchShot("m1", 1_800_000_800_000L).copy(notes = "Theirs"))
        full.restoring(listOf("m1"))
        kotlin.test.assertFalse(diskFull { full.saveAll(listOf(row)) }, "journaled")
        assertEquals(setOf("m1", "m2"), pins(full), "waiting")
        full.closeForTest()
        // A line with no pin, as the build before this one journaled it.
        val journal = File(sqliteDir, Stage2Files.PENDING_NAME)
        journal.writeText(journal.readText().replace("\"pinned\":true", "\"pinned\":false"))
        val again = store()
        diskFull { again.loadAll() }
        assertEquals("Theirs", again.row("m1")!!.notes, "still waiting")
        assertEquals(setOf("m1", "m2"), pins(again), "read back")
    }

    @Test fun `two coffees made one show the newest mark, and both come back when they part`() = runBlocking {
        seeded()
        val s = store()
        s.loadAll()
        fun bag(id: String, name: String) = ShotBean(beanId = id, name = name)
        assertTrue(s.save(listOf(
            matchShot("a", 1_800_000_800_000L).copy(bean = bag("bag-a", "Example")),
            matchShot("b", 1_800_000_900_000L).copy(bean = bag("bag-b", "Other")),
        )))
        // Reversed: the newer shot is marked first.
        s.markToMatch("b", true)
        s.markToMatch("a", true)
        assertEquals(setOf("a", "b"), marks(s))
        fun bean(id: String, name: String) = coffee.crema.core.HistoryLiveBean(beanId = id, name = name, roaster = null, tags = emptyList())
        fun live(nameA: String) = coffee.crema.core.HistoryLive(beans = listOf(bean("bag-a", nameA), bean("bag-b", "Other")), methods = emptyList())
        assertTrue(s.setIndexLive(live("Other")))
        assertEquals(setOf("b"), marks(s))
        assertTrue(s.setIndexLive(live("Example")))
        assertEquals(setOf("a", "b"), marks(s))
    }

    @Test fun `a restore's marks, a Merge's under the one here, a Replace's over it, and the same when run again`() = runBlocking {
        val s = twoShots()
        s.markToMatch("m2", true)
        repeat(2) {
            s.restoreMarks(listOf("m1", "not-here"), replace = false)
            assertEquals(setOf("m2") to setOf("m2"), marks(s) to pins(s), "Merge")
        }
        repeat(2) {
            s.restoreMarks(listOf("m1", "not-here"), replace = true)
            assertEquals(setOf("m1") to setOf("m1", "m2"), marks(s) to pins(s), "Replace")
        }
        s.restoreMarks(emptyList(), replace = true)
        assertEquals(emptySet(), marks(s))
        // With none here, a Merge takes the newest of the backup's.
        s.restoreMarks(listOf("m2", "m1"), replace = false)
        assertEquals(setOf("m2"), marks(s))
        assertEquals(setOf("m2"), marks(reopened(s)), "on disk")
    }

    @Test fun `the marks come back with a history restored from its snapshot`() = runBlocking {
        val s = twoShots()
        s.markToMatch("m1", true)
        s.closeForTest()
        // The next day's first save takes the snapshot.
        assertTrue(File(sqliteDir, Stage2Files.SNAPSHOT_NAME).setLastModified(System.currentTimeMillis() - 86_400_000L))
        val next = store()
        next.loadAll()
        next.update("m2") { it.copy(notes = "Example note") }
        assertTrue(next.flush())
        next.closeForTest()
        sqliteDir.listFiles()!!.filter { it.name.matches(Regex("history(-\\d+)?\\.db(-wal|-shm)?")) }.forEach { it.delete() }
        val lost = store()
        assertEquals(HistoryHealth.LOST, lost.loadAll().health)
        assertEquals(emptySet(), marks(lost))
        assertEquals(HistoryHealth.OK, lost.restoreSnapshot().health)
        assertEquals(setOf("m1") to setOf("m1"), marks(lost) to pins(lost))
    }

    @Test fun `an edit that couldn't be saved and was undone stays undone after a restart`() = runBlocking {
        val (_, plain) = seeded()
        val s = store()
        s.loadAll()
        val was = assertNotNull(s.row(plain.id)).notes
        s.update(plain.id) { it.copy(notes = "Example slip") }
        kotlin.test.assertFalse(diskFull { s.flush() }, "journaled")
        s.update(plain.id) { it.copy(notes = was) }
        assertTrue(s.flush())
        s.closeForTest()
        val again = store()
        again.loadAll()
        assertEquals(was, assertNotNull(again.row(plain.id)).notes)
    }

    @Test fun `a run's own row that goes while its edit waits in the journal stays gone after a restart`() = runBlocking {
        val (captured, plain) = seeded()
        val s = store()
        s.loadAll()
        // A step that isn't a shot ran too, so the run keeps a row of its own once its shot is out.
        assertTrue(s.restoreRuns(listOf(run.replace(""""updatedAt":20""", """"updatedAt":30""").replace(""","shotId":"captured"}]""", ""","shotId":"captured"},{"kind":"steam","stepId":"s_steam","status":"done","ranS":30}]"""))))
        s.takeOutOfRun(captured.id)
        val own = s.rows().single { it.runOnly }
        s.update(own.id) { it.copy(notes = "Example note") }
        kotlin.test.assertFalse(diskFull { s.flush() }, "journaled")
        s.putBackInRun("run:example", captured.id)
        assertEquals(setOf(captured.id, plain.id), s.rows().map { it.id }.toSet())
        s.closeForTest()
        val again = store()
        again.loadAll()
        assertEquals(setOf(captured.id, plain.id), again.rows().map { it.id }.toSet(), "after a restart")
    }

    @Test fun `at a launch with a recipe entry waiting, only the journal's changes to stored rows wait`() = runBlocking {
        val (captured, plain) = seeded()
        val made = StoredShot(id = "made", completedAtMs = 1_800_000_700_000L, durationMs = 28_000)
        val s = store()
        s.loadAll()
        s.update(captured.id) { it.copy(notes = "Example note") }
        kotlin.test.assertFalse(diskFull { s.save(listOf(s.stage(made)) + listOfNotNull(s.row(captured.id))) }, "journaled")
        s.closeForTest()
        File(sqliteDir, Stage2Files.PENDING_NAME).appendText(coreJson.encodeToString(JournalEntry.serializer(), JournalEntry(delete = plain.id)) + "\n")
        val waiting = store().apply { recipeHeadPending = { true } }
        waiting.loadAll()
        assertEquals(setOf(captured.id, "made"), waiting.rows().map { it.id }.toSet(), "the delete and the new shot went in")
        assertNotNull(waiting.truthRowJsonForTest("made"))
        assertEquals("Example note", assertNotNull(waiting.row(captured.id)).notes, "shown")
        kotlin.test.assertFalse("Example note" in assertNotNull(waiting.truthRowJsonForTest(captured.id)), "not written past the entry")
        assertEquals(emptySet(), waiting.notSaved)
        kotlin.test.assertFalse(waiting.changesWaitForRecipe)
        waiting.recipeHeadPending = { false }
        assertTrue(waiting.changesWaitForRecipe)
        assertTrue(waiting.flush())
        assertTrue("Example note" in assertNotNull(waiting.truthRowJsonForTest(captured.id)))
        kotlin.test.assertFalse(waiting.changesWaitForRecipe)
        kotlin.test.assertFalse(File(sqliteDir, Stage2Files.PENDING_NAME).exists())
        waiting.closeForTest()
    }

    @Test fun `a lost history restored from its snapshot or its old copy shows its shots at once`() = runBlocking<Unit> {
        fun lose() = sqliteDir.listFiles()!!.filter { it.name.matches(Regex("history(-\\d+)?\\.db(-wal|-shm)?")) }.forEach { it.delete() }
        for (choice in listOf("snapshot", "old copy")) {
            runBlocking { store().erase() }
            if (choice == "old copy") {
                // The old copy is what the first flip left: shots.db.
                HistoryStore.stage2Enabled = false
                val flat = store()
                flat.loadAll()
                assertTrue(flat.save(HistoryFixtures.rows(2, samplesPer = 8, start = 1_800_000_000_000L)))
                flat.closeForTest()
                HistoryStore.stage2Enabled = true
                store().also { it.loadAll(); it.closeForTest() }
            } else {
                val (_, plain) = seeded()
                // The next day's first save takes the snapshot, both shots in it.
                assertTrue(File(sqliteDir, Stage2Files.SNAPSHOT_NAME).setLastModified(System.currentTimeMillis() - 86_400_000L))
                val next = store()
                next.loadAll()
                next.update(plain.id) { it.copy(notes = "Example note") }
                assertTrue(next.flush())
                next.closeForTest()
            }
            lose()
            val s = store()
            assertEquals(HistoryHealth.LOST, s.loadAll().health, choice)
            assertEquals(2, s.lostChoices.let { if (choice == "snapshot") it?.snapshotRows else it?.oldCopyRows }, "$choice: offered")
            val load = if (choice == "snapshot") s.restoreSnapshot() else s.recoverOldCopy()
            assertEquals(HistoryHealth.OK, load.health, choice)
            assertEquals(2, load.view.size, "$choice: in view")
            assertTrue(s.onHistoryDb, "$choice: open")
            for (row in load.view) assertTrue(assertNotNull(s.loadShot(row.id)).samples.isNotEmpty(), "$choice: ${row.id}'s curve")
            s.closeForTest()
        }
    }

    @Test fun `an upload's id still waiting after a relaunch on a full disk outlives the pin that lands`() = runBlocking {
        val (captured, _) = seeded()
        val s = store()
        s.loadAll()
        assertNotNull(s.update(captured.id) { it.copy(visualizerId = "vis-example") })
        kotlin.test.assertFalse(diskFull { s.flush() }, "journaled")
        s.closeForTest()
        val full = store()
        diskFull { full.loadAll() }
        assertEquals("vis-example", assertNotNull(full.row(captured.id)).visualizerId, "still waiting, and shown")
        assertEquals(setOf(captured.id), full.journaled)
        assertNotNull(full.editLanded(captured.id) { it.copy(pinned = true) })
        full.closeForTest()
        val again = store()
        again.loadAll()
        val row = assertNotNull(again.row(captured.id))
        assertEquals("vis-example" to true, row.visualizerId to row.pinned, "after another restart")
    }

    @Test fun `a shot still waiting after a relaunch on a full disk is shown whole and lands with its later edit`() = runBlocking<Unit> {
        val (_, plain) = seeded()
        val profile = coreJson.parseToJsonElement(coffee.crema.core.cremaProfileToWire((coreJson.parseToJsonElement(coffee.crema.core.builtinCremaProfiles()) as kotlinx.serialization.json.JsonArray)[0].toString())).jsonObject
        val pulled = HistoryFixtures.rows(1, samplesPer = 14, start = 1_800_000_500_000L).single().copy(id = "waiting", profile = profile)
        val s = store()
        s.loadAll()
        diskFull { s.save(listOf(pulled)) }
        s.closeForTest()
        val want = pulled.copy(notes = "Example note")
        // A second line for it, light, as the journal may hold: over the first, not in its place.
        val light = JournalEntry(put = want.copy(samples = emptyList(), profile = null, brewSeries = null))
        File(sqliteDir, Stage2Files.PENDING_NAME).appendText(coreJson.encodeToString(JournalEntry.serializer(), light) + "\n")
        val full = store()
        diskFull { full.loadAll() }
        FlatHistoryFixture.mismatch(assertNotNull(full.loadShot(pulled.id), "shown"), want)?.let { fail(it) }
        assertEquals(setOf(pulled.id, plain.id, "captured"), full.rows().map { it.id }.toSet())
        assertTrue(full.flush(), "space again")
        kotlin.test.assertFalse(File(sqliteDir, Stage2Files.PENDING_NAME).exists(), "its lines retired")
        full.closeForTest()
        val again = store()
        again.loadAll()
        FlatHistoryFixture.mismatch(assertNotNull(again.loadShot(pulled.id)), want)?.let { fail(it) }
    }

    @Test fun `a recipe shot takes a curve it lacks, never another over its own`() = runBlocking {
        seeded()
        val link = coreJson.parseToJsonElement("""{"runId":"run:example","stepId":"s_example","stepNo":1,"stepCount":1}""")
        val curve = HistoryFixtures.rows(1, samplesPer = 9, start = 1_800_000_000_000L).single().samples
        val s = store()
        s.loadAll()
        val bare = StoredShot(id = "bare", completedAtMs = 1_800_000_900_000L, durationMs = 0, doseG = 18f, run = link, recipeName = "Example recipe")
        assertTrue(s.restoreRuns(listOf(run.replace("run:example", "run:bare").replace("captured", "bare"))))
        val own = bare.copy(run = coreJson.parseToJsonElement(link.toString().replace("run:example", "run:bare")))
        assertTrue(s.save(listOf(own)))
        assertTrue(s.isRecipeRow("bare"))
        // The curve, and with it the length the row lacks; nothing else.
        kotlin.test.assertFalse(s.save(listOf(own.copy(samples = curve, doseG = 1f))), "a fact with it: refused")
        assertEquals(0, assertNotNull(s.loadShot("bare")).samples.size, "and nothing of it stays in memory")
        assertTrue(s.save(listOf(own.copy(samples = curve, durationMs = 29_000))))
        assertEquals(9 to 29_000L, assertNotNull(s.loadShot("bare")).let { it.samples.size to it.durationMs.toLong() })
        kotlin.test.assertFalse(s.save(listOf(own.copy(samples = curve.drop(1), durationMs = 29_000))), "another curve: refused")
        assertEquals(9, assertNotNull(s.loadShot("bare")).samples.size)
        assertNotNull(s.editLanded("bare") { it.copy(pinned = true) }, "still edited after a refusal")
        s.closeForTest()
    }
}

/** The row [id] changed by [edit] and written, as the app's edits go; throws when the store refuses it or can't write it now. */
internal suspend fun HistoryStore.editLanded(id: String, edit: (ShotRow) -> ShotRow): ShotRow? {
    checkNotNull(update(id, edit)) { "refused" }
    check(flush()) { "not written" }
    return row(id)
}
