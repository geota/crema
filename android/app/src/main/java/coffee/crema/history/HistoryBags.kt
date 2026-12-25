package coffee.crema.history

import coffee.crema.beans.BagWeightSet
import coffee.crema.core.HistoryBag
import coffee.crema.core.HistoryBagMoves
import coffee.crema.core.HistoryLibraryBags
import coffee.crema.core.HistoryHeldBags
import coffee.crema.core.HistoryWaitingDebit
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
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

/*
 * On history.db the store holds each bag's weight (X70): a shot's row and
 * what it takes from its bag land in one transaction, and the bean library
 * keeps a copy. [HistoryStore] does it, with the library behind [BagLibrary]:
 *
 * - The two agree once each time the file is opened (`reconcile`). Until
 *   then what takes from a bag waits, in memory and in the journal.
 * - A row that takes says so ([DebitNow]); the store answers with what it
 *   took, and only the store writes a row's `bagDebit`.
 * - Coffee a shot with no row used is a [BagDebitLine]: the store takes it
 *   once, however often it is sent.
 */

/** A row asks history.db to take from its bag (the core's `debitNow`). Never stored in a row. */
@Serializable
data class DebitNow(
    /** [NEW]: a shot just made, which takes its dose. [EDIT]: a changed one, which takes only the difference. */
    val kind: String,
    /** The dose when the row has none, g. */
    val doseG: Float? = null,
) {
    val isNew: Boolean get() = kind == NEW

    fun toJson(): JsonObject = buildJsonObject {
        put("kind", kind)
        put("doseG", doseG?.let(::JsonPrimitive) ?: JsonNull)
    }

    companion object {
        const val NEW = "new"
        const val EDIT = "edit"
        /** The row's field for it. */
        const val FIELD = "debitNow"
    }
}

/** Coffee the shot [shotId] took from [beanId] with no row of its own: an aborted pull, or, [deleted], one deleted before its row was written. */
@Serializable
data class BagDebitLine(val shotId: String, val beanId: String? = null, val doseG: Float? = null, val deleted: Boolean = false)

/** What became of setting bags' weights ([HistoryStore.setBags]). */
enum class BagSet {
    SET,
    /** A shot still has to take from its bag: its grams would come off the new weight. */
    WAITING,
    /** history.db can't be used now. */
    UNAVAILABLE,
}

/** The bean library, as [HistoryStore] keeps its copy of the weights right. Called under the store's lock: it must not wait. */
internal interface BagLibrary {
    /** Its id and live bags as they stand, or null while it isn't read, or can't be. */
    fun stored(): HistoryLibraryBags?

    /** history.db's weights, and the id the library is saved with from now on. */
    fun reconciled(held: HistoryHeldBags)

    /** Shots left these bags with these weights; [emptied] just ran empty. */
    fun moved(bags: List<BagWeightSet>, emptied: List<String>)

    /** These bags' weights are set, as the library asked. */
    fun set(bags: List<BagWeightSet>)
}

internal fun BagWeightSet.toHistory() = HistoryBag(beanId, remaining ?: 0f, bagSize ?: 0f)
internal fun HistoryBag.toSet() = BagWeightSet(beanId, remaining, bagSize)

/** What a write did to the bags. */
internal class BagMoves(val bags: List<BagWeightSet>, val emptied: List<String>) {
    companion object {
        fun of(m: HistoryBagMoves) = BagMoves(m.bags.map { it.toSet() }, m.emptied)

        /** A recipe entry's answer has them as JSON. */
        fun of(m: JsonObject) = BagMoves(
            m.getValue("bags").jsonArray.map { bag ->
                val weight = bag.jsonObject.getValue("weight").jsonObject
                BagWeightSet(bag.jsonObject.getValue("beanId").jsonPrimitive.content, weight["remaining"].grams(), weight["bagSize"].grams())
            },
            m.getValue("emptied").jsonArray.map { it.jsonPrimitive.content },
        )
    }
}

private fun kotlinx.serialization.json.JsonElement?.grams(): Float? = (this as? JsonPrimitive)?.floatOrNull
private fun JsonObject.obj(key: String): JsonObject? = this[key] as? JsonObject
private fun JsonObject.text(key: String): String? = (this[key] as? JsonPrimitive)?.contentOrNull

/** [row], a native row, taking from its bag as it lands; [doseG] when it has no dose. */
internal fun takingRow(row: JsonObject, doseG: Float?): JsonObject =
    JsonObject(row + (DebitNow.FIELD to DebitNow(DebitNow.NEW, doseG).toJson()))

/**
 * What the journal's lines say of one shot, as one change: a journal can be
 * run twice (a kill before it is cleared), and then the second run must find
 * no difference. The latest fields stand, with a curve, profile or brew
 * series only an earlier line has. Applied in this order: [debit], [delete],
 * [put].
 */
internal class JournalChange(val id: String) {
    var debit: BagDebitLine? = null
        private set
    var delete = false
        private set
    var put: StoredShot? = null
        private set
    var fillProfile: JsonObject? = null
        private set
    /** The row replaces the stored one whole, its `bagDebit` too (a restore's). */
    var whole = false
        private set
    val lines = mutableListOf<JournalEntry>()

    val takes: Boolean get() = debit != null || put?.debitNow != null

    fun add(e: JournalEntry) {
        lines += e
        e.debit?.let { debit = it }
        if (e.delete != null) {
            // Never written, so its coffee is still to be taken; the store knows if it was.
            put?.unpaid()?.let { if (debit == null) debit = it }
            put = null
            fillProfile = null
            whole = false
            delete = true
        }
        val next = e.put ?: return
        val had = put
        whole = e.whole || whole && next.debitNow == null
        fillProfile = e.fillProfile ?: fillProfile
        put = if (had == null) next else next.copy(
            samples = next.samples.ifEmpty { had.samples },
            profile = next.profile ?: had.profile,
            brewSeries = next.brewSeries ?: had.brewSeries,
            debitNow = listOfNotNull(next.debitNow, had.debitNow).let { d -> d.firstOrNull { it.isNew } ?: d.firstOrNull() },
        )
    }

    companion object {
        /** [entries] by shot, in the order each first comes. */
        fun of(entries: List<JournalEntry>): List<JournalChange> {
            val out = LinkedHashMap<String, JournalChange>()
            for (e in entries) e.id?.let { id -> out.getOrPut(id) { JournalChange(id) }.add(e) }
            return out.values.toList()
        }
    }
}

/** What this shot still has to take, when it is a new one deleted before its row was written. */
internal fun StoredShot.unpaid(): BagDebitLine? = debitNow?.takeIf { it.isNew }?.let { BagDebitLine(id, bean?.beanId, doseG ?: it.doseG, deleted = true) }

/**
 * Whether a recipe entry waits whose plan for a bag was worked out when it was
 * numbered and can't be worked out again (a closed hand brew's, or a kept
 * shot's): whatever else takes from a bag comes after it. An inbox that can't
 * be read holds nothing back.
 */
internal fun fixedBagPlanWaits(filesDir: File): Boolean = runCatching {
    val dir = File(filesDir, RecipeCaptureInbox.DIR_NAME)
    RecipeCaptureInbox.pending(dir) && RecipeCaptureInbox(dir).entries().any { e ->
        e.kind == "commit" && e.progress?.obj("commit").let { c -> c?.obj("brew_debit") != null || c?.obj("component_debit") != null }
    }
}.getOrDefault(false)

/**
 * The debits an older version froze for the head of its inbox and may not
 * have charged yet, or charged with no row (design section 7), in the order
 * it charged them. Its journal, from before the inbox, comes first. Of a shot
 * with no recipe, and of what was set aside, each part left is one debit:
 * written, as nothing in the store tells that an aborted one was.
 */
internal fun waitingDebits(filesDir: File): List<HistoryWaitingDebit> {
    LegacyRecipeJournal.read(filesDir)?.let { envelope ->
        envelope.obj("capture")?.let { return frozenDebits(it) }
        return envelope.obj("unowned")?.let { unownedDebits(it, "journal") }.orEmpty()
    }
    val dir = File(filesDir, RecipeCaptureInbox.DIR_NAME)
    if (!RecipeCaptureInbox.pending(dir)) return emptyList()
    val head = RecipeCaptureInbox(dir).head() ?: return emptyList()
    val progress = head.progress ?: return emptyList()
    progress.obj("plain")?.let { plain ->
        val aborted = progress.obj("commit")?.obj("aborted_ground")?.text("shotJson")
        return partDebits(plain.getValue("parts").jsonArray.map { it.jsonObject }, aborted, head.id)
    }
    progress.obj("unowned")?.let { return unownedDebits(it, head.id) }
    return progress.obj("commit")?.let(::frozenDebits).orEmpty()
}

private fun waitingDebit(shotId: String, beanId: String, before: Float, remaining: Float, written: Boolean) =
    HistoryWaitingDebit(shotId = shotId, beanId = beanId, before = before, grams = before - remaining, written = written)

/** What [commit] takes, in the order an older version charged it. */
private fun frozenDebits(commit: JsonObject): List<HistoryWaitingDebit> =
    listOfNotNull(commit.obj("component_debit"), commit.obj("aborted_ground")?.obj("plan"), commit.obj("brew_debit")).mapNotNull { plan ->
        val shot = plan.text("rowId") ?: return@mapNotNull null
        val bag = plan.obj("bag") ?: return@mapNotNull null
        val remaining = plan.obj("debit")?.get("remaining").grams() ?: return@mapNotNull null
        waitingDebit(shot, bag.text("beanId") ?: return@mapNotNull null, bag.obj("weight")?.get("remaining").grams() ?: 0f, remaining, written = false)
    }

private fun unownedDebits(unowned: JsonObject, entry: String): List<HistoryWaitingDebit> =
    partDebits(listOf(unowned) + (unowned["then"] as? JsonArray).orEmpty().map { it.jsonObject }, unowned.obj("present")?.text("shotJson"), entry)

/** [aborted]: the shot of a part with no row. */
private fun partDebits(parts: List<JsonObject>, aborted: String?, entry: String): List<HistoryWaitingDebit> = parts.mapIndexedNotNull { i, part ->
    val debit = part.obj("debit") ?: return@mapIndexedNotNull null
    val row = unownedRow(part) ?: aborted
    waitingDebit(
        row?.let { Json.parseToJsonElement(it).jsonObject.text("id") } ?: "aside:$entry:$i",
        debit.text("beanId") ?: return@mapIndexedNotNull null,
        debit["before"].grams() ?: 0f,
        debit["remaining"].grams() ?: return@mapIndexedNotNull null,
        written = true,
    )
}
