package coffee.crema.settings

import coffee.crema.core.SawModelLoad
import coffee.crema.persist.SafeFile
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.joinAll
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
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** The SAW-model seed: absent vs valid vs corrupt, and the quarantine write. */
class SawModelStoreTest {
    @get:Rule val tmp = TemporaryFolder()

    private fun store() = SawModelStore(tmp.root)
    private fun stored() = File(tmp.root, SawModelStore.FILE_NAME)
    private fun quarantined() = File(tmp.root, SawModelStore.QUARANTINE_FILE_NAME)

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

        store.save("{}")
        store.save("{}")
        assertEquals(bad, stored().readText())
        assertFalse(quarantined().exists())
    }

    @Test
    fun absentHandsTheCoreNullAndWritesNothing() = runTest {
        val seen = mutableListOf<String?>()
        val logs = mutableListOf<String>()
        val outcome = store().seed({ seen += it; """{"type":"Absent"}""" }, { logs += it })
        assertIs<SawModelLoad.Absent>(outcome)
        assertEquals(listOf<String?>(null), seen)
        assertFalse(quarantined().exists())
        assertTrue(logs.isEmpty())
    }

    @Test
    fun validBlobLoadsAndStaysPut() = runTest {
        stored().writeText("""{"pairHistory":{}}""")
        val seen = mutableListOf<String?>()
        val outcome = store().seed({ seen += it; """{"type":"Loaded"}""" }, {})
        assertIs<SawModelLoad.Loaded>(outcome)
        assertEquals(listOf<String?>("""{"pairHistory":{}}"""), seen)
        assertTrue(stored().exists())
        assertFalse(quarantined().exists())
    }

    @Test
    fun corruptBlobIsQuarantinedVerbatimThenTheStoreIsCleared() = runTest {
        val bad = """{"pairHistory":{"p::s":[{"drip":1.35,"""
        stored().writeText(bad)
        val logs = mutableListOf<String>()
        // Shaped like the real bridge's JSON for SawModelLoad::Corrupt.
        val coreAnswer =
            """{"type":"Corrupt","content":{"raw":${JsonPrimitive(bad)},"error":"EOF while parsing"}}"""

        val store = store()
        val outcome = store.seed({ coreAnswer }, { logs += it })

        assertIs<SawModelLoad.Corrupt>(outcome)
        assertEquals(bad, quarantined().readText())
        assertFalse(stored().exists())
        assertEquals(1, logs.size)
        assertTrue("quarantined" in logs.single())
        // The next launch starts from Absent, not the same corruption again.
        assertNull(store.load())
        store.save("""{"pairHistory":{}}""")
        assertEquals("""{"pairHistory":{}}""", stored().readText())
        assertEquals(bad, quarantined().readText())
    }

    @Test
    fun aSaveCaughtBetweenItsRenamesStillReads() = runTest {
        File(tmp.root, SawModelStore.FILE_NAME + ".tmp").writeText("{\"newest\":1}")
        assertEquals("{\"newest\":1}", store().load())
    }

    @Test
    fun aPartialSaveFallsThroughToTheBackup() = runTest {
        File(tmp.root, SawModelStore.FILE_NAME + ".tmp").writeText("{\"half")
        File(tmp.root, SawModelStore.FILE_NAME + ".bak").writeText("{\"whole\":1}")
        assertEquals("{\"whole\":1}", store().load())
    }

    @Test
    fun aZeroFilledBlobIsKeptAsideBeforeAFreshModelIsSaved() = runTest {
        // #576: a kill left the file zero-filled. It isn't JSON, so the core
        // never sees it, and the fresh model's first save must not replace it.
        val zeros = ByteArray(4096)
        stored().writeBytes(zeros)
        val seen = mutableListOf<String?>()
        val store = store()
        store.seed({ seen += it; """{"type":"Absent"}""" }, {})
        assertEquals(listOf<String?>(null), seen)
        val kept = tmp.root.listFiles { f -> f.name.startsWith(SawModelStore.FILE_NAME + ".corrupt-") }!!.single()
        assertTrue(zeros.contentEquals(kept.readBytes()))

        store.save("""{"pairHistory":{}}""")
        assertEquals("""{"pairHistory":{}}""", stored().readText())
        assertTrue(zeros.contentEquals(kept.readBytes()))
    }

    @Test
    fun newestCaptureWins() = runTest {
        quarantined().writeText("older")
        val answer = """{"type":"Corrupt","content":{"raw":"{newer","error":"x"}}"""
        store().seed({ answer }, {})
        assertEquals("{newer", quarantined().readText())
    }

    @Test
    fun unreadableBridgeAnswerDecodesAsAbsent() {
        assertIs<SawModelLoad.Absent>(SawModelStore.decode("not json"))
    }

    @Test
    fun aSaveBeforeTheSeedIsRefused() = runTest {
        val model = """{"pairHistory":{"p::s":[]}}"""
        stored().writeText(model)
        SafeFile.backupOf(stored()).writeText(model)
        val store = store()
        store.save("{}")
        store.save("{}")
        assertEquals(model, stored().readText())
        assertEquals(model, SafeFile.backupOf(stored()).readText())
        store.seed({ """{"type":"Loaded"}""" }, {})
        store.save("{}")
        assertEquals("{}", stored().readText())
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
        val saves = List(2) { launch(Dispatchers.Default) { store.save("{}") } }
        delay(200)
        release.countDown()
        seeding.join()
        saves.joinAll()
        obstacle.deleteRecursively()
        assertEquals(bad, stored().readText())
        assertEquals(bad, SafeFile.backupOf(stored()).readText())
    }
}
