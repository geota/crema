package coffee.crema.history

import coffee.crema.beans.LibraryStore
import coffee.crema.core.Bean
import coffee.crema.core.HistoryBag
import coffee.crema.core.HistoryLibraryBags
import coffee.crema.core.HistoryRowIn
import coffee.crema.core.HistoryWaitingDebit
import coffee.crema.core.shotDebitJson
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
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.float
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

/** These bags, but for the deleted ones, as `history.db` holds them (X70). */
internal fun List<Bean>.historyBags(): List<HistoryBag> =
    filter { it.deletedAt == null }.map { HistoryBag(it.id, it.remaining ?: 0f, it.bagSize ?: 0f) }

/**
 * The debits an older version froze in the inbox head's [progress], in order,
 * as far as it still lists them (X70, design section 7): an entry's plans, a
 * set-aside's parts, or an unowned shot with the rest of its chain. That
 * version saved the bag and the row apart, so the store has to tell which of
 * them are paid.
 */
internal fun olderDebits(progress: JsonObject?): List<HistoryWaitingDebit> {
    val commit = progress?.get("commit") as? JsonObject
    val ground = commit?.get("aborted_ground") as? JsonObject
    (progress?.get("plain") as? JsonObject)?.let { plain ->
        val aborted = (ground?.get("plan") as? JsonObject)?.get("rowId")?.jsonPrimitive?.content
        return plain.getValue("parts").jsonArray.mapNotNull { olderDebit(it.jsonObject, written = true, rowless = aborted) }
    }
    (progress?.get("unowned") as? JsonObject)?.let { first ->
        return (listOf(first) + (first["then"] as? JsonArray).orEmpty().map { it.jsonObject }).mapNotNull { olderDebit(it, written = false) }
    }
    return listOfNotNull(commit?.get("component_debit"), ground?.get("plan"), commit?.get("brew_debit")).mapNotNull { plan ->
        if (plan !is JsonObject) return@mapNotNull null
        val bag = plan["bag"] as? JsonObject ?: return@mapNotNull null
        val left = (plan.getValue("debit").jsonObject["remaining"] as? JsonPrimitive)?.floatOrNull ?: return@mapNotNull null
        val before = bag.getValue("weight").jsonObject.getValue("remaining").jsonPrimitive.float
        HistoryWaitingDebit(plan.getValue("rowId").jsonPrimitive.content, bag.getValue("beanId").jsonPrimitive.content, before, before - left, written = false)
    }
}

/**
 * [commit] with its debits worked out from the weights in [bags], for an
 * entry the core can't build again: it is numbered, so only the plans and
 * their rows' `bagDebit` change. The machine's shot comes before a hand brew
 * on its bag. A plan the store has paid already isn't looked at there.
 */
internal fun replanned(commit: JsonObject, bags: List<HistoryBag>): JsonObject {
    val weights = bags.associateTo(HashMap()) { it.beanId to (it.remaining to it.bagSize) }
    val out = LinkedHashMap<String, JsonElement>(commit)
    val rows = (commit["rows"] as? JsonArray).orEmpty().map { it.jsonObject }.toMutableList()
    fun parsed(row: JsonObject) = Json.parseToJsonElement(row.getValue("row_json").jsonPrimitive.content).jsonObject
    fun idOf(shot: JsonObject) = shot["id"]?.jsonPrimitive?.contentOrNull

    fun plan(plan: JsonObject, shot: JsonObject, doseG: Float?): JsonObject {
        val beanId = ((shot["bean"] as? JsonObject)?.get("beanId") as? JsonPrimitive)?.contentOrNull
        val held = beanId?.let(weights::get)
        val bag = held?.let { (remaining, bagSize) ->
            buildJsonObject {
                put("beanId", beanId)
                put("weight", buildJsonObject { put("remaining", remaining); put("bagSize", bagSize) })
            }
        }
        val debit = Json.parseToJsonElement(shotDebitJson(buildJsonObject {
            put("hasBag", beanId != null)
            put("bag", bag?.getValue("weight") ?: JsonNull)
            put("doseG", doseG)
            put("debit", true)
        }.toString())).jsonObject
        (debit["remaining"] as? JsonPrimitive)?.floatOrNull?.let { left -> if (held != null) weights[beanId] = left to held.second }
        return JsonObject(plan + mapOf("bag" to (bag ?: JsonNull), "debit" to debit))
    }

    fun stamped(shot: JsonObject, plan: JsonObject): JsonPrimitive {
        val grams = plan.getValue("debit").jsonObject["bagDebit"]?.takeUnless { it == JsonNull }
        return JsonPrimitive(JsonObject(if (grams == null) shot - "bagDebit" else shot + ("bagDebit" to grams)).toString())
    }

    fun ofRow(name: String, dose: (JsonObject, JsonObject) -> Float?) {
        val was = commit[name] as? JsonObject ?: return
        val at = rows.indexOfFirst { idOf(parsed(it)) == was.getValue("rowId").jsonPrimitive.content }
        if (at < 0) return
        val shot = parsed(rows[at])
        val next = plan(was, shot, dose(was, shot))
        out[name] = next
        rows[at] = JsonObject(rows[at] + ("row_json" to stamped(shot, next)))
    }

    ofRow("component_debit") { plan, _ -> (plan["doseG"] as? JsonPrimitive)?.floatOrNull }
    (commit["aborted_ground"] as? JsonObject)?.let { ground ->
        val was = ground.getValue("plan").jsonObject
        val shot = Json.parseToJsonElement(ground.getValue("shotJson").jsonPrimitive.content).jsonObject
        val next = plan(was, shot, (was["doseG"] as? JsonPrimitive)?.floatOrNull)
        out["aborted_ground"] = JsonObject(ground + mapOf("plan" to next, "shotJson" to stamped(shot, next)))
    }
    ofRow("brew_debit") { _, shot -> ((shot["metadata"] as? JsonObject)?.get("dose") as? JsonPrimitive)?.floatOrNull }
    out["rows"] = JsonArray(rows)
    return JsonObject(out)
}

/** One `{rowJson, debit}` part's debit; [rowless]: the shot of one with no row, else its `present` facts name it. */
private fun olderDebit(part: JsonObject, written: Boolean, rowless: String? = null): HistoryWaitingDebit? {
    val debit = part["debit"] as? JsonObject ?: return null
    fun idOf(raw: String?) = raw?.let { Json.parseToJsonElement(it).jsonObject["id"]?.jsonPrimitive?.content }
    val id = idOf(unownedRow(part)) ?: rowless ?: idOf(((part["present"] as? JsonObject)?.get("shotJson") as? JsonPrimitive)?.contentOrNull) ?: return null
    val before = debit.getValue("before").jsonPrimitive.float
    return HistoryWaitingDebit(id, debit.getValue("beanId").jsonPrimitive.content, before, before - debit.getValue("remaining").jsonPrimitive.float, written)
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
 * authority and the library's primary file. Each entry takes from its bags as
 * it lands, in one transaction (X70), and the library copies the weights
 * after it. The consumer writes its inbox head only, then removes it before
 * the next (PR 1's consumer contract). This class never emits machine
 * commands.
 */
internal class RecipeEntryCut(
    private val db: HistoryDbBridge,
    private val library: LibraryStore.RecipeCut,
    private val refusedFile: File,
    private val bags: HistoryBags = HistoryBags(db),
    private val onReceipt: (Receipt) -> Unit = {},
    private val onOrdinaryRow: (String) -> Unit = {},
    private val onRefused: (String) -> Unit = {},
    /** The store set a change aside for good: `{commit, plain}`, for the core's `recipe_refused_line`. */
    private val onSetAside: (JsonObject) -> Unit = {},
) {
    /**
     * A head written and settled. [capture]: its commit, as written; or
     * [unowned]: a shot with no recipe (an unowned shot, or a set-aside's
     * plain shot), with its `present` facts. [abortProof]: a spent ground's
     * marker, for Undo. [refused]: the store set it aside (#1187) or it
     * belonged to a history that is gone. [emptied]: the bags it emptied.
     */
    data class Receipt(
        val capture: JsonObject? = null,
        val unowned: JsonObject? = null,
        val abortProof: JsonObject? = null,
        val refused: String? = null,
        val emptied: List<String> = emptyList(),
    )

    companion object {
        /** How often an entry is planned again from the bags' weights before it counts as blocked. */
        private const val PLANS = 3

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
     * The library and the store agree on the bags, once per open and before
     * anything here takes from one (X70). [waiting]: what an older version
     * left half done at the inbox's head.
     */
    fun readyBags(waiting: () -> List<HistoryWaitingDebit> = { emptyList() }) {
        if (bags.ready) return
        val now = library.snapshot()
        bags.reconcile(HistoryLibraryBags(now.bagsId, now.library.beans.historyBags(), waiting()))
        copyBags(System.currentTimeMillis())
    }

    /** The library's copy of the weights. One that can't be saved is at the next save, or the next start. */
    private fun copyBags(atMs: Long) {
        val held = bags.held ?: return
        if (library.hold(held.id, held.sets(), atMs)) bags.confirm(held.id)
        else onRefused("The bag library couldn't be saved with the bags' weights; history has them")
    }

    /**
     * The facts for building an entry's commit: the bags' weights as the
     * store holds them, and the completion's frozen fallback dose. An entry
     * an older version queued has no number: it is numbered now, from the
     * store's own authority and checkpoint, as that version did ([numbered]
     * false). No marker: the entry's effects are the store's own (X70).
     */
    fun facts(fallbackDoseG: Float? = null, numbered: Boolean = true): JsonObject = buildJsonObject {
        readyBags()
        if (!numbered) {
            val checkpoint = decode(db.now { it.recipeCaptureCheckpoint() })
            put("authority", decode(db.now { it.recipeCaptureAuthority() }))
            put("expected", if (checkpoint == JsonNull) JsonNull else checkpoint.jsonObject.getValue("stamp"))
        }
        put("marker", JsonNull)
        put("bags", JsonArray(bags.held?.bags.orEmpty().map(::bagJson)))
        put("fallbackDoseG", fallbackDoseG?.let(::JsonPrimitive) ?: JsonNull)
    }

    private fun bagJson(bag: HistoryBag) = buildJsonObject {
        put("beanId", bag.beanId)
        put("weight", buildJsonObject {
            put("remaining", bag.remaining)
            put("bagSize", bag.bagSize)
        })
    }

    /** The store's identity and its last checkpoint (or JSON null): what the route opens from. */
    fun route(): Pair<JsonElement, JsonElement> =
        decode(db.now { it.recipeCaptureAuthority() }) to decode(db.now { it.recipeCaptureCheckpoint() })

    /**
     * Write [first]: its rows and what they take from their bags, in one
     * transaction, so a head delivered again after a kill ends the same. A
     * plan made from another weight writes nothing: [again] gives the entry
     * built from the weights as they are, `bags`.
     */
    fun write(first: JsonObject, atMs: Long, again: (stale: JsonObject, bags: List<HistoryBag>) -> JsonObject): Receipt {
        readyBags()
        var commit = first
        repeat(PLANS) {
            val sent = if (refuseForTest(commit)) JsonObject(commit + ("closed_run_json" to JsonPrimitive("{}"))) else commit
            val result = try {
                state(db.now { it.recipeEntryTake(sent.toString()) })
            } catch (e: Exception) {
                bags.readAgain()
                throw e
            }
            if (result.kind() == "done") return done(commit, result, atMs)
            bags.readAgain()
            commit = again(commit, bags.held?.bags.orEmpty())
        }
        error("Recipe capture blocked: its bag's weight keeps changing")
    }

    private fun done(commit: JsonObject, result: JsonObject, atMs: Long): Receipt {
        val moves = result.getValue("bags").jsonObject
        val emptied = moves.getValue("emptied").jsonArray.map { it.jsonPrimitive.content }
        if (moves.getValue("bags").jsonArray.isNotEmpty()) bags.readAgain()
        return settled(commit, result, emptied).also { copyBags(atMs) }
    }

    private fun settled(commit: JsonObject, result: JsonObject, emptied: List<String>): Receipt {
        val write = result.getValue("write").jsonObject
        when (write.kind()) {
            "written", "alreadyWritten" -> Unit
            "setAside" -> {
                val plain = plainDelivery(commit, write.getValue("plain").jsonObject, write.getValue("reason").jsonPrimitive.content)
                return landPlain(plain, emptied)
            }
            "discarded" -> {
                // A history that is gone: nothing of it is kept (X66 item 8).
                onRefused("Recipe change from a history that is gone was discarded")
                return Receipt(capture = commit, refused = "discarded")
            }
            else -> blocked(write)
        }
        return Receipt(capture = commit, abortProof = result["ground"] as? JsonObject, emptied = emptied).also(onReceipt)
    }

    /**
     * A set-aside entry's plain shots, which the store wrote with what they
     * took. Recorded for a report, with what was left out logged.
     */
    private fun plainDelivery(commit: JsonObject, plain: JsonObject, reason: String): JsonObject {
        val parts = plain.getValue("parts").jsonArray
        val leftOut = plain.getValue("leftOut").jsonArray.map { it.jsonPrimitive.content }
        val aborted = (commit["aborted_ground"] as? JsonObject)?.get("shotJson")?.jsonPrimitive?.content
        recordRefused(commit, reason, stateOnly = parts.isEmpty() && leftOut.isEmpty() && aborted == null)
        onRefused("Recipe capture refused: $reason")
        leftOut.forEach(onRefused)
        onSetAside(buildJsonObject { put("commit", commit); put("plain", plain) })
        val row = parts.firstOrNull()?.jsonObject?.let(::unownedRow)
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

    /** A set-aside's plain shots, as [plainDelivery] or an older version recorded them: the store has their rows and their debits. */
    fun landPlain(plain: JsonObject, emptied: List<String> = emptyList()): Receipt {
        for (part in plain.getValue("parts").jsonArray) {
            unownedRow(part.jsonObject)?.let { onOrdinaryRow(state(it).getValue("id").jsonPrimitive.content) }
        }
        return Receipt(
            unowned = buildJsonObject {
                put("rowJson", JsonNull)
                put("present", plain["present"] ?: JsonNull)
            },
            refused = plain.getValue("reason").jsonPrimitive.content,
            emptied = emptied,
        ).also(onReceipt)
    }

    /** An unowned shot's frozen delivery, checked before it is recorded. */
    fun checkUnowned(unowned: JsonObject) {
        unownedRow(unowned)?.let(::checkOrdinaryRow)
    }

    /**
     * An unowned shot ([unowned]: its row, or null for an aborted pull; what
     * it takes, `take`; its `present` facts), in one write. An older
     * version's item from a refused capture carries its other shots
     * (`then`), each with a debit of its own. Every write is idempotent.
     */
    fun landUnowned(unowned: JsonObject, atMs: Long): Receipt {
        readyBags()
        val emptied = ArrayList<String>()
        for (part in listOf(unowned) + (unowned["then"] as? JsonArray).orEmpty().map { it.jsonObject }) {
            val take = part["take"] as? JsonObject ?: olderTake(part)
            val dose = (take?.get("doseG") as? JsonPrimitive)?.floatOrNull
            val row = unownedRow(part)
            when {
                row != null -> landOrdinaryRow(row, take?.let { DebitNow(DebitNow.Kind.NEW, dose) }, emptied)
                take != null -> {
                    val used = db.now { it.addDebit(take.getValue("shotId").jsonPrimitive.content, take["beanId"]?.jsonPrimitive?.contentOrNull, dose) }
                    bags.took(used.bags)
                    emptied += used.bags.emptied
                }
            }
        }
        copyBags(atMs)
        return Receipt(unowned = unowned, emptied = emptied).also(onReceipt)
    }

    /** What an older version's delivery had worked out for this part, as a take: its grams are the dose of a row that has none. */
    private fun olderTake(part: JsonObject): JsonObject? {
        val waiting = olderDebit(part, written = false) ?: return null
        return buildJsonObject {
            put("shotId", waiting.shotId)
            put("beanId", waiting.beanId)
            put("doseG", waiting.grams)
        }
    }

    /** A stale keep is a raw ordinary row: the Undo of an aborted pull, which
     * is paid already. The caller retains these exact bytes until success,
     * including lost replies. */
    fun keepOrdinaryRaw(raw: String): String {
        readyBags()
        val emptied = ArrayList<String>()
        return landOrdinaryRow(raw, DebitNow(DebitNow.Kind.NEW), emptied).also { copyBags(System.currentTimeMillis()) }
    }

    private fun checkOrdinaryRow(raw: String): String {
        val row = state(raw)
        check(isNativeRow(row) && row["run"].let { it == null || it == JsonNull }) { "Ordinary row has recipe ownership" }
        shotSummary(raw) // validate the native row, not the Android projection
        return row.getValue("id").jsonPrimitive.content
    }

    /** The raw ordinary row, idempotently: already there is success. Its `bagDebit` is the store's. */
    private fun landOrdinaryRow(raw: String, take: DebitNow?, emptied: MutableList<String>): String {
        val id = checkOrdinaryRow(raw)
        fun actual() = db.now { it.get(listOf(id)) }.firstOrNull()?.rowJson
        fun same(stored: String?) = stored != null && sameJson(state(stored) - "bagDebit", state(raw) - "bagDebit")
        val before = actual()
        if (before == null) {
            check(db.now { it.syncProjection() }.rows.none { it.id == id }) { "Ordinary row collides with a hidden row" }
            val written = db.now { it.upsert(listOf(HistoryRowIn(take?.let { t -> asking(raw, t) } ?: raw, null, false))) }
            bags.took(written.bags)
            emptied += written.bags.emptied
        } else check(same(before)) { "Ordinary row collides with another row" }
        check(same(actual())) { "Ordinary row did not land exactly" }
        onOrdinaryRow(id)
        return id
    }

    /** Equal JSON, a number however it is written. */
    private fun sameJson(a: Any?, b: Any?): Boolean = when {
        a is Map<*, *> && b is Map<*, *> -> a.keys == b.keys && a.all { (k, v) -> sameJson(v, b[k]) }
        a is List<*> && b is List<*> -> a.size == b.size && a.indices.all { sameJson(a[it], b[it]) }
        a is JsonPrimitive && b is JsonPrimitive && !a.isString && !b.isString -> a == b || a.doubleOrNull?.equals(b.doubleOrNull) == true
        else -> a == b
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
