package coffee.crema.history

import android.app.Application
import androidx.test.core.app.ApplicationProvider
import coffee.crema.beans.BeanLibrary
import coffee.crema.beans.LibraryStore
import coffee.crema.core.Bean
import coffee.crema.core.CremaBridge
import coffee.crema.core.HistoryBag
import coffee.crema.core.HistoryLibraryBags
import coffee.crema.core.HistoryRecovery
import coffee.crema.core.HistoryRole
import coffee.crema.core.NotificationSource
import coffee.crema.core.RecipeShotHandoff
import coffee.crema.core.ShotCaptureContext
import coffee.crema.persist.SafeFile
import coffee.crema.ui.coreJson
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import org.junit.After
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

/**
 * The write-behind route's consumer (X66): every change is a numbered entry
 * the inbox holds until it is written, its library effects settled and, for
 * a spent ground, acknowledged. A kill at any point resumes from what the
 * entry recorded, never from something built again.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class RecipeEntryDeliveryTest {
    private val app = ApplicationProvider.getApplicationContext<Application>()
    private val libraryFile = File(app.filesDir, LibraryStore.FILE_NAME)
    private val lib = LibraryStore(app, coreJson)
    private val initial = BeanLibrary(beans = listOf(Bean(
        id = "bean:example", name = "Example bag", bagSize = 40f, remaining = 40f,
        metadata = JsonNull, createdAt = 1, updatedAt = 1,
    )))
    private val closing = mutableListOf<AutoCloseable>()

    @After fun tearDown() {
        SafeFile.beforeRename = {}
        RecipeEntryCut.refuseForTest = { false }
        closing.reversed().forEach { runCatching { it.close() } }
    }

    private fun obj(raw: String) = Json.parseToJsonElement(raw).jsonObject

    private suspend fun seed(library: BeanLibrary = initial) {
        lib.load()
        lib.openSaves()
        assertTrue(lib.save(library))
    }

    private suspend fun db(name: String): HistoryDbBridge = HistoryDbBridge.createRecovery(File(app.filesDir, "$name.db"),
        HistoryDbBridge.options(HistoryRole.AUTHORITY), HistoryRecovery(emptyList(), "{}"))

    private suspend fun reopen(name: String, old: HistoryDbBridge): HistoryDbBridge {
        old.closeAll()
        return HistoryDbBridge.open(File(app.filesDir, "$name.db"), HistoryDbBridge.options(HistoryRole.AUTHORITY))
    }

    private fun core() = CremaBridge().also { closing += AutoCloseable { it.close() } }

    /** Called as a write's bag moves, or its receipt, come back: a throw is a kill once it landed. */
    private var landed: (String) -> Unit = {}
    private val killAsBagsMove: (String) -> Unit = { if (it == "bags") throw IOException("killed") }
    private var bagsId: String? = null
    private var readied: HistoryDbBridge? = null

    /** As the store does when it opens the file: history.db and the library agree on the bags. */
    private fun ready(db: HistoryDbBridge) {
        if (readied === db) return
        val here = runBlocking { lib.load() }.beans.map { b -> HistoryBag(b.id, b.remaining!!, b.bagSize!!) }
        val held = db.now { it.reconcileBags(HistoryLibraryBags(bagsId, here, waitingDebits(app.filesDir))) }
        bagsId = held.id
        readied = db
    }

    private suspend fun <T> cut(db: HistoryDbBridge, said: MutableList<String> = mutableListOf(), block: (RecipeEntryCut) -> T): T {
        ready(db)
        return lib.withRecipeCut { library ->
            block(RecipeEntryCut(db, library, File(app.filesDir, RecipeEntryCut.REFUSED_NAME), onRefused = { said += it },
                onReceipt = { landed("receipt") }, onBags = { if (it.bags.isNotEmpty()) landed("bags") }))
        }
    }

    /** The route opens on the store's identity and its last checkpoint. */
    private fun open(db: HistoryDbBridge, core: CremaBridge) {
        core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(2, 0), 0uL)
        core.setWallClock(0uL, 100_000uL)
        core.setShotSelections("""{"bean":{"beanId":"bean:example","name":"Example bag"}}""")
        core.recipeOpenRouteJson(buildJsonObject {
            put("authority", Json.parseToJsonElement(db.now { it.recipeCaptureAuthority() }))
            put("checkpoint", Json.parseToJsonElement(db.now { it.recipeCaptureCheckpoint() }))
            put("at", buildJsonObject { put("monoMs", 0); put("wallMs", 100_000) })
        }.toString())
    }

    private fun arm(core: CremaBridge) {
        val reply = Json.parseToJsonElement(core.recipeArmLocalOutcomeJson("""{"at":{"monoMs":0,"wallMs":100000},
            "recipe":{"v":1,"id":"recipe:example","name":"Example drink","steps":[
            {"id":"s_shot0000","kind":"shot","profile":{"type":"profile","id":"profile:example","name":"Example"},"doseG":18,"yieldTarget":{"mode":"grams","value":36}},
            {"id":"s_shot0001","kind":"shot","profile":{"type":"profile","id":"profile:example","name":"Example"},"doseG":18,"yieldTarget":{"mode":"grams","value":36}}],"createdAt":1,"updatedAt":1},"arm":{},"validation":{}}"""))
        assertEquals(JsonNull, reply, "armed")
    }

    /** An espresso from the recipe: [seconds] long, so 1 s is a discarded pull whose grounds are spent. */
    private fun pull(core: CremaBridge, seconds: Int) {
        core.setCupDoseReading(18f, 1uL, 100_001uL)
        core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(4, 5), 1_000uL)
        core.onNotification(NotificationSource.DE1_SHOT_SAMPLE,
            byteArrayOf(0x12, 0x34, 0x90.toByte(), 0, 0x28, 0, 0x5c, 0x80.toByte(), 0, 0x58, 0, 0x5a, 0, 0x5d, 0, 0x60, 0x40, 0x03, 0x96.toByte()), 1_250uL)
        core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(2, 0), (1_000 + seconds * 1_000).toULong())
    }

    private fun physical(@Suppress("UNUSED_PARAMETER") capture: UInt) = RecipePhysicalContext(ShotCaptureContext(completedAt = 102_000), 18f)

    /** What history.db says is left in the bag. */
    private fun remaining(db: HistoryDbBridge): Float {
        ready(db)
        return db.now { it.bags() }!!.bags.single().remaining
    }

    /** A spent ground's debit lands once: a kill after it was written leaves the
     * recorded commit, the retry finds it written, and Keep adds no second debit. */
    @Test
    fun `an aborted pull's ground is debited once, and keeping it debits nothing more`() = runBlocking<Unit> {
        seed()
        val db = db("abort")
        val core = core()
        // The app's own inbox: what waits there fences the library.
        val inbox = RecipeCaptureInbox(File(app.filesDir, RecipeCaptureInbox.DIR_NAME))
        val fifo = RecipeCaptureFifo(core, coreJson, inbox).also { closing += it }
        try {
            open(db, core)
            arm(core)
            pull(core, seconds = 1)
            assertEquals(2, fifo.intake(::physical) {}, "the arm, then the pull")
            assertNull(core.recipePendingKind())
            landed = killAsBagsMove
            assertFails { cut(db) { fifo.deliver(it) } }
            landed = {}
            val head = assertNotNull(inbox.head())
            assertEquals("shot", head.kind)
            assertNotNull(head.progress?.get("commit"), "the commit is recorded before it is written")
            assertEquals(22f, remaining(db), "the write had it")
            assertFalse(lib.save(initial), "what waits fences an ordinary save")

            assertEquals(1, cut(db) { fifo.deliver(it) })
            assertEquals(22f, remaining(db), "one ground debit")
            assertEquals(0, inbox.size())
            assertNull(obj(libraryFile.readText())["recipeCaptureMarker"], "the proof is the store's")
            assertTrue(fifo.canKeepDiscard)

            val kept = cut(db) { c -> fifo.keepDiscard(c, 2_100, 102_100).also { assertEquals(1, fifo.deliver(c)) } }
            val capture = assertNotNull(kept.capture)
            val id = obj(capture.getValue("rows").let { it as kotlinx.serialization.json.JsonArray }.first().jsonObject.getValue("row_json").jsonPrimitive.content)
                .getValue("id").jsonPrimitive.content
            assertNotNull(obj(db.now { it.get(listOf(id)) }.single().rowJson)["run"], "kept with its recipe")
            assertEquals(22f, remaining(db), "keeping it debits nothing more")
            assertFalse(fifo.canKeepDiscard)
            assertEquals(0, inbox.size())
        } finally {
            db.closeAll()
        }
    }

    /** A hand brew with an espresso last: started, poured, and at its shot. */
    private fun armBrewThenShot(core: CremaBridge) {
        val reply = Json.parseToJsonElement(core.recipeArmLocalOutcomeJson("""{"at":{"monoMs":0,"wallMs":100000},
            "recipe":{"v":1,"id":"recipe:example","name":"Example drink","brew":{"method":"pourover","doseG":15,"water":{"mode":"grams","value":250}},"steps":[
            {"id":"s_pour0000","kind":"pour","target":{"mode":"total","g":250},"advance":"manual"},
            {"id":"s_shot0000","kind":"shot","profile":{"type":"profile","id":"profile:example","name":"Example"},"doseG":18,"yieldTarget":{"mode":"grams","value":36}}],"createdAt":1,"updatedAt":1},"arm":{},"validation":{}}"""))
        assertEquals(JsonNull, reply, "armed")
        act(core, "start", 100)
        act(core, "next", 900, "s_pour0000")
    }

    private fun act(core: CremaBridge, kind: String, monoMs: Long, stepId: String? = null) {
        val reply = obj(core.recipeActionOutcomeJson("""{"at":{"monoMs":$monoMs,"wallMs":${100_000 + monoMs}},
            "action":{"runId":${obj(core.recipeRunViewJson()!!).getValue("runId")},"stepId":${stepId?.let(::JsonPrimitive)},"action":"$kind"}}"""))
        assertNull(reply["refused"], "$kind: $reply")
    }

    /** Keeping the last step's shot closes the hand brew too, whose debit
     * follows the abort's ground: its commit is made against the bags as
     * they are, or the store turns it down. */
    @Test
    fun `keeping a discarded last shot debits the hand brew it closes, across a restart`() = runBlocking<Unit> {
        seed()
        var db = db("keep-brew")
        val core = core()
        val dir = File(app.filesDir, "keep-brew-inbox")
        val fifo = RecipeCaptureFifo(core, coreJson, RecipeCaptureInbox(dir)).also { closing += it }
        try {
            open(db, core)
            armBrewThenShot(core)
            pull(core, seconds = 1)
            fifo.intake(::physical) {}
            cut(db) { fifo.deliver(it) }
            assertEquals(22f, remaining(db), "the abort's ground")
            assertTrue(fifo.canKeepDiscard)

            val commit = assertNotNull(cut(db) { fifo.keepDiscard(it, 2_100, 102_100) }.capture)
            assertTrue(commit["brew_debit"] is JsonObject, "the keep closes the brew")

            // Killed before it is written: the next process settles it.
            db = reopen("keep-brew", db)
            val next = core()
            val after = RecipeCaptureFifo(next, coreJson, RecipeCaptureInbox(dir)).also { closing += it }
            assertEquals(1, cut(db) { after.deliver(it) })
            assertEquals(7f, remaining(db), "then the brew's 15 g, once")
            assertFalse(RecipeCaptureInbox.pending(dir))

            // Later recipe saves aren't held up.
            open(db, next)
            arm(next)
            val stored = after.intake(::physical) {}
            assertTrue(stored > 0)
            assertEquals(stored, cut(db) { after.deliver(it) })
            assertFalse(RecipeCaptureInbox.pending(dir))
            assertEquals(7f, remaining(db))
        } finally {
            db.closeAll()
        }
    }

    /** A kept shot's commit has no core entry to build it from again: with other weights it is planned again as it stands. */
    @Test
    fun `a kept shot's hand brew takes from what another shot left`() = runBlocking<Unit> {
        seed()
        var db = db("keep-replanned")
        val core = core()
        val dir = File(app.filesDir, "keep-replanned-inbox")
        val fifo = RecipeCaptureFifo(core, coreJson, RecipeCaptureInbox(dir)).also { closing += it }
        try {
            open(db, core)
            armBrewThenShot(core)
            pull(core, seconds = 1)
            fifo.intake(::physical) {}
            cut(db) { fifo.deliver(it) }
            assertNotNull(cut(db) { fifo.keepDiscard(it, 2_100, 102_100) }.capture)
            // Killed, and another shot is written first.
            db = reopen("keep-replanned", db)
            ready(db)
            db.now { it.addDebit("shot:other", "bean:example", 10f) }
            val after = RecipeCaptureFifo(core(), coreJson, RecipeCaptureInbox(dir)).also { closing += it }
            val receipts = mutableListOf<RecipeEntryCut.Receipt>()
            assertEquals(1, cut<Int>(db) { after.deliver(it, receipts::add) })
            assertNull(receipts.single().refused)
            assertEquals(0f, remaining(db), "22 g, less 10 g, and 12 g of the brew's 15")
            val brew = assertNotNull(receipts.single().capture).getValue("brew_debit").jsonObject.getValue("rowId").jsonPrimitive.content
            assertEquals(12f, obj(db.now { it.get(listOf(brew)) }.single().rowJson).getValue("bagDebit").jsonPrimitive.content.toFloat())
            assertFalse(RecipeCaptureInbox.pending(dir))
        } finally {
            db.closeAll()
        }
    }

    /** X66 item 4: the library's facts would go stale under what is written
     * first, so Keep waits for it, and Undo stays good. */
    @Test
    fun `a keep is refused while an entry waits, and works once it is written`() = runBlocking<Unit> {
        seed()
        val db = db("keep-waits")
        val core = core()
        val inbox = RecipeCaptureInbox(File(app.filesDir, "keep-waits-inbox"))
        val fifo = RecipeCaptureFifo(core, coreJson, inbox).also { closing += it }
        try {
            open(db, core)
            armBrewThenShot(core)
            pull(core, seconds = 1)
            fifo.intake(::physical) {}
            cut(db) { fifo.deliver(it) }

            suspend fun refused(where: String) {
                val said = assertFails { cut(db) { fifo.keepDiscard(it, 2_200, 102_200) } }
                assertTrue(said.message.orEmpty().contains(coffee.crema.core.recipeStillSaving()), "$where: $said")
                assertTrue(fifo.canKeepDiscard, where)
            }
            act(core, "pause", 2_100, "s_shot0000")
            assertNotNull(core.recipePendingKind())
            refused("in the core")
            fifo.intake(::physical) {}
            assertNull(core.recipePendingKind())
            assertTrue(inbox.size() > 0)
            refused("in the inbox")

            cut(db) { fifo.deliver(it) }
            val kept = cut(db) { c -> fifo.keepDiscard(c, 2_400, 102_400).also { assertEquals(1, fifo.deliver(c)) } }
            assertNotNull(kept.capture)
            assertFalse(fifo.canKeepDiscard)
            assertEquals(0, inbox.size())
        } finally {
            db.closeAll()
        }
    }

    /** A kill after the commit was recorded and written: the next process sends that
     * very commit, once; it can't offer Undo for a discard it never saw. */
    @Test
    fun `a kill after the commit is recorded writes that commit once`() = runBlocking<Unit> {
        seed()
        var db = db("kill")
        val core = core()
        val dir = File(app.filesDir, "kill-inbox")
        val fifo = RecipeCaptureFifo(core, coreJson, RecipeCaptureInbox(dir)).also { closing += it }
        try {
            open(db, core)
            arm(core)
            pull(core, seconds = 1)
            fifo.intake(::physical) {}
            landed = killAsBagsMove
            assertFails { cut(db) { fifo.deliver(it) } }
            landed = {}
            val recorded = assertNotNull(RecipeCaptureInbox(dir).head()?.progress?.get("commit"))

            db = reopen("kill", db)
            val after = RecipeCaptureFifo(core(), coreJson, RecipeCaptureInbox(dir)).also { closing += it }
            val receipts = mutableListOf<RecipeEntryCut.Receipt>()
            assertEquals(1, cut<Int>(db) { after.deliver(it, receipts::add) })
            assertEquals<Any?>(recorded, receipts.single().capture, "the recorded commit, not one built again")
            assertNotNull(receipts.single().abortProof)
            assertEquals(22f, remaining(db))
            assertFalse(after.canKeepDiscard)
            assertFalse(RecipeCaptureInbox.pending(dir))
        } finally {
            db.closeAll()
        }
    }

    /** #1040 review 6: an entry stored before its acknowledgement failed is
     * keyed by the head's native id, so intake stores it once, and delivery
     * waits until the core has let the head go: never two deliveries. */
    @Test
    fun `an entry whose acknowledgement failed is stored once and delivered once`() = runBlocking<Unit> {
        seed()
        val db = db("ack")
        val core = core()
        val inbox = RecipeCaptureInbox(File(app.filesDir, "ack-inbox"))
        val fifo = RecipeCaptureFifo(core, coreJson, inbox).also { closing += it }
        try {
            open(db, core)
            arm(core)
            assertEquals(1, fifo.intake(::physical) {})
            pull(core, seconds = 1)
            val capture = assertNotNull(core.recipePendingCapture())
            val ctx = coreJson.encodeToString(ShotCaptureContext.serializer(), physical(capture).shot)
            // Stored durably, then the acknowledgement was lost.
            val stored = inbox.append(assertNotNull(core.recipeHeadEntryJson(capture, ctx)), 18f, null)
            assertEquals(stored.id, core.recipePendingHeadId())
            assertEquals(1, cut(db) { fifo.deliver(it) }, "the arm; the core still holds the shot's head")
            assertEquals(40f, remaining(db))
            // The next intake acknowledges it again; storing it is a no-op.
            assertEquals(1, fifo.intake(::physical) {})
            assertNull(core.recipePendingKind())
            assertEquals(listOf(stored.id), inbox.entries().map { it.id })
            assertEquals(1, cut(db) { fifo.deliver(it) })
            assertEquals(22f, remaining(db))
            assertEquals(0, inbox.size())
        } finally {
            db.closeAll()
        }
    }

    /** #1187: an entry the store refuses is set aside: its shot is kept as a
     * plain row in the store's own write, with its debit (X70), so it lands
     * once wherever the app dies: at each rename, and once the store has it. */
    @Test
    fun `a set-aside shot keeps its row and is debited once across kills`() = runBlocking<Unit> {
        var at = 1
        while (true) {
            seed()
            var db = db("aside-$at")
            val core = core()
            val dir = File(app.filesDir, "aside-inbox-$at")
            val fifo = RecipeCaptureFifo(core, coreJson, RecipeCaptureInbox(dir)).also { closing += it }
            val said = mutableListOf<String>()
            var step = 0
            try {
                open(db, core)
                arm(core)
                fifo.intake(::physical) {}
                cut(db) { fifo.deliver(it) }
                pull(core, seconds = 12)
                fifo.intake(::physical) {}
                // A commit the store refuses: a close it can't read.
                val inbox = RecipeCaptureInbox(dir)
                val head = assertNotNull(inbox.head())
                val commit = cut<JsonObject>(db) { c ->
                    obj(RecipeShotHandoff.fromEntryJson(head.core).use { it.prepareCaptureJson(c.facts(18f).toString()) })
                }
                inbox.update(head, buildJsonObject { put("commit", JsonObject(commit + ("closed_run_json" to JsonPrimitive("{}")))) })
                SafeFile.beforeRename = { if (++step >= at) throw IOException("killed at $at") }
                landed = { if (++step >= at) throw IOException("killed at $at, $it") }
                val killed = runCatching { cut(db, said) { fifo.deliver(it) } }.isFailure
                SafeFile.beforeRename = {}
                landed = {}
                // The store's verdict is only told once; what it wrote stands.
                val untold = killed && RecipeCaptureInbox(dir).head().let { it != null && it.progress?.get("plain") == null }
                if (killed) {
                    db = reopen("aside-$at", db)
                    val after = RecipeCaptureFifo(core(), coreJson, RecipeCaptureInbox(dir)).also { closing += it }
                    assertEquals(1, cut(db, said) { after.deliver(it) }, "killed at $at")
                }
                val id = obj(head.core).getValue("id").jsonPrimitive.content
                val row = obj(db.now { it.get(listOf(id)) }.single().rowJson)
                assertNull(row["run"], "kept without its recipe (killed at $at)")
                assertEquals(22f, remaining(db), "one debit (killed at $at)")
                assertFalse(RecipeCaptureInbox.pending(dir))
                assertTrue(untold || said.any { "refused" in it }, "$said (killed at $at)")
                if (!killed) break
            } finally {
                SafeFile.beforeRename = {}
                landed = {}
                db.closeAll()
                bagsId = null
            }
            at++
        }
        assertTrue(at > 3, "$at: every step was a kill once")
    }

    /** An older version's journal item is written first, ahead of the inbox,
     * then the journal goes; one that can't be read fences everything. */
    @Test
    fun `an older version's journal item is written ahead of the inbox`() = runBlocking<Unit> {
        seed()
        val db = db("legacy")
        val core = core()
        val inbox = RecipeCaptureInbox(File(app.filesDir, "legacy-inbox"))
        val fifo = RecipeCaptureFifo(core, coreJson, inbox).also { closing += it }
        val journal = File(app.filesDir, LegacyRecipeJournal.FILE_NAME)
        try {
            core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(2, 0), 0uL)
            core.setWallClock(0uL, 100_000uL)
            // The old route numbered at delivery: its arm's capture is the store's next.
            val capture = cut(db) { c ->
                core.recipeArmLocalJson("""{"facts":${c.facts(18f, numbered = false)},"at":{"monoMs":0,"wallMs":100000},
                    "recipe":{"v":1,"id":"recipe:example","name":"Example drink","steps":[
                    {"id":"s_shot0000","kind":"shot","profile":{"type":"profile","id":"profile:example","name":"Example"},"doseG":18,"yieldTarget":{"mode":"grams","value":36}}],"createdAt":1,"updatedAt":1},"arm":{},"validation":{}}""")
            }
            journal.writeText("""{"tab":"android-recipe:example-1","seq":1,"atMs":100000,"capture":$capture}""")
            assertTrue(recipeCapturePending(app.filesDir))
            assertFalse(lib.save(initial), "the journal fences an ordinary save")

            fifo.adoptLegacyJournal(app.filesDir)
            assertFalse(journal.exists())
            assertEquals(listOf("journal-example-1"), inbox.entries().map { it.id })
            assertEquals(1, cut(db) { fifo.deliver(it) })
            val checkpoint = obj(db.now { it.recipeCaptureCheckpoint() })
            assertEquals(1, checkpoint.getValue("stamp").jsonObject.getValue("revision").jsonPrimitive.content.toInt())
            assertFalse(recipeCapturePending(app.filesDir))

            journal.writeText("{")
            assertFails { fifo.adoptLegacyJournal(app.filesDir) }
            assertTrue(journal.exists(), "never replaced")
            assertTrue(recipeCapturePending(app.filesDir))
        } finally {
            journal.delete()
            db.closeAll()
        }
    }

    private fun plainRow(id: String, debit: Float) = buildJsonObject {
        put("autoTare", true); put("bagDebit", debit)
        put("bean", buildJsonObject { put("beanId", "bean:example"); put("name", "Example bag") })
        put("completedAt", 102_000); put("deletedAt", JsonNull); put("formatVersion", 3); put("id", id)
        put("metadata", buildJsonObject {
            for (k in listOf("beans", "dose", "extractionYield", "grinderSetting", "nextPlan", "notes", "rating", "tds", "waterG", "yieldOut")) put(k, JsonNull)
        })
        put("profile", JsonNull)
        put("record", buildJsonObject { put("duration", 12_000); put("samples", kotlinx.serialization.json.JsonArray(emptyList())) })
        put("stopOnWeight", true); put("stopReason", JsonNull); put("visualizerId", JsonNull)
    }.toString()

    /** An older version's journal item from a refused capture: its other
     * shots ("then") each land once, across a kill once they are written, and the
     * inbox entry it was made from (left by a kill before that version
     * removed it) is never delivered again. */
    @Test
    fun `an older version's refused capture lands every shot once, and its source entry goes`() = runBlocking<Unit> {
        // That version took from the bag, then wrote the row, one shot after another.
        for ((rows, weight) in listOf(emptyList<String>() to 40f, emptyList<String>() to 22f, listOf("a") to 22f, listOf("a") to 4f, listOf("a", "b") to 4f)) {
            olderChain("legacy-chain-${rows.size}-${weight.toInt()}", rows, weight)
        }
    }

    private suspend fun olderChain(name: String, written: List<String>, weight: Float) {
        seedOlder(weight)
        val db = db(name)
        for (id in written) db.now { it.upsert(listOf(coffee.crema.core.HistoryRowIn(plainRow("shot:example-$id", 18f), null, false))) }
        val core = core()
        val inbox = RecipeCaptureInbox(File(app.filesDir, RecipeCaptureInbox.DIR_NAME))
        val fifo = RecipeCaptureFifo(core, coreJson, inbox).also { closing += it }
        val journal = File(app.filesDir, LegacyRecipeJournal.FILE_NAME)
        try {
            inbox.append("""{"v":2,"id":"handoff:example-src","kind":"session"}""", null, null)
            val first = buildJsonObject {
                put("rowJson", plainRow("shot:example-a", 18f))
                put("debit", buildJsonObject { put("beanId", "bean:example"); put("before", 40f); put("remaining", 22f) })
                put("present", JsonNull)
                put("then", kotlinx.serialization.json.JsonArray(listOf(buildJsonObject {
                    put("rowJson", plainRow("shot:example-b", 18f))
                    put("debit", buildJsonObject { put("beanId", "bean:example"); put("before", 22f); put("remaining", 4f) })
                })))
            }
            journal.writeText("""{"tab":"android-unowned:handoff:example-src","seq":1,"atMs":100000,"unowned":$first}""")
            fifo.adoptLegacyJournal(app.filesDir)
            assertEquals(listOf("journal-handoffexample-src"), inbox.entries().map { it.id }, "its source entry is gone")
            // What that version hadn't charged, the bags' reconcile did, before any row.
            assertEquals(4f, remaining(db), name)
            landed = { throw IOException("killed") }
            assertFails { cut(db) { fifo.deliver(it) } }
            landed = {}
            assertEquals(1, cut(db) { fifo.deliver(it) }, name)
            assertEquals(4f, remaining(db), "$name: each shot's debit once")
            for (id in listOf("shot:example-a", "shot:example-b")) {
                assertNotNull(db.now { it.get(listOf(id)) }.singleOrNull(), "$name: $id")
            }
            assertTrue(inbox.entries().isEmpty())
        } finally {
            landed = {}
            SafeFile.beforeRename = {}
            journal.delete()
            db.closeAll()
        }
    }

    /** The library as an older version left it, with [weight] in the bag and no id. */
    private suspend fun seedOlder(weight: Float) {
        if (!libraryFile.exists()) seed()
        bagsId = null
        libraryFile.writeText(coreJson.encodeToString(BeanLibrary.serializer(), initial.copy(beans = initial.beans.map { it.copy(remaining = weight) })))
    }

    /** The version before the switch wrote an entry, then its bag. Killed anywhere in that,
     * the first start of this one takes the coffee once. */
    @Test
    fun `an entry an older version was killed in takes its coffee once`() = runBlocking<Unit> {
        for ((at, state) in listOf(false to 40f, true to 40f, true to 22f).withIndex()) {
            val (written, weight) = state
            seedOlder(40f)
            var db = db("older-$at")
            val core = core()
            val dir = File(app.filesDir, RecipeCaptureInbox.DIR_NAME)
            val fifo = RecipeCaptureFifo(core, coreJson, RecipeCaptureInbox(dir)).also { closing += it }
            try {
                open(db, core)
                arm(core)
                pull(core, seconds = 12)
                fifo.intake(::physical) {}
                // The file as that version has it: it knows nothing of the bags.
                db.closeAll()
                val file = File(app.filesDir, "older-$at.db")
                val before = file.copyTo(File(app.filesDir, "older-$at-file.db"), overwrite = true)
                db = reopen("older-$at", db)
                val commits = LinkedHashSet<String>()
                SafeFile.beforeRename = { f ->
                    if (f.path.startsWith(dir.path)) (obj(f.readText())["progress"] as? JsonObject)?.get("commit")?.let { commits += it.toString() }
                }
                landed = killAsBagsMove
                assertFails { cut(db) { fifo.deliver(it) } }
                landed = {}
                SafeFile.beforeRename = {}
                assertEquals(2, commits.size, "the arm's, and the shot's")
                db.closeAll()
                before.copyTo(file, overwrite = true)
                db = reopen("older-$at", db)
                for (c in if (written) commits else commits.take(1)) db.now { it.recipeEntryWrite(c) }
                assertNull(db.now { it.bags() })
                seedOlder(weight)

                val after = RecipeCaptureFifo(core(), coreJson, RecipeCaptureInbox(dir)).also { closing += it }
                assertEquals(1, cut(db) { after.deliver(it) }, "$state")
                assertEquals(22f, remaining(db), "$state")
                db = reopen("older-$at", db)
                cut(db) {}
                assertEquals(22f, remaining(db), "$state, the next start")
            } finally {
                landed = {}
                SafeFile.beforeRename = {}
                db.closeAll()
            }
        }
    }

    /** A change numbered for a write now (a detach) is turned down while
     * the inbox is full: it would be held behind entries that can't drain
     * past it. The core isn't asked, so nothing is numbered. */
    @Test
    fun `a change numbered now waits while the inbox is full`() {
        val inbox = RecipeCaptureInbox(File(app.filesDir, "full-inbox")).apply { capacity = 1 }
        val fifo = RecipeCaptureFifo(core(), coreJson, inbox).also { closing += it }
        inbox.append("""{"v":2,"id":"handoff:example-full","kind":"session"}""", null, null)
        val reply = obj(fifo.numberNow { error("the core is not asked") })
        assertEquals(coffee.crema.core.recipeStillSaving(), reply.getValue("refused").jsonPrimitive.content)
        assertEquals(1, inbox.size())
    }

    /** #1047 R4: an unowned shot and its checkpoint are stored in one
     * write. A kill before the pair lands leaves neither; once it lands both
     * are there, in order. What delivery records replaces an entry's file
     * whole, inside its pair too. */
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
            // Stored again (a lost acknowledgement): nothing new.
            reopened.appendAll(listOf(shot, checkpoint))
            assertEquals(2, reopened.size())

            // A recorded step replaces the file whole, or not at all.
            val head = reopened.head()!!
            val step = buildJsonObject { put("unowned", buildJsonObject { put("rowJson", JsonNull) }) }
            SafeFile.beforeRename = { throw IOException("killed") }
            assertFails { reopened.update(head, step) }
            SafeFile.beforeRename = {}
            assertNull(RecipeCaptureInbox(dir).head()?.progress)
            reopened.update(head, step)
            assertEquals(step, RecipeCaptureInbox(dir).head()?.progress)
            assertEquals(listOf("shot:example-a", "handoff:example-b"), reopened.entries().map { it.id })

            reopened.remove("shot:example-a")
            assertEquals(listOf("handoff:example-b"), reopened.entries().map { it.id })
            reopened.remove("handoff:example-b")
            assertFalse(RecipeCaptureInbox.pending(dir))
            // A pair past capacity stores neither.
            reopened.capacity = 1
            assertFails { reopened.appendAll(listOf(shot, checkpoint)) }
            assertTrue(reopened.entries().isEmpty())
        } finally {
            SafeFile.beforeRename = {}
            dir.deleteRecursively()
        }
    }
}
