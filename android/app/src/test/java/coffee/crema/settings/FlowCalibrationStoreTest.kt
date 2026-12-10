package coffee.crema.settings

import coffee.crema.core.SawModelLoad
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.JsonPrimitive
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertIs

/** The flow-calibration ledger's store (#673): save and seed, a restored blob, the quarantine. */
class FlowCalibrationStoreTest {
    @get:Rule val tmp = TemporaryFolder()

    private fun store() = FlowCalibrationStore(tmp.root)
    private fun stored() = File(tmp.root, FlowCalibrationStore.FILE_NAME)
    private fun quarantined() = File(tmp.root, FlowCalibrationStore.QUARANTINE_FILE_NAME)

    private val ledger = """{"machines":{"1790":{"rows":[{"shotId":"a"},{"shotId":"b"}],"nextSeq":2,"checks":{}}}}"""

    @Test
    fun failedQuarantineProtectsTheOnlyCopyFromLaterSaves() = runTest {
        val store = store()
        // Syntactically valid JSON rejected by the core, not the file loader.
        val bad = """{"unreadable":true}"""
        stored().writeText(bad)
        // A directory in place of the quarantine temp file prevents copying.
        val obstacle = File(tmp.root, quarantined().name + ".tmp")
        obstacle.mkdir()
        File(obstacle, "occupied").writeText("x")
        val answer = """{"type":"Corrupt","content":{"raw":${JsonPrimitive(bad)},"error":"invalid shape"}}"""
        assertIs<SawModelLoad.Corrupt>(store.seed({ assertEquals(bad, it); answer }, {}))
        obstacle.deleteRecursively()

        assertFalse(store.save("{}"))
        assertFalse(store.save("{}"))
        assertEquals(
            FlowCalibrationStore.RestoreResult.Failed,
            store.restore(
                ledger, merge = false,
                loadIntoCore = { error("a refused restore must not replace the seed") },
                mergeIntoCore = { error("not merging") },
                readCore = { error("must not read the core") },
                log = {},
            ),
        )
        assertEquals(bad, stored().readText())
        assertFalse(quarantined().exists())
    }

    @Test
    fun savedLedgerSeedsTheCoreAtStartup() = runTest {
        store().save(ledger)
        val seen = mutableListOf<String?>()
        assertIs<SawModelLoad.Loaded>(store().seed({ seen += it; """{"type":"Loaded"}""" }, {}))
        assertEquals(listOf<String?>(ledger), seen)
    }

    @Test
    fun aRestoredBlobSeedsTheCoreInsteadOfTheStoredOne() = runTest {
        store().save("""{"machines":{}}""")
        val seen = mutableListOf<String?>()
        store().seed({ seen += it; """{"type":"Loaded"}""" }, {}, blob = ledger)
        assertEquals(listOf<String?>(ledger), seen)
    }

    @Test
    fun corruptBlobIsQuarantinedThenTheStoreIsCleared() = runTest {
        val bad = """{"machines":{"1790":"""
        stored().writeText(bad)
        val answer = """{"type":"Corrupt","content":{"raw":${JsonPrimitive(bad)},"error":"EOF"}}"""
        val store = store()
        assertIs<SawModelLoad.Corrupt>(store.seed({ answer }, {}, blob = bad))
        assertEquals(bad, quarantined().readText())
        assertFalse(stored().exists())
        assertEquals(true, store.save(ledger))
        assertEquals(ledger, stored().readText())
        assertEquals(bad, quarantined().readText())
    }

    @Test
    fun aDeclinedMergeKeepsTheStoredLedgerWithoutReadingTheUnloadedCore() = runTest {
        val store = store()
        store.save(ledger)
        val backup = """{"machines":{}}"""
        assertEquals(
            FlowCalibrationStore.RestoreResult.Kept,
            store.restore(
                backup, merge = true,
                loadIntoCore = { error("a merge must not replace the seed") },
                mergeIntoCore = { assertEquals(backup, it); false },
                readCore = { error("a declined merge must not read the core") },
                log = {},
            ),
        )
        assertEquals(ledger, stored().readText())
    }

    @Test
    fun aSuccessfulMergeSavesTheMergedLedger() = runTest {
        val store = store()
        store.save(ledger)
        val backup = """{"machines":{"1790":{"rows":[{"shotId":"c"}],"nextSeq":1,"checks":{}}}}"""
        val merged = """{"machines":{"1790":{"rows":[{"shotId":"a"},{"shotId":"b"},{"shotId":"c"}],"nextSeq":3,"checks":{}}}}"""
        assertEquals(
            FlowCalibrationStore.RestoreResult.Applied,
            store.restore(
                backup, merge = true,
                loadIntoCore = { error("a merge must not replace the seed") },
                mergeIntoCore = { assertEquals(backup, it); true },
                readCore = { merged },
                log = {},
            ),
        )
        assertEquals(merged, stored().readText())
    }

    @Test
    fun aFailedSaveReportsFailedRatherThanAppliedOrKept() = runTest {
        val notDir = tmp.newFile("not-a-directory")
        val store = FlowCalibrationStore(notDir)
        assertEquals(
            FlowCalibrationStore.RestoreResult.Failed,
            store.restore(
                ledger, merge = true,
                loadIntoCore = { error("a merge must not replace the seed") },
                mergeIntoCore = { true },
                readCore = { ledger },
                log = {},
            ),
        )
    }

    @Test
    fun rowCountSumsEveryMachine() {
        assertEquals(2, FlowCalibrationStore.rowCount(ledger))
        assertEquals(0, FlowCalibrationStore.rowCount("""{"machines":{}}"""))
        assertEquals(0, FlowCalibrationStore.rowCount("not json"))
        assertEquals(0, FlowCalibrationStore.rowCount(null))
    }
}
