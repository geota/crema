package coffee.crema.beans

import android.content.Context
import coffee.crema.core.Bean
import coffee.crema.core.BlankBeanInput
import coffee.crema.core.Grinder
import coffee.crema.core.Roaster
import coffee.crema.core.beanTombstoneJson
import coffee.crema.core.blankBeanJson
import coffee.crema.core.DuplicateRoasterInput
import coffee.crema.core.duplicateBeanJson
import coffee.crema.core.duplicateRoasterJson
import coffee.crema.core.roasterTombstoneJson
import coffee.crema.core.setBeanFrozenJson
import coffee.crema.persist.eraseStore
import coffee.crema.persist.inSaveOrder
import coffee.crema.persist.SafeLoad
import coffee.crema.persist.SafeFile
import coffee.crema.persist.loadStore
import coffee.crema.persist.saveStore
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import java.io.File
import java.util.UUID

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
 *  records (#488, review F3), and this device's active bag and grinder. */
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
)

/** File-backed JSON persistence for [BeanLibrary] (`filesDir/beanLibrary.json`). */
class LibraryStore(private val context: Context, private val json: Json) {
    private val file get() = File(context.filesDir, FILE_NAME)

    /** Load the library, or an empty one if absent. An unreadable file is kept
     *  aside and reported (see [loadStore]). Saves stay refused until [openSaves]. */
    suspend fun load(): BeanLibrary = withContext(Dispatchers.IO) {
        when (val outcome = loadStore(file, WHAT, open = false) { json.decodeFromString(BeanLibrary.serializer(), it) }) {
            is SafeLoad.Loaded -> outcome.value
            SafeLoad.Absent, is SafeLoad.Corrupt, is SafeLoad.Unavailable -> BeanLibrary()
        }
    }

    /** The library is in the UI state: a save can't carry defaults now. */
    fun openSaves() = SafeFile.openSaves(file)

    /** Persist the library atomically (best-effort; a failure is logged). */
    /** Whether it landed. */
    suspend fun save(library: BeanLibrary): Boolean =
        saveStore(file, WHAT) { json.encodeToString(BeanLibrary.serializer(), library) }

    /** Delete the store file and every copy of it (Erase all data; final review 05 N-1). */
    suspend fun erase() {
        inSaveOrder(file) { eraseStore(file) }
    }

    internal companion object {
        const val FILE_NAME = "beanLibrary.json"
        const val WHAT = "bean library"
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
