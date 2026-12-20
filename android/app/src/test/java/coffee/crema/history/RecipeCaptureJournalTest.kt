package coffee.crema.history

import android.app.Application
import androidx.test.core.app.ApplicationProvider
import coffee.crema.beans.BeanLibrary
import coffee.crema.beans.LibraryStore
import coffee.crema.core.Bean
import coffee.crema.core.CremaBridge
import coffee.crema.core.HistoryApplied
import coffee.crema.core.HistoryRecovery
import coffee.crema.core.HistoryRole
import coffee.crema.core.HistoryRowIn
import coffee.crema.core.HistoryWrite
import coffee.crema.core.NotificationSource
import coffee.crema.core.ShotCaptureContext
import coffee.crema.persist.SafeFile
import coffee.crema.ui.coreJson
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.float
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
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
                    assertFalse(journalFile.exists(), "the primary rename failed")
                } finally {
                    SafeFile.beforeRename = {}
                }
                // The synced staged copy survives the failed rename, and is
                // promoted as the very item, never a different one.
                assertEquals(prepared.raw, journal.read()?.raw)
                assertTrue(journalFile.exists())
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
            val handle = assertNotNull(core.recipeTakeShotJson(assertNotNull(core.recipePendingCapture()), """{"completedAt":102000}"""))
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

    /** #1187: an older version's refusal left the item's sequence consumed.
     * The next start sends the item again, once the store proves it never landed. */
    @Test
    fun `a capture refused before is sent again at the next start`() = runBlocking<Unit> {
        seed()
        val path = File(app.filesDir, "recipe-refused.db")
        val db = HistoryDbBridge.createRecovery(path, HistoryDbBridge.options(HistoryRole.AUTHORITY), HistoryRecovery(emptyList(), "{}"))
        val core = CremaBridge()
        try {
            core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(2, 0), 0uL)
            core.setWallClock(0uL, 100_000uL)
            val item = lib.withRecipeCut { library, journal ->
                val arm = core.recipeArmLocalJson("""{"facts":${RecipeCaptureCut(db, journal, library).facts(18f)},"at":{"monoMs":0,"wallMs":100000},
                    "recipe":{"v":1,"id":"recipe:example","name":"Example drink","steps":[
                    {"id":"s_shot0000","kind":"shot","profile":{"type":"profile","id":"profile:example","name":"Example"},"doseG":18,"yieldTarget":{"mode":"grams","value":36}}],"createdAt":1,"updatedAt":1},"arm":{},"validation":{}}""")
                journal.persist(journal.prepare(obj(arm), 100_000))
            }
            // The older version's refusal: rolled back, the sequence consumed.
            val envelope = item.envelope
            val refused = db.now { it.apply(envelope.getValue("tab").jsonPrimitive.content, 1uL, 100_000L, HistoryWrite.Upsert(listOf(HistoryRowIn("[]", null, false)))) }
            assertTrue(refused is HistoryApplied.Refused)
            assertEquals("blocked", obj(db.now { it.recipeCaptureDelivery(item.raw) }).getValue("state").jsonPrimitive.content)
            cut(db) { c -> assertEquals(item.raw, assertNotNull(c.recover()).item.raw) }
            assertFalse(journalFile.exists())
            assertEquals("committed", obj(db.now { it.recipeCaptureDelivery(item.raw) }).getValue("state").jsonPrimitive.content)
        } finally {
            db.closeAll()
            core.close()
        }
    }

    /** Arm a two-shot run on [core] and complete its first shot. */
    private suspend fun armAndPull(db: HistoryDbBridge, core: CremaBridge) {
        core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(2, 0), 0uL)
        core.setWallClock(0uL, 100_000uL)
        core.setShotSelections("""{"bean":{"beanId":"bean:example","name":"Example bag"}}""")
        cut(db) { c ->
            val arm = core.recipeArmLocalJson("""{"facts":${c.facts(18f)},"at":{"monoMs":0,"wallMs":100000},
                "recipe":{"v":1,"id":"recipe:example","name":"Example drink","steps":[
                {"id":"s_shot0000","kind":"shot","profile":{"type":"profile","id":"profile:example","name":"Example"},"doseG":18,"yieldTarget":{"mode":"grams","value":36}},
                {"id":"s_shot0001","kind":"shot","profile":{"type":"profile","id":"profile:example","name":"Example"},"doseG":18,"yieldTarget":{"mode":"grams","value":36}}],"createdAt":1,"updatedAt":1},"arm":{},"validation":{}}""")
            c.commit(c.prepare(obj(arm), 100_000))
        }
        core.setCupDoseReading(18f, 1uL, 100_001uL)
        core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(4, 5), 1_000uL)
        core.onNotification(NotificationSource.DE1_SHOT_SAMPLE,
            byteArrayOf(0x12, 0x34, 0x90.toByte(), 0, 0x28, 0, 0x5c, 0x80.toByte(), 0, 0x58, 0, 0x5a, 0, 0x5d, 0, 0x60, 0x40, 0x03, 0x96.toByte()), 1_250uL)
        core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(2, 0), 2_000uL)
    }

    private fun physical(@Suppress("UNUSED_PARAMETER") capture: UInt) = RecipePhysicalContext(ShotCaptureContext(completedAt = 102_000), 18f)

    /** #1047 R4: an unowned shot and its checkpoint are stored in one
     * write. A kill before the pair lands leaves neither; once it lands both
     * are there, in order, and delivering the shot keeps its checkpoint. */
    @Test
    fun `an unowned shot and its checkpoint are stored together or not at all`() {
        val dir = File(app.filesDir, "pair-inbox")
        val inbox = RecipeCaptureInbox(dir)
        val shot = RecipeCaptureInbox.Head("""{"v":2,"id":"shot:example-a","kind":"unowned","captureId":1}""", 18f, null)
        val checkpoint = RecipeCaptureInbox.Head("""{"v":2,"id":"handoff:example-b","kind":"session"}""", null, null)
        try {
            // Killed after both files were written, before the pair was renamed into place.
            SafeFile.beforeRename = { if (it.parentFile == dir) throw IOException("killed") }
            assertFails { inbox.appendAll(listOf(shot, checkpoint)) }
            SafeFile.beforeRename = {}
            assertTrue(inbox.entries().isEmpty(), "neither")
            assertFalse(RecipeCaptureInbox.pending(dir), "a staged pair is not a backlog")
            val reopened = RecipeCaptureInbox(dir)
            reopened.appendAll(listOf(shot, checkpoint))
            assertEquals(listOf("shot:example-a" to "unowned", "handoff:example-b" to "session"),
                reopened.entries().map { it.id to it.kind })
            assertTrue(dir.listFiles()!!.none { it.name.endsWith(".tmp") }, "the staged copy was the one renamed")
            // Stored again (a lost acknowledgement): nothing new.
            reopened.appendAll(listOf(shot, checkpoint))
            assertEquals(2, reopened.size())
            reopened.remove("shot:example-a")
            assertEquals(listOf("handoff:example-b"), reopened.entries().map { it.id })
            assertTrue(RecipeCaptureInbox.pending(dir))
            reopened.remove("handoff:example-b")
            assertFalse(RecipeCaptureInbox.pending(dir))
            assertTrue(dir.listFiles()!!.isEmpty())
            // A pair past capacity stores neither.
            reopened.capacity = 1
            assertFails { reopened.appendAll(listOf(shot, checkpoint)) }
            assertTrue(reopened.entries().isEmpty())
        } finally {
            SafeFile.beforeRename = {}
            dir.deleteRecursively()
        }
    }

    /** #1040 review 6: an entry stored before its acknowledgement failed is
     * keyed by the head's native id, so intake stores it once, and delivery
     * waits until the core has let the head go: never two deliveries. */
    @Test
    fun `an entry whose acknowledgement failed is stored once and delivered once`() = runBlocking<Unit> {
        seed()
        val db = HistoryDbBridge.createRecovery(File(app.filesDir, "ack.db"),
            HistoryDbBridge.options(HistoryRole.AUTHORITY), HistoryRecovery(emptyList(), "{}"))
        val core = CremaBridge()
        val inbox = RecipeCaptureInbox(File(app.filesDir, "ack-inbox"))
        val fifo = RecipeCaptureFifo(core, coreJson, inbox)
        try {
            armAndPull(db, core)
            val capture = assertNotNull(core.recipePendingCapture())
            val ctx = coreJson.encodeToString(ShotCaptureContext.serializer(), physical(capture).shot)
            // Stored durably, then the acknowledgement was lost.
            val entry = assertNotNull(core.recipeHeadEntryJson(capture, ctx))
            val stored = inbox.append(entry, 18f, null)
            assertEquals(stored.id, core.recipePendingHeadId())
            assertTrue(cut(db) { c -> fifo.drain(c, c.recover { inbox.remove(it.sourceId) }, 102_000) }.isEmpty(),
                "the core still holds its head: not delivered")
            assertEquals(40f, lib.load().beans.single().remaining)
            // The next intake acknowledges it again; storing it is a no-op.
            assertEquals(1, fifo.intake(::physical) {})
            assertNull(core.recipePendingKind())
            assertEquals(listOf(stored.id), inbox.entries().map { it.id })
            assertEquals(1, cut(db) { c -> fifo.drain(c, c.recover { inbox.remove(it.sourceId) }, 102_000) }.size)
            assertEquals(22f, lib.load().beans.single().remaining)
            assertEquals(0, inbox.size())
        } finally {
            fifo.close()
            core.close()
            db.closeAll()
        }
    }

    /** #1187: an entry the core can't cut is set aside and its shot kept as
     * a plain one. */
    @Test
    fun `an inbox entry the core cannot cut keeps its shot without the recipe`() = runBlocking<Unit> {
        seed()
        val db = HistoryDbBridge.createRecovery(File(app.filesDir, "uncut.db"),
            HistoryDbBridge.options(HistoryRole.AUTHORITY), HistoryRecovery(emptyList(), "{}"))
        val core = CremaBridge()
        val inbox = RecipeCaptureInbox(File(app.filesDir, "uncut-inbox"))
        val fifo = RecipeCaptureFifo(core, coreJson, inbox)
        try {
            armAndPull(db, core)
            val entry = assertNotNull(core.recipeHeadEntryJson(assertNotNull(core.recipePendingCapture()),
                coreJson.encodeToString(ShotCaptureContext.serializer(), physical(1u).shot)))
            core.recipeAckEntryJson(entry)
            // An aborted pull that no longer says it was: no capture can be made of it.
            inbox.append(entry.replace("\"wasDiscarded\":true", "\"wasDiscarded\":false").also { assertTrue(it != entry) }, 18f, null)
            val shot = obj(entry).getValue("capture").jsonObject.getValue("shot").jsonObject
            val id = shot.getValue("id").jsonPrimitive.content
            val receipt = cut(db) { c ->
                fifo.drain(c, null, 102_000, unownedFor = { ordinary, _ -> kotlinx.serialization.json.buildJsonObject {
                    put("rowJson", kotlinx.serialization.json.JsonPrimitive(ordinary.storedShotJson))
                } })
            }.single()
            assertTrue(receipt.item.unowned)
            val row = obj(db.now { it.get(listOf(id)) }.single().rowJson)
            assertNull(row["run"])
            assertEquals("1000", row.getValue("record").jsonObject.getValue("duration").jsonPrimitive.content)
            assertEquals(1, row.getValue("record").jsonObject.getValue("samples").jsonArray.size)
            assertEquals(0, inbox.size())
            assertFalse(journalFile.exists())
            val aside = Json.parseToJsonElement(File(app.filesDir, RecipeCaptureJournal.REFUSED_NAME).readText()).jsonArray.single().jsonObject
            assertEquals(id, aside.getValue("entry").jsonObject.getValue("entry").jsonPrimitive.content.let(::obj).getValue("id").jsonPrimitive.content)
        } finally {
            fifo.close()
            core.close()
            db.closeAll()
        }
    }

    private fun plan(row: String, before: Float, after: Float) =
        """{"rowId":"$row","bag":{"beanId":"bean:example","weight":{"remaining":$before,"bagSize":40.0}},"debit":{"remaining":$after,"bagDebit":${before - after},"emptied":false}"""

    /** A real capture's envelope, closing with an espresso and a hand brew from one bag. */
    private fun RecipeCaptureCut.mixedClose(core: CremaBridge, shotBefore: Float = 40f): RecipeCaptureJournal.Item {
        fun row(id: String, took: Float, brew: String = "") = JsonObject(mapOf("pulled" to JsonPrimitive(false), "row_json" to JsonPrimitive(
            """{"formatVersion":1,"id":"$id","completedAt":100500,"bagDebit":$took,$brew"bean":{"beanId":"bean:example","name":"Example bag"},""" +
                """"run":{"runId":"run:example","stepId":"s_shot0000","stepNo":1,"stepCount":1},"record":{"duration":1000,"samples":[]}}""")))
        val arm = obj(core.recipeArmLocalJson("""{"facts":${facts(18f)},"at":{"monoMs":0,"wallMs":100000},
            "recipe":{"v":1,"id":"recipe:example","name":"Example drink","steps":[
            {"id":"s_shot0000","kind":"shot","profile":{"type":"profile","id":"profile:example","name":"Example"},"doseG":18,"yieldTarget":{"mode":"grams","value":36}}],"createdAt":1,"updatedAt":1},"arm":{},"validation":{}}"""))
        return prepare(JsonObject(arm + mapOf(
            "rows" to JsonArray(listOf(row("shot:example", 18f), row("brew:example", 12f, "\"brewMethod\":\"v60\","))),
            "component_debit" to obj(plan("shot:example", shotBefore, shotBefore - 18f) + ""","doseG":18.0}"""),
            "brew_debit" to obj(plan("brew:example", 22f, 10f) + "}"),
        )), 100_500)
    }

    private fun taken(db: HistoryDbBridge) = db.now { it.get(listOf("shot:example", "brew:example")) }.associate {
        val row = obj(it.rowJson)
        assertNull(row["run"])
        row.getValue("id").jsonPrimitive.content to row.getValue("bagDebit").jsonPrimitive.float
    }

    /** #1187: the app dies at each rename in turn while a refused close becomes plain shots. */
    @Test
    fun `a refused close keeps its espresso and its hand brew, each debited once`() = runBlocking<Unit> {
        var at = 1
        while (true) {
            seed()
            val db = HistoryDbBridge.createRecovery(File(app.filesDir, "recipe-mixed-$at.db"), HistoryDbBridge.options(HistoryRole.AUTHORITY), HistoryRecovery(emptyList(), "{}"))
            val core = CremaBridge()
            var step = 0
            try {
                cut(db) { c ->
                    val item = c.mixedClose(core)
                    RecipeCaptureCut.refuseForTest = { "Example refusal" }
                    SafeFile.beforeRename = { if (++step >= at) throw IOException("killed at $at") }
                    runCatching { c.commit(item) }
                }
                SafeFile.beforeRename = {}
                cut(db) { it.recover() }
                assertFalse(journalFile.exists())
                val never = step < at
                assertEquals(mapOf("shot:example" to 18f, "brew:example" to 12f), taken(db), "killed at $at")
                assertEquals(10f, lib.load().beans.single().remaining, "killed at $at")
                if (never) break
            } finally {
                SafeFile.beforeRename = {}
                RecipeCaptureCut.refuseForTest = { null }
                core.close()
                db.closeAll()
            }
            at++
        }
        assertTrue(at > 5, "$at: every save was a kill once")
    }

    /** #1187: a bag that changed meanwhile isn't touched, and the rows don't claim it was. */
    @Test
    fun `a refused shot whose bag has another weight is kept without a debit`() = runBlocking<Unit> {
        seed()
        val db = HistoryDbBridge.createRecovery(File(app.filesDir, "recipe-moved.db"), HistoryDbBridge.options(HistoryRole.AUTHORITY), HistoryRecovery(emptyList(), "{}"))
        val core = CremaBridge()
        val said = mutableListOf<String>()
        try {
            RecipeCaptureCut.refuseForTest = { "Example refusal" }
            lib.withRecipeCut { library, journal ->
                val c = RecipeCaptureCut(db, journal, library, onRefused = said::add)
                c.commit(c.mixedClose(core, shotBefore = 30f))
            }
            assertEquals(mapOf("shot:example" to 0f, "brew:example" to 0f), taken(db))
            assertEquals(40f, lib.load().beans.single().remaining)
            assertEquals(2, said.count { "without its bag update" in it }, "$said")
        } finally {
            RecipeCaptureCut.refuseForTest = { null }
            core.close()
            db.closeAll()
        }
    }

    /** #1187: the set-aside file keeps the shots' entries longest, and never grows without end. */
    @Test
    fun `refused entries are kept up to a limit, the session's own going first`() {
        val journal = RecipeCaptureJournal(journalFile)
        fun ids() = Json.parseToJsonElement(File(app.filesDir, RecipeCaptureJournal.REFUSED_NAME).readText()).jsonArray
            .map { it.jsonObject.getValue("id").jsonPrimitive.content }
        fun aside(id: String, stateOnly: Boolean) = journal.setAside(id, 1, "Example refusal", JsonObject(emptyMap()), stateOnly)
        aside("shot:0", false)
        repeat(RecipeCaptureJournal.REFUSED_LIMIT + 5) { aside("state:$it", true) }
        assertEquals(RecipeCaptureJournal.REFUSED_LIMIT, ids().size)
        assertEquals(listOf("shot:0", "state:6"), ids().take(2))
        repeat(RecipeCaptureJournal.REFUSED_LIMIT) { aside("shot:${it + 1}", false) }
        assertEquals((1..RecipeCaptureJournal.REFUSED_LIMIT).map { "shot:$it" }, ids())
    }

    /** #1187: a plain shot whose rename failed must not outlive the capture
     * it was to replace, or it would be delivered beside it. */
    @Test
    fun `a retired capture takes its unfinished replacement with it`() {
        val journal = RecipeCaptureJournal(journalFile)
        try {
            val item = journal.persist(journal.prepare(obj("""{"rows":[]}"""), 1, "example"))
            SafeFile.beforeRename = { throw IOException("killed") }
            assertFails { journal.replace(item, obj("""{"rowJson":null}""")) }
            SafeFile.beforeRename = {}
            assertTrue(recipeJournalStaged(journalFile).exists())
            assertEquals(item.raw, journal.read()?.raw)
            journal.retire(item)
            assertNull(journal.read())
            assertFalse(recipeJournalPending(journalFile))
        } finally {
            SafeFile.beforeRename = {}
        }
    }

    /** #1040 review 1: recovery takes the same steps as delivery. The inbox
     * entry a durable journal item was cut from goes before that item's
     * effects land, so a kill between the two can never deliver it again. */
    @Test
    fun `recovery removes the inbox entry before its item's effects land`() = runBlocking<Unit> {
        seed()
        val db = HistoryDbBridge.createRecovery(File(app.filesDir, "recover.db"),
            HistoryDbBridge.options(HistoryRole.AUTHORITY), HistoryRecovery(emptyList(), "{}"))
        val core = CremaBridge()
        val inbox = RecipeCaptureInbox(File(app.filesDir, "recover-inbox"))
        val fifo = RecipeCaptureFifo(core, coreJson, inbox)
        try {
            armAndPull(db, core)
            assertEquals(1, fifo.intake(::physical) {})
            val entryFile = assertNotNull(File(app.filesDir, "recover-inbox").listFiles()).single()
            val entryRaw = entryFile.readText()
            // The library write fails after the journal item is durable.
            SafeFile.beforeRename = { if (it.name == "${LibraryStore.FILE_NAME}.tmp") throw IOException("test library failure") }
            assertFails { cut(db) { c -> fifo.drain(c, c.recover { inbox.remove(it.sourceId) }, 102_000) } }
            SafeFile.beforeRename = {}
            assertTrue(journalFile.exists())
            // A kill before the entry's removal: it survives beside its item.
            entryFile.writeText(entryRaw)
            assertEquals(1, inbox.size())
            var seen = 0
            val receipts = cut(db) { c ->
                fifo.drain(c, c.recover { item ->
                    seen++
                    assertTrue(journalFile.exists(), "nothing of the item has landed or retired yet")
                    val bag = obj(libraryFile.readText()).getValue("beans").jsonArray.single().jsonObject
                    assertEquals(40f, bag.getValue("remaining").jsonPrimitive.content.toFloat(), "no debit yet")
                    inbox.remove(item.sourceId)
                }, 102_000)
            }
            assertEquals(1, seen)
            assertEquals(1, receipts.size, "the recovered item only")
            assertEquals(0, inbox.size())
            assertEquals(22f, lib.load().beans.single().remaining, "one debit")
        } finally {
            SafeFile.beforeRename = {}
            fifo.close()
            core.close()
            db.closeAll()
        }
    }

    @Test
    fun `FIFO retains the taken handle and exact envelope across uncertain writes`() = runBlocking<Unit> {
        seed()
        val db = HistoryDbBridge.createRecovery(File(app.filesDir, "fifo.db"),
            HistoryDbBridge.options(HistoryRole.AUTHORITY), HistoryRecovery(emptyList(), "{}"))
        val core = CremaBridge()
        val inbox = RecipeCaptureInbox(File(app.filesDir, "fifo-inbox"))
        val fifo = RecipeCaptureFifo(core, coreJson, inbox)
        try {
            armAndPull(db, core)
            var consumed = 0
            // Intake stores the head, then the core lets it go: once.
            assertEquals(1, fifo.intake({
                check(++consumed == 1) { "Physical head stored twice" }
                RecipePhysicalContext(ShotCaptureContext(completedAt = 102_000), 18f)
            }, {}))
            assertNull(core.recipePendingKind(), "stored in the inbox, then released")
            assertEquals(1, inbox.size())
            suspend fun drain() = cut(db) { c -> fifo.drain(c, c.recover { inbox.remove(it.sourceId) }, 102_000) }
            var firstRaw: String? = null
            SafeFile.beforeRename = {
                if (it.name == "${journalFile.name}.tmp") {
                    firstRaw = it.readText()
                    throw IOException("test uncertain journal write")
                }
            }
            assertFails { drain() }
            assertEquals(1, inbox.size(), "the entry stays until its journal item is durable")
            assertFalse(fifo.canKeepDiscard)
            assertFalse(journalFile.exists())
            SafeFile.beforeRename = { if (it.name == "${LibraryStore.FILE_NAME}.tmp") throw IOException("test uncertain library cut") }
            assertFails { drain() }
            assertEquals(assertNotNull(firstRaw), journalFile.readText())
            assertFalse(fifo.canKeepDiscard)
            SafeFile.beforeRename = {}
            val receipt = drain().single()
            assertEquals(firstRaw, receipt.item.raw)
            assertEquals(receipt.abortProof, fifo.discardProof())
            assertTrue(fifo.canKeepDiscard)
            assertEquals(22f, lib.load().beans.single().remaining)
            assertTrue(drain().isEmpty())
            assertEquals(0, inbox.size())
            assertEquals(1, consumed)
            fifo.expireDiscard()
            assertFalse(fifo.canKeepDiscard)
        } finally {
            SafeFile.beforeRename = {}
            fifo.close()
            core.close()
            db.closeAll()
        }
    }

    @Test
    fun `actual history cut lands native physical rows and excludes active group until close`() = runBlocking<Unit> {
        seed(BeanLibrary())
        val oldStage2 = HistoryStore.stage2Enabled
        HistoryStore.stage2Enabled = true
        val history = HistoryStore(app, coreJson)
        val core = CremaBridge()
        val inbox = RecipeCaptureInbox(File(app.filesDir, "fifo-inbox"))
        val fifo = RecipeCaptureFifo(core, coreJson, inbox)
        try {
            history.loadAll()
            history.syncIndex()
            assertTrue(history.supportsRuns)
            core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(2, 0), 0uL)
            core.setWallClock(0uL, 100_000uL)
            history.withRecipeCaptureCut(lib) { c, recovered ->
                assertNull(recovered)
                val arm = core.recipeArmLocalJson("""{"facts":${c.facts(18f)},"at":{"monoMs":0,"wallMs":100000},
                    "recipe":{"v":1,"id":"recipe:example","name":"Example drink","steps":[
                    {"id":"s_shot0000","kind":"shot","profile":{"type":"profile","id":"profile:example","name":"Example"},"doseG":18,"yieldTarget":{"mode":"grams","value":36}},
                    {"id":"s_shot0001","kind":"shot","profile":{"type":"profile","id":"profile:example","name":"Example"},"doseG":18,"yieldTarget":{"mode":"grams","value":36}}],"createdAt":1,"updatedAt":1},"arm":{},"validation":{}}""")
                c.commit(c.prepare(obj(arm), 100_000))
            }
            suspend fun capture(at: ULong): Pair<String, String> {
                core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(4, 5), at)
                core.onNotification(NotificationSource.DE1_SHOT_SAMPLE,
                    byteArrayOf(0x12, 0x34, 0x90.toByte(), 0, 0x28, 0, 0x5c, 0x80.toByte(), 0, 0x58, 0, 0x5a, 0, 0x5d, 0, 0x60, 0x40, 0x03, 0x96.toByte()), at + 250uL)
                core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(2, 0), at + 12_000uL)
                val completedAt = at.toLong() + 112_000
                fifo.intake({ RecipePhysicalContext(ShotCaptureContext(completedAt = completedAt), 18f) }, {})
                val receipt = history.withRecipeCaptureCut(lib) { c, recovered ->
                    fifo.drain(c, recovered, completedAt).single()
                }
                val rows = receipt.item.capture.getValue("rows") as kotlinx.serialization.json.JsonArray
                val raw = rows.single().jsonObject.getValue("row_json").let { (it as kotlinx.serialization.json.JsonPrimitive).content }
                val id = (obj(raw).getValue("id") as kotlinx.serialization.json.JsonPrimitive).content
                assertEquals(1, assertNotNull(history.loadShot(id)).samples.size)
                assertEquals(raw, history.truthRowJsonForTest(id))
                return id to raw
            }
            core.setCupDoseReading(18f, 1uL, 100_001uL)
            val first = capture(1_000uL)
            val source = assertNotNull(history.backupSource { error("native rows use their own walk bytes") })
            // X42 amended (#1013): a shot linked to the open run is backed up; only the open run is left out.
            source.openWalk().use { walk ->
                assertEquals(1, walk.count)
                assertTrue(walk.exportRuns().isEmpty())
                assertEquals(mapOf(first), walk.next(5).associate { it.id to it.nativeRaw })
            }
            val second = capture(14_000uL)
            source.openWalk().use { walk ->
                assertEquals(2, walk.count)
                assertEquals(1, walk.exportRuns().size)
                assertEquals(mapOf(first, second), walk.next(5).associate { it.id to it.nativeRaw })
            }
        } finally {
            history.closeForTest()
            HistoryStore.stage2Enabled = oldStage2
            fifo.close()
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

    private val stagedFile = File(journalFile.parentFile, "${journalFile.name}.tmp")
    private val envelope = """{"tab":"android-unowned:example","seq":1,"atMs":1,"unowned":{"rowJson":null,"debit":null}}"""
    private val other = RecipeCaptureJournal.Item("""{"tab":"android-recipe:other","seq":1,"atMs":2,"capture":{}}""")

    @Test
    fun `one reader for both journal files - missing is absent`() {
        assertNull(RecipeCaptureJournal(journalFile).read())
        assertFalse(recipeJournalPending(journalFile))
    }

    @Test
    fun `a torn staged write is ignored and the next persist replaces it`() {
        stagedFile.writeText(envelope.dropLast(7))
        val journal = RecipeCaptureJournal(journalFile)
        assertFalse(recipeJournalPending(journalFile))
        assertNull(journal.read())
        assertEquals(other.raw, journal.persist(other).raw)
        assertEquals(other.raw, journalFile.readText())
    }

    @Test
    fun `a primary that does not parse is corruption, not a torn write, and fails closed`() {
        journalFile.writeText(envelope.dropLast(7))
        val journal = RecipeCaptureJournal(journalFile)
        assertFails { recipeJournalPending(journalFile) }
        assertFails { journal.read() }
        assertFails { journal.persist(other) }
        assertEquals(envelope.dropLast(7), journalFile.readText())
        assertFalse(stagedFile.exists())
    }

    @Test
    fun `an unreadable primary or staged copy fails closed and is never overwritten`() {
        for (file in listOf(journalFile, stagedFile)) {
            file.writeText(envelope)
            file.setReadable(false)
            org.junit.Assume.assumeFalse("needs a file this user can't read", file.canRead())
            try {
                val journal = RecipeCaptureJournal(journalFile)
                assertFails { recipeJournalPending(journalFile) }
                assertFails { journal.read() }
                assertFails { journal.persist(other) }
            } finally {
                file.setReadable(true)
            }
            assertEquals(envelope, file.readText(), "${file.name} kept")
            assertTrue(file.delete())
        }
    }
}
