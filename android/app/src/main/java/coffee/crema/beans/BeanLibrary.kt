package coffee.crema.beans

import android.content.Context
import coffee.crema.core.Bean
import coffee.crema.core.BlankBeanInput
import coffee.crema.core.Container
import coffee.crema.core.Grinder
import coffee.crema.core.Roaster
import coffee.crema.core.beanTombstoneJson
import coffee.crema.core.blankBeanJson
import coffee.crema.core.DuplicateRoasterInput
import coffee.crema.core.duplicateBeanJson
import coffee.crema.core.duplicateRoasterJson
import coffee.crema.core.roasterTombstoneJson
import coffee.crema.core.setBeanFrozenJson
import coffee.crema.history.readRecipePrimary
import coffee.crema.persist.SaveFloor
import coffee.crema.persist.eraseStore
import coffee.crema.persist.inSaveOrder
import coffee.crema.persist.SafeLoad
import coffee.crema.persist.SafeFile
import coffee.crema.persist.Stores
import coffee.crema.persist.loadStore
import coffee.crema.persist.saveStore
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.float
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import java.io.File
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicLong

/*
 * The bean library — persistence + factories.
 *
 * Beans are user data (no core built-ins), so the shell owns CRUD + storage,
 * while the core owns the @Serializable Bean / Roaster / BeanOrigin shapes
 * (typeshare'd into CremaCoreTypes.kt). This is Crema's first local persistence
 * layer: a dependency-free JSON file in filesDir. The blob shape is just the
 * core types, so DataStore/Room can replace the backing later behind the same
 * suspend API without touching callers.
 */

/** The persisted library — beans + the roaster directory + the grinder
 *  records (#488, review F3) + the containers (#670), and this device's active bag and grinder. */
@Serializable
data class BeanLibrary(
    val beans: List<Bean> = emptyList(),
    val roasters: List<Roaster> = emptyList(),
    val activeBeanId: String? = null,
    /** The grinder records (#488): library rows next to the roasters, archived
     *  and tombstoned ones included. Absent in files from before #488. */
    val grinders: List<Grinder> = emptyList(),
    /** This device's active grinder, a pointer like [activeBeanId]; null = none. */
    val activeGrinderId: String? = null,
    /** The stored containers (#670), tombstones included, so a restore's merge
     *  keeps one deleted here deleted. Never purged: a purged tombstone could
     *  come back with an older backup. Absent in files from before #670. */
    val containers: List<Container> = emptyList(),
)

/** File-backed JSON persistence for [BeanLibrary] (`filesDir/beanLibrary.json`). */
class LibraryStore(private val context: Context, private val json: Json) {
    private val file get() = File(context.filesDir, FILE_NAME)
    // An older version's recipe journal (X66 removed it): erase still clears one.
    private val journalFile get() = File(context.filesDir, coffee.crema.history.LegacyRecipeJournal.FILE_NAME)

    private fun decode(raw: String): BeanLibrary = json.decodeFromJsonElement(
        BeanLibrary.serializer(), JsonObject(Json.parseToJsonElement(raw).jsonObject - MARKER),
    )

    /** This token belongs to the snapshot, not the later save coroutine. */
    internal data class Snapshot(val library: BeanLibrary, val marker: JsonObject?, val epoch: Long, val pending: Boolean = false)
    private val epoch get() = epochs.computeIfAbsent(file.absolutePath) { AtomicLong() }

    /** Load ordinary data normally; a pending capture is always primary-only. */
    suspend fun load(): BeanLibrary = loadSnapshot().library

    internal suspend fun loadSnapshot(): Snapshot = inSaveOrder(file) {
        // A pending capture (its journal or inbox; unreadable counts) fences
        // writers until it is delivered (#1040 review 2).
        if (coffee.crema.history.recipeCapturePending(context.filesDir)) {
            val cut = strictCut(epoch.get(), epoch.get())
            Stores.record(file, WHAT, SafeLoad.Loaded(cut.library))
            return@inSaveOrder cut.snapshot().copy(pending = true)
        }
        when (val outcome = loadStore(file, WHAT, open = false) { raw ->
            val obj = Json.parseToJsonElement(raw).jsonObject
            Snapshot(decode(raw), obj[MARKER]?.takeUnless { it == JsonNull }?.jsonObject, epoch.get())
        }) {
            is SafeLoad.Loaded -> outcome.value
            SafeLoad.Absent, is SafeLoad.Corrupt, is SafeLoad.Unavailable -> Snapshot(BeanLibrary(), null, epoch.get())
        }
    }

    /** The library is in the UI state: a save can't carry defaults now. */
    fun openSaves() = SafeFile.openSaves(file)

    /** Persist an ordinary snapshot. The staged recipe path uses the same save queue.
     * Check *inside* it: a snapshot built earlier must not undo a capture's balances
     * or marker. Normal writes remain refused after staged capture until activation
     * implements the UI/library writer gate and marker-preserving edits. */
    suspend fun save(library: BeanLibrary): Boolean = saveStore(file, WHAT) {
        check(!coffee.crema.history.recipeCapturePending(context.filesDir)) { "Recipe capture is pending" }
        val primary = readRecipePrimary(file)?.let { Json.parseToJsonElement(it).jsonObject }
        check(primary?.get(MARKER).let { it == null || it == JsonNull }) { "Recipe library writer gate is not active" }
        json.encodeToString(BeanLibrary.serializer(), library)
    }

    /** Ordinary UI saves carry their captured marker AND cut epoch. The
     * current marker is never fetched for a previously built snapshot. The
     * bags' weights are [held]'s, read as the save runs: an older snapshot
     * that lands late can't undo one ([savedOver]). */
    internal suspend fun save(snapshot: Snapshot, held: () -> List<Bean>): Boolean = saveStore(file, WHAT, keepBackup = snapshot.marker == null) {
        check(epoch.get() == snapshot.epoch) { "A newer recipe library cut owns this file" }
        check(!coffee.crema.history.recipeCapturePending(context.filesDir)) { "Recipe capture is pending" }
        val raw = readRecipePrimary(file)
        val primary = raw?.let { Json.parseToJsonElement(it).jsonObject }
        val actual = primary?.get(MARKER)?.takeUnless { it == JsonNull }?.jsonObject
        check(actual == snapshot.marker) { "Recipe library marker changed" }
        check(snapshot.marker == null || raw != null) { "Recipe library primary is missing" }
        encodeLocal(snapshot.library.copy(beans = snapshot.library.beans.savedOver(held())), actual)
    }

    private fun encodeLocal(library: BeanLibrary, marker: JsonObject?): String {
        val raw = json.encodeToJsonElement(BeanLibrary.serializer(), library).jsonObject
        return if (marker == null) raw.toString() else JsonObject(raw + (MARKER to marker)).toString()
    }

    /** A local recipe capture is pending in its journal or inbox; unreadable counts (#1033 D). */
    internal fun recipeCapturePending(): Boolean =
        coffee.crema.history.recipeCapturePending(context.filesDir)

    /** Delete the store file and every copy of it (Erase all data; final review 05 N-1). */
    suspend fun erase(): List<String> = inSaveOrder(file) {
        epoch.incrementAndGet()
        listOfNotNull(
            journalFile.name.takeUnless { eraseStore(journalFile) },
            file.name.takeUnless { eraseStore(file) },
        )
    }

    private fun strictCut(beforeEpoch: Long, cutEpoch: Long): RecipeCut {
        val raw = readRecipePrimary(file)
        // An absent primary with older copies is not evidence of an empty library.
        check(raw != null || (readRecipePrimary(SafeFile.backupOf(file)) == null &&
            readRecipePrimary(File(file.parentFile, "${file.name}.tmp")) == null &&
            SafeFile.keptAside(file).isEmpty())) { "Recipe library primary is missing" }
        val stored = raw?.let { Json.parseToJsonElement(it).jsonObject }
        val marker = stored?.get(MARKER)?.takeUnless { it == JsonNull }?.jsonObject
        return RecipeCut(raw?.let(::decode) ?: BeanLibrary(), marker, beforeEpoch, cutEpoch)
    }

    /** Capture and ordinary file writers are mutually exclusive. This is not yet
     * the UI writer gate: no production code may write through this cut until
     * it also holds that gate and the history authority gate. */
    internal suspend fun <T> withRecipeCut(block: (RecipeCut) -> T): T {
        check(SaveFloor.admit(file, WHAT)) { "Bean library has not loaded" }
        return withContext(NonCancellable) {
            inSaveOrder(file) {
                val before = epoch.getAndIncrement()
                block(strictCut(before, before + 1))
            }
        }
    }

    /** Local-only receipt field is not part of [BeanLibrary], so neither portable
     * export nor import/restore can carry it. Persist all changes in one rename. */
    internal inner class RecipeCut internal constructor(
        library: BeanLibrary, marker: JsonObject?, private val beforeEpoch: Long, private val cutEpoch: Long,
    ) {
        var library = library
            private set
        var marker = marker
            private set

        fun snapshot() = Snapshot(library, marker, cutEpoch)

        /** Admit the original UI state before any rebase or physical write.
         * Only a validated owner may retry with the epoch taken by this cut.
         * A refused CAS cannot acquire a new epoch for its stale bytes. */
        fun flushBeforeCapture(snapshot: Snapshot, admitted: (Snapshot) -> Unit) {
            check(!snapshot.pending && snapshot.epoch == beforeEpoch && snapshot.marker == marker) { "UI library cut changed" }
            admitted(snapshot.copy(epoch = cutEpoch))
            if (snapshot.library == library) return
            SafeFile.write(file, encodeLocal(snapshot.library, marker), keepBackup = marker == null)
            library = snapshot.library
        }

        private fun weight(bean: Bean) = buildJsonObject {
            put("remaining", bean.remaining ?: 0f)
            put("bagSize", bean.bagSize ?: 0f)
        }

        fun bags() = JsonArray(library.beans.filter { it.deletedAt == null }.map { bean ->
            buildJsonObject {
                put("beanId", bean.id)
                put("weight", weight(bean))
            }
        })

        /** An unowned shot's exact debit: `beanId`, `before` (the bag's
         * remaining grams when it was frozen) and `remaining`. */
        fun checkUnownedDebit(debit: JsonObject) {
            val id = debit.getValue("beanId").jsonPrimitive.content
            val before = debit.getValue("before").jsonPrimitive.float
            val remaining = debit.getValue("remaining").jsonPrimitive.float
            check(remaining.isFinite() && remaining >= 0f && before.isFinite()) { "Invalid unowned bag update" }
            val bean = library.beans.singleOrNull { it.id == id && it.deletedAt == null }
            check(bean != null && (bean.remaining ?: 0f) == before) { "Unowned debit does not match its bag" }
        }

        /** Idempotent under the fenced journal: no other writer can move the
         * bag while the item is pending, so it is either still at `before`
         * (apply) or already at `remaining` (landed before a lost reply or a
         * kill). Anything else fails closed. The marker is unchanged: this is
         * not a native recipe effect. */
        fun applyUnownedDebit(debit: JsonObject, atMs: Long) {
            val id = debit.getValue("beanId").jsonPrimitive.content
            val before = debit.getValue("before").jsonPrimitive.float
            val remaining = debit.getValue("remaining").jsonPrimitive.float
            val bean = checkNotNull(library.beans.singleOrNull { it.id == id && it.deletedAt == null }) { "Unowned debit names a missing bag" }
            val now = bean.remaining ?: 0f
            if (now == remaining && bean.remaining != null) return
            check(now == before) { "Unowned debit bag weight changed" }
            saveWeights(listOf(bean.weightSet(remaining)), marker, atMs, keepBackup = marker == null)
        }

        /** The cut's save: the bags' new weights and [nextMarker] in one rename. */
        private fun saveWeights(sets: List<BagWeightSet>, nextMarker: JsonObject?, atMs: Long, keepBackup: Boolean) {
            val next = library.copy(beans = library.beans.stampedFor(sets, atMs).savedOver(library.beans, sets))
            SafeFile.write(file, encodeLocal(next, nextMarker), keepBackup = keepBackup)
            library = next
            marker = nextMarker
        }

        fun apply(plan: JsonObject, atMs: Long) {
            val nextMarker = plan.getValue("marker").jsonObject
            val updates = plan.getValue("updates").jsonArray.map { it.jsonObject }
            val byId = updates.associateBy { it.getValue("beanId").jsonPrimitive.content }
            check(byId.size == updates.size) { "Duplicate recipe bag effect" }
            val seen = mutableSetOf<String>()
            val sets = library.beans.mapNotNull { bean ->
                val update = byId[bean.id] ?: return@mapNotNull null
                check(bean.deletedAt == null && seen.add(bean.id)) { "Missing or duplicate recipe bag" }
                val before = update.getValue("before").jsonObject
                check(before.getValue("remaining").jsonPrimitive.float == (bean.remaining ?: 0f) &&
                    before.getValue("bagSize").jsonPrimitive.float == (bean.bagSize ?: 0f)) { "Recipe bag weight changed" }
                val remaining = update.getValue("remaining").jsonPrimitive.float
                check(remaining.isFinite() && remaining >= 0f) { "Invalid recipe bag update" }
                bean.weightSet(remaining)
            }
            check(seen == byId.keys) { "Recipe effect names a missing bag" }
            saveWeights(sets, nextMarker, atMs, keepBackup = false)
        }
    }

    internal companion object {
        const val FILE_NAME = "beanLibrary.json"
        const val WHAT = "bean library"
        private const val MARKER = "recipeCaptureMarker"
        private val epochs = ConcurrentHashMap<String, AtomicLong>()
    }
}

/**
 * A brand-new bag: the core's `blank_bean` (#621), the one web starts from
 * too: 250 g, tracked, the roast date blank, not a favourite. The shell mints
 * the id (`bean:<uuid>`) and passes the clock. [core] is the UniFFI
 * `blankBeanJson` (injectable for JVM tests).
 */
fun blankBean(
    nowMs: Long,
    id: String = "bean:" + UUID.randomUUID(),
    core: (inputJson: String) -> String = ::blankBeanJson,
): Bean = coreBeanJson.decodeFromString(
    Bean.serializer(),
    core(coreBeanJson.encodeToString(BlankBeanInput.serializer(), BlankBeanInput(id = id, nowMs = nowMs))),
)

/** A new bag ([blankBean]) with what the caller already knows about it. */
fun newBean(
    name: String,
    roasterId: String?,
    roastLevel: Int?,
    roastedOn: String?,
    nowMs: Long,
): Bean = blankBean(nowMs).copy(
    name = name,
    roasterId = roasterId,
    roastLevel = roastLevel?.toUByte(),
    roastedOn = roastedOn,
)

private val coreBeanJson = Json { ignoreUnknownKeys = true }

/**
 * A new bag copied from [source] — the core's `duplicate_bean`: [newId],
 * "<name> (copy)", [nowMs] stamps, and none of the original's remote links
 * (Visualizer id, Beanconqueror id), photo ref, tombstone, archive or pin.
 * [core] is the UniFFI `duplicateBeanJson` (injectable for JVM tests).
 */
fun duplicateBean(
    source: Bean,
    nowMs: Long,
    newId: String = "bean:" + UUID.randomUUID(),
    core: (beanJson: String, newId: String, nowMs: Long) -> String = ::duplicateBeanJson,
): Bean = coreBeanJson.decodeFromString(
    Bean.serializer(),
    core(coreBeanJson.encodeToString(Bean.serializer(), source), newId, nowMs),
)

/**
 * "Duplicate roaster" (#635): the core's copy (`de1_domain::duplicate_roaster`),
 * as web makes it — the first free "X (copy)" / "X (copy n)" name among
 * [existingNames], a new id, no merge link, no Visualizer id. Bags stay on
 * the original.
 */
fun duplicateRoaster(
    source: Roaster,
    existingNames: List<String>,
    nowMs: Long,
    newId: String = "roaster:" + UUID.randomUUID(),
    core: (String) -> String = ::duplicateRoasterJson,
): Roaster = coreBeanJson.decodeFromString(
    Roaster.serializer(),
    core(coreBeanJson.encodeToString(DuplicateRoasterInput.serializer(), DuplicateRoasterInput(source, existingNames, newId, nowMs))),
)

/**
 * The row a bag deleted on this device leaves (#488 review S5): the core's
 * `bean_tombstone`, as web — its id, Visualizer id, the signature fields and
 * the stamps, nothing the user wrote. [core] is the UniFFI `beanTombstoneJson`.
 */
fun beanTombstone(
    source: Bean,
    nowMs: Long,
    core: (beanJson: String, nowMs: Long) -> String = ::beanTombstoneJson,
): Bean = coreBeanJson.decodeFromString(
    Bean.serializer(),
    core(coreBeanJson.encodeToString(Bean.serializer(), source), nowMs),
)

/**
 * The row a roaster on Visualizer deleted on this device leaves (#488 review
 * SF1): the core's `roaster_tombstone`, as web: its id, name, Visualizer id
 * and the stamps, nothing else. Kept so the next pull doesn't add it back, and
 * so the bags still filed under it keep their link on Visualizer. [core] is
 * the UniFFI `roasterTombstoneJson`.
 */
fun roasterTombstone(
    source: Roaster,
    nowMs: Long,
    core: (roasterJson: String, nowMs: Long) -> String = ::roasterTombstoneJson,
): Roaster = coreBeanJson.decodeFromString(
    Roaster.serializer(),
    core(coreBeanJson.encodeToString(Roaster.serializer(), source), nowMs),
)

/**
 * [bean] with its Frozen switch set to [frozen] — the core's `set_bean_frozen`:
 * freezing stamps today, defrosting stamps `defrostedOn` and keeps `frozenOn`,
 * refreezing carries the earlier frozen span. Only `frozenOn` / `defrostedOn`
 * change and days off roast never moves. [core] is the UniFFI
 * `setBeanFrozenJson` (injectable for JVM tests).
 */
fun setBeanFrozen(
    bean: Bean,
    frozen: Boolean,
    nowMs: Long,
    core: (beanJson: String, frozen: Boolean, nowMs: Long) -> String = ::setBeanFrozenJson,
): Bean = coreBeanJson.decodeFromString(
    Bean.serializer(),
    core(coreBeanJson.encodeToString(Bean.serializer(), bean), frozen, nowMs),
)

private val emptyMeta = JsonObject(emptyMap())

/** Mint a new roaster-directory row. */
fun newRoaster(name: String, nowMs: Long): Roaster = Roaster(
    id = "roaster:" + UUID.randomUUID(),
    name = name,
    notes = "",
    metadata = emptyMeta,
    createdAt = nowMs,
    updatedAt = nowMs,
)
