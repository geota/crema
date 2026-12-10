package coffee.crema.history

import coffee.crema.beans.LibraryStore
import coffee.crema.core.HistoryRowIn
import coffee.crema.core.shotSummary
import coffee.crema.persist.SafeFile
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.nio.ByteBuffer
import java.nio.file.Files
import java.nio.file.NoSuchFileException
import java.util.UUID

/** Unlike a normal store load, a receipt must never be recreated from backup or quarantine. */
internal fun readRecipePrimary(file: File): String? = try {
    Charsets.UTF_8.newDecoder().decode(ByteBuffer.wrap(Files.readAllBytes(file.toPath()))).toString()
} catch (_: NoSuchFileException) {
    null
}

/** The journal's staged copy: written and synced in full before its rename. */
internal fun recipeJournalStaged(file: File) = File(file.parentFile, "${file.name}.tmp")

/** A complete staged item, or null for none, a torn write, or anything that
 * is not exactly a prepared envelope (it was never durable as a whole). */
internal fun readRecipeStaged(file: File): String? {
    val raw = runCatching { readRecipePrimary(recipeJournalStaged(file)) }.getOrNull() ?: return null
    val envelope = runCatching { Json.parseToJsonElement(raw).jsonObject }.getOrNull() ?: return null
    val tab = (envelope["tab"] as? JsonPrimitive)?.takeIf { it.isString }?.content
    val complete = tab?.startsWith("android-recipe:") == true && envelope.keys == setOf("tab", "seq", "atMs", "capture") &&
        envelope["capture"] is JsonObject
    return raw.takeIf { complete }
}

/** A capture is pending: the primary, or a complete staged copy whose rename
 * failed. Either fences ordinary writers until recovery delivers it. */
internal fun recipeJournalPending(file: File): Boolean = readRecipePrimary(file) != null || readRecipeStaged(file) != null

/**
 * The renamed primary is the delivered item. A prepared item is first written
 * and synced in full to its staged copy, so a failed rename — after the
 * native head was destructively taken — still leaves it durable: [read]
 * promotes a complete staged copy to the primary, in this process or after a
 * kill. A torn staged write was never durable and is not a receipt.
 */
internal class RecipeCaptureJournal(private val file: File) {
    class Item(val raw: String) {
        val envelope = Json.parseToJsonElement(raw).jsonObject
        val capture get() = envelope.getValue("capture").jsonObject
    }

    private val staged = recipeJournalStaged(file)

    fun read(): Item? {
        readRecipePrimary(file)?.let { return Item(it) }
        val raw = readRecipeStaged(file) ?: return null
        promote()
        return Item(checkNotNull(readRecipePrimary(file)).also { check(it == raw) { "Recipe journal changed while promoting" } })
    }

    private fun promote() {
        SafeFile.beforeRename(staged)
        if (!staged.renameTo(file)) throw IOException("couldn't rename ${staged.name} over ${file.name}")
    }

    /** The caller keeps this immutable identity even if the first file write fails. */
    fun prepare(capture: JsonObject, atMs: Long): Item {
        check(read() == null) { "A recipe capture is already pending" }
        val envelope = buildJsonObject {
            // Dedicated identity per capture. No ordinary history writer can consume its sequence.
            put("tab", "android-recipe:${UUID.randomUUID()}")
            put("seq", 1)
            put("atMs", atMs)
            put("capture", capture)
        }
        return Item(envelope.toString())
    }

    fun persist(item: Item): Item {
        val existing = read()
        if (existing != null) {
            check(existing.raw == item.raw) { "A different recipe capture is already pending" }
            return existing
        }
        // Durable before the rename can fail: never delete this copy on error.
        FileOutputStream(staged).use { out ->
            out.write(item.raw.toByteArray(Charsets.UTF_8))
            out.flush()
            out.fd.sync()
        }
        promote()
        return item
    }

    fun retire(item: Item) {
        check(read()?.raw == item.raw) { "Recipe journal changed before retirement" }
        Files.delete(file.toPath())
        check(read() == null) { "Recipe journal could not be retired" }
    }

    companion object {
        const val FILE_NAME = "recipeCapturePending.json"
    }
}

/**
 * Staged native receipt coordinator. The caller must hold the history writer
 * gate as well as LibraryStore's capture cut, from recovery through any new
 * input and its acknowledgement. No ordinary shot/legacy runner hooks call
 * this yet: the UI writer gate and native row/side-series reader must first
 * be compatible. This class never emits machine commands or recreates rows.
 */
internal class RecipeCaptureCut(
    private val db: HistoryDbBridge,
    private val journal: RecipeCaptureJournal,
    private val library: LibraryStore.RecipeCut,
    private val onReceipt: (Receipt) -> Unit = {},
    private val onOrdinaryRow: (String) -> Unit = {},
) {
    private fun decode(raw: String) = Json.parseToJsonElement(raw)
    private fun state(raw: String): JsonObject = decode(raw).jsonObject
    private fun JsonObject.kind() = getValue("state").jsonPrimitive.content
    private fun blocked(result: JsonObject): Nothing = error(
        "Recipe capture blocked: ${result["reason"]?.jsonPrimitive?.content ?: "unknown result"}",
    )

    /** A durable acknowledgement, including exact proof to retain with an abort handle. */
    data class Receipt(val item: RecipeCaptureJournal.Item, val abortProof: JsonObject?)

    /** Recovery always uses the original stored RPC identity and the current durable library cut. */
    fun recover(): Receipt? = journal.read()?.let(::finish)

    fun flushBeforeCapture(snapshot: LibraryStore.Snapshot, admitted: (LibraryStore.Snapshot) -> Unit) =
        library.flushBeforeCapture(snapshot, admitted)
    fun librarySnapshot(): LibraryStore.Snapshot = library.snapshot()

    /** Exact authority + checkpoint, never an inferred predecessor or portable record. */
    fun facts(fallbackDoseG: Float? = null): JsonObject {
        check(journal.read() == null) { "Recover the pending recipe capture first" }
        val authority = decode(db.now { it.recipeCaptureAuthority() })
        val checkpoint = decode(db.now { it.recipeCaptureCheckpoint() })
        return buildJsonObject {
            put("authority", authority)
            put("expected", if (checkpoint == JsonNull) JsonNull else checkpoint.jsonObject.getValue("stamp"))
            put("marker", library.marker ?: JsonNull)
            put("bags", library.bags())
            put("fallbackDoseG", fallbackDoseG?.let(::JsonPrimitive) ?: JsonNull)
        }
    }

    /** Exact canonical linked-group evidence from the same authority cut. */
    fun groupEvidence(): kotlinx.serialization.json.JsonElement {
        check(journal.read() == null) { "Recover the pending recipe capture first" }
        return decode(db.now { it.recipeCaptureGroupEvidence() })
    }

    fun checkpoint(): JsonObject? {
        check(journal.read() == null) { "Recover the pending recipe capture first" }
        val checkpoint = decode(db.now { it.recipeCaptureCheckpoint() })
        return if (checkpoint == JsonNull) null else checkpoint.jsonObject
    }

    /** The caller freezes the actual capture once under this cut and retains the
     * item (and physical handle, if any) until journal persistence succeeds. */
    fun prepare(capture: JsonObject, atMs: Long): RecipeCaptureJournal.Item = journal.prepare(capture, atMs)

    fun commit(item: RecipeCaptureJournal.Item): Receipt = finish(journal.persist(item))

    /** A stale keep is a raw ordinary row, never a new ground effect. The
     * caller retains these exact bytes until success, including lost replies. */
    fun keepOrdinaryRaw(raw: String): String {
        check(journal.read() == null) { "Recover the recipe capture before keeping a discarded shot" }
        val row = state(raw)
        check(isNativeRow(row) && row["run"].let { it == null || it == JsonNull }) { "Stale keep has recipe ownership" }
        shotSummary(raw) // validate the native row, not the Android projection
        val id = row.getValue("id").jsonPrimitive.content
        fun actual() = db.now { it.get(listOf(id)) }.firstOrNull()?.rowJson
        val before = actual()
        if (before == null) {
            check(db.now { it.syncProjection() }.rows.none { it.id == id }) { "Stale keep collides with a hidden row" }
            db.now { it.upsert(listOf(HistoryRowIn(raw, null, false))) }
        } else check(before == raw) { "Stale keep collides with another row" }
        check(actual() == raw) { "Stale keep did not land its exact row" }
        onOrdinaryRow(id)
        return id
    }

    private fun finish(item: RecipeCaptureJournal.Item): Receipt {
        fun delivery() = state(db.now { it.recipeCaptureDelivery(item.raw) })
        var result = delivery()
        if (result.kind() == "ready") {
            // A lost reply or a refusal is not evidence of commit. Leave the
            // item intact on exception; recovery queries delivery again.
            db.now { it.recipeCaptureApply(item.raw) }
            result = delivery()
        }
        if (result.kind() != "committed") blocked(result)

        val effects = buildJsonObject {
            put("item", item.envelope)
            put("marker", library.marker ?: JsonNull)
            put("bags", library.bags())
        }
        val plan = state(db.now { it.recipeCaptureEffects(effects.toString()) })
        when (plan.kind()) {
            "apply" -> library.apply(plan, item.envelope.getValue("atMs").jsonPrimitive.content.toLong())
            "alreadyApplied", "noChange" -> Unit
            else -> blocked(plan)
        }

        val abort = item.capture["aborted_ground"]?.let { it != JsonNull } == true
        val proof = if (abort) {
            check(plan.kind() != "noChange") { "Missing physical abort acknowledgement" }
            val marker = checkNotNull(library.marker) { "Missing durable physical abort marker" }
            val ack = buildJsonObject {
                put("item", item.envelope)
                put("marker", marker)
            }
            db.now { it.recipeCaptureAckGround(ack.toString()) }
            marker
        } else null
        journal.retire(item)
        return Receipt(item, proof).also(onReceipt)
    }
}
