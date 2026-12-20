package coffee.crema.history

import coffee.crema.core.CremaBridge
import coffee.crema.core.CremaException
import coffee.crema.core.RecipeShotHandoff
import coffee.crema.core.ShotCaptureContext
import coffee.crema.core.recipeEntrySessionCaptureJson
import coffee.crema.core.recipeEntryUnownedJson
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject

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
 * Controller-owned local FIFO consumer, dormant until the shell's ordinary input
 * and library mutation gate is active. All methods run in the same exclusive
 * HistoryStore.withRecipeCaptureCut as the underlying native handoffs.
 *
 * Taking a head is destructive in Rust: retain the real handle (or exact
 * session JSON) and prepared item on any failure. Never reconstruct a row,
 * prepare the same handle twice, or advance while an acknowledgement is uncertain.
 */
internal class RecipeCaptureFifo(
    private val core: CremaBridge,
    private val json: Json,
    private val inbox: RecipeCaptureInbox,
) : AutoCloseable {
    private sealed class Pending(val entry: RecipeCaptureInbox.Entry, val atMs: Long) {
        var item: RecipeCaptureJournal.Item? = null
        var frozen: String? = null

        class Shot(entry: RecipeCaptureInbox.Entry, val handle: RecipeShotHandoff, val context: RecipePhysicalContext) :
            Pending(entry, context.shot.completedAt)
        class Session(entry: RecipeCaptureInbox.Entry, atMs: Long) : Pending(entry, atMs)
        class Unowned(entry: RecipeCaptureInbox.Entry, val shot: RecipeOrdinaryShot) : Pending(entry, shot.context.shot.completedAt)
    }

    private data class Undo(val handle: RecipeShotHandoff, val proof: JsonObject)
    private var pending: Pending? = null
    private var undo: Undo? = null
    private data class Keeping(val undo: Undo, val raw: String, val atMs: Long, var item: RecipeCaptureJournal.Item? = null)
    internal data class Kept(val receipt: RecipeCaptureCut.Receipt?, val ordinaryId: String?)
    private var keeping: Keeping? = null
    private var takeFailed = false
    private var closed = false

    /** Undo is only possible with the original, durable ground acknowledgement and live handle. */
    val inputSettled get() = !closed && pending == null && keeping == null && !takeFailed &&
        core.recipePendingKind() == null && inbox.size() == 0
    val canKeepDiscard get() = undo != null && inputSettled
    val keepPending get() = keeping != null

    private fun acknowledge(receipt: RecipeCaptureCut.Receipt) {
        val held = pending ?: return // recovery after process death cannot synthesize Undo
        check(held.item?.sourceId == receipt.item.sourceId) { "Recovered capture does not match the pending FIFO head" }
        if (held is Pending.Shot) {
            val proof = receipt.abortProof
            if (proof == null) held.handle.close()
            else {
                undo?.handle?.close()
                undo = Undo(held.handle, proof)
            }
        }
        pending = null
    }

    private inline fun <T> take(block: () -> T): T {
        try {
            return block()
        } catch (e: Exception) {
            // The native take may have popped its head before returning an
            // error. Never skip to a later capture or allow further input.
            takeFailed = true
            throw e
        }
    }

    /**
     * Intake: store every sealed native head in the inbox, oldest first, and
     * only then let the core release it. Needs no cut and never waits on
     * delivery. A physical head is stored with the context kept for its own
     * completion identity (`ShotCompleted.recipe_capture`), whatever order
     * outputs arrived in; a head whose completion hasn't been delivered yet
     * stops intake until it is. Returns how many heads were stored.
     */
    fun intake(contextFor: (UInt) -> RecipePhysicalContext?, consumed: (UInt) -> Unit): Int {
        check(!closed) { "Recipe FIFO is closed" }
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
     * Deliver the oldest inbox entries in order, each through one journal
     * item prepared under this cut. An entry leaves the inbox once its
     * journal item is durable; recovery removed the entry a recovered item
     * names before its effects landed, in the same order. The same retained
     * item is retried after a failure, never prepared twice. An entry whose
     * head the core still holds (its acknowledgement failed) waits: intake
     * acknowledges it again first, so it is never delivered twice.
     */
    fun drain(
        cut: RecipeCaptureCut,
        recovered: RecipeCaptureCut.Receipt?,
        atMs: Long,
        acknowledged: (RecipeCaptureCut.Receipt) -> Unit = {},
        unownedFor: (RecipeOrdinaryShot, RecipeCaptureCut) -> JsonObject = { _, _ -> error("No unowned delivery") },
    ): List<RecipeCaptureCut.Receipt> {
        check(!closed && !takeFailed && keeping == null) { "Recipe FIFO is closed or blocked after an uncertain native take/keep" }
        val done = mutableListOf<RecipeCaptureCut.Receipt>()
        if (recovered != null) {
            val liveHead = pending != null
            acknowledge(recovered)
            if (liveHead) acknowledged(recovered)
            done += recovered
        }
        while (true) {
            val head = pending ?: run {
                val entry = inbox.head() ?: return done
                if (entry.id == core.recipePendingHeadId()) return done
                take {
                    when (entry.kind) {
                        "shot" -> {
                            val ctx = json.decodeFromString(ShotCaptureContext.serializer(),
                                Json.parseToJsonElement(entry.core).jsonObject.getValue("ctx").toString())
                            Pending.Shot(entry, RecipeShotHandoff.fromEntryJson(entry.core),
                                RecipePhysicalContext(ctx, entry.fallbackDoseG, entry.event))
                        }
                        "unowned" -> {
                            val ctx = json.decodeFromString(ShotCaptureContext.serializer(),
                                Json.parseToJsonElement(entry.core).jsonObject.getValue("ctx").toString())
                            val context = RecipePhysicalContext(ctx, entry.fallbackDoseG, entry.event)
                            Pending.Unowned(entry, RecipeOrdinaryShot(recipeEntryUnownedJson(entry.core), context))
                        }
                        "session" -> Pending.Session(entry, atMs)
                        else -> error("Unknown recipe inbox entry")
                    }
                }
            }.also { pending = it }

            // Keep the raw prepared capture even if constructing or writing
            // its journal item fails. A physical preparation consumes its
            // opaque handle's one prepare operation but not its Undo proof.
            val item = head.item ?: when (head) {
                is Pending.Unowned -> {
                    val raw = head.frozen ?: unownedFor(head.shot, cut).toString().also { head.frozen = it }
                    cut.prepareUnowned(Json.parseToJsonElement(raw).jsonObject, head.atMs, head.entry.id)
                }
                is Pending.Shot -> {
                    val raw = head.frozen ?: run {
                        val facts = cut.facts(head.context.fallbackDoseG).toString()
                        try { head.handle.prepareCaptureJson(facts) } catch (e: CremaException) {
                            // The core can't cut it and never will (#1187): set
                            // aside, its shot kept as a plain one.
                            val snapshot = Json.parseToJsonElement(head.handle.snapshotJson()).jsonObject.getValue("shot").jsonObject
                            setAside(cut, head, e, stateOnly = false)
                            head.handle.close()
                            pending = Pending.Unowned(head.entry, RecipeOrdinaryShot(JsonObject(snapshot - "run" - "recipeName").toString(), head.context))
                            continue
                        }
                    }.also { head.frozen = it }
                    cut.prepare(Json.parseToJsonElement(raw).jsonObject, head.atMs, head.entry.id)
                }
                is Pending.Session -> {
                    val raw = head.frozen ?: run {
                        val facts = cut.facts().toString()
                        try { recipeEntrySessionCaptureJson(head.entry.core, facts) } catch (e: CremaException) {
                            setAside(cut, head, e, stateOnly = true)
                            inbox.remove(head.entry.id)
                            pending = null
                            continue
                        }
                    }.also { check(it != "null") { "Recipe session entry has no capture" }; head.frozen = it }
                    cut.prepare(Json.parseToJsonElement(raw).jsonObject, head.atMs, head.entry.id)
                }
            }.also { head.item = it }
            val receipt = cut.commit(item) { inbox.remove(head.entry.id) }
            acknowledge(receipt)
            acknowledged(receipt)
            done += receipt
        }
    }

    private fun setAside(cut: RecipeCaptureCut, head: Pending, e: CremaException, stateOnly: Boolean) = cut.setAside(
        head.entry.id, head.atMs, e.message ?: "Refused", Json.parseToJsonElement(head.entry.raw), stateOnly)

    /** The future UI owner uses the original proof, not a stored row or current bag lookup. */
    fun discardProof(): JsonObject? = undo?.proof.takeIf { canKeepDiscard }

    fun discardSnapshot(): JsonObject? = undo?.handle?.snapshotJson()?.let { Json.parseToJsonElement(it).jsonObject }

    /** Keep the real discard; a successful native call consumes its proof.
     * Retain its result through every fallible local delivery operation. */
    fun keepDiscard(cut: RecipeCaptureCut, recovered: RecipeCaptureCut.Receipt?, monoMs: Long, atMs: Long): Kept {
        check(!closed && !takeFailed && pending == null) { "Recipe FIFO is blocked" }
        val held = keeping ?: run {
            check(canKeepDiscard && recovered == null) { "No acknowledged physical discard" }
            val original = checkNotNull(undo)
            val facts = cut.facts()
            val raw = take { core.recipeKeepDiscardJson(original.handle,
                """{"facts":$facts,"proof":${original.proof},"at":{"monoMs":$monoMs,"wallMs":$atMs}}""") }
            Keeping(original, raw, atMs).also { keeping = it }
        }
        val result = Json.parseToJsonElement(held.raw).jsonObject
        val capture = result.getValue("capture")
        val kept = if (capture != JsonNull) {
            val receipt = if (recovered != null) {
                check(held.item?.sourceId == recovered.item.sourceId) { "Recovered Keep does not match the original result" }
                recovered
            } else {
                val item = held.item ?: cut.prepare(capture.jsonObject, held.atMs).also { held.item = it }
                cut.commit(item)
            }
            check(receipt.abortProof == null)
            Kept(receipt, null)
        } else {
            check(recovered == null)
            Kept(null, cut.keepOrdinaryRaw(result.getValue("ordinaryRowJson").jsonPrimitive.content))
        }
        held.undo.handle.close()
        undo = null
        keeping = null
        return kept
    }

    /** Discard Undo expiry. Never drop a still-unacknowledged pending head. */
    fun expireDiscard() {
        if (keeping != null) return // a destructive Keep cannot be expired mid-delivery
        undo?.handle?.close()
        undo = null
    }

    /** Close only at owner retirement, never as a response to a failed commit. */
    override fun close() {
        closed = true
        (pending as? Pending.Shot)?.handle?.close()
        pending = null
        keeping = null
        expireDiscard()
    }
}
