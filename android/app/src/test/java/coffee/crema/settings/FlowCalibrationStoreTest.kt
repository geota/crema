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
        assertIs<SawModelLoad.Corrupt>(store().seed({ answer }, {}, blob = bad))
        assertEquals(bad, quarantined().readText())
        assertFalse(stored().exists())
    }

    @Test
    fun rowCountSumsEveryMachine() {
        assertEquals(2, FlowCalibrationStore.rowCount(ledger))
        assertEquals(0, FlowCalibrationStore.rowCount("""{"machines":{}}"""))
        assertEquals(0, FlowCalibrationStore.rowCount("not json"))
        assertEquals(0, FlowCalibrationStore.rowCount(null))
    }
}
