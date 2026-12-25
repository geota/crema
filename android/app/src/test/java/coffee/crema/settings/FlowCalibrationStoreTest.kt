package coffee.crema.settings

import coffee.crema.core.SawModelLoad
import coffee.crema.persist.SafeFile
import coffee.crema.persist.StoreHealth
import coffee.crema.persist.Stores
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.JsonPrimitive
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertIs
import kotlin.test.assertTrue

/** The flow-calibration ledger's store (#673): save and seed, a restored blob, the quarantine. */
class FlowCalibrationStoreTest {
    @get:Rule val tmp = TemporaryFolder()

    private fun store() = FlowCalibrationStore(tmp.root)
    private fun stored() = File(tmp.root, FlowCalibrationStore.FILE_NAME)
    private fun quarantined() = File(tmp.root, FlowCalibrationStore.QUARANTINE_FILE_NAME)

    /** A store whose startup seed found nothing, as on a fresh install. */
    private suspend fun seeded() = store().also { it.seed({ ABSENT }, {}) }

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

    /** A restore's plan is told the ledger's health (#1273), as on web: one the seed kept aside stays damaged for the session. */
    @Test
    fun theSeedRecordsTheLedgersHealth() = runTest {
        val store = store()
        store.seed({ ABSENT }, {})
        assertEquals(StoreHealth.ABSENT, Stores.health(stored()))
        stored().writeText(ledger)
        store.seed({ """{"type":"Loaded"}""" }, {})
        assertEquals(StoreHealth.OK, Stores.health(stored()))
        val bad = """{"unreadable":true}"""
        stored().writeText(bad)
        store.seed({ """{"type":"Corrupt","content":{"raw":${JsonPrimitive(bad)},"error":"invalid shape"}}""" }, {})
        assertEquals(StoreHealth.DAMAGED, Stores.health(stored()))
        store.seed({ ABSENT }, {})
        assertEquals(StoreHealth.DAMAGED, Stores.health(stored()), "for the session")
    }

    @Test
    fun savedLedgerSeedsTheCoreAtStartup() = runTest {
        stored().writeText(ledger)
        val seen = mutableListOf<String?>()
        assertIs<SawModelLoad.Loaded>(store().seed({ seen += it; """{"type":"Loaded"}""" }, {}))
        assertEquals(listOf<String?>(ledger), seen)
    }

    @Test
    fun aRestoredBlobSeedsTheCoreInsteadOfTheStoredOne() = runTest {
        stored().writeText("""{"machines":{}}""")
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
        stored().writeText(ledger)
        val store = seeded()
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
        stored().writeText(ledger)
        val store = seeded()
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
        val store = FlowCalibrationStore(notDir).also { it.seed({ ABSENT }, {}) }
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

    @Test
    fun aSaveBeforeTheSeedIsRefused() = runTest {
        stored().writeText(ledger)
        SafeFile.backupOf(stored()).writeText(ledger)
        val store = store()
        assertFalse(store.save("{}"))
        assertEquals(
            FlowCalibrationStore.RestoreResult.Failed,
            store.restore(
                "{}", merge = true,
                loadIntoCore = { error("not replacing") },
                mergeIntoCore = { error("an unseeded store must not merge") },
                readCore = { error("must not read the core") },
                log = {},
            ),
        )
        assertEquals(ledger, stored().readText())
        assertEquals(ledger, SafeFile.backupOf(stored()).readText())
        store.seed({ """{"type":"Loaded"}""" }, {})
        assertTrue(store.save("{}"))
    }

    @Test
    fun savesQueuedDuringTheStartupSeedWaitForItsQuarantine() = savesQueuedDuringASeed(reseed = false)

    @Test
    fun savesQueuedDuringALaterSeedWaitForItsQuarantine() = savesQueuedDuringASeed(reseed = true)

    // The review-1011 race: saves issued while the core decodes the stored
    // blob must not run before the quarantine decision, or two of them
    // replace both the corrupt original and its .bak. [reseed]: the store
    // was already seeded once, so only the save order holds them back.
    private fun savesQueuedDuringASeed(reseed: Boolean) = runBlocking {
        val store = store()
        if (reseed) store.seed({ """{"type":"Absent"}""" }, {})
        val bad = """{"unreadable":true}"""
        stored().writeText(bad)
        SafeFile.backupOf(stored()).writeText(bad)
        val obstacle = File(tmp.root, quarantined().name + ".tmp")
        obstacle.mkdir()
        File(obstacle, "occupied").writeText("x")
        val answer = """{"type":"Corrupt","content":{"raw":${JsonPrimitive(bad)},"error":"invalid shape"}}"""
        val decoding = CountDownLatch(1)
        val release = CountDownLatch(1)
        val seeding = launch(Dispatchers.Default) {
            store.seed({ decoding.countDown(); release.await(); answer }, {})
        }
        assertTrue(decoding.await(5, TimeUnit.SECONDS))
        val saves = List(2) { async(Dispatchers.Default) { store.save("{}") } }
        delay(200)
        release.countDown()
        seeding.join()
        assertEquals(listOf(false, false), saves.awaitAll())
        obstacle.deleteRecursively()
        assertEquals(bad, stored().readText())
        assertEquals(bad, SafeFile.backupOf(stored()).readText())
    }

    private companion object {
        const val ABSENT = """{"type":"Absent"}"""
    }
}
