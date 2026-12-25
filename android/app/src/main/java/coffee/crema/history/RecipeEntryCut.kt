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
import kotlinx.serialization.json.float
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
 * head only, settles its library effects, then removes it before the next
 * (PR 1's consumer contract). This class never emits machine commands.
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
) {
    /**
     * A head written and settled. [capture]: its commit, as written; or
     * [unowned]: a shot with no recipe, its row and debit (an unowned shot,
     * or a set-aside's plain shot), with its `present` facts. [abortProof]:
     * a spent ground's library marker, for Undo. [refused]: the store set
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
    fun librarySnapshot(): LibraryStore.Snapshot = library.snapshot()

    /**
     * The library's facts for building an entry's commit: its bags and
     * marker, and the completion's frozen fallback dose. An entry an older
     * version queued has no number: it is numbered now, from the store's
     * own authority and checkpoint, as that version did ([numbered] false).
     */
    fun facts(fallbackDoseG: Float? = null, numbered: Boolean = true): JsonObject = buildJsonObject {
        if (!numbered) {
            val checkpoint = decode(db.now { it.recipeCaptureCheckpoint() })
            put("authority", decode(db.now { it.recipeCaptureAuthority() }))
            put("expected", if (checkpoint == JsonNull) JsonNull else checkpoint.jsonObject.getValue("stamp"))
        }
        put("marker", library.marker ?: JsonNull)
        put("bags", library.bags())
        put("fallbackDoseG", fallbackDoseG?.let(::JsonPrimitive) ?: JsonNull)
    }

    /** The store's identity and its last checkpoint (or JSON null): what the route opens from. */
    fun route(): Pair<JsonElement, JsonElement> =
        decode(db.now { it.recipeCaptureAuthority() }) to decode(db.now { it.recipeCaptureCheckpoint() })

    /**
     * Write [commit] and settle it: its rows, then its bag effects with the
     * library's marker, then its spent ground's acknowledgement. Each step
     * is idempotent, so a head delivered again after a kill ends the same.
     * [record] stores a set-aside's plain shots with the head before their
     * debits land, and again after each one ([landPlain]), so a kill never
     * applies one twice.
     */
    fun write(commit: JsonObject, atMs: Long, record: (JsonObject) -> Unit): Receipt {
        val sent = if (refuseForTest(commit)) JsonObject(commit + ("closed_run_json" to JsonPrimitive("{}"))) else commit
        val result = state(db.now { it.recipeEntryWrite(sent.toString()) })
        when (result.kind()) {
            "written", "alreadyWritten" -> Unit
            "setAside" -> {
                val reason = result.getValue("reason").jsonPrimitive.content
                val plain = plainDelivery(commit, result.getValue("plain").jsonObject, reason)
                record(plain)
                return landPlain(plain, atMs, record)
            }
            "discarded" -> {
                // A history that is gone: nothing of it is kept (X66 item 8).
                onRefused("Recipe change from a history that is gone was discarded")
                return Receipt(capture = commit, refused = "discarded")
            }
            else -> blocked(result)
        }
        val effects = buildJsonObject {
            put("commit", sent)
            put("marker", library.marker ?: JsonNull)
            put("bags", library.bags())
        }
        val plan = state(db.now { it.recipeEntryEffects(effects.toString()) })
        when (plan.kind()) {
            "apply" -> library.apply(plan, atMs)
            "alreadyApplied", "noChange" -> Unit
            else -> blocked(plan)
        }
        // A spent ground's proof, there unless the store says nothing landed.
        val proof = if (commit["aborted_ground"].let { it != null && it != JsonNull } && plan.kind() != "noChange") {
            val marker = checkNotNull(library.marker) { "Missing durable physical abort marker" }
            val ack = buildJsonObject {
                put("commit", sent)
                put("marker", marker)
            }
            db.now { it.recipeEntryAckGround(ack.toString()) }
            marker
        } else null
        return Receipt(capture = commit, abortProof = proof).also(onReceipt)
    }

    /**
     * A set-aside entry's plain shots, as an unowned delivery chain: the
     * store already wrote their rows; each part's debit follows the one
     * before it. Recorded for a report, with what was left out logged.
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
        val debit = first?.get("debit") as? JsonObject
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
                    put("emptied", debit != null && debit.getValue("before").jsonPrimitive.float > 0f && debit.getValue("remaining").jsonPrimitive.float <= 0f)
                }
            } ?: JsonNull)
        }
    }

    /**
     * The rest of a set-aside's plain debits, [plain] as [plainDelivery]
     * built it with the parts not yet applied; [next] records each step, so
     * a kill resumes after the last one that landed.
     */
    fun landPlain(plain: JsonObject, atMs: Long, next: (JsonObject) -> Unit = {}): Receipt {
        var left = plain.getValue("parts").jsonArray.toList()
        while (left.isNotEmpty()) {
            // The store wrote its row with the verdict.
            unownedRow(left.first().jsonObject)?.let { onOrdinaryRow(state(it).getValue("id").jsonPrimitive.content) }
            val debit = left.first().jsonObject["debit"] as? JsonObject
            if (debit != null) {
                if (runCatching { library.checkUnownedDebit(debit) }.isSuccess || debitLanded(debit)) library.applyUnownedDebit(debit, atMs)
                else onRefused("Recipe shot saved without its bag update: the bag's weight had changed")
            }
            left = left.drop(1)
            next(JsonObject(plain + ("parts" to JsonArray(left))))
        }
        val first = plain["present"]
        return Receipt(
            unowned = buildJsonObject {
                put("rowJson", JsonNull)
                put("present", first ?: JsonNull)
            },
            refused = plain.getValue("reason").jsonPrimitive.content,
        ).also(onReceipt)
    }

    /** Whether [debit]'s bag already stands where it leaves it (landed before a kill). */
    private fun debitLanded(debit: JsonObject): Boolean {
        val id = debit.getValue("beanId").jsonPrimitive.content
        val bean = library.snapshot().library.beans.singleOrNull { it.id == id && it.deletedAt == null } ?: return false
        return bean.remaining != null && bean.remaining == debit.getValue("remaining").jsonPrimitive.float
    }

    /** An unowned shot's frozen delivery, checked before it is recorded. */
    fun checkUnowned(unowned: JsonObject) {
        unownedRow(unowned)?.let(::checkOrdinaryRow)
        (unowned["debit"] as? JsonObject)?.let(library::checkUnownedDebit)
    }

    /**
     * An unowned shot: its debit, then its row. Each is idempotent. An older
     * version's item from a refused capture carries its other shots
     * (`then`): each follows in its turn, its debit only while its bag
     * stands where the debit found it, and [record] keeps the one in hand,
     * so a kill resumes there, as that version did.
     */
    fun landUnowned(first: JsonObject, atMs: Long, record: (JsonObject) -> Unit = {}): Receipt {
        var unowned = first
        while (true) {
            (unowned["debit"] as? JsonObject)?.let { library.applyUnownedDebit(it, atMs) }
            unownedRow(unowned)?.let(::landOrdinaryRow)
            val rest = (unowned["then"] as? JsonArray).orEmpty()
            if (rest.isEmpty()) break
            unowned = buildJsonObject {
                val part = ownDebit(rest.first().jsonObject)
                put("rowJson", part["rowJson"] ?: JsonNull)
                put("debit", part["debit"] ?: JsonNull)
                put("present", unowned["present"] ?: JsonNull)
                if (rest.size > 1) put("then", JsonArray(rest.drop(1)))
            }
            record(unowned)
        }
        return Receipt(unowned = unowned).also(onReceipt)
    }

    /** A refused capture's shot with its debit, while its bag still stands
     * where the debit found it; else the shot, with nothing taken. */
    private fun ownDebit(part: JsonObject): JsonObject {
        val debit = part["debit"] as? JsonObject ?: return part
        if (runCatching { library.checkUnownedDebit(debit) }.isSuccess) return part
        onRefused("Recipe shot saved without its bag update: the bag's weight had changed")
        return buildJsonObject {
            put("rowJson", unownedRow(part)?.let { JsonPrimitive(JsonObject(state(it) + ("bagDebit" to JsonPrimitive(0))).toString()) } ?: JsonNull)
            put("debit", JsonNull)
        }
    }

    /** A stale keep is a raw ordinary row, never a new ground effect. The
     * caller retains these exact bytes until success, including lost replies. */
    fun keepOrdinaryRaw(raw: String): String = landOrdinaryRow(raw)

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
