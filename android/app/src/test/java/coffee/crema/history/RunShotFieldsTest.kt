package coffee.crema.history

import coffee.crema.ui.coreJson
import coffee.crema.visualizer.storedShotFromBackupJson
import coffee.crema.visualizer.wireShotJson
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonObject
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * #941: a core-written row's run link (`run`, a `RunRef`) and run-only mark
 * (`runOnly`) survive Android's restore, its `row_json`, the light row and a
 * backup, kept whole (a newer build's fields too); a row without them reads
 * and writes none; and a damaged link never makes the row unreadable.
 */
class RunShotFieldsTest {
    private val run = """{"runId":"run:1","stepId":"s_shot0001","stepNo":1,"stepCount":2,"fromTheFuture":{"x":1}}"""
    private val line = """{"formatVersion":3,"id":"shot:r1","completedAt":1700000000000,"metadata":{},"record":{"duration":30000,"samples":[]},"run":$run}"""
    private val onlyLine = """{"formatVersion":3,"id":"shot:r2","completedAt":1700000000000,"metadata":{"rating":4,"notes":"Hot chocolate"},"record":{"duration":0,"samples":[]},"run":{"runId":"run:2","stepId":"s_milk0001","stepNo":1,"stepCount":1},"runOnly":true}"""
    private val tables = HistoryTables(coreJson)

    private fun parse(s: String) = coreJson.parseToJsonElement(s).jsonObject

    /** Through `row_json` and back, as the history store keeps a row. */
    private fun throughRow(shot: StoredShot): StoredShot {
        val summary = summaryOf(shot, coreJson)
        return tables.decodeRow(tables.rowJson(shot, summary)).shot
    }

    @Test
    fun `a core row's run link and run-only mark survive every copy`() {
        val shot = storedShotFromBackupJson(parse(line), coreJson)!!
        assertEquals(parse(run), shot.run, "kept whole, unknown fields included")
        assertFalse(shot.runOnly)
        val only = storedShotFromBackupJson(parse(onlyLine), coreJson)!!
        assertTrue(only.runOnly)
        for (s in listOf(shot, only)) {
            assertEquals(s, throughRow(s))
            assertEquals(s.run, s.toRow(summaryOf(s, coreJson)).light().run)
            assertEquals(s.runOnly, s.toRow(summaryOf(s, coreJson)).light().runOnly)
            val out = wireShotJson(s, forBackup = true)
            assertEquals(parse(if (s === shot) line else onlyLine)["run"], out["run"])
            assertEquals(if (s.runOnly) JsonPrimitive(true) else null, out["runOnly"])
        }
        val row = parse(tables.rowJson(shot, summaryOf(shot, coreJson)))
        assertEquals(parse(run), row["run"], "row_json keeps the core's key")
        assertNull(row["runOnly"], "omitted when false")
        // Not part of an upload.
        assertNull(wireShotJson(shot)["run"])
    }

    @Test
    fun `a row without them reads and writes none`() {
        val shot = storedShotFromBackupJson(parse("""{"id":"shot:1","completedAt":1,"durationMs":1}"""), coreJson)!!
        assertNull(shot.run)
        assertFalse(shot.runOnly)
        val out: JsonObject = wireShotJson(shot, forBackup = true)
        assertNull(out["run"])
        assertNull(out["runOnly"])
        val row = parse(tables.rowJson(shot, summaryOf(shot, coreJson)))
        assertNull(row["run"])
        assertNull(row["runOnly"])
        assertNull(storedShotFromBackupJson(parse("""{"id":"shot:1","completedAt":1,"run":null}"""), coreJson)!!.run)
    }

    @Test
    fun `a damaged run link keeps the row readable and is kept as it was`() {
        for (bad in listOf("5", "\"run:1\"", """{"stepNo":"x"}""", "[]")) {
            val shot = storedShotFromBackupJson(parse(line.replace(run, bad)), coreJson)!!
            assertEquals(coreJson.parseToJsonElement(bad), shot.run, bad)
            assertEquals(shot, throughRow(shot), bad)
        }
    }
}
