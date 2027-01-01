package coffee.crema.ui

import coffee.crema.core.Bean
import coffee.crema.core.CommonSettings
import coffee.crema.core.MaintenanceState
import coffee.crema.core.Roaster
import coffee.crema.core.VisualizerSyncPrefs
import coffee.crema.core.exportBackupBundle
import coffee.crema.history.ShotRow
import coffee.crema.history.StoredShot
import coffee.crema.maintenance.defaultMaintenanceState
import coffee.crema.persist.BackupSection
import coffee.crema.persist.Store
import coffee.crema.settings.AppPrefs
import coffee.crema.settings.toCommonSettings
import coffee.crema.visualizer.DEFAULT_VISUALIZER_SYNC_PREFS
import coffee.crema.visualizer.storedShotFromBackupJson
import coffee.crema.visualizer.wireShotJson
import kotlinx.serialization.KSerializer
import coffee.crema.beans.savedOver
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.floatOrNull
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.put

/*
 * The whole-app `crema-backup/v1` bundle, both directions. The core owns the
 * format: [backupBundleJsonl] hands it an envelope of this shell's records
 * (`exportBackupBundle`) and [parseBackupBytes] reads a bundle back through the same
 * parser web uses (`importBackupBytes`), so a backup from either shell restores
 * on the other. What stays here is the Android side of the mapping: the
 * envelope's shapes on the way out, the store types and the settings / blob
 * defaults on the way in. The wipe/merge apply lives in [LibraryController].
 */

/**
 * What the "nothing to back up" check reads. A backup goes out when any
 * section a store fills ([Store.backupSections]) [holds] something, so a store
 * with a section is never left out of the check. The same answer as web's for
 * the same state (issue 06 F2): every row counts, tombstones included, as the
 * backup carries them (#1015: a container's deletion alone is backed up).
 */
internal class BackupGate(
    private val customs: List<String>,
    private val state: MainUiState,
    private val pinned: Set<String>,
    private val hidden: Set<String>,
    private val userRecipes: List<JsonElement>,
    private val hasShots: Boolean,
    private val hasRuns: Boolean,
    private val prefs: AppPrefs,
    private val json: Json,
    private val visualizerPrefs: VisualizerSyncPrefs = DEFAULT_VISUALIZER_SYNC_PREFS,
    /** The flow-calibration ledger (#673), the core's blob, or null. */
    private val flowCalibration: String? = null,
    private val deletedShots: List<coffee.crema.core.DeletedShot> = emptyList(),
    /** The MQTT settings a backup carries (#1296), or null when never set up. */
    private val mqtt: JsonObject? = null,
    /** The saver's headlines (#830), or null when never set up. */
    private val headlines: JsonObject? = null,
) {
    /** Whether [section] holds something worth a backup on its own. */
    fun holds(section: BackupSection): Boolean = when (section) {
        BackupSection.PROFILES -> customs.isNotEmpty()
        BackupSection.BEANS -> state.beans.withTombstones().isNotEmpty()
        BackupSection.ROASTERS -> state.roasters.withTombstones().isNotEmpty()
        BackupSection.GRINDERS -> state.grinders.isNotEmpty()
        BackupSection.CONTAINERS -> state.containers.withTombstones().isNotEmpty()
        BackupSection.SHOTS -> hasShots
        BackupSection.RUNS -> hasRuns
        BackupSection.RECIPES -> userRecipes.isNotEmpty()
        BackupSection.CUSTOM_METHODS -> state.customMethods.isNotEmpty()
        // Pinned or hidden built-ins are worth a backup on their own.
        BackupSection.PROFILE_META -> pinned.isNotEmpty() || hidden.isNotEmpty()
        BackupSection.RECIPE_META -> state.lastRecipeByMethod.isNotEmpty() || state.hiddenBuiltinRecipes.isNotEmpty() || state.brewLibrary.builtinPins.isNotEmpty()
        // Settings as a fresh install leaves them don't count, by the core's rule: a
        // first launch fills the hot-water fields, so they never equal the raw defaults.
        BackupSection.SETTINGS -> !coffee.crema.core.commonIsPristine(
            json.encodeToString(CommonSettings.serializer(), prefs.toCommonSettings()),
        ) || prefs.qcGrind != null || mqtt != null || headlines != null
        // Each once it holds something a new install doesn't, as on web.
        BackupSection.MAINTENANCE -> !maintenanceIsFresh(state.maintenance, json)
        BackupSection.VISUALIZER_PREFS -> visualizerPrefs != DEFAULT_VISUALIZER_SYNC_PREFS
        BackupSection.FLOW_CALIBRATION -> coffee.crema.settings.FlowCalibrationStore.rowCount(flowCalibration) > 0
        BackupSection.DELETED_SHOTS -> deletedShots.isNotEmpty()
        // A photo is a bag's, so the bag already counts.
        BackupSection.PHOTOS -> false
    }

    /** Whether a backup made now holds anything. */
    fun holdsAnything(): Boolean = Store.backupSections.any(::holds)
}

/** The "last done" stamps, which a new install sets to the moment it starts. */
private val MAINTENANCE_STAMPS = setOf("cleanAtMs", "filterAtMs", "descaleAtMs", "screenAtMs")

/**
 * Whether [state] is as a new install leaves it ([defaultMaintenanceState]):
 * nothing counted, the default intervals and reminders. Its stamps aren't
 * compared with the default's, as a new install stamps them with its own
 * "now", but they must all be that one moment: a task marked done since moves
 * one. Web's `maintenanceIsFresh`.
 */
internal fun maintenanceIsFresh(state: MaintenanceState, json: Json): Boolean {
    val stamps = listOfNotNull(state.cleanAtMs, state.filterAtMs, state.descaleAtMs, state.screenAtMs)
    if (stamps.toSet().size > 1) return false
    // An absent field, null and an empty list all read as unset.
    fun fields(s: MaintenanceState) = json.encodeToJsonElement(MaintenanceState.serializer(), s).jsonObject
        .filterKeys { it !in MAINTENANCE_STAMPS }
        .filterValues { it !is JsonNull && !(it is JsonArray && it.isEmpty()) }
    return fields(state) == fields(defaultMaintenanceState(0L))
}

/**
 * Everything the backup reads from controller and VM state, captured on the
 * caller's (Main) thread so the serialisation, the core export and the zip
 * can run on [Dispatchers.Default] without touching live mutable state
 * (cohort review 2026-10-25, Android P1-2: a few hundred shots with their
 * full sample series froze the UI thread, daily at launch for Drive users).
 */
internal class BackupSnapshot(
    val customs: List<String>,
    state: MainUiState,
    val pinned: Set<String>,
    val hidden: Set<String>,
    val prefs: AppPrefs,
    val visualizerPrefs: VisualizerSyncPrefs,
    /** Every stored recipe row, verbatim (recipes-unified §7.2): tombstones and
     *  rows this build keeps opaque included, never a built-in. */
    val userRecipes: List<JsonElement>,
    /** Every shot the backup holds, newest first: the history store's rows (#310 A3b), never the UI state's. */
    val shots: List<ShotRow> = emptyList(),
    /** A row with its profile, brew series and curve, read from the store (#310 P4a: no row holds them).
     *  Throws [coffee.crema.history.HistoryReadException] when a read failed just now. */
    val full: (ShotRow) -> StoredShot,
    /** Rows [full] found without the curve their summary names (damaged or gone): the report counts them. */
    val missingCurves: Set<String> = emptySet(),
    /** Where the streamed backup walks the shots (#310 R1a): null for P3a's, these rows. A5 passes the SQLite store. */
    private val source: coffee.crema.history.HistorySource? = null,
    /** The flow-calibration ledger (#673), the core's opaque blob, or null. */
    val flowCalibration: String? = null,
    /** The deleted-shots ledger (#944, X28): a restored or new device won't re-import these. */
    val deletedShots: List<coffee.crema.core.DeletedShot> = emptyList(),
    /** The MQTT settings a backup carries (#1296), never the password, or null when never set up. */
    val mqtt: JsonObject? = null,
    /** The saver's headlines (#830), or null when never set up. */
    val headlines: JsonObject? = null,
) {
    private val base: coffee.crema.history.HistorySource by lazy { source ?: coffee.crema.history.ShotsDbSource(shots, full) }
    private var opened: Pair<String?, coffee.crema.history.ShotWalk>? = null

    /** The state the backup reads: from [openWalk] on, its bags' weights are those of the walk's own cut (X70). */
    @Volatile var state: MainUiState = state
        private set

    /** Open the history walk now, at the capture boundary the bags were read
     *  at (#1033 D), its write mark first (a mark never newer than the rows):
     *  the stream's first walk is this one. Blocking. */
    fun openWalk() = synchronized(this) {
        if (opened == null) {
            val mark = base.writeMark()
            val walk = base.openWalk()
            opened = mark to walk
            walk.exportBags()?.let { bags ->
                val beans = state.beans.withTombstones()
                state = state.copy(beans = beanViewOf(beans.savedOver(beans, bags)))
            }
        }
    }

    /** Close a walk [openWalk] opened that no stream took. */
    fun releaseWalk() = synchronized(this) { opened.also { opened = null } }?.second?.close()

    private fun takeOpened() = synchronized(this) { opened.also { opened = null } }

    /** The history the streamed backup reads ([streamBackupZip]). */
    val history: coffee.crema.history.HistorySource get() {
        val pre = synchronized(this) { opened } ?: return base
        return object : coffee.crema.history.HistorySource by base {
            override fun writeMark(): String? = pre.first
            override fun openWalk(): coffee.crema.history.ShotWalk = takeOpened()?.second ?: base.openWalk()
        }
    }
}

/** A stored recipe row's id, or null when it has none (a row is opaque JSON, §2.1). */
internal fun recipeRowId(row: JsonElement): String? =
    ((row as? JsonObject)?.get("id") as? JsonPrimitive)?.takeIf { it.isString }?.content

/** The notice for a backup that wrote nothing. */
internal const val BACKUP_FAILED = "Backup failed: nothing was saved."

/** One row the core left out of a backup (`de1_domain::OmittedBackupRow`). */
@Serializable
internal data class OmittedBackupRow(val kind: String, val index: Int, val id: String? = null)

/** What the core built (`de1_domain::BackupExport`): the bundle, the shots it
 *  carries without their profile, and the rows it left out. */
@Serializable
internal data class BuiltBackup(
    val jsonl: String,
    val degraded: List<String> = emptyList(),
    val omitted: List<OmittedBackupRow> = emptyList(),
    /** Shots written, and how many have a curve. */
    val shotCount: UInt = 0u,
    val curveCount: UInt = 0u,
)

/** The id of a row the core left out, for the log. The core only has one when
 *  the row got far enough to read; the rest are named here by their place in
 *  the lists [backupBundleJsonl] sent. Custom profiles are raw JSON, so one
 *  that won't read has no id to give. */
internal fun omittedRowId(row: OmittedBackupRow, snap: BackupSnapshot): String? = row.id ?: when (row.kind) {
    "shot" -> snap.shots.getOrNull(row.index)?.id
    "bean" -> snap.state.beans.withTombstones().getOrNull(row.index)?.id
    "roaster" -> snap.state.roasters.withTombstones().getOrNull(row.index)?.id
    "grinder" -> snap.state.grinders.getOrNull(row.index)?.id
    "container" -> snap.state.containers.withTombstones().getOrNull(row.index)?.id
    "recipe" -> snap.userRecipes.getOrNull(row.index)?.let(::recipeRowId)
    "brewMethod" -> snap.state.customMethods.getOrNull(row.index)?.id
    else -> null
}

/** The notice owed for a backup that left a row out or thinned one, or null. */
internal fun backupGapsNotice(built: BuiltBackup): String? {
    val n = built.omitted.size
    val noun = when (built.omitted.map { it.kind }.distinct().singleOrNull()) {
        null -> "item"
        "brewMethod" -> "method"
        else -> built.omitted.first().kind
    }
    val left = "$n $noun${if (n == 1) "" else "s"} couldn't be read and ${if (n == 1) "was" else "were"} left out of this backup."
    val d = built.degraded.size
    val thin = "$d shot${if (d == 1) " was" else "s were"} backed up without ${if (d == 1) "its" else "their"} profile."
    return listOfNotNull(left.takeIf { n > 0 }, thin.takeIf { d > 0 }).joinToString(" ").ifEmpty { null }
}

/**
 * Each of [rows] as its own JSON string, for the core to read one at a time,
 * or null where encoding threw, which the core reports as left out. Separate
 * strings because `wireShotJson` has no NaN guard: in one envelope a single
 * `NaN` would make the whole thing invalid JSON and fail the backup.
 */
private fun <T> rowStrings(rows: List<T>, encode: (T) -> String): JsonArray =
    JsonArray(rows.map { row -> runCatching<JsonElement> { JsonPrimitive(encode(row)) }.getOrDefault(JsonNull) })

/** Build the whole-app backup bundle as `crema-backup/v1` JSONL from [snap].
 *  Heavy (every shot's sample series + the core export); reads only [snap],
 *  so it is safe off the main thread. One bad row is left out and reported;
 *  a section that can't be written, or whose rows all failed, throws, so no
 *  empty backup can go out and replace a good one. */
internal fun backupBundleJsonl(
    snap: BackupSnapshot,
    json: Json,
    createdAtMs: Long,
    appVersion: String,
    deviceLabel: String,
    export: (envelope: String, createdAtMs: Long, appVersion: String, deviceLabel: String) -> String = ::exportBackupBundle,
): BuiltBackup = snap.history.openWalk().use { walk ->
    val shots = mutableListOf<JsonElement>()
    while (true) {
        val page = walk.next(25)
        if (page.isEmpty()) break
        for (item in page) {
            // A failed read stops the backup; an unreadable row is reported by
            // the core. Encode the canonical wire shape, not the flat DB row.
            if (item.nativeRaw != null) {
                shots += JsonPrimitive(item.nativeRaw)
                continue
            }
            val whole = item.row?.let { readWhole(walk::full, it) }
            shots += if (whole == null) JsonNull else runCatching<JsonElement> {
                JsonPrimitive(wireShotJson(whole, forBackup = true).toString())
            }.getOrDefault(JsonNull)
        }
    }
    val envelope = JsonObject(backupEnvelope(snap, json) + ("shots" to JsonArray(shots)))
    json.decodeFromString(
        BuiltBackup.serializer(),
        export(withBackupRuns(withMatchMarks(envelope, walk.exportMarks()), walk.exportRuns()), createdAtMs, appVersion, deviceLabel),
    )
}

/** The shots to match at the walk's cut: the core writes the ids whose shots it wrote. */
private fun withMatchMarks(envelope: JsonObject, ids: List<String>): JsonObject =
    if (ids.isEmpty()) envelope
    else JsonObject(envelope + ("matchMarks" to buildJsonObject { put("ids", JsonArray(ids.map { JsonPrimitive(it) })) }))

/** Attach raw runs read from the same open shot walk, never a live run-table read. */
internal fun withBackupRuns(envelope: JsonObject, runs: List<String>): String =
    if (runs.isEmpty()) envelope.toString()
    else JsonObject(envelope + ("runs" to JsonArray(runs.map { JsonPrimitive(it) }))).toString()

/**
 * The export envelope for [snap], without history. The history write mark
 * covers its shots and runs; both are supplied only by the backup walk.
 */
internal fun backupEnvelope(snap: BackupSnapshot, json: Json): JsonObject {
    val customs = snap.customs
    val s = snap.state
    val pinnedIds = snap.pinned
    val hiddenIds = snap.hidden
    val userRecipes = snap.userRecipes
    // Portable settings only — drop per-device identity (BLE addresses, LAN
    // proxy, paired devices); they're meaningless on another device.
    val portable = snap.prefs.copy(
        de1Address = null,
        scaleAddress = null,
        grinderAddress = null,
        grinderName = null,
        grinderLinkedAddress = null,
        thermometerAddress = null,
        thermometerName = null,
        grinderLinkedId = null,
        proxyRole = "normal",
        proxyPrimaryHost = "",
        proxyPrimaryPort = 0,
        replayPrimary = false,
    )
    // Bag tombstones too (#488 review S5): a restore keeps a bag deleted here deleted.
    val beans = rowStrings(s.beans.withTombstones()) { json.encodeToString(Bean.serializer(), it) }
    // Roaster tombstones too (#488 review SF1), as the bags'.
    val roasters = rowStrings(s.roasters.withTombstones()) { json.encodeToString(Roaster.serializer(), it) }
    // Grinder records (#488), archived and tombstones included: a `grinder`
    // line each and a `grinderCount`, so a restore on either shell brings them.
    val grinders = rowStrings(s.grinders) { json.encodeToString(coffee.crema.core.Grinder.serializer(), it) }
    // Containers (#670), tombstones included, by the same rule.
    val containers = rowStrings(s.containers.withTombstones()) { json.encodeToString(coffee.crema.core.Container.serializer(), it) }
    // Settings line: the shared cross-shell CommonSettings `common` block (both
    // shells emit it identically, so common prefs restore web<->Android) + this
    // shell's `_shell` tag + Android-only `qcGrind` (re-applied only on Android).
    val common = json.parseToJsonElement(json.encodeToString(CommonSettings.serializer(), portable.toCommonSettings()))
    val settingsJson = json.encodeToString(
        JsonObject.serializer(),
        buildJsonObject {
            put("common", common)
            put("_shell", "android")
            portable.qcGrind?.let { put("qcGrind", it) }
            // The mains pin (#651), re-applied only on Android, as web's own.
            put("lineFrequencyHz", portable.lineFrequencyOverride)
            // The MQTT settings (#1296), re-applied only on Android.
            snap.mqtt?.let { put("mqtt", it) }
            // The saver's headlines and feeds (#830), one shape on both shells.
            snap.headlines?.let { put("headlines", it) }
        },
    )
    // Profile organisation — pinned + hidden BUILT-IN ids (cross-shell; custom
    // pins ride inside the profile JSON). Maintenance — a shared core type,
    // fully portable. Visualizer SYNC prefs — shell-tagged, token-free.
    val profileMetaJson = json.encodeToString(
        JsonObject.serializer(),
        JsonObject(
            mapOf(
                "pinned" to JsonArray(pinnedIds.map { JsonPrimitive(it) }),
                "hiddenBuiltins" to JsonArray(hiddenIds.map { JsonPrimitive(it) }),
            ),
        ),
    )
    // Every row as stored (§7.2): the core reads either shape.
    val recipes = rowStrings(userRecipes) { it.toString() }
    // Recipe organisation — each used method's default (may name a built-in),
    // so a build from before the unified library still restores it, the hidden
    // built-in ids and the built-in favorites, cross-shell like profileMeta.
    val recipeMetaJson = json.encodeToString(
        JsonObject.serializer(),
        JsonObject(
            mapOf(
                "defaults" to JsonObject(s.lastRecipeByMethod.mapValues { JsonPrimitive(it.value) }),
                "hiddenBuiltins" to JsonArray(s.hiddenBuiltinRecipes.map { JsonPrimitive(it) }),
            ) + if (s.brewLibrary.builtinPins.isEmpty()) emptyMap()
            else mapOf("builtinPins" to JsonObject(s.brewLibrary.builtinPins.mapValues { JsonPrimitive(it.value.toLong()) })),
        ),
    )
    val customMethods = rowStrings(s.customMethods) { json.encodeToString(coffee.crema.core.CustomBrewMethod.serializer(), it) }
    val maintenanceJson = json.encodeToString(MaintenanceState.serializer(), s.maintenance)
    val visualizerPrefsJson = json.encodeToString(VisualizerSyncPrefs.serializer(), snap.visualizerPrefs)
    // Assemble the envelope as a JsonObject rather than raw string concat so a
    // dropped brace / comma can't silently corrupt it (issue 06 F5). Each piece
    // is already a serialized JSON string; parse it back into the tree. The core
    // re-serialises the envelope when it emits the JSONL, so formatting here is
    // immaterial — this only hardens assembly.
    return buildJsonObject {
        put("profiles", rowStrings(customs) { it })
        put("beans", beans)
        put("roasters", roasters)
        put("grinders", grinders)
        put("containers", containers)
        put("settings", json.parseToJsonElement(settingsJson))
        put("profileMeta", json.parseToJsonElement(profileMetaJson))
        put("recipes", recipes)
        put("recipeMeta", json.parseToJsonElement(recipeMetaJson))
        // The user's own brewing methods, tombstones included (their old
        // brews still resolve) → `kind:"brewMethod"` lines.
        put("customMethods", customMethods)
        put("maintenance", json.parseToJsonElement(maintenanceJson))
        put("visualizerPrefs", json.parseToJsonElement(visualizerPrefsJson))
        // The flow-calibration ledger (#673): opaque, per DE1 serial, never synced elsewhere.
        snap.flowCalibration
            ?.let { runCatching { json.parseToJsonElement(it) }.getOrNull() as? JsonObject }
            ?.let { put("flowCalibration", it) }
        // The deleted-shots ledger (#944, X28), in the line's shape; the core
        // writes no line for an empty one.
        put(
            "deletedShots",
            buildJsonObject {
                put("entries", json.encodeToJsonElement(ListSerializer(coffee.crema.core.DeletedShot.serializer()), snap.deletedShots))
            },
        )
    }
}

/**
 * A `crema-backup/v1` bundle's records mapped onto the Android stores' types,
 * before they're applied. Pure data, so [parseBackupBytes] is testable without the
 * ViewModel.
 */
data class ParsedBackup(
    val profiles: List<String>,
    val beans: List<Bean>,
    val roasters: List<Roaster>,
    val shots: List<StoredShot>,
    /** Grinder records (#488); empty in a backup from before them. */
    val grinders: List<coffee.crema.core.Grinder> = emptyList(),
    /** Containers (#670); empty in a backup from before them. */
    val containers: List<coffee.crema.core.Container> = emptyList(),
    val prefs: AppPrefs?,
    val common: CommonSettings?,
    /** The backup's `common` block as written, before sanitize: what the
     *  webhook hold reads, so a field the backup lacks reads as this device's. */
    val commonRaw: JsonObject? = null,
    val qcGrind: String?,
    /** The Android backup's mains pin (#651), or null (none, or another shell's). */
    val lineFrequencyHz: Float? = null,
    /** The Android backup's MQTT settings (#1296), as written, or null (none, or another shell's). */
    val mqtt: JsonObject? = null,
    /** The backup's saver headlines (#830), from either shell, as written, or null. A feed's link can hold a secret. */
    val headlines: JsonObject? = null,
    val profileMeta: JsonObject?,
    val maintenance: MaintenanceState?,
    val visualizerPrefs: VisualizerSyncPrefs?,
    /** The user's brew recipes the old `BrewRecipe` shape reads (the core drops built-in ids). */
    val recipes: List<coffee.crema.core.BrewRecipe> = emptyList(),
    /** Every `recipe` line's row, verbatim, in either shape (§7.2): what a restore writes. */
    val recipeRows: List<JsonElement> = emptyList(),
    /** Recipe organisation: `{ defaults:{method:id}, hiddenBuiltins:[ids], builtinPins:{id:rank} }`. */
    val recipeMeta: JsonObject? = null,
    /** The user's own brewing methods, tombstones included (the core accepts
     *  only the `custom:` namespace). */
    val customMethods: List<coffee.crema.core.CustomBrewMethod> = emptyList(),
    /** The flow-calibration ledger (#673), the core's opaque blob. */
    val flowCalibration: JsonObject? = null,
    /** The deleted-shots ledger's entries (#944), as the core read them, or null. */
    val deletedShots: List<coffee.crema.core.DeletedShot>? = null,
    /** The backup's shots to match, by id; none in an older backup. */
    val matchMarks: List<String> = emptyList(),
    /** Run records keep even their original JSON bytes. */
    val runs: List<String> = emptyList(),
    /**
     * Each shot's row as the core read it, by id, the first of a repeated id:
     * what a restore writes over a row this device holds in the core's shape,
     * which a flat [StoredShot] may never replace (#1035, #1262).
     */
    val shotRows: Map<String, JsonObject> = emptyMap(),
)

/**
 * A restore's records: the core's `importBackupBytes`, every row decoded, or
 * [BackupDecodeError]. No header gate: the plan's verdict says whether it's a
 * backup, and a damaged first line or a BOM can still Merge (REVIEW-378).
 */
fun parseBackupBytes(bytes: ByteArray, json: Json, nowMs: Long): ParsedBackup =
    parseImportPlan(json.parseToJsonElement(coffee.crema.core.importBackupBytes(bytes)).jsonObject, json, nowMs)

/** A row the core read that this shell can't take. A restore stops before its first write: the plan counted it. */
class BackupDecodeError(what: String, id: String?) :
    IllegalArgumentException("A $what in this backup can't be read here (${id ?: "?"}). Nothing was changed.")

private fun parseImportPlan(plan: JsonObject, json: Json, nowMs: Long): ParsedBackup {
    fun array(key: String): List<JsonObject> = (plan[key] as? JsonArray).orEmpty().filterIsInstance<JsonObject>()
    fun obj(key: String): JsonObject? = plan[key] as? JsonObject
    fun idOf(o: JsonObject) = (o["id"] as? JsonPrimitive)?.content
    fun <T> typed(key: String, serializer: KSerializer<T>): List<T> =
        array(key).map { row ->
            runCatching { json.decodeFromJsonElement(serializer, row) }.getOrNull()
                ?: throw BackupDecodeError(key.removeSuffix("s"), idOf(row))
        }

    var prefs: AppPrefs? = null
    var common: CommonSettings? = null
    var commonRaw: JsonObject? = null
    var qcGrind: String? = null
    var lineFrequencyHz: Float? = null
    var mqtt: JsonObject? = null
    var headlines: JsonObject? = null
    obj("settings")?.let { settings ->
        val shell = (settings["_shell"] as? JsonPrimitive)?.content
        // Settings a v0.13.0 backup kept beside `common` are folded in, as an upgrade does.
        val commonObj = coffee.crema.settings.commonWithMovedKeys(settings)
        if (commonObj != null) {
            // Unified format: `common` is the cross-shell CommonSettings (apply
            // from any shell); `qcGrind` is Android-only.
            // The core's sanitize: a wrong-typed field falls back on its own.
            common = coffee.crema.settings.sanitizeCommonSettings(commonObj)
            // As the backup has it, for the webhook hold (it asks first).
            commonRaw = commonObj
            if (shell == null || shell == "android") {
                qcGrind = coffee.crema.beans.grindTextOf(settings["qcGrind"] as? JsonPrimitive)
                lineFrequencyHz = (settings["lineFrequencyHz"] as? JsonPrimitive)?.content?.toFloatOrNull()
                    ?.takeIf { it == 0f || it == 50f || it == 60f }
                mqtt = settings["mqtt"] as? JsonObject
            }
            headlines = settings["headlines"] as? JsonObject
        } else if (shell == null || shell == "android") {
            // Pre-unification Android backup — a flat AppPrefs settings line.
            prefs = runCatching { json.decodeFromJsonElement(AppPrefs.serializer(), settings) }.getOrNull()
        }
    }
    return ParsedBackup(
        profiles = array("profiles").map { json.encodeToString(JsonObject.serializer(), it) },
        beans = typed("beans", Bean.serializer()),
        roasters = typed("roasters", Roaster.serializer()),
        grinders = typed("grinders", coffee.crema.core.Grinder.serializer()),
        containers = typed("containers", coffee.crema.core.Container.serializer()),
        shots = array("shots").map { row -> storedShotFromBackupJson(row, json) ?: throw BackupDecodeError("shot", idOf(row)) },
        runs = (plan["runs"] as? JsonArray).orEmpty().map { (it as JsonPrimitive).content },
        shotRows = LinkedHashMap<String, JsonObject>().apply { for (row in array("shots")) idOf(row)?.let { putIfAbsent(it, row) } },
        prefs = prefs,
        common = common,
        commonRaw = commonRaw,
        qcGrind = qcGrind,
        lineFrequencyHz = lineFrequencyHz,
        mqtt = mqtt,
        headlines = headlines,
        profileMeta = obj("profileMeta"),
        maintenance = obj("maintenance")?.let { decodeFilled(json, MaintenanceState.serializer(), defaultMaintenanceState(nowMs), it) },
        visualizerPrefs = obj("visualizerPrefs")?.let { decodeFilled(json, VisualizerSyncPrefs.serializer(), DEFAULT_VISUALIZER_SYNC_PREFS, it) },
        recipes = array("recipes").mapNotNull { row -> runCatching { json.decodeFromJsonElement(coffee.crema.core.BrewRecipe.serializer(), row) }.getOrNull() },
        recipeRows = array("recipeRows").filter { recipeRowId(it) != null },
        recipeMeta = obj("recipeMeta"),
        customMethods = typed("customMethods", coffee.crema.core.CustomBrewMethod.serializer()),
        flowCalibration = obj("flowCalibration"),
        matchMarks = (obj("matchMarks")?.get("ids") as? JsonArray).orEmpty().mapNotNull { (it as? JsonPrimitive)?.content },
        // The core checked every entry: a line with one that isn't is never here.
        deletedShots = obj("deletedShots")?.get("entries")?.let { entries ->
            runCatching { json.decodeFromJsonElement(ListSerializer(coffee.crema.core.DeletedShot.serializer()), entries) }.getOrNull()
        },
    )
}

/**
 * Decode a backup config blob with forward-compat tolerance: any field the bundle
 * omits (an older backup predating a field a newer build added) is filled from
 * [defaults] rather than failing the whole decode. The typeshare Kotlin classes
 * carry no field defaults, so a plain decode would throw on a missing field and
 * silently drop the entire group.
 */
internal fun <T> decodeFilled(json: Json, serializer: KSerializer<T>, defaults: T, blob: JsonObject): T? =
    runCatching {
        val defObj = json.parseToJsonElement(json.encodeToString(serializer, defaults)).jsonObject
        val merged = JsonObject(defObj + blob.filterKeys { it != "kind" })
        json.decodeFromString(serializer, json.encodeToString(JsonObject.serializer(), merged))
    }.getOrNull()
