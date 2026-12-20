package coffee.crema.history

import coffee.crema.beans.LibraryStore
import coffee.crema.core.HistoryApplied
import coffee.crema.core.HistoryRowIn
import coffee.crema.core.shotSummary
import coffee.crema.persist.SafeFile
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.float
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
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

/** Envelope identities: a recipe capture, or an unowned shot's row + debit. */
internal const val RECIPE_CAPTURE_TAB = "android-recipe:"
internal const val RECIPE_UNOWNED_TAB = "android-unowned:"

/** The payload key of a complete envelope of either kind, or null. */
private fun envelopeKind(envelope: JsonObject): String? {
    val tab = (envelope["tab"] as? JsonPrimitive)?.takeIf { it.isString }?.content ?: return null
    val key = when {
        tab.startsWith(RECIPE_CAPTURE_TAB) -> "capture"
        tab.startsWith(RECIPE_UNOWNED_TAB) -> "unowned"
        else -> return null
    }
    return key.takeIf { envelope.keys == setOf("tab", "seq", "atMs", key) && envelope[key] is JsonObject }
}

/**
 * The one reader of a journal file, primary or staged, by one classification:
 *
 * - missing: absent.
 * - exists but can't be read (any other I/O error): throws, so writers stay
 *   fenced and nothing overwrites the file.
 * - incomplete from a torn write: ignored as absent. Only
 *   [RecipeCaptureJournal.persist] writes these files: the staged copy in
 *   full and synced before its rename, so an interrupted staged write was
 *   never acknowledged as durable (the shell still retains its item, or died
 *   holding it) and is no receipt; the next persist replaces it. The primary
 *   appears only by renaming a whole synced copy, so it is never torn
 *   ([tearable] false): bytes there that don't decode or parse are
 *   corruption, not a torn write, and throw like an unreadable file.
 * - parses but is not a prepared envelope: corruption either way; throws.
 */
internal fun readRecipeReceipt(path: File, tearable: Boolean): String? {
    val bytes = try {
        Files.readAllBytes(path.toPath())
    } catch (_: NoSuchFileException) {
        return null
    }
    val envelope = runCatching {
        val raw = Charsets.UTF_8.newDecoder().decode(ByteBuffer.wrap(bytes)).toString()
        raw to Json.parseToJsonElement(raw)
    }.getOrElse { e ->
        if (tearable) return null
        throw IllegalStateException("Corrupt recipe journal ${path.name}", e)
    }
    check(envelope.second is JsonObject && envelopeKind(envelope.second as JsonObject) != null) { "Unrecognized recipe journal ${path.name}" }
    return envelope.first
}

/**
 * An unowned delivery's row, read one way everywhere: a string is the
 * native row; JSON null (an aborted or Undo-offered shot) or no key means
 * no row. `JsonNull` is itself a `JsonPrimitive`, so `content` alone
 * would read the text "null" as a row.
 */
internal fun unownedRow(unowned: JsonObject): String? = when (val row = unowned["rowJson"]) {
    null, JsonNull -> null
    is JsonPrimitive -> { check(row.isString) { "Unowned row is not a native row" }; row.content }
    else -> error("Unowned row is not a native row")
}

internal fun readRecipeStaged(file: File): String? = readRecipeReceipt(recipeJournalStaged(file), tearable = true)

private fun readRecipeJournalPrimary(file: File): String? = readRecipeReceipt(file, tearable = false)

/** A capture is pending: the primary, or a complete staged copy whose rename
 * failed. Either fences ordinary writers until recovery delivers it. */
internal fun recipeJournalPending(file: File): Boolean = readRecipeJournalPrimary(file) != null || readRecipeStaged(file) != null

/**
 * The one writer fence (#1040 review 2): a local recipe capture is pending
 * while its journal holds an item, its inbox holds a completion, or the core
 * still holds a head not yet stored ([headPending], #1047 R2). Ordinary
 * writers wait for all three; an unreadable one counts as pending.
 */
internal fun recipeCapturePending(filesDir: File, headPending: () -> Boolean = { false }): Boolean = runCatching {
    headPending() ||
    recipeJournalPending(File(filesDir, RecipeCaptureJournal.FILE_NAME)) ||
        RecipeCaptureInbox.pending(File(filesDir, RecipeCaptureInbox.DIR_NAME))
}.getOrDefault(true)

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
        /** An unowned shot's ordinary row and debit, not a native recipe capture. */
        val unowned get() = envelope.getValue("tab").jsonPrimitive.content.startsWith(RECIPE_UNOWNED_TAB)
        val capture get() = envelope.getValue("capture").jsonObject
        val ordinary get() = envelope.getValue("unowned").jsonObject
        /** The inbox entry (or other source) this item was prepared from. */
        val sourceId: String get() = envelope.getValue("tab").jsonPrimitive.content.substringAfter(':')
    }

    private val staged = recipeJournalStaged(file)

    fun read(): Item? {
        readRecipeJournalPrimary(file)?.let { return Item(it) }
        val raw = readRecipeStaged(file) ?: return null
        promote()
        return Item(checkNotNull(readRecipeJournalPrimary(file)).also { check(it == raw) { "Recipe journal changed while promoting" } })
    }

    private fun promote() {
        SafeFile.beforeRename(staged)
        if (!staged.renameTo(file)) throw IOException("couldn't rename ${staged.name} over ${file.name}")
    }

    /** The caller keeps this immutable identity even if the first file write fails. */
    fun prepare(capture: JsonObject, atMs: Long, sourceId: String = UUID.randomUUID().toString()): Item =
        envelope(RECIPE_CAPTURE_TAB, "capture", capture, atMs, sourceId)

    /** An unowned shot's exact row and debit, delivered by [RecipeCaptureCut]. */
    fun prepareUnowned(unowned: JsonObject, atMs: Long, sourceId: String): Item =
        envelope(RECIPE_UNOWNED_TAB, "unowned", unowned, atMs, sourceId)

    private fun envelope(tab: String, key: String, payload: JsonObject, atMs: Long, sourceId: String): Item {
        check(read() == null) { "A recipe capture is already pending" }
        val envelope = buildJsonObject {
            // Dedicated identity per capture: its inbox entry's id when it
            // has one. No ordinary history writer can consume its sequence.
            put("tab", "$tab$sourceId")
            put("seq", 1)
            put("atMs", atMs)
            put(key, payload)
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
        writeStaged(item)
        promote()
        return item
    }

    /** The store refused [item] (#1187): its plain shot takes its place in
     * one rename, so a kill leaves one or the other, never neither. The same
     * from that shot, once it has landed, to the capture's next one. */
    fun replace(item: Item, payload: JsonObject): Item {
        check(read()?.raw == item.raw) { "Recipe journal changed before its replacement" }
        val next = Item(buildJsonObject {
            put("tab", "$RECIPE_UNOWNED_TAB${item.sourceId}")
            put("seq", if (item.unowned) item.envelope.getValue("seq").jsonPrimitive.int + 1 else 1)
            put("atMs", item.envelope.getValue("atMs"))
            put("unowned", payload)
        }.toString())
        writeStaged(next)
        promote()
        return next
    }

    private val aside = File(file.parentFile, REFUSED_NAME)

    /**
     * Keep a refused entry as it was, for a report (#1187): nothing reads it
     * back or waits on it. Past [REFUSED_LIMIT] the oldest one goes, first of
     * those that held only the session's state: a refused state can be
     * refused again at every cup change.
     */
    fun setAside(id: String, atMs: Long, reason: String, entry: JsonElement, stateOnly: Boolean) {
        val kept = runCatching { Json.parseToJsonElement(aside.readText()).jsonArray }.getOrNull().orEmpty()
            .filterTo(mutableListOf()) { (it as? JsonObject)?.get("id") != JsonPrimitive(id) }
        while (kept.size >= REFUSED_LIMIT) {
            kept.removeAt(kept.indexOfFirst { (it as? JsonObject)?.get("stateOnly") == JsonPrimitive(true) }.coerceAtLeast(0))
        }
        val added = buildJsonObject {
            put("id", id)
            put("at", atMs)
            put("reason", reason)
            put("stateOnly", stateOnly)
            put("entry", entry)
        }
        SafeFile.writeBytes(aside, JsonArray(kept + added).toString().toByteArray(Charsets.UTF_8))
    }

    private fun writeStaged(item: Item) = FileOutputStream(staged).use { out ->
        out.write(item.raw.toByteArray(Charsets.UTF_8))
        out.flush()
        out.fd.sync()
    }

    fun retire(item: Item) {
        check(read()?.raw == item.raw) { "Recipe journal changed before retirement" }
        // First a replacement whose rename failed: promoted later, it would
        // deliver the retired shot again.
        Files.deleteIfExists(staged.toPath())
        Files.delete(file.toPath())
        check(read() == null) { "Recipe journal could not be retired" }
    }

    companion object {
        const val FILE_NAME = "recipeCapturePending.json"
        /** The refused entries set aside. */
        const val REFUSED_NAME = "recipeCaptureRefused.json"
        /** How many of them are kept. */
        const val REFUSED_LIMIT = 20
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
    private val onRefused: (String) -> Unit = {},
) {
    companion object {
        /** Test seam: the store's refusal of the next apply, with this reason. */
        @androidx.annotation.VisibleForTesting
        @Volatile internal var refuseForTest: () -> String? = { null }
    }

    private fun decode(raw: String) = Json.parseToJsonElement(raw)
    private fun state(raw: String): JsonObject = decode(raw).jsonObject
    private fun JsonObject.kind() = getValue("state").jsonPrimitive.content
    private fun blocked(result: JsonObject): Nothing = error(
        "Recipe capture blocked: ${result["reason"]?.jsonPrimitive?.content ?: "unknown result"}",
    )

    /**
     * A durable acknowledgement, including exact proof to retain with an abort
     * handle. [refused]: the store refused the capture (#1187). It is set
     * aside, the old checkpoint stands, and [item] is its plain shot's
     * delivery when it held one. Either keeps the capture's `sourceId`.
     */
    data class Receipt(val item: RecipeCaptureJournal.Item, val abortProof: JsonObject?, val refused: String? = null)

    /** Recovery always uses the original stored RPC identity and the current
     * durable library cut, and the same steps as [commit]: [onDurable] (the
     * inbox entry the item was cut from goes) before any effect lands or the
     * journal retires (#1040 review 1). */
    fun recover(onDurable: (RecipeCaptureJournal.Item) -> Unit = {}): Receipt? =
        journal.read()?.also(onDurable)?.let(::finish)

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

    /** A capture prepared from inbox entry [sourceId]: its journal item names it. */
    fun prepare(capture: JsonObject, atMs: Long, sourceId: String): RecipeCaptureJournal.Item =
        journal.prepare(capture, atMs, sourceId)

    /** An unowned shot's frozen delivery: `rowJson` (the exact native row, or
     * null when none is recorded) and `debit` (the exact bag update, or null).
     * Other keys are the caller's own presentation facts. Retain the item
     * through every failure, like a capture's. */
    fun prepareUnowned(unowned: JsonObject, atMs: Long, sourceId: String): RecipeCaptureJournal.Item {
        unownedRow(unowned)?.let(::checkOrdinaryRow)
        (unowned["debit"] as? JsonObject)?.let(library::checkUnownedDebit)
        return journal.prepareUnowned(unowned, atMs, sourceId)
    }

    /** [onDurable] runs once the item is durable, before any effect lands:
     * the inbox entry it was prepared from goes then, never earlier. */
    fun commit(item: RecipeCaptureJournal.Item, onDurable: (RecipeCaptureJournal.Item) -> Unit = {}): Receipt =
        finish(journal.persist(item).also(onDurable))

    /** A stale keep is a raw ordinary row, never a new ground effect. The
     * caller retains these exact bytes until success, including lost replies. */
    fun keepOrdinaryRaw(raw: String): String {
        check(journal.read() == null) { "Recover the recipe capture before keeping a discarded shot" }
        return landOrdinaryRow(raw)
    }

    private fun checkOrdinaryRow(raw: String): String {
        val row = state(raw)
        check(isNativeRow(row) && row["run"].let { it == null || it == JsonNull }) { "Ordinary row has recipe ownership" }
        shotSummary(raw) // validate the native row, not the Android projection
        return row.getValue("id").jsonPrimitive.content
    }

    /** The exact raw ordinary row, idempotently: already there is success. */
    private fun landOrdinaryRow(raw: String): String {
        val id = checkOrdinaryRow(raw)
        fun actual() = db.now { it.get(listOf(id)) }.firstOrNull()?.rowJson
        val before = actual()
        if (before == null) {
            check(db.now { it.syncProjection() }.rows.none { it.id == id }) { "Ordinary row collides with a hidden row" }
            db.now { it.upsert(listOf(HistoryRowIn(raw, null, false))) }
        } else check(before == raw) { "Ordinary row collides with another row" }
        check(actual() == raw) { "Ordinary row did not land exactly" }
        onOrdinaryRow(id)
        return id
    }

    /** An unowned shot: its debit, then its row, then retirement. Each step
     * is idempotent, so recovery replays the same item to completion. A
     * refused capture's other shots ("then") follow one by one, each in the
     * journal in its turn: the next one's debit starts where this one's ends. */
    private fun finishUnowned(first: RecipeCaptureJournal.Item): Receipt {
        var item = first
        while (true) {
            val unowned = item.ordinary
            (unowned["debit"] as? JsonObject)?.let { library.applyUnownedDebit(it, item.envelope.getValue("atMs").jsonPrimitive.content.toLong()) }
            unownedRow(unowned)?.let(::landOrdinaryRow)
            val rest = (unowned["then"] as? JsonArray).orEmpty()
            if (rest.isEmpty()) break
            item = journal.replace(item, plainDelivery(ownDebit(rest.first().jsonObject), rest.drop(1), unowned["present"] ?: JsonNull))
        }
        journal.retire(item)
        return Receipt(item, null).also(onReceipt)
    }

    private fun plainDelivery(part: JsonObject, rest: List<JsonElement>, present: JsonElement) = buildJsonObject {
        put("rowJson", part["rowJson"] ?: JsonNull)
        put("debit", part["debit"] ?: JsonNull)
        put("present", present)
        if (rest.isNotEmpty()) put("then", JsonArray(rest))
    }

    /** A refused capture's shot with its debit, as long as its bag still
     * stands where the debit found it. The journal fences the bag since the
     * capture was frozen; one that changed all the same keeps its weight, and
     * the shot is kept as one nothing was taken for. */
    private fun ownDebit(part: JsonObject): JsonObject {
        val debit = part["debit"] as? JsonObject ?: return part
        if (runCatching { library.checkUnownedDebit(debit) }.isSuccess) return part
        onRefused("Recipe shot saved without its bag update: the bag's weight had changed")
        return buildJsonObject {
            put("rowJson", unownedRow(part)?.let { JsonPrimitive(JsonObject(state(it) + ("bagDebit" to JsonPrimitive(0))).toString()) } ?: JsonNull)
            put("debit", JsonNull)
        }
    }

    /** An entry no capture can be made of, kept as it was. */
    fun setAside(id: String, atMs: Long, reason: String, entry: JsonElement, stateOnly: Boolean) {
        journal.setAside(id, atMs, reason, entry, stateOnly)
        onRefused("Recipe capture refused: $reason")
    }

    /**
     * The store's definite no (#1187): the capture is set aside, never
     * deleted, and each shot it holds lands as a plain one, through the
     * unowned envelope that replaces it in the journal. Waiting on it would
     * keep every later shot out of history.
     */
    private fun setAside(item: RecipeCaptureJournal.Item, reason: String): Receipt {
        val plain = state(db.now { it.recipeCapturePlain(item.raw) })
        val parts = plain.getValue("parts").jsonArray
        val leftOut = plain.getValue("leftOut").jsonArray.map { it.jsonPrimitive.content }
        val aborted = (item.capture["aborted_ground"] as? JsonObject)?.get("shotJson")?.jsonPrimitive?.content
        setAside(item.envelope.getValue("tab").jsonPrimitive.content, item.envelope.getValue("atMs").jsonPrimitive.content.toLong(),
            reason, item.envelope, stateOnly = parts.isEmpty() && leftOut.isEmpty() && aborted == null)
        leftOut.forEach(onRefused)
        if (parts.isEmpty() && aborted == null) {
            journal.retire(item)
            return Receipt(item, null, reason)
        }
        val first = ownDebit(parts.firstOrNull()?.jsonObject ?: JsonObject(emptyMap()))
        val row = unownedRow(first)
        val debit = first["debit"] as? JsonObject
        // A hand brew's own screen has shown it; a shot presents as any plain one.
        val shot = row?.takeIf { state(it)["brewMethod"].let { m -> m == null || m == JsonNull } } ?: aborted
        val next = journal.replace(item, plainDelivery(first, parts.drop(1), shot?.let {
            buildJsonObject {
                put("shotJson", it)
                put("disposition", if (row == null) "DiscardAborted" else "Record")
                put("doseG", (item.capture["component_debit"] as? JsonObject ?: (item.capture["aborted_ground"] as? JsonObject)?.get("plan") as? JsonObject)?.get("doseG") ?: JsonNull)
                put("emptied", debit != null && debit.getValue("before").jsonPrimitive.float > 0f && debit.getValue("remaining").jsonPrimitive.float <= 0f)
            }
        } ?: JsonNull))
        return finishUnowned(next).copy(refused = reason)
    }

    private fun finish(item: RecipeCaptureJournal.Item): Receipt {
        if (item.unowned) return finishUnowned(item)
        fun delivery() = state(db.now { it.recipeCaptureDelivery(item.raw) })
        var result = delivery()
        // Refused before, perhaps by an older version (#1187): the store gives
        // its sequence back only when its receipt proves the item never landed.
        if (result.kind() == "blocked" && db.now { it.recipeCaptureGiveBack(item.raw) }) result = delivery()
        if (result.kind() == "ready") {
            // A lost reply or a refusal is not evidence of commit. Leave the
            // item intact on exception; recovery queries delivery again.
            val applied = refuseForTest()?.let { HistoryApplied.Refused(it) } ?: db.now { it.recipeCaptureApply(item.raw) }
            if (applied is HistoryApplied.Refused) return setAside(item, applied.reason)
            result = delivery()
        }
        if (result.kind() == "refused") return setAside(item, result.getValue("reason").jsonPrimitive.content)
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
