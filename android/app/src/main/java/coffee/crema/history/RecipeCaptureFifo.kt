package coffee.crema.history

import coffee.crema.core.CremaBridge
import coffee.crema.core.RecipeShotHandoff
import coffee.crema.core.ShotCaptureContext
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject

/** A frozen physical completion context, supplied by the actual completion's owner. */
internal data class RecipePhysicalContext(val shot: ShotCaptureContext, val fallbackDoseG: Float?)

/**
 * Controller-owned local FIFO consumer, dormant until the shell's ordinary input
 * and library mutation gate is active. All methods run in the same exclusive
 * HistoryStore.withRecipeCaptureCut as the underlying native handoffs.
 *
 * Taking a head is destructive in Rust: retain the real handle (or exact
 * session JSON) and prepared item on any failure. Never reconstruct a row,
 * prepare the same handle twice, or advance while an acknowledgement is uncertain.
 */
internal class RecipeCaptureFifo(private val core: CremaBridge, private val json: Json) : AutoCloseable {
    private sealed class Pending(val atMs: Long) {
        var item: RecipeCaptureJournal.Item? = null
        var frozen: String? = null

        class Shot(val handle: RecipeShotHandoff, val context: RecipePhysicalContext) : Pending(context.shot.completedAt)
        class Session(raw: String, atMs: Long) : Pending(atMs) { init { frozen = raw } }
    }

    private data class Undo(val handle: RecipeShotHandoff, val proof: JsonObject)
    private var pending: Pending? = null
    private var undo: Undo? = null
    private var takeFailed = false
    private var closed = false

    /** Undo is only possible with the original, durable ground acknowledgement and live handle. */
    val canKeepDiscard get() = !closed && undo != null && pending == null && !takeFailed && core.recipePendingKind() == null

    private fun acknowledge(receipt: RecipeCaptureCut.Receipt) {
        val held = pending ?: return // recovery after process death cannot synthesize Undo
        check(held.item?.raw == receipt.item.raw) { "Recovered capture does not match the pending FIFO head" }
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
     * Commit the oldest sealed native head first. [nextPhysical] consumes the
     * caller's actual physical-context queue (not a recreated latest snapshot).
     * It is called only when the head is a shot and no retained handle exists.
     */
    fun drain(
        cut: RecipeCaptureCut,
        recovered: RecipeCaptureCut.Receipt?,
        atMs: Long,
        nextPhysical: () -> RecipePhysicalContext?,
    ): List<RecipeCaptureCut.Receipt> {
        check(!closed && !takeFailed) { "Recipe FIFO is closed or blocked after an uncertain native take" }
        val done = mutableListOf<RecipeCaptureCut.Receipt>()
        if (recovered != null) {
            acknowledge(recovered)
            done += recovered
        }
        while (true) {
            val head = pending ?: when (core.recipePendingKind()) {
                null -> break
                "shot" -> {
                    val context = checkNotNull(nextPhysical()) { "Missing physical recipe completion context" }
                    // The context queue has now consumed its corresponding
                    // completion. Refuse to move on even if pre-take validation fails.
                    val handle = take {
                        check(context.shot.replay != true && context.shot.mirrorCopy != true) { "Not a local physical capture" }
                        val raw = json.encodeToString(ShotCaptureContext.serializer(), context.shot)
                        checkNotNull(core.recipeTakeShotJson(raw)) { "Recipe shot head changed" }
                    }
                    Pending.Shot(handle, context)
                }
                "session" -> {
                    val facts = cut.facts()
                    val raw = take { core.recipeTakeSessionJson(facts.toString()).also { check(it != "null") { "Recipe session head changed" } } }
                    Pending.Session(raw, atMs)
                }
                else -> error("Unknown native recipe FIFO head")
            }.also { pending = it }

            // Keep the raw prepared capture even if constructing or writing
            // its journal item fails. A physical preparation consumes its
            // opaque handle's one prepare operation but not its Undo proof.
            val item = head.item ?: run {
                val raw = head.frozen ?: (head as Pending.Shot).handle.prepareCaptureJson(
                    cut.facts(head.context.fallbackDoseG).toString(),
                ).also { head.frozen = it }
                cut.prepare(Json.parseToJsonElement(raw).jsonObject, head.atMs).also { head.item = it }
            }
            val receipt = cut.commit(item)
            acknowledge(receipt)
            done += receipt
        }
        return done
    }

    /** The future UI owner uses the original proof, not a stored row or current bag lookup. */
    fun discardProof(): JsonObject? = undo?.proof.takeIf { canKeepDiscard }

    /** Discard Undo expiry. Never drop a still-unacknowledged pending head. */
    fun expireDiscard() {
        undo?.handle?.close()
        undo = null
    }

    /** Close only at owner retirement, never as a response to a failed commit. */
    override fun close() {
        closed = true
        (pending as? Pending.Shot)?.handle?.close()
        pending = null
        expireDiscard()
    }
}
