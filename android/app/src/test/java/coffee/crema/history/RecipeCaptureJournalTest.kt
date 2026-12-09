package coffee.crema.history

import android.app.Application
import androidx.test.core.app.ApplicationProvider
import coffee.crema.beans.BeanLibrary
import coffee.crema.beans.LibraryStore
import coffee.crema.core.Bean
import coffee.crema.core.CremaBridge
import coffee.crema.core.HistoryRecovery
import coffee.crema.core.HistoryRole
import coffee.crema.core.NotificationSource
import coffee.crema.persist.SafeFile
import coffee.crema.ui.coreJson
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.put
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File
import java.io.IOException
import kotlin.test.assertEquals
import kotlin.test.assertFails
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class RecipeCaptureJournalTest {
    private val app = ApplicationProvider.getApplicationContext<Application>()
    private val libraryFile = File(app.filesDir, LibraryStore.FILE_NAME)
    private val journalFile = File(app.filesDir, RecipeCaptureJournal.FILE_NAME)
    private val lib = LibraryStore(app, coreJson)
    private val initial = BeanLibrary(beans = listOf(Bean(
        id = "bean:example", name = "Example bag", bagSize = 40f, remaining = 40f,
        metadata = kotlinx.serialization.json.JsonNull, createdAt = 1, updatedAt = 1,
    )))

    private fun obj(raw: String) = Json.parseToJsonElement(raw).jsonObject

    private suspend fun seed(library: BeanLibrary = initial) {
        lib.load()
        lib.openSaves()
        assertTrue(lib.save(library))
    }

    private suspend fun <T> cut(db: HistoryDbBridge, block: (RecipeCaptureCut) -> T): T =
        lib.withRecipeCut { library, journal -> block(RecipeCaptureCut(db, journal, library)) }

    @Test
    fun `reopen committed abort after failed library save and after saved marker`() = reopenAbort(withBag = true)

    @Test
    fun `no-bag abort still durably saves marker before acknowledging ground`() = reopenAbort(withBag = false)

    private fun reopenAbort(withBag: Boolean) = runBlocking<Unit> {
        val originalLibrary = if (withBag) initial else BeanLibrary()
        val before = if (withBag) 40f else null
        val after = if (withBag) 22f else null
        seed(originalLibrary)
        val path = File(app.filesDir, "recipe-authority.db")
        val options = HistoryDbBridge.options(HistoryRole.AUTHORITY)
        var db = HistoryDbBridge.createRecovery(path, options, HistoryRecovery(emptyList(), "{}"))
        val core = CremaBridge()
        try {
            core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(2, 0), 0uL)
            core.setWallClock(0uL, 100_000uL)
            if (withBag) core.setShotSelections("""{"bean":{"beanId":"bean:example","name":"Example bag"}}""")
            lib.withRecipeCut { library, journal ->
                val c = RecipeCaptureCut(db, journal, library)
                assertNull(c.recover())
                val arm = core.recipeArmLocalJson("""{"facts":${c.facts(18f)},"at":{"monoMs":0,"wallMs":100000},
                    "recipe":{"v":1,"id":"recipe:example","name":"Example drink","steps":[
                    {"id":"s_shot0000","kind":"shot","profile":{"type":"profile","id":"profile:example","name":"Example"},"doseG":18,"yieldTarget":{"mode":"grams","value":36}},
                    {"id":"s_shot0001","kind":"shot","profile":{"type":"profile","id":"profile:example","name":"Example"},"doseG":18,"yieldTarget":{"mode":"grams","value":36}}],"createdAt":1,"updatedAt":1},"arm":{},"validation":{}}""")
                val prepared = journal.prepare(obj(arm), 100_000)
                SafeFile.beforeRename = { if (it.name == "${journalFile.name}.tmp") throw IOException("test journal write failure") }
                try {
                    assertFails { journal.persist(prepared) }
                    assertNull(journal.read())
                } finally {
                    SafeFile.beforeRename = {}
                }
                assertEquals(prepared.raw, journal.persist(prepared).raw)
            }
            val armEnvelope = journalFile.readText()
            db.closeAll()
            db = HistoryDbBridge.open(path, options)
            cut(db) { c ->
                val receipt = assertNotNull(c.recover())
                assertEquals(armEnvelope, receipt.item.raw)
                assertNull(receipt.abortProof)
            }
            assertFalse(journalFile.exists())
            core.setCupDoseReading(18f, 1uL, 100_001uL)
            core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(4, 5), 1_000uL)
            core.onNotification(NotificationSource.DE1_SHOT_SAMPLE,
                byteArrayOf(0x12, 0x34, 0x90.toByte(), 0, 0x28, 0, 0x5c, 0x80.toByte(), 0, 0x58, 0, 0x5a, 0, 0x5d, 0, 0x60, 0x40, 0x03, 0x96.toByte()), 1_250uL)
            core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(2, 0), 2_000uL)
            assertEquals("shot", core.recipePendingKind())
            val handle = assertNotNull(core.recipeTakeShotJson("""{"completedAt":102000}"""))
            try {
                // Capture is history-committed, but failure before the library rename leaves
                // exactly the original journal and the old bag balance on disk.
                SafeFile.beforeRename = { if (it.name == "${LibraryStore.FILE_NAME}.tmp") throw IOException("test write failure") }
                try {
                    assertFails {
                        cut(db) { c ->
                            c.commit(c.prepare(obj(handle.prepareCaptureJson(c.facts(18f).toString())), 102_000))
                        }
                    }
                } finally {
                    SafeFile.beforeRename = {}
                }
                val original = journalFile.readText()
                assertEquals(before, lib.load().beans.singleOrNull()?.remaining)
                assertFalse(lib.save(originalLibrary), "pending capture fences an ordinary snapshot")
                db.closeAll()
                db = HistoryDbBridge.open(path, options)

                // Emulate process death just after the atomic library save, before the
                // native ground ack/journal retirement. Use the native plan, not a mock debit.
                lib.withRecipeCut { library, journal ->
                    val item = assertNotNull(journal.read())
                    assertEquals(original, item.raw)
                    assertEquals("committed", obj(db.now { it.recipeCaptureDelivery(item.raw) })["state"].toString().trim('"'))
                    val input = buildJsonObject {
                        put("item", item.envelope)
                        put("marker", kotlinx.serialization.json.JsonNull)
                        put("bags", library.bags())
                    }
                    library.apply(obj(db.now { it.recipeCaptureEffects(input.toString()) }), 102_000)
                    assertNotNull(library.marker)
                }
                assertEquals(original, journalFile.readText())
                db.closeAll()
                db = HistoryDbBridge.open(path, options)
                val proof = cut(db) { c -> assertNotNull(c.recover()?.abortProof) }
                assertFalse(journalFile.exists())
                assertEquals(after, lib.load().beans.singleOrNull()?.remaining, "one ground debit across both reopens")
                assertFalse(lib.save(originalLibrary), "pre-marker snapshot must not overwrite the saved marker or bag weights")
                assertEquals(proof, obj(libraryFile.readText())["recipeCaptureMarker"])
                assertFalse(coreJson.encodeToString(BeanLibrary.serializer(), lib.load()).contains("recipeCaptureMarker"))

                // The original handle, with acknowledged proof, can be kept without a second debit.
                val kept = cut(db) { c ->
                    val result = obj(core.recipeKeepDiscardJson(handle,
                        """{"facts":${c.facts(18f)},"proof":$proof,"at":{"monoMs":2100,"wallMs":102100}}"""))
                    c.commit(c.prepare(result.getValue("capture").jsonObject, 102_100))
                }
                assertEquals(after, lib.load().beans.singleOrNull()?.remaining)
                assertFalse(journalFile.exists())

                // The same capture with a different RPC identity is blocked, not
                // interpreted as an acknowledged receipt or replaced with a new input.
                assertFails { cut(db) { c -> c.commit(c.prepare(kept.item.capture, 102_101)) } }
                val blocked = journalFile.readText()
                assertFails { cut(db) { c -> c.recover() } }
                assertFails { cut(db) { c -> c.facts() } }
                assertEquals(blocked, journalFile.readText())
                assertEquals(after, lib.load().beans.singleOrNull()?.remaining)
            } finally {
                handle.close()
            }
        } finally {
            SafeFile.beforeRename = {}
            db.closeAll()
            core.close()
        }
    }

    @Test
    fun `corrupt primary journal and missing primary library never fall back or get replaced`() = runBlocking<Unit> {
        seed()
        assertTrue(lib.save(initial.copy(beans = initial.beans.map { it.copy(remaining = 20f) })))
        val journal = RecipeCaptureJournal(journalFile)
        journalFile.writeText("not-json")
        File(journalFile.parentFile, "${journalFile.name}.tmp").writeText("{}")
        assertFails { journal.read() }
        assertFalse(lib.save(initial))
        assertEquals("not-json", journalFile.readText())
        libraryFile.writeText("corrupt primary")
        assertFails { lib.withRecipeCut { _, _ -> error("must not enter") } }
        assertFails { lib.load() }
        assertEquals("corrupt primary", libraryFile.readText())
        assertTrue(SafeFile.backupOf(libraryFile).exists())
        assertTrue(libraryFile.delete())
        assertFails { lib.withRecipeCut { _, _ -> error("must not enter") } }
        assertTrue(SafeFile.backupOf(libraryFile).exists())
        assertEquals("not-json", journalFile.readText())
    }
}
