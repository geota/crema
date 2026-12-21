package coffee.crema.history

import coffee.crema.core.CremaBridge
import coffee.crema.core.RecipeShotHandoff
import coffee.crema.core.ShotCaptureContext
import coffee.crema.core.recipeEntrySessionCaptureJson
import coffee.crema.core.recipeEntryUnownedJson
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import java.io.File

/** What the completion event itself said, for an unowned shot's ordinary row path. */
internal data class RecipeCompletionFacts(
    val durationMs: Long,
    val yieldG: Float?,
    val peakPressure: Float?,
    val peakTemp: Float?,
    val peakWeightG: Float?,
    val disposition: coffee.crema.core.ShotDisposition,
)

/** A frozen physical completion context, supplied by the actual completion's owner. */
internal data class RecipePhysicalContext(
    val shot: ShotCaptureContext,
    val fallbackDoseG: Float?,
    val event: RecipeCompletionFacts? = null,
)

/** A taken unowned shot: the native-assembled ordinary row and its own
 * completion's context, whose `fallbackDoseG` was frozen at completion. */
internal data class RecipeOrdinaryShot(val storedShotJson: String, val context: RecipePhysicalContext)

/**
 * The write-behind route's one consumer (X66): intake copies each numbered
 * entry the core queues into the durable inbox, and delivery writes the
 * inbox's head only, settles its library effects and removes it before the
 * next (PR 1's consumer contract). Delivery runs under one
 * [RecipeEntryCut]; intake needs none and never waits on delivery.
 *
 * Every entry is numbered when the core queues it, so the inbox's order is
 * the store's. A change numbered for a write now (a detach, a kept discard)
 * goes into the inbox behind what it holds, under the same lock as intake,
 * so no later number can reach the inbox ahead of it.
 */
internal class RecipeCaptureFifo(
    private val core: CremaBridge,
    private val json: Json,
    private val inbox: RecipeCaptureInbox,
) : AutoCloseable {
    private data class Undo(val handle: RecipeShotHandoff, val proof: JsonObject)
    private var undo: Undo? = null
    /** The head's shot handle, built in this process: Undo keeps it. */
    private var built: Pair<String, RecipeShotHandoff>? = null
    /** A commit numbered for a write now that the inbox doesn't hold yet. */
    private var held: JsonObject? = null
    private var closed = false

    /** Nothing waits: none in the core, the inbox or held here. */
    val inputSettled get() = !closed && held == null && core.recipePendingKind() == null && inbox.size() == 0

    /** The last discarded shot can still be kept (its handle and ground proof are here). */
    val canKeepDiscard get() = !closed && undo != null

    /**
     * Intake: store every sealed native head in the inbox, oldest first, and
     * only then let the core release it. Needs no cut and never waits on
     * delivery. A physical head is stored with the context kept for its own
     * completion identity (`ShotCompleted.recipe_capture`), whatever order
     * outputs arrived in; a head whose completion hasn't been delivered yet
     * stops intake until it is. Returns how many heads were stored.
     */
    @Synchronized
    fun intake(contextFor: (UInt) -> RecipePhysicalContext?, consumed: (UInt) -> Unit): Int {
        check(!closed) { "Recipe FIFO is closed" }
        storeHeld()
        var stored = 0
        while (true) {
            val kind = core.recipePendingKind() ?: break
            val capture = if (kind == "session") null else checkNotNull(core.recipePendingCapture()) { "Recipe head has no completion identity" }
            val context = capture?.let { contextFor(it) ?: return stored } // its completion is still on its way
            context?.let { check(it.shot.replay != true && it.shot.mirrorCopy != true) { "Not a local physical capture" } }
            if (kind == "unowned") checkNotNull(context?.event) { "Unowned completion has no event facts" }
            val ctx = context?.let { json.encodeToString(ShotCaptureContext.serializer(), it.shot) }
            val entry = checkNotNull(core.recipeHeadEntryJson(capture, ctx)) { "Recipe head changed" }
            // An unowned shot's checkpoint is stored with it in one write and
            // released with it: a kill keeps both or neither (#1047 R4).
            val companion = if (kind == "unowned") core.recipeHeadCompanionJson() else null
            if (companion == null) {
                inbox.append(entry, context?.fallbackDoseG, context?.event)
                core.recipeAckEntryJson(entry)
            } else {
                inbox.appendAll(listOf(
                    RecipeCaptureInbox.Head(entry, context?.fallbackDoseG, context?.event),
                    RecipeCaptureInbox.Head(companion, null, null),
                ))
                core.recipeAckPairJson(entry, companion)
                stored++
            }
            capture?.let(consumed)
            stored++
        }
        return stored
    }

    /**
     * A change the core numbers for a write now ([change], a detach: its
     * reply is the commit, or `{"refused": …}`), stored behind what the
     * inbox holds. Under intake's lock, so nothing numbered after it is
     * stored ahead of it. A commit the inbox can't take now is held, and
     * stored before anything else is. Returns the core's reply.
     */
    @Synchronized
    fun numberNow(change: () -> String): String {
        check(!closed) { "Recipe FIFO is closed" }
        storeHeld()
        val raw = change()
        val reply = Json.parseToJsonElement(raw)
        if (reply is JsonObject && "refused" !in reply) {
            held = reply
            storeHeld()
        }
        return raw
    }

    private fun storeHeld() {
        val commit = held ?: return
        inbox.appendCommit(commit)
        held = null
    }

    /**
     * Older versions' leftovers, before anything is delivered: their
     * journal item goes to the head of the inbox, and is written like any
     * entry there ([LegacyRecipeJournal]).
     */
    fun adoptLegacyJournal(filesDir: File) {
        val envelope = LegacyRecipeJournal.read(filesDir)
        if (envelope != null) {
            val id = "journal-" + envelope.getValue("tab").jsonPrimitive.content.substringAfter(':')
                .filter { it.isLetterOrDigit() || it == '-' }
            val capture = envelope["capture"] as? JsonObject
            val progress = if (capture != null) buildJsonObject { put("commit", capture) }
            else buildJsonObject { put("unowned", envelope.getValue("unowned").jsonObject) }
            inbox.prependLegacy(id, progress)
        }
        LegacyRecipeJournal.remove(filesDir)
    }

    /**
     * Deliver the inbox's entries in order, the head only each time: build
     * what it writes once and record it in the entry, write it, settle it,
     * remove it. An entry whose head the core still holds (its
     * acknowledgement failed) waits: intake acknowledges it again first, so
     * it is never delivered twice. A failure stops at that head; the next
     * round picks it up from what it recorded. Each written head goes to
     * [delivered] as it leaves the inbox; returns how many did.
     */
    fun deliver(
        cut: RecipeEntryCut,
        atMs: Long,
        delivered: (RecipeEntryCut.Receipt) -> Unit = {},
        unownedFor: (RecipeOrdinaryShot, RecipeEntryCut) -> JsonObject = { _, _ -> error("No unowned delivery") },
    ): Int {
        check(!closed) { "Recipe FIFO is closed" }
        synchronized(this) { storeHeld() }
        var done = 0
        while (true) {
            val head = inbox.head() ?: return done
            if (head.id == core.recipePendingHeadId()) return done
            val receipt = deliverHead(cut, head, atMs, unownedFor)
            inbox.remove(head.id)
            delivered(receipt)
            done++
        }
    }

    private fun deliverHead(
        cut: RecipeEntryCut,
        head: RecipeCaptureInbox.Entry,
        atMs: Long,
        unownedFor: (RecipeOrdinaryShot, RecipeEntryCut) -> JsonObject,
    ): RecipeEntryCut.Receipt {
        var entry = head
        val progress = entry.progress
        if (entry.kind == "unowned") {
            val frozen = progress?.get("unowned") as? JsonObject ?: run {
                val context = RecipePhysicalContext(contextOf(entry), entry.fallbackDoseG, entry.event)
                unownedFor(RecipeOrdinaryShot(recipeEntryUnownedJson(entry.core), context), cut).also {
                    cut.checkUnowned(it)
                    inbox.update(entry, buildJsonObject { put("unowned", it) })
                }
            }
            return cut.landUnowned(frozen, atMs)
        }
        // An older version's unowned journal item.
        (progress?.get("unowned") as? JsonObject)?.let { return cut.landUnowned(it, atMs) }
        val commit = progress?.get("commit") as? JsonObject ?: build(cut, entry).also { commit ->
            entry = inbox.update(entry, buildJsonObject { put("commit", commit) })
        }
        fun record(plain: JsonObject) {
            entry = inbox.update(entry, buildJsonObject { put("commit", commit); put("plain", plain) })
        }
        val receipt = (progress?.get("plain") as? JsonObject)?.let { cut.landPlain(it, atMs, ::record) }
            ?: cut.write(commit, atMs, ::record)
        val handle = built?.takeIf { it.first == entry.id }?.second
        built = null
        if (handle != null && receipt.abortProof != null) {
            undo?.handle?.close()
            undo = Undo(handle, receipt.abortProof)
        } else handle?.close()
        return receipt
    }

    private fun contextOf(entry: RecipeCaptureInbox.Entry): ShotCaptureContext = json.decodeFromString(
        ShotCaptureContext.serializer(), Json.parseToJsonElement(entry.core).jsonObject.getValue("ctx").toString())

    /** The head's commit, built once against the library now. */
    private fun build(cut: RecipeEntryCut, entry: RecipeCaptureInbox.Entry): JsonObject {
        // An entry an older version queued has no number yet.
        val numbered = Json.parseToJsonElement(entry.core).jsonObject["revision"].let { it != null && it != JsonNull }
        val raw = when (entry.kind) {
            "shot" -> {
                built?.second?.close()
                val handle = RecipeShotHandoff.fromEntryJson(entry.core)
                built = entry.id to handle
                try {
                    handle.prepareCaptureJson(cut.facts(entry.fallbackDoseG, numbered).toString())
                } catch (e: Exception) {
                    handle.close()
                    built = null
                    throw e
                }
            }
            "session" -> recipeEntrySessionCaptureJson(entry.core, cut.facts(numbered = numbered).toString())
            else -> error("Unknown recipe inbox entry ${entry.kind}")
        }
        return Json.parseToJsonElement(raw).also { check(it is JsonObject) { "Recipe entry has no capture" } }.jsonObject
    }

    fun discardSnapshot(): JsonObject? = undo?.handle?.snapshotJson()?.let { Json.parseToJsonElement(it).jsonObject }

    /**
     * Keep the last discarded shot after all. Its capture takes the next
     * number, so the core refuses while anything of its own waits; it is
     * stored behind the inbox's entries, for delivery to write in order.
     * Returns that commit, or the id of the plain row kept now (a shot with
     * no recipe).
     */
    @Synchronized
    fun keepDiscard(cut: RecipeEntryCut, monoMs: Long, atMs: Long): Kept {
        check(!closed) { "Recipe FIFO is closed" }
        val original = checkNotNull(undo) { "No acknowledged physical discard" }
        storeHeld()
        val raw = core.recipeKeepDiscardJson(original.handle,
            """{"proof":${original.proof},"at":{"monoMs":$monoMs,"wallMs":$atMs}}""")
        // The original discard can never be kept twice.
        undo = null
        original.handle.close()
        val result = Json.parseToJsonElement(raw).jsonObject
        val capture = result["capture"] as? JsonObject
        if (capture != null) {
            held = capture
            storeHeld()
            return Kept(capture, null)
        }
        return Kept(null, cut.keepOrdinaryRaw(result.getValue("ordinaryRowJson").jsonPrimitive.content))
    }

    internal data class Kept(val capture: JsonObject?, val ordinaryId: String?)

    /** Discard Undo expiry. */
    @Synchronized
    fun expireDiscard() {
        undo?.handle?.close()
        undo = null
    }

    /** Close only at owner retirement, never as a response to a failed write. */
    @Synchronized
    override fun close() {
        closed = true
        built?.second?.close()
        built = null
        expireDiscard()
    }
}
