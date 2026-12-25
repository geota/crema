package coffee.crema.history

import coffee.crema.beans.LibraryStore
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
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.floatOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import java.io.File
import java.nio.ByteBuffer
import java.nio.file.Files
import java.nio.file.NoSuchFileException

/** Unlike a normal store load, a receipt must never be recreated from backup or quarantine. */
internal fun readRecipePrimary(file: File): String? = try {
    Charsets.UTF_8.newDecoder().decode(ByteBuffer.wrap(Files.readAllBytes(file.toPath()))).toString()
} catch (_: NoSuchFileException) {
    null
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

/**
 * The one writer fence (#1040 review 2): a recipe change is pending while
 * the inbox holds one, the core still holds a head not yet stored
 * ([headPending], #1047 R2), or an older version's journal is still on disk
 * (boot moves it into the inbox). Ordinary writers wait for all of them; an
 * unreadable one counts as pending.
 */
internal fun recipeCapturePending(filesDir: File, headPending: () -> Boolean = { false }): Boolean = runCatching {
    headPending() ||
        RecipeCaptureInbox.pending(File(filesDir, RecipeCaptureInbox.DIR_NAME)) ||
        LegacyRecipeJournal.pending(filesDir)
}.getOrDefault(true)

/**
 * The one-item journal older versions delivered through (X66 removed it).
 * One left by a kill holds a capture not yet written, or written with its
 * effects not yet settled: boot moves it to the head of the inbox, ahead of
 * every entry there (it was taken from the inbox before them), and the
 * numbered path writes it like any other.
 */
internal object LegacyRecipeJournal {
    const val FILE_NAME = "recipeCapturePending.json"

    private fun primary(filesDir: File) = File(filesDir, FILE_NAME)
    private fun staged(filesDir: File) = File(filesDir, "$FILE_NAME.tmp")

    fun pending(filesDir: File): Boolean = primary(filesDir).exists() || staged(filesDir).exists()

    /**
     * Its envelope (`{tab, seq, atMs, capture | unowned}`): the primary,
     * else a complete staged copy. A torn staged copy was never durable and
     * is none; a primary that doesn't parse is corruption and throws.
     */
    fun read(filesDir: File): JsonObject? {
        readRecipePrimary(primary(filesDir))?.let { raw ->
            return runCatching { Json.parseToJsonElement(raw).jsonObject }
                .getOrElse { throw IllegalStateException("Corrupt recipe journal $FILE_NAME", it) }
        }
        val raw = readRecipePrimary(staged(filesDir)) ?: return null
        return runCatching { Json.parseToJsonElement(raw).jsonObject }.getOrNull()
    }

    fun remove(filesDir: File) {
        Files.deleteIfExists(staged(filesDir).toPath())
        Files.deleteIfExists(primary(filesDir).toPath())
    }
}

/**
 * Writes numbered recipe entries (X66) under one exclusive cut: the history
 * authority and the library's primary file. The consumer writes its inbox
 * head only, then removes it before the next (PR 1's consumer contract).
 * What an entry takes from a bag is in the write's own transaction (X70);
 * the library gets a copy ([onBags]). This class never emits machine commands.
 */
internal class RecipeEntryCut(
    private val db: HistoryDbBridge,
    private val library: LibraryStore.RecipeCut,
    private val refusedFile: File,
    private val onReceipt: (Receipt) -> Unit = {},
    private val onOrdinaryRow: (String) -> Unit = {},
    private val onRefused: (String) -> Unit = {},
    /** The store set a change aside for good: `{commit, plain}`, for the core's `recipe_refused_line`. */
    private val onSetAside: (JsonObject) -> Unit = {},
    /** What a write did to the bags' weights. */
    private val onBags: (BagMoves) -> Unit = {},
) {
    /**
     * A head written. [capture]: its commit, as written; or
     * [unowned]: a shot with no recipe, its row (an unowned shot,
     * or a set-aside's plain shot), with its `present` facts. [abortProof]:
     * a spent ground's proof, for Undo. [refused]: the store set
     * it aside (#1187) or it belonged to a history that is gone.
     */
    data class Receipt(
        val capture: JsonObject? = null,
        val unowned: JsonObject? = null,
        val abortProof: JsonObject? = null,
        val refused: String? = null,
    )

    companion object {
        /** The refused entries set aside, for a report (#1187). */
        const val REFUSED_NAME = "recipeCaptureRefused.json"
        /** How many of them are kept. */
        const val REFUSED_LIMIT = 20

        /** Test seam: true makes the store refuse this commit (its close can't
         * be read), so it is set aside with its plain rows, as a real refusal
         * is: the store sees those bytes throughout, again after a kill. A
         * throw fails the write. */
        @androidx.annotation.VisibleForTesting
        @Volatile internal var refuseForTest: (JsonObject) -> Boolean = { false }
    }

    private fun decode(raw: String) = Json.parseToJsonElement(raw)
    private fun state(raw: String): JsonObject = decode(raw).jsonObject
    private fun JsonObject.kind() = getValue("state").jsonPrimitive.content
    private fun blocked(result: JsonObject): Nothing = error(
        "Recipe capture blocked: ${result["reason"]?.jsonPrimitive?.content ?: "unknown result"}",
    )

    fun flushBeforeCapture(snapshot: LibraryStore.Snapshot, admitted: (LibraryStore.Snapshot) -> Unit) =
        library.flushBeforeCapture(snapshot, admitted)
    /** The bags as history.db has them. */
    fun bags(): List<coffee.crema.core.HistoryBag> = db.now { it.bags() }?.bags.orEmpty()

    fun librarySnapshot(): LibraryStore.Snapshot = library.snapshot()

    /**
     * The facts for building an entry's commit: the bags as history.db has
     * them, and the completion's frozen fallback dose. An entry an older
     * version queued has no number: it is numbered now, from the store's
     * own authority and checkpoint, as that version did ([numbered] false).
     */
    fun facts(fallbackDoseG: Float? = null, numbered: Boolean = true): JsonObject = buildJsonObject {
        if (!numbered) {
            val checkpoint = decode(db.now { it.recipeCaptureCheckpoint() })
            put("authority", decode(db.now { it.recipeCaptureAuthority() }))
            put("expected", if (checkpoint == JsonNull) JsonNull else checkpoint.jsonObject.getValue("stamp"))
        }
        put("marker", JsonNull)
        put("bags", JsonArray(bags().map { bag ->
            buildJsonObject {
                put("beanId", bag.beanId)
                put("weight", buildJsonObject { put("remaining", bag.remaining); put("bagSize", bag.bagSize) })
            }
        }))
        put("fallbackDoseG", fallbackDoseG?.let(::JsonPrimitive) ?: JsonNull)
    }

    /** The store's identity and its last checkpoint (or JSON null): what the route opens from. */
    fun route(): Pair<JsonElement, JsonElement> =
        decode(db.now { it.recipeCaptureAuthority() }) to decode(db.now { it.recipeCaptureCheckpoint() })

    /**
     * Write [commit], with what it takes from a bag and a spent ground's
     * proof, in one transaction. Idempotent: a head delivered again after a
     * kill is found written. [record] stores a set-aside's plain shots with
     * the head, so one that comes again presents the same. Null: its plan for
     * a bag was worked out from another weight, and nothing was written.
     */
    fun write(commit: JsonObject, record: (JsonObject) -> Unit): Receipt? {
        val sent = if (refuseForTest(commit)) JsonObject(commit + ("closed_run_json" to JsonPrimitive("{}"))) else commit
        val answer = state(db.now { it.recipeEntryTake(sent.toString()) })
        if (answer.kind() == "planAgain") return null
        onBags(BagMoves.of(answer.getValue("bags").jsonObject))
        val result = answer.getValue("write").jsonObject
        // Its answer was lost once: the weights are as that write left them.
        if (result.kind() == "alreadyWritten") onBags(BagMoves(bags().map { it.toSet() }, emptyList()))
        return when (result.kind()) {
            "written", "alreadyWritten" ->
                Receipt(capture = commit, abortProof = answer["ground"] as? JsonObject).also(onReceipt)
            "setAside" -> {
                val plain = plainDelivery(commit, result.getValue("plain").jsonObject, result.getValue("reason").jsonPrimitive.content)
                record(plain)
                landPlain(plain)
            }
            "discarded" -> {
                // A history that is gone: nothing of it is kept (X66 item 8).
                onRefused("Recipe change from a history that is gone was discarded")
                Receipt(capture = commit, refused = "discarded")
            }
            else -> blocked(result)
        }
    }

    /**
     * A set-aside entry's plain shots: the store already wrote their rows,
     * and took what they used. Recorded for a report, with what was left out
     * logged.
     */
    private fun plainDelivery(commit: JsonObject, plain: JsonObject, reason: String): JsonObject {
        val parts = plain.getValue("parts").jsonArray
        val leftOut = plain.getValue("leftOut").jsonArray.map { it.jsonPrimitive.content }
        val aborted = (commit["aborted_ground"] as? JsonObject)?.get("shotJson")?.jsonPrimitive?.content
        recordRefused(commit, reason, stateOnly = parts.isEmpty() && leftOut.isEmpty() && aborted == null)
        onRefused("Recipe capture refused: $reason")
        leftOut.forEach(onRefused)
        onSetAside(buildJsonObject { put("commit", commit); put("plain", plain) })
        val first = parts.firstOrNull()?.jsonObject
        val row = first?.let(::unownedRow)
        // A hand brew's own screen has shown it; a shot presents as any plain one.
        val shot = row?.takeIf { state(it)["brewMethod"].let { m -> m == null || m == JsonNull } } ?: aborted
        return buildJsonObject {
            put("reason", reason)
            put("parts", JsonArray(parts))
            put("present", shot?.let {
                buildJsonObject {
                    put("shotJson", it)
                    put("disposition", if (row == null) "DiscardAborted" else "Record")
                    put("doseG", (commit["component_debit"] as? JsonObject ?: (commit["aborted_ground"] as? JsonObject)?.get("plan") as? JsonObject)?.get("doseG") ?: JsonNull)
                }
            } ?: JsonNull)
        }
    }

    /** A set-aside's plain shots, [plain] as [plainDelivery] built it. An older version's may lack parts it had finished with. */
    fun landPlain(plain: JsonObject): Receipt {
        for (part in plain.getValue("parts").jsonArray) {
            // The store wrote its row with the verdict.
            unownedRow(part.jsonObject)?.let { onOrdinaryRow(state(it).getValue("id").jsonPrimitive.content) }
        }
        return Receipt(
            unowned = buildJsonObject {
                put("rowJson", JsonNull)
                put("present", plain["present"] ?: JsonNull)
            },
            refused = plain.getValue("reason").jsonPrimitive.content,
        ).also(onReceipt)
    }

    /** An unowned shot's frozen delivery, checked before it is recorded. */
    fun checkUnowned(unowned: JsonObject) {
        unownedRow(unowned)?.let(::checkOrdinaryRow)
    }

    /**
     * An unowned shot: its row, which takes from its bag as it lands, or,
     * while an aborted pull waits for its Undo, what it `take`s with no row.
     * Each is taken once, however often it is sent. An older version's item
     * has no `take`: its row takes now unless the bags' reconcile found it
     * paid; with it come a refused capture's other shots (`then`).
     */
    fun landUnowned(unowned: JsonObject): Receipt {
        for (part in listOf(unowned) + (unowned["then"] as? JsonArray).orEmpty().map { it.jsonObject }) {
            val raw = unownedRow(part)
            val take = part["take"] as? JsonObject
            if (raw != null) {
                landOrdinaryRow(if ("take" in part) raw else takingRow(state(raw), null).toString())
            } else if (take != null) {
                val moves = db.now {
                    it.addDebit(
                        take.getValue("shotId").jsonPrimitive.content, take["beanId"]?.jsonPrimitive?.contentOrNull,
                        take["doseG"]?.jsonPrimitive?.floatOrNull,
                    )
                }
                onBags(BagMoves.of(moves.bags))
            }
        }
        return Receipt(unowned = unowned).also(onReceipt)
    }

    /** A stale keep is a raw ordinary row, never a new ground effect: the
     * store knows its coffee is paid. The caller retains these exact bytes
     * until success, including lost replies. */
    fun keepOrdinaryRaw(raw: String): String = landOrdinaryRow(takingRow(state(raw), null).toString())

    private fun checkOrdinaryRow(raw: String): String {
        val row = state(raw)
        check(isNativeRow(row) && row["run"].let { it == null || it == JsonNull }) { "Ordinary row has recipe ownership" }
        shotSummary(JsonObject(row - DebitNow.FIELD).toString()) // validate the native row, not the Android projection
        return row.getValue("id").jsonPrimitive.content
    }

    /** The raw ordinary row, idempotently: already there is success. Its `bagDebit` is the store's to say. */
    private fun landOrdinaryRow(raw: String): String {
        val id = checkOrdinaryRow(raw)
        fun bare(row: String) = JsonObject(state(row) - DebitNow.FIELD - "bagDebit")
        fun actual() = db.now { it.get(listOf(id)) }.firstOrNull()?.rowJson?.let(::bare)
        val before = actual()
        if (before == null) {
            check(db.now { it.syncProjection() }.rows.none { it.id == id }) { "Ordinary row collides with a hidden row" }
            onBags(BagMoves.of(db.now { it.upsert(listOf(HistoryRowIn(raw, null, false))) }.bags))
        } else check(before == bare(raw)) { "Ordinary row collides with another row" }
        check(actual() == bare(raw)) { "Ordinary row did not land exactly" }
        onOrdinaryRow(id)
        return id
    }

    /**
     * Keep a refused entry as it was, for a report (#1187): nothing reads it
     * back or waits on it. Past [REFUSED_LIMIT] the oldest one goes, first of
     * those that held only the session's state: a refused state can be
     * refused again at every cup change.
     */
    private fun recordRefused(commit: JsonObject, reason: String, stateOnly: Boolean) {
        val stamp = commit["checkpoint"]?.jsonObject?.get("stamp")
        val id = stamp?.toString() ?: commit.hashCode().toString()
        val kept = runCatching { Json.parseToJsonElement(refusedFile.readText()).jsonArray }.getOrNull().orEmpty()
            .filterTo(mutableListOf()) { (it as? JsonObject)?.get("id") != JsonPrimitive(id) }
        while (kept.size >= REFUSED_LIMIT) {
            kept.removeAt(kept.indexOfFirst { (it as? JsonObject)?.get("stateOnly") == JsonPrimitive(true) }.coerceAtLeast(0))
        }
        val added = buildJsonObject {
            put("id", id)
            put("at", System.currentTimeMillis())
            put("reason", reason)
            put("stateOnly", stateOnly)
            put("entry", commit)
        }
        runCatching { SafeFile.writeBytes(refusedFile, JsonArray(kept + added).toString().toByteArray(Charsets.UTF_8)) }
    }
}
